//! Town walking (session 51, the user's verdict of 2026-12-10: town bots "keep getting stuck between fences and such"). One
//! lockstep bot walks legs between the spots of a town (idle spots, the bank and shop visits, the fronts of the stalls) as a town
//! bot does, each leg from where the last one ended; a leg that does not arrive within 2 m is a failure (the bot is then put on
//! its goal by GM teleport, so that one bad leg does not spoil the next).
//!
//! `FLYFF_TOWN_WALK=old` walks the way of session 50 (the hunters' grid path, then a straight click); the default walks the town's
//! roads ([`flyff_bot::playerbots::roads`]). `FLYFF_TOWN_WALK_LEGS` (40) and `FLYFF_TOWN_WALK_TOWN` (`flaris`) narrow it.
//!
//! Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints every leg.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::{BotErrorKind, WalkMode};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::time::Duration;

#[test]
fn town_bots_walk_between_their_spots() {
    run_test(1200, legs()).unwrap();
}

/// Session 50's walk ([`flyff_bot::playerbots::idle`] before session 51): the grid path when the line is blocked, then a click.
async fn old_walk(b: &mut flyff_e2e::bot::Bot, p: Vec3) -> Result<()> {
    flyff_bot::playerbots::brain::approach(b, p).await?;
    match b.walk_to(p, WalkMode::Click, 1.5).await {
        Ok(_) => Ok(()),
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn mix(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^ (x >> 33)
}

async fn legs() -> Result<()> {
    let old = std::env::var("FLYFF_TOWN_WALK").is_ok_and(|v| v == "old");
    let n: u64 = std::env::var("FLYFF_TOWN_WALK_LEGS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let which = std::env::var("FLYFF_TOWN_WALK_TOWN").unwrap_or_else(|_| "flaris".to_owned());
    {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        let _ = tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .without_time(),
            )
            .with(
                tracing_subscriber::filter::Targets::new()
                    .with_target("roads", tracing::Level::DEBUG)
                    .with_target("playerbots", tracing::Level::INFO),
            )
            .try_init();
    }
    let rig = Rig::v6(1, 1).await?;
    let dir = std::env::temp_dir().join(format!("flyff-town-walk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let t0 = std::time::Instant::now();
    let (towns, warning) = rig.server.towns_laid_out(&dir);
    println!("towns laid out in {:.1} s", t0.elapsed().as_secs_f32());
    ensure!(warning.is_none(), "{warning:?}");
    for t in &towns {
        println!(
            "{}: {} road nodes, {} links",
            t.key,
            t.layout.roads.len(),
            t.layout.roads.iter().map(|n| n.to.len()).sum::<usize>()
        );
        // the pieces of the network, biggest first
        let adj = flyff_bot::playerbots::roads::adjacency(&t.layout.roads);
        let mut seen = vec![false; adj.len()];
        let mut pieces: Vec<(usize, f32, f32)> = Vec::new();
        for s0 in 0..adj.len() {
            if seen[s0] {
                continue;
            }
            seen[s0] = true;
            let mut stack = vec![s0];
            let mut size = 0;
            while let Some(k) = stack.pop() {
                size += 1;
                for &j in &adj[k] {
                    if !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            pieces.push((size, t.layout.roads[s0].x, t.layout.roads[s0].z));
        }
        pieces.sort_by_key(|p| std::cmp::Reverse(p.0));
        println!(
            "    {} pieces: {:?}",
            pieces.len(),
            &pieces[..pieces.len().min(12)]
        );
    }
    let town = towns
        .iter()
        .find(|t| t.key == which)
        .expect("the town")
        .clone();
    let l = &town.layout;
    // (what, where, how far short it stops: before a stall, not on it)
    let mut goals: Vec<(&str, Vec3, f32)> = Vec::new();
    goals.extend(l.idle.iter().map(|p| ("idle", p.pos(), 0.0)));
    goals.extend(l.bank.iter().map(|p| ("bank", p.pos(), 0.0)));
    goals.extend(l.shops.iter().map(|p| ("shop", p.pos(), 0.0)));
    goals.extend(l.stalls.iter().map(|p| {
        if old {
            ("stall", Vec3::new(p.x + 1.5, p.y, p.z + 1.5), 0.0)
        } else {
            ("stall", p.pos(), 1.5)
        }
    }));
    println!(
        "{}: {} goals, {} legs, walk {}",
        town.key,
        goals.len(),
        n,
        if old { "old" } else { "roads" }
    );
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    b.expect_teleport();
    let a = town.anchor;
    gm(&mut b, &format!("teleport 1 {:.0} {:.0}", a.x, a.z), 60).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    b.run_frames(120).await?;
    let (mut ok, mut failed, mut frames_all) = (0u32, Vec::new(), 0u64);
    for k in 0..n {
        let (kind, goal, off) = goals[(mix(k ^ 0x51) % goals.len() as u64) as usize];
        let from = b.pos().unwrap();
        let f0 = b.frame();
        if old {
            old_walk(&mut b, goal).await?;
        } else {
            flyff_bot::playerbots::roads::walk_near(&mut b, &town, goal, off).await?;
        }
        let at = b.pos().unwrap();
        let d = (at.x - goal.x).hypot(at.z - goal.z);
        let frames = b.frame() - f0;
        frames_all += frames;
        let far = (from.x - goal.x).hypot(from.z - goal.z);
        if d <= 2.0 + off {
            ok += 1;
            println!(
                "leg {k:>2} {kind:<5} {far:>5.0} m in {:>5.1} s: ok",
                frames as f32 / 60.0
            );
        } else {
            println!(
                "leg {k:>2} {kind:<5} {far:>5.0} m in {:>5.1} s: STUCK at ({:.1}, {:.1}, {:.1}), {d:.1} m short of ({:.1}, {:.1})",
                frames as f32 / 60.0,
                at.x,
                at.y,
                at.z,
                goal.x,
                goal.z
            );
            failed.push((kind, at, goal));
            b.expect_teleport();
            gm(
                &mut b,
                &format!("teleport 1 {:.0} {:.0}", goal.x, goal.z),
                60,
            )
            .await?;
            b.wait_until(Duration::from_secs(30), |b| b.world_ready())
                .await?;
            b.run_frames(60).await?;
        }
    }
    println!(
        "{}: {ok} of {n} legs arrived, {} stuck; {:.0} s of walking",
        town.key,
        failed.len(),
        frames_all as f32 / 60.0
    );
    let _ = std::fs::remove_dir_all(&dir);
    if !old {
        // session 51: 450 of 450 legs over the three towns (the old walk: 42 stuck)
        ensure!(
            failed.len() as u64 * 40 <= n,
            "{} of {n} legs stuck",
            failed.len()
        );
    }
    Ok(())
}
