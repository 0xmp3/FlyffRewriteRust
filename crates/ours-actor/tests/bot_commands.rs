//! ours: the commands the server runs for a playerbot (#176): `/npcjob`, `/expceiling` and `/giveexp`. Custom, not retail;
//! what they copy from retail:
//!
//! - the first job change, e.g. `mafl_hyuit_8`: `ChangeJob(1); InitStat();` (`job_chains.rs` quotes the C++): the job and
//!   its skills, stats back to 15, `(level - 1) * 2` stat points;
//! - the second job change, e.g. `mada_boneper_8`: `ChangeJob( 6 );` without `InitStat`: stats, points and the first
//!   job's skills stay;
//! - the skill points of the job quest that the command skips: `SetEndRewardSkillPoint` (`propQuest.inc`) of
//!   `QUEST_VOC*_TRN3`: Mercenary 40, Acrobat 50, Assist 60, Magician 90; of `QUEST_HERO*_TRN*`: Knight and Blade 80,
//!   Jester, Ranger and Ringmaster 100, Billposter 120, Psykeeper 90, Elementor 300.
//!
//! The server runs with a monster EXP rate of 10, so that EXP given with a rate would show.
//!
//! The arithmetic of the ceiling at rates 1, 10 and 1000, for masters and heroes and for regained levels, and the
//! commands' argument checks are unit tests in `flyff-game` (`stats/ours_ceiling.rs`, `gm/cmd/ours_presets/`).
//!
//! A new job swings at its own speed at once: retail works `CMover::GetAttackSpeed` (`MoverAttack.cpp:156`) out from the
//! job at every swing (`CMover::ProcessAniSpeed`, `Mover.cpp`; `ActionMoverMsg.cpp:661`) and stores nothing.
//!
//! Not covered: a party with a member at its ceiling, the angel, rest points and PK propensity of a cut gain, the browser
//! client.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^bot_commands::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as ClientMsg;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{combat, gm, items, presets, stats};
use ours_actor::{Actor, Event};
use ours_testkit::TestServer;

const EXP_RATE: i64 = 10;
/// Far more EXP than any of these characters can use.
const PLENTY: &str = "/giveexp 1000000000";
/// Where the skills of a first and of a second job start in the client's list (`AddChangeJob`: `MAX_JOB_SKILL`, and
/// `MAX_EXPERT_SKILL` after it).
const FIRST_JOB_SLOT: usize = 3;
const SECOND_JOB_SLOT: usize = 23;

fn server() -> Option<TestServer> {
    common::start_with(&[("rates.monster_exp", toml::Value::Float(EXP_RATE as f64))])
}

fn line(a: &mut Actor<'_>, l: &str) {
    must(gm::line(a, l));
}

/// `l` is refused, for the reason `why`, and the character stays as it is.
fn refused(a: &mut Actor<'_>, l: &str, why: &str) {
    let before = state(a);
    let e = gm::line(a, l).unwrap_err();
    assert!(e.why.contains(why), "{l}: {e}");
    assert_eq!(state(a), before, "{l}");
}

/// Level and EXP, as the client was told.
fn progress(a: &Actor<'_>) -> (u32, i64) {
    let p = stats::progress(a);
    (p.level, p.exp)
}

#[derive(Debug, PartialEq)]
struct State {
    job: u32,
    progress: (u32, i64),
    /// STR, STA, DEX, INT.
    stats: [u32; 4],
    stat_points: u32,
    /// Unspent, and ever granted.
    skill_points: (i32, i32),
}

fn state(a: &mut Actor<'_>) -> State {
    let d = must(a.detail());
    let p = stats::progress(a);
    assert_eq!(d.level, p.level, "the client knows the level");
    State {
        job: d.job,
        progress: (p.level, p.exp),
        stats: [d.str, d.sta, d.dex, d.int],
        stat_points: d.stat_points,
        skill_points: (p.skill_point, p.skill_level),
    }
}

#[test]
fn the_job_change_is_the_npcs() {
    let Some(server) = server() else { return };
    for (name, job, quest) in [
        ("Mercenary", 1, 40),
        ("Acrobat", 2, 50),
        ("Assist", 3, 60),
        ("JOB_MAGICIAN", 4, 90),
    ] {
        let mut a = must(Actor::spawn(&server, &format!("Job{job}")));
        // raised by EXP, as a bot is, so the skill points are those of its level-ups
        line(&mut a, "/expceiling 14");
        line(&mut a, PLENTY);
        refused(&mut a, &format!("/npcjob {name}"), "needs 15");
        line(&mut a, "/expceiling off");
        line(&mut a, PLENTY);
        must(stats::spend(&mut a, [5, 4, 3, 2]));
        assert_eq!(
            state(&mut a),
            State {
                job: 0,
                progress: (15, 0),
                stats: [20, 19, 18, 17],
                stat_points: 14 * 2 - 14,
                skill_points: (14 * 2, 14 * 2),
            }
        );
        refused(&mut a, "/npcjob Knight", "not a first or second job");
        refused(&mut a, "/npcjob Vagrant", "not a first or second job");
        refused(&mut a, "/npcjob Baker", "no job Baker");

        let mark = a.log.len();
        line(&mut a, &format!("/npcjob {name}"));
        let points = 14 * 2 + quest;
        assert_eq!(
            state(&mut a),
            State {
                job,
                progress: (15, 0),
                stats: [15; 4],
                stat_points: 14 * 2,
                skill_points: (points, points),
            },
            "{name}"
        );
        // the client was told the job, the stats and the points
        let told = |f: fn(&Msg) -> bool| a.log[mark..].iter().any(|e| f(&e.msg));
        assert!(told(|m| matches!(m, Msg::JobChanged(_))), "{name}");
        assert!(
            told(|m| matches!(m, Msg::SetState(s) if (s.str, s.remain_gp) == (15, 28))),
            "{name}"
        );
        let other = if job == 1 { "Acrobat" } else { "Mercenary" };
        refused(
            &mut a,
            &format!("/npcjob {other}"),
            "not a first or second job",
        );
        must(a.leave());
    }
}

/// The level of a skill, `None` if the character does not have it.
fn skill(a: &mut Actor<'_>, id: u32) -> Option<u32> {
    let d = must(a.detail());
    d.skills.iter().find(|s| s.skill == id).map(|s| s.level)
}

#[test]
fn the_second_job_change_is_the_npcs() {
    let Some(server) = server() else { return };
    // the first job, its two second jobs with the points of their quests, and a second job of another first job
    for (first, seconds, other) in [
        ("Mercenary", [("Knight", 6, 80), ("Blade", 7, 80)], "Jester"),
        (
            "Acrobat",
            [("Jester", 8, 100), ("Ranger", 9, 100)],
            "Knight",
        ),
        (
            "Assist",
            [("Ringmaster", 10, 100), ("Billposter", 11, 120)],
            "Elementor",
        ),
        (
            "Magician",
            [("JOB_PSYCHIKEEPER", 12, 90), ("Elementor", 13, 300)],
            "Billposter",
        ),
    ] {
        for (name, job, quest) in seconds {
            let mut a = must(Actor::spawn(&server, &format!("Pro{job}")));
            line(&mut a, &format!("/lv {first} 59"));
            must(stats::spend(&mut a, [5, 4, 3, 2]));
            refused(&mut a, &format!("/npcjob {name}"), "needs 60");
            line(&mut a, PLENTY);
            assert_eq!(progress(&a).0, 60, "a first job stops at 60");
            refused(
                &mut a,
                &format!("/npcjob {other}"),
                "not a first or second job",
            );
            // a skill of the first job, raised, to see that the change keeps it
            let old = combat::skill_slots(&a)[FIRST_JOB_SLOT];
            line(&mut a, &format!("/skilllevel {old} 1"));

            let before = state(&mut a);
            assert_eq!(before.stats, [20, 19, 18, 17]);
            assert!(before.stat_points > 0);
            let mark = a.log.len();
            line(&mut a, &format!("/npcjob {name}"));
            let (unspent, total) = before.skill_points;
            assert_eq!(
                state(&mut a),
                State {
                    job,
                    skill_points: (unspent + quest, total + quest),
                    ..before
                },
                "{name}"
            );
            assert_eq!(skill(&mut a, old), Some(1), "{name}: the old skill");
            // the client was told the job, with a skill of it
            assert!(
                a.log[mark..]
                    .iter()
                    .any(|e| matches!(&e.msg, Msg::JobChanged(j) if j.job == job as i32)),
                "{name}"
            );
            let new = combat::skill_slots(&a)[SECOND_JOB_SLOT];
            assert_eq!(skill(&mut a, new), Some(0), "{name}: a new skill");
            // neither again, nor back, nor on to master
            for next in [name, first, "JOB_KNIGHT_MASTER"] {
                refused(
                    &mut a,
                    &format!("/npcjob {next}"),
                    "not a first or second job",
                );
            }
            must(a.leave());
        }
    }
}

/// `CMover::GetAttackSpeed` for a character without a bonus (`MoverAttack.cpp:69` and `:156`): the job's and the weapon's
/// `fAttackSpeed`, DEX and level.
fn retail_speed(job: f32, weapon: f32, dex: u32, level: u32) -> f32 {
    const PLUS: [f32; 18] = [
        0.08, 0.16, 0.24, 0.32, 0.40, 0.48, 0.56, 0.64, 0.72, 0.80, 0.88, 0.96, 1.04, 1.12, 1.20,
        1.30, 1.38, 1.50,
    ];
    let a = (job + weapon * (4.0 * dex as f32 + level as f32 / 8.0) - 3.0) as i32;
    let a = a.min(187);
    let speed = 50.0 / (200.0 - a as f32) / 2.0 + PLUS[(a / 10).clamp(0, 17) as usize];
    speed.clamp(0.1, 2.0)
}

/// The speed of `a`'s next swing at `target`, as the server tells it to `witness`.
fn swing_speed(a: &mut Actor<'_>, witness: &mut Actor<'_>, target: u32) -> f32 {
    // the last swing is over
    must(a.wait_ticks(60));
    must(witness.drain());
    let (me, mark) = (a.obj_id, witness.log.len());
    must(a.send(ClientMsg::MeleeAttackReq(pb::MeleeAttackReq {
        atk_msg: combat::ATK1,
        target,
        param2: 0,
        param3: 0,
    })));
    let speed = |e: &Event| match &e.msg {
        Msg::MeleeAttackNtf(n) if e.obj_id == me => Some(n.ani_speed),
        _ => None,
    };
    must(witness.settle(mark, 30, None, |_, ev| {
        ev.iter().find_map(speed).map(|_| "swing".to_owned())
    }));
    witness.log[mark..]
        .iter()
        .find_map(speed)
        .expect("the witness saw no swing")
}

#[test]
fn the_second_job_swings_at_its_own_speed_at_once() {
    let Some(server) = server() else { return };
    let data = server.handle().data();
    let of_job = |job: u32| data.jobs.prop(job).unwrap().attack_speed;
    let mut witness = must(Actor::spawn(&server, "Witness"));
    // `/ud`: neither the actors nor the fight get in the way
    line(&mut witness, "/ud");
    let (mut wrong, mut changed) = (Vec::new(), 0);
    for (first, old, name, job) in [
        ("Mercenary", 1, "Knight", 6),
        ("Mercenary", 1, "Blade", 7),
        ("Acrobat", 2, "Jester", 8),
        ("Acrobat", 2, "Ranger", 9),
        ("Assist", 3, "Ringmaster", 10),
        ("Assist", 3, "Billposter", 11),
        ("Magician", 4, "JOB_PSYCHIKEEPER", 12),
        ("Magician", 4, "Elementor", 13),
    ] {
        let character = format!("Swing{job}");
        let mut a = must(Actor::spawn(&server, &character));
        line(&mut a, "/ud");
        line(&mut a, &format!("/lv {first} 60"));
        for worn in items::held(&a).iter().filter(|i| i.worn) {
            must(items::unequip(&mut a, worn.obj_id));
        }
        let hand = data
            .item(must(a.define("II_WEA_HAN_HAND")))
            .unwrap()
            .attack_speed;
        let target = must(combat::spawn(&mut a, MONSTER, 1, false)).0[0];
        let dex = state(&mut a).stats[2];
        let retail = |job| retail_speed(of_job(job), hand, dex, 60);

        let before = swing_speed(&mut a, &mut witness, target);
        assert!((before - retail(old)).abs() < 1e-4, "{first}: {before}");
        line(&mut a, &format!("/npcjob {name}"));
        let after = swing_speed(&mut a, &mut witness, target);
        // a login works everything out anew
        must(a.leave());
        drop(a);
        let mut a = must(Actor::spawn(&server, &character));
        assert!(a.rejoined);
        assert_eq!(state(&mut a).job, job);
        let login = swing_speed(&mut a, &mut witness, target);
        eprintln!(
            "{first} -> {name}: {before:.4}, after the change {after:.4}, after a login {login:.4}, retail {:.4}",
            retail(job)
        );
        assert!((login - retail(job)).abs() < 1e-4, "{name}: {login}");
        changed += u32::from(of_job(old) != of_job(job));
        if (after - login).abs() > 1e-4 {
            wrong.push(format!("{name} {after} instead of {login}"));
        }
        must(a.leave());
    }
    assert_eq!(
        changed, 6,
        "second jobs with another speed than their first"
    );
    assert!(wrong.is_empty(), "the first job's speed: {wrong:?}");
}

#[test]
fn exp_is_given_without_the_rate_and_stops_at_the_ceiling() {
    let Some(server) = server() else { return };
    let mut a = must(Actor::spawn(&server, "Climber"));
    line(&mut a, "/lv Mercenary 16");
    assert_eq!(progress(&a), (16, 0));
    line(&mut a, "/giveexp 100");
    assert_eq!(progress(&a), (16, 100), "no rate");

    // over two levels at once, exactly to the ceiling, with the points of both
    line(&mut a, "/expceiling 18");
    let before = state(&mut a);
    let mark = a.log.len();
    line(&mut a, PLENTY);
    let there = state(&mut a);
    assert_eq!(there.progress, (18, 0));
    assert_eq!(there.stat_points, before.stat_points + 2 * 2);
    assert_eq!(there.skill_points.1, before.skill_points.1 + 2 * 2);
    let levels = a.log[mark..]
        .iter()
        .filter(|e| matches!(&e.msg, Msg::SetGrowthLearningPoint(p) if p.remain_gp == there.stat_points as i32))
        .count();
    assert_eq!(levels, 1, "the level-up was told");

    // nothing more there
    line(&mut a, PLENTY);
    assert_eq!(state(&mut a), there);
    // a higher ceiling lets it go on, none lets it pass
    line(&mut a, "/expceiling 19");
    line(&mut a, "/giveexp 200");
    assert_eq!(progress(&a), (18, 200));
    line(&mut a, "/expceiling off");
    line(&mut a, PLENTY);
    assert!(progress(&a).0 > 19, "{:?}", progress(&a));
}

#[test]
fn a_relog_ends_the_ceiling() {
    let Some(server) = server() else { return };
    let mut a = must(Actor::spawn(&server, "Relogger"));
    line(&mut a, "/lv Mercenary 16");
    line(&mut a, "/expceiling 16");
    line(&mut a, "/giveexp 100");
    assert_eq!(progress(&a), (16, 0), "the ceiling holds");
    must(a.leave());
    drop(a);
    let mut a = must(Actor::spawn(&server, "Relogger"));
    assert!(a.rejoined);
    line(&mut a, "/giveexp 100");
    assert_eq!(progress(&a), (16, 100));
}

/// Neither the NPC nor an EXP grant does anything for a dead character. Alive again, both work.
#[test]
fn a_dead_character_is_refused() {
    let Some(server) = server() else { return };
    let mut a = must(Actor::spawn(&server, "Deceased"));
    // nothing else is in the way: the level is right, and there is no ceiling
    line(&mut a, "/lv Vagrant 15");
    must(combat::die(&mut a));
    assert_eq!(must(a.detail()).hp, 0, "not dead after /kill");
    refused(&mut a, "/npcjob Mercenary", "the character is dead");
    refused(&mut a, "/giveexp 100", "the character is dead");
    must(combat::revive_lodestar(&mut a));
    line(&mut a, "/npcjob Mercenary");
    line(&mut a, "/giveexp 100");
    assert_eq!((state(&mut a).job, progress(&a)), (1, (15, 100)));
}

/// `MI_VOLT1` (`propMover.txt`): level 61, so no level-gap cut for a player of level 50.
const MONSTER: &str = "MI_VOLT1";
const MONSTER_EXP: i64 = 7622;
const MONSTER_HP: i64 = 12220;

/// `helper` deals a new monster a good part of its HP, then `killer` kills it with one blow (`/ok`). The EXP each of them got, and the
/// helper's part by its damage.
fn kill_together(killer: &mut Actor<'_>, helper: &mut Actor<'_>) -> (i64, i64, i64) {
    let target = must(combat::spawn(helper, MONSTER, 1, false)).0[0];
    let before = [progress(killer), progress(helper)];
    let (me, start) = (helper.obj_id, helper.log.len());
    let mut damage = 0;
    for _ in 0..60 {
        let mark = helper.log.len();
        must(helper.send(ClientMsg::MeleeAttackReq(pb::MeleeAttackReq {
            atk_msg: combat::ATK1,
            target,
            param2: 0,
            param3: 0,
        })));
        let mine = |e: &Event| match &e.msg {
            Msg::Damage(d) if e.obj_id == target && d.attacker == me => Some(i64::from(d.damage)),
            _ => None,
        };
        must(helper.settle(mark, 60, None, |_, ev| {
            ev.iter()
                .any(|e| mine(e).is_some())
                .then(|| "hit".to_owned())
        }));
        damage = helper.log[start..].iter().filter_map(mine).sum();
        if damage > MONSTER_HP / 10 {
            break;
        }
    }
    assert!(damage > MONSTER_HP / 10, "the helper dealt only {damage}");
    must(killer.drain());
    must(combat::kill(killer, target));
    must(killer.wait_ticks(5));
    must(helper.drain());
    let after = [progress(killer), progress(helper)];
    for i in 0..2 {
        assert_eq!(before[i].0, after[i].0, "nobody levels up here");
    }
    (
        after[0].1 - before[0].1,
        after[1].1 - before[1].1,
        MONSTER_EXP * EXP_RATE * damage / MONSTER_HP,
    )
}

#[test]
fn a_killer_at_its_ceiling_leaves_the_others_their_exp() {
    let Some(server) = server() else { return };
    let [mut killer, mut helper] = ["Killer", "Helper"].map(|name| {
        let mut a = must(Actor::spawn(&server, name));
        must(presets::apply(&mut a, "field"));
        line(&mut a, "/lv Mercenary 50");
        line(&mut a, "/ud");
        a
    });
    line(&mut killer, "/ok");
    must(stats::spend(&mut helper, [90, 0, 0, 0]));
    line(&mut helper, "/ci II_WEA_SWO_LONG 1");
    must(helper.wait_ticks(2));
    let sword = must(items::find(&helper, "II_WEA_SWO_LONG", Some(false)));
    must(items::equip(&mut helper, sword.obj_id));
    // without a ceiling both get theirs; at it the killer gets nothing and the helper as before
    for at_ceiling in [false, true] {
        if at_ceiling {
            line(&mut killer, "/expceiling 50");
        }
        let (killers, helpers, part) = kill_together(&mut killer, &mut helper);
        eprintln!("at the ceiling {at_ceiling}: killer {killers}, helper {helpers} of {part}");
        assert_eq!(killers == 0, at_ceiling, "the killer got {killers}");
        // the part is cut to whole EXP before the rate
        assert!(
            (helpers - part).abs() <= EXP_RATE,
            "the helper got {helpers}, its part is {part}"
        );
    }
}
