//! A Ranger playerbot gets its bow (the user, 2026-12-06: "getting bows for the ranger archetype; the general store sells arrows"): a
//! level-15 Acrobat with the job change's yoyo and some penya buys the Wooden Bow at Flaris's weapon shop and arrows at a general
//! store, wears both, and hunts with the bow (`RangeAttackReq`, Junk Arrow) using the arrows up. Lockstep v6.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the trip and the hunt.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::gear;
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::jobs;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::{ShopAccess, Why, due};
use flyff_common::defs::itemkind::IK3_BOW;
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn a_ranger_buys_its_bow_and_shoots() {
    run_test(240, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Vagrant 15", 30).await?;
    gm(&mut b, "getgold 20000", 30).await?;
    // the real job change (the yoyo and the stat reset come with it); the admin call waits for the game thread: run the bot meanwhile
    let slot = b.ensure_character().await?;
    let token = rig.server.admin_token()?;
    // the yoyo an Acrobat gets at its job change (`jobs::extra_for`: Iron Yoyo, 380, on v6)
    let extra = jobs::extra_for(&b.shared, Archetype::Ranger);
    let job_yoyo = extra.first().map(|(id, _)| *id).unwrap();
    let call = jobs::change(
        rig.addr(),
        &token,
        slot.id_player,
        &slot.name,
        Archetype::Ranger,
        &extra,
    );
    tokio::pin!(call);
    let mut answer = None;
    for _ in 0..600 {
        tokio::select! {
            r = &mut call => { answer = Some(r); break; }
            r = b.run_frames(4) => r?,
        }
    }
    answer.ok_or_else(|| anyhow::anyhow!("the admin calls did not end"))??;
    b.run_frames(60).await?;
    ensure!(
        b.items().count_of(job_yoyo) >= 1,
        "no yoyo from the job change"
    );
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == Archetype::Ranger && p.kind == Kind::Casual)
        .unwrap();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let me = flyff_bot::playerbots::shop::Me {
        level: 15,
        sex: b.config().character.sex,
        job: u32::try_from(b.skills().job).unwrap_or(0),
        archetype: p.archetype,
        hp_max: b.fight().vitals.hp_max_seen.max(1),
    };
    println!(
        "job {}, due: {:?}",
        me.job,
        due(&b, me, &access.table, None, false)
    );
    ensure!(
        due(&b, me, &access.table, None, false) == Some(Why::Gear),
        "no trip for the bow"
    );
    let table = rig.server.hunting_table();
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
    let mut arrows_after_trip = None;
    let _ = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                grind(&mut b, 1, p, &wits, &stop, &none),
            )
            .await;
            if arrows_after_trip.is_none()
                && gear::held_kind3(&b) == Some(IK3_BOW)
                && gear::arrows(&b) > 0
            {
                arrows_after_trip = Some(gear::arrows(&b));
            }
            if arrows_after_trip.is_some() && stats.kills.load(Ordering::Relaxed) >= 5 {
                break;
            }
        }
    })
    .await;
    // the pace (session 46, the user: "ranger doesnt continously shoot, they keep taking pauses"): shots and casts a second of
    // fighting, and the share of the hunt spent in fights
    let tally = stats
        .tally
        .lock()
        .unwrap()
        .get(&1)
        .cloned()
        .unwrap_or_default();
    let fight_s = tally.frames as f64 / 60.0;
    println!(
        "pace: {} fights, {fight_s:.0} s fighting, {} shots ({:.2} a second), {} casts, {} hits, {} failed",
        tally.fights,
        tally.swings,
        tally.swings as f64 / fight_s.max(1.0),
        tally.casts,
        tally.hits,
        tally.failed,
    );
    let held = gear::held_kind3(&b);
    let arrows = gear::arrows(&b);
    let kills = stats.kills.load(Ordering::Relaxed);
    println!(
        "holds kind3 {held:?}, arrows after the trip {arrows_after_trip:?}, now {arrows}; {kills} kills, {} casts, {} deaths; shop log {:?}",
        stats.skill_casts.load(Ordering::Relaxed),
        stats.deaths.load(Ordering::Relaxed),
        stats.shop_log.lock().unwrap()
    );
    ensure!(held == Some(IK3_BOW), "no bow in hand: {held:?}");
    // the bow and the arrows on the first trip (the weapon shop before the armour)
    let first = stats.shop_log.lock().unwrap().first().map(|t| t.2.bought);
    ensure!(
        first.is_some_and(|n| n > 100),
        "the first trip did not bring the bow and arrows: {first:?} bought"
    );
    let Some(bought) = arrows_after_trip else {
        anyhow::bail!("no arrows");
    };
    ensure!(kills >= 3, "only {kills} kills with the bow");
    ensure!(arrows < bought, "no arrow was shot: {arrows} of {bought}");
    ensure!(
        stats.skill_casts.load(Ordering::Relaxed) > 0,
        "no Junk Arrow"
    );
    Ok(())
}
