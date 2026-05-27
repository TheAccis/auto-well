use anyhow::{Result, anyhow};
use leaky_bucket::RateLimiter;
use regex::Regex;
use reqwest::Client;
use rhai::{CustomType, TypeBuilder};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::configs::CONFIG;
use crate::inventory::{Inventory, InventoryItem};
use crate::{Int, Str};

const APP_ID: &str = "6987489";
const BASE_URL: &str = "https://well2.activeusers.ru/app.php";

#[derive(Clone, Debug, CustomType)]
pub struct AuctionLot {
	pub id: Int,
	pub count: Int,
	pub price: Int,
}

#[derive(Clone, Debug, strum::EnumIter)]
pub enum MarketType {
	Sell,
	Buy,
}

#[derive(Debug)]
pub struct ApiResult {
	pub success: bool,
	pub message: Str,
}

#[derive(Debug, Clone)]
struct VkParams {
	sign: Str,
	vk_user_id: Str,
	raw_query: Str,
}

pub struct Profile {
	client: Client,
	limiter: RateLimiter,
	params_cache: Mutex<Option<(VkParams, Instant)>>,
}

impl Profile {
	pub fn new() -> Self {
		let limiter = RateLimiter::builder()
			.initial(1)
			.interval(Duration::from_secs(3))
			.max(1)
			.build();

		Self {
			client: Client::new(),
			limiter: limiter,
			params_cache: Mutex::new(None),
		}
	}

	async fn get_params(&self) -> Result<VkParams> {
		if let Some((params, ts)) = self.params_cache.lock().unwrap().clone() {
			if ts.elapsed() < Duration::from_secs(23 * 3600) {
				return Ok(params);
			}
		}

		let resp = self
			.client
			.get(format!(
				"https://api.vk.com/method/apps.get?app_id={APP_ID}&access_token={}&v=5.131",
				CONFIG.vk.token
			))
			.send()
			.await?
			.json::<serde_json::Value>()
			.await?;

		let webview_url = resp["response"]["items"][0]["webview_url"]
			.as_str()
			.ok_or_else(|| anyhow!("webview_url не найден в ответе VK"))?;

		let parsed = url::Url::parse(webview_url)
			.map_err(|e| anyhow!("Не удалось распарсить webview_url: {e}"))?;

		let p: HashMap<_, _> = parsed
			.query_pairs()
			.map(|(k, v)| (k.to_string(), v.to_string()))
			.collect();

		let get = |key: &str| -> Result<Str> {
			p.get(key)
				.map(|v| Str::from(v.as_str()))
				.ok_or_else(|| anyhow!("Параметр '{key}' не найден в webview_url"))
		};

		let params = VkParams {
			sign: get("sign")?,
			vk_user_id: get("vk_user_id")?,
			raw_query: parsed.query().unwrap_or_default().into(),
		};

		*self.params_cache.lock().unwrap() = Some((params.clone(), Instant::now()));
		Ok(params)
	}

	pub async fn fetch_inventory(&self) -> Result<Vec<InventoryItem>> {
		self.limiter.acquire(1).await;

		let p = self.get_params().await?;
		Inventory::fetch(
			&self.client,
			&format!("{BASE_URL}?act=user&{}", p.raw_query),
		)
		.await
	}

	async fn referer(&self, act: &str, extra: &str) -> Result<String> {
		let p = self.get_params().await?;
		Ok(format!(
			"{BASE_URL}?act={act}{extra}&sign={}&vk_app_id={APP_ID}&vk_user_id={}",
			p.sign, p.vk_user_id
		))
	}

	async fn api_json(&self, act: &str, referer: &str, body: String) -> Result<serde_json::Value> {
		let p = self.get_params().await?;

		let resp = self.client
		.post(format!("{BASE_URL}?act={act}&{}", p.raw_query))
		.header("Content-Type", "application/x-www-form-urlencoded")
		.header("Referer", referer)
		.header("Origin", "https://well2.activeusers.ru")
		.header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
		.header("X-Requested-With", "XMLHttpRequest")
		.body(body)
		.send().await
		.map_err(|e| anyhow!("Ошибка отправки запроса: {e}"))?;

		let status = resp.status();
		let text = resp
			.text()
			.await
			.map_err(|e| anyhow!("Ошибка чтения ответа: {e}"))?;

		serde_json::from_str(&text)
			.map_err(|e| anyhow!("Сервер вернул не JSON (статус {status}): {e}\nОтвет: {text}"))
	}

	async fn api(&self, act: &str, referer: &str, body: String) -> Result<ApiResult> {
		let json = self.api_json(act, referer, body).await?;

		let success = json["result"]
			.as_bool()
			.or_else(|| json["result"].as_i64().map(|n| n != 0))
			.unwrap_or(false);

		let message = if success {
			json["message"].as_str().unwrap_or("OK")
		} else {
			json["error"].as_str().unwrap_or("Неизвестная ошибка")
		}
		.into();

		Ok(ApiResult { success, message })
	}

	pub async fn buy_item(&self, item: u32, action: u32, count: u32) -> Result<ApiResult> {
		self.limiter.acquire(1).await;

		let referer = self.referer("item", &format!("&id={item}")).await?;
		self.api(
			"a_get_item",
			&referer,
			format!("id={item}&m={action}&cnt={count}"),
		)
		.await
	}

	pub async fn sell_item(&self, item: u32, action: u32, count: u32) -> Result<ApiResult> {
		self.limiter.acquire(1).await;

		let referer = self.referer("item", &format!("&id={item}")).await?;
		self.api(
			"a_sell_item",
			&referer,
			format!("id={item}&m={action}&cnt={count}&iid=0"),
		)
		.await
	}

	pub async fn auc_item(&self, item: u32, price: u32, count: u32) -> Result<ApiResult> {
		self.limiter.acquire(1).await;

		let referer = self.referer("auc", "").await?;
		let total = price * count;
		self.api(
			"auc",
			&referer,
			format!(
				"item_id={item}&auc_act=sell&price_one={price}&count={count}&price_total={total}"
			),
		)
		.await
	}

	pub async fn lots_available(&self) -> Result<u32> {
		self.limiter.acquire(1).await;

		const LOTS_ITEM_ID: u32 = 14479;

		let p = self.get_params().await?;
		let text = self
			.client
			.get(format!(
				"{BASE_URL}?act=item&id={LOTS_ITEM_ID}&{}&back=act:user&ajax=1",
				p.raw_query
			))
			.send()
			.await?
			.text()
			.await?;

		static RE: LazyLock<Regex> = LazyLock::new(|| {
			let pattern = r#"<span id="my_lots_cnt">(\d+)</span>/(\d+)"#;
			regex::Regex::new(pattern).unwrap()
		});

		let caps = RE
			.captures(&text)
			.ok_or_else(|| anyhow!("Не найдено количество лотов в ответе"))?;

		let free: u32 = caps[1].parse()?;
		let max: u32 = caps[2].parse()?;

		Ok(max - free)
	}

	pub async fn get_lots(&self, item: u32, market_type: MarketType) -> Result<Vec<AuctionLot>> {
		self.limiter.acquire(1).await;

		let t = match market_type {
			MarketType::Buy => "buy",
			MarketType::Sell => "sell",
		};

		let referer = self.referer("auc", "").await?;
		let json = self
			.api_json("auc_lots", &referer, format!("item_id={item}&type={t}"))
			.await?;

		let lots = json["lots"]
			.as_array()
			.ok_or_else(|| anyhow!("Поле lots не найдено"))?
			.iter()
			.filter_map(|lot| {
				let arr = lot.as_array()?;
				Some(AuctionLot {
					id: arr.get(0)?.as_u64()? as Int,
					count: arr.get(1)?.as_u64()? as Int,
					price: arr.get(2)?.as_u64()? as Int,
				})
			})
			.collect();

		Ok(lots)
	}

	pub async fn get_average_price(&self, item: u32) -> Result<i64> {
		self.limiter.acquire(1).await;

		const RECENT_COUNT: usize = 30;

		let p = self.get_params().await?;
		let text = self
			.client
			.get(format!(
				"{BASE_URL}?act=item&id={item}&{}&back=act:user&ajax=1",
				p.raw_query
			))
			.send()
			.await?
			.text()
			.await?;

		static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d+),(\d+)\]").unwrap());

		let mut recent_prices: Vec<i64> = RE
			.captures_iter(&text)
			.filter_map(|cap| cap[2].parse().ok())
			.take(RECENT_COUNT)
			.collect();

		if recent_prices.is_empty() {
			return Err(anyhow!("Цены не найдены в ответе для item {item}"));
		}

		recent_prices.sort_unstable();
		let quarter = recent_prices.len() / 4;
		let trimmed = &recent_prices[quarter..recent_prices.len().saturating_sub(quarter)];
		if trimmed.is_empty() {
			return Ok(recent_prices[recent_prices.len() / 2]);
		}
		let history_price = trimmed.iter().sum::<i64>() / trimmed.len() as i64;

		let sell_lots = self
			.get_lots(item, MarketType::Sell)
			.await
			.unwrap_or_default();

		if sell_lots.is_empty() {
			return Ok(history_price);
		}

		let min_sell = sell_lots.iter().map(|l| l.price / l.count).min().unwrap();

		let lo = history_price - history_price * 3 / 10;
		let hi = history_price + history_price * 3 / 10;
		let mut price = if min_sell > lo && min_sell < hi {
			min_sell.max(1)
		} else {
			history_price
		};

		price = ((price as f64 / 10.0).round() * 10.0) as i64;
		Ok(price)
	}

	pub async fn food_ready(&self) -> Result<bool> {
		self.limiter.acquire(1).await;

		let p = self.get_params().await?;
		let text = self
			.client
			.get(format!(
				"{BASE_URL}?act=pages&id=699&{}&ajax=1",
				p.raw_query
			))
			.send()
			.await?
			.text()
			.await?;

		static RE: LazyLock<Regex> =
			LazyLock::new(|| Regex::new(r"Сытость[^(]+\((\d{2}:\d{2})\)").unwrap());

		let time = RE
			.captures(&text)
			.and_then(|cap| cap.get(1))
			.map(|m| m.as_str() == "00:00")
			.ok_or_else(|| anyhow!("Время сытости не найдено в ответе"))?;

		Ok(time)
	}

	pub async fn get_shards_price(&self) -> Result<Option<i64>> {
		self.limiter.acquire(1).await;

		let referer = self.referer("a_program_run", "").await?;
		let json = self
			.api_json(
				"a_program_run",
				&referer,
				"code=51164l9l1809791bb20cc8f8&pwid=w_156&context=1&hash=&channel=&text=&vars=false"
					.to_string(),
			)
			.await?;

		static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Покупка: [^\d]*(\d+)").unwrap());

		let buy = json["message"][0]["message"]
			.as_str()
			.and_then(|text| RE.captures(text))
			.and_then(|cap| cap[1].parse::<i64>().ok());

		Ok(buy)
	}

	pub async fn buy_shards(&self) -> Result<bool> {
		self.limiter.acquire(1).await;

		let p = self.get_params().await?;
		let body = format!(
			"ch=u{}&text=Купить+оск.&context=1&messages%5B0%5D%5Bmessage%5D=Купить+оск.&bid=w_156",
			p.vk_user_id
		);

		let referer = self.referer("a_program_say", "").await?;
		let result = self.api("a_program_say", &referer, body).await?;
		Ok(result.success)
	}
}