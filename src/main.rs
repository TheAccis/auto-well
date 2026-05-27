mod inventory;
mod profile;
mod configs;
mod script;
mod types;
mod utils;
mod data;
mod vk;

mod constants {
	pub const RULES_PATH: &str = "res/rules";
	pub const LIBS_PATH: &str = "res/lib";

	pub const ITEMS_DIR: &str = "res/configs/items";
	pub const LOCATIONS_PATH: &str = "res/configs/locations.toml";
	pub const CFG_PATH: &str = "res/configs/config.toml";
}

use anyhow::*;
use fern::colors::{Color, ColoredLevelConfig};
use rhai::AST;
use rhai::Scope;
use time::OffsetDateTime;
use time::macros::format_description;
use tokio::sync::mpsc::unbounded_channel;

use crate::configs::*;
use crate::data::DATA;
use crate::types::*;
use crate::utils::*;
use crate::vk::*;

pub type Str = rhai::ImmutableString;
pub type Int = i64;

fn run_script(ast: &AST, ctx: &mut BotContext, message: Option<&Message>)
-> anyhow::Result<Vec<Effect>> {

	let mut scope = Scope::new();
	scope.push("profile", ctx.profile.clone());
	scope.push("state", ctx.state.clone());
	scope.push("temp_state", ctx.temp_state.clone());

	if let Some(msg) = message {
		scope.push("text", msg.text.as_str().to_owned());
		scope.push(
		"buttons",
		msg.buttons
			.iter()
			.cloned()
			.map(rhai::Dynamic::from)
			.collect::<Vec<_>>(),
		);
	}

	scope.push_constant("config", CONFIG.clone());

	script::ENGINE.run_ast_with_scope(&mut scope, &ast)?;

	Ok(script::take_effects())
}

async fn handle_message(ctx: &mut BotContext, msg: &Message) -> Result<()> {

	let roles: Vec<Source> = CONFIG
		.vk
		.peer_ids
		.iter()
		.filter_map(|(&source, &id)| (id == msg.peer_id).then_some(source))
		.collect();

	if roles.is_empty() {
		return Ok(());
	}

	let is_admin = roles.contains(&Source::Me);

	let enabled = {
		let guard = ctx.state.lock().unwrap();
		let value = guard
			.get("enabled")
			.context("Failed to get `enable` from state")?;
		value.as_bool().map_err(|e| anyhow::anyhow!(e))?
	};

	if !is_admin && !enabled {
		return Ok(());
	}

	log::debug!("Сообщение: {}", msg.text);

	for rule in DATA
		.matching(&msg.text)
		.filter(|r| roles.contains(&r.source))
	{
		log::info!("Правило: {}", rule.name);

		let effects = run_script(&rule.logic, ctx, Some(msg))?;

		if let Some((last, rest)) = effects.split_last() {
			for eff in rest {
				eff.apply(ctx).await?;
			}
			last.apply(ctx).await?;
		}
	}
	Ok(())
}

fn init_logging(config_level: &str) -> Result<()> {
	let colors = ColoredLevelConfig::new()
		.error(Color::Red)
		.warn(Color::Yellow)
		.info(Color::Cyan)
		.debug(Color::White);

	let level = match config_level.to_lowercase().as_str() {
		"debug" => log::LevelFilter::Debug,
		"info" => log::LevelFilter::Info,
		"warn" => log::LevelFilter::Warn,
		"error" => log::LevelFilter::Error,
		_ => {
			println!("Log level `{}` is unknown", config_level);
			log::LevelFilter::Info
		}
	};

	let time_format = format_description!("[hour]:[minute]:[second]");

	fern::Dispatch::new()
		.format(move |out, message, record| {
			let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());

			out.finish(format_args!(
				"[{}] [{}] {}",
				now.format(&time_format)
					.unwrap_or_else(|_| "??:??:??".to_string()),
				colors.color(record.level()),
				message
			))
		})
		.level(level)
		.chain(std::io::stdout())
		.apply()?;

	Ok(())
}

fn launch_script(ctx: &mut BotContext, path: &Str) -> anyhow::Result<()> {
	let code = std::fs::read_to_string(path.to_string())?;

	let ast = crate::script::ENGINE
		.compile(code)
		.context("Rhai init script compile error")?;

	run_script(&ast, ctx, None)?;

	Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
	rustls::crypto::ring::default_provider().install_default().unwrap();

	init_logging(&CONFIG.log_level)?;
	log::info!("Количество правил: {}", DATA.rules.len());

	let (msg_tx, mut msg_rx) = unbounded_channel::<Message>();

	let vk = VkClient::new(CONFIG.vk.token.clone());
	let mut ctx = BotContext::new(vk.clone());

	launch_script(&mut ctx, &CONFIG.init_script_path)?;

	if let Some(&id) = CONFIG.vk.peer_ids.get(&Source::Well)
		&& let Some(msg) = vk.get_last_message(id).await?
	{
		msg_tx.send(msg)?;
	}

	let tx_clone = msg_tx.clone();
	let vk_for_spawn = vk.clone();
	tokio::spawn(async move {
		vk_for_spawn.run(|msg| async {
			tx_clone.send(msg)?;
			Ok(())
		})
		.await
	});

	loop {
		tokio::select! {
			Some(mut msg) = msg_rx.recv() => {
				msg.text = normalize_str(&msg.text);
				if let Err(e) = handle_message(&mut ctx, &msg).await {
					log::error!("Ошибка: {e:?}");
				}
			}
		}
	}
}