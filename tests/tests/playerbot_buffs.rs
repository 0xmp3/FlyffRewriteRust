//! A playerbot keeps its own buffs (the user, 2026-12-06: the masteries were missing, the Assists never buffed themselves): before
//! a fight the brain casts each buff of its archetype's list (`playerbots::skills::buffs_of`) that it has the level, the skill and
//! the weapon for and that is not on it, and again when one runs out. One bot per job line; the admin access gives the skills of
//! the level and free casting, as for the host's bots. Lockstep v6.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the buffs.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::buffs::BUFF_SKILL;
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::ShopAccess;
use flyff_common::defs::itemkind::{IK3_AXE, IK3_CHEERSTICK, IK3_KNUCKLEHAMMER, IK3_YOYO};
use flyff_common::defs::skill::{
    SI_ACR_SUP_YOYOMASTER, SI_ASS_CHEER_ACCURACY, SI_ASS_CHEER_BEEFUP, SI_ASS_CHEER_CANNONBALL,
    SI_ASS_CHEER_CATSREFLEX, SI_ASS_CHEER_HASTE, SI_ASS_CHEER_HEAPUP, SI_ASS_CHEER_MENTALSIGN,
    SI_ASS_CHEER_QUICKSTEP, SI_ASS_CHEER_STONEHAND, SI_ASS_HEAL_PATIENCE, SI_ASS_HEAL_PREVENTION,
    SI_MER_SUP_AXEMASTER, SI_MER_SUP_SMITEAXE,
};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn a_mercenary_keeps_its_axe_buffs() {
    run_test(
        150,
        run(
            "Mercenary",
            30,
            Archetype::Blade,
            IK3_AXE,
            &[SI_MER_SUP_SMITEAXE, SI_MER_SUP_AXEMASTER],
        ),
    )
    .unwrap();
}

/// Every cheer of a level-35 Assist (the probe of 2026-12-06: all ten taken with the prerequisites raised).
const ASSIST_35: &[u32] = &[
    SI_ASS_HEAL_PATIENCE,
    SI_ASS_CHEER_MENTALSIGN,
    SI_ASS_CHEER_HEAPUP,
    SI_ASS_CHEER_QUICKSTEP,
    SI_ASS_CHEER_BEEFUP,
    SI_ASS_CHEER_HASTE,
    SI_ASS_CHEER_CATSREFLEX,
    SI_ASS_CHEER_ACCURACY,
    SI_ASS_CHEER_CANNONBALL,
];

#[test]
fn an_assist_buffs_itself() {
    run_test(
        150,
        run(
            "Assist",
            35,
            Archetype::Ringmaster,
            IK3_CHEERSTICK,
            &[
                SI_ASS_HEAL_PATIENCE,
                SI_ASS_CHEER_MENTALSIGN,
                SI_ASS_CHEER_HEAPUP,
                SI_ASS_HEAL_PREVENTION,
            ],
        ),
    )
    .unwrap();
}

/// The Assist quest's cheer stick (Devotion, `playerbots::jobs::reward_of`).
const STICK: u32 = 8010;

/// A Billposter swaps to its stick for the cheers (all need one in v6) and Stonehand, and back to its knuckles; a Ringmaster casts
/// no Stonehand (the user, 2026-12-06: for knuckle and shield users).
#[test]
fn a_billposter_adds_stonehand() {
    run_test(
        150,
        run(
            "Assist",
            35,
            Archetype::Billposter,
            IK3_KNUCKLEHAMMER,
            &[
                SI_ASS_CHEER_STONEHAND,
                SI_ASS_CHEER_HEAPUP,
                SI_ASS_HEAL_PREVENTION,
            ],
        ),
    )
    .unwrap();
}

#[test]
fn a_jester_keeps_its_yoyo_buffs() {
    run_test(
        150,
        run(
            "Acrobat",
            25,
            Archetype::Jester,
            IK3_YOYO,
            &[SI_ACR_SUP_YOYOMASTER],
        ),
    )
    .unwrap();
}

/// A `job` bot of `level` holding the best `weapon` kind it may use: after a grind it wears each buff of `want`.
async fn run(job: &str, level: u32, a: Archetype, weapon: u32, want: &[u32]) -> Result<()> {
    run_at(job, level, a, weapon, want, "Small Mia").await
}

/// [`run`] at the monsters named `ground`.
async fn run_at(
    job: &str,
    level: u32,
    a: Archetype,
    weapon: u32,
    want: &[u32],
    ground: &str,
) -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, &format!("level {job} {level}"), 30).await?;
    let item = b
        .shared
        .items()
        .filter(|r| r.kind3 == weapon && r.limit_level.is_some_and(|l| l <= level) && r.cost > 0)
        .max_by_key(|r| (r.limit_level, r.ability_min))
        .map(|r| r.id)
        .unwrap();
    gm(&mut b, &format!("createitem {item} 1"), 20).await?;
    let obj = b.items().find(item).map(|it| it.obj_id()).unwrap();
    b.equip(obj).await?;
    // a Billposter keeps the Assist quest's cheer stick in its bag for its cheers
    if a == Archetype::Billposter {
        gm(&mut b, &format!("createitem {STICK} 1"), 20).await?;
    }
    // a geared bot lives (a bare one dies over and over, and a death takes the buffs)
    gm(&mut b, "stat sta 200", 20).await?;
    let (w, x, z) = rig.find(ground).await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
    b.run_frames(120).await?;
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == a && p.kind == Kind::Casual)
        .unwrap();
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
        shops: Some(&access),
        party_rules: None,
    };
    let none = |_: &Status| ();
    let _ = tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                grind(&mut b, 1, p, &wits, &stop, &none),
            )
            .await;
            if want.iter().all(|id| b.buffs().has(BUFF_SKILL, *id)) {
                break;
            }
        }
    })
    .await;
    let on: Vec<u32> = b
        .buffs()
        .all()
        .filter(|e| e.kind == BUFF_SKILL)
        .map(|e| e.id)
        .collect();
    println!(
        "{job} {level} ({a:?}, weapon {item}): {} buffs cast, on: {on:?}, kills {}, deaths {}",
        stats.buffs_cast.load(Ordering::Relaxed),
        stats.kills.load(Ordering::Relaxed),
        stats.deaths.load(Ordering::Relaxed)
    );
    for id in want {
        ensure!(on.contains(id), "buff {id} not on the bot: {on:?}");
    }
    if weapon == IK3_CHEERSTICK {
        ensure!(
            !on.contains(&SI_ASS_CHEER_STONEHAND),
            "Stonehand with a stick"
        );
    }
    Ok(())
}
