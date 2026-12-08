//! The playerbots' first strategy, grinding, on a real-time v6 server: the host creates the accounts and characters, the bots find
//! monsters (three kills in all: the start out of town is slow), kill them, spend their stat points; after a restart of the server over the same home they are the same characters again.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`; the V15 run also `FLYFF_V15_RESOURCE` (`FLYFF_V15_HOME`: `.dev`).
//! Real time: about two minutes each.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::{Host, HostConfig};
use flyff_e2e::rig::Rig;
use flyff_e2e::{TestServer, TestServerOptions};
use flyff_server::runtime::TickDriverKind;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const BOTS: u32 = 6;

fn host(server: &TestServer) -> Result<Host> {
    host_of(server, BOTS)
}

fn host_of(server: &TestServer, count: u32) -> Result<Host> {
    host_with(server, count, 0, 0)
}

fn host_with(server: &TestServer, count: u32, min_level: u32, start_gold: u64) -> Result<Host> {
    Ok(Host::start(HostConfig {
        addr: server.local_addr(),
        admin_token: server.admin_token()?,
        count,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: std::sync::Arc::new(server.hunting_table()),
        personalities: Vec::new(),
        shops: std::sync::Arc::new(server.shop_table()),
        min_level,
        level_spread: 0,
        band: 0,
        start_gold,
        kit_level: 0,
        fashion: false,
        party_chatter: 100,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 0.0,
            logout_after: Duration::from_secs(60),
        },
        watch: None,
        catch_up: std::sync::Arc::new(Vec::new()),
        exp_next: std::sync::Arc::new(Vec::new()),
        exp_rate: 1.0,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: Default::default(),
    })?)
}

/// Waits (real time) until `ok` holds, at most `secs`.
fn wait(secs: u64, what: &str, mut ok: impl FnMut() -> bool) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        ensure!(Instant::now() < until, "not within {secs} s: {what}");
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

#[test]
fn v6_grind_and_come_back() {
    let opts = Rig::v6_options(|o| o.tick_driver = TickDriverKind::RealTime).unwrap();
    run(opts).unwrap();
}

/// The same on V15 (one bot module for both profiles); skipped without `FLYFF_V15_RESOURCE`.
#[test]
fn v15_grind_and_come_back() {
    match Rig::v15_options(|o| o.tick_driver = TickDriverKind::RealTime).unwrap() {
        Some(opts) => run(opts).unwrap(),
        None => println!("skipped: FLYFF_V15_RESOURCE is not set"),
    }
}

fn run(opts: TestServerOptions) -> Result<()> {
    let t = Instant::now();
    let mark = |what: &str| println!("{:6.1}s  {what}", t.elapsed().as_secs_f64());
    let server = TestServer::start(opts.clone())?;
    mark("the server is up");

    let h = host(&server)?;
    let s = &h.stats;
    wait(60, "every bot in the world", || {
        s.online.load(Ordering::Relaxed) == u64::from(BOTS)
    })?;
    mark("every bot is in the world");
    let mut last = Instant::now();
    wait(180, "three kills", || {
        if last.elapsed() > Duration::from_secs(10) {
            last = Instant::now();
            println!(
                "    kills {} stuck {} cells {} failures {} deaths {} fled {} grounds picked {} no path {} stuck fights {}",
                s.brain.kills.load(Ordering::Relaxed),
                s.brain.stuck_walks.load(Ordering::Relaxed),
                s.map.len(),
                s.failures.load(Ordering::Relaxed),
                s.brain.deaths.load(Ordering::Relaxed),
                s.brain.fled.load(Ordering::Relaxed),
                s.brain.grounds_picked.load(Ordering::Relaxed),
                s.brain.no_path.load(Ordering::Relaxed),
                s.brain.stuck_fights.load(Ordering::Relaxed)
            );
        }
        s.brain.kills.load(Ordering::Relaxed) >= 3
    })?;
    mark(&format!(
        "{} kills, {} levels, {} stat points, {} deaths, {} stuck walks, {} cells on the map",
        s.brain.kills.load(Ordering::Relaxed),
        s.brain.levels.load(Ordering::Relaxed),
        s.brain.stat_points.load(Ordering::Relaxed),
        s.brain.deaths.load(Ordering::Relaxed),
        s.brain.stuck_walks.load(Ordering::Relaxed),
        s.map.len()
    ));
    for e in s.brain.stuck_log.lock().unwrap().iter().take(12) {
        println!(
            "    stuck {:?} bot {} at ({:.0}, {:.0}) going to ({:.0}, {:.0}), line blocked {}",
            e.kind, e.bot, e.at.x, e.at.z, e.goal.x, e.goal.z, e.blocked
        );
    }
    let before = s.roster();
    for (i, e) in &before {
        println!(
            "  {i}: {} ({:?}, level {}) on {:?}, hunts {:?}",
            e.name, e.kind, e.level, e.region, e.ground
        );
    }
    ensure!(before.len() == BOTS as usize, "roster {before:?}");
    ensure!(
        s.failures.load(Ordering::Relaxed) == 0,
        "a bot session failed"
    );
    h.stop();
    mark("the bots logged out");

    // the same home again: the accounts and characters are kept
    let server = server.restart(opts)?;
    let h = host(&server)?;
    let s = &h.stats;
    wait(60, "every bot back in the world", || {
        s.online.load(Ordering::Relaxed) == u64::from(BOTS)
    })?;
    let after = s.roster();
    mark("every bot is back");
    for ((i, a), (_, b)) in before.iter().zip(&after) {
        ensure!(
            a.name == b.name,
            "bot {i} came back as {} instead of {}",
            b.name,
            a.name
        );
        ensure!(
            b.level >= a.level,
            "bot {i} lost levels: {} -> {}",
            a.level,
            b.level
        );
    }
    h.stop();
    ensure!(server.shutdown() == 0, "the server stopped with an error");
    Ok(())
}

/// By hand: where the bots get stuck. `FLYFF_STUCK_BOTS` (20) bots grind on a real-time v6 server for `FLYFF_STUCK_SECS` (180) s,
/// from `FLYFF_STUCK_MIN_LEVEL` (0: new characters); the stuck events are printed by 4 m spot, the most first.
/// `cargo test --profile fasttest -p flyff-e2e --test playerbots stuck_spots -- --ignored --nocapture`
#[test]
#[ignore]
fn stuck_spots() {
    let n: u32 = std::env::var("FLYFF_STUCK_BOTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);
    let secs: u64 = std::env::var("FLYFF_STUCK_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(180);
    // as in the game: a fifth of the monsters attack (`rates.monster_aggressive` 0.2; a test server is peaceful without it)
    let opts = Rig::v6_options(|o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.config_overrides.push((
            "rates.monster_aggressive".to_owned(),
            toml::Value::Float(0.2),
        ));
    })
    .unwrap();
    let server = TestServer::start(opts).unwrap();
    // `FLYFF_STUCK_MIN_LEVEL`: all bots start at that level (homes on its grounds, with the start purse of the host: their gear),
    // 0 = the new-character start (session 43: the cramped Hoppre grounds of Darkon at 75)
    let min_level: u32 = std::env::var("FLYFF_STUCK_MIN_LEVEL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    // `FLYFF_STUCK_LOG`: the playerbots log (DEBUG) to that file
    if let Ok(path) = std::env::var("FLYFF_STUCK_LOG") {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        let file = std::fs::File::create(path).unwrap();
        let _ = tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(std::sync::Mutex::new(file)),
            )
            .with(
                tracing_subscriber::filter::Targets::new()
                    .with_default(tracing::Level::WARN)
                    .with_target("playerbots", tracing::Level::DEBUG),
            )
            .try_init();
    }
    let h = if min_level > 0 {
        host_with(&server, n, min_level, 1_000_000).unwrap()
    } else {
        host_of(&server, n).unwrap()
    };
    let s = &h.stats;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(15));
        println!(
            "{:5.0}s online {} kills {} deaths {} stuck walks {} fights {} no path {} jump walks {} (through {})",
            t.elapsed().as_secs_f64(),
            s.online.load(Ordering::Relaxed),
            s.brain.kills.load(Ordering::Relaxed),
            s.brain.deaths.load(Ordering::Relaxed),
            s.brain.stuck_walks.load(Ordering::Relaxed),
            s.brain.stuck_fights.load(Ordering::Relaxed),
            s.brain.no_path.load(Ordering::Relaxed),
            s.brain.jump_walks.load(Ordering::Relaxed),
            s.brain.jump_walks_through.load(Ordering::Relaxed)
        );
    }
    let log = s.brain.stuck_log.lock().unwrap().clone();
    let mut spots: BTreeMap<(i32, i32), Vec<_>> = Default::default();
    for e in &log {
        spots
            .entry(((e.at.x / 4.0).floor() as i32, (e.at.z / 4.0).floor() as i32))
            .or_default()
            .push(*e);
    }
    let mut v: Vec<_> = spots.into_iter().collect();
    v.sort_by_key(|(_, es)| std::cmp::Reverse(es.len()));
    for ((x, z), es) in v.iter().take(25) {
        let bots: std::collections::BTreeSet<u32> = es.iter().map(|e| e.bot).collect();
        let e = es[0];
        println!(
            "spot ({}, {}): {} events ({} blocked), bots {bots:?}, kinds {:?}, e.g. at ({:.1}, {:.1}, y {:.2}) to ({:.1}, {:.1})",
            x * 4,
            z * 4,
            es.len(),
            es.iter().filter(|e| e.blocked).count(),
            es.iter()
                .map(|e| e.kind)
                .collect::<std::collections::BTreeSet<_>>(),
            e.at.x,
            e.at.z,
            e.at.y,
            e.goal.x,
            e.goal.z
        );
    }
    // the events of the three worst spots: what and how high (a goal above or below the bot: a ledge, a monster under a rock)
    for ((x, z), es) in v.iter().take(3) {
        for e in es.iter().take(8) {
            println!(
                "   at spot ({}, {}): bot {} {:?} blocked {} from y {:.1} to ({:.1}, {:.1}, {:.1}), dy {:+.1}",
                x * 4,
                z * 4,
                e.bot,
                e.kind,
                e.blocked,
                e.at.y,
                e.goal.x,
                e.goal.y,
                e.goal.z,
                e.goal.y - e.at.y
            );
        }
    }
    for (i, e) in &s.roster() {
        println!(
            "  bot {i}: {} {:?} level {} on {:?}, hunts {:?}",
            e.name, e.kind, e.level, e.region, e.ground
        );
    }
    // the loot: frames from the kill to the pick-up, and how long the pick-up took
    {
        let log = s.brain.loot_log.lock().unwrap().clone();
        let mut waits: Vec<u64> = log.iter().map(|l| l.0).collect();
        let mut takes: Vec<u64> = log.iter().map(|l| l.1).collect();
        waits.sort_unstable();
        takes.sort_unstable();
        let q = |v: &[u64], f: f64| {
            v.get(((v.len() as f64 - 1.0) * f) as usize)
                .copied()
                .unwrap_or(0)
        };
        println!(
            "loot: {} pick-ups, {} not all taken; kill->pick-up frames p50 {} p90 {} max {}; pick-up frames p50 {} p90 {} max {}",
            log.len(),
            log.iter().filter(|l| !l.2).count(),
            q(&waits, 0.5),
            q(&waits, 0.9),
            q(&waits, 1.0),
            q(&takes, 0.5),
            q(&takes, 0.9),
            q(&takes, 1.0)
        );
        let slow: Vec<_> = log
            .iter()
            .filter(|l| l.0 > 120 || l.1 > 240)
            .take(15)
            .collect();
        println!("slow ones (wait, take, all taken): {slow:?}");
    }
    // the spread: bots per ground of the table
    let table = server.hunting_table();
    for (g, n) in s.crowd.busiest() {
        let g = &table.grounds[g];
        println!(
            "  ground {} (level {}, {} monsters) at ({:.0}, {:.0}): {n} bots",
            g.name,
            g.level,
            g.count,
            g.area.centre().x,
            g.area.centre().z
        );
    }
    println!(
        "fled {} times, {} grounds picked, {} heals used, {} items put on, {} levels",
        s.brain.fled.load(Ordering::Relaxed),
        s.brain.grounds_picked.load(Ordering::Relaxed),
        s.brain.healed.load(Ordering::Relaxed),
        s.brain.equipped.load(Ordering::Relaxed),
        s.brain.levels.load(Ordering::Relaxed)
    );
    h.stop();
}

/// `bots.reset` (the user's toggle, 2026-12-04): the bot characters are removed before the server starts (`flyff_db::bots`), so
/// the host creates them again (new ids, level 1); a player's account is left alone.
#[test]
fn reset_removes_the_bots() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let opts = Rig::v6_options(|o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.home = Some(home.clone());
    })
    .unwrap();
    let server = TestServer::start(opts.clone()).unwrap();
    let ids = |server: &TestServer| -> Vec<u32> {
        server
            .persist()
            .read_blocking(|conn| {
                Ok(conn
                    .prepare(
                        "SELECT c.id FROM characters c JOIN accounts a ON a.id = c.account_id WHERE a.name LIKE 'pbot%' ORDER BY c.id",
                    )?
                    .query_map([], |r| r.get::<_, u32>(0))?
                    .collect::<Result<Vec<_>, _>>()?)
            })
            .unwrap()
    };
    let h = host_of(&server, 2).unwrap();
    wait(60, "both bots in the world", || {
        h.stats.online.load(Ordering::Relaxed) == 2
    })
    .unwrap();
    h.stop();
    let before = ids(&server);
    let persistence = server.effective_config().unwrap().config.persistence();
    assert_eq!(server.shutdown(), 0);
    let now = flyff_common::UnixTime(1_800_000_000);
    let removed = flyff_db::bots::reset_playerbots(&persistence, &home, "pbot", now).unwrap();
    println!("before {before:?}, removed {removed}");
    assert_eq!(removed, 2, "two bot characters removed");
    let server = TestServer::start(opts).unwrap();
    assert!(
        ids(&server).is_empty(),
        "bot characters left after the reset"
    );
    let h = host_of(&server, 2).unwrap();
    wait(60, "both bots back", || {
        h.stats.online.load(Ordering::Relaxed) == 2
    })
    .unwrap();
    let after = ids(&server);
    println!("after {after:?}: {:?}", h.stats.roster());
    assert_eq!(after.len(), 2);
    assert!(
        after.iter().all(|id| !before.contains(id)),
        "the same characters came back: {before:?} -> {after:?}"
    );
    assert!(h.stats.roster().iter().all(|(_, e)| e.level == 1));
    h.stop();
    assert_eq!(server.shutdown(), 0);
}

/// `bots.min_level` (session 38, a testing aid): two new bots log in raised to level 20, with their archetype's job (the first
/// job change, as at 15) and the penya of the level; the database has them so.
#[test]
fn min_level_raises_the_bots() {
    let opts = Rig::v6_options(|o| o.tick_driver = TickDriverKind::RealTime).unwrap();
    let server = TestServer::start(opts).unwrap();
    // and the start purse (`bots.start_gold`) and the skills of the level (`unlock_skills`, the user, 2026-12-06)
    let h = host_with(&server, 2, 20, 1_000_000).unwrap();
    wait(90, "both bots at level 20", || {
        let r = h.stats.roster();
        r.len() == 2 && r.iter().all(|(_, e)| e.level >= 20)
    })
    .unwrap();
    // the brain unlocks the skills when it starts
    std::thread::sleep(Duration::from_secs(10));
    h.stop();
    let rows: Vec<(String, u32, u32, i64, String, String)> = server
        .persist()
        .read_blocking(|conn| {
            Ok(conn
                .prepare(
                    "SELECT c.name, c.level, c.job, c.gold, d.skills, d.inventory FROM characters c JOIN accounts a ON a.id = c.account_id JOIN character_docs d ON d.character_id = c.id WHERE a.name LIKE 'pbot%' ORDER BY c.id",
                )?
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();
    assert_eq!(rows.len(), 2);
    for (name, level, job, gold, skills, inventory) in &rows {
        // refreshers (2530..=2539) and vital drinks (2544..=2552) from the first shop trip
        let inv: serde_json::Value = serde_json::from_str(inventory).unwrap();
        let count = |ids: std::ops::RangeInclusive<u64>| -> u64 {
            inv["container"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|it| it["item_id"].as_u64().is_some_and(|id| ids.contains(&id)))
                .filter_map(|it| it["count"].as_u64())
                .sum()
        };
        let (mp, fp) = (count(2530..=2539), count(2544..=2552));
        println!("{name}: {mp} refreshers, {fp} vital drinks");
        assert!(mp > 0 && fp > 0, "{name}: no drinks bought");
        let doc: serde_json::Value = serde_json::from_str(skills).unwrap();
        let levels: Vec<(u64, u64)> = doc["slots"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| Some((s.get("skill_id")?.as_u64()?, s.get("level")?.as_u64()?)))
            .filter(|(_, l)| *l > 1)
            .collect();
        println!("{name}: level {level}, job {job}, {gold} penya, skills above 1: {levels:?}");
        assert!(*level >= 20, "{name}: level {level}");
        assert!(*job != 0, "{name}: still a vagrant");
        // a million at login; the shop trips spend some of it
        assert!(*gold >= 500_000, "{name}: {gold} penya");
        assert!(!levels.is_empty(), "{name}: no skill unlocked");
    }
    assert_eq!(server.shutdown(), 0);
}

/// Activity gating (`flyff_bot::playerbots::gate`, session 40) on a real-time v6 server: three new bots get home grounds and stay
/// offline (no login wave after a reset); a player coming near (a fake one, added to the server's real list of who is online) wakes
/// bot 0, which is put on its home ground; it logs out when the player leaves. Session 41: while away it outgrows its level-1 home (a
/// huge catch-up rate), so when the player comes back it is moved to a home of its new level **before** it logs in (it does not wake
/// beside the player); there, its catch-up takes it past level 15 with its job changed on the way (the vagrant's cap would have
/// dropped the EXP); then it logs out again.
#[test]
fn v6_activity_gating() {
    let opts = Rig::v6_options(|o| o.tick_driver = TickDriverKind::RealTime).unwrap();
    flyff_e2e::rig::run_test(300, gating(opts)).unwrap();
}

async fn gating(opts: TestServerOptions) -> Result<()> {
    use flyff_bot::playerbots::gate::{Gating, Seen, Spot, Watch};
    use std::sync::{Arc, Mutex};
    tokio::task::spawn_blocking(move || -> Result<()> {
        let t = Instant::now();
        let mark = |what: &str| println!("{:6.1}s  {what}", t.elapsed().as_secs_f64());
        let server = TestServer::start(opts)?;
        let real = flyff_server::playerbots::watch(server.admin_ops());
        let player: Arc<Mutex<Option<Spot>>> = Arc::new(Mutex::new(None));
        let p2 = Arc::clone(&player);
        let watch = Watch(Arc::new(move || {
            let (real, fake) = (Arc::clone(&real.0), *p2.lock().unwrap());
            Box::pin(async move {
                let mut seen = (real)().await;
                if let Some(spot) = fake {
                    seen.push(Seen {
                        character: u32::MAX,
                        spot,
                        y: 0.0,
                    });
                }
                seen
            })
        }));
        let h = Host::start(HostConfig {
            addr: server.local_addr(),
            admin_token: server.admin_token()?,
            count: 3,
            account_prefix: "pbot".to_owned(),
            lean: true,
            login_every: Duration::from_millis(100),
            threads: 2,
            table: Arc::new(server.hunting_table()),
            personalities: Vec::new(),
            shops: Arc::new(server.shop_table()),
            min_level: 0,
            level_spread: 0,
            band: 0,
            start_gold: 0,
            kit_level: 0,
            fashion: false,
            party_chatter: 100,
            gating: Gating {
                radius: 300.0,
                logout_after: Duration::from_secs(5),
            },
            watch: Some(watch),
            // a big hour, so that seconds away are worth tens of levels to a level-1 bot
            catch_up: Arc::new(vec![500_000_000; 201]),
            exp_next: Arc::new(server.exp_next()),
            exp_rate: 1.0,
            spots: Vec::new(),
            store_path: None,
            desk: None,
            friend_presence: Default::default(),
            town: Default::default(),
        })?;
        let s = &h.stats;
        // never seen: each gets a home ground of its start level and stays offline (no login wave after a reset)
        wait(10, "the homes", || (0..3).all(|i| h.spot(i).is_some()))?;
        std::thread::sleep(Duration::from_secs(8));
        ensure!(
            s.online.load(Ordering::Relaxed) == 0,
            "{} bots logged in with nobody near",
            s.online.load(Ordering::Relaxed)
        );
        mark("three new bots, homes given, nobody logged in");
        // a player comes near bot 0's home: it logs in and is put there
        let home = h.spot(0).unwrap();
        *player.lock().unwrap() = Some(Spot {
            x: home.x + 20.0,
            ..home
        });
        wait(90, "bot 0 on its home ground", || {
            s.brain.homes_placed.load(Ordering::Relaxed) >= 1
        })?;
        mark(&format!(
            "the player came near: {} online, {} placed",
            s.online.load(Ordering::Relaxed),
            s.brain.homes_placed.load(Ordering::Relaxed)
        ));
        let placed = h.spot(0).unwrap();
        // the watch reports where it really stands: on its home ground now
        wait(20, "its place is the home ground", || {
            h.spot(0)
                .is_some_and(|p| p.dist(&home).is_some_and(|d| d < 120.0))
        })
        .map_err(|e| anyhow::anyhow!("{e}: home {home:?}, last seen {placed:?}"))?;
        // the player leaves: out; back: in again, with a catch-up for the time away
        *player.lock().unwrap() = Some(Spot {
            world: 9999,
            ..home
        });
        wait(60, "every bot gated out", || {
            s.online.load(Ordering::Relaxed) == 0
        })?;
        std::thread::sleep(Duration::from_secs(3));
        *player.lock().unwrap() = Some(Spot {
            x: home.x + 20.0,
            ..home
        });
        // it would wake, but it has outgrown the Aibatts: a new home of its level, far away, and it stays out of sight
        wait(30, "a new home for its new level", || {
            h.spot(0)
                .is_some_and(|p| p.dist(&home).is_none_or(|d| d > 300.0))
        })?;
        let new_home = h.spot(0).unwrap();
        ensure!(
            s.roster().iter().all(|(i, e)| *i != 0 || !e.online),
            "bot 0 woke beside the player at its old home"
        );
        mark(&format!(
            "outgrown while away: moved from {home:?} to {new_home:?} before it woke"
        ));
        // the player goes there: it wakes, is put on the new home and catches up past the vagrant's level 15
        *player.lock().unwrap() = Some(Spot {
            x: new_home.x + 20.0,
            ..new_home
        });
        wait(90, "back near the player", || {
            s.roster().iter().any(|(i, e)| *i == 0 && e.online)
        })?;
        wait(30, "its catch-up", || {
            s.brain.catch_ups.load(Ordering::Relaxed) >= 1
        })?;
        wait(30, "past level 15 (a job on the way)", || {
            s.roster()
                .iter()
                .any(|(i, e)| *i == 0 && e.online && e.level > 15)
        })?;
        mark(&format!(
            "back with a catch-up: level {}",
            s.roster()
                .iter()
                .find(|(i, _)| *i == 0)
                .map_or(0, |(_, e)| e.level)
        ));
        // the player leaves (another world): they log out again
        *player.lock().unwrap() = Some(Spot {
            world: 9999,
            ..new_home
        });
        wait(60, "every bot gated out again", || {
            s.online.load(Ordering::Relaxed) == 0
        })?;
        mark("the player left: every bot logged out again");
        ensure!(
            s.failures.load(Ordering::Relaxed) == 0,
            "a bot session failed: {:?}",
            s.failure_log.lock().unwrap()
        );
        h.stop();
        ensure!(server.shutdown() == 0, "the server stopped with an error");
        Ok(())
    })
    .await?
}

/// The process's CPU seconds and working set in MB (as `bot_load`).
fn process_usage() -> (f64, f64) {
    let pid = std::process::id();
    let Ok(out) = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("$p = Get-Process -Id {pid}; \"$($p.TotalProcessorTime.TotalSeconds) $($p.WorkingSet64)\""),
        ])
        .output()
    else {
        return (f64::NAN, f64::NAN);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut it = text.split_whitespace();
    let cpu = it
        .next()
        .and_then(|v| v.replace(',', ".").parse().ok())
        .unwrap_or(f64::NAN);
    let ws: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(f64::NAN);
    (cpu, ws / 1_048_576.0)
}

/// By hand: what activity gating costs at scale. `FLYFF_GATE_BOTS` (1000) gated bots of start level `FLYFF_GATE_LEVEL` (0) on a
/// real-time v6 server, a new world as after a reset: every bot gets a home ground and nobody logs in while nobody is near; then a
/// player at the busiest home ground.
/// `FLYFF_GATE_BOTS=1000 FLYFF_GATE_LEVEL=60 cargo test --profile fasttest -p flyff-e2e --test playerbots gating_scale -- --ignored --nocapture`
#[test]
#[ignore = "a load measurement, run by hand"]
fn gating_scale() {
    let opts = Rig::v6_options(|o| o.tick_driver = TickDriverKind::RealTime).unwrap();
    flyff_e2e::rig::run_test(1800, gating_load(opts)).unwrap();
}

async fn gating_load(opts: TestServerOptions) -> Result<()> {
    use flyff_bot::playerbots::gate::{Gating, Seen, Spot, Watch};
    use std::sync::{Arc, Mutex};
    let n: u32 = std::env::var("FLYFF_GATE_BOTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000);
    tokio::task::spawn_blocking(move || -> Result<()> {
        let t = Instant::now();
        let mark = |what: &str| println!("{:6.1}s  {what}", t.elapsed().as_secs_f64());
        let mut opts = opts;
        opts.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
        let server = TestServer::start(opts)?;
        let real = flyff_server::playerbots::watch(server.admin_ops());
        let player: Arc<Mutex<Option<Spot>>> = Arc::new(Mutex::new(None));
        let p2 = Arc::clone(&player);
        let watch = Watch(Arc::new(move || {
            let (real, fake) = (Arc::clone(&real.0), *p2.lock().unwrap());
            Box::pin(async move {
                let mut seen = (real)().await;
                if let Some(spot) = fake {
                    seen.push(Seen {
                        character: u32::MAX,
                        spot,
                        y: 0.0,
                    });
                }
                seen
            })
        }));
        let h = Host::start(HostConfig {
            addr: server.local_addr(),
            admin_token: server.admin_token()?,
            count: n,
            account_prefix: "pbot".to_owned(),
            lean: true,
            login_every: Duration::from_millis(50),
            threads: 4,
            table: Arc::new(server.hunting_table()),
            personalities: Vec::new(),
            shops: Arc::new(server.shop_table()),
            min_level: std::env::var("FLYFF_GATE_LEVEL")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            level_spread: std::env::var("FLYFF_GATE_SPREAD")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            band: std::env::var("FLYFF_GATE_BAND")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            start_gold: 0,
            kit_level: 0,
            fashion: false,
            party_chatter: 100,
            gating: Gating {
                radius: 300.0,
                logout_after: Duration::from_secs(10),
            },
            watch: Some(watch),
            catch_up: Arc::new(Vec::new()),
            exp_next: Arc::new(Vec::new()),
            exp_rate: 1.0,
            spots: Vec::new(),
            store_path: None,
            desk: None,
            friend_presence: Default::default(),
            town: Default::default(),
        })?;
        let s = &h.stats;
        let window = |secs: u64| -> (f64, f64, u64) {
            let (c0, _) = process_usage();
            let mut peak = 0;
            let until = Instant::now() + Duration::from_secs(secs);
            while Instant::now() < until {
                peak = peak.max(s.online.load(Ordering::Relaxed));
                std::thread::sleep(Duration::from_millis(500));
            }
            let (c1, mem) = process_usage();
            ((c1 - c0) / secs as f64, mem, peak)
        };
        // 1. a new world (as after a reset): every bot gets a home ground of its start level; nobody near, nobody logs in
        let (cpu, mem, peak) = window(30);
        mark(&format!(
            "new world, nobody near: peak {peak} online, {cpu:.2} cores, {mem:.0} MB; places known {}, homeless {}",
            (0..n).filter(|i| h.spot(*i).is_some()).count(),
            h.homeless()
        ));
        // 2. a player at the busiest home ground
        let mut cells: BTreeMap<(u32, i32, i32), u32> = BTreeMap::new();
        for i in 0..n {
            if let Some(p) = h.spot(i) {
                *cells
                    .entry((p.world, (p.x / 100.0) as i32, (p.z / 100.0) as i32))
                    .or_default() += 1;
            }
        }
        let ((w, cx, cz), most) = cells.iter().max_by_key(|(_, c)| **c).unwrap();
        mark(&format!(
            "{} home cells; the busiest holds {most} bots",
            cells.len()
        ));
        *player.lock().unwrap() = Some(Spot {
            world: *w,
            x: *cx as f32 * 100.0 + 50.0,
            z: *cz as f32 * 100.0 + 50.0,
        });
        std::thread::sleep(Duration::from_secs(45));
        let (cpu, mem, peak) = window(30);
        mark(&format!(
            "a player at the busiest home: {} online (peak {peak}), {cpu:.2} cores, {mem:.0} MB, {} placed, {} kills, failures {}",
            s.online.load(Ordering::Relaxed),
            s.brain.homes_placed.load(Ordering::Relaxed),
            s.brain.kills.load(Ordering::Relaxed),
            s.failures.load(Ordering::Relaxed)
        ));
        for f in s.failure_log.lock().unwrap().iter().take(5) {
            println!("    {f}");
        }
        h.stop();
        let _ = server.shutdown();
        Ok(())
    })
    .await?
}

/// By hand, "Next round" item 7 (the user's AzerothCore-style review: bots at every level at once find the bugs of every level in
/// one pass): `FLYFF_SWEEP_BOTS` (120) bots spread over levels 1..=`FLYFF_SWEEP_TOP` (120) by `bots.level_spread`, all online,
/// each starting on a ground of its level, play `FLYFF_SWEEP_SECS` (600) s on a real-time v6 server with a fifth of the monsters
/// aggressive. Prints the counters every 30 s, then per bot (from the database) its start level, level and job, the bots' warnings
/// grouped (the playerbots log goes to `FLYFF_SWEEP_LOG`, default `target/level_sweep.log`), stuck spots, flights and failures.
/// Session 42, the level bands: `FLYFF_SWEEP_EXP` (1) is the EXP rate and `FLYFF_SWEEP_BAND` (3; 0: off) the band; it prints the
/// levels by tens at the start and at the end and fails when a bot ends above its ceiling (start + band) or a ten that had bots at
/// the start has none at the end (the user's x10 world emptied levels 1-9 within minutes).
/// `cargo test --profile fasttest -p flyff-e2e --test playerbots level_sweep -- --ignored --nocapture`
#[test]
#[ignore = "a review run, by hand"]
fn level_sweep() {
    let env = |k: &str, d: u64| -> u64 {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (n, top, secs) = (
        env("FLYFF_SWEEP_BOTS", 120) as u32,
        env("FLYFF_SWEEP_TOP", 120) as u32,
        env("FLYFF_SWEEP_SECS", 600),
    );
    let band = env("FLYFF_SWEEP_BAND", 3) as u32;
    // session 44: the high-level kit from this level (0: off, the baseline of 2026-12-08)
    let kit = env("FLYFF_SWEEP_KIT", 70) as u32;
    let exp_rate: f64 = std::env::var("FLYFF_SWEEP_EXP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.0);
    let log_path =
        // the test runs in `tests/`: the workspace's `target/` is one up (a relative `target/` failed to open, session 45)
        std::env::var("FLYFF_SWEEP_LOG").unwrap_or_else(|_| {
            concat!(env!("CARGO_MANIFEST_DIR"), "/../target/level_sweep.log").to_owned()
        });
    let file = std::fs::File::create(&log_path).unwrap();
    let filter = tracing_subscriber::filter::Targets::new()
        .with_default(tracing::Level::WARN)
        .with_target("playerbots", tracing::Level::INFO)
        .with_target("melee_refused", tracing::Level::DEBUG);
    {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(std::sync::Mutex::new(file)),
            )
            .with(filter)
            .init();
    }
    let opts = Rig::v6_options(|o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.config_overrides.push((
            "rates.monster_aggressive".to_owned(),
            toml::Value::Float(0.2),
        ));
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
        o.config_overrides
            .push(("rates.monster_exp".to_owned(), toml::Value::Float(exp_rate)));
    })
    .unwrap();
    let server = TestServer::start(opts).unwrap();
    let h = Host::start(HostConfig {
        addr: server.local_addr(),
        admin_token: server.admin_token().unwrap(),
        count: n,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 4,
        table: std::sync::Arc::new(server.hunting_table()),
        personalities: Vec::new(),
        shops: std::sync::Arc::new(server.shop_table()),
        min_level: 0,
        level_spread: top,
        band,
        start_gold: 1_000_000,
        kit_level: kit,
        fashion: false,
        party_chatter: 100,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 0.0,
            logout_after: Duration::from_secs(60),
        },
        watch: None,
        catch_up: std::sync::Arc::new(Vec::new()),
        exp_next: std::sync::Arc::new(server.exp_next()),
        exp_rate: exp_rate as f32,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: Default::default(),
    })
    .unwrap();
    println!(
        "level sweep: {n} bots spread to {top}, EXP x{exp_rate}, band {band}, kit from {kit}, {secs} s"
    );
    let s = std::sync::Arc::clone(&h.stats);
    let b = &s.brain;
    let c = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Relaxed);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(30));
        println!(
            "{:5.0}s online {} raised {} (failed {}) placed {} kills {} deaths {} levels {} jobs {} fled {} stuck walks {} fights {} no path {} flights {} (failed {}) trips {} failures {}",
            t.elapsed().as_secs_f64(),
            s.online.load(Ordering::Relaxed),
            c(&b.raised),
            c(&b.raise_failed),
            c(&b.homes_placed),
            c(&b.kills),
            c(&b.deaths),
            c(&b.levels),
            c(&b.job_changes),
            c(&b.fled),
            c(&b.stuck_walks),
            c(&b.stuck_fights),
            c(&b.no_path),
            c(&b.continent_moves),
            c(&b.travel_failed),
            c(&b.shop_trips),
            s.failures.load(Ordering::Relaxed)
        );
    }
    let roster = s.roster();
    h.stop();
    // per bot: start level, level now, job (the database after the logout)
    let rows: Vec<(String, u32, u32)> = server
        .persist()
        .read_blocking(|conn| {
            Ok(conn
                .prepare(
                    "SELECT a.name, c.level, c.job FROM characters c JOIN accounts a ON a.id = c.account_id WHERE a.name LIKE 'pbot%' ORDER BY a.name",
                )?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();
    println!("bot: start level -> level, job; kind, hunts (as last seen)");
    for (account, level, job) in &rows {
        let i: u32 = account.trim_start_matches("pbot").parse().unwrap_or(0);
        let start = flyff_bot::playerbots::spread_level(i, top);
        let seen = roster.iter().find(|(j, _)| *j == i).map(|(_, e)| e);
        let flag = if *level < start {
            "  <-- below its start"
        } else {
            ""
        };
        println!(
            "  {account}: {start:3} -> {level:3}, job {job:2}; {:?} {:?} on {:?}{flag}",
            seen.map(|e| e.kind),
            seen.and_then(|e| e.ground.clone()),
            seen.and_then(|e| e.region.clone()),
        );
    }
    // the fights, per bot (the user's "some bots' attacks do not register" and "too little damage at 70+", 2026-12-07): what
    // it sent (swings, casts), what the server resolved (hits; misses are hits of 0), the damage a second of fighting
    let tally: Vec<(u32, flyff_bot::playerbots::brain::Tally)> = b
        .tally
        .lock()
        .unwrap()
        .iter()
        .map(|(i, t)| (*i, t.clone()))
        .collect();
    println!(
        "fights per bot: index archetype job level | fights kills failed | swings casts -> hits misses | damage, per hit, per s"
    );
    let per_s =
        |t: &flyff_bot::playerbots::brain::Tally| t.damage as f64 / (t.frames.max(1) as f64 / 60.0);
    let mut silent = Vec::new();
    for (i, t) in &tally {
        let sent = t.swings + t.casts;
        let landed = t.hits.saturating_sub(t.misses);
        let flag = if sent >= 20 && landed * 3 < sent {
            silent.push(*i);
            "  <-- little lands"
        } else {
            ""
        };
        println!(
            "  {i:3} {:22} {:2} {:3} | {:4} {:4} {:3} | {:5} {:4} -> {:5} {:4} | {:8} {:6.0} {:6.1}{flag}",
            t.archetype.map_or_else(String::new, |a| format!("{a:?}")),
            t.job,
            t.level,
            t.fights,
            t.kills,
            t.failed,
            t.swings,
            t.casts,
            t.hits,
            t.misses,
            t.damage,
            t.damage as f64 / landed.max(1) as f64,
            per_s(t),
        );
    }
    println!("bots where less than a third of what they sent landed: {silent:?}");
    // the failed fights: what, where, how far (horizontally and in height)
    let names: BTreeMap<u32, String> = server
        .hunting_table()
        .grounds
        .iter()
        .map(|g| (g.prop, g.name.clone()))
        .collect();
    let failed = b.failed_fights.lock().unwrap().clone();
    println!(
        "failed fights ({}): bot level job | monster (level) fly | stuck? | sent hits | dist dy | at",
        failed.len()
    );
    for f in &failed {
        println!(
            "  {:3} {:3} {:2} | {} ({}) {} | {} | {:4} {:4} | {:5.1} {:6.1} | ({:.0}, {:.0}, {:.0})",
            f.bot,
            f.level,
            f.job,
            names.get(&f.prop).map_or("?", String::as_str),
            f.monster_level,
            if f.flying { "fly" } else { "" },
            if f.stuck { "stuck" } else { "timeout" },
            f.sent,
            f.hits,
            f.dist,
            f.dy,
            f.at.x,
            f.at.y,
            f.at.z
        );
        println!(
            "        objects ObjId({}) on ObjId({}); casts {} skill {:?} weapon {:?} texts {:?} others' hits on it {} its hits on any {}",
            f.me_obj, f.monster, f.casts, f.skill, f.weapon, f.texts, f.others_hits, f.any_hits
        );
    }
    let mut by_monster: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for f in &failed {
        let e = by_monster
            .entry(
                names
                    .get(&f.prop)
                    .cloned()
                    .unwrap_or_else(|| format!("prop {}", f.prop)),
            )
            .or_default();
        e.0 += 1;
        e.1 += u32::from(f.sent > 0 && f.hits == 0);
    }
    println!("failed fights by monster (all, of those swung at with no hit): {by_monster:?}");
    // by archetype, levels 70 and up: the damage a second of fighting
    // (bots, damage a second summed, kills, deaths, failed fights)
    let mut by: BTreeMap<String, (u32, f64, u64, u64, u64)> = BTreeMap::new();
    for (_, t) in tally.iter().filter(|(_, t)| t.level >= 70 && t.frames > 0) {
        let e = by
            .entry(t.archetype.map_or_else(String::new, |a| format!("{a:?}")))
            .or_default();
        e.0 += 1;
        e.1 += per_s(t);
        e.2 += t.kills;
        e.3 += t.deaths;
        e.4 += t.failed;
    }
    println!(
        "damage a second of fighting at 70+, by archetype (bots, mean dmg/s, kills, deaths, failed fights):"
    );
    for (k, (n, sum, kills, deaths, failed)) in &by {
        println!(
            "  {k:24} {n:2} {:7.1} {kills:5} {deaths:4} {failed:4}",
            sum / f64::from(*n)
        );
    }
    // the same by band of 10 levels (70-79 .. 110-120)
    let mut bands: BTreeMap<u32, (u32, f64, u64, u64)> = BTreeMap::new();
    for (_, t) in tally.iter().filter(|(_, t)| t.level >= 70 && t.frames > 0) {
        let e = bands.entry((t.level.min(119) / 10) * 10).or_default();
        e.0 += 1;
        e.1 += per_s(t);
        e.2 += t.kills;
        e.3 += t.deaths;
    }
    println!("kits granted {}, pieces {}", c(&b.kits), c(&b.kit_pieces));
    println!("at 70+ by ten of levels (bots, mean dmg/s, kills, deaths):");
    for (l, (n, sum, kills, deaths)) in &bands {
        println!(
            "  {l:3} {n:2} {:7.1} {kills:5} {deaths:4}",
            sum / f64::from(*n)
        );
    }
    let no_ground: Vec<_> = roster
        .iter()
        .filter(|(_, e)| e.ground.is_none())
        .map(|(i, e)| (*i, e.level))
        .collect();
    // survivability (session 45): what each bot of 50+ carries to eat after its last fight, what it ate in its fights, its deaths
    println!(
        "food at 50+: index archetype level | hp_max | heals carried, biggest heal (% of hp) | fights meals deaths"
    );
    let mut food_bands: BTreeMap<u32, (u32, i64, u64, u64, u64, u32)> = Default::default();
    for (i, t) in &tally {
        if t.level < 50 {
            continue;
        }
        println!(
            "  {i:4} {:12} {:3} | {:6} | {:3} x {:5} ({:3.0} %) | {:4} {:4} {:3}",
            t.archetype
                .map_or_else(|| "?".to_owned(), |a| format!("{a:?}")),
            t.level,
            t.hp_max,
            t.heals,
            t.heal_hp,
            f64::from(t.heal_hp) * 100.0 / f64::from(t.hp_max.max(1)),
            t.fights,
            t.meals,
            t.deaths
        );
        let e = food_bands.entry(t.level / 10 * 10).or_default();
        e.0 += 1;
        e.1 += t.heals;
        e.2 += t.fights;
        e.3 += t.meals;
        e.4 += t.deaths;
        e.5 += u32::from(t.heals == 0);
    }
    println!(
        "food by ten of levels (bots, mean heals carried, fights, meals, deaths, bots with no heal):"
    );
    for (l, (n, heals, fights, meals, deaths, none)) in &food_bands {
        println!(
            "  {l:3} {n:2} {:6.1} {fights:5} {meals:5} {deaths:4} {none:3}",
            *heals as f64 / f64::from((*n).max(1))
        );
    }
    println!("bots without a ground (index, level): {no_ground:?}");
    // the levels by tens, at the start (the spread) and at the end (the database)
    let tens = |levels: &mut dyn Iterator<Item = u32>| {
        let mut t = [0u32; 13];
        for l in levels {
            t[(l / 10).min(12) as usize] += 1;
        }
        t
    };
    let starts: Vec<(u32, u32)> = rows
        .iter()
        .map(|(a, level, _)| {
            let i: u32 = a.trim_start_matches("pbot").parse().unwrap_or(0);
            (flyff_bot::playerbots::spread_level(i, top), *level)
        })
        .collect();
    let before = tens(&mut starts.iter().map(|(s, _)| *s));
    let after = tens(&mut starts.iter().map(|(_, l)| *l));
    println!("levels by tens (0-9, 10-19, ...): start {before:?}");
    println!("                                    end   {after:?}");
    let low = |v: &mut dyn Iterator<Item = u32>| v.filter(|l| *l < 10).count();
    println!(
        "levels 1-9: {} at the start, {} at the end",
        low(&mut starts.iter().map(|(s, _)| *s)),
        low(&mut starts.iter().map(|(_, l)| *l))
    );
    println!("never in the world: {}", n as usize - roster.len());
    for f in s.failure_log.lock().unwrap().iter() {
        println!("  failure: {f}");
    }
    for (frame, level, to, why) in b.travel_log.lock().unwrap().iter() {
        println!("  flight at frame {frame}, level {level}, to {to}: {why:?}");
    }
    let mut stuck: BTreeMap<(i32, i32), u32> = BTreeMap::new();
    for e in b.stuck_log.lock().unwrap().iter() {
        *stuck
            .entry(((e.at.x / 8.0) as i32 * 8, (e.at.z / 8.0) as i32 * 8))
            .or_default() += 1;
    }
    let mut stuck: Vec<_> = stuck.into_iter().collect();
    stuck.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("stuck spots (8 m): {:?}", &stuck[..stuck.len().min(15)]);
    // the warnings, grouped: names and numbers out
    let text = std::fs::read_to_string(&log_path).unwrap_or_default();
    let mut groups: BTreeMap<String, (u32, String)> = BTreeMap::new();
    for line in text
        .lines()
        .filter(|l| l.contains("WARN") || l.contains("ERROR"))
    {
        let msg = line.split_once(": ").map_or(line, |(_, m)| m);
        let msg = msg
            .split_once(": ")
            .map_or(msg, |(a, m)| if a.starts_with("pbot") { m } else { msg });
        let key: String = msg
            .chars()
            .map(|ch| if ch.is_ascii_digit() { '#' } else { ch })
            .collect::<String>()
            .chars()
            .take(110)
            .collect();
        let e = groups.entry(key).or_insert((0, line.to_owned()));
        e.0 += 1;
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
    println!("warnings ({} kinds), e.g.:", groups.len());
    for (k, (n, eg)) in groups.iter().take(40) {
        println!("  {n:4} x {k}\n         {eg}");
    }
    if band > 0 {
        let over: Vec<_> = starts
            .iter()
            .zip(&rows)
            .filter(|((start, level), _)| *level > start + band)
            .map(|((start, level), (a, _, _))| format!("{a}: {start} -> {level}"))
            .collect();
        assert!(over.is_empty(), "bots above their ceiling: {over:?}");
        for (i, (b0, b1)) in before.iter().zip(&after).enumerate() {
            assert!(
                *b0 == 0 || *b1 > 0,
                "levels {}-{} emptied: {before:?} -> {after:?}",
                i * 10,
                i * 10 + 9
            );
        }
    }
    assert_eq!(server.shutdown(), 0);
}

/// The user's test of 2026-12-07: bots logged out in Flaris on a shop trip all woke at the general store when the player came to
/// town, then flew off to their grounds. A bot's place is its hunting ground, not the town of its errand: bot 0 is sent to town
/// ("return to town", as a shop trip takes it there) and gated out there; its place stays its ground, a player in town does not
/// wake it, a player at its ground does, and it logs in on its ground.
#[test]
fn v6_a_bot_gated_out_in_town_wakes_on_its_ground() {
    let opts = Rig::v6_options(|o| o.tick_driver = TickDriverKind::RealTime).unwrap();
    flyff_e2e::rig::run_test(300, town(opts)).unwrap();
}

async fn town(opts: TestServerOptions) -> Result<()> {
    use flyff_bot::playerbots::gate::{Gating, Seen, Spot, Watch};
    use std::sync::{Arc, Mutex};
    if std::env::var("FLYFF_TOWN_LOG").is_ok() {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        let _ = tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().with_ansi(false))
            .with(
                tracing_subscriber::filter::Targets::new()
                    .with_target("playerbots", tracing::Level::DEBUG),
            )
            .try_init();
    }
    tokio::task::spawn_blocking(move || -> Result<()> {
        let server = TestServer::start(opts)?;
        let real = flyff_server::playerbots::watch(server.admin_ops());
        let player: Arc<Mutex<Option<Spot>>> = Arc::new(Mutex::new(None));
        let p2 = Arc::clone(&player);
        let watch = Watch(Arc::new(move || {
            let (real, fake) = (Arc::clone(&real.0), *p2.lock().unwrap());
            Box::pin(async move {
                let mut seen = (real)().await;
                if let Some(spot) = fake {
                    seen.push(Seen {
                        character: u32::MAX,
                        spot,
                        y: 0.0,
                    });
                }
                seen
            })
        }));
        let h = Host::start(HostConfig {
            addr: server.local_addr(),
            admin_token: server.admin_token()?,
            count: 1,
            account_prefix: "pbot".to_owned(),
            lean: true,
            login_every: Duration::from_millis(100),
            threads: 2,
            table: Arc::new(server.hunting_table()),
            personalities: Vec::new(),
            shops: Arc::new(server.shop_table()),
            min_level: 20,
            level_spread: 0,
            band: 0,
            start_gold: 0,
            kit_level: 0,
            fashion: false,
            party_chatter: 100,
            gating: Gating {
                radius: 300.0,
                logout_after: Duration::from_secs(5),
            },
            watch: Some(watch),
            catch_up: Arc::new(Vec::new()),
            exp_next: Arc::new(Vec::new()),
            exp_rate: 1.0,
            spots: Vec::new(),
            store_path: None,
            desk: None,
            friend_presence: Default::default(),
            town: Default::default(),
        })?;
        let s = &h.stats;
        wait(10, "a home", || h.spot(0).is_some())?;
        let home = h.spot(0).unwrap();
        // the player at its home: it wakes, is put there and picks its ground
        *player.lock().unwrap() = Some(Spot {
            x: home.x + 20.0,
            ..home
        });
        wait(90, "on its home ground", || {
            s.brain.homes_placed.load(Ordering::Relaxed) >= 1
                && s.roster().iter().any(|(_, e)| e.ground.is_some())
        })
        .map_err(|e| {
            anyhow::anyhow!(
                "{e}: online {}, placed {}, roster {:?}, home {home:?}, place {:?}, failures {:?}",
                s.online.load(Ordering::Relaxed),
                s.brain.homes_placed.load(Ordering::Relaxed),
                s.roster(),
                h.spot(0),
                s.failure_log.lock().unwrap()
            )
        })?;
        // an errand in town ("return to town", where a shop trip takes it); the player leaves at once: gated out in town
        let character = h.character(0);
        let out = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(server.admin_ops().game(
                flyff_game::input::AdminCmd::TeleportCharacter(
                    flyff_game::admin::actions::world::TeleportCharacter {
                        characters: vec![flyff_common::CharacterId(character)],
                        world: flyff_common::WorldId(1),
                        layer: flyff_common::LayerId(0),
                        pos: flyff_common::math::Vec3::ZERO,
                        mode: flyff_game::admin::actions::world::TeleportMode::Unstuck,
                    },
                ),
                flyff_game::input::AdminActor::Console,
            ));
        ensure!(out.is_ok(), "the teleport to town: {out:?}");
        std::thread::sleep(Duration::from_secs(3));
        let probe = flyff_server::playerbots::watch(server.admin_ops());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let in_town = rt
            .block_on((probe.0)())
            .into_iter()
            .find(|x| x.character == character)
            .map(|x| x.spot);
        println!("after the errand it stands at {in_town:?}, home {home:?}");
        ensure!(
            in_town.is_some_and(|p| p.dist(&home).is_none_or(|d| d > 300.0)),
            "the errand did not take it to town: {in_town:?}"
        );
        *player.lock().unwrap() = Some(Spot {
            world: 9999,
            ..home
        });
        wait(60, "gated out", || s.online.load(Ordering::Relaxed) == 0)?;
        let place = h.spot(0).unwrap();
        ensure!(
            place.dist(&home).is_some_and(|d| d < 200.0),
            "its place moved to town: {place:?}, home {home:?}"
        );
        // the player in town (Flaris, where "return to town" leads): it stays out
        let flaris = Spot {
            world: 1,
            x: 6968.0,
            z: 3328.0,
        };
        *player.lock().unwrap() = Some(flaris);
        std::thread::sleep(Duration::from_secs(10));
        ensure!(
            s.online.load(Ordering::Relaxed) == 0 || flaris.dist(&home).is_some_and(|d| d < 300.0),
            "it woke in town"
        );
        // the player at its ground: it wakes and is put on its ground again
        let placed = s.brain.homes_placed.load(Ordering::Relaxed);
        *player.lock().unwrap() = Some(Spot {
            x: home.x + 20.0,
            ..home
        });
        // where it really stands (the server's list of who is online), not its place
        let mut last = None;
        wait(90, "back on its ground", || {
            last = rt
                .block_on((probe.0)())
                .into_iter()
                .find(|x| x.character == character)
                .map(|x| x.spot);
            last.is_some_and(|p| p.dist(&home).is_some_and(|d| d < 150.0))
        })
        .map_err(|e| anyhow::anyhow!("{e}: it stands at {last:?}, home {home:?}"))?;
        println!(
            "woke on its ground at {last:?} (placed again: {})",
            s.brain.homes_placed.load(Ordering::Relaxed) > placed
        );
        ensure!(
            s.failures.load(Ordering::Relaxed) == 0,
            "a bot session failed: {:?}",
            s.failure_log.lock().unwrap()
        );
        h.stop();
        ensure!(server.shutdown() == 0, "the server stopped with an error");
        Ok(())
    })
    .await?
}
