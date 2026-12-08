//! Flight for the playerbots (the user's choice, 2026-12-06: long trips fly, the teleport is the fallback). Step 1: a bot boards a
//! Hover Board in Flaris, flies to the Fefern grounds (~800 m, over the cliffs the walkers climb) and lands there. Lockstep v6.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the flight.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::ShopAccess;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// `II_RID_RID_BOR_HOVER` (level 15, 3,000 penya; flying itself needs level 20, the flight level).
const HOVER_BOARD: u32 = 5101;
/// The middle of the Fefern grounds (the hunting table).
const FEFERNS: (f32, f32) = (7232.0, 4113.0);

#[test]
fn the_brain_flies_to_a_far_ground() {
    run_test(240, brain(30_000)).unwrap();
}

#[test]
fn without_a_ride_the_brain_teleports() {
    run_test(240, brain(0)).unwrap();
}

/// A level-20 Mercenary in Flaris with `gold`: it buys a ride and flies to its hunting ground (~800 m), or, with no penya for one,
/// is teleported there; either way it then stands on the ground in its ground.
async fn brain(gold: u32) -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Mercenary 20", 30).await?;
    if gold > 0 {
        gm(&mut b, &format!("getgold {gold}"), 30).await?;
    }
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == Archetype::Blade && p.kind == Kind::Casual)
        .unwrap();
    let (map, claims, crowd, stats, stop) = (
        HuntingMap::default(),
        Claims::default(),
        GroundUse::default(),
        BrainStats::default(),
        AtomicBool::new(false),
    );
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
        shops: Some(&access),
        party_rules: None,
    };
    let none = |_: &Status| ();
    let start = b.pos().unwrap();
    let travelled = || {
        stats.ground_flights.load(Ordering::Relaxed)
            + stats.ground_teleports.load(Ordering::Relaxed)
    };
    let _ = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            // long enough for a whole flight (~100 s of game time): a brain cut off in the air lands and starts over
            let _ = tokio::time::timeout(
                Duration::from_secs(20),
                grind(&mut b, 1, p, &wits, &stop, &none),
            )
            .await;
            if travelled() > 0 && stats.kills.load(Ordering::Relaxed) > 0 {
                break;
            }
        }
    })
    .await;
    let at = b.pos().unwrap();
    let land = b.world().sim.land_height(at.x, at.z);
    let ground = table
        .grounds
        .iter()
        .find(|g| g.area.contains(at, 40.0))
        .map(|g| (g.name.clone(), g.level));
    println!(
        "gold {gold}: flights {}, failed {}, teleports {}, kills {}, deaths {}; {:.0} m from the start, at ({:.0}, {:.0}, {:.0}), land {land:.0}, flying {}; ground {ground:?}; shops {:?}",
        stats.ground_flights.load(Ordering::Relaxed),
        stats.ground_flights_failed.load(Ordering::Relaxed),
        stats.ground_teleports.load(Ordering::Relaxed),
        stats.kills.load(Ordering::Relaxed),
        stats.deaths.load(Ordering::Relaxed),
        (at.x - start.x).hypot(at.z - start.z),
        at.x,
        at.y,
        at.z,
        b.flying(),
        stats.shop_log.lock().unwrap()
    );
    if gold > 0 {
        ensure!(
            stats.ground_flights.load(Ordering::Relaxed) >= 1,
            "it did not fly"
        );
    } else {
        ensure!(
            stats.ground_teleports.load(Ordering::Relaxed) >= 1,
            "it was not teleported"
        );
    }
    ensure!(!b.flying(), "still in the air");
    ensure!(
        (at.y - land).abs() < 3.0,
        "not on the ground: y {:.0}, land {land:.0}",
        at.y
    );
    ensure!(ground.is_some(), "not in a hunting ground");
    ensure!(stats.kills.load(Ordering::Relaxed) > 0, "no kill there");
    Ok(())
}

#[test]
fn a_bot_flies_to_the_feferns() {
    run_test(240, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Mercenary 20", 30).await?;
    gm(&mut b, &format!("createitem {HOVER_BOARD} 1"), 20).await?;
    let board = b.items().find(HOVER_BOARD).map(|it| it.obj_id()).unwrap();
    let from = b.pos().unwrap();
    let to = Vec3::new(FEFERNS.0, 0.0, FEFERNS.1);
    let f0 = b.frame();
    let r =
        flyff_bot::playerbots::travel::fly_over(&mut b, board, to, &AtomicBool::new(false)).await?;
    let at = b.pos().unwrap();
    let off = (at.x - FEFERNS.0).hypot(at.z - FEFERNS.1);
    let land = b.world().sim.land_height(at.x, at.z);
    println!(
        "from ({:.0}, {:.0}, {:.0}): {r:?} in {:.0} s; at ({:.0}, {:.0}, {:.0}), land {land:.0}, {off:.1} m from the middle",
        from.x,
        from.y,
        from.z,
        (b.frame() - f0) as f64 / 60.0,
        at.x,
        at.y,
        at.z
    );
    ensure!(r.is_ok(), "the flight failed: {r:?}");
    ensure!(!b.flying(), "still flying");
    ensure!(off < 10.0, "landed {off:.0} m off");
    // standing (on the land or on an object of it): no longer falling
    b.run_frames(60).await?;
    let later = b.pos().unwrap();
    println!("a second later y {:.1}", later.y);
    ensure!((later.y - at.y).abs() < 0.5, "still falling");
    Ok(())
}
