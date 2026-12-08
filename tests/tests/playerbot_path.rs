//! The playerbots' pathfinding (`flyff_bot::playerbots::path`) in Flaris, where the first bots ran against the town's fence: for goals 40 m
//! around the start whose straight line is blocked, a path is found and walked to the end. Lockstep v6, seconds. Needs `FLYFF_RESOURCE` and
//! `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::monsters_in_view;
use flyff_bot::playerbots::brain::approach;
use flyff_bot::playerbots::path::{find_path, line_clear};
use flyff_e2e::bot::WalkMode;
use flyff_e2e::rig::{Rig, run_test};
use flyff_sim::num::Vec3;
use std::time::Instant;

#[test]
fn around_the_fence() {
    run_test(120, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 0).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let home = b.pos().unwrap();
    let (mut blocked, mut walked) = (0, 0);
    for k in 0..16 {
        let a = k as f32 / 16.0 * std::f32::consts::TAU;
        let goal = Vec3::new(home.x + a.cos() * 40.0, home.y, home.z + a.sin() * 40.0);
        let start = b.pos().unwrap();
        if line_clear(&b.world().sim, start, goal) {
            continue;
        }
        blocked += 1;
        let t = Instant::now();
        let path = find_path(&b.world().sim, start, goal);
        let ms = t.elapsed().as_millis();
        let Some(pts) = path else {
            println!("direction {k}: blocked, no path ({ms} ms)");
            continue;
        };
        println!(
            "direction {k}: blocked, path of {} points ({ms} ms) from {start:?}",
            pts.len()
        );
        let mut ok = true;
        for (i, p) in pts.iter().enumerate() {
            if let Err(e) = b.walk_to(*p, WalkMode::Click, 1.5).await {
                println!("  waypoint {i} {p:?}: {e}");
                ok = false;
                break;
            }
        }
        let end = b.pos().unwrap();
        let d = ((end.x - goal.x).powi(2) + (end.z - goal.z).powi(2)).sqrt();
        println!("  walked: {ok}, {d:.1} m from the goal");
        ensure!(
            ok && d < 3.0,
            "direction {k}: the path {pts:?} was not walkable (stopped at {end:?})"
        );
        walked += 1;
        // back to the start for the next direction
        if let Some(back) = find_path(&b.world().sim, end, home) {
            for p in back {
                let _ = b.walk_to(p, WalkMode::Click, 1.5).await;
            }
        }
    }
    println!("{blocked} of 16 directions blocked in a straight line, {walked} walked around");
    ensure!(
        blocked > 0,
        "no blocked direction around the start: the test proves nothing here"
    );
    ensure!(
        walked * 4 >= blocked * 3,
        "only {walked} of {blocked} blocked directions walked around"
    );
    Ok(())
}

/// A monster seen through the town fence (the user's third look, 2026-12-04: bots pressed against the fence beside the Guardian): the
/// brain's `approach` walks around it, after which a straight walk reaches the monster. Town critters count too (only the geometry is
/// tested). 2026-12-04: 21 of 21 approached monsters reached, 2 of 23 without a way.
#[test]
fn monsters_behind_the_fence() {
    run_test(240, behind_the_fence()).unwrap();
}

async fn behind_the_fence() -> Result<()> {
    let rig = Rig::v6(1, 0).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let home = b.pos().unwrap();
    let (mut tried, mut reached, mut none) = (0, 0, 0);
    // spots around the start, 25 and 45 m out
    for k in 0..24 {
        let a = k as f32 / 12.0 * std::f32::consts::TAU;
        let r = if k < 12 { 25.0 } else { 45.0 };
        let spot = Vec3::new(home.x + a.cos() * r, home.y, home.z + a.sin() * r);
        let Some(start) = b.pos() else { continue };
        let Some(pts) = find_path(&b.world().sim, start, spot) else {
            continue;
        };
        let mut ok = true;
        for p in pts {
            if b.walk_to(p, WalkMode::Click, 1.5).await.is_err() {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let here = b.pos().unwrap();
        let behind: Vec<_> = monsters_in_view(&b)
            .into_iter()
            .filter(|m| !m.flying && m.dist < 70.0 && !line_clear(&b.world().sim, here, m.pos))
            .take(2)
            .collect();
        for m in behind {
            tried += 1;
            let t = Instant::now();
            let found = approach(&mut b, m.pos).await?;
            let ms = t.elapsed().as_millis();
            let Some(now) = b.world().pos_of(m.id) else {
                println!("spot {k}: monster {} gone", m.id);
                continue;
            };
            if !found {
                none += 1;
                println!(
                    "spot {k}: monster {} at {:.0} m: no way ({ms} ms)",
                    m.id, m.dist
                );
                continue;
            }
            let w = b.walk_to(now, WalkMode::Click, 3.0).await;
            println!(
                "spot {k}: monster {} at {:.0} m: approach {ms} ms, then straight: {}",
                m.id,
                m.dist,
                if w.is_ok() { "reached" } else { "stuck" }
            );
            if w.is_ok() {
                reached += 1;
            }
            // back home for the next spot
            if let Some(start) = b.pos()
                && let Some(back) = find_path(&b.world().sim, start, home)
            {
                for p in back {
                    let _ = b.walk_to(p, WalkMode::Click, 1.5).await;
                }
            }
            break;
        }
    }
    println!("{tried} monsters behind an obstacle tried, {reached} reached, {none} without a way");
    ensure!(
        tried > 0,
        "no monster behind an obstacle seen: the test proves nothing here"
    );
    ensure!(
        reached * 10 >= (tried - none) * 9,
        "only {reached} of {} approached monsters reached",
        tried - none
    );
    Ok(())
}

/// Six of the user's bots stood at (6975, 3357) for good (session 31): there the pathfinder reads the ground of an object
/// 1.1 m above the bot's feet and finds no step out in any direction, while the mover walks out freely. The brain waited for a
/// path and never walked; their characters were saved there, so every login froze them again. Now a bot without a path walks
/// straight anyway: grinding from that spot, it must leave it.
#[test]
fn out_of_a_misread_spot() {
    run_test(120, misread_spot()).unwrap();
}

async fn misread_spot() -> Result<()> {
    use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Wits, grind};
    use flyff_bot::playerbots::hunting::{GroundUse, HuntingTable};
    use flyff_bot::playerbots::names::personality;
    use flyff_e2e::rig::gm;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    b.expect_teleport();
    gm(&mut b, "teleport 1 6975 3357", 60).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let spot = b.pos().unwrap();
    // the spot as found: no path in any direction (else the test proves nothing)
    let open = (0..8).any(|k| {
        let a = k as f32 / 8.0 * std::f32::consts::TAU;
        let g = Vec3::new(spot.x + a.cos() * 30.0, spot.y, spot.z + a.sin() * 30.0);
        find_path(&b.world().sim, spot, g).is_some()
    });
    ensure!(
        !open,
        "the pathfinder now finds a way out of {spot:?}: the test proves nothing here"
    );
    let (map, claims, stats, stop) = (
        HuntingMap::default(),
        Claims::default(),
        BrainStats::default(),
        AtomicBool::new(false),
    );
    let (table, crowd) = (HuntingTable::default(), GroundUse::default());
    let wits = Wits {
        kit_level: 0,
        fashion: false,
        party_chatter: 100,
        gate: None,
        map: &map,
        claims: &claims,
        stats: &stats,
        table: &table,
        crowd: &crowd,
        job_changes: false,
        shops: None,
        party_rules: None,
    };
    let brain = grind(&mut b, 3, personality(3), &wits, &stop, &|_| ());
    let _ = tokio::time::timeout(Duration::from_secs(20), brain).await;
    let end = b.pos().unwrap();
    let moved = ((end.x - spot.x).powi(2) + (end.z - spot.z).powi(2)).sqrt();
    println!("from {spot:?} to {end:?}: {moved:.1} m");
    ensure!(moved > 10.0, "the bot stayed at {spot:?} (now {end:?})");
    Ok(())
}
