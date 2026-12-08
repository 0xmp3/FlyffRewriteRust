//! The GM's `/bot` (session 49, `flyff_bot::playerbots::desk`) with the real host on a real-time v6 server: two bots of 20 hunt;
//! a GM player in Flaris
//! 1. `/bot list online`: both are listed;
//! 2. `/bot info <name>`: its class and level;
//! 3. `/bot summon <name>`: the bot comes to the GM, whispers "here" and waits there (it does not go back to its ground);
//! 4. `/bot <name> inv`: the order reaches the bot as the GM's whisper: it invites the GM;
//! 5. `/bot <nobody> follow`: "no bot named".
//!
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; about a minute; `-- --nocapture` prints the answers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::Bot;
use flyff_bot::bot::actions::combat::dist;
use flyff_bot::playerbots::{Host, HostConfig};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_server::runtime::TickDriverKind;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[test]
fn gm_bot_command() {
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

/// Every chat line and `[System]` text the player got after `seq`.
fn lines_after(a: &Bot, seq: u64) -> Vec<String> {
    let mut out: Vec<(u64, String)> = a
        .chat_log()
        .lines
        .iter()
        .filter(|l| l.seq > seq)
        .map(|l| {
            let t = if l.from.is_empty() {
                l.text.clone()
            } else {
                format!("{}: {}", l.from, l.text)
            };
            (l.seq, t)
        })
        .collect();
    out.extend(
        a.notices()
            .since(seq)
            .into_iter()
            .map(|n| (n.seq, n.text.clone())),
    );
    out.sort();
    out.into_iter().map(|(_, t)| t).collect()
}

/// Says `/bot <words>` and returns what came back within 3 s.
async fn bot_cmd(a: &mut Bot, words: &str) -> Result<Vec<String>> {
    let seq = a.fight().seq();
    gm(a, &format!("bot {words}"), 180).await?;
    let got = lines_after(a, seq);
    println!("/bot {words}");
    for l in &got {
        println!("    {l}");
    }
    Ok(got)
}

async fn run() -> Result<()> {
    if std::env::var("FLYFF_GM_LOG").is_ok() {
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
    let ops = rig.server.admin_ops();
    let h = Host::start(HostConfig {
        addr: rig.addr(),
        admin_token: rig.server.admin_token()?,
        count: 2,
        account_prefix: "pbot".to_owned(),
        lean: true,
        login_every: Duration::from_millis(100),
        threads: 2,
        table: Arc::new(rig.server.hunting_table()),
        personalities: Vec::new(),
        shops: Arc::new(rig.server.shop_table()),
        min_level: 20,
        level_spread: 0,
        band: 0,
        start_gold: 1_000_000,
        kit_level: 0,
        fashion: false,
        party_chatter: 0,
        // the server's view for `near` and `summon`; gating off (radius 0)
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 0.0,
            logout_after: Duration::from_secs(60),
        },
        watch: Some(flyff_server::playerbots::watch(Arc::clone(&ops))),
        catch_up: Arc::new(Vec::new()),
        exp_next: Arc::new(rig.server.exp_next()),
        exp_rate: 1.0,
        spots: Vec::new(),
        store_path: None,
        desk: Some(flyff_server::playerbots::desk(Arc::clone(&ops))),
        friend_presence: Default::default(),
    })?;
    let s = Arc::clone(&h.stats);
    wait(60, "both bots in the world", || {
        s.online.load(Ordering::Relaxed) == 2
    })
    .await?;
    let name = s.roster().first().map(|(_, e)| e.name.clone()).unwrap();

    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    // the bots walk off to their ground first
    a.run_frames(60 * 10).await?;

    // 1. list
    let got = bot_cmd(&mut a, "list online").await?;
    ensure!(
        got.iter().any(|l| l.contains("2 bots online")),
        "no list: {got:?}"
    );
    ensure!(
        got.iter().any(|l| l.contains(&name)),
        "{name} not listed: {got:?}"
    );

    // 2. info
    let got = bot_cmd(&mut a, &format!("info {}", name.to_ascii_lowercase())).await?;
    ensure!(
        got.iter().any(|l| l.contains(&name) && l.contains("Lv20")),
        "no info: {got:?}"
    );

    // 3. summon: it comes, says "here" and waits
    let seq = a.fight().seq();
    let got = bot_cmd(&mut a, &format!("summon {name}")).await?;
    ensure!(
        got.iter().any(|l| l.contains("on its way")),
        "no summon: {got:?}"
    );
    let here = a.pos().unwrap();
    let near = |b: &Bot| {
        b.player_named(&name)
            .and_then(|p| b.world().pos_of(p.obj))
            .is_some_and(|p| dist(p, here) < 6.0)
    };
    let came = a.wait_until(Duration::from_secs(30), near).await;
    if came.is_err() {
        let at = a
            .player_named(&name)
            .and_then(|p| a.world().pos_of(p.obj))
            .map(|p| dist(p, here));
        println!(
            "summon: not there: {at:?} m; GM at {here:?}; summoned {}; lines {:?}",
            h.summoned(0),
            lines_after(&a, seq)
        );
        println!(
            "failures {}: {:?}",
            s.failures.load(Ordering::Relaxed),
            s.failure_log.lock().unwrap()
        );
    }
    came?;
    a.wait_until(Duration::from_secs(10), |b| {
        b.chat_log()
            .lines
            .iter()
            .any(|l| l.seq > seq && l.from == name && l.text == "here")
    })
    .await?;
    println!("summon: {name} stands by the GM");
    a.run_frames(60 * 20).await?;
    let gap = a
        .player_named(&name)
        .and_then(|p| a.world().pos_of(p.obj))
        .map_or(f32::MAX, |p| dist(p, here));
    println!("summon: 20 s later {gap:.1} m away");
    ensure!(gap < 8.0, "the summoned bot left: {gap:.1} m");

    // 4. an order: "inv" as the GM's whisper
    let n0 = a.party().invites.len();
    let got = bot_cmd(&mut a, &format!("{name} inv")).await?;
    ensure!(
        got.iter().any(|l| l.contains(&format!("told {name}"))),
        "no order: {got:?}"
    );
    let inv = a.wait_party_invite(n0, 60 * 10).await?;
    println!("inv: invited by #{}", inv.leader_id);

    // 5. a name nobody has
    let got = bot_cmd(&mut a, "zzzz follow").await?;
    ensure!(
        got.iter().any(|l| l.contains("no bot named zzzz")),
        "no refusal: {got:?}"
    );

    h.stop();
    Ok(())
}
