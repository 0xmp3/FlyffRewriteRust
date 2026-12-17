//! Melee fights: swing at a target until it dies, settling on each swing's own result (our `Damage`, or the
//! target's `MoverDeath`), never on a fixed wait.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// `OBJMSG_ATK1`.
pub const ATK1: u32 = 29;
/// Most ticks one swing may take to land.
const SWING_TICKS: u32 = 60;
/// Most swings at one target.
const MAX_SWINGS: u32 = 40;
/// Most ticks GM-spawned monsters may take to show.
const SPAWN_TICKS: u32 = 60;
/// Most ticks a cast may take (casting time included).
const CAST_TICKS: u32 = 90;

fn dead(a: &Actor<'_>, target: u32, from: usize) -> bool {
    a.log[from..]
        .iter()
        .any(|e| e.obj_id == target && matches!(e.msg, Msg::MoverDeath(_)))
}

/// Swings at `target` until it dies (inside one verb frame); fails if it outlives [`MAX_SWINGS`]. `mark`: the
/// verb's start in the log, so a death seen before this call (or one that arrives after a swing settled on our
/// `Damage`) counts.
fn swing_until_dead(a: &mut Actor<'_>, target: u32, mark: usize) -> Result<(u32, u32), Failure> {
    let (mut swings, mut ticks) = (0, 0);
    while !dead(a, target, mark) {
        if swings == MAX_SWINGS {
            return Err(a.failure(
                "combat.kill",
                format!("#{target} alive after {MAX_SWINGS} swings"),
            ));
        }
        let me = a.obj_id;
        let before = a.log.len();
        a.send(pb::client_envelope::Msg::MeleeAttackReq(
            pb::MeleeAttackReq {
                atk_msg: ATK1,
                target,
                param2: 0,
                param3: 0,
            },
        ))?;
        swings += 1;
        let s = a.settle(before, SWING_TICKS, None, |_, ev| {
            ev.iter()
                .any(|e| match &e.msg {
                    Msg::Damage(d) => d.attacker == me && e.obj_id == target,
                    Msg::MoverDeath(_) => e.obj_id == target,
                    _ => false,
                })
                .then(|| "hit".to_owned())
        })?;
        ticks += s.ticks;
        if s.outcome == Outcome::Timeout && !dead(a, target, mark) {
            return Err(a.failure(
                "combat.kill",
                format!("swing {swings} at #{target} never landed"),
            ));
        }
    }
    Ok((swings, ticks))
}

/// Kills `target` with melee swings.
pub fn kill(a: &mut Actor<'_>, target: u32) -> Result<Report, Failure> {
    a.run("combat.kill", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let (swings, ticks) = swing_until_dead(a, target, mark)?;
        Ok(
            Settled::new(Outcome::Done("target dead".to_owned()), ticks, start)
                .with(json!({"target": target, "swings": swings})),
        )
    })
}

/// Spawns `count` monsters `mover` (a define: `MI_AIBATT1`; `aggressive` 0/1) at the actor's feet with `/cn` and
/// returns their object ids and the ticks it took: only objects that were not in view before, each once (a
/// monster of the same kind walking into view, or one leaving and coming back, is not ours twice). Setup, not a
/// verb frame: call it inside one or before one.
pub fn spawn(
    a: &mut Actor<'_>,
    mover: &str,
    count: u32,
    aggressive: bool,
) -> Result<(Vec<u32>, u32), Failure> {
    let prop = a.define(mover)?;
    let mark = a.log.len();
    let before = a.in_view.clone();
    // by the loaded data's id, never by the name: `/cn` parses names its own way (B97: a mixed-case define such as
    // `MI_Toadrin01` once spawned nothing)
    a.gm(&format!("/cn {prop} {count} {}", u8::from(aggressive)))?;
    let want = usize::try_from(count).unwrap_or(usize::MAX);
    let spawned = |ev: &[crate::Event]| -> Vec<u32> {
        let mut ids: Vec<u32> = Vec::new();
        for e in ev {
            if let Msg::SpawnNpc(s) = &e.msg
                && s.obj.as_ref().is_some_and(|o| o.index == prop)
                && !before.contains(&e.obj_id)
                && !ids.contains(&e.obj_id)
            {
                ids.push(e.obj_id);
            }
        }
        ids
    };
    let s = a.settle(mark, SPAWN_TICKS, None, |_, ev| {
        (spawned(ev).len() >= want).then(|| "spawned".to_owned())
    })?;
    if !s.done() {
        return Err(a.failure("combat.spawn", format!("{count} {mover} never showed")));
    }
    let mut ids = spawned(&a.log[mark..]);
    ids.truncate(want);
    Ok((ids, s.ticks))
}

/// Spawns `count` monsters `mover` at the actor's feet ([`spawn`]) and kills them all.
pub fn hunt(a: &mut Actor<'_>, mover: &str, count: u32) -> Result<Report, Failure> {
    let mover = mover.to_owned();
    a.run("combat.hunt", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let (targets, mut ticks) = spawn(a, &mover, count, false)?;
        for &t in &targets {
            ticks += swing_until_dead(a, t, mark)?.1;
        }
        Ok(
            Settled::new(Outcome::Done("all dead".to_owned()), ticks, start)
                .with(json!({"killed": targets})),
        )
    })
}

/// The 45 job-skill slots as the client was last told them (`JobChanged`, else `SpawnSelf`): skill ids by slot
/// (`u32::MAX` = empty). The server's character detail drops empty slots, so its order is not the slot order.
pub fn skill_slots(a: &Actor<'_>) -> Vec<u32> {
    a.ext_ref::<SkillSlots>()
        .map(|s| s.0.clone())
        .unwrap_or_default()
}

/// The module's state: the skill slots last told (folded as events arrive: the log is a ring).
#[derive(Default)]
struct SkillSlots(Vec<u32>);

/// Folds one arriving event into the skill slots (`systems::observe`).
pub(crate) fn observe(a: &mut Actor<'_>, e: &crate::Event) {
    let slots = match &e.msg {
        // self-only messages carry obj_id 0
        Msg::JobChanged(j) if e.obj_id == a.obj_id || e.obj_id == 0 => &j.skills,
        Msg::SpawnSelf(s) => match s.self_.as_ref() {
            Some(p) => &p.job_skills,
            None => return,
        },
        _ => return,
    };
    a.ext::<SkillSlots>().0 = slots.iter().map(|s| s.skill_id).collect();
}

/// Casts skill `skill` (a define: `SI_MER_ONE_SPLMASH`) at `target`; settles on our `Damage` to it or its death.
/// A refusal (`ClearUseSkill`: no such skill, level 0, no MP/FP, out of range ...) is a failure.
pub fn use_skill(a: &mut Actor<'_>, skill: &str, target: u32) -> Result<Report, Failure> {
    let id = a.define(skill)?;
    let slots = skill_slots(a);
    let Some(slot) = slots.iter().position(|&s| s == id) else {
        return Err(a.failure(
            "combat.skill",
            format!("{skill} ({id}) is not in the job skills {slots:?}"),
        ));
    };
    let skill = skill.to_owned();
    a.run("combat.skill", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::UseSkillReq(pb::UseSkillReq {
            r#type: 0,
            slot: u32::try_from(slot).unwrap_or(u32::MAX),
            target,
            use_type: 0,
            control: false,
        }))?;
        let s = a.settle(mark, CAST_TICKS, None, |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                // self-only: obj_id 0
                Msg::ClearUseSkill(_) if e.obj_id == me || e.obj_id == 0 => {
                    Some("refused".to_owned())
                }
                Msg::Damage(d) if d.attacker == me && e.obj_id == target => Some("hit".to_owned()),
                Msg::MoverDeath(_) if e.obj_id == target => Some("target dead".to_owned()),
                _ => None,
            })
        })?;
        match &s.outcome {
            Outcome::Done(w) if w != "refused" => {}
            o => return Err(a.failure("combat.skill", format!("{skill} at #{target}: {o:?}"))),
        }
        let cast = a.log[mark..]
            .iter()
            .any(|e| (e.obj_id == me || e.obj_id == 0) && matches!(e.msg, Msg::UseSkillNtf(_)));
        Ok(Settled::new(s.outcome, s.ticks, start)
            .with(json!({"skill": skill, "slot": slot, "target": target, "cast_seen": cast})))
    })
}

/// Casts job skill `skill` (an id) at `target` and reports what came back, a refusal included (no failure for it):
/// the outcome is `"refused"` (`ClearUseSkill`; the report's `texts` say why), `"hit"` (our `Damage` to the
/// target), `"target dead"`, or `"cast"` (our `UseSkillNtf` with nothing else within `settle_ticks`: a buff or a
/// self skill). For sweeps that expect refusals; [`use_skill`] is the plain verb.
pub fn cast(
    a: &mut Actor<'_>,
    skill: u32,
    target: u32,
    settle_ticks: u32,
) -> Result<Report, Failure> {
    let slots = skill_slots(a);
    let Some(slot) = slots.iter().position(|&s| s == skill) else {
        return Err(a.failure(
            "combat.cast",
            format!("skill {skill} is not in the job skills {slots:?}"),
        ));
    };
    a.run("combat.cast", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::UseSkillReq(pb::UseSkillReq {
            r#type: 0,
            slot: u32::try_from(slot).unwrap_or(u32::MAX),
            target,
            use_type: 0,
            control: false,
        }))?;
        let s = a.settle(mark, settle_ticks, None, |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::ClearUseSkill(_) if e.obj_id == me || e.obj_id == 0 => {
                    Some("refused".to_owned())
                }
                Msg::Damage(d) if d.attacker == me && e.obj_id == target && target != me => {
                    Some("hit".to_owned())
                }
                Msg::MoverDeath(_) if e.obj_id == target && target != me => {
                    Some("target dead".to_owned())
                }
                _ => None,
            })
        })?;
        let cast = a.log[mark..]
            .iter()
            .any(|e| (e.obj_id == me || e.obj_id == 0) && matches!(e.msg, Msg::UseSkillNtf(_)));
        let outcome = match s.outcome {
            Outcome::Timeout if cast => Outcome::Done("cast".to_owned()),
            o => o,
        };
        Ok(Settled::new(outcome, s.ticks, start).with(json!({
            "skill": skill,
            "slot": slot,
            "target": target,
            "cast_seen": cast,
            "texts": a.texts_since(mark),
        })))
    })
}

/// Dies (GM `/kill <own name>`: the player hits itself) and settles on our `MoverDeath`.
pub fn die(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let name = a.name.clone();
    a.run("combat.die", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.gm(&format!("/kill {name}"))?;
        let s = a.settle(mark, 30, None, |_, ev| {
            ev.iter()
                .any(|e| e.obj_id == me && matches!(e.msg, Msg::MoverDeath(_)))
                .then(|| "dead".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure("combat.die", "no MoverDeath for the actor".to_owned()));
        }
        Ok(Settled::new(s.outcome, s.ticks, start))
    })
}

/// Revives at the lodestar (`RevivalToLodestarReq`) and settles on `RevivalToLodestarNtf` for the actor.
pub fn revive_lodestar(a: &mut Actor<'_>) -> Result<Report, Failure> {
    a.run("combat.revive", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::RevivalToLodestarReq(
            pb::RevivalToLodestarReq {},
        ))?;
        let s = a.settle(mark, 60, None, |_, ev| {
            ev.iter()
                .any(|e| e.obj_id == me && matches!(e.msg, Msg::RevivalToLodestarNtf(_)))
                .then(|| "revived".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure(
                "combat.revive",
                "no RevivalToLodestarNtf (alive already?)".to_owned(),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start))
    })
}

/// Revives in place with a Resurrection scroll (`RevivalReq`, retail `OnRevival`) and settles on `RevivalNtf` for
/// the actor. Without a scroll the server answers nothing: a failure.
pub fn revive_scroll(a: &mut Actor<'_>) -> Result<Report, Failure> {
    a.run("combat.revive_scroll", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::RevivalReq(pb::RevivalReq {}))?;
        let s = a.settle(mark, 60, None, |_, ev| {
            ev.iter()
                .any(|e| e.obj_id == me && matches!(e.msg, Msg::RevivalNtf(_)))
                .then(|| "revived".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure(
                "combat.revive_scroll",
                "no RevivalNtf (no scroll, or alive?)".to_owned(),
            ));
        }
        // retail sends the notice before the pools and the scroll's removal: a few ticks, then alive
        a.wait_ticks(3)?;
        if a.detail()?.hp == 0 {
            return Err(a.failure(
                "combat.revive_scroll",
                "RevivalNtf came but the actor is still at 0 HP".to_owned(),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start))
    })
}

/// Accepts a resurrection offered by another player's skill: waits for the offer (`ResurrectionMessage`, which
/// may already be in the log since `since`), answers `ResurrectionOk` (retail `OnResurrectionOK`) and settles on
/// the actor's `Resurrection`, then waits a few ticks: retail sends `Resurrection` BEFORE `ApplyParam` and the EXP
/// loss (`OnResurrectionOK`), so the state is read after them.
pub fn accept_resurrection(a: &mut Actor<'_>, since: usize) -> Result<Report, Failure> {
    a.run("combat.accept_resurrection", move |a| {
        let start = a.now();
        let me = a.obj_id;
        // an offer to this actor (self-only: obj_id 0 or ours)
        let offered = move |ev: &[crate::Event]| {
            ev.iter().any(|e| {
                (e.obj_id == 0 || e.obj_id == me) && matches!(e.msg, Msg::ResurrectionMessage(_))
            })
        };
        if since > a.log.len() {
            return Err(a.failure(
                "combat.accept_resurrection",
                format!("log mark {since} past the log ({})", a.log.len()),
            ));
        }
        if !offered(&a.log[since..]) {
            let mark = a.log.len();
            let s = a.settle(mark, 60, None, |_, ev| {
                offered(ev).then(|| "offered".to_owned())
            })?;
            if !s.done() {
                return Err(a.failure(
                    "combat.accept_resurrection",
                    "no ResurrectionMessage (no offer)".to_owned(),
                ));
            }
        }
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::ResurrectionOk(
            pb::ResurrectionOk {},
        ))?;
        let s = a.settle(mark, 60, None, |_, ev| {
            ev.iter()
                .any(|e| e.obj_id == me && matches!(e.msg, Msg::Resurrection(_)))
                .then(|| "resurrected".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure(
                "combat.accept_resurrection",
                "no Resurrection after ResurrectionOk".to_owned(),
            ));
        }
        a.wait_ticks(3)?;
        Ok(Settled::new(s.outcome, s.ticks, start))
    })
}

fn verb_kill(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = args::target(a, v, "combat.kill", "target")?;
    kill(a, t)
}

fn verb_hunt(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let m = args::str(a, v, "combat.hunt", "monster")?.to_owned();
    hunt(a, &m, args::u32_or(v, "count", 1))
}

fn verb_skill(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let s = args::str(a, v, "combat.skill", "skill")?.to_owned();
    let t = args::target(a, v, "combat.skill", "target")?;
    use_skill(a, &s, t)
}

fn verb_die(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    die(a)
}

fn verb_revive(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    revive_lodestar(a)
}

/// Registers `combat.kill`, `combat.hunt`, `combat.skill`, `combat.die` and `combat.revive`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "combat.skill",
        help: "cast a job skill at a target",
        args: const {
            &[
                Arg::req("skill", Kind::Str, "a define (SI_MER_ONE_SPLMASH)"),
                Arg::req(
                    "target",
                    Kind::Target,
                    "object id, or a name / define (the nearest)",
                ),
            ]
        },
        run: verb_skill,
    });
    r.register(Verb {
        name: "combat.die",
        help: "die (GM /kill on the actor itself)",
        args: &[],
        run: verb_die,
    });
    r.register(Verb {
        name: "combat.revive",
        help: "revive at the lodestar after dying",
        args: &[],
        run: verb_revive,
    });
    r.register(Verb {
        name: "combat.kill",
        help: "melee a target until it dies",
        args: const {
            &[Arg::req(
                "target",
                Kind::Target,
                "object id, or a name / define (the nearest)",
            )]
        },
        run: verb_kill,
    });
    r.register(Verb {
        name: "combat.hunt",
        help: "spawn monsters at the actor's feet (GM /cn) and kill them all",
        args: const {
            &[
                Arg::req(
                    "monster",
                    Kind::Str,
                    "a define (MI_AIBATT1): spawned by GM next to the actor",
                ),
                Arg::opt("count", Kind::Num, "how many (default 1)"),
            ]
        },
        run: verb_hunt,
    });
}
