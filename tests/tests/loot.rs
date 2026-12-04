//! Picking up the drop of an own kill (`Bot::pick_up_nearby`, used by the playerbots). Lockstep v6, seconds. Needs `FLYFF_RESOURCE` and
//! `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, bail};
use flyff_e2e::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::time::Duration;

#[test]
fn pick_up_own_drop() {
    run_test(150, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "level Mercenary 20", 30).await?;
    let (w, x, z) = rig.find("Aibatt").await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
    b.wait_until(Duration::from_secs(30), |b| {
        b.world_ready() && !monsters_in_view(b).is_empty()
    })
    .await?;
    for kill in 0..40 {
        let Some(m) = monsters_in_view(&b)
            .into_iter()
            .find(|m| m.killable && !m.flying && m.dist < 40.0)
        else {
            b.run_frames(120).await?;
            continue;
        };
        let out = b
            .attack_until_dead(m.id, m.pos, AttackOpts::melee())
            .await?;
        let f0 = b.frame();
        while b.frame() < f0 + 180 && b.ground_items_within(8.0).is_empty() {
            b.run_frames(1).await?;
        }
        println!("first item after {} frames", b.frame() - f0);
        let near = b.ground_items_within(8.0);
        println!(
            "kill {kill}: killed {} at {:?}, items within 8 m: {near:?}",
            out.killed, out.last_pos
        );
        if near.is_empty() {
            continue;
        }
        let f0 = b.frame();
        let r = b.pick_up_nearby(8.0, 3).await?;
        println!("pick-up in {} frames: {:?}", b.frame() - f0, r.picks);
        if r.picked() > 0 {
            return Ok(());
        }
        bail!(
            "a drop lay next to the bot and was not picked up: {:?}\nlast messages: {:?}",
            r.picks,
            b.message_log().iter().rev().take(20).collect::<Vec<_>>()
        );
    }
    bail!("no drop in 40 kills")
}

/// The answer of `IncStatLevel` (`SetStatLevel`) brings the remaining stat points: a playerbot that spends them stops at 0 (it sent hundreds
/// before the bot read the answer).
#[test]
fn stat_point_answer() {
    run_test(60, stat_point()).unwrap();
}

async fn stat_point() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "level Vagrant 5", 60).await?;
    let before = b.fight().vitals.gp;
    anyhow::ensure!(before > 0, "no stat points at level 5: {before}");
    b.send(flyff_proto::pb::IncStatLevel { stat_id: 100 });
    b.run_frames(30).await?;
    let after = b.fight().vitals.gp;
    anyhow::ensure!(
        after == before - 1,
        "stat points {before} -> {after} after one IncStatLevel"
    );
    Ok(())
}
