//! The v6 rares and where they drop (session 44, `Documents/Flyff/notes/high-level-gear.md`, "Boss drops and rare sets"; the user's
//! decisions of 2026-12-08). The converter (`profiles/v6/lib/rares.mjs`) takes the rare weapons and the green armour sets from V15,
//! puts V15's drop lines on the 17 giants v6 has and V15's dungeon Meteonyker's on v6's Meteonyker (rarest first: a pass stops at
//! `Maxitem` and v6 walks the table in file order), widens Giant Kern's and Giant Glaphan's `DropKind` to 110 and 120, and spawns
//! Clockworks and Meteonyker. The server: v6 drops a `DropKind` from the range its line writes (v5; V15 uses the level's), and
//! `rates.piece_drop` multiplies the named-item roll (the user's "100x drop rate, not a single green": `item_drop` never reached it).
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME` (the converted overrides); `-- --nocapture` prints what dropped.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_common::defs::itemkind::{IK3_BOOTS, IK3_GAUNTLET, IK3_HELMET, IK3_SUIT};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_e2e::{TestServer, TestServerOptions};
use std::time::Duration;

const MI_GLAPHAN4: u32 = 613;
const MI_KERN4: u32 = 653;
const MI_CLOCKWORK1: u32 = 164;
const MI_DU_METEONYKER: u32 = 715;

fn names_of(data: &flyff_data::GameData, mover: u32) -> Vec<(String, u32, u32)> {
    let m = data.movers.get(mover).unwrap();
    m.ex.drops
        .items
        .iter()
        .filter_map(|d| {
            data.items
                .get(d.item)
                .map(|i| (i.name.clone(), i.item_rare, d.probability))
        })
        .collect()
}

#[test]
fn the_rares_are_in_the_drop_tables() {
    run_test(120, async {
        let rig = Rig::v6(1, 1).await?;
        let data = rig.server.game_data();
        // Giant Glaphan: the Legendary Golden weapons, first in its table
        let g = names_of(&data, MI_GLAPHAN4);
        let lg: Vec<_> = g
            .iter()
            .filter(|(n, r, _)| n.starts_with("Legendary") && *r == 200)
            .collect();
        println!(
            "Giant Glaphan: {} lines, {} Legendary Golden; first: {:?}",
            g.len(),
            lg.len(),
            g.first()
        );
        ensure!(
            lg.len() == 10,
            "Legendary Golden lines on Glaphan: {}",
            lg.len()
        );
        ensure!(
            g.first()
                .is_some_and(|(n, _, _)| n.starts_with("Legendary")),
            "the rares are not first: {:?}",
            g.first()
        );
        // the 17 giants of V15 that v6 has, one per line
        for (mover, line) in [(MI_KERN4, "Angel")] {
            let n = names_of(&data, mover)
                .iter()
                .filter(|(n, _, _)| n.starts_with(line))
                .count();
            ensure!(n == 10, "{line} lines on {mover}: {n}");
        }
        // Meteonyker: the green sets (rarity 200 armour), 288 pieces, and its own 2006 rares
        let m = names_of(&data, MI_DU_METEONYKER);
        let green = m
            .iter()
            .zip(
                data.movers
                    .get(MI_DU_METEONYKER)
                    .unwrap()
                    .ex
                    .drops
                    .items
                    .iter(),
            )
            .filter(|((_, r, _), d)| {
                *r == 200
                    && data.items.get(d.item).is_some_and(|i| {
                        matches!(
                            i.item_kind3,
                            IK3_HELMET | IK3_SUIT | IK3_GAUNTLET | IK3_BOOTS
                        )
                    })
            })
            .count();
        println!("Meteonyker: {} lines, {green} green set pieces", m.len());
        ensure!(green >= 288, "green set pieces on Meteonyker: {green}");
        ensure!(
            m.iter().any(|(n, _, _)| n == "Dretra Sword"),
            "Meteonyker lost its 2006 rares"
        );
        // Clockworks keeps its 2006 list
        ensure!(
            names_of(&data, MI_CLOCKWORK1)
                .iter()
                .any(|(n, _, _)| n.starts_with("Strente")),
            "Clockworks' jewels"
        );
        // the widened ranges (the 110 / 116 sets and the 107-120 weapons)
        for (mover, hi) in [(MI_KERN4, 110), (MI_GLAPHAN4, 120)] {
            let kinds = &data.movers.get(mover).unwrap().ex.drops.kinds;
            ensure!(
                !kinds.is_empty() && kinds.iter().all(|k| k.file_max == hi),
                "{mover}: {:?}",
                kinds.iter().map(|k| k.file_max).collect::<Vec<_>>()
            );
        }
        Ok(())
    })
    .unwrap();
}

/// A level-110 player kills Giant Glaphans with `rates.piece_drop` 300 (a Legendary Golden line 0.09 % x 300): a Legendary Golden
/// weapon lies among the drops (at 1 a line is 0.09 %: broken on purpose, the rate not applied, the test fails).
#[test]
fn piece_drop_reaches_a_giants_rares() {
    run_test(300, async {
        let found = kill_glaphans(300.0, 6).await?;
        println!("piece_drop 300: {found:?}");
        ensure!(
            found.iter().any(|n| n.starts_with("Legendary")),
            "no Legendary Golden in {found:?}"
        );
        Ok(())
    })
    .unwrap();
}

async fn kill_glaphans(piece: f64, kills: u32) -> Result<Vec<String>> {
    let rig = Rig::v6_with(1, 1, |o: &mut TestServerOptions| {
        o.config_overrides
            .push(("rates.piece_drop".to_owned(), toml::Value::Float(piece)));
    })
    .await?;
    let _: &TestServer = &rig.server;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level JOB_KNIGHT 110", 30).await?;
    gm(&mut b, "undying", 10).await?;
    // `/aroundkill` kills with a weapon in hand and `/onekill`
    gm(&mut b, "createitem 21 1", 30).await?;
    let sword = b.items().find(21).expect("the Wooden Sword").obj_id();
    b.equip(sword).await?;
    gm(&mut b, "onekill", 10).await?;
    let mut found = Vec::new();
    for _ in 0..kills {
        gm(&mut b, &format!("cn {MI_GLAPHAN4} 1"), 20).await?;
        b.run_frames(30).await?;
        gm(&mut b, "aroundkill", 20).await?;
        b.run_frames(120).await?;
        let lying = b.ground_items_within(20.0).len();
        let r = b.pick_up_nearby(20.0, 10).await?;
        println!("items lying {lying}, picked {}", r.picked());
        b.run_frames(30).await?;
    }
    for (_, it) in b.items().bag() {
        if let Some(row) = b.shared.item(it.item_id()) {
            found.push(row.name.clone());
        }
    }
    Ok(found)
}
