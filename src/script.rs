use std::{cell::RefCell, path::Path, sync::LazyLock};

use anyhow::Context;
use dashmap::DashMap;
use regex::{Regex, RegexBuilder};
use rhai::{module_resolvers::StaticModuleResolver, *};
use std::sync::{Arc, Mutex};
use strum::IntoEnumIterator;

use crate::{
	Int, Str,
	configs::*,
	inventory::InventoryItem,
	profile::*,
	types::*,
	utils::*,
	vk::{Button, KeyboardButtonColor},
};

thread_local! {
	static EFFECTS: RefCell<Vec<Effect>> = RefCell::new(Vec::new());
}

pub fn push_effect(effect: Effect) {
	EFFECTS.with(|e| e.borrow_mut().push(effect));
}

pub fn take_effects() -> Vec<Effect> {
	EFFECTS.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

macro_rules! register_vec_type {
	($engine:expr, $($t:ty),* $(,)?) => {
		$(
			$engine
				.register_iterator::<Vec<$t>>()
				.register_fn("len", |v: &mut Vec<$t>| v.len() as rhai::INT)
				.register_fn("is_empty", |v: &mut Vec<$t>| v.is_empty())
				.register_indexer_get(|v: &mut Vec<$t>, i: rhai::INT| v[i as usize].clone())
				.register_fn("to_array", |v: &mut Vec<$t>| -> rhai::Array {
					v.iter().cloned().map(rhai::Dynamic::from).collect()
				});
		)*
	};
}

pub static ENGINE: LazyLock<Engine> = LazyLock::new(|| {
	let mut engine = Engine::new();
	engine.set_max_expr_depths(0, 0);
	engine.set_max_operations(10_000);

	register_vec_type!(engine, Location, Item, Spell, Str,);

	let path = Path::new(crate::constants::LIBS_PATH);
	let resolver = load_modules(&engine, path).expect("Failed to load script modules");
	engine.set_module_resolver(resolver);

	register_log(&mut engine);
	register_types(&mut engine);
	register_state(&mut engine);
	register_regex(&mut engine);
	register_helpers(&mut engine);
	register_effects(&mut engine);
	register_config(&mut engine);
	register_auction(&mut engine);

	engine
});

fn load_modules(engine: &Engine, dir: &Path) -> anyhow::Result<StaticModuleResolver> {
	let mut resolver = StaticModuleResolver::new();

	if !dir.exists() {
		return Ok(resolver);
	}

	let mut paths: Vec<_> = std::fs::read_dir(dir)
		.with_context(|| format!("Failed to read dir {:?}", dir))?
		.filter_map(|e| e.ok())
		.map(|e| e.path())
		.filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("rhai"))
		.collect();

	paths.sort();

	for path in &paths {
		let name = path
			.file_stem()
			.and_then(|s| s.to_str())
			.with_context(|| format!("Invalid filename: {:?}", path))?;

		let ast = engine
			.compile_file(path.clone())
			.with_context(|| format!("Failed to compile {:?}", path))?;

		let module = Module::eval_ast_as_new(Scope::new(), &ast, engine)
			.with_context(|| format!("Failed to eval module {:?}", path))?;

		resolver.insert(name, module);
	}

	Ok(resolver)
}

fn register_types(engine: &mut Engine) {
	engine
		.build_type::<Button>()
		.build_type::<InventoryItem>()
		.build_type::<AuctionLot>();

	engine.register_fn("==", |a: KeyboardButtonColor, b: KeyboardButtonColor| {
		a == b
	});

	let mut m = Module::new();
	KeyboardButtonColor::iter().for_each(|v| {
		m.set_var(format!("{v:?}"), v);
	});
	engine.register_type_with_name::<Source>("KeyboardButtonColor");
	engine.register_static_module("KeyboardButtonColor", m.into());

	let mut m = Module::new();
	Source::iter().for_each(|v| {
		m.set_var(format!("{v:?}"), v);
	});
	engine.register_static_module("Source", m.into());
	engine.register_type_with_name::<Source>("Source");

	let mut m = Module::new();
	MarketType::iter().for_each(|v| {
		m.set_var(format!("{v:?}"), v);
	});
	engine.register_static_module("MarketType", m.into());
	engine.register_type_with_name::<MarketType>("MarketType");
}

fn register_log(engine: &mut Engine) {
	engine.on_debug(|s, _, _| {
		let mut chars = s.chars();
		chars.next();
		chars.next_back();
		let result = chars.as_str();
		log::debug!("{}", result);
	});

	engine.register_fn("info", |value: rhai::Dynamic| {
		log::info!("{}", value.to_string());
	});

	engine.register_fn("warn", |value: rhai::Dynamic| {
		log::warn!("{}", value.to_string());
	});

	engine.register_fn("error", |value: rhai::Dynamic| {
		log::error!("{}", value.to_string());
	});
}

fn register_helpers(engine: &mut Engine) {
	engine.register_fn("or", |v: Dynamic, default: Dynamic| -> Dynamic {
		if v.is_unit() {
			return default;
		}

		if v.type_id() == default.type_id() {
			return v;
		}

		log::warn!(
			"Type mismatch! Expected {}, found {}. Using default ({}).",
			default.type_name(),
			v.type_name(),
			default
		);

		default
	});

	engine.register_fn("contains", |s: &str, search: &str| {
		let s_trimmed = s.trim();
		let search_trimmed = search.trim();

		if search_trimmed.is_empty() {
			return true;
		}
		s_trimmed
			.to_lowercase()
			.contains(&search_trimmed.to_lowercase())
	});

	engine.register_fn("starts_with", |s: &str, pat: &str| s.starts_with(pat));

	engine.register_fn("get_time", || -> ImmutableString {
		let now =
			time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
		let format = time::macros::format_description!("[hour]:[minute]:[second]");

		let time = now
			.format(&format)
			.unwrap_or_else(|_| {
				log::warn!("Failed to format local time");
				"00:00:00".to_string()
			})
			.into();

		time
	});

	engine.register_fn("sim_str", |s1: &str, s2: &str| -> Int {
		let score = strsim::normalized_damerau_levenshtein(
			normalize_str(s1).as_str(),
			normalize_str(s2).as_str(),
		);
		(score * 100.0).round() as Int
	});
}

fn register_state(engine: &mut Engine) {
	engine.register_type_with_name::<Arc<Mutex<State>>>("State");

	engine.register_get("stats", |state: &mut Arc<Mutex<State>>| -> rhai::Map {
		let guard = state.lock().unwrap();
		guard
			.iter()
			.map(|(k, v)| (k.clone().into(), v.clone()))
			.collect()
	});

	engine.register_fn("get", |state: Arc<Mutex<State>>, key: &str| -> Dynamic {
		let guard = state.lock().unwrap();
		guard.get(key).cloned().unwrap_or(Dynamic::UNIT)
	});

	engine.register_fn(
		"set",
		|state: Arc<Mutex<State>>, key: &str, value: Dynamic| {
			let mut guard = state.lock().unwrap();
			guard.insert(key.into(), value);
		},
	);

	engine.register_fn("keys", |state: Arc<Mutex<State>>| -> Array {
		let guard = state.lock().unwrap();
		guard
			.keys()
			.cloned()
			.map(|i| rhai::Dynamic::from(i))
			.collect()
	});

	engine.register_fn("to_format", |ts: Instant| -> Str {
		let secs = Instant::now().saturating_duration_since(ts).as_secs();

		let hours = secs / 3600;
		let minutes = (secs % 3600) / 60;
		let seconds = secs % 60;

		format!("{:02}:{:02}:{:02}", hours, minutes, seconds).into()
	});

	engine.register_fn("clear", |state: Arc<Mutex<State>>| {
		state.lock().unwrap().clear();
	});
}

fn register_regex(engine: &mut Engine) {
	static REGEX_CACHE: LazyLock<DashMap<String, Regex>> = LazyLock::new(DashMap::new);

	engine.register_fn("parse", |text: &str, pattern: &str| -> Dynamic {
		let pattern = normalize_str(pattern);

		let re = REGEX_CACHE.entry(pattern.to_string()).or_insert_with(|| {
			RegexBuilder::new(&pattern)
				.case_insensitive(true)
				.build()
				.expect("Invalid regex pattern")
		});

		if let Some(caps) = re.captures(text) {
			if let Some(group) = caps.get(1) {
				return group.as_str().into();
			}
		}

		Dynamic::UNIT
	});

	engine.register_fn("parse_all", |text: &str, pattern: &str| -> rhai::Array {
		let pattern = normalize_str(pattern);
		let re = REGEX_CACHE.entry(pattern.to_string()).or_insert_with(|| {
			RegexBuilder::new(&pattern)
				.case_insensitive(true)
				.build()
				.expect("Invalid regex pattern")
		});

		re.captures_iter(text)
			.flat_map(|cap| {
				(1..cap.len())
					.filter_map(move |i| cap.get(i))
					.map(|m| Dynamic::from(m.as_str().to_string()))
					.collect::<Vec<_>>()
			})
			.collect()
	});
}

fn register_effects(engine: &mut Engine) {
	engine.register_fn("send", |target: Source, msg: &str| {
		push_effect(Effect::Send(target, msg.into()));
	});

	engine.register_fn("delay", || {
		push_effect(Effect::Delay(get_delay() as u64));
	});

	engine.register_fn("delay", |ms: Int| {
		push_effect(Effect::Delay(ms as u64));
	});

	engine.register_fn("schedule", |target: Source, ms: Int, msg: &str| {
		push_effect(Effect::Schedule {
			msg: msg.into(),
			target: target,
			delay_ms: ms as u64,
		});
	});

	engine.register_fn("sell_item", |item: Int, action: Int, count: Int| {
		push_effect(Effect::UseItem {
			market_type: MarketType::Sell,
			item: item as u32,
			action: action as u32,
			count: count as u32,
		});
	});

	engine.register_fn("buy_item", |item: Int, action: Int, count: Int| {
		push_effect(Effect::UseItem {
			market_type: MarketType::Buy,
			item: item as u32,
			action: action as u32,
			count: count as u32,
		});
	});

	engine.register_fn("get_inventory", |profile: Arc<Profile>| -> rhai::Array {
		tokio::task::block_in_place(|| {
			tokio::runtime::Handle::current()
				.block_on(async { profile.fetch_inventory().await.unwrap_or_default() })
		})
		.into_iter()
		.map(|i| rhai::Dynamic::from(i))
		.collect()
	});

	engine.register_fn("food_ready", |profile: Arc<Profile>| -> bool {
		tokio::task::block_in_place(|| {
			tokio::runtime::Handle::current()
				.block_on(async { profile.food_ready().await.unwrap_or_default() })
		})
	});

	engine.register_fn("get_shards_price", |profile: Arc<Profile>| -> i64 {
		tokio::task::block_in_place(|| {
			tokio::runtime::Handle::current().block_on(async {
				profile
					.get_shards_price()
					.await
					.unwrap_or_default()
					.unwrap_or_default()
			})
		})
	});

	engine.register_fn("buy_shards", |profile: Arc<Profile>| -> bool {
		tokio::task::block_in_place(|| {
			tokio::runtime::Handle::current()
				.block_on(async { profile.buy_shards().await.unwrap_or_default() })
		})
	});
}

fn register_config(engine: &mut Engine) {
	engine
		.build_type::<Config>()
		.build_type::<VKConfig>()
		.build_type::<WellConfig>()
		.build_type::<WellLimits>()
		.build_type::<FightConfig>()
		.build_type::<Item>()
		.build_type::<Spell>()
		.build_type::<Location>();

	engine.register_fn("tag", |item: &mut InventoryItem, name: &str| -> Dynamic {
		CONFIG
			.well
			.items
			.iter()
			.find(|i| i.name == item.name)
			.and_then(|i| i.tags.iter().find(|t| t.type_str() == name))
			.map(|t| Dynamic::from(t.to_map()))
			.unwrap_or(Dynamic::UNIT)
	});

	engine.register_fn("tag", |item: &mut Item, name: &str| -> Dynamic {
		CONFIG
			.well
			.items
			.iter()
			.find(|i| i.name == item.name)
			.and_then(|i| i.tags.iter().find(|t| t.type_str() == name))
			.map(|t| Dynamic::from(t.to_map()))
			.unwrap_or(Dynamic::UNIT)
	});

	engine.register_fn("has_tag", |item: &mut InventoryItem, name: &str| -> bool {
		CONFIG
			.well
			.items
			.iter()
			.find(|i| i.name == item.name)
			.is_some_and(|i| i.has_tag(name))
	});

	engine.register_fn("has_tag", |item: &mut Item, name: &str| -> bool {
		CONFIG
			.well
			.items
			.iter()
			.find(|i| i.name == item.name)
			.is_some_and(|i| i.has_tag(name))
	});

	engine.register_fn("items_by_tag", |tag: &str| -> rhai::Array {
		let discriminant = match tag {
			"potion" => std::mem::discriminant(&ItemTag::Potion {
				priority: 0,
				shop_id: 0,
			}),
			"auto-use" => std::mem::discriminant(&ItemTag::AutoUse {
				name: Str::new(),
				index: 0,
			}),
			"limit" => std::mem::discriminant(&ItemTag::Limit { max: 0 }),
			"cave-answer" => std::mem::discriminant(&ItemTag::CaveAnswer),
			"use-map" => std::mem::discriminant(&ItemTag::UseMap),
			"trader" => std::mem::discriminant(&ItemTag::Trader),
			"auc" => std::mem::discriminant(&ItemTag::Auc),
			_ => panic!("Unknown tag: {}", tag),
		};
		CONFIG
			.well
			.items
			.iter()
			.filter(|item| {
				item.tags
					.iter()
					.any(|t| std::mem::discriminant(t) == discriminant)
			})
			.cloned()
			.map(Dynamic::from)
			.collect()
	});
}

fn register_auction(engine: &mut Engine) {
	engine.register_fn("auc_item", |item: Int, price: Int, count: Int| {
		push_effect(Effect::AucItem {
			item: item as u32,
			price: price as u32,
			count: count as u32,
		});
	});

	engine.register_fn(
		"get_item_lots",
		|profile: Arc<Profile>, market_type: MarketType, item: Int| -> rhai::Array {
			tokio::task::block_in_place(|| {
				tokio::runtime::Handle::current().block_on(async {
					profile
						.get_lots(item as u32, market_type)
						.await
						.unwrap_or_default()
				})
			})
			.into_iter()
			.map(|i| rhai::Dynamic::from(i))
			.collect()
		},
	);

	engine.register_fn(
		"get_average_price",
		|profile: Arc<Profile>, item: Int| -> Int {
			tokio::task::block_in_place(|| {
				tokio::runtime::Handle::current().block_on(async {
					profile
						.get_average_price(item as u32)
						.await
						.unwrap_or_default()
				})
			})
		},
	);

	engine.register_fn("available_lots", |profile: Arc<Profile>| -> Int {
		tokio::task::block_in_place(|| {
			tokio::runtime::Handle::current()
				.block_on(async { profile.lots_available().await.unwrap_or(0) })
		})
		.into()
	});
}
