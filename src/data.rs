use std::{path::Path, sync::LazyLock};

use crate::configs::Rules;

pub static DATA: LazyLock<Rules> = LazyLock::new(|| {
	let path = Path::new(crate::constants::RULES_PATH);
	Rules::load(path).unwrap()
});