//! The karma trial before v8 (`RECOVERCHAO_MODE`; server `combat/pvp/trial.rs`): the server's half of `tools/agent/scenarios/trial-v6.mjs`.
//! The offer box and the own numbers with the 7 % cut are the web client's and not checked here. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use anyhow::{Result, ensure};
use flyff_e2e::bot::actions::combat::monsters_in_view;
use flyff_e2e::bot::{Bot, LeaveMode};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_proto::pb;
use flyff_rules::consts::{RECOVERCHAO_MODE, SM_INT_DOWN, SM_STR_DOWN};
use std::time::{Duration, Instant};

/// ColdHearted: 1 stat, 8 h of play, +2000 karma.
const KARMA: i32 = -2050;
const EIGHT_HOURS: i64 = 8 * 3600;

fn karma(b: &Bot) -> i32 {
    b.karma().of(b.obj_id()).unwrap_or_default().0
}

fn in_trial(b: &Bot) -> bool {
    b.karma().mode & RECOVERCHAO_MODE != 0
}

/// The running stat timers: `(SM_x_DOWN, seconds of play left)`.
fn timers(b: &Bot) -> Vec<(usize, i64)> {
    let sm = &b.karma().sm;
    sm.range(SM_STR_DOWN..=SM_INT_DOWN)
        .map(|(k, v)| (*k, *v))
        .collect()
}

async fn ask(b: &mut Bot) -> Result<()> {
    b.send(pb::RecoverChaoModeReq {});
    b.run_frames(60).await?;
    Ok(())
}

async fn relog(b: &mut Bot) -> Result<()> {
    b.leave(LeaveMode::CharSelect).await?;
    b.enter_world().await?;
    b.run_frames(60).await?;
    Ok(())
}

async fn revive(b: &mut Bot) -> Result<()> {
    b.fight_mut().on_revival_request();
    b.expect_teleport();
    b.send(pb::RevivalToLodestarReq {});
    b.wait_until(Duration::from_secs(60), |b| !b.fight().vitals.dead)
        .await?;
    b.run_frames(120).await?;
    b.wait_until(Duration::from_secs(60), Bot::world_ready)
        .await?;
    Ok(())
}

/// The profile has the trial off.
fn switch(on: bool) -> (String, toml::Value) {
    ("gameplay.karma_trial".to_owned(), toml::Value::Boolean(on))
}

async fn start(rig: &Rig) -> Result<Bot> {
    let mut b = rig.bot(0).await?;
    gm(&mut b, "noundying", 10).await?;
    gm(&mut b, "level mercenary 30", 30).await?;
    gm(&mut b, &format!("p_Param 0 {KARMA}"), 30).await?;
    ensure!(
        karma(&b) == KARMA && !in_trial(&b),
        "not ready: karma {}",
        karma(&b)
    );
    Ok(b)
}

/// Death by `/kill`, then the lodestar; a chaotic comes back on Kebaras.
async fn die_and_revive(b: &mut Bot) -> Result<()> {
    gm(b, &format!("kill {}", Rig::name(0)), 60).await?;
    ensure!(
        b.fight().vitals.dead,
        "/kill did not kill, HP {:?}",
        b.fight().vitals.hp
    );
    revive(b).await
}

async fn accept(b: &mut Bot) -> Result<(usize, i64)> {
    ask(b).await?;
    let t = timers(b);
    ensure!(
        in_trial(b) && t.len() == 1,
        "the trial did not begin: mode {:x}, {t:?}",
        b.karma().mode
    );
    let (_, left) = t[0];
    ensure!(
        (EIGHT_HOURS - 5..=EIGHT_HOURS).contains(&left),
        "8 hours: {t:?}"
    );
    Ok(t[0])
}

#[test]
fn the_trial_survives_relog_and_death_and_ends_with_its_timer() {
    run_test(60, async {
        let t0 = Instant::now();
        let mark = |s: String| println!("{:5.2}s  {s}", t0.elapsed().as_secs_f64());
        let rig = Rig::v6_with(1, 1, |o| o.config_overrides.push(switch(true))).await?;
        let mut b = start(&rig).await?;
        die_and_revive(&mut b).await?;
        let first = accept(&mut b).await?;
        mark(format!("accepted: {first:?}"));

        relog(&mut b).await?;
        let t = timers(&b);
        ensure!(
            in_trial(&b) && t.len() == 1 && t[0].0 == first.0,
            "after the relog: {t:?}"
        );
        // a second request changes nothing (v5 rolled the stats again)
        ask(&mut b).await?;
        ensure!(
            timers(&b).len() == 1 && timers(&b)[0].0 == first.0,
            "asked again: {:?}",
            timers(&b)
        );
        die_and_revive(&mut b).await?;
        ensure!(
            in_trial(&b) && timers(&b).len() == 1,
            "after a death: {:?}",
            timers(&b)
        );
        mark("relog, second request and second death keep the trial".to_owned());

        // the timer counts seconds of play (SmMode is only sent at changes: the join tells the rest)
        b.skip_ticks(600 * 15)?;
        relog(&mut b).await?;
        let left = timers(&b)[0].1;
        mark(format!("10 minutes later: {left} s left"));
        ensure!(
            (EIGHT_HOURS - 640..=EIGHT_HOURS - 600).contains(&left),
            "{left} s left"
        );

        // the end (`/RemoveBuff` ends every timer through its expiry; 8 hours are 432 000 ticks, minutes of real time)
        gm(&mut b, "RemoveBuff", 60).await?;
        ensure!(
            !in_trial(&b) && timers(&b).is_empty(),
            "the trial goes on: {:?}",
            timers(&b)
        );
        ensure!(
            (KARMA + 2000..=KARMA + 2010).contains(&karma(&b)),
            "karma {}",
            karma(&b)
        );

        // a semi-chaotic gets no trial
        ask(&mut b).await?;
        ensure!(
            !in_trial(&b) && timers(&b).is_empty(),
            "a trial for karma {}",
            karma(&b)
        );
        Ok(())
    })
    .unwrap();
}

/// Only a part of each spawn line attacks first. The browser scenario `trial-v6` waits beside the nearest Criminal Luia to be killed; beside a
/// peaceful one it waits for ever ("no revival window", December 2026). The trial does not change who is attacked.
#[test]
fn during_the_trial_only_a_luia_that_attacks_first_kills() {
    run_test(60, async {
        let aggressive = (
            "rates.monster_aggressive".to_owned(),
            toml::Value::Float(1.0),
        );
        let rig = Rig::v6_with(1, 1, |o| {
            o.config_overrides.extend([aggressive, switch(true)]);
        })
        .await?;
        let mut b = start(&rig).await?;
        ask(&mut b).await?;
        ensure!(in_trial(&b), "no trial");

        // who attacks first, and who has no such neighbour within 40 m
        gm(&mut b, "undying", 10).await?;
        let (mut angry, mut calm, mut n, mut n_angry) = (None, None, 0, 0);
        for (id, w, x, z) in rig.find_all("Criminal Luia").await? {
            beside(&mut b, w, x, z).await?;
            let near = monsters_in_view(&b);
            let Some(me) = near.iter().find(|m| u64::from(m.id) == id) else {
                continue;
            };
            n += 1;
            n_angry += u32::from(me.aggressive);
            if me.aggressive {
                angry.get_or_insert(id);
            } else if !near.iter().any(|m| m.aggressive && m.dist < 40.0) {
                calm.get_or_insert(id);
            }
        }
        println!(
            "{n} Criminal Luias, {n_angry} attack first; beside: calm {calm:?}, angry {angry:?}"
        );
        let (Some(calm), Some(angry)) = (calm, angry) else {
            anyhow::bail!("not both kinds found")
        };
        // the survey woke the angry ones: mortal again only far away from them
        beside(&mut b, 1, 6968.0, 3328.0).await?;
        gm(&mut b, "noundying", 10).await?;
        relog(&mut b).await?;
        ensure!(
            in_trial(&b) && !b.fight().vitals.dead,
            "not ready after the relog"
        );
        // 8 times 10 s beside it (it walks about, so it is looked up again each time)
        for (id, dies) in [(calm, false), (angry, true)] {
            let mut s = 0;
            for _ in 0..8 {
                let all = rig.find_all("Criminal Luia").await?;
                let Some(m) = all.iter().find(|m| m.0 == id) else {
                    anyhow::bail!("Luia {id} is gone")
                };
                beside(&mut b, m.1, m.2, m.3).await?;
                for _ in 0..10 {
                    if !b.fight().vitals.dead {
                        b.run_frames(60).await?;
                        s += 1;
                    }
                }
                if b.fight().vitals.dead {
                    break;
                }
            }
            let dead = b.fight().vitals.dead;
            println!("Luia {id}, attacks first: {dies}; dead {dead} after {s} s");
            ensure!(dead == dies, "beside Luia {id}: dead {dead}");
        }
        ensure!(in_trial(&b), "the death ended the trial");
        Ok(())
    })
    .unwrap();
}

async fn beside(b: &mut Bot, w: u64, x: f64, z: f64) -> Result<()> {
    b.expect_teleport();
    gm(b, &format!("teleport {w} {x:.0} {:.0}", z - 2.0), 30).await?;
    b.wait_until(Duration::from_secs(30), Bot::world_ready)
        .await?;
    b.run_frames(30).await?;
    Ok(())
}

/// Off (the profile's setting): nobody gets a trial, and one that was running ends at the next login without the karma.
#[test]
fn switched_off() {
    run_test(60, async {
        let home = tempfile::tempdir()?;
        let on_home = home.path().to_path_buf();
        {
            let rig = Rig::v6_with(1, 1, |o| {
                o.home = Some(on_home.clone());
                o.config_overrides.push(switch(true));
            })
            .await?;
            let mut b = start(&rig).await?;
            accept(&mut b).await?;
            b.leave(LeaveMode::CharSelect).await?;
            drop(b);
            rig.stop()?;
        }
        let rig = Rig::v6_with(1, 1, |o| o.home = Some(on_home)).await?;
        let mut b = rig.bot(0).await?;
        b.run_frames(60).await?;
        ensure!(
            !in_trial(&b) && timers(&b).is_empty() && karma(&b) == KARMA,
            "the trial of the other setting: mode {:x}, {:?}, karma {}",
            b.karma().mode,
            timers(&b),
            karma(&b)
        );
        ask(&mut b).await?;
        ensure!(
            !in_trial(&b) && timers(&b).is_empty(),
            "a trial although it is off"
        );
        drop(b);
        rig.stop()
    })
    .unwrap();
}
