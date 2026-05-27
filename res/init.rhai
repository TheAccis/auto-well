state.set("enabled", true);
state.set("total-duration", timestamp());
state.set("duration", timestamp());

// ---

let inv = profile.get_inventory();
state.set("start-inventory", inv);

let mappings = [
	#{ key: "traumas",		triggers: ["травмы"] },
	#{ key: "free-slots",	triggers: ["свободное место"] },
	#{ key: "trophies",		triggers: ["трофеи"] },
	#{ key: "meat-food",	triggers: ["кусок мяса"] },
	#{ key: "fish-food",	triggers: ["сырая рыба"] },
	#{ key: "water",		triggers: ["первозданная вода"] },
	#{ key: "hunter-loot",	triggers: [
		"звериная кожа",
		"оленье копыто",
		"оленье ухо",
		"шкура зверя",
		"шкура оленя",
		"глаз",
		"клык",
	] },
];

for item in inv {
	for m in mappings {
		if m.triggers.contains(item.name) {
			let prev = state.get(m.key);
			let count = if prev == () { item.count } else { prev + item.count };
			state.set(m.key, count);
		}
	}
}

// ---

let tools = inv.find(|i| i.name == "инструменты собирателя") != ();
state.set("collectors-tools", tools);

// ---

info("-----");
info("Авто-колодец запущен.");
info("-----");