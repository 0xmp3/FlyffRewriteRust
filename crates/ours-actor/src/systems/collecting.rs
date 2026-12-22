//! Collecting (test plan item 30, issue #104): start and stop collecting with the worn collector, and its battery.
//! Retail `CDPSrvr::OnQueryStartCollecting` / `OnQueryStopCollecting` (`WORLDSERVER/DPSrvr.cpp`),
//! `CUser::StartCollecting` / `ProcessCollecting` (`WORLDSERVER/User.cpp`); upstream `flyff-game/src/item/collect`.
//!
//! What a pass does arrives as messages: `UpdateItem{UI_HP}` of the collector (the battery), `CreateItem` and
//! `RestartCollecting` (an item). The passes go on by themselves until [`stop`]: tick the actor and read its log.

use crate::actor::Actor;
use crate::report::{Failure, Report, Settled};
use crate::verbs::{Registry, Verb};
use flyff_game::admin::{AdminQuery, AdminQueryResult, ContainerLoc};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// Ticks an answer may take (the server answers in the tick that handles the request).
const ANSWER: u32 = 8;

/// The battery of the worn collector (`m_nHitPoint`), from the server's own state.
pub fn battery(a: &mut Actor<'_>) -> Result<i32, Failure> {
    let ids = [
        a.define("II_GEN_TOO_COL_NORMAL")?,
        a.define("II_GEN_TOO_COL_EVENT")?,
    ];
    let q = AdminQuery::Containers {
        character: a.character,
        container: ContainerLoc::Equipment,
    };
    match a.query(q)? {
        AdminQueryResult::Container(c) => c
            .items
            .iter()
            .find(|i| ids.contains(&i.item_id))
            .map(|i| i.hit_point)
            .ok_or_else(|| a.failure("collecting.battery", "no collector worn".to_owned())),
        other => Err(a.failure("collecting.battery", format!("{other:?}"))),
    }
}

/// Sends `msg` and settles on the actor's own `done` message; otherwise a [`Failure`] with the texts that came (none:
/// the request was ignored).
fn request(
    a: &mut Actor<'_>,
    verb: &'static str,
    msg: Out,
    done: fn(&Msg) -> bool,
) -> Result<Report, Failure> {
    a.run(verb, move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(msg)?;
        let s = a.settle(mark, ANSWER, None, |_, ev| {
            ev.iter()
                .any(|e| e.obj_id == me && done(&e.msg))
                .then(|| verb.to_owned())
        })?;
        if !s.done() {
            let texts = a.texts_since(mark);
            let why = if texts.is_empty() {
                "ignored (no text)".to_owned()
            } else {
                format!("refused: texts {texts:?}")
            };
            return Err(a.failure(verb, why));
        }
        Ok(Settled::new(s.outcome, s.ticks, start))
    })
}

/// `QueryStartCollecting`: settles on the actor's own `StartCollecting`. Outside a collecting region the server
/// answers `TID_GAME_COLLECTING_REGION`; without a worn collector nothing.
pub fn start(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::QueryStartCollecting(pb::QueryStartCollecting {});
    request(a, "collecting.start", m, |m| {
        matches!(m, Msg::StartCollecting(_))
    })
}

/// `QueryStopCollecting`: settles on the actor's own `StopCollecting`.
pub fn stop(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::QueryStopCollecting(pb::QueryStopCollecting {});
    request(a, "collecting.stop", m, |m| {
        matches!(m, Msg::StopCollecting(_))
    })
}

/// Adds the battery to a verb's report (`null` without a collector).
fn with_battery(a: &mut Actor<'_>, mut r: Report) -> Report {
    r.settled.data = json!({"battery": battery(a).ok()});
    r
}

fn verb_start(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    let r = start(a)?;
    Ok(with_battery(a, r))
}

fn verb_stop(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    let r = stop(a)?;
    Ok(with_battery(a, r))
}

/// Registers `collecting.start` and `collecting.stop`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "collecting.start",
        help: "start collecting with the worn collector (inside a collecting area)",
        args: &[],
        run: verb_start,
    });
    r.register(Verb {
        name: "collecting.stop",
        help: "stop collecting",
        args: &[],
        run: verb_stop,
    });
}
