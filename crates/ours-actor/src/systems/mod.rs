//! One module per game system. Each has typed functions (what tests call) and a `register` that adds its verbs to
//! a [`Registry`]. New systems (collecting, dice upgrading ...) are new modules plus one line in
//! [`register_all`].
//!
//! Step 1 has what the Mercenary job chain needs: `gm`, `travel`, `npc`, `combat`. Step 2 adds movement, items,
//! stats, party, upgrade, shop, trade and chat (`notes\harness-basics-plan.md`).

use crate::verbs::Registry;

pub mod chat;
pub mod combat;
pub mod gm;
pub mod items;
pub mod movement;
pub mod npc;
pub mod party;
pub mod presets;
pub mod shop;
pub mod stats;
pub mod trade;
pub mod travel;
pub mod upgrade;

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
    trade::register(r);
    upgrade::register(r);
    shop::register(r);
    chat::register(r);
    presets::register(r);
}
