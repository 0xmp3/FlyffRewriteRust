//! Rules of everyday play before v8, v9 and v12: the pools after a lodestar revival, a buff cast again, the summons of the bosses.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Context, Result, ensure};
use flyff_common::defs::obj::{MI_SERUSURIEL, MI_VICEVEDUQUE};
use flyff_common::defs::skill::SI_ASS_CHEER_HEAPUP as BUFF;
use flyff_e2e::bot::Bot;
use flyff_e2e::bot::actions::combat::{ReviveKind, monsters_in_view};
use flyff_e2e::bot::buffs::BUFF_SKILL;
use flyff_e2e::rig::{Rig, gm, run_test};

/// The Plim Stick (`II_WEA_CHEE_PLIM`, in the 2006 and the V15 data; V15 has no May Stick).
const STICK: u32 = 181;
/// Flat ground west of Flaris.
const PLACE: &str = "teleport 1 6835 3305";

async fn revival() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "noundying", 10).await?;
    gm(&mut b, "level mercenary 30", 30).await?;
    gm(&mut b, &format!("kill {}", Rig::name(0)), 60).await?;
    let v = &b.fight().vitals;
    ensure!(v.dead, "/kill did not kill");
    let (mp, fp, hp_max) = (v.mp, v.fp, v.hp_max_seen);
    b.revive(ReviveKind::Lodestar).await?;
    let v = &b.fight().vitals;
    println!(
        "MP {mp:?} -> {:?}, FP {fp:?} -> {:?}, HP {:?} of {hp_max}",
        v.mp, v.fp, v.hp
    );
    ensure!(mp > Some(0) && fp > Some(0), "no MP or FP before");
    ensure!(v.mp >= mp && v.fp >= fp, "the revival cut MP or FP");
    ensure!(v.hp.context("no HP")? * 2 < hp_max, "HP {:?}", v.hp);
    Ok(())
}

#[test]
fn the_lodestar_does_not_cut_mp_and_fp() {
    run_test(60, revival()).unwrap();
}

/// Casts the buff on itself at this skill level: the buff's level and its last announced time.
async fn cast(b: &mut Bot, level: u32) -> Result<(i32, u64)> {
    gm(b, &format!("skilllevel {BUFF} {level}"), 10).await?;
    b.run_frames(10 * 60).await?; // the cooldown
    let r = b.use_skill_on_self(BUFF).await?;
    ensure!(r.accepted(), "level {level} was refused: {r:?}");
    b.run_frames(5 * 60).await?;
    let e = b.buffs().get(BUFF_SKILL, BUFF).context("no buff")?;
    Ok((e.level, e.frame))
}

async fn buff() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.gm_level("Assist", 60, None).await?;
    gm(&mut b, &format!("createitem {STICK} 1"), 30).await?;
    let stick = b.items().find(STICK).context("no stick")?.obj_id();
    b.equip(stick).await?;
    // the prerequisites
    let table: Vec<u32> = b.skills().learned().iter().map(|s| s.id).collect();
    for id in table {
        gm(&mut b, &format!("skilllevel {id} 10"), 5).await?;
    }
    let first = cast(&mut b, 3).await?;
    let higher = cast(&mut b, 8).await?;
    let lower = cast(&mut b, 1).await?;
    println!("{first:?} {higher:?} {lower:?}");
    ensure!(
        (first.0, higher.0, lower.0) == (3, 3, 3),
        "the level changed"
    );
    ensure!(first.1 < higher.1 && higher.1 < lower.1, "not renewed");
    Ok(())
}

#[test]
fn a_buff_cast_again_keeps_its_level() {
    run_test(60, buff()).unwrap();
}

async fn summons() -> Result<()> {
    let rig = Rig::v6_with(1, 1, |o| {
        o.config_overrides.push((
            "rates.monster_aggressive".to_owned(),
            toml::Value::Float(1.0),
        ));
    })
    .await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "level mercenary 60", 30).await?;
    gm(&mut b, "undying", 10).await?;
    b.expect_teleport();
    gm(&mut b, PLACE, 120).await?;
    gm(&mut b, &format!("createnpc {MI_SERUSURIEL} 1 1"), 60).await?;
    let count = |b: &Bot, prop: u32| {
        monsters_in_view(b)
            .iter()
            .filter(|m| m.prop == prop)
            .count()
    };
    ensure!(count(&b, MI_SERUSURIEL) == 1, "no boss");
    // a try every 20 s with 30 %: ten minutes are 30 tries
    let mut seen = 0;
    for _ in 0..600 {
        b.run_frames(60).await?;
        seen = count(&b, MI_VICEVEDUQUE);
        if seen > 0 {
            break;
        }
    }
    b.run_frames(60).await?;
    ensure!(
        count(&b, MI_VICEVEDUQUE) == 5,
        "{seen} summons, not the group"
    );
    b.run_frames(120 * 60).await?;
    let after = count(&b, MI_VICEVEDUQUE);
    ensure!(after == 5, "{after} summons while the group lives");
    Ok(())
}

#[test]
fn a_boss_summons_its_whole_group() {
    run_test(60, summons()).unwrap();
}
