//! Every skill (test coverage plan, item 7).
//!
//! For every job with skills (Vagrant, the 4 first jobs, the 8 second jobs, their masters and heroes), a character of
//! that job at its tier's top level gets every job skill (`/skilllevelAll`), then each skill at level 1 and at its
//! maximum (`dwExpertMax`) is cast with a weapon it accepts, and checked against `CMover::DoUseSkill`
//! (`_Common/MoverSkill.cpp`) and the code it calls, written here from the C++:
//! - **cast**: an attack skill (`nEvildoing < 0`) on a monster hits it; any other skill on oneself is cast; a
//!   `WUI_NOW` skill always on oneself (retail refuses another target);
//! - **cost**: MP and FP drop by the level's `nReqMp` / `nReqFp` (`GetReqMp` / `GetReqFp`: no `DST_*_DEC_RATE` on a
//!   plain character);
//! - **cooldown**: with a `dwCooldown`, an immediate second cast is refused with `TID_GAME_SKILLWAITTIME`
//!   (`SetCoolTime` / `GetReuseDelay`);
//! - **buff**: a lasting self skill (`dwSkillTime > 0`) leaves the buff `BUFF_SKILL` of the skill for `dwSkillTime`
//!   plus the stat bonus of `SubReferTime` (`MoverActEvent.cpp`: `RT_TIME` refers, `refer/10 * stat + level *
//!   stat/50`), gone after a time skip past it and one whole buff pass;
//! - **weapon**: a skill with a `dwLinkKind` is refused bare-handed with `TID_GAME_WRONGITEM`.
//!
//! **Time:** buffs end only on the mover's own buff pass, every 16 ticks with the mover's id as its phase
//! (`buff/tick.rs`, retail's `(m_nCount & 15) == 0`), and a time skip runs ONE tick after the jump: whatever ran out in
//! a skip is still on until that pass, so every skip here that must leave a buff gone is followed by a whole pass
//! ([`BUFF_PASS`] ticks). Which tick a check lands on moves from run to run (a character's creation waits on the
//! database in real time), so a wait shorter than the pass is a flaky test, not a slow one (issue #8).
//!
//! Findings are sorted by hand in [`SORTED`] (`(kind, skill define, verdict)`); any other fails, a sorted one no
//! longer found is stale. Report: `target/skill-report/sweep.json`. BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE`
//! set: `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^skill_sweep::/)'`.
//! `JOBS=Knight,Ringmaster` runs only those (`/lv` names).

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::defs::attribute::{
    DST_DEX, DST_FP, DST_INT, DST_MP, DST_STA, HD_DUAL, KT_MAGIC, RT_TIME,
};
use flyff_common::defs::define::WUI_NOW;
use flyff_common::defs::itemkind::{
    IK3_BOW, IK3_ENCHANTWEAPON, IK3_MAGICBOTH, IK3_STAFF, IK3_WAND, IK3_YOBO, IK3_YOYO,
};
use flyff_common::defs::job::{JTYPE_BASE, JTYPE_EXPERT, JTYPE_HERO, JTYPE_MASTER, JTYPE_PRO};
use flyff_common::defs::text::{TID_GAME_SKILLWAITTIME, TID_GAME_WRONGITEM};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_game::buff::BUFF_SKILL;
use flyff_game::buff::tick::PERIOD as BUFF_PASS;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{combat, gm, items};
use ours_actor::{Actor, Outcome, Report};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Instant;

/// Findings sorted by hand: `(kind, skill define, verdict)`. A verdict starts with `retail:` (retail does the same),
/// `harness:` (the test cannot drive it yet), `open:` (filed in BUGS.md, not settled) or `fixed:`.
const SORTED: &[(&str, &str, &str)] = &[
    (
        "no buff",
        "SI_GEN_EVE_QUICKSTEP",
        "open: B106, the four SI_GEN_EVE_* event buffs are in the Vagrant's job skills (VS19 propSkill dwItemJob 0) and casting them is refused silently (Quick Step at level 1 casts without a buff); whether retail lets a player cast them is not settled",
    ),
    (
        "not cast (self) max refused",
        "SI_GEN_EVE_QUICKSTEP",
        "open: B106, the four SI_GEN_EVE_* event buffs are in the Vagrant's job skills (VS19 propSkill dwItemJob 0) and casting them is refused silently (Quick Step at level 1 casts without a buff); whether retail lets a player cast them is not settled",
    ),
    (
        "not cast (self) lv1 refused",
        "SI_GEN_EVE_HASTE",
        "open: B106, the four SI_GEN_EVE_* event buffs are in the Vagrant's job skills (VS19 propSkill dwItemJob 0) and casting them is refused silently (Quick Step at level 1 casts without a buff); whether retail lets a player cast them is not settled",
    ),
    (
        "not cast (self) max refused",
        "SI_GEN_EVE_HASTE",
        "open: B106, the four SI_GEN_EVE_* event buffs are in the Vagrant's job skills (VS19 propSkill dwItemJob 0) and casting them is refused silently (Quick Step at level 1 casts without a buff); whether retail lets a player cast them is not settled",
    ),
    (
        "not cast (self) lv1 refused",
        "SI_GEN_EVE_HEAPUP",
        "open: B106, the four SI_GEN_EVE_* event buffs are in the Vagrant's job skills (VS19 propSkill dwItemJob 0) and casting them is refused silently (Quick Step at level 1 casts without a buff); whether retail lets a player cast them is not settled",
    ),
    (
        "not cast (self) max refused",
        "SI_GEN_EVE_HEAPUP",
        "open: B106, the four SI_GEN_EVE_* event buffs are in the Vagrant's job skills (VS19 propSkill dwItemJob 0) and casting them is refused silently (Quick Step at level 1 casts without a buff); whether retail lets a player cast them is not settled",
    ),
    (
        "not cast (self) lv1 refused",
        "SI_GEN_EVE_ACCURACY",
        "open: B106, the four SI_GEN_EVE_* event buffs are in the Vagrant's job skills (VS19 propSkill dwItemJob 0) and casting them is refused silently (Quick Step at level 1 casts without a buff); whether retail lets a player cast them is not settled",
    ),
    (
        "not cast (self) max refused",
        "SI_GEN_EVE_ACCURACY",
        "open: B106, the four SI_GEN_EVE_* event buffs are in the Vagrant's job skills (VS19 propSkill dwItemJob 0) and casting them is refused silently (Quick Step at level 1 casts without a buff); whether retail lets a player cast them is not settled",
    ),
    (
        "not run",
        "SI_MER_SUP_IMPOWERWEAPON",
        "harness: IK3_ENCHANTWEAPON wants an element-upgraded weapon in hand (item 10, upgrades)",
    ),
    (
        "not cast (attack) lv1 tid 2473",
        "SI_ACR_YOYO_SNITCH",
        "retail: DoUseSkill checks Dark Illusion first (`if( !HasBuff( BUFF_SKILL, SI_ACR_SUP_DARKILLUSION ) )` -> TID_GAME_REQ_DARK, 2473), before the weapon",
    ),
    (
        "not cast (attack) max tid 2473",
        "SI_ACR_YOYO_SNITCH",
        "retail: DoUseSkill checks Dark Illusion first (`if( !HasBuff( BUFF_SKILL, SI_ACR_SUP_DARKILLUSION ) )` -> TID_GAME_REQ_DARK, 2473), before the weapon",
    ),
    (
        "bare hands",
        "SI_ACR_YOYO_SNITCH",
        "retail: DoUseSkill checks Dark Illusion first (`if( !HasBuff( BUFF_SKILL, SI_ACR_SUP_DARKILLUSION ) )` -> TID_GAME_REQ_DARK, 2473), before the weapon",
    ),
    (
        "cost MP none",
        "SI_ASS_CHEER_CIRCLEHEALING",
        "retail: (the finding says none: nothing paid) a party (EXT_TROUPE) skill without a party succeeds on nobody, and OnMagicSkill pays only `if( bSuccess )` (MoverActEvent.cpp): no cost, no buff",
    ),
    (
        "not cast (attack) lv1 tid 632",
        "SI_BLD_DOUBLE_ARMORPENETRATE",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (attack) max tid 632",
        "SI_BLD_DOUBLE_ARMORPENETRATE",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (self) lv1 tid 632",
        "SI_BLD_SUP_BERSERK",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (self) max tid 632",
        "SI_BLD_SUP_BERSERK",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (attack) lv1 tid 632",
        "SI_BLD_DOUBLE_SONICBLADE",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (attack) max tid 632",
        "SI_BLD_DOUBLE_SONICBLADE",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (attack) lv1 tid 632",
        "SI_BLD_DOUBLE_CROSSSTRIKE",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (attack) max tid 632",
        "SI_BLD_DOUBLE_CROSSSTRIKE",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (attack) lv1 tid 2473",
        "SI_JST_YOYO_VATALSTAB",
        "retail: DoUseSkill checks Dark Illusion first (`if( !HasBuff( BUFF_SKILL, SI_ACR_SUP_DARKILLUSION ) )` -> TID_GAME_REQ_DARK, 2473), before the weapon",
    ),
    (
        "not cast (attack) max tid 2473",
        "SI_JST_YOYO_VATALSTAB",
        "retail: DoUseSkill checks Dark Illusion first (`if( !HasBuff( BUFF_SKILL, SI_ACR_SUP_DARKILLUSION ) )` -> TID_GAME_REQ_DARK, 2473), before the weapon",
    ),
    (
        "bare hands",
        "SI_JST_YOYO_VATALSTAB",
        "retail: DoUseSkill checks Dark Illusion first (`if( !HasBuff( BUFF_SKILL, SI_ACR_SUP_DARKILLUSION ) )` -> TID_GAME_REQ_DARK, 2473), before the weapon",
    ),
    (
        "cost MP none",
        "SI_RIN_HEAL_HEALRAIN",
        "retail: (the finding says none: nothing paid) a party (EXT_TROUPE) skill without a party succeeds on nobody, and OnMagicSkill pays only `if( bSuccess )` (MoverActEvent.cpp): no cost, no buff",
    ),
    (
        "cost MP none",
        "SI_RIN_SQU_GEBURAHTIPHRETH",
        "retail: (the finding says none: nothing paid) a party (EXT_TROUPE) skill without a party succeeds on nobody, and OnMagicSkill pays only `if( bSuccess )` (MoverActEvent.cpp): no cost, no buff",
    ),
    (
        "no buff",
        "SI_RIN_SQU_GEBURAHTIPHRETH",
        "retail: a party (EXT_TROUPE) skill without a party succeeds on nobody, and OnMagicSkill pays only `if( bSuccess )` (MoverActEvent.cpp): no cost, no buff",
    ),
    (
        "not cast (attack) lv1 cast",
        "SI_PSY_PSY_PSYCHICWALL",
        "retail: Psychic Wall raises a wall (a ctrl) that hurts what walks into it; a standing dummy may never touch it within the window",
    ),
    (
        "not cast (attack) max cast",
        "SI_PSY_PSY_PSYCHICWALL",
        "retail: Psychic Wall raises a wall (a ctrl) that hurts what walks into it; a standing dummy may never touch it within the window",
    ),
    (
        "not cast (self) lv1 tid 615",
        "SI_KNT_MASTER_TWOHANDMASTER",
        "retail: the master skill costs 500 FP (Knuckle Master: 500 MP) at every level, more than the character has (a Knight at 120: 310 FP); DoUseSkill refuses with TID_GAME_REQFP / REQMP, the text in this finding's kind",
    ),
    (
        "not cast (self) max tid 615",
        "SI_KNT_MASTER_TWOHANDMASTER",
        "retail: the master skill costs 500 FP (Knuckle Master: 500 MP) at every level, more than the character has (a Knight at 120: 310 FP); DoUseSkill refuses with TID_GAME_REQFP / REQMP, the text in this finding's kind",
    ),
    (
        "not cast (self) lv1 tid 632",
        "SI_BLD_MASTER_ONEHANDMASTER",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (self) max tid 632",
        "SI_BLD_MASTER_ONEHANDMASTER",
        "harness: a dual-wield skill (dwHanded HD_DUAL, or the Blade's one-hand master) needs the second weapon in the left hand; the actor's equip names no part, so the server swaps the right hand (TID_GAME_WRONGITEM)",
    ),
    (
        "not cast (self) lv1 tid 615",
        "SI_JST_MASTER_YOYOMASTER",
        "retail: the master skill costs 500 FP (Knuckle Master: 500 MP) at every level, more than the character has (a Knight at 120: 310 FP); DoUseSkill refuses with TID_GAME_REQFP / REQMP, the text in this finding's kind",
    ),
    (
        "not cast (self) max tid 615",
        "SI_JST_MASTER_YOYOMASTER",
        "retail: the master skill costs 500 FP (Knuckle Master: 500 MP) at every level, more than the character has (a Knight at 120: 310 FP); DoUseSkill refuses with TID_GAME_REQFP / REQMP, the text in this finding's kind",
    ),
    (
        "not cast (self) lv1 tid 615",
        "SI_RAG_MASTER_BOWMASTER",
        "retail: the master skill costs 500 FP (Knuckle Master: 500 MP) at every level, more than the character has (a Knight at 120: 310 FP); DoUseSkill refuses with TID_GAME_REQFP / REQMP, the text in this finding's kind",
    ),
    (
        "not cast (self) max tid 615",
        "SI_RAG_MASTER_BOWMASTER",
        "retail: the master skill costs 500 FP (Knuckle Master: 500 MP) at every level, more than the character has (a Knight at 120: 310 FP); DoUseSkill refuses with TID_GAME_REQFP / REQMP, the text in this finding's kind",
    ),
    (
        "not cast (self) lv1 tid 616",
        "SI_BIL_MASTER_KNUCKLEMASTER",
        "retail: the master skill costs 500 FP (Knuckle Master: 500 MP) at every level, more than the character has (a Knight at 120: 310 FP); DoUseSkill refuses with TID_GAME_REQFP / REQMP, the text in this finding's kind",
    ),
    (
        "not cast (self) max tid 616",
        "SI_BIL_MASTER_KNUCKLEMASTER",
        "retail: the master skill costs 500 FP (Knuckle Master: 500 MP) at every level, more than the character has (a Knight at 120: 310 FP); DoUseSkill refuses with TID_GAME_REQFP / REQMP, the text in this finding's kind",
    ),
];

const NULL_ID: u32 = u32::MAX;
/// Game ticks per second.
const TPS: u64 = 15;
/// Coverage pins of the whole sweep (VS19; re-pinned 2026-12-18, issue #8): casts, exact costs, cooldowns refused,
/// buffs timed and ended, bare-handed refusals, cooldowns released (checked at the max level only). Up from 1523 /
/// 1471: with the whole buff pass the clean start holds, so Spring Attack lv 10 casts (its first equip was refused
/// silently in the ticks right after the skip; the fresh character the sweep fell back to wore one axe) and the
/// `nReqMp 9999999` hero skills are no longer refused now and then.
const PINS: (u32, u32, u32, u32, u32, u32) = (1526, 1474, 305, 448, 585, 150);
/// How far a count may fall below its pin (what still moves from run to run: see the pin check).
const PIN_SLACK: u32 = 3;
/// The monster attack skills are tried on.
const DUMMY: &str = "MI_AIBATT1";

fn job_type(data: &GameData, job: u32) -> u32 {
    data.jobs
        .info
        .get(job as usize)
        .and_then(Option::as_ref)
        .map_or(NULL_ID, |j| j.job_type)
}

fn job_name(data: &GameData, job: u32) -> String {
    data.jobs
        .info
        .get(job as usize)
        .and_then(Option::as_ref)
        .map_or_else(|| job.to_string(), |j| j.name.clone())
}

/// The `/lv` line for `job` at its tier's top level, and that level.
fn setup(data: &GameData, job: u32) -> Option<(String, u32)> {
    Some(match job_type(data, job) {
        JTYPE_BASE => (format!("/lv {} 15", job_name(data, job)), 15),
        JTYPE_EXPERT => (format!("/lv {} 60", job_name(data, job)), 60),
        JTYPE_PRO => (format!("/lv {} 120", job_name(data, job)), 120),
        JTYPE_MASTER => (format!("/lv {} 120 1", job_name(data, job - 10)), 120),
        JTYPE_HERO => (format!("/lv {} 129 2", job_name(data, job - 18)), 129),
        _ => return None,
    })
}

/// `job` and every job it grew from (`dwJobBase`).
fn chain(data: &GameData, job: u32) -> Vec<u32> {
    let mut out = vec![job];
    let mut j = job;
    for _ in 0..8 {
        let Some(base) = data
            .jobs
            .info
            .get(j as usize)
            .and_then(Option::as_ref)
            .map(|i| i.job_base)
        else {
            break;
        };
        if base == j || base == NULL_ID || out.contains(&base) {
            break;
        }
        out.push(base);
        j = base;
    }
    out
}

/// An item of kind `ik3` (and `handed`, when set) that a male `job` at `level` may wear: the lowest level one.
fn wearable(data: &GameData, job: u32, level: u32, ik3: u32, handed: u32) -> Option<u32> {
    let jobs = chain(data, job);
    data.items
        .values()
        .filter(|p| p.item_kind3 == ik3 && p.parts != NULL_ID)
        .filter(|p| handed == NULL_ID || p.handed == handed)
        .filter(|p| p.item_sex == NULL_ID || p.item_sex == 0)
        .filter(|p| p.item_job == NULL_ID || p.item_job == 0 || jobs.contains(&p.item_job))
        .filter(|p| p.limit_level1 == NULL_ID || p.limit_level1 <= level)
        .min_by_key(|p| {
            (
                if p.limit_level1 == NULL_ID {
                    0
                } else {
                    p.limit_level1
                },
                p.id,
            )
        })
        .map(|p| p.id)
}

/// The weapon (and bullets) a skill needs, worn; `Err` names what is missing.
fn arm(
    a: &mut Actor<'_>,
    data: &GameData,
    job: u32,
    level: u32,
    s: &ItemProp,
) -> Result<(), String> {
    let kinds: Vec<u32> = match s.link_kind {
        // no weapon kind but a hand type (the Vagrant's one-handed skills): any weapon of that hand type; retail
        // compares `dwHanded` with the item in hand, and the bare hand is not one-handed
        NULL_ID if s.handed != NULL_ID => data
            .items
            .values()
            .filter(|p| p.item_kind1 == flyff_common::defs::itemkind::IK1_WEAPON)
            .map(|p| p.item_kind3)
            .collect::<BTreeSet<u32>>()
            .into_iter()
            .collect(),
        NULL_ID => return Ok(()),
        IK3_MAGICBOTH => vec![IK3_WAND, IK3_STAFF],
        IK3_YOBO => vec![IK3_YOYO, IK3_BOW],
        k => vec![k],
    };
    let handed = if s.handed == HD_DUAL {
        NULL_ID
    } else {
        s.handed
    };
    let Some(item) = kinds
        .iter()
        .find_map(|k| wearable(data, job, level, *k, handed))
    else {
        return Err(format!(
            "no wearable item of IK3 {:?} (handed {})",
            kinds, s.handed as i32
        ));
    };
    let wear = |a: &mut Actor<'_>, item: u32, n: u32| -> Result<(), String> {
        gm::line(a, &format!("/ci {item} {n}")).map_err(|f| f.why)?;
        let h = items::held(a)
            .into_iter()
            .rfind(|h| h.item_id == item && !h.worn)
            .ok_or("not created")?;
        // an item with its own cast time is worn when that cast ends (the server defers it): the verb's quiet
        // window can end first, so a silent refusal waits two seconds and looks again
        let r = items::equip(a, h.obj_id);
        if r.is_err() {
            let _ = a.wait_ticks(2 * TPS as u32);
            if items::held(a)
                .iter()
                .any(|x| x.obj_id == h.obj_id && x.worn)
            {
                return Ok(());
            }
        }
        r.map(|_| ()).map_err(|f| {
            let d = a.detail().ok();
            format!(
                "equip {item}: {} (held {:?}; hp {:?}; last {:?})",
                f.why,
                items::held(a)
                    .iter()
                    .map(|h| (h.item_id, h.worn))
                    .collect::<Vec<_>>(),
                d.map(|d| d.hp),
                f.last
            )
        })
    };
    wear(a, item, 1)?;
    if s.handed == HD_DUAL {
        wear(a, item, 1)?; // the second hand
    }
    // the bullets (`IsBullet`, `Mover.cpp`): what sits in the bullet slot must have `dwItemKind2 ==
    // dwLinkKindBullet` (its IK2, not its IK3); a bow without that field still shoots arrows
    let jobs = chain(data, job);
    let bullet = if s.link_kind_bullet != NULL_ID {
        data.items
            .values()
            .filter(|p| p.item_kind2 == s.link_kind_bullet && p.parts != NULL_ID)
            .filter(|p| p.item_job == NULL_ID || p.item_job == 0 || jobs.contains(&p.item_job))
            .filter(|p| p.limit_level1 == NULL_ID || p.limit_level1 <= level)
            .map(|p| p.id)
            .min()
    } else if data
        .items
        .get(item)
        .is_some_and(|p| p.item_kind3 == IK3_BOW)
    {
        wearable(
            data,
            job,
            level,
            flyff_common::defs::itemkind::IK3_ARROW,
            NULL_ID,
        )
    } else {
        None
    };
    if let Some(b) = bullet {
        wear(a, b, 100)?;
    }
    Ok(())
}

#[derive(Default)]
struct Log {
    found: Vec<(String, String, String)>,
    seen: BTreeSet<(String, String)>,
}

impl Log {
    fn note(&mut self, kind: &str, skill: &str, line: String) {
        if self.seen.insert((kind.into(), skill.into())) {
            eprintln!("FINDING {kind}: {line}");
            self.found.push((kind.into(), skill.into(), line));
        }
    }
}

fn outcome(r: &Report) -> String {
    match &r.settled.outcome {
        Outcome::Done(w) => w.clone(),
        o => format!("{o:?}"),
    }
}

fn texts(r: &Report) -> String {
    r.settled.data["texts"].to_string()
}

#[test]
fn every_skill() {
    let Some(server) = common::start() else {
        return;
    };
    let t0 = Instant::now();
    let data = server.handle().data();
    let only: Option<BTreeSet<String>> = std::env::var("JOBS").ok().map(|s| {
        s.split(',')
            .map(|k| k.trim().to_ascii_lowercase())
            .collect()
    });
    let sname = |id: u32| {
        data.defines
            .name_of("SI_", id as i32)
            .map_or_else(|| id.to_string(), str::to_owned)
    };
    let mut log = Log::default();
    let mut rows: Vec<Value> = Vec::new();
    let (mut casts, mut costs, mut cooldowns, mut buffs, mut weapons) =
        (0_u32, 0_u32, 0_u32, 0_u32, 0_u32);
    let mut released = 0_u32;
    let jobs: Vec<u32> = (0..data.jobs.info.len() as u32)
        .filter(|j| setup(&data, *j).is_some())
        .filter(|j| {
            only.as_ref()
                .is_none_or(|o| o.contains(&job_name(&data, *j).to_ascii_lowercase()))
        })
        .collect();
    for job in jobs {
        let (line, level) = setup(&data, job).unwrap();
        let mut fresh_n = 0_u32;
        let fresh = |n: &mut u32| {
            *n += 1;
            let mut a = must(Actor::spawn(&server, &format!("Sk{job}x{n}")));
            must(gm::line(&mut a, &line));
            must(gm::line(&mut a, "/skilllevelAll"));
            must(gm::line(&mut a, "/ud"));
            a
        };
        let mut a = fresh(&mut fresh_n);
        let skills: Vec<u32> = combat::skill_slots(&a)
            .into_iter()
            .filter(|s| *s != NULL_ID)
            .collect();
        let mut me = a.obj_id;
        for &sid in &skills {
            let Some(s) = data.skill(sid) else { continue };
            let name = sname(sid);
            if s.link_kind == IK3_ENCHANTWEAPON {
                log.note(
                    "not run",
                    &name,
                    format!("{name}: needs an element-upgraded weapon"),
                );
                continue;
            }
            for (li, lv) in [1, s.expert_max.max(1)].into_iter().enumerate() {
                // a cooldown refused on this level, checked for its release at the end of the level
                let mut release_due: Option<u32> = None;
                let Some(add) = data.add_skill(s.sub_define, lv) else {
                    log.note(
                        "data",
                        &name,
                        format!("{name}: no AddSkillProp for level {lv}"),
                    );
                    continue;
                };
                // a clean start: cooldowns and buffs of the last skill over, the bag empty, full points. The buffs
                // end on the pass after the skip: without it `/heal` filled MP to a buffed max that dropped right
                // after (MP 1078/808), and a `nReqMp 9999999` skill, which wants MP at its max, was refused (#8)
                must(a.skip(TPS * 1200));
                must(a.wait_ticks(BUFF_PASS as u32));
                must(gm::line(&mut a, "/InvenClear"));
                // a weapon that will not go on: a state an earlier skill left (a cheer, a dual setup); a fresh
                // character of the job tries once more, so a failure that stays is the item's or the server's
                let mut armed = arm(&mut a, &data, job, level, s);
                if armed.is_err() {
                    let _ = a.leave();
                    a = fresh(&mut fresh_n);
                    me = a.obj_id;
                    must(a.skip(TPS * 60));
                    armed = arm(&mut a, &data, job, level, s);
                }
                if let Err(why) = armed {
                    log.note(
                        "no weapon",
                        &name,
                        format!("{name} ({}): {why}", job_name(&data, job)),
                    );
                    break;
                }
                must(gm::line(&mut a, &format!("/skilllevel {sid} {lv}")));
                must(gm::line(&mut a, "/heal"));
                let attack = s.evildoing < 0 && s.use_chance != WUI_NOW;
                let target = if attack {
                    match combat::spawn(&mut a, DUMMY, 1, false) {
                        Ok((t, _)) => t[0],
                        Err(f) => panic!("{f}"),
                    }
                } else {
                    me
                };
                // the cast's window: its casting time (unset, -1, is none) and three seconds
                let cast_ms = if add.casting_time == NULL_ID {
                    0
                } else {
                    u64::from(add.casting_time.min(30_000))
                };
                let window = u32::try_from(cast_ms * TPS / 1000 + 45).unwrap_or(90);
                let d0 = must(a.detail());
                // the clean start holds: a leak shows here by name, not later as a refusal or a cost
                if d0
                    .buffs
                    .iter()
                    .any(|b| b.buff >> 16 == u32::from(BUFF_SKILL))
                    || d0.mp != d0.mp_max
                    || d0.fp != d0.fp_max
                {
                    log.note(
                        "unclean start",
                        &name,
                        format!(
                            "{name} lv {lv}: MP {}/{} FP {}/{}, skill buffs {:?}",
                            d0.mp,
                            d0.mp_max,
                            d0.fp,
                            d0.fp_max,
                            d0.buffs
                                .iter()
                                .filter(|b| b.buff >> 16 == u32::from(BUFF_SKILL))
                                .map(|b| (sname(b.buff & 0xFFFF), b.remaining_ms))
                                .collect::<Vec<_>>()
                        ),
                    );
                }
                let mark = a.log.len();
                let r = must(combat::cast(&mut a, sid, target, window));
                let got = outcome(&r);
                // an attack skill that deals damage must hit; one without (a debuff) is cast
                // (by its execution: the attack kinds; `EXT_ANOTHER` and the like only apply parameters)
                let damages = [3_u32, 4, 11, 14, 15, 16, 17, 18].contains(&s.exe_target);
                let ok = if attack && damages {
                    got == "hit" || got == "target dead"
                } else {
                    got == "cast" || got == "hit" || got == "target dead"
                };
                if !ok {
                    log.note(
                        &format!(
                            "not cast ({}) {} {}",
                            if attack { "attack" } else { "self" },
                            if lv == 1 { "lv1" } else { "max" },
                            texts(&r)
                                .split("tid ")
                                .nth(1)
                                .and_then(|t| t.split(' ').next())
                                .map_or_else(|| got.clone(), |t| format!("tid {t}"))
                        ),
                        &name,
                        format!(
                            "{name} lv {lv} ({}): {got}, texts {}; MP {}/{} FP {}/{} (nReqMp {} nReqFp {},                              after {:?}); seen {:?}",
                            job_name(&data, job),
                            texts(&r),
                            d0.mp,
                            d0.mp_max,
                            d0.fp,
                            d0.fp_max,
                            add.req_mp,
                            add.req_fp,
                            a.detail().ok().map(|d| (d.mp, d.mp_max, d.fp, d.fp_max)),
                            a.log[mark..]
                                .iter()
                                .filter(|e| e.obj_id == me || e.obj_id == target || e.obj_id == 0)
                                .map(|e| ours_actor::msg_name(&e.msg))
                                .collect::<BTreeSet<_>>()
                        ),
                    );
                    continue;
                }
                casts += 1;
                let _ = a.wait_ticks(5);
                let d1 = must(a.detail());
                let d1_tick = a.now();
                // the cast's tick, and the points right after it: the first MP / FP message of the window (standing
                // regeneration adds points back a few seconds later, so the detail after the window cannot tell)
                let cast_tick = a.log[mark..]
                    .iter()
                    .find(|e| {
                        (e.obj_id == me || e.obj_id == 0) && matches!(e.msg, Msg::UseSkillNtf(_))
                    })
                    .map_or(a.now(), |e| e.tick);
                // the points after paying: the lowest MP / FP message of the window (the cast starts at full points,
                // so regeneration only raises them; a skill with a casting time pays at its end, not at the notice)
                let first = |dst: u32| {
                    a.log[mark..]
                        .iter()
                        .filter_map(|e| match &e.msg {
                            Msg::SetPointParam(p)
                                if (e.obj_id == me || e.obj_id == 0) && p.dst == dst as i32 =>
                            {
                                Some(i64::from(p.value))
                            }
                            _ => None,
                        })
                        .min()
                };
                // cost
                // a melee skill (KT_SKILL) pays MP and FP once in DoUseSkill; a magic skill (KT_MAGIC) pays in
                // OnMagicSkill once per shot: `nReqMp / nSkillCount` and the full FP each time
                let shots = if s.skill_type == KT_MAGIC {
                    add.skill_count.max(1)
                } else {
                    1
                };
                let (want_mp, want_fp) = if s.skill_type == KT_MAGIC && shots > 1 {
                    (
                        if add.req_mp > 0 {
                            add.req_mp / shots * shots
                        } else {
                            add.req_mp
                        },
                        if add.req_fp > 0 {
                            add.req_fp * shots
                        } else {
                            add.req_fp
                        },
                    )
                } else {
                    (add.req_mp, add.req_fp)
                };
                for (label, req, p0, dst) in [
                    ("MP", want_mp, d0.mp, DST_MP),
                    ("FP", want_fp, d0.fp, DST_FP),
                ] {
                    if req > 0 && req != 9_999_999 {
                        let p1 = first(dst).unwrap_or(i64::from(p0));
                        let spent = i64::from(p0) - p1;
                        if spent != i64::from(req) {
                            log.note(
                                &format!(
                                    "cost {label} {}",
                                    if spent == 0 { "none" } else { "wrong" }
                                ),
                                &name,
                                format!(
                                    "{name} lv {lv}: {label} {p0} -> {p1} ({spent}), retail {req}"
                                ),
                            );
                        } else {
                            costs += 1;
                        }
                    }
                }
                // the cooldown refuses a recast
                if add.cooldown > 0 && add.cooldown != NULL_ID {
                    must(gm::line(&mut a, "/heal"));
                    let target = if attack {
                        combat::spawn(&mut a, DUMMY, 1, false)
                            .map(|(t, _)| t[0])
                            .unwrap_or(target)
                    } else {
                        me
                    };
                    let r = must(combat::cast(&mut a, sid, target, 20));
                    if outcome(&r) == "refused"
                        && texts(&r).contains(&format!("tid {TID_GAME_SKILLWAITTIME} "))
                    {
                        cooldowns += 1;
                        release_due = Some(add.cooldown);
                    } else if (a.now() - cast_tick) * 1000 / TPS < u64::from(add.cooldown) {
                        // the recast came before the cooldown ran out (the real time since the cast, not a guess)
                        log.note(
                            "cooldown",
                            &name,
                            format!(
                                "{name} lv {lv}: recast {} (texts {}), retail waits {} ms",
                                outcome(&r),
                                texts(&r),
                                add.cooldown
                            ),
                        );
                    }
                }
                // a lasting self buff, its time, and its end
                if !attack && (add.skill_time as i32) > 0 && s.evildoing >= 0 {
                    let key = (1 << 16) | sid;
                    let stat = |d: u32| match d {
                        DST_STA => f64::from(d1.sta),
                        DST_DEX => f64::from(d1.dex),
                        DST_INT => f64::from(d1.int),
                        _ => 0.0,
                    };
                    let refer = |t: u32, st: u32, v: u32| {
                        if t != RT_TIME {
                            return 0_i64;
                        }
                        let x = stat(st) as f32;
                        ((v as f32 / 10.0) * x + lv as f32 * (x / 50.0)) as i64
                    };
                    let want = i64::from(add.skill_time)
                        + refer(s.refer_target1, s.refer_stat1, s.refer_value1)
                        + refer(s.refer_target2, s.refer_stat2, s.refer_value2);
                    // the time the buff had run when `d1` read it (not now: the cooldown recast came since)
                    let ran_now = i64::try_from((d1_tick - cast_tick) * 1000 / TPS).unwrap_or(0);
                    match d1.buffs.iter().find(|b| b.buff == key) {
                        // a buff shorter than the cast's window is over by the check
                        None if want - ran_now < 1_000 => {}
                        None => log.note(
                            "no buff",
                            &name,
                            format!(
                                "{name} lv {lv}: no buff after the cast (dwSkillTime {})",
                                add.skill_time
                            ),
                        ),
                        Some(b) => {
                            buffs += 1;
                            // the buff has run since the cast: allow that, and no more than half a second over
                            let ran = ran_now;
                            let left = i64::from(b.remaining_ms);
                            if left > want + 500 || left < want - ran - 1_500 {
                                log.note(
                                    "buff time",
                                    &name,
                                    format!(
                                        "{name} lv {lv}: {} ms, retail {want} ms",
                                        b.remaining_ms
                                    ),
                                );
                            }
                            // its end, by the buff as it stands now, not as `d1` saw it: a cooldown shorter than
                            // the time since the cast let the recast above cast again and refresh it (Blessing lv
                            // 5, 500 ms: `d1` said 0 ms left, the refreshed buff was still on at the check, #8).
                            // A second past its time, then a whole buff pass
                            let left = must(a.detail())
                                .buffs
                                .iter()
                                .find(|b| b.buff == key)
                                .map_or(0, |b| b.remaining_ms);
                            must(a.skip(u64::from(left) * TPS / 1000 + TPS));
                            must(a.wait_ticks(BUFF_PASS as u32));
                            if must(a.detail()).buffs.iter().any(|b| b.buff == key) {
                                log.note(
                                    "buff stays",
                                    &name,
                                    format!("{name} lv {lv}: still on after its time"),
                                );
                            }
                        }
                    }
                }
                // the cooldown is released too: a full cooldown after the refusal, the recast is not refused for
                // waiting (tier-1 review, 2026-12-17: a cooldown that never ended passed). At the max level only and
                // last, so the recast (its buff, its arrows, its new cooldown) cannot disturb another check; its own
                // cooldown is skipped after it
                if let Some(cd) = release_due.take().filter(|_| li == 1) {
                    must(a.skip(u64::from(cd) * TPS / 1000 + TPS));
                    must(gm::line(&mut a, "/heal"));
                    let target = if attack {
                        combat::spawn(&mut a, DUMMY, 1, false)
                            .map(|(t, _)| t[0])
                            .unwrap_or(target)
                    } else {
                        me
                    };
                    let r = must(combat::cast(&mut a, sid, target, 20));
                    if texts(&r).contains(&format!("tid {TID_GAME_SKILLWAITTIME} ")) {
                        log.note(
                            "cooldown kept",
                            &name,
                            format!(
                                "{name} lv {lv}: still refused a second after its {cd} ms cooldown"
                            ),
                        );
                    } else {
                        released += 1;
                    }
                    must(a.skip(u64::from(cd) * TPS / 1000 + TPS));
                }
            }
            // back to its maximum: a later skill may need it as a prerequisite (`dwReSkill1/2`)
            let _ = gm::line(
                &mut a,
                &format!("/skilllevel {sid} {}", s.expert_max.max(1)),
            );
            // bare-handed: refused with the weapon text
            if s.link_kind != NULL_ID {
                must(a.skip(TPS * 1200));
                must(a.wait_ticks(BUFF_PASS as u32));
                must(gm::line(&mut a, "/InvenClear"));
                must(gm::line(&mut a, "/heal"));
                let attack = s.evildoing < 0 && s.use_chance != WUI_NOW;
                let target = if attack {
                    combat::spawn(&mut a, DUMMY, 1, false)
                        .map(|(t, _)| t[0])
                        .unwrap_or(me)
                } else {
                    me
                };
                let r = must(combat::cast(&mut a, sid, target, 20));
                if outcome(&r) == "refused"
                    && texts(&r).contains(&format!("tid {TID_GAME_WRONGITEM} "))
                {
                    weapons += 1;
                } else {
                    log.note(
                        "bare hands",
                        &name,
                        format!(
                            "{name}: bare-handed {} (texts {}), retail TID_GAME_WRONGITEM",
                            outcome(&r),
                            texts(&r)
                        ),
                    );
                }
            }
        }
        rows.push(json!({"job": job_name(&data, job), "setup": line, "skills": skills.iter().map(|s| sname(*s)).collect::<Vec<_>>()}));
        let _ = a.leave();
    }
    let summary = json!({
        "casts": casts, "costs": costs, "cooldowns": cooldowns, "cooldowns_released": released, "buffs": buffs, "weapon_refusals": weapons,
        "findings": log.found.iter().map(|f| &f.2).collect::<Vec<_>>(),
        "wall_ms": t0.elapsed().as_millis(),
        "jobs": rows,
    });
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/skill-report");
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        format!("{dir}/sweep.json"),
        serde_json::to_string_pretty(&summary).unwrap(),
    )
    .unwrap();
    eprintln!(
        "{casts} casts ({costs} costs, {cooldowns} cooldowns, {buffs} buffs, {weapons} bare-handed refusals); {} findings in {} ms",
        log.found.len(),
        t0.elapsed().as_millis()
    );
    for (_, _, v) in SORTED {
        assert!(
            ["retail:", "harness:", "open:", "fixed:"]
                .iter()
                .any(|p| v.starts_with(p)),
            "verdict: {v}"
        );
    }
    let unsorted: Vec<&str> = log
        .found
        .iter()
        .filter(|(k, n, _)| !SORTED.iter().any(|(sk, sn, _)| sk == k && sn == n))
        .map(|f| f.2.as_str())
        .collect();
    let stale: Vec<String> = SORTED
        .iter()
        .filter(|_| only.is_none())
        .filter(|(sk, sn, _)| !log.found.iter().any(|(k, n, _)| k == sk && n == sn))
        .map(|(k, n, _)| format!("{k} {n}"))
        .collect();
    assert!(stale.is_empty(), "sorted but no longer found: {stale:?}");
    // coverage pinned (tier-1 review, 2026-12-17): the skills come from the slots the server grants, so a skill it
    // stopped granting, or a check that stopped running, would stay green without these
    // floors, not exact, and what still moves (2026-12-18, 6 runs after #8): Psychic Wall at its max level hits the
    // standing dummy for one of the three Psykeeper jobs in some runs (1526 / 1527 casts, its sorted `retail:` row),
    // and a buff shorter than the cast's window is still listed at the read after the cast or already gone, by where
    // the buff pass falls (448-450 buffs); a broken check drops far more than 3
    if only.is_none() {
        let got = [casts, costs, cooldowns, buffs, weapons, released];
        let pins = [PINS.0, PINS.1, PINS.2, PINS.3, PINS.4, PINS.5];
        assert!(
            got.iter().zip(pins).all(|(g, p)| *g + PIN_SLACK >= p),
            "coverage fell (casts, costs, cooldowns, buffs, bare-handed refusals, cooldowns released): {got:?}, pinned \
             {pins:?} (slack {PIN_SLACK}); explain it, then re-pin"
        );
    }
    assert!(
        unsorted.is_empty(),
        "{} unsorted findings:\n{}",
        unsorted.len(),
        unsorted.join("\n")
    );
}
