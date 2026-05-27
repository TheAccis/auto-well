fn step(state, config, text, buttons) {
	if buttons.len() == 0 {
		error("Идет битва, но кнопок нет.");
		return;
	}

	let fs = state.get("fight-state");
	if fs == () {
		error("Идет битва, но состояния битвы нет.");
		return;
	}

	fs.action = !text.contains("Навязав Вам быстрый темп боя");
	fs.skill  = !text.contains("Противник издал громкий рык");
	if text.contains("Противник ловко срезал Ваш пояс с зельями") { fs.belt = false; }
	if text.contains("исключив возможность побега") { fs.escape = false; }

	fs.available_spells = get_available_spells(buttons);

	let hp = parse_hp(text);
	let enemy_health = hp[0];

	let player_hp = hp[1];
	state.set("health", player_hp);

	state.set("fight-state", fs);

	let need_potion = fs.action
		&& fs.belt
		&& fs.potion_count > 0
		&& player_hp <= config.well.fight.potion_threshold
		&& enemy_health >= 5;
	if need_potion {
		send(Source::Well, "Зелье");
		return;
	}

	if !fs.belt && fs.action && fs.escape && player_hp <= 30 && enemy_health >= 5 {
		send(Source::Well, "Сбежать");
		delay();
		send(Source::Well, "Подтвердить");
		return;
	}

	if fs.action {
		for act in ["Яркий свет", "Прерывание", "Блок"] {
			if buttons.some(|b| b.text == act) {
				send(Source::Well, act);
			}
		}
	}

	delay(3000);
	let action = get_attack(fs, config);
	send(Source::Well, action);
}

fn parse_hp(text) {
	let all = parse_all(text, `[■□]\s*(\d+)%`);
	let n = all.len();
	if n < 2 { throw "parse_hp: found less than 2 HP values"; }
	[parse_int(all[n - 2]), parse_int(all[n - 1])]
}

fn get_available_spells(buttons) {
	let spells = [];
	for button in buttons {
		if button.text.contains("|") {
			spells.push(button.text);
		}
	}
	return spells;
}

fn get_attack(fs, config) {
	let threshold = config.well.fight.potion_threshold;
	let spells = config.well.fight.spells;

	let available_spells = fs.available_spells;
	let player_hp = fs.player_hp ?? 100;

	let best_idx = -1;
	let best_priority = -1;

	if fs.skill == true {
		for i in 0..spells.len() {
			let spell = spells[i];
			let name = spell.name;

			let found = false;
			for s in available_spells {
				if s.to_lower() == name.to_lower() { found = true; break; }
			}
			if !found {
				continue;
			}

			if spell.spell_type == "heal" && player_hp > threshold { continue; }

			if spell.priority > best_priority {
				best_priority = spell.priority;
				best_idx = i;
			}
		}
	}

	if best_idx >= 0 { spells[best_idx].name } else { "Атака" }
}

fn get_best_potion(inventory, config) {
	let potions = items_by_tag("potion");
	for potion in potions {
		for item in inventory {
			if item.name.contains(potion.name) {
				return potion.name;
			}
		}
	}

	let min_potion = config.well.fight.min_potion;
	let potion = potions.find(|p| p.name == min_potion);
	let tag = potion.tag("potion");

	info(`Зелий не осталось, покупаю ${min_potion}..`);
	buy_item(tag.shop_id, 0, 1);
	return min_potion;
}