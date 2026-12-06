//! The melee combo of a bot (`Bot::attack_until_dead`): the swing starts in the bot's own sim like the browser's `doAttackMelee`, the
//! auto-attack is held, and the sim chains ATK2..ATK4 at the end of each motion (`LocalAttack`), which the bot sends at once. Before
//! (the user, 2026-12-06): one ATK1 every 1.1 s, "hit once, stand for half a second, hit again", never the full combo. Lockstep v6.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints each fight.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_e2e::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::time::Duration;

#[test]
fn the_full_combo() {
    run_test(150, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    // level 25 (no gear, no stats spent; 15 died to a Demian): ATK2 from 2, ATK3 from 8, ATK4 from 12
    gm(&mut b, "level Mercenary 25", 30).await?;
    let (w, x, z) = rig.find("Bad Demian").await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
    b.wait_until(Duration::from_secs(30), |b| {
        b.world_ready() && !monsters_in_view(b).is_empty()
    })
    .await?;
    let (mut kills, mut swings, mut frames) = (0u32, 0u32, 0u64);
    let combo0 = b.combo_steps;
    let hits0 = b.fight().dealt.len();
    for _ in 0..30 {
        if kills >= 4 {
            break;
        }
        if b.fight().vitals.dead {
            break;
        }
        let Some(m) = monsters_in_view(&b)
            .into_iter()
            .find(|m| m.killable && !m.flying && m.dist < 40.0)
        else {
            b.run_frames(120).await?;
            continue;
        };
        let out = b
            .attack_until_dead(m.id, m.pos, AttackOpts::melee())
            .await?;
        println!(
            "level {} monster: killed {}, {} ATK1 sent, {} frames, combo {} hits {} died {}",
            m.level,
            out.killed,
            out.swings,
            out.frames,
            b.combo_steps,
            b.fight().dealt.len(),
            out.died
        );
        if out.killed {
            kills += 1;
            swings += out.swings;
            frames += out.frames;
        }
    }
    let combo = b.combo_steps - combo0;
    let hits = b.fight().dealt.len() - hits0;
    println!(
        "{kills} kills: {swings} ATK1, {combo} combo steps sent, {hits} hits landed, {:.1} s per kill",
        frames as f64 / 60.0 / f64::from(kills.max(1))
    );
    ensure!(kills >= 3, "only {kills} kills");
    ensure!(combo > 0, "no combo step was sent");
    ensure!(
        hits > swings as usize,
        "the combo steps did not land: {hits} hits for {swings} ATK1"
    );
    Ok(())
}

/// A melee weapon and an attack skill (the user, 2026-12-06: a level-25 Magician with a staff swung it and cast nothing, after the
/// combo came in): the casts still come between the combos.
#[test]
fn casts_between_combos() {
    run_test(150, casts()).unwrap();
}

/// `II_WEA_STA_*` of level 15 (the playerbots' Elementor buys it); `SI_MAG_MAG_MENTALSTRIKE` (`IK3_MAGICBOTH`: staff or wand).
const STAFF: u32 = 284;
const MENTAL_STRIKE: u32 = 121;

async fn casts() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "level Magician 25", 30).await?;
    gm(&mut b, &format!("createitem {STAFF} 1"), 20).await?;
    let staff = b.items().find(STAFF).map(|it| it.obj_id()).unwrap();
    b.equip(staff).await?;
    ensure!(
        b.skills().slot_of(MENTAL_STRIKE).is_some(),
        "no Mental Strike"
    );
    let (w, x, z) = rig.find("Bad Demian").await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
    b.wait_until(Duration::from_secs(30), |b| {
        b.world_ready() && !monsters_in_view(b).is_empty()
    })
    .await?;
    let me = b.obj_id();
    let seq0 = b.fight().seq();
    let mut opts = AttackOpts::melee();
    opts.skill = Some(MENTAL_STRIKE);
    let (mut sent, mut fights) = (0u32, 0u32);
    for _ in 0..20 {
        if fights >= 3 || b.fight().vitals.dead {
            break;
        }
        let Some(m) = monsters_in_view(&b)
            .into_iter()
            .find(|m| m.killable && !m.flying && m.dist < 40.0)
        else {
            b.run_frames(120).await?;
            continue;
        };
        let out = b.attack_until_dead(m.id, m.pos, opts).await?;
        fights += 1;
        sent += out.casts;
        println!(
            "fight: killed {}, {} ATK1, {} casts sent, {} frames",
            out.killed, out.swings, out.casts, out.frames
        );
    }
    let used = b
        .skills()
        .uses
        .iter()
        .filter(|u| u.seq > seq0 && u.caster == me && u.skill_id == MENTAL_STRIKE)
        .count();
    println!(
        "{fights} fights: {sent} casts sent, {used} Mental Strikes seen, combo steps {}",
        b.combo_steps
    );
    ensure!(sent > 0, "no cast was sent");
    ensure!(used > 0, "no Mental Strike landed");
    Ok(())
}

/// A yoyo chains ATK1 -> ATK2 only (`CActionMover::ProcessState`: an `IK3_YOYO` stops after ATK2); the user, 2026-12-06: a Jester
/// "attacks once with the proper animation, then like a mercenary" (the bot's sim did not know the weapon: the sword's ATK2..ATK4).
#[test]
fn a_yoyo_chains_one_step() {
    run_test(150, yoyo()).unwrap();
}

/// The Acrobat's yoyo of the job change (`playerbots::jobs`).
const YOYO: u32 = 380;

async fn yoyo() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "level Acrobat 25", 30).await?;
    gm(&mut b, &format!("createitem {YOYO} 1"), 20).await?;
    let yoyo = b.items().find(YOYO).map(|it| it.obj_id()).unwrap();
    b.equip(yoyo).await?;
    let (w, x, z) = rig.find("Bad Demian").await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
    b.wait_until(Duration::from_secs(30), |b| {
        b.world_ready() && !monsters_in_view(b).is_empty()
    })
    .await?;
    let combo0 = b.combo_steps;
    let (mut swings, mut kills) = (0u32, 0u32);
    for _ in 0..20 {
        if kills >= 3 || b.fight().vitals.dead {
            break;
        }
        let Some(m) = monsters_in_view(&b)
            .into_iter()
            .find(|m| m.killable && !m.flying && m.dist < 40.0)
        else {
            b.run_frames(120).await?;
            continue;
        };
        let out = b.attack_until_dead(m.id, m.pos, AttackOpts::yoyo()).await?;
        swings += out.swings;
        kills += u32::from(out.killed);
    }
    let combo = b.combo_steps - combo0;
    println!("yoyo: {kills} kills, {swings} ATK1, {combo} combo steps");
    ensure!(swings > 0, "no swing");
    ensure!(combo > 0, "no ATK2");
    ensure!(
        combo <= u64::from(swings),
        "{combo} combo steps for {swings} ATK1: the sword's chain"
    );
    Ok(())
}
