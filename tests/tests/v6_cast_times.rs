//! `gameplay.v5_cast_times`: the first casting motion, then half of the data's cast time. The same casts with the switch on and off.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use anyhow::{Context, Result, ensure};
use flyff_common::defs::skill::{SI_ASS_CHEER_HEAPUP as HEAP_UP, SI_BIL_PST_ASMODEUS as ASMODEUS};
use flyff_e2e::bot::Bot;
use flyff_e2e::bot::buffs::BUFF_SKILL;
use flyff_e2e::rig::{Rig, gm, run_test};

/// The May Stick (`II_WEA_CHEE_MAY` of the 2006 data).
const STICK: u32 = 180;
/// A knuckle (`II_WEA_KNU_CRAM`).
const KNUCKLE: u32 = 330;
/// The charm that the Billposter's spells use up (`II_WEA_SEC_BIL_CHARM`).
const CHARM: u32 = 2026;
const SWITCH: &str = "FLYFF__GAMEPLAY__V5_CAST_TIMES";

/// Frames from the start of the cast of a buff to its effect.
async fn cast(b: &mut Bot, job: &str, gear: &[u32], skill: u32) -> Result<u64> {
    b.gm_level(job, 90, None).await?;
    for &item in gear {
        gm(b, &format!("createitem {item} 1"), 30).await?;
        let id = b.items().find(item).context("no item")?.obj_id();
        b.equip(id).await?;
    }
    let table: Vec<u32> = b.skills().learned().iter().map(|s| s.id).collect();
    for id in table {
        gm(b, &format!("skilllevel {id} 10"), 5).await?;
    }
    let r = b.use_skill_on_self(skill).await?;
    ensure!(r.accepted(), "{skill} was refused: {r:?}");
    let start = r.ntf.context("no notification")?;
    b.run_frames(8 * 60).await?;
    let buff = b.buffs().get(BUFF_SKILL, skill).context("no effect")?;
    let frames = buff.frame - start.frame;
    println!(
        "skill {skill}: {} ticks, effect after {frames} frames",
        start.casting_ticks
    );
    Ok(frames)
}

/// Heap Up (1000 ms) and Asmodeus (5000 ms).
async fn casts(on: bool) -> Result<(u64, u64)> {
    println!("v5 times: {on}");
    let rig = Rig::v6_with(1, 1, |o| {
        o.env.retain(|(k, _)| k != SWITCH);
        o.env.push((SWITCH.to_owned(), on.to_string()));
    })
    .await?;
    let mut b = rig.bot(0).await?;
    let heap_up = cast(&mut b, "Ringmaster", &[STICK], HEAP_UP).await?;
    let asmodeus = cast(&mut b, "Billposter", &[KNUCKLE, CHARM], ASMODEUS).await?;
    Ok((heap_up, asmodeus))
}

async fn run() -> Result<()> {
    let (v5, v15) = (casts(true).await?, casts(false).await?);
    // Heap Up: V15's quarter ends within the first motion, v5 waits half a second more (a tick is 4 frames)
    let more = v5.0.saturating_sub(v15.0);
    ensure!((26..=34).contains(&more), "Heap Up: {more} frames more");
    // Asmodeus: the first motion and 2.5 s against 1.2 s with the motion in it
    let more = v5.1.saturating_sub(v15.1);
    ensure!((78..=150).contains(&more), "Asmodeus: {more} frames more");
    Ok(())
}

#[test]
fn half_the_time_after_the_first_motion() {
    run_test(60, run()).unwrap();
}
