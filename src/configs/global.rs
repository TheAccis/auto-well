use std::{collections::HashMap, sync::LazyLock};

use rhai::{CustomType, Dynamic, TypeBuilder};
use serde::{Deserialize, Deserializer};
use serde_with::{DeserializeAs, serde_as};

use crate::{Int, Str, constants::*, utils::normalize_str};

pub static CONFIG: LazyLock<Config> = LazyLock::new(|| {
	let mut config: Config =
		toml::from_str(&std::fs::read_to_string(CFG_PATH).expect("CFG read fail"))
			.expect("CFG parse fail");

	config.well.items = walkdir::WalkDir::new(ITEMS_DIR)
		.into_iter()
		.filter_map(|e| e.ok())
		.filter(|e| e.path().extension().is_some_and(|ext| ext == "toml"))
		.flat_map(|e| {
			#[derive(Deserialize)]
			struct ItemsFile {
				items: Vec<Item>,
			}
			let text = std::fs::read_to_string(e.path()).expect("Item read fail");
			let file: ItemsFile = toml::from_str(&text).expect("Item parse fail");

			file.items.into_iter().map(|mut item| {
				item.name = normalize_str(&item.name);
				item
			})
		})
		.collect();

	#[derive(Deserialize)]
	struct LocationsFile {
		locations: Vec<Location>,
	}

	let mut file: LocationsFile =
		toml::from_str(&std::fs::read_to_string(LOCATIONS_PATH).expect("CR read fail"))
			.expect("CR parse fail");

	for entry in &mut file.locations {
		entry.hints.iter_mut().for_each(|h| *h = normalize_str(h));
	}

	config.well.locations = file.locations;

	config
});

struct Normalized;

impl<'de> DeserializeAs<'de, Str> for Normalized {
	fn deserialize_as<D: Deserializer<'de>>(deserializer: D) -> Result<Str, D::Error> {
		let s = Str::deserialize(deserializer)?;
		Ok(normalize_str(&s))
	}
}

#[derive(Deserialize, CustomType, Clone, Debug)]
pub struct Item {
	pub name: Str,
	#[rhai_type(skip)]
	pub tags: Vec<ItemTag>,
}
impl Item {
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t.type_str() == tag)
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ItemTag {
    #[serde(rename_all = "kebab-case")]
	Potion { priority: Int, shop_id: Int },
	AutoUse { name: Str, index: Int }, // name чисто для удобства, никакой ценности не несет
	Limit { /*min: Int,*/ max: Int },
	CaveAnswer,
	UseMap,
	Trader,
	Auc,
}
impl ItemTag {
	pub fn type_str(&self) -> &'static str {
		match self {
			ItemTag::Potion { .. } => "potion",
			ItemTag::AutoUse { .. } => "auto-use",
			ItemTag::Limit { .. } => "limit",
			ItemTag::CaveAnswer => "cave-answer",
			ItemTag::UseMap => "use-map",
			ItemTag::Trader => "trader",
			ItemTag::Auc => "auc",
		}
	}

    pub fn to_map(&self) -> rhai::Map {
        let mut m = rhai::Map::new();
        m.insert("type".into(), self.type_str().into());
        match self {
            ItemTag::Potion { priority, shop_id } => {
                m.insert("priority".into(), Dynamic::from(*priority));
                m.insert("shop_id".into(), Dynamic::from(*shop_id));
            }
            ItemTag::AutoUse { name, index } => {
                m.insert("name".into(), Dynamic::from(name.clone()));
                m.insert("index".into(), Dynamic::from(*index));
            }
            ItemTag::Limit { /*min,*/ max } => {
                //m.insert("min".into(), Dynamic::from(*min));
                m.insert("max".into(), Dynamic::from(*max));
            }
            _ => {}
        }
        m
    }
}

#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy, Deserialize, strum::EnumIter)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
	Me,
	Well,
}

#[derive(Deserialize, CustomType, Clone, Debug)]
#[serde(rename_all = "kebab-case")]
pub struct Config {
	pub log_level: Str,
	pub init_script_path: Str,

	pub vk: VKConfig,
	pub well: WellConfig,
}

#[derive(Deserialize, CustomType, Clone, Debug)]
#[serde(rename_all = "kebab-case")]
pub struct VKConfig {
	pub token: Str,
	pub delay: (u64, u64),
	pub peer_ids: HashMap<Source, Int>,
}

#[serde_as]
#[derive(Deserialize, CustomType, Clone, Debug)]
#[serde(rename_all = "kebab-case")]
pub struct WellConfig {
	pub trauma_damage: Int,
	pub memory_potion_used: Int,
	pub auc_discount: Int,
	pub auto_buy_shards: bool,
	pub max_shards_price: Int,
	#[serde_as(as = "Vec<Normalized>")]
	pub unreachable_quests: Vec<Str>,

	#[serde(skip)]
	pub items: Vec<Item>,

	#[serde(skip)]
	pub locations: Vec<Location>,

	pub limits: WellLimits,
	pub fight: FightConfig,
}

#[derive(Deserialize, CustomType, Clone, Debug)]
#[serde(rename_all = "kebab-case")]
pub struct WellLimits {
	pub health: Int,
	pub free_slots: Int,
	pub trophies: Int,
}

#[serde_as]
#[derive(Deserialize, CustomType, Clone, Debug)]
#[serde(rename_all = "kebab-case")]
pub struct FightConfig {
	#[serde_as(as = "Vec<Normalized>")]
	pub avoid_enemies: Vec<Str>,
	pub potion_threshold: Int,
	#[serde_as(as = "Normalized")]
	pub min_potion: Str,
	pub spells: Vec<Spell>,
}

#[serde_as]
#[derive(Deserialize, CustomType, Clone, Debug)]
#[serde(rename_all = "kebab-case")]
pub struct Spell {
	pub name: Str,
	#[serde(rename = "type")]
	pub spell_type: Str,
	pub priority: Int,
}

#[serde_as]
#[derive(Deserialize, CustomType, Clone, Debug)]
#[serde(rename_all = "kebab-case")]
pub struct Location {
	#[serde_as(as = "Normalized")]
	pub name: Str,
	pub weight: Int,
	pub skip: bool,
	#[serde_as(as = "Vec<Normalized>")]
	pub hints: Vec<Str>,
}