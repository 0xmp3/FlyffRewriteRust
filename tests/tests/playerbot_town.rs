//! Town bots, step 1 (`notes/playerbots-town.md`, session 50): roles and counts. A real-time v6 server, no hunters, two idlers and
//! three buff sellers; gating on (100 m) and a player at the Flaris lodestar:
//! 1. the towns come from the revival points (Flaris, Saint Morning, Darkon);
//! 2. the Flaris idler and the first buff seller (a Full Assist of 45) wake, at their levels, on idle spots of Flaris (step 2's layout), and
//!    stay there;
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

    // the personalities as `flyff serve` deals them
    let roster = Roster {
        hunters: 0,
        idlers: 2,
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
        classes[2..]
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
            idlers: roster.idlers,
            buffers: roster.buffers,
            shops: 0,
            penya_rate: 1.0,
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
    // slot 0: the first idler (Flaris); slot 2: the first buff seller (Flaris, 45)
    assert_eq!(roster.role(0), Role::Idler);
    wait(90, "the Flaris town bots online", || online(0) && online(2)).await?;
    // let them land and stand
    a.run_frames(60 * 10).await?;
    for i in [0, 2] {
        let e = entry(i).unwrap();
        let p = a
            .player_named(&e.name)
            .and_then(|p| a.world().pos_of(p.obj));
        let d = p.map(|p| off_spot(&towns[0], p));
        println!(
            "slot {i}: {} {} level {} at {p:?}, {d:?} m from an idle spot",
            e.account, e.name, e.level
        );
        ensure!(
            d.is_some_and(|d| d <= 1.5),
            "slot {i} not on an idle spot: {d:?}"
        );
    }
    ensure!(
        entry(0).unwrap().account == "pbot6000",
        "{:?}",
        entry(0).unwrap().account
    );
    ensure!(
        entry(2).unwrap().account == "pbot7000",
        "{:?}",
        entry(2).unwrap().account
    );
    ensure!(
        entry(2).unwrap().level == 45,
        "buff seller level {}",
        entry(2).unwrap().level
    );
    let idler_level = entry(0).unwrap().level;
    ensure!(
        (5..=120).contains(&idler_level),
        "idler level {idler_level}"
    );
    // still there after a while (they stand)
    a.run_frames(60 * 10).await?;
    for i in [0, 2] {
        let e = entry(i).unwrap();
        let d = a
            .player_named(&e.name)
            .and_then(|p| a.world().pos_of(p.obj))
            .map(|p| off_spot(&towns[0], p));
        ensure!(d.is_some_and(|d| d <= 1.5), "slot {i} wandered off: {d:?}");
    }
    // the other towns' bots stay out
    for i in [1, 3, 4] {
        ensure!(!online(i), "slot {i} online away from its town");
        println!("slot {i}: out of sight, place {:?}", h.spot(i));
    }
    // 5. the player goes to Darkon: its buff seller (slot 4, a Ringmaster of 105) wakes there, put on its town from Flaris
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
    wait(90, "the Darkon buff seller online", || online(4)).await?;
    let e = entry(4).unwrap();
    let near = |b: &flyff_bot::bot::Bot| {
        b.player_named(&e.name)
            .and_then(|p| b.world().pos_of(p.obj))
            .is_some_and(|p| off_spot(&towns[2], p) <= 1.5)
    };
    let placed = a.wait_until(Duration::from_secs(30), near).await;
    let p = a
        .player_named(&e.name)
        .and_then(|p| a.world().pos_of(p.obj));
    println!(
        "slot 4: {} {} level {} at {p:?}",
        e.account, e.name, e.level
    );
    placed?;
    ensure!(e.level == 105, "slot 4 level {}", e.level);
    // the Flaris bots log out behind the player
    wait(30, "the Flaris bots gated out", || !online(0) && !online(2)).await?;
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
    let shops = 12;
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
    let want = in_flaris.len();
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
        let st = market::stock(&spec, &items, &npc_sold, &fashion, 10.0);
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
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
