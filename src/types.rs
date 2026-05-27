use std::{collections::HashMap, time::Duration};

use rhai::{AST, Dynamic};
use serde::*;
use tokio::sync::mpsc::UnboundedSender;
use std::sync::{Arc, Mutex};

use crate::{Str, configs::*, profile::{MarketType, Profile}, utils::capitalize, vk::VkClient};

pub type State = HashMap<Str, Dynamic>;

#[derive(Clone, Debug)]
pub enum Trigger {
	Contains(Str),
	Any(Vec<Str>),
	All(Vec<Str>),
}
impl<'de> Deserialize<'de> for Trigger {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: Deserializer<'de>,
	{
		#[derive(Deserialize)]
		#[serde(untagged)]
		enum RawTrigger {
			Simple(Str),
			Complex {
				any: Option<Vec<Str>>,
				all: Option<Vec<Str>>,
			},
		}

		let raw = RawTrigger::deserialize(deserializer)?;

		match raw {
			RawTrigger::Simple(s) => Ok(Trigger::Contains(s)),
			RawTrigger::Complex { any, all } => {
				if let Some(v) = any {
					Ok(Trigger::Any(v))
				} else if let Some(v) = all {
					Ok(Trigger::All(v))
				} else {
					Err(serde::de::Error::custom(
						"Trigger.Complex must have 'any', 'all' or 'not'",
					))
				}
			}
		}
	}
}

#[derive(Debug, Clone)]
pub enum Effect {
	Send(Source, Str),
	Delay(u64),
	Schedule { target: Source, msg: Str, delay_ms: u64 },
	UseItem { market_type: MarketType, item: u32, action: u32, count: u32 },
	AucItem { item: u32, price: u32, count: u32 },
}
impl Effect {
	pub async fn apply(&self, ctx: &BotContext) -> anyhow::Result<()> {
		match self {
			Effect::Send(target, msg) => {
				Self::send_msg(ctx.session.clone(), *target, msg).await?;
			}
			Effect::Delay(ms) => {
				tokio::time::sleep(Duration::from_millis(*ms)).await;
			}
			Effect::Schedule { target, msg, delay_ms } => {
				let (target, msg, vk) = (*target, msg.clone(), ctx.session.clone());
				let delay = std::time::Duration::from_millis(*delay_ms);
				tokio::spawn(async move {
					tokio::time::sleep(delay).await;
					if let Err(e) = Self::send_msg(vk, target, &msg).await {
						log::error!("Ошибка при отложенной отправке: {e:?}");
					}
				});
			}
			Effect::UseItem { market_type, item, action, count } => {
				let res = match market_type {
					MarketType::Sell => ctx.profile.sell_item(*item, *action, *count).await,
					MarketType::Buy  => ctx.profile.buy_item(*item, *action, *count).await,
				};
				match res {
					Ok(r) if r.success => {}
					Ok(r) => log::error!("Ошибка использования предмета `{item}` - {count} шт (действие {action}): {}", r.message),
					Err(e) => log::error!("Ошибка использования предмета `{item}` - {count} шт (действие {action}): {e}"),
				}
			}
			Effect::AucItem { item, price, count } => {
				ctx.auc_tx.send((*item, *price, *count)).ok();
			}
		}

		Ok(())
	}

	async fn send_msg(vk: VkClient, target: Source, msg: &Str) -> anyhow::Result<()> {
		if let Some(&id) = CONFIG.vk.peer_ids.get(&target) {
			vk.send_message(id, &capitalize(msg)).await?;
		}
		else {
			log::error!("Failed to send message: target not found in peer ids.");
		}

		Ok(())
	}
}

#[derive(Deserialize)]
pub struct Rule {
	pub name: Str,
	pub source: Source,
	pub trigger: Trigger,
	#[serde(deserialize_with = "deserialize_ast")]
	pub logic: AST,
}

pub fn deserialize_ast<'de, D>(deserializer: D) -> Result<AST, D::Error>
where
	D: Deserializer<'de>,
{
	let script = String::deserialize(deserializer)?;

	crate::script::ENGINE
		.compile(script)
		.map_err(|e| serde::de::Error::custom(format!("Rhai compile error: {e}")))
}

pub struct BotContext {
	pub temp_state: Arc<Mutex<State>>,
	pub state: Arc<Mutex<State>>,
	pub session: VkClient,
	pub profile: Arc<Profile>,
	pub auc_tx: UnboundedSender<(u32, u32, u32)>,
}
impl BotContext {
	pub fn new(session: VkClient) -> Self {
		let profile = Arc::new(Profile::new());

		Self {
			temp_state: Arc::new(Mutex::new(State::new())),
			state: Arc::new(Mutex::new(State::new())),
			session,
			profile: profile.clone(),
			auc_tx: Self::create_auc_channel(profile.clone()),
		}
	}

	fn create_auc_channel(profile: Arc<Profile>) -> UnboundedSender<(u32, u32, u32)> {
		let (auc_tx, mut auc_rx) = tokio::sync::mpsc::unbounded_channel::<(u32, u32, u32)>();

		tokio::spawn(async move {
			while let Some((item, price, count)) = auc_rx.recv().await {
				match profile.auc_item(item, price, count).await {
					Ok(r) if r.success => {}
					Ok(r) => log::warn!("Ошибка аукциона для предета {item}: {}", r.message),
					Err(e) => log::warn!("Ошибка аукциона для предета {item}: {e}"),
				}
				tokio::time::sleep(Duration::from_secs(10)).await;
			}
		});

		auc_tx
	}
}