//! What a logout does before v8: a chaotic who leaves dead wakes on Kebaras, and an EXP box being opened is given up.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Context, Result, ensure};
use flyff_common::defs::obj::CI_EXPBOX;
use flyff_common::defs::text::TID_GAME_EXPBOX_EAT;
use flyff_e2e::bot::{Bot, LeaveMode};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::time::Duration;

/// Flat ground west of Flaris.
const PLACE: &str = "teleport 1 6835 3305";
const KEBARAS: u32 = 2;

async fn relog(b: &mut Bot) -> Result<()> {
    b.leave(LeaveMode::CharSelect).await?;
    b.enter_world().await?;
    b.run_frames(60).await?;
    Ok(())
}

fn world(b: &Bot) -> u32 {
    b.world().world.as_ref().map_or(0, |w| w.id)
}

async fn go(b: &mut Bot, line: &str) -> Result<()> {
    b.expect_teleport();
    gm(b, line, 60).await?;
    b.wait_until(Duration::from_secs(60), Bot::world_ready)
        .await?;
    Ok(())
}

/// Dies by `/kill` at `PLACE` with this karma, leaves dead and comes back.
async fn dead_logout(b: &mut Bot, karma: i32) -> Result<()> {
    go(b, PLACE).await?;
    gm(b, &format!("p_Param 0 {karma}"), 30).await?;
    gm(b, &format!("kill {}", Rig::name(0)), 60).await?;
    ensure!(b.fight().vitals.dead, "/kill did not kill");
    relog(b).await
}

async fn chaotic() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "noundying", 10).await?;
    gm(&mut b, "level mercenary 30", 30).await?;
    dead_logout(&mut b, 0).await?;
    ensure!(world(&b) == 1, "not chaotic, but in world {}", world(&b));
    dead_logout(&mut b, -2050).await?;
    ensure!(world(&b) == KEBARAS, "chaotic, but in world {}", world(&b));
    Ok(())
}

#[test]
fn a_chaotic_who_leaves_dead_wakes_on_kebaras() {
    run_test(60, chaotic()).unwrap();
}

fn tally(b: &Bot, msg: &str) -> u64 {
    b.tally.server.get(msg).copied().unwrap_or(0)
}

fn paid(b: &Bot) -> usize {
    let t = b.fight().texts.iter();
    t.filter(|(_, t)| *t as u32 == TID_GAME_EXPBOX_EAT).count()
}

async fn open(b: &mut Bot) -> Result<()> {
    let boxes = b.ctrls_in_view();
    let id = boxes
        .iter()
        .find(|c| c.prop == CI_EXPBOX)
        .context("no EXP box in view")?
        .id;
    let n = tally(b, "ExpBoxCoolTime");
    b.ctrl_open(id, 2.0).await?;
    ensure!(
        tally(b, "ExpBoxCoolTime") == n + 1,
        "the opening did not begin"
    );
    Ok(())
}

async fn exp_box() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "noundying", 10).await?;
    gm(&mut b, "level mercenary 30", 30).await?;
    gm(&mut b, "addexp 200000", 30).await?;
    dead_logout(&mut b, 0).await?;
    go(&mut b, PLACE).await?;

    // leaving gives the opening up
    open(&mut b).await?;
    relog(&mut b).await?;
    b.run_frames(12 * 60).await?;
    ensure!(paid(&b) == 0, "paid after a logout during the opening");

    // the box is still there and opens again
    open(&mut b).await?;
    b.run_frames(12 * 60).await?;
    ensure!(paid(&b) == 1, "paid {} times", paid(&b));
    Ok(())
}

#[test]
fn a_logout_gives_the_exp_box_opening_up() {
    run_test(60, exp_box()).unwrap();
}
