//! Stat points: `ModifyStatus` spends points on STR/STA/DEX/INT in one request (`flyff-game/src/stats/points.rs`
//! `modify_status`: applied = `SetState` to self, refused = `DefinedText`); `IncStatLevel` raises one stat by one
//! (`SetStatLevel` to the players around; a refusal is silent).

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// `IncStatLevel.stat_id` values.
pub const STR: i32 = 100;
/// STA.
pub const STA: i32 = 101;
/// DEX.
pub const DEX: i32 = 102;
/// INT.
pub const INT: i32 = 103;

/// Spends stat points: `[str, sta, dex, int]` added at once. A refusal (more than the points left, a negative
/// value) is a failure with the server's text id.
pub fn spend(a: &mut Actor<'_>, add: [i32; 4]) -> Result<Report, Failure> {
    a.run("stats.spend", move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::ModifyStatus(pb::ModifyStatus {
            str: add[0],
            sta: add[1],
            dex: add[2],
            int: add[3],
        }))?;
        let s = a.settle(mark, 20, None, |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::SetState(_) => Some("applied".to_owned()),
                Msg::DefinedText(t) => Some(format!("refused: tid {}", t.tid)),
                _ => None,
            })
        })?;
        match &s.outcome {
            Outcome::Done(w) if w == "applied" => {}
            o => return Err(a.failure("stats.spend", format!("{add:?}: {o:?}"))),
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"add": add})))
    })
}

/// Raises one stat (`STR` .. `INT`) by one point; settles on its `SetStatLevel`, else fails (refusals are
/// silent: no points left, a bad id).
pub fn raise(a: &mut Actor<'_>, stat: i32) -> Result<Report, Failure> {
    a.run("stats.raise", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::IncStatLevel(pb::IncStatLevel {
            stat_id: stat,
        }))?;
        let s = a.settle(mark, 10, None, |_, ev| {
            ev.iter()
                .any(|e| {
                    (e.obj_id == me || e.obj_id == 0)
                        && matches!(&e.msg, Msg::SetStatLevel(l) if l.stat_id == stat)
                })
                .then(|| "raised".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure(
                "stats.raise",
                format!("stat {stat}: no SetStatLevel (refused)"),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"stat": stat})))
    })
}

fn verb_spend(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let n = |k: &str| {
        v.get(k)
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(0)
    };
    spend(a, [n("str"), n("sta"), n("dex"), n("int")])
}

fn verb_raise(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let stat = match args::str(a, v, "stats.raise", "stat")?
        .to_ascii_lowercase()
        .as_str()
    {
        "str" => STR,
        "sta" => STA,
        "dex" => DEX,
        "int" => INT,
        other => {
            return Err(a.failure(
                "stats.raise",
                format!("stat {other}: one of str, sta, dex, int"),
            ));
        }
    };
    raise(a, stat)
}

/// Registers `stats.spend` and `stats.raise`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "stats.spend",
        help: "spend stat points on several stats at once",
        args: "str, sta, dex, int: points to add (default 0)",
        run: verb_spend,
    });
    r.register(Verb {
        name: "stats.raise",
        help: "raise one stat by one point",
        args: "stat: str | sta | dex | int",
        run: verb_raise,
    });
}
