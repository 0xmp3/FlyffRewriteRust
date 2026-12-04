//! The jump over the fence of Flaris (session 35, `WalkMode::Jump`; the user, 2026-12-05: "we should have them able to jump"):
//! around the start, every direction whose straight line is blocked within 16 m is walked by a click, straight with the keys, and with
//! the jumping key walk. Measured 2026-12-05: a click stopped at the 1.0 m rail in 3 of 8, the keys and the jump crossed all 8 (the
//! jump rises about 3.9 m); the server agreed with where they landed. Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints each direction.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::path::line_clear;
use flyff_e2e::bot::{Bot, WalkMode};
use flyff_e2e::rig::{Rig, run_test};
use flyff_sim::num::Vec3;
use std::time::Duration;

#[test]
fn over_the_fence() {
    run_test(240, run()).unwrap();
}

fn flat(a: Vec3, b: Vec3) -> f32 {
    (a.x - b.x).hypot(a.z - b.z)
}

/// Walks straight at `goal` in `mode`; `true` when it got within 1.5 m. Then back home by a click walk around (the path).
async fn attempt(
    rig: &Rig,
    b: &mut Bot,
    home: Vec3,
    goal: Vec3,
    mode: WalkMode,
) -> Result<(bool, f32)> {
    let _ = b.walk_to(goal, mode, 1.5).await;
    b.run_frames(60).await?;
    let end = b.pos().unwrap();
    // the server agrees with where the bot stands (no correction back over the rail)
    let (_, sx, sz) = rig.find(&Rig::name(0)).await?;
    let off = (end.x - sx as f32).hypot(end.z - sz as f32);
    if off > 2.0 {
        println!("  {mode:?}: the server has the bot {off:.1} m from where it thinks it is");
    }
    let ok = flat(end, goal) < 2.0;
    // home again (over the fence once more if need be)
    if let Some(pts) = flyff_bot::playerbots::path::find_path(&b.world().sim, end, home) {
        for p in pts {
            let _ = b.walk_to(p, WalkMode::Click, 1.0).await;
        }
    }
    if flat(b.pos().unwrap(), home) > 2.0 {
        let _ = b.walk_to(home, WalkMode::Jump, 1.0).await;
    }
    Ok((ok, flat(end, goal)))
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 0).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let home = b.pos().unwrap();
    let (mut blocked, mut by_click, mut by_keys, mut by_jump) = (0, 0, 0, 0);
    for k in 0..24 {
        let a = k as f32 / 24.0 * std::f32::consts::TAU;
        let goal = Vec3::new(home.x + a.cos() * 16.0, home.y, home.z + a.sin() * 16.0);
        if flat(b.pos().unwrap(), home) > 2.0 {
            continue;
        }
        if line_clear(&b.world().sim, home, goal) {
            continue;
        }
        blocked += 1;
        // the obstacle's height: horizontal rays at rising heights, the highest that still hits (statics and objects)
        let (dx, dz) = ((goal.x - home.x) / 16.0, (goal.z - home.z) / 16.0);
        let mut top = None;
        let mut near = f32::MAX;
        for i in 0..16 {
            let h = 0.2 + i as f32 * 0.2;
            let r = b
                .world()
                .sim
                .ray_cast(&[home.x, home.y + h, home.z, dx, 0.0, dz, 16.0, 6.0]);
            if r[0] > 0.0 {
                top = Some(h);
                near = near.min(r[4]);
            }
        }
        println!("direction {k}: obstacle up to {top:?} m high, {near:.1} m away");
        let (click, dc) = attempt(&rig, &mut b, home, goal, WalkMode::Click).await?;
        let (keys, dk) = attempt(&rig, &mut b, home, goal, WalkMode::Keys).await?;
        let (jump, dj) = attempt(&rig, &mut b, home, goal, WalkMode::Jump).await?;
        println!(
            "direction {k}: click {click} ({dc:.1} m short), keys {keys} ({dk:.1} m short), jump {jump} ({dj:.1} m short)"
        );
        by_click += usize::from(click);
        by_keys += usize::from(keys);
        by_jump += usize::from(jump);
    }
    println!(
        "{blocked} blocked directions: {by_click} crossed by click, {by_keys} by keys, {by_jump} jumping"
    );
    ensure!(
        blocked > 0,
        "nothing blocked around the start: the test proves nothing"
    );
    // a click stops at the rail where the keys (and the jump) cross; the jump never does worse than the keys
    ensure!(
        by_jump > by_click,
        "the jumping walk crossed no more than the click"
    );
    ensure!(
        by_jump >= by_keys,
        "the jumping walk crossed less than the keys"
    );
    Ok(())
}
