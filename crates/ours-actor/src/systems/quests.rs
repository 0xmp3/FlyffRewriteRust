//! Quests from their own data (`QuestProp`): [`run`] plays one quest through like a player, as far as the data
//! says what it needs, and answers a verdict (`notes\harness-quests-plan.md`, phase 2).
//!
//! The quest's own path stays real: the giver's and the ender's dialogs (`npc::quest`), the server's begin and end
//! conditions, the kill counting (real swings, `combat::hunt`), the rewards. Test tools only replace what is not
//! under test, and the verdict lists each one (`stand_ins`): the level and job set by `/lv`, earlier quests ended by
//! `/eq`, items by `/ci` (begin items, end items, quest drops: a real drop is not proven yet), travel by teleport.
//!
//! Verdicts: `pass` (no stand-in beyond setup and travel), `pass-with-gm` (items given), `fail` (a reason and the
//! step), `skipped` (a condition the runner does not do yet: party, guild, pet, disguise, skills, dialogs ...).

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::systems::{combat, gm, npc, travel};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_data::quest::QuestProp;
use serde_json::{Value, json};
use std::time::Instant;

/// `QS_END`: a finished quest.
pub const QS_END: u32 = 14;
/// A job tier the runner can set up with `/lv`, in the order it prefers them, with the highest level the tier
/// reaches and the `/lv` legend argument: Vagrant 15, first job 60, second job 120, master 120, hero 129.
const TIERS: [(u32, u32, &str); 5] = [
    (flyff_common::defs::job::JTYPE_BASE, 15, ""),
    (flyff_common::defs::job::JTYPE_EXPERT, 60, ""),
    (flyff_common::defs::job::JTYPE_PRO, 120, ""),
    (flyff_common::defs::job::JTYPE_MASTER, 120, " 1"),
    (flyff_common::defs::job::JTYPE_HERO, 129, " 2"),
];

/// The verdict of one quest run, as JSON.
#[derive(Default)]
struct Run {
    stand_ins: Vec<String>,
    steps: Vec<String>,
    gm_items: bool,
}

/// What the runner does not do yet: a reason to skip, or `None` (no game time: the batches leave these out).
pub fn unsupported(p: &QuestProp) -> Option<&'static str> {
    if p.begin_cond_party != 0 || p.end_cond_party != 0 {
        return Some("party condition");
    }
    if p.begin_cond_guild != 0 || p.end_cond_guild != 0 {
        return Some("guild condition");
    }
    if p.begin_cond_pet_level >= 0
        || p.end_cond_pet_level >= 0
        || p.begin_cond_pet_exp != 0
        || p.end_cond_pet_exp != 0
    {
        return Some("pet condition");
    }
    if p.begin_cond_disguise_mover_index > 0
        || p.end_cond_disguise_mover_index > 0
        || p.begin_set_disguise_mover_index > 0
    {
        return Some("disguise");
    }
    if p.begin_cond_skill_idx != 0 || p.end_cond_skill_idx != 0 {
        return Some("skill condition");
    }
    // the tutorial chain needs a tutorial state a fresh actor does not have (QUEST_TUTORIAL01: 16)
    if p.begin_cond_tutorial_state > 0 {
        return Some("tutorial state condition");
    }
    if p.end_cond_dialog.is_some() {
        return Some("dialog condition");
    }
    if p.end_cond_gold != 0 {
        return Some("gold condition");
    }
    if p.end_cond_exp_percent_min != 0 || p.end_cond_exp_percent_max != 0 {
        return Some("EXP condition");
    }
    if !p.end_cond_one_item.is_empty() {
        return Some("one-of-these-items condition");
    }
    if p.end_character.is_empty() {
        return Some("no end character (a multi-giver quest the dialogs never complete)");
    }
    None
}

/// The NPC keys that give quest `q` (`quest_src`, lower-cased keys), in key order.
pub fn givers(a: &Actor<'_>, q: u32) -> Vec<String> {
    a.host()
        .data()
        .quests
        .quest_src
        .iter()
        .filter(|(_, qs)| qs.contains(&q))
        .map(|(k, _)| k.clone())
        .collect()
}

/// NPC `key` stands somewhere in the world (the server's own search; one tick). Event NPCs (Valentine, Christmas
/// ...) are defined but placed only while their event runs.
pub fn placed(a: &mut Actor<'_>, key: &str) -> Result<bool, Failure> {
    Ok(a.find(key)?
        .iter()
        .any(|h| h.kind == flyff_game::admin::map::EntityKind::Npc))
}

/// Why quest `q` cannot be played now, before any game time is spent on it: what the runner does not do yet
/// ([`unsupported`]), no giver at all, no giver placed, the ender not placed. `None`: it can start. The answer
/// names the first reason.
pub fn preflight(a: &mut Actor<'_>, q: u32) -> Result<Option<String>, Failure> {
    let data = a.host().data();
    let Some(p) = data.quests.quests.get(q) else {
        return Ok(Some("not in the data".to_owned()));
    };
    if let Some(why) = unsupported(p) {
        return Ok(Some(why.to_owned()));
    }
    let gs = givers(a, q);
    if gs.is_empty() {
        return Ok(Some("no NPC gives it".to_owned()));
    }
    let mut any = false;
    for g in &gs {
        if placed(a, g)? {
            any = true;
            break;
        }
    }
    if !any {
        return Ok(Some("giver not placed (an event NPC?)".to_owned()));
    }
    if !placed(a, &p.end_character.to_ascii_lowercase())? {
        return Ok(Some("ender not placed (an event NPC?)".to_owned()));
    }
    Ok(None)
}

/// The quest's state on the server now (`None`: not in the book).
fn state(a: &mut Actor<'_>, q: u32) -> Result<Option<u32>, Failure> {
    Ok(a.detail()?
        .quests
        .iter()
        .find(|x| x.quest == q)
        .map(|x| x.state))
}

/// The `/lv` line the runner sets up for `p`: the lowest allowed level, and of the allowed jobs (any job when the
/// quest names none) the first of the lowest tier that reaches that level (a Vagrant stops at 15, a first job at 60:
/// `/lv vagrant 20` or `/lv mercenary 85` leave the quest's level condition unmet). `None` when no allowed job
/// reaches it.
fn setup_line(a: &Actor<'_>, p: &QuestProp) -> Option<String> {
    let level = u32::from(p.begin_cond_level_min.max(1));
    let data = a.host().data();
    let allowed: Vec<usize> = if p.begin_cond_job.is_empty() {
        (0..data.jobs.info.len()).collect()
    } else {
        p.begin_cond_job
            .iter()
            .filter_map(|j| usize::try_from(*j).ok())
            .collect()
    };
    for (tier, cap, legend) in TIERS {
        if cap < level {
            continue;
        }
        let pick = allowed.iter().find_map(|j| {
            data.jobs
                .info
                .get(*j)
                .and_then(Option::as_ref)
                .filter(|info| info.job_type == tier)
                .map(|info| info.name.clone())
        });
        if let Some(name) = pick {
            return Some(format!("/lv {name} {level}{legend}"));
        }
    }
    None
}

/// A define's name for id `id` with `prefix` (`MI_`, `II_`, `QUEST_`), or the number.
fn define_of(a: &Actor<'_>, prefix: &str, id: u32) -> String {
    i32::try_from(id)
        .ok()
        .and_then(|v| {
            a.host()
                .data()
                .defines
                .name_of(prefix, v)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| id.to_string())
}

/// Plays quest `q` on actor `a` (a fresh actor is best: its level, job and book are set up here) and answers the
/// verdict. Never a `Failure`: a broken step is a `fail` verdict that says which step and why.
pub fn run(a: &mut Actor<'_>, q: u32) -> Value {
    let t0 = Instant::now();
    let tick0 = a.now();
    let mut r = Run::default();
    let res = run_inner(a, q, &mut r);
    let data = a.host().data();
    let title = data
        .quests
        .quests
        .get(q)
        .map(|p| p.title.clone())
        .unwrap_or_default();
    let (verdict, reason) = match res {
        Ok(None) if r.gm_items => ("pass-with-gm", None),
        Ok(None) => ("pass", None),
        Ok(Some(skip)) => ("skipped", Some(skip)),
        Err(f) => ("fail", Some(f.to_string())),
    };
    let mut v = json!({
        "quest": q,
        "define": define_of(a, "QUEST_", q),
        "title": title,
        "verdict": verdict,
        "stand_ins": r.stand_ins,
        "steps": r.steps,
        "ticks": a.now().saturating_sub(tick0),
        "ms": t0.elapsed().as_millis(),
    });
    if let Some(why) = reason {
        v["reason"] = json!(why);
    }
    v
}

/// The run's steps; `Ok(Some(reason))` = skipped, `Err` = failed.
fn run_inner(a: &mut Actor<'_>, q: u32, r: &mut Run) -> Result<Option<String>, Failure> {
    let data = a.host().data();
    let Some(p) = data.quests.quests.get(q).cloned() else {
        return Ok(Some(format!("no quest {q} in the data")));
    };
    if let Some(why) = unsupported(&p) {
        return Ok(Some(why.to_owned()));
    }
    let givers = givers(a, q);
    if givers.is_empty() {
        return Err(a.failure("quest.run", "no NPC gives it (quest_src)".to_owned()));
    }

    // setup: level and job, earlier quests, items the begin needs
    let Some(lv) = setup_line(a, &p) else {
        return Err(a.failure(
            "quest.run",
            format!(
                "no allowed job reaches level {} ({:?})",
                p.begin_cond_level_min, p.begin_cond_job
            ),
        ));
    };
    gm::line(a, &lv)?;
    r.stand_ins.push(lv);
    // one-hit kills: the kills still count on the server; the fight is not under test
    gm::line(a, "/ok")?;
    // earlier quests by the condition's type (upstream `quest/predicates.rs` B1, retail's): 0 active or completed,
    // 1 completed (and not active), 2 active and NOT completed (a scenario's sub-quests need their head running)
    let must_end = p.begin_cond_previous_quest_type == 1;
    for prev in p.begin_cond_previous_quest.iter().filter(|x| **x != 0) {
        let prev = u32::from(*prev);
        gm::line(a, &format!("/bq {prev}"))?;
        if must_end {
            gm::line(a, &format!("/eq {prev}"))?;
        }
        let st = state(a, prev)?;
        let ok = if must_end {
            st == Some(QS_END)
        } else {
            st.is_some_and(|s| s != QS_END)
        };
        if !ok {
            return Err(a.failure(
                "quest.run",
                format!(
                    "earlier quest {prev} not {} by GM (state {st:?})",
                    if must_end { "ended" } else { "begun" }
                ),
            ));
        }
        r.stand_ins.push(format!(
            "earlier quest {prev} {} by GM",
            if must_end { "ended" } else { "begun" }
        ));
    }
    for it in p
        .begin_cond_item
        .iter()
        .filter(|i| i.item != 0 && i.num > 0)
    {
        let item = define_of(a, "II_", it.item);
        gm::line(a, &format!("/ci {item} {}", it.num))?;
        r.stand_ins
            .push(format!("begin item {item} x{} by /ci", it.num));
        r.gm_items = true;
    }

    // the giver: the first placed one
    let mut begun = false;
    let mut last_err = None;
    for key in &givers {
        let npc = match travel::to_npc(a, key) {
            Ok(rep) => travel::npc_of(&rep),
            Err(f) => {
                last_err = Some(f);
                continue;
            }
        };
        r.steps.push(format!("giver {key}"));
        let rep = npc::quest(a, npc, q, |s| s.is_some())?;
        r.steps.push(format!("begun: {}", rep.settled.data["path"]));
        begun = true;
        break;
    }
    if !begun {
        return Err(
            last_err.unwrap_or_else(|| a.failure("quest.run", "no giver reached".to_owned()))
        );
    }

    // the end conditions the runner does
    for k in p
        .end_cond_kill_npc
        .iter()
        .filter(|k| k.mover != 0 && k.num > 0)
    {
        let mover = define_of(a, "MI_", k.mover);
        let n = u32::try_from(k.num).unwrap_or(0);
        let rep = combat::hunt(a, &mover, n)?;
        r.steps
            .push(format!("killed {n} {mover} in {} ticks", rep.settled.ticks));
    }
    for it in p.end_cond_item.iter().filter(|i| i.item != 0 && i.num > 0) {
        let item = define_of(a, "II_", it.item);
        let dropped = p.quest_items.iter().any(|d| d.item == it.item);
        gm::line(a, &format!("/ci {item} {}", it.num))?;
        r.stand_ins.push(format!(
            "end item {item} x{} by /ci{}",
            it.num,
            if dropped {
                " (a quest drop: no real drop proven)"
            } else {
                ""
            }
        ));
        r.gm_items = true;
    }
    if let Some(patrol) = &p.end_cond_patrol {
        let [l, t, rgt, b] = patrol.rect;
        let (x, z) = ((l + rgt) / 2, (t + b) / 2);
        gm::line(a, &format!("/teleport {} {x} {z}", patrol.world))?;
        a.wait_ticks(5)?;
        r.stand_ins
            .push(format!("patrol zone by teleport ({x}, {z})"));
    }

    // the ender
    let ender = p.end_character.to_ascii_lowercase();
    let npc = travel::npc_of(&travel::to_npc(a, &ender)?);
    r.steps.push(format!("ender {ender}"));
    let repeat = p.repeat;
    let rep = npc::quest(a, npc, q, |s| s == Some(QS_END) || (repeat && s.is_none()))?;
    r.steps.push(format!("ended: {}", rep.settled.data["path"]));
    Ok(None)
}

fn verb_run(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let q = args::u32(a, v, "quest.run", "quest")?;
    let start = a.now();
    let out = run(a, q);
    let verdict = out["verdict"].as_str().unwrap_or("?").to_owned();
    Ok(Report::new(
        "quest.run",
        Settled::new(Outcome::Done(verdict), 0, start).with(out),
        crate::diff::Diff::default(),
    ))
}

/// Registers `quest.run`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "quest.run",
        help: "play a quest through from its data on this actor (level and job set up, real dialogs at the giver \
               and the ender, real kills, items by GM): a verdict pass / pass-with-gm / fail / skipped with the \
               stand-ins used. Best on a fresh actor: it changes level, job, quests and the bag",
        args: const { &[Arg::req("quest", Kind::Num, "the quest id")] },
        run: verb_run,
    });
}
