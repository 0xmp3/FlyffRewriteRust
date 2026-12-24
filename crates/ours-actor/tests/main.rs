//! ours-actor's integration tests, ONE binary (`all`, issue #34): every file in `tests/` is a module of it, so
//! cargo links the server once instead of once per file. The files share `common/` (`start()`: a VS19 test
//! server; `must`).
//!
//! One file's tests: `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^<file>::/)'` (the test
//! names start with the file's name, e.g. `actor_core::`); `tools/ci/data_tests.py -t <file>` does the same.
//! A new test file: add its `mod` line here (`autotests = false` in Cargo.toml: cargo no longer finds it alone).

mod common;

mod actor_core;
mod arrows;
mod bot_commands;
mod buff_rules;
mod campus;
mod collecting;
mod combat;
mod couples;
mod death_revival;
mod define_drift;
mod eat_pet_retail;
mod economy;
mod events_games;
mod events_lua;
mod guild_combat_1to1;
mod guild_siege;
mod guild_siege_fight;
mod guild_war;
mod guilds;
mod honor_friends;
mod housing;
mod instance_dungeons;
mod item_sweep;
mod items;
mod job_chains;
mod live_ready;
mod login_state;
mod lord;
mod many_players;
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
mod rainbow_race;
mod rejoin;
mod retail_defaults;
mod secret_room;
mod shop_chat;
mod shop_sweep;
mod skill_sweep;
mod stats;
mod stun;
mod tax;
mod time_skip;
mod upgrade;
mod upgrade_full;
mod v15_rules;
mod v15_systems;
mod worn_removed;

/// Every file in `tests/` is a `mod` of this binary: with `autotests = false` cargo never finds a file alone, so a
/// file without its line compiles nowhere and its tests silently never run (`events_lua` and `guild_siege_fight`,
/// merged after #34 in the old per-file layout, did not run until #39 caught it).
#[test]
fn every_test_file_is_a_module() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let main = std::fs::read_to_string(dir.join("main.rs")).expect("main.rs");
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("tests/") {
        let path = entry.expect("entry").path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.extension().is_some_and(|e| e == "rs")
            && stem != "main"
            && !main.contains(&format!("\nmod {stem};"))
        {
            missing.push(stem.to_owned());
        }
    }
    assert!(
        missing.is_empty(),
        "tests/ files with no `mod` line in main.rs (they never run): {missing:?}"
    );
}
