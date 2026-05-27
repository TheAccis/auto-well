export const TownTarget = #{
	Tawern: 0,
	Hunters: 1,
};

fn need_hunters(config, state) {
	let limits = config.well.limits;
	let trophies = state.get("trophies").or(0);
	let hunter_loot = state.get("hunter-loot").or(0);
	let free_slots = state.get("free-slots").or(99);
	let quest_exists = state.get("quest-exists");

	let t = trophies > limits.trophies && limits.trophies > 0;
	let l = free_slots <= limits.free_slots && hunter_loot > 0;

	if quest_exists != () { t || l || !quest_exists }
	else { t || l }
}

fn compute_target(config, profile, state) {
	if food_ready(profile) { 0 }        // Tawern
	else if need_hunters(config, state) { 1 } // Hunters
	else { () }
}

fn get_target(config, state) {
	state.get("town-target")
}

fn lock_target(config, profile, state) {
	let t = compute_target(config, profile, state);
	state.set("town-target", t);
	t
}

fn unlock_target(state) {
	state.set("town-target", ());
}