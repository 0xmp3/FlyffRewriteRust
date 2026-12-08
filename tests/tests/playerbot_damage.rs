//! Damage of high-level bots by class (session 43, item 3 of HANDOFF): the level sweep of session 42 measured Billposters at 70+
//! at 168 damage a second of fighting against 950-1400 for the others, about 120 a blow at every level from 60 to 118. The brain
//! plays a Billposter and a Knight of 75 (lockstep v6, the host's admin access, the weapon of their second job, a cheer stick for
//! the Billposter's cheers) on a ground of their level; printed: the weapon in hand, damage a hit and a second. Found: the
//! Billposter swapped the stick in for its cheers and the swap back was ignored (sent during the cast's motion); the next swap then
//! went "back" to the stick, and it fought with the stick for good. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`;
//! `-- --nocapture` prints it.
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
use flyff_bot::playerbots::shop::{ShopAccess, go};
use flyff_common::defs::itemkind::IK3_KNUCKLEHAMMER;
use flyff_common::defs::neuz::PARTS_RWEAPON;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn billposter_damage_at_75() {
    run_test(300, async {
        let per_s = play(Archetype::Billposter, "JOB_BILLPOSTER", 75).await?;
        // with the cheer stick left in hand: 411 (and 25 of 46 fights failed); with its knuckles about 1,600
        ensure!(per_s >= 800.0, "{per_s:.0} damage a second");
        Ok(())
    })
    .unwrap();
}

#[test]
fn knight_damage_at_75() {
    run_test(300, async {
        let per_s = play(Archetype::Knight, "JOB_KNIGHT", 75).await?;
        ensure!(per_s >= 600.0, "{per_s:.0} damage a second");
        Ok(())
    })
    .unwrap();
}

async fn play(a: Archetype, job: &str, level: u32) -> Result<f64> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, &format!("level {job} {level}"), 30).await?;
    gm(&mut b, "undying", 10).await?;
    gm(&mut b, "stat str 120", 10).await?;
    gm(&mut b, "stat sta 100", 10).await?;
    gm(&mut b, "stat dex 60", 10).await?;
    // the weapon of its second job (as the host's bots get it) and, for a Billposter, a cheer stick for its cheers
    let main = match a {
        Archetype::Billposter => 10257,
        _ => 10255,
    };
    gm(&mut b, &format!("createitem {main} 1"), 20).await?;
    b.run_frames(60).await?;
    let w = b.items().find(main).map(|it| it.obj_id()).unwrap();
    b.equip(w).await?;
    b.run_frames(60).await?;
    if a == Archetype::Billposter {
        gm(&mut b, "createitem 10258 1", 20).await?;
    }
    let table = rig.server.hunting_table();
    let shops = rig.server.shop_table();
    for id in [10255u32, 10256, 10257, 10258, 10259, 10260] {
        let r = b.shared.item(id);
        println!(
            "   reward {id}: {:?} kind3 {:?} level {:?} job {:?} handed {:?}",
            r.map(|r| r.name.clone()),
            r.map(|r| r.kind3),
            r.and_then(|r| r.limit_level),
            r.and_then(|r| r.job),
            r.and_then(|r| r.handed)
        );
    }
    if a == Archetype::Billposter {
        let sold: Vec<u32> = shops.vendors.iter().flat_map(|v| v.items.clone()).collect();
        for r in b.shared.items().filter(|r| r.kind3 == IK3_KNUCKLEHAMMER) {
            println!(
                "   knuckle {} {:?}: level {:?}, job {:?}, sold {}",
                r.id,
                r.name,
                r.limit_level,
                r.job,
                sold.contains(&r.id)
            );
        }
    }
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(shops),
    };
    let g = table
        .grounds
        .iter()
        .filter(|g| g.world == 1 && g.level.abs_diff(level) <= 2)
        .min_by_key(|g| g.level.abs_diff(level))
        .unwrap();
    let c = g.area.centre();
    ensure!(
        go(
            &mut b,
            &access,
            g.world,
            g.put_down(Vec3::new(c.x, 300.0, c.z))
        )
        .await?,
        "no teleport"
    );
    b.run_frames(60 * 3).await?;
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == a && p.kind == Kind::Casual)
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
    let t0 = std::time::Instant::now();
    let mut seen_weapons = std::collections::BTreeMap::<Option<u32>, u32>::new();
    while t0.elapsed() < Duration::from_secs(90) && stats.kills.load(Ordering::Relaxed) < 20 {
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            grind(&mut b, 0, p, &wits, &stop, &none),
        )
        .await;
        let w = b.items().equipped_at(PARTS_RWEAPON).map(|w| w.item_id());
        *seen_weapons.entry(w).or_default() += 1;
    }
    let tally = stats
        .tally
        .lock()
        .unwrap()
        .get(&0)
        .cloned()
        .unwrap_or_default();
    let per_s = tally.damage as f64 / (tally.frames.max(1) as f64 / 60.0);
    println!(
        "{job} {level} on {} ({}): fights {}, kills {}, failed {}; sent {} swings, {} casts; hits {} (misses {}), damage {}, {:.0} a hit, {per_s:.0} a second; weapons in hand {seen_weapons:?}; shop trips {}",
        g.name,
        g.level,
        tally.fights,
        tally.kills,
        tally.failed,
        tally.swings,
        tally.casts,
        tally.hits,
        tally.misses,
        tally.damage,
        tally.damage as f64 / tally.hits.max(1) as f64,
        stats.shop_trips.load(Ordering::Relaxed),
    );
    Ok(per_s)
}

/// One Billposter of 75, the same monsters, two hands: the starting Wooden Sword, the PreNecrynzi Knuckle (its second job's
/// reward): damage a hit of plain melee swings.
#[test]
fn billposter_knuckle_hits() {
    run_test(300, knuckle_hits()).unwrap();
}

async fn knuckle_hits() -> Result<()> {
    use flyff_bot::bot::actions::combat::{AttackOpts, monsters_in_view};
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level JOB_BILLPOSTER 75", 30).await?;
    gm(&mut b, "undying", 10).await?;
    gm(&mut b, "createitem 10257 1", 20).await?;
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let g = table
        .grounds
        .iter()
        .find(|g| g.world == 1 && g.name == "Small Hoppre")
        .unwrap();
    let c = g.area.centre();
    ensure!(
        go(
            &mut b,
            &access,
            g.world,
            g.put_down(Vec3::new(c.x, 300.0, c.z))
        )
        .await?,
        "no teleport"
    );
    b.run_frames(60 * 3).await?;
    let mut per_hand = Vec::new();
    for hand in ["wooden sword", "knuckle"] {
        if hand == "knuckle" {
            // after the last fight's motions: an equip sent during them is ignored
            b.run_frames(120).await?;
            let k = b.items().find(10257).map(|it| it.obj_id()).unwrap();
            b.equip(k).await?;
        }
        b.run_frames(60).await?;
        let held = b.items().equipped_at(PARTS_RWEAPON).map(|w| w.item_id());
        let texts: Vec<i32> = b.fight().texts.iter().rev().take(3).map(|t| t.1).collect();
        println!(
            "   {hand}: held {held:?}, last texts {texts:?}, bag has 10257: {:?}",
            b.items().find(10257).map(|i| i.obj_id())
        );
        let (mut dmg, mut hits) = (0u64, 0u64);
        for _ in 0..3 {
            let Some(m) = monsters_in_view(&b)
                .into_iter()
                .find(|m| m.prop == g.prop && m.dist < 40.0)
            else {
                b.run_frames(120).await?;
                continue;
            };
            let seq = b.fight().seq();
            let mut opts = AttackOpts::melee();
            opts.within = Duration::from_secs(20);
            b.attack_until_dead(m.id, m.pos, opts).await?;
            let me = b.obj_id();
            for h in b
                .fight()
                .dealt
                .iter()
                .filter(|h| h.seq > seq && h.attacker == me && h.damage > 0)
            {
                dmg += u64::from(h.damage);
                hits += 1;
            }
        }
        println!(
            "{hand} (item {held:?}): {hits} hits, {:.0} a hit",
            dmg as f64 / hits.max(1) as f64
        );
        per_hand.push((hand, dmg as f64 / hits.max(1) as f64));
    }
    // the knuckle's attack counts (350 a hit against the Wooden Sword's 35, session 43)
    ensure!(
        per_hand[1].1 > 3.0 * per_hand[0].1,
        "knuckle {:.0} a hit, wooden sword {:.0}",
        per_hand[1].1,
        per_hand[0].1
    );
    Ok(())
}
