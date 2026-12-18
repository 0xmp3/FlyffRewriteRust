//! ours-actor's integration tests, ONE binary (`all`, issue #34): every file in `tests/` is a module of it, so
//! cargo links the server once instead of once per file. The files share `common/` (`start()`: a VS19 test
//! server; `must`).
//!
//! One file's tests: `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^<file>::/)'` (the test
//! names start with the file's name, e.g. `actor_core::`); `tools/ci/data_tests.py -t <file>` does the same.
//! A new test file: add its `mod` line here (`autotests = false` in Cargo.toml: cargo no longer finds it alone).

mod common;

mod actor_core;
mod buff_rules;
mod campus;
mod combat;
mod couples;
mod death_revival;
mod define_drift;
mod eat_pet_retail;
mod economy;
mod guild_siege;
mod guild_war;
mod guilds;
mod honor_friends;
mod housing;
mod instance_dungeons;
mod item_sweep;
mod items;
mod job_chains;
mod live_ready;
mod lord;
mod monster_sweep;
mod movement;
mod npc_sweep;
mod party_full;
mod party_trade;
mod persistence;
mod pets;
mod presets;
mod pvp_karma;
mod quest_batch;
mod quest_items;
mod rejoin;
mod retail_defaults;
mod shop_chat;
mod shop_sweep;
mod skill_sweep;
mod stats;
mod tax;
mod time_skip;
mod upgrade;
mod upgrade_full;
mod v15_rules;
mod v15_systems;
