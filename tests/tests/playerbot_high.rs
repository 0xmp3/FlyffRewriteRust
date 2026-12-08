//! The highest grounds of v6 (session 41, the level sweep): bots of 100+ on the Kern and Glaphan grounds of Darkon 3 killed
//! nothing (61 stuck events at the Captain Kern ground in a 10-minute sweep, 0 kills in 4 minutes for one bot of 110). This file
//! looks at what a bot sees there and lets the brain play. Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`;
//! `-- --nocapture` prints it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::Result;
use flyff_bot::bot::actions::combat::monsters_in_view;
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::ShopAccess;
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn what_a_bot_sees_at_the_kerns() {
    run_test(300, look()).unwrap();
}

async fn look() -> Result<()> {
    {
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
                    .with_target("playerbots", tracing::Level::DEBUG)
                    .with_target("flyff_bot", tracing::Level::DEBUG),
            )
            .try_init();
    }
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Knight 110", 30).await?;
    let table = rig.server.hunting_table();
    for name in ["Captain Kern", "Captain Glaphan", "Small Glaphan"] {
        let g = table.grounds.iter().find(|g| g.name == name).unwrap();
        let c = g.area.centre();
        gm(
            &mut b,
            &format!("teleport {} {:.0} {:.0}", g.world, c.x, c.z),
            60,
        )
        .await?;
        b.run_frames(60 * 8).await?;
        let me = b.pos().unwrap();
        let seen = monsters_in_view(&b);
        println!(
            "{name} ({}) area {:?}: the bot at ({:.0}, {:.1}, {:.0}); {} monsters in view",
            g.level,
            g.area.0,
            me.x,
            me.y,
            me.z,
            seen.len()
        );
        for m in seen.iter().take(12) {
            println!(
                "   prop {} level {} class {} killable {} flying {} aggr {} at ({:.0}, {:.1}, {:.0}) dist {:.0}",
                m.prop,
                m.level,
                m.class,
                m.killable,
                m.flying,
                m.aggressive,
                m.pos.x,
                m.pos.y,
                m.pos.z,
                m.dist
            );
        }
    }
    // the brain on the Captain Glaphans for two minutes of game time
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == Archetype::Knight && p.kind == Kind::Casual)
        .unwrap();
    let (map, claims, crowd, stats, stop) = (
        HuntingMap::default(),
        Claims::default(),
        GroundUse::default(),
        BrainStats::default(),
        Arc::new(AtomicBool::new(false)),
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
    let start = b.frame();
    let on_status = |st: &Status| println!("   status {st:?}");
    let r = tokio::time::timeout(
        Duration::from_secs(200),
        grind(&mut b, 0, p, &wits, &stop, &on_status),
    );
    let t0 = std::time::Instant::now();
    let stopper = async {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if stats.kills.load(Ordering::Relaxed) >= 3 || t0.elapsed() > Duration::from_secs(90) {
                stop.store(true, Ordering::Relaxed);
                break;
            }
        }
    };
    let (r, ()) = tokio::join!(r, stopper);
    println!(
        "brain: {:?} after {} frames; kills {} deaths {} fled {} no path {} stuck walks {} fights {} trips {}",
        r.map(|r| r.map(|_| ())),
        b.frame() - start,
        stats.kills.load(Ordering::Relaxed),
        stats.deaths.load(Ordering::Relaxed),
        stats.fled.load(Ordering::Relaxed),
        stats.no_path.load(Ordering::Relaxed),
        stats.stuck_walks.load(Ordering::Relaxed),
        stats.stuck_fights.load(Ordering::Relaxed),
        stats.shop_trips.load(Ordering::Relaxed),
    );
    anyhow::ensure!(
        stats.kills.load(Ordering::Relaxed) >= 3,
        "a bot of 110 on the Captain Glaphans (104) made {} kills",
        stats.kills.load(Ordering::Relaxed)
    );
    for e in stats.stuck_log.lock().unwrap().iter().take(10) {
        println!(
            "   stuck {:?} at ({:.0}, {:.1}, {:.0}) to ({:.0}, {:.1}, {:.0}) blocked {}",
            e.kind, e.at.x, e.at.y, e.at.z, e.goal.x, e.goal.y, e.goal.z, e.blocked
        );
    }
    Ok(())
}

/// The level sweep's revive timeouts (8, all bots of 92-117 dying high on Darkon 3 or 1-2): a bot of 110 killed at the Glaphans
/// revives at the lodestar.
#[test]
fn a_high_bot_revives_from_the_glaphans() {
    run_test(120, revive()).unwrap();
}

async fn revive() -> Result<()> {
    use flyff_bot::bot::actions::combat::ReviveKind;
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "noundying", 10).await?;
    gm(&mut b, "level Knight 110", 30).await?;
    let table = rig.server.hunting_table();
    for name in [
        "Criminal Glaphan",
        "Captain Glaphan",
        "Captain Carrierbomb",
        "Boss Bang",
        "Small Aibatt",
    ] {
        let g = table.grounds.iter().find(|g| g.name == name).unwrap();
        let c = g.area.centre();
        gm(
            &mut b,
            &format!("teleport {} {:.0} {:.0}", g.world, c.x, c.z),
            60,
        )
        .await?;
        // past the revival's invulnerable time
        b.run_frames(60 * 15).await?;
        gm(&mut b, &format!("kill {}", Rig::name(0)), 60).await?;
        anyhow::ensure!(b.fight().vitals.dead, "/kill did not kill");
        let from = b.pos().unwrap();
        let r = b.revive(ReviveKind::Lodestar).await;
        println!(
            "{name}: died at ({:.0}, {:.0}); revive {:?}; now at {:?}, dead {}",
            from.x,
            from.z,
            r.as_ref()
                .map(|r| (r.pos.x as i32, r.pos.z as i32))
                .map_err(|e| e.to_string().lines().next().unwrap_or("").to_owned()),
            b.pos().map(|p| (p.x as i32, p.z as i32)),
            b.fight().vitals.dead
        );
        anyhow::ensure!(r.is_ok(), "{name}: the revive failed");
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
    }
    Ok(())
}

/// The level sweep's stranded bots (session 41): a bot of 110 in Flaris (revived there, or back from a shop trip) hunted Bangs for
/// good: nothing fits it anywhere and no shop sells a wing to Darkon 3. Now it goes to the strongest grounds below its level.
#[test]
fn a_high_bot_in_flaris_goes_to_the_highest_grounds() {
    run_test(240, stranded()).unwrap();
}

async fn stranded() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Knight 110", 30).await?;
    gm(&mut b, "getgold 1000000", 30).await?;
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == Archetype::Knight && p.kind == Kind::Casual)
        .unwrap();
    let (map, claims, crowd, stats, stop) = (
        HuntingMap::default(),
        Claims::default(),
        GroundUse::default(),
        BrainStats::default(),
        Arc::new(AtomicBool::new(false)),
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
    let grounds = std::sync::Mutex::new(Vec::<String>::new());
    let on_status = |st: &Status| {
        if let Some(g) = &st.ground {
            grounds.lock().unwrap().push(g.clone());
        }
    };
    let t0 = std::time::Instant::now();
    let watch = async {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let away = b_pos_far(&grounds);
            if away || t0.elapsed() > Duration::from_secs(120) {
                stop.store(true, Ordering::Relaxed);
                break;
            }
        }
    };
    let (r, ()) = tokio::join!(grind(&mut b, 0, p, &wits, &stop, &on_status), watch);
    r?;
    let picked = grounds.lock().unwrap().clone();
    let at = b.pos().unwrap();
    println!("grounds {picked:?}; at ({:.0}, {:.0})", at.x, at.z);
    anyhow::ensure!(
        picked.last().is_some_and(|g| !g.contains("Bang")),
        "it stayed on the Bangs: {picked:?}"
    );
    anyhow::ensure!(
        at.x < 5000.0,
        "still on Flaris's side: ({:.0}, {:.0})",
        at.x,
        at.z
    );
    Ok(())
}

/// The brain picked a ground of level 100 or more.
fn b_pos_far(grounds: &std::sync::Mutex<Vec<String>>) -> bool {
    grounds.lock().unwrap().last().is_some_and(|g| {
        g.rsplit_once('(')
            .and_then(|(_, l)| l.trim_end_matches(')').parse::<u32>().ok())
            .is_some_and(|l| l >= 100)
    })
}
