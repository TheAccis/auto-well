use std::{fs, path::Path};

use aho_corasick::*;
use anyhow::*;
use serde::Deserialize;

use crate::types::*;

enum RuleMatch {
	Contains(usize),
	Any(Vec<usize>),
	All(Vec<usize>),
}

pub struct Rules {
	pub rules: Vec<Rule>,
	ac: AhoCorasick,
	rule_matches: Vec<RuleMatch>,
}

impl Rules {
	pub fn load(dir: &Path) -> Result<Self> {
		#[derive(Deserialize)]
		struct RulesFile {
			rules: Vec<Rule>,
		}

		let mut rules: Vec<Rule> = vec![];

		let mut paths: Vec<_> = walkdir::WalkDir::new(dir)
			.into_iter()
			.filter_map(|e| e.ok())
			.map(|e| e.into_path())
			.filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("toml"))
			.collect();

		paths.sort();

		for path in &paths {
			let text =
				fs::read_to_string(path).with_context(|| format!("Failed to read {:?}", path))?;
			let cfg: RulesFile =
				toml::from_str(&text).with_context(|| format!("Invalid TOML in {:?}", path))?;
			rules.extend(cfg.rules);
		}

		Ok(Self::build(rules))
	}

	fn build(rules: Vec<Rule>) -> Self {
		let mut patterns: Vec<String> = Vec::new();
		let mut add = |s: &rhai::ImmutableString| {
			patterns.push(crate::utils::normalize_str(s).to_string());
			patterns.len() - 1
		};

		let rule_matches: Vec<RuleMatch> = rules
			.iter()
			.map(|rule| match &rule.trigger {
				Trigger::Contains(s) => RuleMatch::Contains(add(s)),
				Trigger::Any(list) => RuleMatch::Any(list.iter().map(&mut add).collect()),
				Trigger::All(list) => RuleMatch::All(list.iter().map(&mut add).collect()),
			})
			.collect();

		Self {
			rules,
			ac: AhoCorasickBuilder::new()
				.match_kind(MatchKind::Standard)
				.build(&patterns)
				.unwrap(),
			rule_matches,
		}
	}

	pub fn matching<'a>(&'a self, text: &str) -> impl Iterator<Item = &'a Rule> {
		let mut matched = vec![false; self.ac.patterns_len()];

		for mat in self.ac.find_overlapping_iter(text) {
			matched[mat.pattern().as_usize()] = true;
		}

		self.rules
			.iter()
			.zip(&self.rule_matches)
			.filter(move |(_, rm)| match rm {
				RuleMatch::Contains(i) => matched[*i],
				RuleMatch::Any(v) => v.iter().any(|&i| matched[i]),
				RuleMatch::All(v) => v.iter().all(|&i| matched[i]),
			})
			.map(|(rule, _)| rule)
	}
}
