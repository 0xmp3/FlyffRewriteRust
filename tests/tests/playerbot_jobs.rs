//! The playerbots' first job change (`flyff_bot::playerbots::jobs`), one test per archetype: a vagrant of level 15 gets its job
//! through the admin API (the host's own path), receives the quest's reward and the archetype's extras, puts its archetype's weapon on
//! (and the shield of the shield builds) and kills with it (a wand from range, a yoyo, a staff, knuckles, a stick). Lockstep v6 (V15 with `FLYFF_BOT_PROFILE=v15`). Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`.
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
use flyff_bot::playerbots::names::{Archetype, Kind, Personality, personality};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// `PARTS_RWEAPON`.
const PARTS_RWEAPON: u32 = 10;
/// `PARTS_SHIELD`.
const PARTS_SHIELD: u32 = 11;

#[test]
fn blade() {
    run_test(240, one(Archetype::Blade, Some(8008))).unwrap();
}

#[test]
fn knight() {
    run_test(240, one(Archetype::Knight, Some(8008))).unwrap();
}

#[test]
fn ranger() {
    run_test(240, one(Archetype::Ranger, None)).unwrap();
}

#[test]
fn jester() {
    run_test(240, one(Archetype::Jester, None)).unwrap();
}

#[test]
fn psykeeper() {
    run_test(240, one(Archetype::Psykeeper, Some(8011))).unwrap();
}

#[test]
fn elementor() {
    run_test(240, one(Archetype::Elementor, None)).unwrap();
}

#[test]
fn billposter() {
    run_test(240, one(Archetype::Billposter, None)).unwrap();
}

#[test]
fn ringmaster() {
    run_test(240, one(Archetype::Ringmaster, Some(8010))).unwrap();
}

#[test]
fn full_assist() {
    run_test(240, one(Archetype::FullAssist, Some(8010))).unwrap();
}

/// A casual of archetype `a` (a pro hunts above its level and dies often in starter armour: the weapon is what is tested).
fn of_archetype(a: Archetype) -> Personality {
    (0..4000)
        .map(personality)
        .find(|p| p.archetype == a && p.kind == Kind::Casual)
        .unwrap()
}

/// `weapon`: the quest's weapon, or `None` for the first of the archetype's extras ([`jobs::extra_for`]: the plainest yoyo, staff or
/// knuckles of the profile's data).
async fn one(a: Archetype, weapon: Option<u32>) -> Result<()> {
    let job = a.job();
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Vagrant 15", 30).await?;
    let slot = b.ensure_character().await?;
    let token = rig.server.admin_token()?;
    let addr = rig.addr();
    // the admin call waits for the game thread, which ticks with the bot: run the bot meanwhile
    let extra = jobs::extra_for(&b.shared, a);
    let weapon = weapon.or(extra.first().map(|(id, _)| *id)).unwrap();
    let call = jobs::change(addr, &token, slot.id_player, &slot.name, a, &extra);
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
    // the stats were reset (the quests' `InitStat`): the level's 28 points to spend again
    ensure!(
        b.fight().vitals.gp >= 28,
        "no stat reset at the job change: {} points",
        b.fight().vitals.gp
    );
    // play: the brain puts the weapon on and fights with it
    let p = of_archetype(a);
    let table = rig.server.hunting_table();
    let (map, claims, crowd, stats, stop) = (
        HuntingMap::default(),
        Claims::default(),
        GroundUse::default(),
        BrainStats::default(),
        AtomicBool::new(false),
    );
    let wits = Wits {
        kit_level: 0,
        fashion: false,
        party_chatter: 100,
        gate: None,
        map: &map,
        claims: &claims,
        stats: &stats,
        table: &table,
        crowd: &crowd,
        job_changes: false,
        shops: None,
        party_rules: None,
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
        "{a:?}, job {job} ({:?}): holds {held:?}, {kills} kills, {} levels, gold {}; {stats:?}",
        p.kind,
        stats.levels.load(Ordering::Relaxed),
        b.items().gold()
    );
    ensure!(held == Some(weapon), "holds {held:?}, not {weapon}");
    let shield = b
        .items()
        .equipped()
        .into_iter()
        .find(|(part, _)| *part == PARTS_SHIELD)
        .map(|(_, it)| it.item_id());
    ensure!(
        shield.is_some() == a.shield(),
        "{a:?} with shield {shield:?}"
    );
    ensure!(kills >= 3, "only {kills} kills with the job's weapon");
    // the skills: each archetype with an attack skill at 15 casts it, an Assist heals itself; the levels show the v6 skill EXP
    let casts = stats.skill_casts.load(Ordering::Relaxed);
    let levelled: Vec<(u32, u32, u32)> = b
        .skills()
        .slots
        .iter()
        .filter(|s| s.id != 0 && s.id != u32::MAX && (s.level > 1 || s.exp > 0))
        .map(|s| (s.id, s.level, s.exp))
        .collect();
    println!("{a:?}: {casts} skill casts; skills used (id, level, exp): {levelled:?}");
    // the Billposter's first fist skill comes at 20 and it has little MP for Heal (no INT): nothing to cast at 15
    let wants = flyff_bot::playerbots::skills::attack_skills(job, a)
        .iter()
        .any(|(_, need)| *need <= 15)
        || matches!(a, Archetype::Ringmaster | Archetype::FullAssist);
    ensure!(casts > 0 || !wants, "{a:?} cast no skill in 60 s");
    Ok(())
}
