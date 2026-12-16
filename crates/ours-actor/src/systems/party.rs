//! Party: invite, accept, leave (`notes\actor-messages.md` section 3). Ids are **character ids** here.
//!
//! Each verb is one actor's action settled on its own messages. An invite is silent for the leader on success
//! (the member gets `PartyRequest`), so it settles "sent" unless a refusal comes back (`PartyRequestCancel`,
//! `ErrorParty`, a text). Accept and leave settle on `PartyMember`.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// Ticks a request that answers nothing on success waits for a refusal.
const QUIET: u32 = 6;

/// The hard refusals (party messages). Texts end only the invite, whose success is silence.
fn refusal(e: &crate::Event) -> Option<String> {
    match &e.msg {
        Msg::PartyRequestCancel(c) => Some(format!("refused: PartyRequestCancel mode {}", c.mode)),
        Msg::ErrorParty(c) => Some(format!("refused: ErrorParty {c:?}")),
        _ => None,
    }
}

/// [`refusal`] or any text: for the invite, where nothing else is expected.
fn refusal_or_text(e: &crate::Event) -> Option<String> {
    refusal(e).or_else(|| match &e.msg {
        Msg::DefinedText(t) => Some(format!("refused: tid {}", t.tid)),
        _ => None,
    })
}

/// Invites the character `member` (a character id) into the actor's party (a new one when it has none). The
/// leader gets nothing on success, and some refusals are silent too (yourself, a duel): "sent (unconfirmed)" means
/// no refusal came; the member's log (`PartyRequest`) confirms.
pub fn invite(a: &mut Actor<'_>, member: u32) -> Result<Report, Failure> {
    a.run("party.invite", move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::MemberRequest(pb::MemberRequest {
            member_id: member,
            troupe: false,
        }))?;
        let s = a.settle(mark, QUIET, None, |_, ev| {
            ev.iter().find_map(refusal_or_text)
        })?;
        if let Outcome::Done(why) = s.outcome {
            return Err(a.failure("party.invite", format!("character {member}: {why}")));
        }
        Ok(Settled::new(
            Outcome::Done("sent (unconfirmed)".to_owned()),
            s.ticks,
            start,
        )
        .with(json!({"member": member})))
    })
}

/// Accepts the invite of the leader `leader` (a character id); settles on our `PartyMember` with a party.
pub fn accept(a: &mut Actor<'_>, leader: u32) -> Result<Report, Failure> {
    a.run("party.accept", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.character.0;
        a.send(pb::client_envelope::Msg::AddPartyMember(
            pb::AddPartyMember { leader_id: leader },
        ))?;
        let s = a.settle(mark, 20, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::PartyMember(p) if p.changed == me && p.party.is_some() => {
                    Some("joined".to_owned())
                }
                _ => refusal(e),
            })
        })?;
        match &s.outcome {
            Outcome::Done(w) if w == "joined" => {}
            o => {
                return Err(a.failure(
                    "party.accept",
                    format!("leader {leader}: {o:?} (no invitation?)"),
                ));
            }
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"leader": leader})))
    })
}

/// Leaves the party (a party of two dissolves); settles on our `PartyMember` without a party.
pub fn leave(a: &mut Actor<'_>) -> Result<Report, Failure> {
    a.run("party.leave", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.character.0;
        a.send(pb::client_envelope::Msg::RemovePartyMember(
            pb::RemovePartyMember { member_id: me },
        ))?;
        let s = a.settle(mark, 20, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::PartyMember(p) if p.party.is_none() => Some("left".to_owned()),
                _ => refusal(e),
            })
        })?;
        match &s.outcome {
            Outcome::Done(w) if w == "left" => {}
            o => return Err(a.failure("party.leave", format!("{o:?} (in no party?)"))),
        }
        Ok(Settled::new(s.outcome, s.ticks, start))
    })
}

/// The leader (character id) of the last party invite the actor received (`PartyRequest`).
/// Only an invite still OPEN counts: none once a later `PartyMember` changed our party (accepted, joined elsewhere,
/// left), and none older than the invite's life (`gameplay.invite_ttl_s`, 60 s by default: [`INVITE_TTL_TICKS`]).
pub fn last_invite(a: &Actor<'_>) -> Option<u32> {
    let me = a.character.0;
    let oldest = a.now().saturating_sub(INVITE_TTL_TICKS);
    for e in a.log.iter().rev() {
        match &e.msg {
            Msg::PartyMember(p) if p.changed == me => return None,
            Msg::PartyRequest(r) if e.tick >= oldest => return Some(r.leader_id),
            Msg::PartyRequest(_) => return None,
            _ => {}
        }
    }
    None
}

/// An invite's life in ticks (`gameplay.invite_ttl_s` = 60 s by default, 15 ticks a second; party and trade).
pub const INVITE_TTL_TICKS: u64 = 60 * 15;

fn verb_invite(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let m = args::character(a, v, "party.invite", "character")?;
    invite(a, m)
}

fn verb_accept(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let l = if v.get("leader").is_some_and(|x| !x.is_null()) {
        args::character(a, v, "party.accept", "leader")?
    } else {
        last_invite(a).ok_or_else(|| {
            a.failure(
                "party.accept",
                "no party invite received (and no leader given)".to_owned(),
            )
        })?
    };
    accept(a, l)
}

fn verb_leave(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    leave(a)
}

/// Registers `party.invite`, `party.accept`, `party.leave`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "party.invite",
        help: "invite a character into the actor's party",
        args: const {
            &[Arg::req(
                "character",
                Kind::Character,
                "the invited player: character id or name (an actor or a real player)",
            )]
        },
        run: verb_invite,
    });
    r.register(Verb {
        name: "party.accept",
        help: "accept a party invite",
        args: const {
            &[Arg::opt(
                "leader",
                Kind::Character,
                "the inviting leader: character id or name (default: the last invite received)",
            )]
        },
        run: verb_accept,
    });
    r.register(Verb {
        name: "party.leave",
        help: "leave the party",
        args: &[],
        run: verb_leave,
    });
}
