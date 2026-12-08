//! Bots as friends with memory (session 49, `flyff_bot::playerbots::friends`) with the real host on a real-time v6 server, activity
//! gating on (100 m), `bots.friend_presence = "always"`, two bots of 20 (bot 0 a noob):
//! 1. the GM summons bot 0 and asks it to be friends by name: it accepts ("added" or the like) and remembers the player as a friend;
//! 2. a party: the bot invites on the GM's order, they stay together a while, the player leaves: the bot remembers the time;
//! 3. the player goes 1.3 km away: bot 1 (a stranger) is logged out by the gating, bot 0 stays online for its friend;
//! 4. the player logs out and in again: bot 0 greets it by whisper;
//! 5. `/bot info`: the bot's memory of the GM.
//!
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; about two minutes; `-- --nocapture` prints the numbers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::{Bot, LeaveMode};
use flyff_bot::playerbots::friends::Presence;
use flyff_bot::playerbots::names::{Kind, personality};
use flyff_bot::playerbots::{Host, HostConfig};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_server::runtime::TickDriverKind;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn bots_as_friends() {
    run_test(400, run()).unwrap();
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

/// What `name` said to the player after `seq`.
fn said(a: &Bot, name: &str, seq: u64) -> Vec<String> {
    a.chat_log()
        .lines
        .iter()
        .filter(|l| l.seq > seq && l.from == name)
        .map(|l| l.text.clone())
        .collect()
}

/// The `[System]` texts after `seq`.
fn system(a: &Bot, seq: u64) -> Vec<String> {
    a.notices()
        .since(seq)
        .into_iter()
        .map(|n| n.text.clone())
        .collect()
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
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let me = a.character_id();
    let ops = rig.server.admin_ops();
    let noob = (0..4000)
        .map(personality)
        .find(|p| p.kind == Kind::Noob)
        .unwrap();
    let h = Host::start(HostConfig {
        addr: rig.addr(),
        admin_token: rig.server.admin_token()?,
        count: 2,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: Arc::new(rig.server.hunting_table()),
        personalities: vec![noob],
        shops: Arc::new(rig.server.shop_table()),
        min_level: 20,
        level_spread: 0,
        band: 0,
        start_gold: 1_000_000,
        kit_level: 0,
        fashion: false,
        // greetings always (a 60 % chance at 100)
        party_chatter: 500,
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
        desk: Some(flyff_server::playerbots::desk(Arc::clone(&ops))),
        friend_presence: Presence::Always,
        town: Default::default(),
    })?;
    let s = Arc::clone(&h.stats);
    let online = |i: u32| {
        s.roster()
            .into_iter()
            .find(|(j, _)| *j == i)
            .is_some_and(|(_, e)| e.online)
    };
    // the bots get homes on grounds of their level: the player goes to bot 0's
    wait(30, "bot 0's home", || h.spot(0).is_some()).await?;
    let home = h.spot(0).unwrap();
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", home.x, home.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    wait(60, "bot 0 online", || online(0)).await?;
    println!(
        "0. at bot 0's home ({:.0}, {:.0}); bot 1 online {}",
        home.x,
        home.z,
        online(1)
    );
    let name = s
        .roster()
        .into_iter()
        .find(|(j, _)| *j == 0)
        .map(|(_, e)| e.name)
        .unwrap();
    a.run_frames(60 * 3).await?;

    // 1. summoned, asked by name: it accepts
    let seq = a.fight().seq();
    gm(&mut a, &format!("bot summon {name}"), 60).await?;
    a.wait_until(Duration::from_secs(40), |b| {
        said(b, &name, seq).iter().any(|t| t == "here")
    })
    .await?;
    let seq = a.fight().seq();
    let added0 = a.messenger().added.len();
    a.friend_request_name(&name).await?;
    a.wait_until(Duration::from_secs(15), |b| {
        b.messenger().added.len() > added0
    })
    .await?;
    a.run_frames(60 * 2).await?;
    println!("1. friends: {name} said {:?}", said(&a, &name, seq));
    let m = h.memory(0);
    ensure!(
        m.get(&me).is_some_and(|m| m.friend),
        "the bot does not remember the player as a friend: {m:?}"
    );

    // 2. a party of ~20 s
    let n0 = a.party().invites.len();
    gm(&mut a, &format!("bot {name} inv"), 30).await?;
    let inv = a.wait_party_invite(n0, 60 * 15).await?;
    a.party_accept(inv.leader_id).await?;
    a.run_frames(60 * 25).await?;
    a.party_leave().await?;
    a.run_frames(60 * 12).await?;
    let m = h.memory(0);
    let party_s = m.get(&me).map_or(0, |m| m.party_s);
    println!("2. party: {party_s} s remembered");
    ensure!(party_s >= 10, "the party time was not remembered: {m:?}");

    // 3. far away: the stranger goes, the friend stays
    let here = a.pos().unwrap();
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", here.x + 1300.0, here.z + 100.0),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    wait(40, "the stranger logged out", || !online(1)).await?;
    // longer than the gating's logout (5 s, a director round of 2 s, the logout itself)
    a.run_frames(60 * 20).await?;
    println!(
        "3. away: friend online {} (for its friend {}), stranger online {}",
        online(0),
        h.for_friend(0),
        online(1)
    );
    ensure!(online(0) && h.for_friend(0), "the friend was logged out");

    // 4. the player logs out and in: a greeting
    a.leave(LeaveMode::Quit).await?;
    drop(a);
    tokio::time::sleep(Duration::from_secs(4)).await;
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let greeted = a
        .wait_until(Duration::from_secs(30), |b| !said(b, &name, 0).is_empty())
        .await;
    println!("4. back: {name} said {:?}", said(&a, &name, 0));
    ensure!(greeted.is_ok(), "no greeting");

    // 5. its memory of the GM
    let seq = a.fight().seq();
    gm(&mut a, &format!("bot info {name}"), 180).await?;
    let info = system(&a, seq);
    for l in &info {
        println!("5. {l}");
    }
    ensure!(
        info.iter().any(|l| l.contains("knows you: friend")),
        "no memory in /bot info: {info:?}"
    );

    h.stop();
    Ok(())
}
