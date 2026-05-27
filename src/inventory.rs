use anyhow::{Result, anyhow};
use regex::Regex;
use reqwest::Client;
use std::sync::LazyLock;
use rhai::{CustomType, TypeBuilder};

use crate::Int;

#[derive(Clone, Debug, CustomType)]
pub struct InventoryItem {
	pub id: Int,
	pub name: crate::Str,
	pub count: Int,
}

pub struct Inventory;

impl Inventory {
	pub async fn fetch(client: &Client, url: &str) -> Result<Vec<InventoryItem>> {
		let html = client
			.get(url)
			.header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
			.send()
			.await
			.map_err(|e| anyhow!("Ошибка запроса инвентаря: {e}"))?
			.text()
			.await
			.map_err(|e| anyhow!("Ошибка чтения HTML: {e}"))?;

		static RE: LazyLock<Regex> = LazyLock::new(|| {
			let pattern = r#"id=(\d+)[^"]*"[^"]*"[^>]*title="([^"]+)\s*-\s*(\d+)""#;
			regex::Regex::new(pattern).unwrap()
		});

		RE.captures_iter(&html)
			.map(|cap| Ok(InventoryItem {
				id: cap[1].parse()?,
				name: crate::utils::normalize_str(cap[2].trim())
						.replace("книга - ", "")
						.into(),
				count: cap[3].parse()?,
			}))
			.collect()
	}
}