use anyhow::{Result, anyhow};
use reqwest::Client;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::future::Future;
use rhai::{CustomType, TypeBuilder};

use crate::Str;

const VK_API_BASE: &str = "https://api.vk.com/method";
const VK_API_VERSION: &str = "5.199";
const MAX_API_RETRIES: u32 = 5;
const MAX_SEND_RETRIES: u32 = 10;

fn deserialize_ts<'de, D: Deserializer<'de>>(d: D) -> Result<Str, D::Error> {
	match Value::deserialize(d)? {
		Value::String(s) => Ok(s.into()),
		Value::Number(n) => Ok(n.to_string().into()),
		other => Err(serde::de::Error::custom(format!("bad ts: {}", other))),
	}
}

fn deserialize_ts_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Str>, D::Error> {
	match Value::deserialize(d)? {
		Value::Null => Ok(None),
		Value::String(s) => Ok(Some(s.into())),
		Value::Number(n) => Ok(Some(n.to_string().into())),
		other => Err(serde::de::Error::custom(format!("bad ts: {}", other))),
	}
}

fn ensure_https(server: &str) -> String {
	if server.starts_with("https://") || server.starts_with("http://") {
		server.to_string()
	} else {
		format!("https://{}", server)
	}
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq, strum::EnumIter)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardButtonColor {
	Primary,
	Default,
	Positive,
	Negative,
}

#[derive(Debug, Clone, CustomType)]
pub struct Button {
	pub text: Str,
	pub color: KeyboardButtonColor,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ButtonAction {
	pub label: Option<Str>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct KeyboardButton {
	pub action: ButtonAction,
	pub color: Option<KeyboardButtonColor>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Keyboard {
	pub buttons: Vec<Vec<KeyboardButton>>,
}

#[derive(Debug, Clone)]
pub struct Message {
	pub text: Str,
	pub peer_id: i64,
	pub buttons: Vec<Button>,
}

impl Message {
	pub fn extract_buttons(keyboard: Option<Keyboard>) -> Vec<Button> {
		keyboard
			.into_iter()
			.flat_map(|kb| kb.buttons)
			.flatten()
			.filter_map(|btn| {
				Some(Button {
					text: btn.action.label?.into(),
					color: btn.color.unwrap_or_else(|| {
						log::warn!("Button has no color, using Default");
						KeyboardButtonColor::Default
					}),
				})
			})
			.collect()
	}
}

#[derive(Debug, Deserialize)]
struct ApiError {
	error_code: i32,
	error_msg: Str,
}

#[derive(Debug, Deserialize)]
struct LongPollServerOuter {
	response: LongPollServerInner,
}

#[derive(Debug, Deserialize)]
struct LongPollServerInner {
	key: Str,
	server: Str,
	#[serde(deserialize_with = "deserialize_ts")]
	ts: Str,
}

#[derive(Debug, Deserialize)]
struct LongPollUpdates {
	#[serde(default, deserialize_with = "deserialize_ts_opt")]
	ts: Option<Str>,
	updates: Option<Vec<Value>>,
	failed: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct GetHistoryOuter {
	response: GetHistoryInner,
}

#[derive(Debug, Deserialize)]
struct GetHistoryInner {
	items: Vec<FullMessage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FullMessage {
	pub peer_id: i64,
	pub text: Str,
	pub keyboard: Option<Keyboard>,
}

#[derive(Clone)]
struct LongPollMessage {
	peer_id: i64,
	text: Str,
	keyboard: Option<Keyboard>,
	is_outgoing: bool,
}

impl LongPollMessage {
	fn from_event(arr: &[Value]) -> Option<Self> {
		let flags = arr.get(2).and_then(Value::as_i64).unwrap_or(0);
		let peer_id = arr.get(3).and_then(Value::as_i64)?;
		let raw_text = arr.get(5).and_then(Value::as_str).unwrap_or("");
		let text: Str = crate::utils::clean_html(raw_text).into();

		let keyboard = arr
			.get(6)
			.and_then(|extra| extra.get("keyboard"))
			.and_then(|k| serde_json::from_value(k.clone()).ok());

		Some(Self {
			peer_id,
			text,
			keyboard,
			is_outgoing: flags & 2 != 0,
		})
	}
}

#[derive(Clone)]
pub struct VkClient {
	api_http: Client,
	lp_http: Client,
	token: Str,
}

impl std::fmt::Debug for VkClient {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("VkClient")
			.field("token", &"[REDACTED]")
			.finish()
	}
}

impl VkClient {
	pub fn new(token: impl Into<Str>) -> Self {
		Self {
			api_http: Client::builder()
				.timeout(std::time::Duration::from_secs(10))
				.build()
				.expect("failed to build api client"),
			lp_http: Client::builder()
				.timeout(std::time::Duration::from_secs(35))
				.build()
				.expect("failed to build longpoll client"),
			token: token.into(),
		}
	}

	async fn api<T: serde::de::DeserializeOwned>(
		&self,
		method: &str,
		params: &[(&str, &str)],
	) -> Result<T> {
		let url = format!("{}/{}", VK_API_BASE, method);

		let mut form: Vec<(&str, &str)> =
			vec![("access_token", &self.token), ("v", VK_API_VERSION)];
		form.extend_from_slice(params);

		let raw: Value = self
			.api_http
			.post(&url)
			.form(&form)
			.send()
			.await?
			.json()
			.await?;

		if let Some(err) = raw.get("error") {
			let e: ApiError = serde_json::from_value(err.clone()).unwrap_or(ApiError {
				error_code: -1,
				error_msg: err.to_string().into(),
			});
			return Err(anyhow!("VK API error {}: {}", e.error_code, e.error_msg));
		}

		Ok(serde_json::from_value(raw)?)
	}

	async fn api_retry<T: serde::de::DeserializeOwned>(
		&self,
		method: &str,
		params: &[(&str, &str)],
	) -> Result<T> {
		let mut last_err = anyhow!("no attempts made");
		for attempt in 0..MAX_API_RETRIES {
			if attempt > 0 {
				let delay = std::time::Duration::from_secs(2u64.pow(attempt - 1));
				log::warn!(
					"API retry {}/{} for '{}' in {:?}",
					attempt,
					MAX_API_RETRIES,
					method,
					delay
				);
				tokio::time::sleep(delay).await;
			}
			match self.api(method, params).await {
				Ok(v) => return Ok(v),
				Err(e) => last_err = e,
			}
		}
		Err(last_err)
	}

	fn is_captcha_error(e: &anyhow::Error) -> bool {
		e.to_string().contains("VK API error 14:")
	}

	async fn get_lp_server(&self) -> Result<LongPollServerInner> {
		let outer: LongPollServerOuter = self
			.api_retry(
				"messages.getLongPollServer",
				&[("lp_version", "3"), ("need_pts", "0")],
			)
			.await?;
		Ok(outer.response)
	}

	async fn poll_once(&self, srv: &LongPollServerInner) -> Result<LongPollUpdates> {
		let url = format!(
			"{}?act=a_check&key={}&ts={}&wait=25&mode=4170&version=3",
			ensure_https(&srv.server),
			urlencoding::encode(&srv.key),
			urlencoding::encode(&srv.ts),
		);
		Ok(self.lp_http.get(&url).send().await?.json().await?)
	}

	pub async fn send_message(&self, peer_id: i64, text: &str) -> Result<i64> {
		tokio::time::sleep(std::time::Duration::from_millis(crate::utils::get_delay())).await;

		let peer_str = peer_id.to_string();
		let random_id = rand::random::<u32>().to_string();
		let mut last_err = anyhow!("no attempts made");

		for attempt in 0..MAX_SEND_RETRIES {
			if attempt > 0 {
				tokio::time::sleep(std::time::Duration::from_secs(2)).await;
			}

			match self
				.api::<Value>(
					"messages.send",
					&[
						("peer_id", &peer_str),
						("message", text),
						("random_id", &random_id),
					],
				)
				.await
			{
				Ok(raw) => {
					let resp = match raw["response"].as_i64() {
						Some(val) => val,
						None => return Err(anyhow!("Unexpected send response: {}", raw)),
					};

					return Ok(resp);
				}
				Err(e) if Self::is_captcha_error(&e) => {
					let wait_secs = 30 * 2u64.pow(attempt);
					log::warn!("CAPTCHA (attempt {}), waiting {}s...", attempt, wait_secs);
					tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
					last_err = e;
				}
				Err(e) if attempt < MAX_SEND_RETRIES - 1 => {
					log::warn!("send_message retry {}/{}: {}", attempt + 1, MAX_SEND_RETRIES, e);
					last_err = e;
				}
				Err(e) => return Err(e),
			}
		}

		Err(last_err.context("Failed to send message after all retries"))
	}

	pub async fn get_last_message(&self, peer_id: i64) -> Result<Option<Message>> {
		let peer_str = peer_id.to_string();
		let outer: GetHistoryOuter = self
			.api_retry(
				"messages.getHistory",
				&[("peer_id", &peer_str), ("count", "1")],
			)
			.await?;

		Ok(outer.response.items.into_iter().next().map(|m| Message {
			text: m.text,
			peer_id: m.peer_id,
			buttons: Message::extract_buttons(m.keyboard),
		}))
	}

	pub async fn run<F, Fut>(&self, handler: F) -> Result<()>
	where
		F: Fn(Message) -> Fut + Send + Sync,
		Fut: Future<Output = Result<()>> + Send,
	{
		let mut srv = self.get_lp_server().await?;
		log::debug!("VK LongPoll started (ts={})", srv.ts);

		loop {
			let updates = match self.poll_once(&srv).await {
				Ok(u) => u,
				Err(e) => {
					log::warn!("LongPoll network error: {}; retrying in 3s", e);
					tokio::time::sleep(std::time::Duration::from_secs(3)).await;
					continue;
				}
			};

			if let Some(failed) = updates.failed {
				match failed {
					1 => {
						if let Some(ts) = updates.ts {
							srv.ts = ts;
						}
					}
					2 | 3 => {
						match self.get_lp_server().await {
							Ok(new_srv) => srv = new_srv,
							Err(e) => {
								log::error!("Failed to refresh LP server: {}; retry in 5s", e);
								tokio::time::sleep(std::time::Duration::from_secs(5)).await;
							}
						}
					}
					other => {
						log::error!("LongPoll: unknown failed={}, refreshing server", other);
						match self.get_lp_server().await {
							Ok(new_srv) => srv = new_srv,
							Err(e) => {
								log::error!("Failed to refresh LP server: {}; retry in 5s", e);
								tokio::time::sleep(std::time::Duration::from_secs(5)).await;
							}
						}
					}
				}
				continue;
			}

			if let Some(ts) = updates.ts {
				srv.ts = ts;
			}

			for event in updates.updates.unwrap_or_default() {
				let arr = match event.as_array() {
					Some(a) => a,
					None => continue,
				};

				if arr.first().and_then(Value::as_i64) != Some(4) {
					continue;
				}

				let lp_msg = match LongPollMessage::from_event(arr) {
					Some(m) => m,
					None => {
						log::warn!("Failed to parse LP event: {:?}", arr);
						continue;
					}
				};

				if lp_msg.is_outgoing {
					continue;
				}

				let msg = Message {
					text: lp_msg.text,
					peer_id: lp_msg.peer_id,
					buttons: Message::extract_buttons(lp_msg.keyboard),
				};

				if let Err(e) = handler(msg).await {
					log::error!("Handler error: {:#}", e);
				}
			}
		}
	}
}