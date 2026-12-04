//! The playerbots' first job change (`flyff_bot::playerbots::jobs`): four vagrants of level 15 get Mercenary, Assist, Magician and
//! Acrobat through the admin API (the host's own path), receive the quest's reward, put the job's weapon on and kill with it (the
//! magician with a wand from range, the acrobat with a yoyo). Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::jobs;
use flyff_bot::playerbots::names::{Kind, Personality, personality};
use flyff_common::defs::job::{JOB_ACROBAT, JOB_ASSIST, JOB_MAGICIAN, JOB_MERCENARY};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// `PARTS_RWEAPON`.
const PARTS_RWEAPON: u32 = 10;

#[test]
fn mercenary() {
    run_test(240, one(JOB_MERCENARY, 8008)).unwrap();
}

#[test]
fn assist() {
    run_test(240, one(JOB_ASSIST, 8010)).unwrap();
}

#[test]
fn magician() {
    run_test(240, one(JOB_MAGICIAN, 8011)).unwrap();
}

#[test]
fn acrobat() {
    run_test(240, one(JOB_ACROBAT, 380)).unwrap();
}

/// A casual whose build gives `job` (a pro hunts above its level and dies often in starter armour: the weapon is what is tested).
fn of_job(job: u32) -> Personality {
    (0..400)
        .map(personality)
        .find(|p| jobs::job_for(p) == job && p.kind == Kind::Casual)
        .unwrap()
}

async fn one(job: u32, weapon: u32) -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Vagrant 15", 30).await?;
    let slot = b.ensure_character().await?;
    let token = rig.server.admin_token()?;
    let addr = rig.addr();
    // the admin call waits for the game thread, which ticks with the bot: run the bot meanwhile
    let call = jobs::change(addr, &token, slot.id_player, &slot.name, job);
    tokio::pin!(call);
    let mut answer = None;
    for _ in 0..600 {
        tokio::select! {
            r = &mut call => { answer = Some(r); break; }
            r = b.run_frames(4) => r?,
        }
    }
    answer.ok_or_else(|| anyhow::anyhow!("the admin calls did not end"))??;
    b.run_frames(60).await?;
    ensure!(
        b.skills().job == job as i32,
        "job {} after the change, wanted {job}",
        b.skills().job
    );
    ensure!(
        b.items().count_of(weapon) >= 1,
        "the reward {weapon} is not in the bag"
    );
    // play: the brain puts the weapon on and fights with it
    let p = of_job(job);
    let table = rig.server.hunting_table();
    let (map, claims, crowd, stats, stop) = (
        HuntingMap::default(),
        Claims::default(),
        GroundUse::default(),
        BrainStats::default(),
        AtomicBool::new(false),
    );
    let wits = Wits {
        map: &map,
        claims: &claims,
        stats: &stats,
        table: &table,
        crowd: &crowd,
        job_changes: false,
    };
    let none = |_: &Status| ();
    let brain = grind(&mut b, 1, p, &wits, &stop, &none);
    let _ = tokio::time::timeout(Duration::from_secs(60), brain).await;
    let held = b
        .items()
        .equipped()
        .into_iter()
        .find(|(part, _)| *part == PARTS_RWEAPON)
        .map(|(_, it)| it.item_id());
    let kills = stats.kills.load(Ordering::Relaxed);
    println!(
        "job {job} ({:?}): holds {held:?}, {kills} kills, {} levels, gold {}; {stats:?}",
        p.kind,
        stats.levels.load(Ordering::Relaxed),
        b.items().gold()
    );
    ensure!(held == Some(weapon), "holds {held:?}, not {weapon}");
    ensure!(kills >= 3, "only {kills} kills with the job's weapon");
    Ok(())
}
