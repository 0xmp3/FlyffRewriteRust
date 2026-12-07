//! Melee against the Bangs (session 42). The level sweep's failed fights: level-19/20 bots swung at Bangs for minutes and the
//! server resolved not one hit (the user's "some bots' attacks do not register", 2026-12-07). Cause: a Bang's stun, a move report
//! of the client during it (our clients show no stun) that wiped the stun state, and `MVRF_NOACTION` left behind, so every swing was
//! dropped until the next login (fixed in `movement/player.rs` and `buff/status.rs`; proven by `level_sweep`: 1,271 dropped swings
//! before, 0 after). This lockstep check makes sure a fight on the Bangs lands its hits. Switches: `FLYFF_BANG_REAL` (real time,
//! lean sim), `FLYFF_BANG_CLAIM` (a second player claims each Bang first), `FLYFF_BANG_AT=x,z`, `FLYFF_BANG_ITEM=id`,
//! `FLYFF_BANG_LEVEL`, `FLYFF_BANG_MORTAL`. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::time::Duration;

#[test]
fn bang_fights() {
    run_test(300, run()).unwrap();
}

async fn run() -> Result<()> {
    // `FLYFF_BANG_REAL=1`: real time with the lean client sim, as the host's bots play
    let real = std::env::var("FLYFF_BANG_REAL").is_ok();
    // `FLYFF_BANG_CLAIM=1`: a second player targets each Bang first and stands by (a bot that gave up on it, within 32 m)
    let claim = std::env::var("FLYFF_BANG_CLAIM").is_ok();
    let n = if claim { 2 } else { 1 };
    let mut rig = Rig::v6_with(n, n, |o| {
        if real {
            o.tick_driver = flyff_server::runtime::TickDriverKind::RealTime;
        }
    })
    .await?;
    rig.lean = real;
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let lv = std::env::var("FLYFF_BANG_LEVEL").unwrap_or_else(|_| "20".to_owned());
    gm(&mut a, &format!("level Mercenary {lv}"), 30).await?;
    if std::env::var("FLYFF_BANG_MORTAL").is_err() {
        gm(&mut a, "undying", 30).await?;
    }
    let table = rig.server.hunting_table();
    let g = table
        .grounds
        .iter()
        .find(|g| g.name == "Bang")
        .expect("a Bang ground");
    let mut c = g.area.centre();
    // `FLYFF_BANG_AT=x,z`: another spot; `FLYFF_BANG_ITEM=id`: a weapon in hand
    if let Ok(at) = std::env::var("FLYFF_BANG_AT") {
        let v: Vec<f32> = at
            .split(',')
            .filter_map(|p| p.trim().parse().ok())
            .collect();
        c.x = v[0];
        c.z = v[1];
    }
    if let Ok(item) = std::env::var("FLYFF_BANG_ITEM") {
        gm(&mut a, &format!("createitem {item} 1"), 30).await?;
        let id: u32 = item.parse().unwrap();
        a.run_frames(30).await?;
        let obj = a
            .items()
            .find(id)
            .map(|i| i.obj_id())
            .expect("the weapon in the bag");
        a.equip(obj).await?;
        println!("holding item {item}");
    }
    println!("Bang ground at ({:.0}, {:.0}), prop {}", c.x, c.z, g.prop);
    a.expect_teleport();
    gm(&mut a, &format!("teleport 1 {:.0} {:.0}", c.x, c.z), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(120).await?;
    let mut other = if claim {
        let mut o = rig.bot(1).await?;
        o.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        o.expect_teleport();
        gm(
            &mut o,
            &format!("teleport 1 {:.0} {:.0}", c.x + 3.0, c.z),
            60,
        )
        .await?;
        o.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        Some(o)
    } else {
        None
    };
    let mut fights = 0;
    let mut silent = 0;
    for _ in 0..if real { 12 } else { 4 } {
        let Some(m) = monsters_in_view(&a)
            .into_iter()
            .filter(|m| m.killable && !m.flying)
            .min_by(|x, y| x.dist.total_cmp(&y.dist))
        else {
            a.run_frames(60).await?;
            continue;
        };
        fights += 1;
        if let Some(o) = other.as_mut() {
            o.target(m.id);
            o.run_frames(10).await?;
        }
        let seq0 = a.fight().seq();
        let me = a.obj_id();
        let mut opts = AttackOpts::melee();
        opts.within = Duration::from_secs(20);
        let out = a.attack_until_dead(m.id, m.pos, opts).await?;
        let hits: Vec<_> = a
            .fight()
            .dealt
            .iter()
            .filter(|h| h.seq > seq0 && h.attacker == me)
            .map(|h| h.damage)
            .collect();
        let texts: Vec<_> = a
            .fight()
            .texts
            .iter()
            .filter(|(s, _)| *s > seq0)
            .map(|(_, t)| *t)
            .collect();
        let here = a.pos().unwrap();
        println!(
            "monster prop {} level {}: swings {}, hits {:?}, texts {texts:?}, killed {}, stuck {}, timed out {}, dist {:.1}, dy {:.1}",
            m.prop,
            m.level,
            out.swings,
            hits,
            out.killed,
            out.stuck,
            out.timed_out,
            flyff_bot::bot::actions::combat::dist(here, out.last_pos),
            out.last_pos.y - here.y
        );
        if out.swings > 5 && hits.is_empty() {
            silent += 1;
        }
    }
    ensure!(fights > 0, "no monster found");
    ensure!(
        silent == 0,
        "{silent} of {fights} fights: swings sent, no hit resolved"
    );
    Ok(())
}
