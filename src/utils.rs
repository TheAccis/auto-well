use std::sync::LazyLock;

use regex::Regex;
use rhai::ImmutableString;

use crate::Str;

pub fn normalize_str(s: &str) -> ImmutableString {
	s.chars()
		.filter(|c| !c.is_control() || *c == '\n')
		.map(map_homoglyph)
		.collect::<String>()
		.to_lowercase()
		.into()
}

fn map_homoglyph(c: char) -> char {
	match c {
		'a' => 'а', 'A' => 'А',
		'B' => 'В',
		'e' => 'е', 'E' => 'Е',
		'K' => 'К',
		'M' => 'М',
		'H' => 'Н',
		'o' => 'о', 'O' => 'О',
		'p' => 'р', 'P' => 'Р',
		'c' => 'с', 'C' => 'С',
		'T' => 'Т',
		'y' => 'у',
		'x' => 'х', 'X' => 'Х',
		_ => c,
	}
}

pub fn clean_html(text: &str) -> ImmutableString {
	text.replace("<br>", "\n")
		.replace("&nbsp;", " ")
		.replace("&quot;", "\"")
		.into()
}

pub fn get_delay() -> u64 {
	let min_u64 = crate::configs::CONFIG.vk.delay.0 as u64;
	let max_u64 = crate::configs::CONFIG.vk.delay.1 as u64;
	if max_u64 >= min_u64 {
		let range = max_u64.saturating_sub(min_u64).saturating_add(1);
		(rand::random::<u64>() % range) + min_u64
	} else {
		min_u64
	}
}

pub fn capitalize(text: &Str) -> Str {
	static RE: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(\p{L})(.*)").unwrap()
	});

	let result = RE.replace(text, |caps: &regex::Captures| {
		format!("{}{}", caps[1].to_uppercase(), &caps[2])
	});

	result.into_owned().into()
}