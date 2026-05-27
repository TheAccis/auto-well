fn every_location(profile, config, state, temp_state) {
	let inv = get_inventory(profile);

	let key = "locations";
	state.set(key, state.get(key).or(0) + 1);

	temp_state.clear();

	buy_shards(profile, inv, config);

	handle_inventory(profile, config, state, inv);
}

fn buy_shards(profile, inv, config) {
	if !config.well.auto_buy_shards { return; }

	let gold = inv.find(|item| item.name == "золото");
	if gold == () {
		warn("Не удалось найти золото в инвентаре.");
		return;
	}

	let price = get_shards_price(profile);

	let condition = price < config.well.max_shards_price
		&& gold.count * 1.5 > config.well.max_shards_price;

	if condition {
		buy_shards(profile);
		info(`Куплено 100 осколков сердца по цене ${price} золота. Осталось ${gold.count - price} золота.`);
	}
}

fn usable_count(item) {
	let limit = item.tag("limit");
	if limit == () { return item.count; }
	item.count - limit.max
}

fn handle_inventory(profile, config, state, inv) {
	let my_lots_count = available_lots(profile);
	let map_used = false;

	let handlers = #{
		"зелье снятия травм": |item| {
			let key = "traumas";
			let traumas = state.get(key).or(0);
			if traumas < 5 { return; }

			send(Source::Well, "Снять травмы зельем");
			state.set(key, traumas - 5);
			info("Исцелено 5 травм с помощью зелья.");
		},

		"маскировка": |item| {
			let key = "camouflage";
			let camouflage = state.get(key).or(10);
			if camouflage >= 10 - 2 { return; }

			sell_item(item.id, 0, 1);
			state.set(key, camouflage + 2);
			info("Использована маскировка (+2).");
		},

		"первозданная вода": |item| {
			let count = usable_count(item);
			if count <= 0 { return; }
			state.set("water", count);
			sell_item(item.id, 0, count);
		},
	};

	for item in inv {
		let name = item.name;

		if handlers.keys().contains(name) {
			handlers[name].call(item);
		}

		if item.has_tag("use-map") && !map_used {
			map_used = true;
			send(Source::Well, item.name);
			info(`Использована карта - ${item.name}.`);
			continue;
		}

		let has_auto = item.has_tag("auto-use");
		let has_auc  = item.has_tag("auc");

		if has_auto && has_auc {
			warn(`Предмет ${name} имеет оба тега auto-use и auc, пропускаем.`);
			continue;
		}

		if has_auto {
			let count = usable_count(item);
			if count <= 0 { continue; }

			let tag = item.tag("auto-use");
			sell_item(item.id, tag.index, count);

			let suffix = if count > 1 { ` - ${count} шт` } else { "" };
			info(`Использован предмет (${tag.name}): ${name}${suffix}`);
			continue;
		}

		if has_auc {
			if my_lots_count <= 0 { continue; }

			let count = usable_count(item);
			if count <= 0 { continue; }

			let price = get_average_price(profile, item.id) * (100 - config.well.auc_discount) / 100;
			auc_item(item.id, price, count);
			my_lots_count -= 1;

			info(`Предмет ${name} (${count} шт) выставлен на аукцион за ${price * count} золота`);
		}
	}
}