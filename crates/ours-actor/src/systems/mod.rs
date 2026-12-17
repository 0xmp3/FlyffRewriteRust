//! One module per game system. Each has typed functions (what tests call) and a `register` that adds its verbs to
//! a [`Registry`]. New systems (collecting, dice upgrading ...) are new modules plus one line in
//! [`register_all`].
//!
//! Step 1 has what the Mercenary job chain needs: `gm`, `travel`, `npc`, `combat`. Step 2 adds movement, items,
//! stats, party, upgrade, shop, trade and chat (`notes\harness-basics-plan.md`).

use crate::actor::{Actor, Event};
use crate::verbs::Registry;

pub mod campus;
pub mod chat;
pub mod combat;
pub mod friends;
pub mod gm;
pub mod items;
pub mod movement;
pub mod npc;
pub mod party;
pub mod presets;
pub mod quests;
pub mod shop;
pub mod stats;
pub mod trade;
pub mod travel;
pub mod upgrade;
pub mod world;

/// Folds one arriving event into the modules' own state (called by `Actor::drain` before the event enters the
/// log, which is a ring and forgets): the bag ([`items::held`]) and the skill slots ([`combat::skill_slots`]). A
/// module whose state must outlive the ring adds its line here.
pub fn observe(a: &mut Actor<'_>, e: &Event) {
    items::observe(a, e);
    combat::observe(a, e);
    stats::observe(a, e);
    party::observe(a, e);
    campus::observe(a, e);
    friends::observe(a, e);
    world::fold(a, e);
    // after the view: a speaker who spawned in the same batch is named
    chat::fold(a, e);
}

/// Registers every system's verbs.
pub fn register_all(r: &mut Registry) {
    gm::register(r);
    movement::register(r);
    travel::register(r);
    npc::register(r);
    combat::register(r);
    stats::register(r);
    items::register(r);
    party::register(r);
    campus::register(r);
    friends::register(r);
    trade::register(r);
    upgrade::register(r);
    shop::register(r);
    chat::register(r);
    presets::register(r);
    quests::register(r);
    world::register(r);
}
