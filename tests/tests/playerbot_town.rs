//! Town bots (`notes/playerbots-town.md`, session 50). A real-time v6 server, no hunters, three idlers and three buff sellers;
//! gating on (200 m: the town's idle spots spread over it) and a player at the Flaris lodestar:
//! 1. the towns come from the revival points (Flaris, Saint Morning, Darkon);
//! 2. the Flaris hanger (an idler of 70-120) and the first buff seller (a Full Assist of 45) wake near the idle spots of Flaris,
//!    dressed, and one of them talks; the Flaris cycler that starts at its leave stage flies off and logs itself out;
//! 3. the bots of Saint Morning and Darkon stay out of sight (gated);
//! 4. their accounts are `pbot6000..` and `pbot7000..`, their classes as dealt (the buff sellers Full Assists and a Ringmaster).
//!
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; about a minute; `-- --nocapture` prints what it saw.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::names::Archetype;
use flyff_bot::playerbots::town::{Role, Roster, TownBots};
use flyff_bot::playerbots::{Host, HostConfig, store};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_server::runtime::TickDriverKind;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[test]
fn town_bots_live_in_their_towns() {
    run_test(300, run()).unwrap();
}

/// Step 2: the town spots of the real data. Flaris gets at least 30 stalls; a player teleported onto a sample of the spots stands
/// at the spot's height (real ground, not inside a house or under it), and the file is written and read back.
#[test]
fn town_spots_are_real_ground() {
    run_test(300, spots()).unwrap();
}

async fn spots() -> Result<()> {
    let rig = Rig::v6_with(1, 1, |o| {
        o.tick_driver = TickDriverKind::RealTime;
    })
    .await?;
    let dir = std::env::temp_dir().join(format!("flyff-town-spots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (towns, warning) = rig.server.towns_laid_out(&dir);
    ensure!(warning.is_none(), "{warning:?}");
    for t in &towns {
        let far = t
            .layout
            .stalls
            .iter()
            .map(|p| (p.x - t.anchor.x).hypot(p.z - t.anchor.z))
            .fold(0.0f32, f32::max);
        println!(
            "{}: {} stalls (out to {far:.0} m), {} idle spots",
            t.key,
            t.layout.stalls.len(),
            t.layout.idle.len()
        );
        let plaza = t
            .layout
            .stalls
            .iter()
            .filter(|p| {
                (p.x - t.anchor.x).hypot(p.z - t.anchor.z) < flyff_bot::playerbots::layout::PLAZA_M
            })
            .count();
        println!("    on the plaza: {plaza}; stalls (x, z, metres from the lodestar):");
        for p in &t.layout.stalls {
            println!(
                "      {:.0} {:.0} {:.0}",
                p.x,
                p.z,
                (p.x - t.anchor.x).hypot(p.z - t.anchor.z)
            );
        }
        ensure!(
            plaza <= t.layout.stalls.len() / 6 + 1,
            "{}: {plaza} stalls on the plaza",
            t.key
        );
    }
    // the first dozen shops line the shop street, not the plaza; the idle spots reach the bank and spread out (the user's test
    // of 2026-12-09: the bank's part of Flaris looked bare, every idle spot was north of the lodestar)
    for t in &towns {
        let first_plaza = t
            .layout
            .stalls
            .iter()
            .take(12)
            .filter(|p| p.dist(t.anchor.x, t.anchor.z) < flyff_bot::playerbots::layout::PLAZA_M)
            .count();
        let bank_near = t
            .layout
            .bank
            .iter()
            .all(|b| t.layout.idle.iter().any(|p| p.dist(b.x, b.z) <= 30.0));
        let sides = t
            .layout
            .idle
            .iter()
            .map(|p| {
                ((p.x - t.anchor.x).atan2(p.z - t.anchor.z) / std::f32::consts::FRAC_PI_2).floor()
                    as i32
            })
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        println!(
            "{}: {first_plaza} of the first 12 stalls on the plaza; idle spots near the bank {bank_near}, on {sides} sides",
            t.key
        );
        ensure!(
            first_plaza <= 2,
            "{}: {first_plaza} of the first 12 stalls on the plaza",
            t.key
        );
        ensure!(bank_near, "{}: no idle spot near the bank", t.key);
        ensure!(sides >= 3, "{}: idle spots on {sides} sides only", t.key);
    }
    ensure!(
        towns[0].key == "flaris" && towns[0].layout.stalls.len() >= 30,
        "Flaris: {} stalls",
        towns[0].layout.stalls.len()
    );
    ensure!(
        towns
            .iter()
            .all(|t| t.layout.stalls.len() >= 10 && t.layout.idle.len() >= 10),
        "a town with few spots"
    );
    let path = dir.join("data").join(flyff_bot::playerbots::layout::FILE);
    ensure!(path.exists(), "no file");
    let (again, _) = rig.server.towns_laid_out(&dir);
    ensure!(again == towns, "read back differently");

    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    // the NPCs around the Flaris lodestar (where the shop streets are)
    let fl = towns[0].anchor;
    a.expect_teleport();
    gm(&mut a, &format!("teleport 1 {:.0} {:.0}", fl.x, fl.z), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(120).await?;
    if std::env::var("FLYFF_TOWN_NPCS").is_ok() {
        let all = rig.server.madrigal_npcs();
        for t in &towns {
            for (n, x, z) in all.iter().cloned() {
                let d = (x - t.anchor.x).hypot(z - t.anchor.z);
                if d < 150.0 && !n.is_empty() {
                    println!("npc {} {n} {x:.0} {z:.0} ({d:.0} m)", t.key);
                }
            }
        }
    }
    let mut worst = 0.0f32;
    for t in &towns {
        // every fifth stall and idle spot
        let sample: Vec<_> = t
            .layout
            .stalls
            .iter()
            .step_by(5)
            .chain(t.layout.idle.iter().step_by(5))
            .copied()
            .collect();
        for p in sample {
            a.expect_teleport();
            gm(&mut a, &format!("teleport 1 {:.1} {:.1}", p.x, p.z), 60).await?;
            a.wait_until(Duration::from_secs(30), |b| b.world_ready())
                .await?;
            a.run_frames(30).await?;
            let at = a.pos().unwrap();
            let dy = (at.y - p.y).abs();
            worst = worst.max(dy);
            if dy > 0.5 {
                println!("{} spot {p:?}: the player stands at {at:?}", t.key);
            }
        }
    }
    println!("sampled spots: worst height difference {worst:.2} m");
    ensure!(
        worst <= 0.5,
        "a spot is not where a player stands: {worst} m"
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// Waits (real time) until `ok` holds, at most `secs`.
async fn wait(secs: u64, what: &str, mut ok: impl FnMut() -> bool) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        ensure!(Instant::now() < until, "not within {secs} s: {what}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Ok(())
}

/// How far `p` is from the nearest idle spot of `t`.
fn off_spot(t: &flyff_bot::playerbots::town::Town, p: flyff_sim::num::Vec3) -> f32 {
    t.layout
        .idle
        .iter()
        .map(|s| (s.x - p.x).hypot(s.z - p.z))
        .fold(f32::MAX, f32::min)
}

async fn run() -> Result<()> {
    {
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
    let rig = Rig::v6_with(1, 1, |o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
    })
    .await?;
    let dir = std::env::temp_dir().join(format!("flyff-town-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (towns, _) = rig.server.towns_laid_out(&dir);
    println!(
        "towns: {:?}",
        towns
            .iter()
            .map(|t| (t.key.as_str(), t.anchor.x, t.anchor.y, t.anchor.z))
            .collect::<Vec<_>>()
    );
    ensure!(
        towns.iter().map(|t| t.key.as_str()).collect::<Vec<_>>()
            == ["flaris", "saintmorning", "darkon"],
        "towns: {towns:?}"
    );
    let flaris = towns[0].anchor;

    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", flaris.x, flaris.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;

    // the personalities as `flyff serve` deals them: slot 0 an idler hanger (Flaris), 1 a cycler (Saint Morning), 2 a cycler of
    // Flaris whose first visit starts at the leave stage (number 6002), 3..=5 buff sellers (Flaris 45, Saint Morning, Darkon 105)
    let roster = Roster {
        hunters: 0,
        idlers: 3,
        buffers: 3,
        shops: 0,
    };
    let file = std::env::temp_dir()
        .join(format!("flyff-town-{}", std::process::id()))
        .join("data")
        .join(store::FILE);
    let _ = std::fs::remove_file(&file);
    let (personalities, _, _) =
        store::load_or_draw_roster(&file, "pbot", &roster, &Archetype::shares());
    let classes: Vec<Archetype> = personalities.iter().map(|p| p.archetype).collect();
    println!("classes by slot: {classes:?}");
    ensure!(
        classes[3..]
            == [
                Archetype::FullAssist,
                Archetype::FullAssist,
                Archetype::Ringmaster
            ],
        "buff sellers: {classes:?}"
    );

    let ops = rig.server.admin_ops();
    let h = Host::start(HostConfig {
        addr: rig.addr(),
        admin_token: rig.server.admin_token()?,
        count: 0,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: Arc::new(rig.server.hunting_table()),
        personalities,
        shops: Arc::new(rig.server.shop_table()),
        min_level: 0,
        level_spread: 0,
        band: 3,
        start_gold: 1_000_000,
        kit_level: 0,
        fashion: false,
        party_chatter: 0,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 200.0,
            logout_after: Duration::from_secs(5),
        },
        watch: Some(flyff_server::playerbots::watch(Arc::clone(&ops))),
        catch_up: Arc::new(Vec::new()),
        exp_next: Arc::new(rig.server.exp_next()),
        exp_rate: 1.0,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: TownBots {
            idlers: roster.idlers,
            buffers: roster.buffers,
            shops: 0,
            penya_rate: 1.0,
            price_cap: true,
            wander: false,
            towns: towns.clone(),
        },
    })?;
    let s = Arc::clone(&h.stats);
    let entry = |i: u32| {
        s.roster()
            .into_iter()
            .find(|(j, _)| *j == i)
            .map(|(_, e)| e)
    };
    let online = |i: u32| entry(i).is_some_and(|e| e.online);
    assert_eq!(roster.role(0), Role::Idler);
    // the leaving cycler (slot 2) comes online, flies off and logs itself out
    wait(90, "the Flaris town bots online", || {
        online(0) && online(3) && entry(2).is_some()
    })
    .await?;
    let t0 = Instant::now();
    wait(90, "the leaving cycler logged out", || {
        entry(2).is_some_and(|e| !e.online)
    })
    .await?;
    println!(
        "slot 2 (a cycler at its leave stage) logged out after {:?}",
        t0.elapsed()
    );
    // 1. the hanger and the buff seller stay near the spots of Flaris, dressed, and the hanger talks
    let names: Vec<String> = [0, 3].iter().map(|i| entry(*i).unwrap().name).collect();
    // the player goes to the hanger (the idle spots spread over the town: it may stand by the bank, out of earshot)
    if let Some(p) = h.spot(0) {
        let n = a.teleports();
        a.expect_teleport();
        gm(
            &mut a,
            // whole metres: `/teleport` reads `<x> <z>` as integers
            &format!("teleport 1 {:.0} {:.0}", p.x + 2.0, p.z),
            60,
        )
        .await?;
        // the player was not read while the test waited on the host: its backlog comes first, then the teleport
        a.wait_until(Duration::from_secs(90), |b| {
            b.teleports() > n && b.world_ready()
        })
        .await?;
    }
    let heard = a
        .wait_until(Duration::from_secs(150), |b| {
            // a line of the hanger: one of the era's, or one to someone near ("lol Renx51")
            let hanger = b.world().player_named(&names[0]).map(|e| e.id);
            b.chat_log().lines.iter().any(|l| {
                flyff_bot::playerbots::idle::LINES.contains(&l.text.as_str())
                    || hanger.is_some_and(|h| l.obj == h)
            })
        })
        .await;
    println!("names {names:?}");
    for l in &a.chat_log().lines {
        println!("    {}: {}", l.from, l.text);
    }
    heard?;
    // a line that names the hanger gets an answer (two bots talking "like they know each other", the user's test of 2026-12-09)
    let hanger = a.world().player_named(&names[0]).map(|e| e.id).unwrap();
    println!(
        "the player at {:?}, the hanger at {:?}",
        a.pos(),
        a.world().pos_of(hanger)
    );
    let n0 = a.chat_log().lines.len();
    a.chat(flyff_bot::bot::ChatKind::Say, &format!("hey {}", names[0]))
        .await?;
    let answered = a
        .wait_until(Duration::from_secs(30), |b| {
            b.chat_log().lines[n0..].iter().any(|l| l.obj == hanger)
        })
        .await;
    for l in &a.chat_log().lines[n0..] {
        println!("    after hey: [{}] {}", l.obj, l.text);
    }
    answered?;
    // where they stand, as the server sees them (the player's mirror kept their first spawn place)
    let at = |i: u32| h.spot(i).map(|p| flyff_sim::num::Vec3::new(p.x, 0.0, p.z));
    for i in [0, 3] {
        let e = entry(i).unwrap();
        let p = at(i);
        let d = p.map(|p| off_spot(&towns[0], p));
        println!(
            "slot {i}: {} {} level {} at {p:?}, {d:?} m from an idle spot",
            e.account, e.name, e.level
        );
        ensure!(
            d.is_some_and(|d| d <= 25.0),
            "slot {i} not near the idle spots: {d:?}"
        );
    }
    ensure!(
        entry(0).unwrap().account == "pbot6000",
        "{:?}",
        entry(0).unwrap().account
    );
    ensure!(
        entry(3).unwrap().account == "pbot7000",
        "{:?}",
        entry(3).unwrap().account
    );
    ensure!(
        entry(3).unwrap().level == 45,
        "buff seller level {}",
        entry(3).unwrap().level
    );
    let hanger = entry(0).unwrap().level;
    ensure!((70..=120).contains(&hanger), "hanger level {hanger}");
    // not standing inside each other
    let (p0, p3) = (at(0).unwrap(), at(3).unwrap());
    ensure!(
        (p0.x - p3.x).hypot(p0.z - p3.z) >= 1.5,
        "two bots on one spot: {p0:?} {p3:?}"
    );
    let (gear, look) = (
        s.brain.equipped.load(Ordering::Relaxed),
        s.brain.fashion_worn.load(Ordering::Relaxed),
    );
    println!("dressed: {gear} pieces of gear, {look} of fashion put on");
    ensure!(gear >= 4, "the town bots are not dressed: {gear}");
    // 2. the leaving cycler stays away (minutes), the other towns' bots stay out
    ensure!(!online(2), "slot 2 came back at once");
    for i in [1, 4, 5] {
        ensure!(!online(i), "slot {i} online away from its town");
    }
    // 3. the player goes to Darkon: its buff seller (slot 5, a Ringmaster of 105) wakes there, put on its town from Flaris
    let darkon = towns[2].anchor;
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", darkon.x, darkon.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    wait(90, "the Darkon buff seller online", || online(5)).await?;
    let e = entry(5).unwrap();
    wait(30, "the Darkon buff seller in Darkon", || {
        at(5).is_some_and(|p| off_spot(&towns[2], p) <= 25.0)
    })
    .await?;
    println!(
        "slot 5: {} {} level {} at {:?}",
        e.account,
        e.name,
        e.level,
        at(5)
    );
    ensure!(e.level == 105, "slot 5 level {}", e.level);
    // the Flaris bots log out behind the player
    wait(30, "the Flaris bots gated out", || !online(0) && !online(3)).await?;
    println!(
        "failures {}: {:?}",
        s.failures.load(Ordering::Relaxed),
        s.failure_log.lock().unwrap()
    );
    h.stop();
    let _ = std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap());
    Ok(())
}

/// Steps 3-4: shop bots. Twelve of them, a player in Flaris (rates.gold_drop 10, the user's): the Flaris stalls open with titles
/// of the era, a visit lists their goods and prices (printed with the item names), and the player buys from one (the penya and
/// the item move). Then the market of the real data for a level 30 and a level 120 (printed, the user's check).
#[test]
fn shop_bots_open_stalls() {
    run_test(300, shops()).unwrap();
}

async fn shops() -> Result<()> {
    {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        let _ = tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().with_ansi(false))
            .with(
                tracing_subscriber::filter::Targets::new()
                    .with_target("playerbots", tracing::Level::INFO),
            )
            .try_init();
    }
    let rig = Rig::v6_with(1, 1, |o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
    })
    .await?;
    let dir = std::env::temp_dir().join(format!("flyff-town-shops-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (towns, _) = rig.server.towns_laid_out(&dir);
    let shops = 12;
    // the player stands amid the Flaris stalls of the twelve shops (the first ones line the shop street south of the lodestar)
    let mine: Vec<flyff_sim::num::Vec3> = (0..shops)
        .filter_map(|s| {
            let r = Roster {
                hunters: 0,
                idlers: 0,
                buffers: 0,
                shops,
            };
            let (t, k) = flyff_bot::playerbots::town::stall_of(&r, &towns, s)?;
            (t == 0).then(|| towns[0].layout.stalls[k].pos())
        })
        .collect();
    let n = mine.len().max(1) as f32;
    let (cx, cz) = (
        mine.iter().map(|p| p.x).sum::<f32>() / n,
        mine.iter().map(|p| p.z).sum::<f32>() / n,
    );
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.expect_teleport();
    gm(&mut a, &format!("teleport 1 {cx:.0} {cz:.0}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let ops = rig.server.admin_ops();
    let h = Host::start(HostConfig {
        addr: rig.addr(),
        admin_token: rig.server.admin_token()?,
        count: 0,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: Arc::new(rig.server.hunting_table()),
        personalities: Vec::new(),
        shops: Arc::new(rig.server.shop_table()),
        min_level: 0,
        level_spread: 0,
        band: 3,
        start_gold: 1_000_000,
        kit_level: 0,
        fashion: false,
        party_chatter: 0,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 100.0,
            logout_after: Duration::from_secs(5),
        },
        watch: Some(flyff_server::playerbots::watch(Arc::clone(&ops))),
        catch_up: Arc::new(Vec::new()),
        exp_next: Arc::new(rig.server.exp_next()),
        exp_rate: 1.0,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: TownBots {
            idlers: 0,
            buffers: 0,
            shops,
            penya_rate: 10.0,
            price_cap: true,
            wander: false,
            towns: towns.clone(),
        },
    })?;
    let roster = Roster {
        hunters: 0,
        idlers: 0,
        buffers: 0,
        shops,
    };
    let in_flaris: Vec<u32> = (0..shops)
        .filter(|s| {
            flyff_bot::playerbots::town::stall_of(&roster, &towns, *s).is_some_and(|(t, _)| t == 0)
        })
        .collect();
    println!("Flaris shop slots: {in_flaris:?}");
    ensure!(in_flaris.len() >= 5, "few Flaris shops: {in_flaris:?}");
    // those in view of the player (the plaza's stall stands apart)
    let want = mine
        .iter()
        .filter(|p| (p.x - cx).hypot(p.z - cz) <= 50.0)
        .count();
    ensure!(want >= 4, "few Flaris stalls together: {mine:?}");
    let seen = a
        .wait_until(Duration::from_secs(120), |b| {
            b.vendors_in_view().len() >= want
        })
        .await;
    let stalls = a.vendors_in_view();
    println!("stalls in view: {}", stalls.len());
    let s = Arc::clone(&h.stats);
    if seen.is_err() {
        println!(
            "failures {}: {:?}",
            s.failures.load(Ordering::Relaxed),
            s.failure_log.lock().unwrap()
        );
    }
    seen?;
    let shared = Arc::clone(&a.shared);
    let name = |id: u32| shared.item(id).map_or(format!("#{id}"), |r| r.name.clone());
    let mut cheapest: Option<(u32, u32, u32, i32)> = None;
    for (vendor, title) in &stalls {
        let Some(v) = a.vendor_visit(*vendor).await? else {
            println!("{title:?}: no answer");
            continue;
        };
        println!("{title:?}: {} goods", v.entries.len());
        ensure!(!v.entries.is_empty(), "an empty stall {title:?}");
        for e in &v.entries {
            println!(
                "    {} +{} x{} @ {}",
                name(e.item.item_id),
                e.item.ability_option,
                e.count,
                e.price
            );
            if cheapest.is_none_or(|c| e.price < c.3) {
                cheapest = Some((*vendor, e.slot, e.item.item_id, e.price));
            }
        }
        a.vendor_leave(*vendor).await?;
    }
    // buy the cheapest good
    let (vendor, slot, item, price) = cheapest.unwrap();
    gm(&mut a, "getgold 100000000", 30).await?;
    let r = a.vendor_buy(vendor, slot, item, 1).await?;
    println!(
        "bought {} for {price}: wallet {:?}, count {:?}, texts {:?}",
        name(item),
        r.wallet,
        r.count,
        r.texts
    );
    ensure!(r.count.1 > r.count.0, "nothing bought");
    ensure!(
        r.wallet.0 - r.wallet.1 == i64::from(price),
        "paid {:?}",
        r.wallet
    );
    h.stop();

    // the market of the real data: what a level 30 and a level 120 find (prices at x10)
    use flyff_bot::playerbots::market::{self, ShopKind, ShopSpec};
    let items: Vec<&flyff_bot::bot::assets::ItemRow> = shared.items().collect();
    let npc_sold: std::collections::BTreeSet<u32> = rig
        .server
        .shop_table()
        .vendors
        .iter()
        .flat_map(|v| v.items.iter().copied())
        .collect();
    let fashion = flyff_bot::playerbots::stall::fashion_ids();
    for (kind, band) in [
        (ShopKind::Gear, (30, 44)),
        (ShopKind::Drops, (30, 44)),
        (ShopKind::Drops, (105, 120)),
        (ShopKind::Gear, (105, 120)),
        (ShopKind::Materials, (1, 15)),
        (ShopKind::Cash, (1, 15)),
        (ShopKind::Supplies, (1, 15)),
    ] {
        let spec = ShopSpec {
            kind,
            band,
            greed: 1.0,
            seed: 7,
        };
        let st = market::stock(&spec, &items, &npc_sold, &fashion, 10.0, true);
        println!("{kind:?} {band:?}: {:?}", st.title);
        for w in &st.wares {
            println!(
                "    {} +{} x{} @ {}",
                name(w.item),
                w.upgrade,
                w.count,
                w.price
            );
        }
        ensure!(!st.wares.is_empty(), "{kind:?} {band:?} sells nothing");
    }
    // cash-shop goods beside the others without the cap (the user, 2026-12-10: "cs items are still too rare"): the second shop
    // of every town is a cash shop, gear shops add fashion (or a pet), supply shops cash-shop consumables; none under the cap
    let cash_good = |id: u32| {
        items.iter().any(|r| {
            r.id == id
                && (fashion.contains(&id)
                    || r.kind3 == flyff_common::defs::itemkind::IK3_PET
                    || r.kind1 == flyff_common::defs::itemkind::IK1_CHARGED)
        })
    };
    for t in &towns {
        ensure!(
            market::spec(&t.key, 1, 8000).kind == ShopKind::Cash,
            "{}: the second shop is not a cash shop",
            t.key
        );
    }
    for (kind, band, seed) in [
        (ShopKind::Gear, (30, 44), 7u64),
        (ShopKind::Gear, (90, 104), 8),
        (ShopKind::Supplies, (1, 15), 9),
    ] {
        let spec = ShopSpec {
            kind,
            band,
            greed: 1.0,
            seed,
        };
        let off = market::stock(&spec, &items, &npc_sold, &fashion, 10.0, false);
        let on = market::stock(&spec, &items, &npc_sold, &fashion, 10.0, true);
        let n_off = off.wares.iter().filter(|w| cash_good(w.item)).count();
        let n_on = on.wares.iter().filter(|w| cash_good(w.item)).count();
        println!("{kind:?} {band:?}: {n_off} cash goods without the cap, {n_on} with it");
        for w in off.wares.iter().filter(|w| cash_good(w.item)) {
            println!("    {} x{} @ {}", name(w.item), w.count, w.price);
        }
        ensure!(
            n_off >= 1,
            "{kind:?} {band:?}: no cash goods without the cap"
        );
        ensure!(n_on == 0, "{kind:?} {band:?}: cash goods under the cap");
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// `gameplay.vendor_price_cap = false` (the user's toggle, 2026-12-09): a cash shop opens with pets, fashion and cash-shop goods at
/// their millions (with the 2006 cap every good was refused), and a player buys one. Twenty shop bots (a cash shop is the
/// second shop of each town since 2026-12-10).
#[test]
fn cash_shops_without_the_price_cap() {
    run_test(300, cash()).unwrap();
}

async fn cash() -> Result<()> {
    let rig = Rig::v6_with(1, 1, |o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
        o.config_overrides.push((
            "gameplay.vendor_price_cap".to_owned(),
            toml::Value::Boolean(false),
        ));
    })
    .await?;
    let dir = std::env::temp_dir().join(format!("flyff-town-cash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (towns, _) = rig.server.towns_laid_out(&dir);
    let flaris = towns[0].anchor;
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", flaris.x, flaris.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let shops = 20;
    let roster = Roster {
        hunters: 0,
        idlers: 0,
        buffers: 0,
        shops,
    };
    let cash_slot = (0..shops)
        .find(|s| {
            flyff_bot::playerbots::town::shop_spec(&roster, &towns, *s).is_some_and(|sp| {
                sp.kind == flyff_bot::playerbots::market::ShopKind::Cash
                    && flyff_bot::playerbots::town::stall_of(&roster, &towns, *s)
                        .is_some_and(|(t, _)| t == 0)
            })
        })
        .expect("a cash shop in Flaris");
    let ops = rig.server.admin_ops();
    let h = Host::start(HostConfig {
        addr: rig.addr(),
        admin_token: rig.server.admin_token()?,
        count: 0,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: Arc::new(rig.server.hunting_table()),
        personalities: Vec::new(),
        shops: Arc::new(rig.server.shop_table()),
        min_level: 0,
        level_spread: 0,
        band: 3,
        start_gold: 1_000_000,
        kit_level: 0,
        fashion: false,
        party_chatter: 0,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 300.0,
            logout_after: Duration::from_secs(5),
        },
        watch: Some(flyff_server::playerbots::watch(Arc::clone(&ops))),
        catch_up: Arc::new(Vec::new()),
        exp_next: Arc::new(rig.server.exp_next()),
        exp_rate: 1.0,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: TownBots {
            idlers: 0,
            buffers: 0,
            shops,
            penya_rate: 10.0,
            price_cap: false,
            wander: false,
            towns: towns.clone(),
        },
    })?;
    let s = Arc::clone(&h.stats);
    let online = |i: u32| s.roster().into_iter().any(|(j, e)| j == i && e.online);
    wait(120, "the cash shop bot online", || online(cash_slot)).await?;
    let name = s
        .roster()
        .into_iter()
        .find(|(j, _)| *j == cash_slot)
        .map(|(_, e)| e.name)
        .unwrap();
    // walk to it (the stall must be in view) and find its stall among those in view
    let (_, k) = flyff_bot::playerbots::town::stall_of(&roster, &towns, cash_slot).unwrap();
    let stall = towns[0].layout.stalls[k];
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", stall.x, stall.z + 3.0),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let vendor = a
        .wait_until(Duration::from_secs(60), |b| {
            b.player_named(&name)
                .is_some_and(|p| b.vendors_in_view().iter().any(|(v, _)| *v == p.obj))
        })
        .await
        .map(|_| a.player_named(&name).unwrap().obj);
    if vendor.is_err() {
        println!(
            "stalls in view {:?}; failures {:?}",
            a.vendors_in_view(),
            s.failure_log.lock().unwrap()
        );
    }
    let vendor = vendor?;
    let visit = a
        .vendor_visit(vendor)
        .await?
        .expect("no answer from the cash shop");
    let shared = Arc::clone(&a.shared);
    let iname = |id: u32| shared.item(id).map_or(format!("#{id}"), |r| r.name.clone());
    for e in &visit.entries {
        println!("    {} x{} @ {}", iname(e.item.item_id), e.count, e.price);
    }
    ensure!(
        visit
            .entries
            .iter()
            .filter(|e| e.price >= 25_000_000)
            .count()
            >= 3,
        "no cash-shop goods at their millions"
    );
    // a player buys the cheapest good of 25m or more
    let e = visit
        .entries
        .iter()
        .filter(|e| e.price >= 25_000_000)
        .min_by_key(|e| e.price)
        .unwrap()
        .clone();
    gm(&mut a, "getgold 200000000", 30).await?;
    let r = a.vendor_buy(vendor, e.slot, e.item.item_id, 1).await?;
    println!(
        "bought {} for {}: wallet {:?}, count {:?}",
        iname(e.item.item_id),
        e.price,
        r.wallet,
        r.count
    );
    ensure!(r.count.1 > r.count.0, "nothing bought");
    ensure!(
        r.wallet.0 - r.wallet.1 == i64::from(e.price),
        "paid {:?}",
        r.wallet
    );
    h.stop();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// Step 6: a buff seller. One Full Assist of 45 in Flaris (rates.gold_drop 10: its price is 100k), a player beside it says
/// "buff pls" in the general chat: the seller answers "trade me 100k", the player opens a trade, puts in 100k and presses OK
/// and confirm; the seller does the same, then buffs the player. The penya moved (the player is 100k poorer) and the player
/// wears buffs it did not have.
#[test]
fn buff_sellers_sell_by_trade() {
    run_test(300, sale()).unwrap();
}

async fn sale() -> Result<()> {
    {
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
    let rig = Rig::v6_with(1, 1, |o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
    })
    .await?;
    let dir = std::env::temp_dir().join(format!("flyff-town-sale-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (towns, _) = rig.server.towns_laid_out(&dir);
    let flaris = towns[0].anchor;
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", flaris.x, flaris.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "getgold 1000000", 30).await?;

    let roster = Roster {
        hunters: 0,
        idlers: 0,
        buffers: 1,
        shops: 0,
    };
    let file = dir.join("data").join(store::FILE);
    let (personalities, _, _) =
        store::load_or_draw_roster(&file, "pbot", &roster, &Archetype::shares());
    let ops = rig.server.admin_ops();
    let h = Host::start(HostConfig {
        addr: rig.addr(),
        admin_token: rig.server.admin_token()?,
        count: 0,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: Arc::new(rig.server.hunting_table()),
        personalities,
        shops: Arc::new(rig.server.shop_table()),
        min_level: 0,
        level_spread: 0,
        band: 3,
        start_gold: 0,
        kit_level: 0,
        fashion: false,
        party_chatter: 0,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 200.0,
            logout_after: Duration::from_secs(30),
        },
        watch: Some(flyff_server::playerbots::watch(Arc::clone(&ops))),
        catch_up: Arc::new(Vec::new()),
        exp_next: Arc::new(rig.server.exp_next()),
        exp_rate: 1.0,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: TownBots {
            idlers: 0,
            buffers: 1,
            shops: 0,
            penya_rate: 10.0,
            price_cap: true,
            wander: false,
            towns: towns.clone(),
        },
    })?;
    let s = Arc::clone(&h.stats);
    let entry = || {
        s.roster()
            .into_iter()
            .find(|(j, _)| *j == 0)
            .map(|(_, e)| e)
    };
    wait(120, "the buff seller online", || {
        entry().is_some_and(|e| e.online)
    })
    .await?;
    let seller = entry().unwrap();
    // the player goes to it (and gives it time to set up: stats, skills, the stick)
    let at = h.spot(0).unwrap();
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.1} {:.1}", at.x + 2.0, at.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(600).await?;
    let obj = a
        .world()
        .player_named(&seller.name)
        .map(|e| e.id)
        .ok_or_else(|| anyhow::anyhow!("the seller {} is not in view", seller.name))?;
    let gold0 = a.items().gold();
    let buffs0 = a.buffs().len();
    a.chat(flyff_bot::bot::ChatKind::Say, "buff pls").await?;
    let answered = a
        .wait_until(Duration::from_secs(30), |b| {
            b.chat_log()
                .lines
                .iter()
                .any(|l| l.obj == obj && l.text.contains("100k"))
        })
        .await;
    for l in &a.chat_log().lines {
        println!("    [{}] {}", l.obj, l.text);
    }
    answered?;
    // the trade: the player asks, the seller accepts, the player puts in the price and presses OK
    a.trade_request(obj).await?;
    a.wait_until(Duration::from_secs(20), |b| b.trade().is_open())
        .await?;
    a.trade_put_gold(100_000).await?;
    a.trade_ok().await?;
    a.wait_until(Duration::from_secs(20), |b| {
        b.trade().session.as_ref().is_none_or(|s| s.last_confirm)
    })
    .await?;
    let ended0 = a.trade().ended.len();
    if a.trade().is_open() {
        a.trade_confirm().await?;
    }
    a.wait_until(Duration::from_secs(20), |b| {
        b.trade().ended.len() > ended0 || !b.trade().is_open()
    })
    .await?;
    let gold1 = a.items().gold();
    println!(
        "gold {gold0} -> {gold1}, trades {:?}",
        a.trade().ended.last().map(|e| &e.kind)
    );
    ensure!(gold0 - gold1 == 100_000, "paid {}", gold0 - gold1);
    // the buffs come
    let buffed = a
        .wait_until(Duration::from_secs(60), |b| b.buffs().len() >= buffs0 + 3)
        .await;
    println!(
        "buffs {buffs0} -> {}, sales {}",
        a.buffs().len(),
        s.brain.buff_sales.load(Ordering::Relaxed)
    );
    buffed?;
    wait(30, "the sale counted", || {
        s.brain.buff_sales.load(Ordering::Relaxed) == 1
    })
    .await?;
    println!(
        "failures {}: {:?}",
        s.failures.load(Ordering::Relaxed),
        s.failure_log.lock().unwrap()
    );
    h.stop();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// Diagnostic (by hand): the Flaris idlers among stalls (twelve idlers: hangers, strollers, cyclers), their places every 10 s for
/// three minutes (the user's test of 2026-12-09: one stood still beside a stall on its board for minutes; session 51: the
/// strollers' stops, "strolls to" in the debug log).
#[test]
#[ignore]
fn cycler_shops_around() {
    run_test(400, cycler()).unwrap();
}

async fn cycler() -> Result<()> {
    {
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
    let rig = Rig::v6_with(1, 1, |o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
    })
    .await?;
    let dir = std::env::temp_dir().join(format!("flyff-town-cycler-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (towns, _) = rig.server.towns_laid_out(&dir);
    let roster = Roster {
        hunters: 0,
        idlers: 12,
        buffers: 0,
        shops: 8,
    };
    let watched: Vec<(u32, Option<flyff_bot::playerbots::idle::Life>)> = (0..12)
        .filter(|s| flyff_bot::playerbots::town::town_of(&roster, &towns, *s) == Some(0))
        .map(|s| (s, flyff_bot::playerbots::idle::life_of(&roster, s)))
        .collect();
    println!("Flaris idlers: {watched:?}");
    let file = dir.join("data").join(store::FILE);
    let (personalities, _, _) =
        store::load_or_draw_roster(&file, "pbot", &roster, &Archetype::shares());
    let flaris = towns[0].anchor;
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", flaris.x, flaris.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let ops = rig.server.admin_ops();
    let h = Host::start(HostConfig {
        addr: rig.addr(),
        admin_token: rig.server.admin_token()?,
        count: 0,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: Arc::new(rig.server.hunting_table()),
        personalities,
        shops: Arc::new(rig.server.shop_table()),
        min_level: 0,
        level_spread: 0,
        band: 3,
        start_gold: 1_000_000,
        kit_level: 0,
        fashion: false,
        party_chatter: 0,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 300.0,
            logout_after: Duration::from_secs(30),
        },
        watch: Some(flyff_server::playerbots::watch(Arc::clone(&ops))),
        catch_up: Arc::new(Vec::new()),
        exp_next: Arc::new(rig.server.exp_next()),
        exp_rate: 1.0,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: TownBots {
            idlers: 12,
            buffers: 0,
            shops: 8,
            penya_rate: 10.0,
            price_cap: true,
            wander: false,
            towns: towns.clone(),
        },
    })?;
    let s = Arc::clone(&h.stats);
    for k in 0..18 {
        tokio::time::sleep(Duration::from_secs(10)).await;
        for (slot, life) in &watched {
            let e = s
                .roster()
                .into_iter()
                .find(|(j, _)| j == slot)
                .map(|(_, e)| e);
            println!(
                "t {:>3}s slot {slot} {life:?}: {:?} at {:?}",
                (k + 1) * 10,
                e.map(|e| (e.name, e.online)),
                h.spot(*slot)
            );
        }
    }
    h.stop();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// A town bot saved in flight lands at its next login (the user's test of 2026-12-09: a cycler logs out as it flies off, and at
/// its next visit it hovered on its board by a stall, every walk failing). The Flaris cycler that starts at its leave stage
/// flies off and logs out; the host starts again (its visits fresh) and the cycler, back in the air, lands first.
#[test]
fn town_bots_saved_in_flight_land_at_login() {
    run_test(300, landing()).unwrap();
}

async fn landing() -> Result<()> {
    let rig = Rig::v6_with(1, 1, |o| {
        o.tick_driver = TickDriverKind::RealTime;
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
    })
    .await?;
    let dir = std::env::temp_dir().join(format!("flyff-town-landing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (towns, _) = rig.server.towns_laid_out(&dir);
    let roster = Roster {
        hunters: 0,
        idlers: 3,
        buffers: 0,
        shops: 0,
    };
    let file = dir.join("data").join(store::FILE);
    let (personalities, _, _) =
        store::load_or_draw_roster(&file, "pbot", &roster, &Archetype::shares());
    let flaris = towns[0].anchor;
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", flaris.x, flaris.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let ops = rig.server.admin_ops();
    let config = || HostConfig {
        addr: rig.addr(),
        admin_token: rig.server.admin_token().unwrap(),
        count: 0,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: Arc::new(rig.server.hunting_table()),
        personalities: personalities.clone(),
        shops: Arc::new(rig.server.shop_table()),
        min_level: 0,
        level_spread: 0,
        band: 3,
        start_gold: 0,
        kit_level: 0,
        fashion: false,
        party_chatter: 0,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 300.0,
            logout_after: Duration::from_secs(5),
        },
        watch: Some(flyff_server::playerbots::watch(Arc::clone(&ops))),
        catch_up: Arc::new(Vec::new()),
        exp_next: Arc::new(rig.server.exp_next()),
        exp_rate: 1.0,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: TownBots {
            idlers: 3,
            buffers: 0,
            shops: 0,
            penya_rate: 10.0,
            price_cap: true,
            wander: false,
            towns: towns.clone(),
        },
    };
    let h = Host::start(config())?;
    let s = Arc::clone(&h.stats);
    let entry = |s: &flyff_bot::playerbots::HostStats| {
        s.roster()
            .into_iter()
            .find(|(j, _)| *j == 2)
            .map(|(_, e)| e)
    };
    wait(90, "the leaving cycler online", || {
        entry(&s).is_some_and(|e| e.online)
    })
    .await?;
    wait(90, "the leaving cycler flew off", || {
        entry(&s).is_some_and(|e| !e.online)
    })
    .await?;
    ensure!(
        s.brain.town_landings.load(Ordering::Relaxed) == 0,
        "a landing at the first login"
    );
    h.stop();
    tokio::time::sleep(Duration::from_secs(3)).await;
    // again: it comes back in the air
    let h = Host::start(config())?;
    let s = Arc::clone(&h.stats);
    wait(90, "the cycler landed at its login", || {
        s.brain.town_landings.load(Ordering::Relaxed) >= 1
    })
    .await?;
    println!(
        "landings {}, failures {:?}",
        s.brain.town_landings.load(Ordering::Relaxed),
        s.failure_log.lock().unwrap()
    );
    h.stop();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
