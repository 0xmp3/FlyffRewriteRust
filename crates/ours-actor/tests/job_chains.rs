//! Every job chain end to end on ONE character (test coverage plan, item 9).
//!
//! The quest sweep plays each quest on its own, on a fresh actor set up for it. Here each of the 8 second jobs is
//! played the way a player gets there, on one character: a Vagrant, its first-job chain (`QUEST_VOC<F>_BFTRN`,
//! `_TRN1..3`), the second-job chain (`QUEST_HERO<J>_TRN1..5`), the master quest (`QUEST_MASTER` 5022) and the
//! hero quest (`QUEST_HERO` 5023): 4 job changes and 11 quests per character, 32 job changes in all. Each quest is
//! run by `quests::run_with(.., RunOptions { chain, real_drops })`: nothing is set up for its begin, so the level,
//! job, earlier quests and begin items must be what the chain left (the state the next quest needs); its end is
//! checked for what it pays and takes (`check_rewards`: items, gold, EXP, skill points, the job change).
//!
//! Stand-ins, named in the report: `/lv` for the levels between chains (Vagrant 15, first job 60, second job 120,
//! master 120; it runs retail `InitLevel`, which rebuilds stats and skills, so it is used only BETWEEN chains, never
//! inside one); `/ok` one-hit kills and `/ud` undying (the fight is not under test); begin / end items the runner
//! cannot get for real by `/ci` (each named by the runner). The master and hero quests need 99.99 % EXP at level
//! 120 (`SetEndCondExpPercent( 9999, 9999 )`, and the NPC script's `GetPlayerExpPercent() == 9999`): reached the
//! player's way, by real kills of `MI_SKELWOLF` (level 121) until retail's cap stops the EXP one short of the next
//! level, with the server's monster EXP rate at [`EXP_RATE`] (a server setting). Retail caps a kill at the level's
//! `nLimitExp` and multiplies the rate after that (`GetExpFactor`: `fFactor *= prj.m_fMonsterExpRate`,
//! `MoverParam.cpp:4224`), so a kill or two fill the bar.
//!
//! Each job change is checked against retail V15's C++ (VS19 `Source`), never upstream's port. The NPC scripts
//! (`WORLDDIALOG/NpcScript.cpp`, transpiled to `content/npc/*.lua`):
//! - first job, e.g. `mafl_hyuit_8`: `if( GetQuestState(QUEST_VOCMER_TRN3) == QS_END && GetPlayerJob() == 0 &&
//!   GetPlayerLvl() == 15 ) { ChangeJob(1); InitStat(); }` (Acrobat `mada_tailer_8` 2, Assist `mafl_kidmen_8` 3,
//!   Magician `masa_lopaze_8` 4);
//! - second job, e.g. `mada_boneper_8`: `if( GetQuestState(QUEST_HEROKNI_TRN5) == QS_END && GetPlayerJob() == 1 &&
//!   GetPlayerLvl() == 60 ) { ChangeJob( 6 ); }` (no `InitStat`);
//! - master, `mada_redrobegirl_8`: `if( GetQuestState(QUEST_MASTER) == QS_END && GetPlayerJob() == 6 &&
//!   GetPlayerLvl() == 120 && GetPlayerExpPercent() == 9999 ) { ChangeJob( 16 ); InitStat(); SetLevel(60);
//!   AddGPPoint( -120 ); }` (6..13 -> 16..23);
//! - hero, the same function: `if( GetQuestState(QUEST_HERO) == QS_END && GetPlayerJob() == 16 && GetPlayerLvl() ==
//!   120 && GetPlayerExpPercent() == 9999 ) { ChangeJob( 24 ); SetLevel(121); AddGPPoint( 15 ); }` (16..23 ->
//!   24..31).
//!
//! The helpers (`_Common/ScriptLib.cpp`, `_Common/Mover.cpp`, `_Common/MoverParam.cpp`):
//! - `ChangeJob` -> `CMover::AddChangeJob(nJob)`: `m_nJob = nJob`, and `prj.m_aJobSkill[nJob]` written into the
//!   tier's slots: expert from `MAX_JOB_SKILL` (3), pro from `+ MAX_EXPERT_SKILL` (23), master from `+ MAX_PRO_SKILL`
//!   (43) with `lpSkill->dwLevel = 1; //master스킬은 1부터 준다`, hero from `+ MAX_MASTER_SKILL` (44); no stat, point
//!   or level change. `prj.m_aJobSkill[j]` (`Project.cpp` `LoadSkill`): every `propSkill` row with `dwItemKind1 !=
//!   JTYPE_COMMON` and `dwItemKind2 == j`, `qsort`ed by `dwReqDisLV` (an unstable sort: ties in any order);
//! - `InitStat`: `SetStr( 15 ) .. SetSta( 15 ); m_nRemainGP = ( GetLevel() - 1 ) * 2;`
//! - `CMover::SetLevel(n)`: `m_nLevel = nSetLevel; m_nExp1 = 0;` (no points);
//! - `CMover::AddGPPoint(n)`: `m_nRemainGP += nAddGPPoint;`
//! - the maxima (`GetMaxOriginHitPoint` / `ManaPoint` / `FatiguePoint`, with the job's `propJob` factors):
//!   `a = (fFactorMaxHP * m_nLevel) / 2; b = a * ((m_nLevel + 1) / 4) * (1 + nSta / 50) + nSta * 10; maxHP = b + 80`,
//!   `MP = (int)((((m_nLevel * 2) + (nInt * 8)) * factor) + 22) + (nInt * factor)`,
//!   `FP = (int)((((m_nLevel * 2) + (nSta * 6)) * factor) + (nSta * factor))` (floats; gear is taken off so the
//!   base stats are the stats);
//! - `GetExpPercent()`: `(int)( GetExp1() * 10000 / GetMaxExp1() )`, `GetMaxExp1()` =
//!   `prj.m_aExpCharacter[m_nLevel+1].nExp1`.
//!
//! The players around get their own copy (`CUserMng::AddNearSetChangeJob`, `WORLDSERVER/User.cpp:5070`): the job and,
//! for a master or hero, `m_aJobSkill[MAX_EXPERT_SKILL]` (20) with `MAX_PRO_SKILL + MAX_MASTER_SKILL` (21) slots, else
//! `m_aJobSkill[MAX_JOB_SKILL]` (3) with `MAX_EXPERT_SKILL` (20) (`defineJob.h`). A second actor stands at the NPC of
//! each change and its copy is compared, with one skill in it raised before the second, master and hero change
//! (`/skilllevel`, a stand-in). At the first change every level is 0: the new skills take the slots of the Vagrant's
//! event skills, and there the server differs from retail (`AddChangeJob` writes only `dwSkill`, so a slot's old level
//! stays; `fill_job_block` sets it to 0). Found with this test, in BUGS.md, not covered here.
//!
//! Not covered (#120's later points): the party, friend and guild directory (`SendUpdatePlayerData`) and
//! `CheckHonorStat` at a change; the tiers as retail's number ranges (`slot_base` uses the loaded `job_type`); the
//! gates' refusals (a Vagrant past 15, an expert past 60, 99.98 % at the master script, another job's NPC,
//! `ChangeJob`'s own checks, a full bag at the quest's end); female characters; the order "per-kill cap, then rate"
//! and the halved EXP of masters and heroes; the points a real level-up gives between the chains (`/lv` stands in) and
//! the hero levels after 121; a client-sent `UpdateJob`.
//!
//! Stat points are spent before each change (as a player would), so `InitStat` has something to undo and the
//! changes without it have something to keep.
//!
//! Report: `target/job-chain-report/<path>.json`. BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^job_chains::/)'`. Replaced the four first-job
//! chains of `ours-testbot/tests/vs19_quests.rs` (the WebSocket bot; removed 2026-12-17).

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::defs::job::{
    JTYPE_COMMON, JTYPE_EXPERT, JTYPE_HERO, JTYPE_MASTER, JTYPE_PRO, MAX_EXPERT_SKILL,
    MAX_JOB_SKILL, MAX_MASTER_SKILL, MAX_PRO_SKILL,
};
use flyff_proto::pb;
use ours_actor::Actor;
use ours_actor::systems::quests::{self, QS_END, RunOptions};
use ours_actor::systems::{combat, gm, items, stats, travel};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// The server's monster EXP rate for these tests (`rates.monster_exp`, retail `prj.m_fMonsterExpRate`, applied
/// after the per-kill `nLimitExp` cap): a kill of [`EXP_MONSTER`] then fills most of a level-120 bar.
const EXP_RATE: f64 = 1000.0;
/// The monster killed to reach 99.99 % at level 120: level 121 (no level-gap cut), on the ground.
const EXP_MONSTER: &str = "MI_SKELWOLF";
/// Kills per round while filling the EXP bar.
const EXP_ROUND: u32 = 1;
/// The level [`raise_observed`] gives a skill (not 1: a master's new skill starts there).
const OBSERVED_LEVEL: u32 = 3;
/// `NULL_ID` in a skill slot.
const NULL_ID: u32 = u32::MAX;

/// Coverage, pinned: a changed number fails on purpose (explain it, then re-pin).
const PATHS_PINNED: usize = 8;
/// Job changes per character: first, second, master, hero.
const CHANGES_PER_PATH: usize = 4;
/// Quests per character: 4 first-job, 5 second-job, master, hero.
const QUESTS_PER_PATH: usize = 11;
/// The checks of one job change ([`check_change`]): job, server skills, client skills, slot range and order,
/// stats, stat points, level and EXP, skill points, HP / MP / FP maxima, the copy a second player sees.
const CHECKS_PER_CHANGE: usize = 10;

/// One character's path: the first-job chain's tag and job, the second-job chain's tag and job (the retail
/// scripts' `ChangeJob` numbers).
struct Path {
    first: &'static str,
    first_job: u32,
    second: &'static str,
    second_job: u32,
}

const PATHS: [Path; 8] = [
    Path {
        first: "MER",
        first_job: 1,
        second: "KNI",
        second_job: 6,
    },
    Path {
        first: "MER",
        first_job: 1,
        second: "BLA",
        second_job: 7,
    },
    Path {
        first: "ACR",
        first_job: 2,
        second: "JES",
        second_job: 8,
    },
    Path {
        first: "ACR",
        first_job: 2,
        second: "RAN",
        second_job: 9,
    },
    Path {
        first: "ASS",
        first_job: 3,
        second: "RIN",
        second_job: 10,
    },
    Path {
        first: "ASS",
        first_job: 3,
        second: "BIL",
        second_job: 11,
    },
    Path {
        first: "MAG",
        first_job: 4,
        second: "PSY",
        second_job: 12,
    },
    Path {
        first: "MAG",
        first_job: 4,
        second: "ELE",
        second_job: 13,
    },
];

/// Which retail script block a change runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `ChangeJob(n); InitStat();`
    First,
    /// `ChangeJob(n);`
    Second,
    /// `ChangeJob(n); InitStat(); SetLevel(60); AddGPPoint(-120);`
    Master,
    /// `ChangeJob(n); SetLevel(121); AddGPPoint(15);`
    Hero,
}

/// The actor's state around a change.
struct State {
    job: u32,
    level: u32,
    exp: i64,
    stats: [u32; 4],
    gp: u32,
    sp: i32,
    /// `m_nSkillLevel`: every skill point ever granted.
    sp_total: i32,
    max: [u32; 3],
    skills: BTreeMap<u32, u32>,
    /// The skill slots as the client was told them (`NULL_ID` = empty).
    slots: Vec<u32>,
}

fn state(a: &mut Actor<'_>) -> State {
    let d = must(a.detail());
    let p = stats::progress(a);
    State {
        job: d.job,
        level: d.level,
        exp: p.exp,
        stats: [d.str, d.sta, d.dex, d.int],
        gp: d.stat_points,
        sp: p.skill_point,
        sp_total: p.skill_level,
        max: [d.hp_max, d.mp_max, d.fp_max],
        skills: d.skills.iter().map(|s| (s.skill, s.level)).collect(),
        slots: combat::skill_slots(a),
    }
}

/// A file of VS19's Resource as text: UTF-16 with a BOM (`propSkill.txt`) or EUC-KR / ASCII (`propJob.inc`: the
/// rows read here are ASCII).
fn resource_text(file: &str) -> String {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join(file)).unwrap();
    if b.starts_with(&[0xff, 0xfe]) {
        let u: Vec<u16> = b[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(&b).into_owned()
    }
}

/// A job's define name (`JOB_KNIGHT`) from the loaded defines (the names, not the tables under test).
fn job_define(a: &Actor<'_>, job: u32) -> String {
    a.host()
        .data()
        .defines
        .name_of("JOB_", job as i32)
        .unwrap_or_else(|| panic!("no JOB_ define for {job}"))
        .to_owned()
}

/// Retail's maxima (`GetMaxOrigin*Point`) for `job` at `level` with STA / INT, in float as the C++. The job's
/// factors are read from `propJob.inc` here, not from the server's loaded table (review 2026-12-17: a loader
/// mis-parse would fool both sides): a row `JOB_X  AttackSpeed MaxHP MaxMP MaxFP ...`.
fn retail_max(a: &Actor<'_>, job: u32, level: u32, sta: u32, int: u32) -> [u32; 3] {
    let name = job_define(a, job);
    let text = resource_text("propJob.inc");
    let row: Vec<f32> = text
        .lines()
        .map(str::split_whitespace)
        .find_map(|mut w| {
            (w.next() == Some(name.as_str())).then(|| w.map(|x| x.parse().unwrap()).collect())
        })
        .unwrap_or_else(|| panic!("no propJob.inc row for {name}"));
    let (f_hp, f_mp, f_fp) = (row[1], row[2], row[3]);
    let (lv, sta, int) = (level as f32, sta as f32, int as f32);
    let ha = (f_hp * lv) / 2.0;
    let hb = ha * ((lv + 1.0) / 4.0) * (1.0 + sta / 50.0) + (sta * 10.0);
    let hp = (hb + 80.0) as i32;
    let f = f_mp;
    let mp = (((((lv * 2.0) + (int * 8.0)) * f) + 22.0) + (int * f)) as i32;
    let f = f_fp;
    let fp = ((((lv * 2.0) + (sta * 6.0)) * f) + (sta * f)) as i32;
    [hp as u32, mp as u32, fp as u32]
}

/// `prj.m_aJobSkill[job]`: the skills of `job`, sorted by `dwReqDisLV`, read from `propSkill.txt` here (not the
/// server's loaded table): `LoadPropItem` keeps rows with `nVer <= __VER` (15); `LoadSkill` takes those with
/// `dwItemKind1 != JTYPE_COMMON` and `dwItemKind2 == job`. Columns: 1 `ver`, 2 `dwID`, 6 `dwItemKind1`, 7
/// `dwItemKind2`, 71 `dwReqDisLV`. The ids come from the loaded defines (names, not the table under test).
fn job_skills(a: &Actor<'_>, job: u32) -> Vec<(u32, u32)> {
    let data = a.host().data();
    let name = job_define(a, job);
    let common = data
        .defines
        .name_of("JTYPE_", JTYPE_COMMON as i32)
        .unwrap_or("JTYPE_COMMON")
        .to_owned();
    let text = resource_text("propSkill.txt");
    let mut v: Vec<(u32, u32)> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .map(|l| l.split('\t').map(str::trim).collect::<Vec<_>>())
        .filter(|c| c.len() > 70 && c[0].parse::<u32>().is_ok_and(|v| v <= 15))
        .filter(|c| c[5] != common && c[6] == name)
        .map(|c| {
            let id = data
                .defines
                .value_u32(c[1])
                .unwrap_or_else(|| panic!("no define {}", c[1]));
            (id, c[70].parse().unwrap_or(0))
        })
        .collect();
    v.sort_by_key(|&(_, lv)| lv);
    v
}

/// The first slot of a job tier's skills (`AddChangeJob`).
fn slot_base(job_type: u32) -> usize {
    (match job_type {
        JTYPE_EXPERT => MAX_JOB_SKILL,
        JTYPE_PRO => MAX_JOB_SKILL + MAX_EXPERT_SKILL,
        JTYPE_MASTER => MAX_JOB_SKILL + MAX_EXPERT_SKILL + MAX_PRO_SKILL,
        JTYPE_HERO => MAX_JOB_SKILL + MAX_EXPERT_SKILL + MAX_PRO_SKILL + MAX_MASTER_SKILL,
        other => panic!("job type {other} has no job change"),
    }) as usize
}

/// Checks one change from `b` (before the chain's last quest) to the actor now, against retail. Returns the
/// checks' lines; panics with all mismatches.
fn check_change(
    a: &mut Actor<'_>,
    kind: Kind,
    want_job: u32,
    quest: u32,
    b: &State,
    seen: &[pb::JobChanged],
) -> Vec<String> {
    let s = state(a);
    let data = a.host().data();
    // `__EndQuest`'s `AddSkillPoint` runs before the script's `ChangeJob`: the cap of the job before
    let reward_sp = quests::retail_add_skill_point(
        &data,
        b.job as i32,
        b.sp_total,
        data.quests
            .quests
            .get(quest)
            .map_or(0, |p| p.end_reward_skill_point),
    );
    let mut ok = Vec::new();
    let mut bad = Vec::new();
    let mut check = |name: &str, pass: bool, line: String| {
        if pass {
            ok.push(format!("{name}: {line}"));
        } else {
            bad.push(format!("{name}: {line}"));
        }
    };

    // the job (`AddChangeJob`: `m_nJob = nJob`)
    check(
        "job",
        s.job == want_job,
        format!("{} -> {} (retail {want_job})", b.job, s.job),
    );

    // the skills, slot by slot as `AddChangeJob`: the new job's skills written into the tier's slots from its base
    // (`lpSkill->dwSkill = pSkillProp->dwID`), which keeps the slot's old level (a master's: `dwLevel = 1`); what
    // was in those slots is gone, the rest kept. VS19's Vagrant list has 7 skills (3 + the 4 `SI_GEN_EVE_*` of
    // B106), so a Vagrant's slots 3..6 are taken and the first job's skills overwrite them, as retail's
    let jt = data.jobs.info[want_job as usize].as_ref().unwrap().job_type;
    let base = slot_base(jt);
    let new = job_skills(a, want_job);
    let mut want_slots = b.slots.clone();
    let mut want_levels: BTreeMap<u32, u32> = BTreeMap::new();
    for (i, &(id, _)) in new.iter().enumerate() {
        let old = want_slots.get(base + i).copied().unwrap_or(NULL_ID);
        let lv = if kind == Kind::Master {
            1
        } else {
            b.skills.get(&old).copied().unwrap_or(0)
        };
        if base + i < want_slots.len() {
            want_slots[base + i] = id;
        }
        want_levels.insert(id, lv);
    }
    let mut want: BTreeMap<u32, u32> = BTreeMap::new();
    for &id in want_slots.iter().filter(|&&x| x != NULL_ID) {
        let lv = want_levels
            .get(&id)
            .or_else(|| b.skills.get(&id))
            .copied()
            .unwrap_or(0);
        want.insert(id, lv);
    }
    let lost: Vec<u32> = b
        .skills
        .keys()
        .copied()
        .filter(|id| !want.contains_key(id))
        .collect();
    let missing: Vec<_> = want
        .iter()
        .filter(|(id, lv)| s.skills.get(id) != Some(lv))
        .map(|(id, lv)| format!("{id}@{lv} (has {:?})", s.skills.get(id)))
        .collect();
    let extra: Vec<_> = s
        .skills
        .keys()
        .filter(|id| !want.contains_key(id))
        .collect();
    check(
        "skills",
        missing.is_empty() && extra.is_empty() && !new.is_empty(),
        format!(
            "{} new from slot {base}, {} before, overwritten {lost:?}; missing {missing:?}, extra {extra:?}",
            new.len(),
            b.skills.len()
        ),
    );

    // what the client was told (`JobChanged`) is the server's set
    let slots = combat::skill_slots(a);
    let client: std::collections::BTreeSet<u32> =
        slots.iter().copied().filter(|&x| x != NULL_ID).collect();
    let server: std::collections::BTreeSet<u32> = s.skills.keys().copied().collect();
    check(
        "client skills",
        client == server,
        format!(
            "{} slots told; only client {:?}, only server {:?}",
            client.len(),
            client.difference(&server).collect::<Vec<_>>(),
            server.difference(&client).collect::<Vec<_>>()
        ),
    );

    // the tier's slots: exactly the new skills, in `dwReqDisLV` order (ties in any order); the others as before
    let others_kept = slots
        .iter()
        .zip(&want_slots)
        .enumerate()
        .all(|(i, (g, w))| (base..base + new.len()).contains(&i) || g == w);
    let got: Vec<u32> = slots
        .get(base..base + new.len())
        .map(<[u32]>::to_vec)
        .unwrap_or_default();
    let lv_of = |id: u32| new.iter().find(|n| n.0 == id).map(|n| n.1);
    let same_set = {
        let mut g = got.clone();
        let mut w: Vec<u32> = new.iter().map(|n| n.0).collect();
        g.sort_unstable();
        w.sort_unstable();
        g == w
    };
    let ordered = got.windows(2).all(|w| lv_of(w[0]) <= lv_of(w[1]));
    check(
        "slots",
        same_set && ordered && others_kept && slots.len() == want_slots.len(),
        format!(
            "slots {base}..{} = {got:?}; other slots as before: {others_kept}",
            base + new.len()
        ),
    );

    // stats and stat points
    let (want_stats, want_gp) = match kind {
        // `InitStat` at the level before any `SetLevel`
        Kind::First => ([15; 4], (b.level - 1) * 2),
        Kind::Master => ([15; 4], ((b.level - 1) * 2).wrapping_sub(120)),
        Kind::Second => (b.stats, b.gp),
        Kind::Hero => (b.stats, b.gp + 15),
    };
    check(
        "stats",
        s.stats == want_stats,
        format!("{:?} -> {:?} (retail {want_stats:?})", b.stats, s.stats),
    );
    check(
        "stat points",
        s.gp == want_gp,
        format!("{} -> {} (retail {want_gp})", b.gp, s.gp),
    );

    // level and EXP
    let (want_level, want_exp) = match kind {
        Kind::First | Kind::Second => (b.level, b.exp),
        Kind::Master => (60, 0),
        Kind::Hero => (121, 0),
    };
    check(
        "level",
        s.level == want_level && s.exp == want_exp,
        format!(
            "{} ({} exp) -> {} ({} exp), retail {want_level} ({want_exp})",
            b.level, b.exp, s.level, s.exp
        ),
    );

    // skill points: none from the change itself, only the quest's own reward
    check(
        "skill points",
        s.sp - b.sp == reward_sp,
        format!(
            "{} -> {} (the quest gives {reward_sp:+} with retail's cap, {} granted before; the change none)",
            b.sp, s.sp, b.sp_total
        ),
    );

    // the maxima with the new job
    let want_max = retail_max(a, s.job, s.level, s.stats[1], s.stats[3]);
    check(
        "hp/mp/fp max",
        s.max == want_max,
        format!("{:?} -> {:?} (retail {want_max:?})", b.max, s.max),
    );

    // the copy for the players around (`CUserMng::AddNearSetChangeJob`): the job, and from the character's slots 21 from
    // slot 20 for a master or hero, else 20 from slot 3; told once
    let (from, count) = observer_slots(kind);
    let want_seen: Vec<(u32, u32)> = slots
        .iter()
        .skip(from)
        .take(count)
        .map(|id| (*id, s.skills.get(id).copied().unwrap_or(0)))
        .collect();
    let got_seen: Vec<(i32, Vec<(u32, u32)>)> = seen
        .iter()
        .map(|j| {
            let skills = j.skills.iter().map(|k| (k.skill_id, k.level)).collect();
            (j.job, skills)
        })
        .collect();
    check(
        "observer",
        // a level above 0 in the copy (`raise_observed`), or the levels would not be compared at all
        want_seen.len() == count
            && (kind == Kind::First || want_seen.iter().any(|k| k.1 > 0))
            && got_seen == [(want_job as i32, want_seen.clone())],
        format!("a second player saw {got_seen:?} (retail job {want_job}, {want_seen:?})"),
    );

    assert_eq!(
        ok.len() + bad.len(),
        CHECKS_PER_CHANGE,
        "the checks of a change changed: {ok:?} {bad:?}"
    );
    assert!(
        bad.is_empty(),
        "{kind:?} change by quest {quest} to job {want_job}:\n  {}\n(passed: {ok:?})",
        bad.join("\n  ")
    );
    ok
}

/// Plays quest `name` in chain mode; panics on a fail or a skip.
fn chain_quest(a: &mut Actor<'_>, name: &str, log: &mut Vec<Value>) -> u32 {
    let q = must(a.define(name));
    let v = quests::run_with(
        a,
        q,
        RunOptions {
            real_drops: true,
            chain: true,
        },
    );
    eprintln!(
        "{name}: {} ({} ms) {}",
        v["verdict"],
        v["ms"],
        v.get("reason").map_or(String::new(), Value::to_string)
    );
    let verdict = v["verdict"].as_str().unwrap_or("").to_owned();
    assert!(
        verdict == "pass" || verdict == "pass-with-gm",
        "{name}: {}",
        serde_json::to_string_pretty(&v).unwrap()
    );
    // a chain quest's stand-ins are only the fight (`/ok`, `/ud`, kills spawned by `/cn`), travel to a monster's
    // field, and the rest of an END item count by `/ci`: never a setup (`/lv`, an earlier quest by GM, a begin
    // item by `/ci`) (review of item 9)
    for s in v["stand_ins"].as_array().unwrap() {
        let s = s.as_str().unwrap();
        let allowed = s.starts_with("/ok ")
            || s.starts_with("/ud ")
            || s.contains(" spawned at the actor by /cn")
            || s.starts_with("end item ")
            || s.starts_with("patrol zone by teleport")
            || s.contains("teleport")
            || s.contains("by /goto");
        assert!(allowed, "{name}: a stand-in a chain must not need: {s}");
    }
    // the quest is done and in the book
    let st = must(a.detail())
        .quests
        .iter()
        .find(|x| x.quest == q)
        .map(|x| x.state);
    assert_eq!(st, Some(QS_END), "{name} not ended in the book");
    log.push(v);
    q
}

/// [`chain_quest`] for a quest whose end changes the job, with `watch` standing at the end NPC; returns the
/// `JobChanged` copies `watch` got about `a`.
fn watched_quest(
    a: &mut Actor<'_>,
    watch: &mut Actor<'_>,
    name: &str,
    log: &mut Vec<Value>,
) -> (u32, Vec<pb::JobChanged>) {
    let q = must(a.define(name));
    let data = a.host().data();
    let ender = data
        .quests
        .quests
        .get(q)
        .unwrap()
        .end_character
        .to_ascii_lowercase();
    must(travel::to_npc(watch, &ender));
    must(watch.drain());
    let mark = watch.log.len();
    chain_quest(a, name, log);
    must(watch.drain());
    let seen = watch.log[mark..]
        .iter()
        .filter(|e| e.obj_id == a.obj_id)
        .filter_map(|e| match &e.msg {
            pb::server_msg::Msg::JobChanged(j) => Some(j.clone()),
            _ => None,
        })
        .collect();
    (q, seen)
}

/// A `/lv` stand-in, checked.
fn level(a: &mut Actor<'_>, line: &str, job: u32, lv: u32, stand_ins: &mut Vec<String>) {
    must(gm::line(a, line));
    let d = must(a.detail());
    assert_eq!(
        (d.job, d.level),
        (job, lv),
        "{line} gave job {} level {}",
        d.job,
        d.level
    );
    stand_ins.push(format!(
        "{line} (retail InitLevel: stats and skills rebuilt)"
    ));
}

/// The slots of the copy for the players around, `(first, count)` (`AddNearSetChangeJob`), after a `kind` change.
fn observer_slots(kind: Kind) -> (usize, usize) {
    match kind {
        Kind::First | Kind::Second => (3, 20),
        Kind::Master | Kind::Hero => (20, 21),
    }
}

/// Raises the first skill that can reach it inside the slots a second player is told after `kind` to [`OBSERVED_LEVEL`], as a player
/// has skills at that point: with every level at 0 the copy's levels would prove nothing (review of #143). Not
/// before the first change: see the header.
fn raise_observed(a: &mut Actor<'_>, kind: Kind, stand_ins: &mut Vec<String>) {
    let (from, count) = observer_slots(kind);
    let data = a.host().data();
    let id = combat::skill_slots(a)
        .into_iter()
        .skip(from)
        .take(count)
        // some skills stop at level 1
        .find(|&s| s != NULL_ID && data.skills.get(s).is_some_and(|p| p.expert_max >= OBSERVED_LEVEL))
        .expect("no skill to raise in the observers' slots");
    let line = format!("/skilllevel {id} {OBSERVED_LEVEL}");
    must(gm::line(a, &line));
    let d = must(a.detail());
    let lv = d.skills.iter().find(|s| s.skill == id).map(|s| s.level);
    assert_eq!(lv, Some(OBSERVED_LEVEL), "{line}");
    stand_ins.push(format!("{line} (a skill level the second player is told)"));
}

/// Spends some stat points, as a player would before a change.
fn spend(a: &mut Actor<'_>) {
    let gp = must(a.detail()).stat_points;
    assert!(gp >= 5, "only {gp} stat points to spend");
    must(stats::spend(a, [2, 1, 1, 1]));
}

/// Fills the EXP bar at level 120 by real kills until retail's cap: EXP one short of the next level
/// (`AddExperience`: `return (MAX_LEVEL, need(next) - 1)`), so `GetExpPercent()` is 9999. Returns the kills.
fn fill_exp(a: &mut Actor<'_>) -> u32 {
    let data = a.host().data();
    let lv = stats::progress(a).level;
    assert_eq!(lv, 120, "the bar is filled at 120");
    let need = data.exp.character[lv as usize + 1].exp1;
    let mut kills = 0;
    for _ in 0..200 {
        if stats::progress(a).exp >= need - 1 {
            break;
        }
        must(combat::hunt(a, EXP_MONSTER, EXP_ROUND));
        kills += EXP_ROUND;
    }
    let p = stats::progress(a);
    let percent = p.exp * 10000 / need;
    assert_eq!(
        (p.level, p.exp, percent),
        (120, need - 1, 9999),
        "after {kills} kills: retail stops at level 120, EXP {} (99.99 %)",
        need - 1
    );
    kills
}

/// One character through its whole path; returns the report.
fn run_path(path: &Path) -> Value {
    let Some(server) = common::start_with(&[("rates.monster_exp", toml::Value::Float(EXP_RATE))])
    else {
        return Value::Null;
    };
    let t = Instant::now();
    let name = format!("Jc{}{}", path.first, path.second);
    let mut a = must(Actor::spawn(&server, &name));
    // a second player, who sees each change
    let mut watch = must(Actor::spawn(
        &server,
        &format!("Wa{}{}", path.first, path.second),
    ));
    let mut stand_ins = vec![format!("rates.monster_exp = {EXP_RATE} (server setting)")];
    let mut quests_log = Vec::new();
    let mut changes = Vec::new();

    // gear off: the maxima are checked with the base stats
    for h in items::held(&a).into_iter().filter(|h| h.worn) {
        must(items::unequip(&mut a, h.obj_id));
    }
    stand_ins.push("starter gear taken off".to_owned());
    let data = a.host().data();
    let name_of = |j: u32| data.jobs.info[j as usize].as_ref().unwrap().name.clone();

    // 1. the first job: a Vagrant at 15
    level(&mut a, "/lv vagrant 15", 0, 15, &mut stand_ins);
    let tag = path.first;
    for step in ["BFTRN", "TRN1", "TRN2"] {
        chain_quest(&mut a, &format!("QUEST_VOC{tag}_{step}"), &mut quests_log);
    }
    spend(&mut a);
    let b = state(&mut a);
    let (q, seen) = watched_quest(
        &mut a,
        &mut watch,
        &format!("QUEST_VOC{tag}_TRN3"),
        &mut quests_log,
    );
    changes.push(json!({"kind": "first", "checks": check_change(&mut a, Kind::First, path.first_job, q, &b, &seen)}));

    // 2. the second job, at 60
    let first = name_of(path.first_job);
    level(
        &mut a,
        &format!("/lv {first} 60"),
        path.first_job,
        60,
        &mut stand_ins,
    );
    let tag = path.second;
    for step in ["TRN1", "TRN2", "TRN3", "TRN4"] {
        chain_quest(&mut a, &format!("QUEST_HERO{tag}_{step}"), &mut quests_log);
    }
    spend(&mut a);
    raise_observed(&mut a, Kind::Second, &mut stand_ins);
    let b = state(&mut a);
    let (q, seen) = watched_quest(
        &mut a,
        &mut watch,
        &format!("QUEST_HERO{tag}_TRN5"),
        &mut quests_log,
    );
    changes.push(json!({"kind": "second", "checks": check_change(&mut a, Kind::Second, path.second_job, q, &b, &seen)}));

    // 3. the master, at 120 with 99.99 %
    let second = name_of(path.second_job);
    level(
        &mut a,
        &format!("/lv {second} 120"),
        path.second_job,
        120,
        &mut stand_ins,
    );
    spend(&mut a);
    let kills = fill_exp(&mut a);
    stand_ins.push(format!("{kills} real kills of {EXP_MONSTER} to 99.99 %"));
    raise_observed(&mut a, Kind::Master, &mut stand_ins);
    let b = state(&mut a);
    let master_job = path.second_job + 10;
    let (q, seen) = watched_quest(&mut a, &mut watch, "QUEST_MASTER", &mut quests_log);
    changes.push(
        json!({"kind": "master", "checks": check_change(&mut a, Kind::Master, master_job, q, &b, &seen)}),
    );

    // 4. the hero: the master at 120 with 99.99 %
    let master = name_of(master_job);
    level(
        &mut a,
        &format!("/lv {master} 120 1"),
        master_job,
        120,
        &mut stand_ins,
    );
    spend(&mut a);
    let kills = fill_exp(&mut a);
    stand_ins.push(format!(
        "{kills} real kills of {EXP_MONSTER} to 99.99 % (master: half EXP)"
    ));
    raise_observed(&mut a, Kind::Hero, &mut stand_ins);
    let b = state(&mut a);
    let (q, seen) = watched_quest(&mut a, &mut watch, "QUEST_HERO", &mut quests_log);
    changes.push(
        json!({"kind": "hero", "checks": check_change(&mut a, Kind::Hero, master_job + 8, q, &b, &seen)}),
    );

    assert_eq!(changes.len(), CHANGES_PER_PATH);
    assert_eq!(quests_log.len(), QUESTS_PER_PATH);
    let report = json!({
        "path": format!("{} -> {}", first, second),
        "stand_ins": stand_ins,
        "changes": changes,
        "quests": quests_log,
        "seconds": t.elapsed().as_secs_f64(),
    });
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/job-chain-report");
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        format!("{dir}/{}{}.json", path.first, path.second),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .unwrap();
    eprintln!(
        "{}{}: {} job changes, {} quests in {:.1} s",
        path.first,
        path.second,
        changes.len(),
        quests_log.len(),
        t.elapsed().as_secs_f64()
    );
    report
}

#[test]
fn coverage_is_pinned() {
    assert_eq!(PATHS.len(), PATHS_PINNED);
    // every second job once, each from its own first job (`dwJobBase`)
    let mut seconds: Vec<u32> = PATHS.iter().map(|p| p.second_job).collect();
    seconds.sort_unstable();
    seconds.dedup();
    assert_eq!(seconds, (6..=13).collect::<Vec<_>>());
}

#[test]
fn knight() {
    run_path(&PATHS[0]);
}
#[test]
fn blade() {
    run_path(&PATHS[1]);
}
#[test]
fn jester() {
    run_path(&PATHS[2]);
}
#[test]
fn ranger() {
    run_path(&PATHS[3]);
}
#[test]
fn ringmaster() {
    run_path(&PATHS[4]);
}
#[test]
fn billposter() {
    run_path(&PATHS[5]);
}
#[test]
fn psykeeper() {
    run_path(&PATHS[6]);
}
#[test]
fn elementor() {
    run_path(&PATHS[7]);
}
