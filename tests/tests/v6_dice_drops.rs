//! The 2006 Power Dice and element cards in the drop tables (`gameplay.v6_dice`; `flyff_data::v6_drops`, the plan of
//! 2026-12-12). On the v6 profile the January 2006 data has them itself; on V15's data (`FLYFF_BOT_PROFILE=v15`) the
//! switch appends them by rank and element. Either way a monster has each line once, at the 2006 rate.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME` (or the V15 variables); `-- --nocapture` prints what dropped.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use anyhow::ensure;
use flyff_e2e::rig::{Rig, gm, run_test};
use std::time::Duration;

const MI_AIBATT1: u32 = 20;
const MI_AIBATT4: u32 = 23;
const DIE_FOUR: u32 = 3229;
const DIE_TWELVE: u32 = 3233;

fn switch(on: bool) -> (String, toml::Value) {
    ("gameplay.v6_dice".to_owned(), toml::Value::Boolean(on))
}

/// The dice lines of `mover`: `(die, probability)`.
fn dice_of(data: &flyff_data::GameData, mover: u32) -> Vec<(u32, u32)> {
    data.movers
        .get(mover)
        .unwrap()
        .ex
        .drops
        .items
        .iter()
        .filter(|d| (DIE_FOUR..=DIE_TWELVE).contains(&d.item))
        .map(|d| (d.item, d.probability))
        .collect()
}

/// Aibatt (an ordinary wind monster) and Giant Aibatt have the 2006 dice, each once.
#[test]
fn the_dice_are_in_the_tables_once() {
    run_test(60, async {
        let rig = Rig::v6_with(1, 1, |o| o.config_overrides.push(switch(true))).await?;
        let data = rig.server.game_data();
        let small = dice_of(&data, MI_AIBATT1);
        let giant = dice_of(&data, MI_AIBATT4);
        println!("Aibatt {small:?}\nGiant Aibatt {giant:?}");
        ensure!(
            small
                == [
                    (3232, 300_000),
                    (3231, 1_000_000),
                    (3230, 1_000_000),
                    (3229, 5_000_000)
                ],
            "Aibatt: {small:?}"
        );
        ensure!(
            giant
                == [
                    (3233, 12_500),
                    (3232, 75_000),
                    (3231, 1_875_000),
                    (3230, 1_000_000),
                    (3229, 5_000_000)
                ],
            "Giant Aibatt: {giant:?}"
        );
        Ok(())
    })
    .unwrap();
}

/// V15's data without the switch: no die drops (V15 unchanged). Only on V15's data: the 2006 data has them anyway.
#[test]
fn v15_without_the_switch_has_none() {
    if !Rig::on_v15() {
        return;
    }
    run_test(60, async {
        let rig = Rig::v6_with(1, 1, |o| o.config_overrides.push(switch(false))).await?;
        let data = rig.server.game_data();
        let n = data
            .movers
            .values()
            .filter(|m| {
                m.ex.drops
                    .items
                    .iter()
                    .any(|d| (DIE_FOUR..=DIE_TWELVE).contains(&d.item))
            })
            .count();
        ensure!(n == 0, "{n} monsters drop dice without the switch");
        Ok(())
    })
    .unwrap();
}

/// A player kills Giant Aibatts with `rates.piece_drop` 300 (Die 4: 5 000 000 of 3 000 000 000 x 300 = half the kills):
/// a Power Die lies among the drops.
#[test]
fn a_giant_drops_dice() {
    run_test(120, async {
        let rig = Rig::v6_with(1, 1, |o| {
            o.config_overrides.extend([
                switch(true),
                ("rates.piece_drop".to_owned(), toml::Value::Float(300.0)),
            ]);
        })
        .await?;
        let mut b = rig.bot(0).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level JOB_KNIGHT 30", 30).await?;
        gm(&mut b, "undying", 10).await?;
        // `/aroundkill` kills with a weapon in hand and `/onekill`
        gm(&mut b, "createitem 21 1", 30).await?;
        let sword = b.items().find(21).expect("the Wooden Sword").obj_id();
        b.equip(sword).await?;
        gm(&mut b, "onekill", 10).await?;
        for _ in 0..6 {
            gm(&mut b, &format!("cn {MI_AIBATT4} 1"), 20).await?;
            b.run_frames(30).await?;
            gm(&mut b, "aroundkill", 20).await?;
            b.run_frames(120).await?;
            b.pick_up_nearby(20.0, 10).await?;
            b.run_frames(30).await?;
        }
        let dice: Vec<u32> = b
            .items()
            .bag()
            .into_iter()
            .map(|(_, it)| it.item_id())
            .filter(|id| (DIE_FOUR..=DIE_TWELVE).contains(id))
            .collect();
        println!("dice picked up: {dice:?}");
        ensure!(!dice.is_empty(), "no Power Die from six Giant Aibatts");
        Ok(())
    })
    .unwrap();
}
