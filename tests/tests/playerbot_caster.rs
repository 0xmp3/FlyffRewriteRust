//! Casters at their reach (session 43, item 2 of HANDOFF): Psykeepers, Elementors and Rangers stood about 8 m from a monster and
//! sent nothing until the fight gave up. The follow stops by the client's `IsRangeObj` (3D, plus 0.8 of both bodies' radii), the
//! cast test was the plain horizontal 8 m: against a big monster the follow stopped at 8.4-8.6 m, "out of reach", and nothing more
//! moved it (an Elementor at 72 on Young Syliacas: 204 of 561 fights). Now the cast and ranged tests take the radii as the follow
//! does.
//!
//! The brain plays a level-72 bot on a ground of its level (lockstep v6, the host's admin access: skills unlocked, free casting)
//! and the fight tally says how its fights ended. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints it.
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
use flyff_common::defs::itemkind::{IK3_STAFF, IK3_WAND};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn elementor_casts_at_its_reach() {
    run_test(
        300,
        play(Archetype::Elementor, "JOB_ELEMENTOR", 72, IK3_STAFF),
    )
    .unwrap();
}

#[test]
fn psykeeper_casts_at_its_reach() {
    run_test(
        300,
        play(Archetype::Psykeeper, "JOB_PSYCHIKEEPER", 72, IK3_WAND),
    )
    .unwrap();
}

/// `level` with the best weapon of kind `kind3` it may wield.
async fn play(a: Archetype, job: &str, level: u32, kind3: u32) -> Result<()> {
    if std::env::var_os("FLYFF_CASTER_LOG").is_some() {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        let _ = tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_target(false),
            )
            .with(
                tracing_subscriber::filter::Targets::new()
                    .with_target("skill_refused", tracing::Level::DEBUG),
            )
            .try_init();
    }
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, &format!("level {job} {level}"), 30).await?;
    // a long fight is no death (the bot has no gear of its level here): the reach is what is measured
    gm(&mut b, "undying", 10).await?;
    let weapon = b
        .shared
        .items()
        .filter(|r| r.kind3 == kind3 && r.limit_level.is_some_and(|l| l <= level))
        .max_by_key(|r| (r.limit_level, r.id))
        .map(|r| r.id)
        .unwrap();
    gm(&mut b, &format!("createitem {weapon} 1"), 20).await?;
    let w = b.items().find(weapon).map(|it| it.obj_id()).unwrap();
    b.equip(w).await?;
    println!(
        "weapon {weapon}: kind3 {:?}, level {:?}, job {:?}",
        b.shared.item(weapon).map(|r| r.kind3),
        b.shared.item(weapon).and_then(|r| r.limit_level),
        b.shared.item(weapon).and_then(|r| r.job)
    );
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    // the ground where it stalled (else it fights its way out of Flaris on level-1 monsters)
    let g = table
        .grounds
        .iter()
        .find(|g| g.world == 1 && g.name == "Young Syliaca")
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
    while t0.elapsed() < Duration::from_secs(90) && stats.kills.load(Ordering::Relaxed) < 15 {
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            grind(&mut b, 0, p, &wits, &stop, &none),
        )
        .await;
    }
    let tally = stats
        .tally
        .lock()
        .unwrap()
        .get(&0)
        .cloned()
        .unwrap_or_default();
    let failed = stats.failed_fights.lock().unwrap().clone();
    let me = b.obj_id();
    let taken = b.skills().uses.iter().filter(|u| u.caster == me).count();
    println!(
        "{job} {level} on {}: fights {}, kills {}, failed {}; sent {} swings, {} casts (taken {taken}); hits {}, damage {}",
        g.name,
        tally.fights,
        tally.kills,
        tally.failed,
        tally.swings,
        tally.casts,
        tally.hits,
        tally.damage,
    );
    for f in failed.iter().take(8) {
        println!(
            "   failed: prop {} ({}), stuck {}, sent {} (casts {}), hits {}, dist {:.1}, skill {:?}, texts {:?}",
            f.prop, f.monster_level, f.stuck, f.sent, f.casts, f.hits, f.dist, f.skill, f.texts
        );
    }
    ensure!(tally.casts > 0, "no cast");
    // casts the server dropped (`ClearUseSkill`): sent during the last one's motion before the own cast was played (63 % of an
    // Elementor's casts)
    let refused = b.skills().cleared_after(0);
    println!("   refused casts: {refused}");
    ensure!(
        refused * 10 <= tally.casts as usize,
        "{refused} of {} casts refused",
        tally.casts
    );
    // no fight that ends with the bot at its reach having sent nothing
    let stalled = failed
        .iter()
        // the old stall stood just beyond the plain 8 m (8.4-8.6 m); a fight given up for a blocked line of sight (session 43,
        // `Bot::los_blocked`) ends close in and is not this
        .filter(|f| f.sent == 0 && (8.0..10.0).contains(&f.dist))
        .count();
    ensure!(
        stalled == 0,
        "{stalled} of {} fights stalled at the reach without a shot",
        tally.fights
    );
    Ok(())
}
