//! Party: invite, accept, leave (`notes\actor-messages.md` section 3). Ids are **character ids** here.
//!
//! Each verb is one actor's action settled on its own messages. An invite is silent for the leader on success
//! (the member gets `PartyRequest`), so it settles "sent" unless a refusal comes back (`PartyRequestCancel`,
//! `ErrorParty`, a text). Accept and leave settle on `PartyMember`.
//!
//! The party's own state (kind, level, EXP, points, share modes, running skill modes) is folded as it arrives
//! ([`view`]). The leader's settings ([`item_mode`], [`exp_mode`], [`change_troup`], [`skill`]) settle on the
//! members' answer; a request the server ignores (not the leader, a normal party's EXP mode, a running mode) is
//! silent, and comes back as a `Failure` "ignored (nothing came back)". [`loot`] walks onto a monster drop and
//! settles when it is gone from the ground, whoever the party's item rule gave it to.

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

/// What the actor was told about its party, folded as the messages arrive (`systems::observe`): `PartyMember`
/// (the whole `PartyInfo`; none = out of a party), `PartyExp`, the mode notices, `PartyChangeTroup`,
/// `SetPartyMode`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyView {
    /// In a party.
    pub in_party: bool,
    /// An advanced party (`m_nKindTroup == 1`).
    pub advanced: bool,
    /// The advanced party's name.
    pub name: String,
    /// The party level.
    pub level: i32,
    /// The party EXP inside the level.
    pub exp: i32,
    /// The party points.
    pub point: i32,
    /// The EXP share mode (0 by level, 1 by contribution).
    pub exp_mode: i32,
    /// The item share mode (0 finder, 1 round robin, 2 leader, 3 random).
    pub item_mode: i32,
    /// Which skill modes run (`PARTY_LINKATTACK_MODE` 0 ... `PARTY_PARSKILL_MODE` 4).
    pub mode_on: [bool; 5],
}

/// The folded [`PartyView`].
pub fn view(a: &Actor<'_>) -> PartyView {
    a.ext_ref::<PartyView>().cloned().unwrap_or_default()
}

/// Folds one arriving event into [`PartyView`] (`systems::observe`). Party messages to self carry obj id 0.
pub(crate) fn observe(a: &mut Actor<'_>, e: &crate::Event) {
    let me = a.obj_id;
    if e.obj_id != 0 && e.obj_id != me {
        return;
    }
    match &e.msg {
        Msg::PartyMember(p) => {
            let v = a.ext::<PartyView>();
            match &p.party {
                Some(i) => {
                    v.in_party = true;
                    v.advanced = i.kind_troupe == 1;
                    v.name = i.name.clone();
                    v.level = i.level;
                    v.exp = i.exp;
                    v.point = i.point;
                    v.exp_mode = i.share_exp_mode;
                    v.item_mode = i.share_item_mode;
                    for (k, t) in i.mode_time.iter().take(5).enumerate() {
                        v.mode_on[k] = *t != 0;
                    }
                }
                None => *v = PartyView::default(),
            }
        }
        Msg::PartyExp(x) => {
            let v = a.ext::<PartyView>();
            v.exp = x.exp;
            v.level = x.level;
            v.point = x.point;
        }
        Msg::PartyChangeExpModeNtf(m) => a.ext::<PartyView>().exp_mode = m.mode,
        Msg::PartyChangeItemModeNtf(m) => a.ext::<PartyView>().item_mode = m.mode,
        Msg::PartyChangeTroup(t) => {
            let v = a.ext::<PartyView>();
            v.advanced = true;
            v.name = t.name.clone();
        }
        Msg::SetPartyMode(m) => {
            let v = a.ext::<PartyView>();
            if let Some(on) = usize::try_from(m.mode)
                .ok()
                .and_then(|k| v.mode_on.get_mut(k))
            {
                *on = m.on;
            }
            if m.on {
                v.point = m.point;
            }
        }
        _ => {}
    }
}

/// Sends `msg` and settles on `ok` (the answer) or a party refusal; nothing within [`QUIET`] ticks (+ a margin)
/// is a `Failure` "ignored".
fn leader_request(
    a: &mut Actor<'_>,
    verb: &'static str,
    msg: pb::client_envelope::Msg,
    ok: impl Fn(&crate::Event) -> Option<String> + 'static,
    data: Value,
) -> Result<Report, Failure> {
    a.run(verb, move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(msg)?;
        let me = a.obj_id;
        let s = a.settle(mark, QUIET * 2, None, |_, ev| {
            ev.iter()
                .filter(|e| {
                    // Sphere Circle carries the leader's TARGET in its header (retail's `AddHdr( m_idSetTarget, .. )`)
                    e.obj_id == 0
                        || e.obj_id == me
                        || matches!(e.msg, Msg::PartySkillSphereCircle(_))
                })
                .find_map(|e| ok(e).or_else(|| refusal(e)))
        })?;
        match &s.outcome {
            Outcome::Done(w) if !w.starts_with("refused") => {}
            Outcome::Done(w) => return Err(a.failure(verb, w.clone())),
            o => {
                return Err(a.failure(verb, format!("ignored (nothing came back: {o:?})")));
            }
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(data))
    })
}

/// The leader sets the item share mode (`PartyChangeItemModeReq`); settles on `PartyChangeItemModeNtf`.
pub fn item_mode(a: &mut Actor<'_>, mode: i32) -> Result<Report, Failure> {
    leader_request(
        a,
        "party.item_mode",
        pb::client_envelope::Msg::PartyChangeItemModeReq(pb::PartyChangeItemModeReq { mode }),
        move |e| match &e.msg {
            Msg::PartyChangeItemModeNtf(m) if m.mode == mode => Some(format!("item mode {mode}")),
            _ => None,
        },
        json!({"mode": mode}),
    )
}

/// The leader sets the EXP share mode (`PartyChangeExpModeReq`); settles on `PartyChangeExpModeNtf`.
pub fn exp_mode(a: &mut Actor<'_>, mode: i32) -> Result<Report, Failure> {
    leader_request(
        a,
        "party.exp_mode",
        pb::client_envelope::Msg::PartyChangeExpModeReq(pb::PartyChangeExpModeReq { mode }),
        move |e| match &e.msg {
            Msg::PartyChangeExpModeNtf(m) if m.mode == mode => Some(format!("exp mode {mode}")),
            _ => None,
        },
        json!({"mode": mode}),
    )
}

/// The leader makes the party an advanced one named `name` (`ChangeTroup`); settles on `PartyChangeTroup`.
pub fn change_troup(a: &mut Actor<'_>, name: &str) -> Result<Report, Failure> {
    leader_request(
        a,
        "party.change_troup",
        pb::client_envelope::Msg::ChangeTroup(pb::ChangeTroup {
            name: name.to_owned(),
        }),
        |e| match &e.msg {
            Msg::PartyChangeTroup(t) => Some(format!("advanced: {}", t.name)),
            _ => None,
        },
        json!({"name": name}),
    )
}

/// The leader uses party skill `skill` (`ST_CALL` 1 ... `ST_GIFTBOX` 8, `PartySkillUse`); settles on what the
/// skill sends the members: a mode switched on (`SetPartyMode`), or the instant skills' messages.
pub fn skill(a: &mut Actor<'_>, skill: i32) -> Result<Report, Failure> {
    leader_request(
        a,
        "party.skill",
        pb::client_envelope::Msg::PartySkillUse(pb::PartySkillUse { skill }),
        // only the answer of THIS skill (review of item 12): `ST_CALL` 1, `ST_BLITZ` 2, `ST_RETREAT` 3,
        // `ST_SPHERECIRCLE` 4 are instant; `ST_LINKATTACK` 5 .. `ST_GIFTBOX` 8 switch on `PARTY_LINKATTACK_MODE` 0
        // .. `PARTY_GIFTBOX_MODE` 3
        move |e| match (&e.msg, skill) {
            (Msg::SetPartyMode(m), 5..=8) if m.on && m.mode == skill - 5 => {
                Some(format!("mode {} on", m.mode))
            }
            (Msg::PartySkillCall(_), 1) => Some("call".to_owned()),
            (Msg::PartySkillBlitz(_), 2) => Some("blitz".to_owned()),
            (Msg::PartySkillRetreat(_), 3) => Some("retreat".to_owned()),
            (Msg::PartySkillSphereCircle(_), 4) => Some("sphere circle".to_owned()),
            _ => None,
        },
        json!({"skill": skill}),
    )
}

/// Walks onto the ground item `ground` (a monster's drop) and settles when it has left the ground: the party's
/// item share rule decides who got it (the picker's own `CreateItem` is no proof here). A pickup that leaves the
/// item lying (no room, no right to it) is a `Failure` with the texts that came.
pub fn loot(a: &mut Actor<'_>, ground: u32) -> Result<Report, Failure> {
    // a wrong or already gone id would read as "gone" at once (review of item 12)
    if !a.in_view.contains(&ground) {
        return Err(a.failure("party.loot", format!("#{ground} is not in view")));
    }
    let at = super::movement::position(a)?;
    a.run("party.loot", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let frame = (a.now() + 1) * 4;
        a.send(pb::client_envelope::Msg::SetDestObjReq(pb::SetDestObjReq {
            target_obj_id: ground,
            range: 0.0,
            start: Some(pb::ClientStamp {
                client_frame: u32::try_from(frame).unwrap_or(u32::MAX),
                pos: Some(pb::Vec3 {
                    x: at[0],
                    y: at[1],
                    z: at[2],
                }),
                angle: 0.0,
                state: super::movement::OBJSTA_STAND,
                state_flags: 0,
            }),
        }))?;
        // no idle rule: the walker gets nothing while it walks
        // the item's own `DelObj`, not only "not in view" (a `Replace` clears the view)
        let s = a.settle(mark, 90, None, |_, ev| {
            ev.iter()
                .any(|e| e.obj_id == ground && matches!(e.msg, Msg::DelObj(_)))
                .then(|| "gone from the ground".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure(
                "party.loot",
                format!(
                    "#{ground} still lying ({:?}); texts {:?}",
                    s.outcome,
                    a.texts_since(mark)
                ),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"ground": ground})))
    })
}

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

fn num(a: &Actor<'_>, v: &Value, verb: &str, key: &str) -> Result<i32, Failure> {
    let n = args::u32(a, v, verb, key)?;
    i32::try_from(n).map_err(|_| a.failure(verb, format!("{key} {n} is too large")))
}

fn verb_item_mode(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let m = num(a, v, "party.item_mode", "mode")?;
    item_mode(a, m)
}

fn verb_exp_mode(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let m = num(a, v, "party.exp_mode", "mode")?;
    exp_mode(a, m)
}

fn verb_change_troup(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let n = args::str(a, v, "party.change_troup", "name")?.to_owned();
    change_troup(a, &n)
}

fn verb_skill(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let s = num(a, v, "party.skill", "skill")?;
    skill(a, s)
}

fn verb_loot(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let g = args::u32(a, v, "party.loot", "ground")?;
    loot(a, g)
}

/// Registers `party.invite`, `party.accept`, `party.leave`, `party.item_mode`, `party.exp_mode`,
/// `party.change_troup`, `party.skill`, `party.loot`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "party.item_mode",
        help: "the leader sets the item share mode (0 finder, 1 round robin, 2 leader, 3 random)",
        args: const {
            &[Arg::req(
                "mode",
                Kind::Num,
                "0 finder, 1 round robin, 2 leader, 3 random",
            )]
        },
        run: verb_item_mode,
    });
    r.register(Verb {
        name: "party.exp_mode",
        help: "the leader of an advanced party sets the EXP share mode (0 by level, 1 by contribution)",
        args: const { &[Arg::req("mode", Kind::Num, "0 by level, 1 by contribution")] },
        run: verb_exp_mode,
    });
    r.register(Verb {
        name: "party.change_troup",
        help: "the leader makes the party (level 10 or more) an advanced party with a name",
        args: const { &[Arg::req("name", Kind::Str, "the party name")] },
        run: verb_change_troup,
    });
    r.register(Verb {
        name: "party.skill",
        help: "the leader of an advanced party uses a party skill (1 Call ... 8 Gift Box)",
        args: const {
            &[Arg::req(
                "skill",
                Kind::Num,
                "1 Call, 2 Blitz, 3 Retreat, 4 Sphere Circle, 5 Link Attack, 6 Fortune Circle, 7 Stretching, 8 Gift Box",
            )]
        },
        run: verb_skill,
    });
    r.register(Verb {
        name: "party.loot",
        help: "walk onto a monster's drop; the party's item share mode decides who gets it",
        args: const { &[Arg::req("ground", Kind::Num, "the ground item's object id")] },
        run: verb_loot,
    });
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
