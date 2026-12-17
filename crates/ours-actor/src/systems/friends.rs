//! Messenger friends and honor titles: a friend request and its acceptance, the friends and their presence folded
//! as they arrive ([`view`]), and the honor counters / selected title ([`honor`], [`select_title`]). Ids are
//! **character ids**.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// The actor's messenger and honor state as its client knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FriendsView {
    /// Friends added (`AddFriendNtf`), by character id.
    pub friends: Vec<u32>,
    /// Friend requests received (`AddFriendRequestNtf`), last first.
    pub requests: Vec<u32>,
    /// Friends last told online (`AddFriendJoin`) / offline (`AddFriendLogout`): `(id, online)`.
    pub presence: Vec<(u32, bool)>,
    /// The honor counters (`HonorListAck`), by title id.
    pub honor: Vec<i32>,
    /// Selected titles seen (`HonorChangeAck`): `(object, title)`.
    pub titles: Vec<(u32, i32)>,
}

/// The folded [`FriendsView`].
pub fn view(a: &Actor<'_>) -> FriendsView {
    a.ext_ref::<FriendsView>().cloned().unwrap_or_default()
}

fn set_presence(v: &mut FriendsView, id: u32, online: bool) {
    v.presence.retain(|(f, _)| *f != id);
    v.presence.push((id, online));
}

/// Folds one arriving event (`systems::observe`).
pub(crate) fn observe(a: &mut Actor<'_>, e: &crate::Event) {
    let me = a.obj_id;
    let own = e.obj_id == 0 || e.obj_id == me;
    match &e.msg {
        Msg::AddFriendNtf(n) if own => {
            let v = a.ext::<FriendsView>();
            if !v.friends.contains(&n.id_player) {
                v.friends.push(n.id_player);
            }
        }
        Msg::AddFriendRequestNtf(n) if own => {
            a.ext::<FriendsView>().requests.insert(0, n.requester)
        }
        // `state` is not read: an unblock also sends a join (review of item 30)
        Msg::AddFriendJoin(n) if own => set_presence(a.ext::<FriendsView>(), n.id_friend, true),
        Msg::AddFriendLogout(n) if own => set_presence(a.ext::<FriendsView>(), n.id_friend, false),
        Msg::HonorListAck(h) if own => a.ext::<FriendsView>().honor = h.counters.clone(),
        // the selected title is broadcast with the chooser's object id
        Msg::HonorChangeAck(h) => a.ext::<FriendsView>().titles.push((e.obj_id, h.id)),
        _ => {}
    }
}

/// Asks the online character `target` to be a friend; the request is silent for the asker on success.
/// Retail also drops some requests silently (an offline target, a duel, already friends): "sent (unconfirmed)"
/// means no refusal came; the target's `requests` confirm.
pub fn request(a: &mut Actor<'_>, target: u32) -> Result<Report, Failure> {
    a.run("friends.request", move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::AddFriendRequestReq(
            pb::AddFriendRequestReq { target },
        ))?;
        let s = a.settle(mark, 6, None, |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::AddFriendError(x) => Some(format!("refused: AddFriendError {x:?}")),
                Msg::BlockNtf(x) => Some(format!("refused: BlockNtf {x:?}")),
                _ => None,
            })
        })?;
        if let Outcome::Done(why) = s.outcome {
            return Err(a.failure("friends.request", format!("character {target}: {why}")));
        }
        Ok(Settled::new(
            Outcome::Done("sent (unconfirmed)".to_owned()),
            s.ticks,
            start,
        )
        .with(json!({"target": target})))
    })
}

/// Accepts the friend request of the character `requester`; settles on our `AddFriendNtf` for it.
pub fn accept(a: &mut Actor<'_>, requester: u32) -> Result<Report, Failure> {
    a.run("friends.accept", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::AddFriendReq(pb::AddFriendReq {
            requester,
        }))?;
        let s = a.settle(mark, 30, None, |_, ev| {
            ev.iter()
                .any(|e| {
                    (e.obj_id == 0 || e.obj_id == me)
                        && matches!(&e.msg, Msg::AddFriendNtf(n) if n.id_player == requester)
                })
                .then(|| "friends".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure("friends.accept", format!("no AddFriendNtf for {requester}")));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"requester": requester})))
    })
}

/// Selects honor title `id` (`-1` = none); settles on the actor's own `HonorChangeAck` with that id. A refused
/// selection is silent (retail): a `Failure` "ignored" (a stalled server reads the same: prove the path works with
/// an accepted selection).
pub fn select_title(a: &mut Actor<'_>, id: i32) -> Result<Report, Failure> {
    a.run("friends.select_title", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::HonorChangeReq(
            pb::HonorChangeReq { id },
        ))?;
        let s = a.settle(mark, 12, None, |_, ev| {
            ev.iter()
                .any(|e| e.obj_id == me && matches!(&e.msg, Msg::HonorChangeAck(h) if h.id == id))
                .then(|| format!("title {id}"))
        })?;
        if !s.done() {
            return Err(a.failure("friends.select_title", format!("title {id}: ignored")));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"title": id})))
    })
}

fn verb_request(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = args::character(a, v, "friends.request", "character")?;
    request(a, t)
}

fn verb_accept(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let r = args::character(a, v, "friends.accept", "requester")?;
    accept(a, r)
}

/// Registers `friends.request` and `friends.accept`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "friends.request",
        help: "ask an online character to be a friend",
        args: const {
            &[Arg::req(
                "character",
                Kind::Character,
                "the character, by id or name",
            )]
        },
        run: verb_request,
    });
    r.register(Verb {
        name: "friends.accept",
        help: "accept a character's friend request",
        args: const {
            &[Arg::req(
                "requester",
                Kind::Character,
                "the asker, by id or name",
            )]
        },
        run: verb_accept,
    });
}
