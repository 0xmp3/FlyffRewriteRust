//! The playerbots' pathfinding (`flyff_bot::playerbots::path`) in Flaris, where the first bots ran against the town's fence: for goals 40 m
//! around the start whose straight line is blocked, a path is found and walked to the end. Lockstep v6, seconds. Needs `FLYFF_RESOURCE` and
//! `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::path::{find_path, line_clear};
use flyff_e2e::bot::WalkMode;
use flyff_e2e::rig::{Rig, run_test};
use flyff_sim::num::Vec3;
use std::time::Instant;

#[test]
fn around_the_fence() {
    run_test(120, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 0).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let home = b.pos().unwrap();
    let (mut blocked, mut walked) = (0, 0);
    for k in 0..16 {
        let a = k as f32 / 16.0 * std::f32::consts::TAU;
        let goal = Vec3::new(home.x + a.cos() * 40.0, home.y, home.z + a.sin() * 40.0);
        let start = b.pos().unwrap();
        if line_clear(&b.world().sim, start, goal) {
            continue;
        }
        blocked += 1;
        let t = Instant::now();
        let path = find_path(&b.world().sim, start, goal);
        let ms = t.elapsed().as_millis();
        let Some(pts) = path else {
            println!("direction {k}: blocked, no path ({ms} ms)");
            continue;
        };
        println!(
            "direction {k}: blocked, path of {} points ({ms} ms)",
            pts.len()
        );
        let mut ok = true;
        for (i, p) in pts.iter().enumerate() {
            if let Err(e) = b.walk_to(*p, WalkMode::Click, 1.5).await {
                println!("  waypoint {i} {p:?}: {e}");
                ok = false;
                break;
            }
        }
        let end = b.pos().unwrap();
        let d = ((end.x - goal.x).powi(2) + (end.z - goal.z).powi(2)).sqrt();
        println!("  walked: {ok}, {d:.1} m from the goal");
        ensure!(
            ok && d < 3.0,
            "direction {k}: the path {pts:?} was not walkable (stopped at {end:?})"
        );
        walked += 1;
        // back to the start for the next direction
        if let Some(back) = find_path(&b.world().sim, end, home) {
            for p in back {
                let _ = b.walk_to(p, WalkMode::Click, 1.5).await;
            }
        }
    }
    println!("{blocked} of 16 directions blocked in a straight line, {walked} walked around");
    ensure!(
        blocked > 0,
        "no blocked direction around the start: the test proves nothing here"
    );
    ensure!(
        walked * 4 >= blocked * 3,
        "only {walked} of {blocked} blocked directions walked around"
    );
    Ok(())
}
