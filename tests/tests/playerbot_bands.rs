//! The level bands of the playerbots (session 42, `flyff_bot::playerbots::band`; `Documents/Flyff/notes/playerbots-town.md`,
//! step 0) with the real host on a real-time v6 server, EXP x50:
//! 1. two bots start at level 8 (`bots.min_level`: home 8, ceiling 11); they reach 11 and stay there while they keep killing;
//! 2. a level-1 player invites bot 1 (7 levels above): it declines (rule 3);
//! 3. the player, now level 20 on a ground of its level, invites bot 0: it jumps to 20 (rule 1), its ceiling follows the player
//!    (21), it fights along and gains EXP, and it buys the gear of its new level while in the party (the user's test of
//!    2026-12-07: jumped bots kept a vagrant's clothes);
//! 4. the player leaves the party: the bot's home is the level it reached, its ceiling 3 above, and it picks a ground of its level.
//!
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; about three minutes; `-- --nocapture` prints the numbers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_bot::playerbots::{Host, HostConfig};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_server::runtime::TickDriverKind;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[test]
fn v6_level_bands() {
    run_test(600, run()).unwrap();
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
    if std::env::var("FLYFF_BANDS_LOG").is_ok() {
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
        o.config_overrides
            .push(("rates.monster_exp".to_owned(), toml::Value::Float(50.0)));
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(1000),
        ));
    })
    .await?;
    let t = Instant::now();
    let mark = |what: &str| println!("{:6.1}s  {what}", t.elapsed().as_secs_f64());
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
        min_level: 8,
        level_spread: 0,
        band: 3,
        // as the user's world (the jumped bot buys the armour of its new level)
        start_gold: 1_000_000,
        kit_level: 0,
        fashion: false,
        party_chatter: 100,
        gating: flyff_bot::playerbots::gate::Gating {
            radius: 0.0,
            logout_after: Duration::from_secs(60),
        },
        watch: None,
        catch_up: Arc::new(Vec::new()),
        exp_next: Arc::new(rig.server.exp_next()),
        exp_rate: 50.0,
        spots: Vec::new(),
        store_path: None,
        desk: None,
        friend_presence: Default::default(),
        town: Default::default(),
    })?;
    let s = Arc::clone(&h.stats);
    let b = &s.brain;
    let c = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Relaxed);
    let level_of = |i: u32| {
        s.roster()
            .into_iter()
            .find(|(j, _)| *j == i)
            .map_or(0, |(_, e)| e.level)
    };
    let name_of = |i: u32| {
        s.roster()
            .into_iter()
            .find(|(j, _)| *j == i)
            .map(|(_, e)| e.name)
            .unwrap_or_default()
    };

    // 1. the ceiling: both reach 11 and stay there while they kill on
    wait(60, "both bots in the world", || {
        s.online.load(Ordering::Relaxed) == 2
    })
    .await?;
    ensure!(
        h.home_level(0) == 8 && h.ceiling(0) == 11,
        "home {} ceiling {}",
        h.home_level(0),
        h.ceiling(0)
    );
    let mut last = Instant::now();
    wait(300, "both bots at their ceiling (11)", || {
        if last.elapsed() > Duration::from_secs(15) {
            last = Instant::now();
            println!(
                "    levels {} / {}, kills {}, deaths {}, failures {}",
                level_of(0),
                level_of(1),
                c(&b.kills),
                c(&b.deaths),
                s.failures.load(Ordering::Relaxed)
            );
        }
        level_of(0) >= 11 && level_of(1) >= 11
    })
    .await?;
    let kills = c(&b.kills);
    mark(&format!("both at 11 after {kills} kills"));
    wait(180, "six more kills", || c(&b.kills) >= kills + 6).await?;
    mark(&format!(
        "{} kills later: levels {} / {}",
        c(&b.kills) - kills,
        level_of(0),
        level_of(1)
    ));
    ensure!(
        level_of(0) == 11 && level_of(1) == 11,
        "past the ceiling: {} / {}",
        level_of(0),
        level_of(1)
    );

    // 2. a level-1 player invites bot 1 (level 11): it declines
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "undying", 30).await?;
    gm(&mut a, "onekill", 30).await?;
    let n1 = name_of(1);
    gm(&mut a, &format!("summon {n1}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&n1).is_some())
        .await?;
    let m1 = a.player_named(&n1).unwrap();
    a.party_invite(m1.id_player, false).await?;
    let declines = c(&b.party_declines);
    let joins = c(&b.party_joins);
    let until = Instant::now() + Duration::from_secs(60);
    let mut asked = Instant::now();
    while c(&b.party_declines) == declines && Instant::now() < until {
        if asked.elapsed() > Duration::from_secs(5) {
            asked = Instant::now();
            a.party_invite(m1.id_player, false).await?;
        }
        a.run_frames(30).await?;
    }
    ensure!(
        c(&b.party_declines) == declines + 1 && c(&b.party_joins) == joins,
        "bot 1 (level {}) did not decline a level-1 player: declines {}, joins {}",
        level_of(1),
        c(&b.party_declines),
        c(&b.party_joins)
    );
    mark("bot 1 declined the level-1 player");

    // 3. the player at 20 on a ground of its level invites bot 0: it jumps to 20 and levels along
    gm(&mut a, "level Mercenary 20", 30).await?;
    let table = rig.server.hunting_table();
    let g = table
        .grounds
        .iter()
        .filter(|g| {
            g.world == flyff_bot::playerbots::hunting::MADRIGAL && !g.name.starts_with("Boss")
        })
        .min_by_key(|g| g.level.abs_diff(20))
        .unwrap();
    let centre = g.area.centre();
    println!("the player goes to {} (level {})", g.name, g.level);
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", centre.x, centre.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let n0 = name_of(0);
    gm(&mut a, &format!("summon {n0}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&n0).is_some())
        .await?;
    let m0 = a.player_named(&n0).unwrap();
    a.party_invite(m0.id_player, false).await?;
    let until = Instant::now() + Duration::from_secs(60);
    let mut said = Instant::now();
    while !a
        .party()
        .party
        .as_ref()
        .is_some_and(|p| p.members.len() == 2)
    {
        if said.elapsed() > Duration::from_secs(5) {
            said = Instant::now();
            // a bot in battle cannot be invited (the server's `TID_GAME_BATTLE_NOTPARTY` to the player, the 2006 rule): a
            // grinding bot is in battle most of the time, so the player asks again, as a player would
            a.party_invite(m0.id_player, false).await?;
            println!(
                "    waiting for the accept: bot 0 {:?}, joins {}, declines {}",
                s.roster().into_iter().find(|(j, _)| *j == 0),
                c(&b.party_joins),
                c(&b.party_declines)
            );
        }
        ensure!(Instant::now() < until, "bot 0 did not join within 60 s");
        a.run_frames(30).await?;
    }
    mark(&format!(
        "bot 0 is in the party ({:.0} s after the invite)",
        60.0 - until
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
    ));
    let until = Instant::now() + Duration::from_secs(60);
    while (level_of(0) < 20 || h.ceiling(0) != 21) && Instant::now() < until {
        a.run_frames(30).await?;
    }
    ensure!(
        c(&b.party_jumps) == 1 && level_of(0) >= 20 && h.ceiling(0) == 21,
        "no jump to the player's level: jumps {}, level {}, ceiling {}",
        c(&b.party_jumps),
        level_of(0),
        h.ceiling(0)
    );
    mark(&format!(
        "bot 0 joined and jumped to {}, ceiling {}",
        level_of(0),
        h.ceiling(0)
    ));
    // fights for 60 s; the bot fights along (its share of each kill) and buys its armour
    let assists = c(&b.party_assists);
    let bought = c(&b.shop_bought);
    let until = Instant::now() + Duration::from_secs(60);
    let mut player_kills = 0;
    while Instant::now() < until {
        let Some(m) = monsters_in_view(&a)
            .into_iter()
            .filter(|m| m.killable && !m.flying)
            .min_by(|x, y| x.dist.total_cmp(&y.dist))
        else {
            a.run_frames(30).await?;
            continue;
        };
        if !flyff_bot::playerbots::brain::approach(&mut a, m.pos).await? {
            a.run_frames(30).await?;
            continue;
        }
        if a.attack_until_dead(m.id, m.pos, AttackOpts::melee())
            .await?
            .killed
        {
            player_kills += 1;
        }
    }
    mark(&format!(
        "the player killed {player_kills}, the bot assisted {} times; bot level {}",
        c(&b.party_assists) - assists,
        level_of(0)
    ));

    let bought = c(&b.shop_bought) - bought;
    println!("bot 0 bought {bought} pieces while in the party");
    ensure!(
        bought > 0,
        "the jumped bot bought nothing while in the party (a vagrant's clothes at level 20)"
    );

    // 4. the player leaves: the bot lives at its new level
    a.party_leave().await?;
    let until = Instant::now() + Duration::from_secs(60);
    let ground = |s: &flyff_bot::playerbots::HostStats| {
        s.roster()
            .into_iter()
            .find(|(j, _)| *j == 0)
            .and_then(|(_, e)| e.ground)
    };
    while (h.home_level(0) < 20 || ground(&s).is_none()) && Instant::now() < until {
        a.run_frames(30).await?;
    }
    let home = h.home_level(0);
    mark(&format!(
        "after the party: home {home}, ceiling {}, hunts {:?}",
        h.ceiling(0),
        ground(&s)
    ));
    ensure!(
        home >= 20 && h.ceiling(0) == home + 3,
        "the band did not move to its new level: home {home}, ceiling {}",
        h.ceiling(0)
    );
    ensure!(ground(&s).is_some(), "no ground after the party");
    drop(a);
    let server = Arc::clone(&rig.server);
    tokio::task::spawn_blocking(move || h.stop()).await?;
    // the EXP the party brought (the database after the logout): past the jump's level, or EXP within it; before v7 the PXP
    // pool of the level fills first (`fill_pxp`), so it counts too
    let (level, exp, pxp): (u32, i64, i64) = tokio::task::spawn_blocking(move || {
        server.persist().read_blocking(move |conn| {
            Ok(conn.query_row(
                "SELECT c.level, c.exp, COALESCE(json_extract(d.skills, '$.pxp'), 0) FROM characters c                  JOIN accounts a ON a.id = c.account_id JOIN character_docs d ON d.character_id = c.id                  WHERE a.name = 'pbot0000'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
    })
    .await??;
    println!("bot 0 at the end: level {level}, EXP {exp}, PXP {pxp}");
    ensure!(
        level > 20 || exp > 0 || pxp > 0,
        "bot 0 gained no EXP in the party (level {level}, EXP {exp}, PXP {pxp})"
    );
    Ok(())
}
