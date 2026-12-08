//! The playerbots' shop visit (session 34, `flyff_bot::playerbots::shop`): a level-15 Mercenary in Flaris with gear it cannot use
//! (a stick, a wand), no food and penya. The brain finds the trip due, the admin teleport sets it beside a shopkeeper, it sells the
//! junk and buys food and better gear through the shop protocol, comes back to where it stood and puts the gear on. Lockstep v6.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the trip.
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
use flyff_bot::playerbots::shop::{Me, ShopAccess, Why, due};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The Cheer Stick and the Wand of the job-change rewards: gear a Mercenary cannot use.
const JUNK: [u32; 2] = [8010, 8011];

#[test]
fn shop_visit() {
    run_test(240, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Mercenary 15", 30).await?;
    gm(&mut b, "getgold 30000", 30).await?;
    for id in JUNK {
        gm(&mut b, &format!("createitem {id} 1"), 20).await?;
    }
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == Archetype::Blade && p.kind == Kind::Casual)
        .unwrap();
    let table = Arc::new(rig.server.shop_table());
    println!("{} penya shops in the data", table.vendors.len());
    ensure!(!table.vendors.is_empty(), "no shopkeepers");
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::clone(&table),
    };
    let me = Me {
        level: 15,
        sex: b.config().character.sex,
        job: u32::try_from(b.skills().job).unwrap_or(0),
        archetype: p.archetype,
        hp_max: b.fight().vitals.hp_max_seen.max(1),
    };
    let why = due(&b, me, &table, None, false);
    println!("due: {why:?}");
    ensure!(
        matches!(why, Some(Why::Food | Why::Gear)),
        "no trip due: {why:?}"
    );
    let home = b.pos().unwrap();
    let gold0 = b.items().gold();
    // the trip itself
    let town_wing = rig.server.hunting_table().town_wing().map(|w| w.item);
    let trip = flyff_bot::playerbots::shop::visit(&mut b, &access, me, town_wing).await?;
    let pos = b.pos().unwrap();
    let heals = flyff_bot::playerbots::gear::heal_count(&b);
    let junk_left: Vec<u32> = JUNK
        .iter()
        .copied()
        .filter(|id| b.items().find(*id).is_some())
        .collect();
    println!(
        "{trip:?}; penya {gold0} -> {}; heals {heals}; {:.1} m from home; junk left {junk_left:?}",
        b.items().gold(),
        (pos.x - home.x).hypot(pos.z - home.z),
    );
    ensure!(trip.failed.is_none(), "the trip failed: {trip:?}");
    ensure!(trip.shops >= 1, "no shop opened");
    ensure!(junk_left.is_empty(), "the junk was not sold: {junk_left:?}");
    ensure!(heals >= 10, "only {heals} heals bought");
    ensure!(b.items().gold() < gold0, "nothing paid");
    ensure!(
        (pos.x - home.x).hypot(pos.z - home.z) < 8.0,
        "not back where it stood"
    );
    // the trip is not due again at once
    ensure!(
        due(&b, me, &table, Some(b.frame()), false).is_none(),
        "due again at once"
    );
    // the brain puts the bought gear on
    let hunting = rig.server.hunting_table();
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
        table: &hunting,
        crowd: &crowd,
        job_changes: false,
        shops: Some(&access),
        party_rules: None,
    };
    let none = |_: &Status| ();
    let f0 = b.frame();
    let _ = tokio::time::timeout(
        Duration::from_secs(10),
        grind(&mut b, 1, p, &wits, &stop, &none),
    )
    .await;
    let worn: Vec<String> = b
        .items()
        .equipped()
        .into_iter()
        .filter_map(|(_, it)| b.shared.item(it.item_id()).map(|r| r.name.clone()))
        .collect();
    println!(
        "then: equipped {}, shop trips {}; wears {worn:?}",
        stats.equipped.load(Ordering::Relaxed),
        stats.shop_trips.load(Ordering::Relaxed)
    );
    // a later trip in that time (lockstep runs fast: about 14 game minutes) is the next food run
    println!(
        "{} frames later; trips {:?}",
        b.frame() - f0,
        stats.shop_log.lock().unwrap()
    );
    ensure!(
        stats.equipped.load(Ordering::Relaxed) >= 1,
        "no new gear put on"
    );
    Ok(())
}
