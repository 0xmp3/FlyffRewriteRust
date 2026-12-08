//! Town bots, step 1 (`notes/playerbots-town.md`, session 50): roles and counts. A real-time v6 server, no hunters, two idlers and
//! three buff sellers; gating on (100 m) and a player at the Flaris lodestar:
//! 1. the towns come from the revival points (Flaris, Saint Morning, Darkon);
//! 2. the Flaris idler and the first buff seller (a Full Assist of 45) wake, at their levels, on the ring around the lodestar, and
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

/// Waits (real time) until `ok` holds, at most `secs`.
async fn wait(secs: u64, what: &str, mut ok: impl FnMut() -> bool) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        ensure!(Instant::now() < until, "not within {secs} s: {what}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Ok(())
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
    let towns = rig.server.towns();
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
        let d = p.map(|p| (p.x - flaris.x).hypot(p.z - flaris.z));
        println!(
            "slot {i}: {} {} level {} at {p:?}, {d:?} m from the lodestar",
            e.account, e.name, e.level
        );
        ensure!(
            d.is_some_and(|d| d <= 20.0),
            "slot {i} not at the lodestar: {d:?}"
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
            .map(|p| (p.x - flaris.x).hypot(p.z - flaris.z));
        ensure!(d.is_some_and(|d| d <= 20.0), "slot {i} wandered off: {d:?}");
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
            .is_some_and(|p| (p.x - darkon.x).hypot(p.z - darkon.z) <= 20.0)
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
