use std::{collections::HashMap, sync::LazyLock};

use serde::Deserialize;

use crate::{Str, constants::AUTO_POST_PATH, types::BotContext, vk::Message};

pub static AUTO_POST: LazyLock<AutoPost> = LazyLock::new(|| {
	toml::from_str(&std::fs::read_to_string(AUTO_POST_PATH)
			.expect("CFG read fail"))
		.expect("CFG parse fail")
});

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct AutoPost {
    enabled: bool,
    peer_id: u64,
    message: Str,
    items: HashMap<Str, u32>,
}

impl AutoPost {
	pub async fn run(&self, ctx: &mut BotContext, msg: &Message) -> anyhow::Result<()> {
		if !self.enabled {
			return Ok(());
		}



		Ok(())
	}
}