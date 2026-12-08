//! The playerbots' Blinkwings (session 38, `flyff_bot::playerbots::travel`; the user's choice of 2026-12-06: real wings, few of them).
//! A shop trip from a field ~500 m out of Flaris flies to town with a Town Blinkwing and tops the stack up; a level-25 bot on Flaris
//! (its grounds end at 20) buys a Blinkwing of Saint Morning, flies there and hunts there. Lockstep v6.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the wings and the steps.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::{GroundUse, MADRIGAL};
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::{Me, ShopAccess, WING_LOW, visit};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn town_wing_on_a_shop_trip() {
    run_test(240, town_wing()).unwrap();
}

#[test]
fn outlevelled_flaris_flies_to_saint_morning() {
    run_test(240, saint_morning()).unwrap();
}

async fn town_wing() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let table = rig.server.hunting_table();
    for w in &table.wings {
        println!("wing {w:?}");
    }
    let wing = table.town_wing().expect("no town wing for sale").item;
    ensure!(
        table.wings.iter().any(|w| w.to.is_some() && w.region == 2),
        "no wing to Saint Morning"
    );
    gm(&mut b, "level Mercenary 15", 30).await?;
    gm(&mut b, "getgold 30000", 30).await?;
    gm(&mut b, &format!("createitem {wing} 2"), 20).await?;
    // the Peakyturtles, about 500 m west of Flaris's shops
    gm(&mut b, "teleport 1 6574 3648", 60).await?;
    b.wait_until(Duration::from_secs(15), |b| {
        b.world_ready() && b.pos().is_some_and(|p| (p.x - 6574.0).abs() < 10.0)
    })
    .await?;
    let home = b.pos().unwrap();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == Archetype::Blade && p.kind == Kind::Casual)
        .unwrap();
    let me = Me {
        level: 15,
        sex: b.config().character.sex,
        job: u32::try_from(b.skills().job).unwrap_or(0),
        archetype: p.archetype,
        hp_max: b.fight().vitals.hp_max_seen.max(1),
    };
    let trip = visit(&mut b, &access, me, Some(wing)).await?;
    let pos = b.pos().unwrap();
    let wings = b.items().count_of(wing);
    println!(
        "{trip:?}; town wings now {wings}; {:.1} m from home",
        (pos.x - home.x).hypot(pos.z - home.z)
    );
    ensure!(trip.winged, "it did not fly to town: {trip:?}");
    ensure!(trip.failed.is_none(), "the trip failed: {trip:?}");
    ensure!(wings >= WING_LOW, "the town wings were not topped up: {wings}");
    ensure!(
        (pos.x - home.x).hypot(pos.z - home.z) < 8.0,
        "not back where it stood"
    );
    Ok(())
}

async fn saint_morning() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Mercenary 25", 30).await?;
    gm(&mut b, "getgold 30000", 30).await?;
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
    println!(
        "starts on {:?}",
        table.continent_of(MADRIGAL, start).map(|r| &r.name)
    );
    let _ = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let r = tokio::time::timeout(
                Duration::from_secs(2),
                grind(&mut b, 1, p, &wits, &stop, &none),
            )
            .await;
            if stats.continent_moves.load(Ordering::Relaxed) > 0
                || stats.travel_failed.load(Ordering::Relaxed) > 0
                || matches!(r, Ok(Err(_)))
            {
                break;
            }
        }
    })
    .await;
    let pos = b.pos().unwrap();
    let on = table.continent_of(MADRIGAL, pos).map(|r| r.name.clone());
    println!(
        "moves {}, failed {}, log {:?}; now at ({:.0}, {:.0}) on {on:?}; penya {}",
        stats.continent_moves.load(Ordering::Relaxed),
        stats.travel_failed.load(Ordering::Relaxed),
        stats.travel_log.lock().unwrap(),
        pos.x,
        pos.z,
        b.items().gold()
    );
    ensure!(
        stats.continent_moves.load(Ordering::Relaxed) == 1,
        "no flight"
    );
    ensure!(
        table.continent_of(MADRIGAL, pos).map(|r| r.id) == Some(2),
        "not on Saint Morning: {on:?}"
    );
    // it hunts there: the next pick is a ground of Saint Morning
    let _ = tokio::time::timeout(
        Duration::from_secs(10),
        grind(&mut b, 1, p, &wits, &stop, &none),
    )
    .await;
    let pos = b.pos().unwrap();
    println!(
        "later at ({:.0}, {:.0}) on {:?}; moves {}",
        pos.x,
        pos.z,
        table.continent_of(MADRIGAL, pos).map(|r| &r.name),
        stats.continent_moves.load(Ordering::Relaxed)
    );
    ensure!(
        stats.continent_moves.load(Ordering::Relaxed) == 1,
        "it flew again"
    );
    Ok(())
}
