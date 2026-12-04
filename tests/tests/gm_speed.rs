//! `/speed <percent>` (fork tooling for watching the playerbots, 2026-12-04): the server gives the GM a `DST_SPEED` bonus of that
//! percent (`SetDestParam`, as a speed scroll does; the browser's sim applies it to the walk) and `/speed 0` takes it back.
//! The bot's own sim does not apply `SetDestParam`, so the walk speed itself is seen in the browser, not here.
//! Lockstep v6, seconds. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_common::defs::attribute::DST_SPEED;
use flyff_e2e::rig::{Rig, gm, run_test};

#[test]
fn speed_gives_and_takes_back_the_bonus() {
    run_test(60, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    let me = b.obj_id();
    let bonus = |b: &flyff_e2e::bot::Bot| b.dst().total(me, DST_SPEED as i32);
    let before = bonus(&b);
    gm(&mut b, "speed 300", 30).await?;
    let fast = bonus(&b);
    gm(&mut b, "speed 150", 30).await?;
    let changed = bonus(&b);
    gm(&mut b, "speed 0", 30).await?;
    let after = bonus(&b);
    println!(
        "DST_SPEED: {before} -> /speed 300: {fast} -> /speed 150: {changed} -> /speed 0: {after}"
    );
    ensure!(fast - before == 300, "not +300: {before} -> {fast}");
    ensure!(
        changed - before == 150,
        "a second /speed adds up: {changed}"
    );
    ensure!(after == before, "not back to normal: {after}");
    Ok(())
}
