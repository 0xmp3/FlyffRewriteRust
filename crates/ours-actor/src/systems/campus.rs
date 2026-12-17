//! Campus (master and pupil, `__CAMPUS`, v15): invite, accept, and the actor's campus and campus points folded as
//! they arrive ([`view`]). Ids are **character ids**.
//!
//! An invite is silent for the inviter on success (the target gets `CampusInviteNtf`): it settles "sent" unless a
//! refusal text comes back (`TID_GAME_TS_*`). Accept settles on the actor's `CampusUpdate`.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// Ticks an invite waits for a refusal.
const QUIET: u32 = 6;

/// The actor's campus as its client knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CampusView {
    /// The campus id, 0 = none.
    pub id: u32,
    /// The master's character id.
    pub master: u32,
    /// The members' character ids (the master included).
    pub members: Vec<u32>,
    /// The actor's own campus points (`CampusUpdatePoint`).
    pub points: i32,
    /// The inviters seen (`CampusInviteNtf`), last first.
    pub invites: Vec<u32>,
}

/// The folded [`CampusView`].
pub fn view(a: &Actor<'_>) -> CampusView {
    a.ext_ref::<CampusView>().cloned().unwrap_or_default()
}

/// Folds one arriving event (`systems::observe`).
pub(crate) fn observe(a: &mut Actor<'_>, e: &crate::Event) {
    let me = a.obj_id;
    if !(e.obj_id == 0 || e.obj_id == me) {
        return;
    }
    match &e.msg {
        Msg::CampusUpdate(u) => {
            if let Some(c) = &u.campus {
                let v = a.ext::<CampusView>();
                v.id = c.id_campus;
                v.master = c.id_master;
                v.members = c.members.iter().map(|m| m.id_player).collect();
            }
        }
        Msg::CampusRemove(_) => {
            let v = a.ext::<CampusView>();
            v.id = 0;
            v.master = 0;
            v.members.clear();
        }
        Msg::CampusUpdatePoint(p) => a.ext::<CampusView>().points = p.point,
        Msg::CampusInviteNtf(n) => a.ext::<CampusView>().invites.insert(0, n.requester),
        _ => {}
    }
}

/// Invites the character `target` to a campus with the actor (master or pupil, by their levels).
pub fn invite(a: &mut Actor<'_>, target: u32) -> Result<Report, Failure> {
    a.run("campus.invite", move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::CampusInviteReq(
            pb::CampusInviteReq { target },
        ))?;
        let s = a.settle(mark, QUIET, None, |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::DefinedText(t) => Some(format!("refused: tid {}", t.tid)),
                _ => None,
            })
        })?;
        if let Outcome::Done(why) = s.outcome {
            return Err(a.failure("campus.invite", format!("character {target}: {why}")));
        }
        Ok(Settled::new(
            Outcome::Done("sent (unconfirmed)".to_owned()),
            s.ticks,
            start,
        )
        .with(json!({"target": target})))
    })
}

/// Accepts the campus invite of the character `requester`; settles on the actor's `CampusUpdate`.
pub fn accept(a: &mut Actor<'_>, requester: u32) -> Result<Report, Failure> {
    a.run("campus.accept", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::CampusAccept(pb::CampusAccept {
            requester,
        }))?;
        let s = a.settle(mark, 30, None, |_, ev| {
            ev.iter()
                .any(|e| (e.obj_id == 0 || e.obj_id == me) && matches!(e.msg, Msg::CampusUpdate(_)))
                .then(|| "in a campus".to_owned())
        })?;
        if !s.done() {
            let texts = a.texts_since(mark);
            return Err(a.failure(
                "campus.accept",
                format!("no CampusUpdate ({:?}); texts {texts:?}", s.outcome),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"requester": requester})))
    })
}

fn verb_invite(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = args::character(a, v, "campus.invite", "character")?;
    invite(a, t)
}

fn verb_accept(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let r = args::character(a, v, "campus.accept", "requester")?;
    accept(a, r)
}

/// Registers `campus.invite` and `campus.accept`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "campus.invite",
        help: "invite a character to a campus (master or pupil by level)",
        args: const {
            &[Arg::req(
                "character",
                Kind::Character,
                "the character, by id or name",
            )]
        },
        run: verb_invite,
    });
    r.register(Verb {
        name: "campus.accept",
        help: "accept the campus invite of a character",
        args: const {
            &[Arg::req(
                "requester",
                Kind::Character,
                "the inviter, by id or name",
            )]
        },
        run: verb_accept,
    });
}
