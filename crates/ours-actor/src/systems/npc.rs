//! NPC dialogs the way a player clicks them: `ScriptDlg` with a key (`""` = `#init`), settle on the answer
//! (`DialogOps`), and quest talks that follow the offered keys (`QUEST_BEGIN_YES`, `QUEST_END_COMPLETE` ...).

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::dialog_op::Op;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// Upstream's dialog throttle (`gameplay.npc_script_throttle_ms`, 400 ms, VR-061; shared with the quest
/// requests) in ticks of 1/15 s, rounded up: a request sooner than this after the previous one is dropped
/// silently, so the module waits it out (a rule, counted in ticks; not a sleep).
pub const THROTTLE_TICKS: u64 = 7;

/// Most answers one quest talk picks.
const MAX_ANSWERS: usize = 8;

/// Most ticks an NPC may take to answer.
const ANSWER_TICKS: u32 = 30;

/// The module's own state on the actor.
#[derive(Default)]
struct NpcState {
    last_request: Option<u64>,
}

/// The ops of the last answer, from a [`talk`] report.
pub fn ops_of(a: &Actor<'_>, r: &Report) -> Vec<pb::DialogOp> {
    let from = r
        .settled
        .data
        .get("from")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(a.log.len());
    a.log[from.min(a.log.len())..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DialogOps(d) => Some(d.ops.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// A short readable form of dialog ops (for reports and failures).
pub fn ops_json(ops: &[pb::DialogOp]) -> Value {
    ops.iter()
        .filter_map(|op| match &op.op {
            Some(Op::Say(t)) => Some(json!({"say": t.text.chars().take(80).collect::<String>()})),
            Some(Op::AddAnswer(k)) => {
                Some(json!({"answer": k.key, "word": k.word, "quest": k.quest_id}))
            }
            Some(Op::NewQuest(k)) => Some(json!({"new_quest": k.key, "quest": k.quest_id})),
            Some(Op::CurrQuest(k)) => Some(json!({"curr_quest": k.key, "quest": k.quest_id})),
            Some(Op::AddKey(k)) => Some(json!({"key": k.key, "word": k.word, "quest": k.quest_id})),
            Some(Op::Exit(_)) => Some(json!("exit")),
            _ => None,
        })
        .collect()
}

/// Sends one dialog request to `npc` (`key` `""` = `#init`) and settles on the answer. A request the NPC does not
/// answer settles `Idle` / `Timeout` (no failure: "no answer" is a result too).
pub fn talk(
    a: &mut Actor<'_>,
    npc: u32,
    key: &str,
    param: u32,
    quest: u32,
) -> Result<Report, Failure> {
    let key = key.to_owned();
    a.run("npc.talk", move |a| {
        // the throttle: wait out the previous request
        if let Some(last) = a.ext::<NpcState>().last_request {
            while a.now() < last + THROTTLE_TICKS {
                a.tick()?;
            }
        }
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::ScriptDlg(pb::ScriptDlg {
            npc_obj_id: npc,
            key: key.clone(),
            param: i32::try_from(param).unwrap_or(i32::MAX),
            quest_id: i32::try_from(quest).unwrap_or(i32::MAX),
        }))?;
        a.ext::<NpcState>().last_request = Some(a.now());
        let s = a.settle(mark, ANSWER_TICKS, None, |_, ev| {
            ev.iter()
                .any(|e| matches!(e.msg, Msg::DialogOps(_)))
                .then(|| "dialog".to_owned())
        })?;
        Ok(Settled::new(s.outcome, s.ticks, start)
            .with(json!({"from": mark, "npc": npc, "key": key})))
    })
}

/// Talks to `npc` about quest `q` like a player: `#init`, then the quest's own buttons (answers first, then its
/// entries in the quest lists, then keys), never a `_NO` / `_FAIL`, until `done(state)` holds for the quest's
/// state or nothing about `q` is offered. Returns the last report; its data holds the path taken.
pub fn quest(
    a: &mut Actor<'_>,
    npc: u32,
    q: u32,
    done: impl Fn(Option<u32>) -> bool,
) -> Result<Report, Failure> {
    let mut path: Vec<Value> = Vec::new();
    let mut r = talk(a, npc, "", 0, 0)?;
    // `..=`: the state after the last answer is read too
    for answers in 0..=MAX_ANSWERS {
        let state = a
            .detail()?
            .quests
            .iter()
            .find(|x| x.quest == q)
            .map(|x| x.state);
        if done(state) {
            r.settled.outcome = Outcome::Done("quest".to_owned());
            r.settled.data = json!({"npc": npc, "quest": q, "state": state, "path": path});
            return Ok(r);
        }
        if answers == MAX_ANSWERS {
            break;
        }
        if !r.settled.done() {
            let key = r.settled.data["key"].as_str().unwrap_or("").to_owned();
            return Err(a.failure(
                "npc.quest",
                format!(
                    "quest {q}: no answer to {key:?} in {} ticks ({:?}); path {path:?}",
                    r.settled.ticks, r.settled.outcome
                ),
            ));
        }
        let ops = ops_of(a, &r);
        let pick = ops
            .iter()
            .filter_map(|op| match &op.op {
                Some(Op::AddAnswer(k)) => Some((0, k)),
                Some(Op::NewQuest(k)) | Some(Op::CurrQuest(k)) => Some((1, k)),
                Some(Op::AddKey(k)) => Some((2, k)),
                _ => None,
            })
            .filter(|(_, k)| {
                k.quest_id == q && !k.key.ends_with("_NO") && !k.key.ends_with("_FAIL")
            })
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, k)| k.clone());
        let Some(k) = pick else {
            return Err(a.failure(
                "npc.quest",
                format!(
                    "quest {q}: nothing more offered; path {path:?}; last answer {}",
                    ops_json(&ops)
                ),
            ));
        };
        path.push(json!(k.key));
        r = talk(a, npc, &k.key, k.param, q)?;
    }
    Err(a.failure(
        "npc.quest",
        format!("quest {q}: not done after {MAX_ANSWERS} answers; path {path:?}"),
    ))
}

fn verb_talk(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let npc = args::target(a, v, "npc.talk", "npc")?;
    let key = v
        .get("key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let mut r = talk(
        a,
        npc,
        &key,
        args::u32_or(v, "param", 0),
        args::u32_or(v, "quest", 0),
    )?;
    let ops = ops_of(a, &r);
    r.settled.data["ops"] = ops_json(&ops);
    Ok(r)
}

fn verb_quest(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let npc = args::target(a, v, "npc.quest", "npc")?;
    let q = args::u32(a, v, "npc.quest", "quest")?;
    let until = args::u32_or(v, "until_state", u32::MAX);
    quest(a, npc, q, |s| match until {
        u32::MAX => s.is_some(),
        n => s == Some(n),
    })
}

/// Registers `npc.talk` and `npc.quest`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "npc.talk",
        help: "send one dialog request to an NPC and return its answer (ops)",
        args: const {
            &[
                Arg::req(
                    "npc",
                    Kind::Target,
                    "object id, or its character.inc key / name (the nearest)",
                ),
                Arg::opt("key", Kind::Str, "dialog key (empty = #init)"),
                Arg::opt("param", Kind::Num, "the answer's param"),
                Arg::opt("quest", Kind::Num, "the answer's quest id"),
            ]
        },
        run: verb_talk,
    });
    r.register(Verb {
        name: "npc.quest",
        help: "talk a quest through with an NPC like a player (accept, or complete with until_state 14)",
        args: const { &[
            Arg::req("npc", Kind::Target, "object id, or its character.inc key / name (the nearest)"),
            Arg::req("quest", Kind::Num, "quest id"),
            Arg::opt("until_state", Kind::Num, "the state to reach (default: any = accepted)"),
        ] },
        run: verb_quest,
    });
}
