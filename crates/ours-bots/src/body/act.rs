//! The bot's [`Action`]s as client messages, each with a time limit (#160).
//!
//! The server walks a player to a point or an object by itself, so nothing is simulated here. But it believes the
//! client about where it stands: every movement request carries a start position, and the server puts the player there.
//! So a request is sent only with a position the server itself gave a tick ago ([`super::view::Fix`]), or a few when the bot's
//! thread is late; without one it waits for the next tick. A guess would move the bot, through walls too.
//!
//! The server also believes the client that a melee target is in reach. The body checks that with the rule the web
//! client uses, so a bot cannot hit from afar (its rule for hand weapons, on flat ground: no yo-yos).

use super::view::{Eyes, FRAMES_PER_TICK, Note, flat, stop_distance};
use crate::types::{Action, End, Ended, Stats};
use flyff_common::defs::itemkind::IK1_GOLD;
use flyff_common::defs::text::{
    TID_GAME_LACKSPACE, TID_GAME_PRIORITYITEMPER, TID_GAME_PRIORITYITEMTRO, TID_GAME_PRIORITYMOB,
};
use flyff_common::math::Vec3;
use flyff_common::rt::{ReplyRx, reply::ReplyError, reply_pair};
use flyff_common::{ObjId, SessionId};
use flyff_data::GameData;
use flyff_game::GameInput;
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput, ClientMsg, OwnerVia};
use flyff_proto::pb;
use flyff_sim::num::get_degree;
use flyff_sim::types::{ANILOOP_LOOP, MTI_STAND, OBJMSG_ATK1, OBJSTA_STAND};
use std::net::{IpAddr, Ipv4Addr};

/// Ticks a movement may take before its first metre and for each metre (a player runs a metre in 2.5 ticks), and what a
/// follow gets on top because its target may move on.
const MOVE_TICKS: u64 = 60;
const TICKS_A_METRE: f32 = 4.0;
const FOLLOW_TICKS: u64 = 90;
/// Ticks a swing may take to land. A swing asked for during another one is queued behind it.
const SWING_TICKS: u64 = 60;
/// Ticks the server may take for what it does at once: an item, stat points.
const ANSWER_TICKS: u64 = 15;
/// Ticks for a GM line and its mode message.
const LINE_TICKS: u64 = 30;
/// Ticks for a revival with its journey to the lodestar.
const REVIVE_TICKS: u64 = 60;
/// Standing still this long on the way somewhere: something is in the way, and nothing will come of it any more.
const STUCK_TICKS: u64 = 30;
/// Standing still this long counts as having arrived.
const STILL_TICKS: u64 = 3;
/// This near to a point is there, metres.
const THERE_M: f32 = 0.5;
/// The oldest position to walk from, in ticks: the server takes a client's stamps up to 37 frames old, and reads this one a
/// tick later.
const LATE_TICKS: u64 = 7;
/// How far a tracked position may be off when a distance is judged, metres.
const SLACK_M: f32 = 0.5;

/// The way to the game for one body.
pub(super) struct Link {
    pub game: flume::Sender<GameInput>,
    pub session: SessionId,
    pub name: String,
    /// Counts the `PlayerMoveState` messages, as a client does.
    pub seq: u32,
}

impl Link {
    /// `false`: the game's inbox is full (or the game is gone). Never waits.
    fn send(&self, msg: ClientMsg) -> bool {
        self.game
            .try_send(GameInput::Client {
                session: self.session,
                msg,
            })
            .is_ok()
    }

    /// Runs a GM line for the bot, as the owner's console does. `None`: the inbox is full.
    pub fn line(&self, line: &str) -> Option<ReplyRx<AdminOutput>> {
        let (reply, answer) = reply_pair();
        let input = GameInput::Admin {
            cmd: AdminCmd::RunLine {
                line: line.to_owned(),
                as_character: Some(self.name.clone()),
            },
            actor: AdminActor::Owner {
                via: OwnerVia::Local,
                remote: IpAddr::V4(Ipv4Addr::LOCALHOST),
            },
            reply,
        };
        self.game.try_send(input).ok().map(|()| answer)
    }
}

/// What a GM line answered: its lines, or why it did not run. `None`: no answer yet.
pub(super) fn answer(rx: &ReplyRx<AdminOutput>) -> Option<Result<Vec<String>, String>> {
    Some(match rx.try_recv() {
        Ok(AdminOutput::Lines(l)) => Ok(l),
        Ok(AdminOutput::Error(e)) => Err(e),
        Ok(AdminOutput::Failed(f)) => Err(format!("{f:?}")),
        Ok(other) => Ok(vec![format!("{other:?}")]),
        Err(ReplyError::Disconnected) => Err("the game dropped the line".to_owned()),
        Err(ReplyError::Empty) => return None,
    })
}

/// An action on its way.
struct Job {
    action: Action,
    /// `PickUp`: what the item is.
    kind: Option<u32>,
    /// The tick it was sent in; `None`: not yet.
    sent: Option<u64>,
    until: u64,
    /// What was heard of it so far.
    heard: Heard,
    /// `SpendPoints`: the stats once it is done.
    stats: Stats,
    /// `StopExp`: the answer to its line.
    line: Option<ReplyRx<AdminOutput>>,
}

#[derive(Default)]
struct Heard {
    /// It happened.
    done: bool,
    /// It cannot happen any more.
    refused: bool,
    /// `PickUp`: the bot got such an item.
    got: bool,
    /// `PickUp`: the item is not on the ground any more, since this tick.
    gone: Option<u64>,
    /// `UseItem`: the server showed a text.
    text: bool,
    /// `Revive`: revived, since this tick.
    revived: Option<u64>,
}

fn sum(s: &Stats) -> u64 {
    [s.str, s.sta, s.dex, s.int]
        .into_iter()
        .map(u64::from)
        .sum()
}

/// The pending actions of one body.
#[derive(Default)]
pub(super) struct Hands {
    jobs: Vec<Job>,
    /// The server may still be walking the bot: to this object, or to a point.
    heading: Option<Option<ObjId>>,
    /// The bot is to stand still.
    stop: bool,
}

impl Hands {
    /// The pending actions, oldest first.
    pub fn pending(&self) -> impl Iterator<Item = Action> + '_ {
        self.jobs.iter().map(|j| j.action)
    }

    /// The bot's position is needed at every tick.
    pub fn needs_fix(&self) -> bool {
        self.stop || self.jobs.iter().any(|j| j.action.is_exclusive())
    }

    /// Takes an action. What ends at once (it, or what it replaces) goes to `ended`.
    pub fn take(&mut self, action: Action, eyes: &Eyes, link: &mut Link, ended: &mut Vec<Ended>) {
        if self.jobs.iter().any(|j| j.action == action) {
            return;
        }
        // an action that cannot be done takes nobody's place
        if let Some(end) = self.at_once(&action, eyes) {
            ended.push(Ended { action, end });
            return;
        }
        if action.is_exclusive() {
            self.jobs.retain(|j| {
                let stays = !j.action.is_exclusive();
                if !stays {
                    ended.push(Ended {
                        action: j.action,
                        end: End::Replaced,
                    });
                }
                stays
            });
        }
        let now = eyes.view.tick;
        let far = |to: Vec3| (flat(eyes.fix.pos, to) * TICKS_A_METRE) as u64;
        let ticks = match action {
            Action::Walk { x, z } => MOVE_TICKS + far(Vec3::new(x, 0.0, z)),
            Action::Follow { target, .. } => {
                MOVE_TICKS + FOLLOW_TICKS + eyes.mover(target).map_or(0, |(p, _)| far(p))
            }
            Action::PickUp { item } => {
                MOVE_TICKS
                    + eyes
                        .item(item)
                        .map_or(0, |i| far(Vec3::new(i.place.x, 0.0, i.place.z)))
            }
            Action::Attack { .. } => SWING_TICKS,
            Action::UseItem { .. } | Action::SpendPoints(_) => ANSWER_TICKS,
            Action::Revive => REVIVE_TICKS,
            Action::StopExp(_) => LINE_TICKS,
            // the body refuses these at once (`at_once`), until it can do them (#178)
            Action::Shoot { .. }
            | Action::WandAttack { .. }
            | Action::CastSkill { .. }
            | Action::SitDown
            | Action::StandUp
            | Action::Equip { .. }
            | Action::Buy { .. }
            | Action::Sell { .. }
            | Action::RaiseSkill { .. } => ANSWER_TICKS,
        };
        let mut stats = self.stats_to_be(eyes);
        if let Action::SpendPoints(add) = &action {
            stats.str = stats.str.saturating_add(add.str);
            stats.sta = stats.sta.saturating_add(add.sta);
            stats.dex = stats.dex.saturating_add(add.dex);
            stats.int = stats.int.saturating_add(add.int);
        }
        let mut job = Job {
            action,
            kind: match action {
                Action::PickUp { item } => eyes.item(item).map(|i| i.item),
                _ => None,
            },
            sent: None,
            until: now + ticks,
            heard: Heard::default(),
            stats,
            line: None,
        };
        self.send(&mut job, eyes, link);
        self.jobs.push(job);
    }

    /// The stats once every pending `SpendPoints` is done.
    fn stats_to_be(&self, eyes: &Eyes) -> Stats {
        self.jobs
            .iter()
            .rev()
            .find(|j| matches!(j.action, Action::SpendPoints(_)))
            .map_or(eyes.view.me.stats, |j| j.stats)
    }

    /// The end of an action that needs no message: done already, or not possible.
    fn at_once(&self, action: &Action, eyes: &Eyes) -> Option<End> {
        let me = &eyes.view.me;
        let refuse = |no: bool| no.then_some(End::Refused);
        match *action {
            Action::Walk { x, z } => refuse(me.dead || !x.is_finite() || !z.is_finite()),
            Action::Follow { target, range } => {
                refuse(me.dead || !range.is_finite() || range < 0.0 || eyes.mover(target).is_none())
            }
            Action::Attack { target } => refuse(
                me.dead
                    || !eyes.is_monster(target)
                    || !eyes.mover(target).is_some_and(|(at, r)| {
                        flat(eyes.fix.pos, at) < stop_distance(eyes.radius, r, 0.0) + SLACK_M
                    }),
            ),
            Action::PickUp { item } => refuse(me.dead || eyes.item(item).is_none()),
            Action::UseItem { storage_id } => match eyes.held(storage_id) {
                Some(b) if !me.dead => b.worn.then_some(End::Done), // it is on already
                _ => Some(End::Refused),
            },
            Action::SpendPoints(add) => {
                let asked: u64 = self
                    .jobs
                    .iter()
                    .filter_map(|j| match &j.action {
                        Action::SpendPoints(s) => Some(sum(s)),
                        _ => None,
                    })
                    .sum();
                match sum(&add) {
                    0 => Some(End::Done),
                    n => refuse(n + asked > u64::from(me.stat_points)),
                }
            }
            Action::Revive => (!me.dead).then_some(End::Done),
            Action::StopExp(on) => {
                if self
                    .jobs
                    .iter()
                    .any(|j| matches!(j.action, Action::StopExp(_)))
                {
                    Some(End::Refused)
                } else {
                    (me.exp_stopped == on).then_some(End::Done)
                }
            }
            // the body cannot do these yet (#178)
            Action::Shoot { .. }
            | Action::WandAttack { .. }
            | Action::CastSkill { .. }
            | Action::SitDown
            | Action::StandUp
            | Action::Equip { .. }
            | Action::Buy { .. }
            | Action::Sell { .. }
            | Action::RaiseSkill { .. } => Some(End::Refused),
        }
    }

    /// Sends the action's message. It stays unsent while the position is not known well enough or the inbox is full;
    /// the next tick tries again.
    fn send(&mut self, job: &mut Job, eyes: &Eyes, link: &mut Link) {
        let sent = match job.action {
            Action::Walk { x, z } => {
                let to = Vec3::new(x, eyes.fix.pos.y, z);
                start(eyes, to).is_some_and(|start| {
                    let ok = link.send(ClientMsg::DestPosReq(pb::DestPosReq {
                        pos: Some(vec3(to)),
                        forward: true,
                        start: Some(start),
                    }));
                    if ok {
                        self.heading = Some(None);
                        self.stop = false;
                    }
                    ok
                })
            }
            Action::Follow { target, range } => eyes
                .mover(target)
                .is_some_and(|(at, _)| self.go_to(target, range, at, eyes, link)),
            // picking up is arriving at the item
            Action::PickUp { item } => eyes.item(item).is_some_and(|i| {
                let at = Vec3::new(i.place.x, eyes.fix.pos.y, i.place.z);
                self.go_to(item, 0.0, at, eyes, link)
            }),
            Action::Attack { target } => {
                // else the server walks on to the old destination once the swing is over
                (self.heading.is_none() || self.stand(eyes, link))
                    && link.send(ClientMsg::MeleeAttackReq(pb::MeleeAttackReq {
                        atk_msg: OBJMSG_ATK1,
                        target: target.0,
                        param2: 0,
                        param3: 0,
                    }))
            }
            Action::UseItem { storage_id } => link.send(ClientMsg::DoUseItem(pb::DoUseItem {
                data: storage_id << 16,
                target: u32::MAX,
                part: -1,
            })),
            Action::SpendPoints(add) => {
                // no more than the points left, so it fits
                let n = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
                link.send(ClientMsg::ModifyStatus(pb::ModifyStatus {
                    str: n(add.str),
                    sta: n(add.sta),
                    dex: n(add.dex),
                    int: n(add.int),
                }))
            }
            Action::Revive => {
                link.send(ClientMsg::RevivalToLodestarReq(pb::RevivalToLodestarReq {}))
            }
            Action::StopExp(_) => {
                job.line = link.line("/ExpUpStop");
                job.line.is_some()
            }
            // the body never sends these: they were refused (`at_once`)
            Action::Shoot { .. }
            | Action::WandAttack { .. }
            | Action::CastSkill { .. }
            | Action::SitDown
            | Action::StandUp
            | Action::Equip { .. }
            | Action::Buy { .. }
            | Action::Sell { .. }
            | Action::RaiseSkill { .. } => false,
        };
        if sent {
            job.sent = Some(eyes.view.tick);
        }
    }

    /// Walks to object `id`, which is at `at`.
    fn go_to(&mut self, id: ObjId, range: f32, at: Vec3, eyes: &Eyes, link: &mut Link) -> bool {
        // the server ignores a request for the object it is walking the bot to already, a new range too
        if self.heading == Some(Some(id)) && !self.stand(eyes, link) {
            return false;
        }
        let Some(start) = start(eyes, at) else {
            return false;
        };
        let ok = link.send(ClientMsg::SetDestObjReq(pb::SetDestObjReq {
            target_obj_id: id.0,
            range,
            start: Some(start),
        }));
        if ok {
            self.heading = Some(Some(id));
            self.stop = false;
        }
        ok
    }

    /// Ends whatever walk the server has the bot on (`CORR` clears the destination). `false`: not sent.
    fn stand(&mut self, eyes: &Eyes, link: &mut Link) -> bool {
        if !fresh(eyes) {
            return false;
        }
        link.seq += 1;
        let ok = link.send(ClientMsg::PlayerMoveState(pb::PlayerMoveState {
            reason: pb::MoveReason::Corr as i32,
            pos: Some(vec3(eyes.fix.pos)),
            delta: Some(vec3(Vec3::ZERO)),
            state: OBJSTA_STAND,
            motion: MTI_STAND,
            motion_ex: -1,
            r#loop: ANILOOP_LOOP as i32,
            client_frame: frame(eyes),
            seq: link.seq,
            ..Default::default()
        }));
        if ok {
            self.heading = None;
            self.stop = false;
        }
        ok
    }

    /// Takes in what happened, sends what is not sent yet, and moves what is over to `ended`.
    pub fn tick(
        &mut self,
        notes: &[Note],
        data: &GameData,
        eyes: &Eyes,
        link: &mut Link,
        ended: &mut Vec<Ended>,
    ) {
        let now = eyes.view.tick;
        for n in notes {
            if *n == Note::Moved {
                self.heading = None;
                self.stop = false;
            }
            for j in &mut self.jobs {
                hear(j, *n, now, data, eyes.view.me.id);
            }
        }
        for j in &mut self.jobs {
            if let Some(answer) = j.line.as_ref().and_then(answer) {
                j.heard.refused |= answer.is_err();
                j.line = None;
            }
        }
        for mut j in std::mem::take(&mut self.jobs) {
            if j.sent.is_none() {
                self.send(&mut j, eyes, link);
            }
            let Some(end) = over(&j, eyes) else {
                self.jobs.push(j);
                continue;
            };
            if j.action.is_exclusive() && end != End::Done {
                self.stop = self.heading.is_some();
            }
            ended.push(Ended {
                action: j.action,
                end,
            });
        }
        if self.stop && !eyes.view.me.dead {
            self.stand(eyes, link);
        }
    }
}

/// What `note` means for `job`.
fn hear(job: &mut Job, note: Note, now: u64, data: &GameData, me: ObjId) {
    let h = &mut job.heard;
    // the server drops every walk and swing of a player that dies or is put elsewhere
    if job.action.is_exclusive() && (note == Note::Died(me.0) || note == Note::Moved) {
        h.refused = true;
        return;
    }
    match (&job.action, note) {
        // killed by another before the swing landed: so be it
        (Action::Attack { target }, Note::Hit(id) | Note::Died(id)) if target.0 == id => {
            h.done |= job.sent.is_some();
        }
        (
            Action::Attack { target } | Action::Follow { target, .. },
            Note::Gone(id) | Note::Died(id),
        ) if target.0 == id => {
            h.refused = true;
        }
        // the monster is another player's
        (Action::Attack { .. }, Note::Text(TID_GAME_PRIORITYMOB)) => h.refused = true,
        (Action::PickUp { .. }, Note::Got(_) | Note::Gold) => {
            h.got |= match note {
                Note::Got(id) => job.kind == Some(id),
                _ => job
                    .kind
                    .and_then(|w| data.item(w))
                    .is_some_and(|p| p.item_kind1 == IK1_GOLD),
            };
        }
        (Action::PickUp { item }, Note::Gone(id)) if item.0 == id => h.gone = Some(now),
        // no room, or the item is another player's
        (
            Action::PickUp { .. },
            Note::Text(TID_GAME_LACKSPACE | TID_GAME_PRIORITYITEMPER | TID_GAME_PRIORITYITEMTRO),
        ) => h.refused = true,
        (Action::UseItem { storage_id }, Note::Used(id)) if *storage_id == id => h.done = true,
        (Action::UseItem { .. }, Note::Text(_)) => h.text = true,
        (Action::Revive, Note::Revived) => h.revived = Some(now),
        (Action::Revive, Note::Moved) if h.revived.is_some() => h.done = true,
        _ => {}
    }
}

/// Ticks the bot has stood still since the action was sent.
fn still(job: &Job, eyes: &Eyes) -> u64 {
    job.sent
        .map_or(0, |s| eyes.fix.tick.saturating_sub(s.max(eyes.moved_at)))
}

/// How the action ended, if it did.
fn over(job: &Job, eyes: &Eyes) -> Option<End> {
    let (h, now, me) = (&job.heard, eyes.view.tick, &eyes.view.me);
    if h.done {
        return Some(End::Done);
    }
    if h.refused {
        return Some(End::Refused);
    }
    let still = still(job, eyes);
    match job.action {
        Action::Walk { x, z } => {
            if flat(eyes.fix.pos, Vec3::new(x, 0.0, z)) <= THERE_M {
                return Some(End::Done);
            }
            if still >= STUCK_TICKS {
                return Some(End::TimedOut);
            }
        }
        Action::Follow { target, range } => {
            let Some((at, r)) = eyes.mover(target) else {
                return Some(End::Refused);
            };
            let (left, stop) = (flat(eyes.fix.pos, at), stop_distance(eyes.radius, r, range));
            if left < stop || still >= STILL_TICKS && left < stop + SLACK_M {
                return Some(End::Done);
            }
            if still >= STUCK_TICKS {
                return Some(End::TimedOut);
            }
        }
        Action::PickUp { .. } => {
            if let Some(since) = h.gone {
                if h.got {
                    return Some(End::Done);
                }
                // the item and its new owner's bag are told in the same tick or the next
                if now > since + 1 {
                    return Some(End::Refused);
                }
            } else if still >= STUCK_TICKS {
                return Some(End::TimedOut);
            }
        }
        Action::SpendPoints(_) => {
            let (s, want) = (&me.stats, &job.stats);
            if s.str >= want.str && s.sta >= want.sta && s.dex >= want.dex && s.int >= want.int {
                return Some(End::Done);
            }
        }
        Action::Revive => {
            // revived where it lay: no journey follows
            if h.revived.is_some_and(|t| now > t + STILL_TICKS) {
                return Some(End::Done);
            }
        }
        Action::StopExp(on) => {
            if me.exp_stopped == on {
                return Some(End::Done);
            }
        }
        Action::Attack { .. }
        | Action::UseItem { .. }
        // refused at once, so never here (#178)
        | Action::Shoot { .. }
        | Action::WandAttack { .. }
        | Action::CastSkill { .. }
        | Action::SitDown
        | Action::StandUp
        | Action::Equip { .. }
        | Action::Buy { .. }
        | Action::Sell { .. }
        | Action::RaiseSkill { .. } => {}
    }
    (now > job.until).then_some(if h.text { End::Refused } else { End::TimedOut })
}

/// The bot's position is from the tick that just ran, or there cannot be a newer one: it was asked for at the last look, and
/// the thread was late for this one. Else a bot whose thread is always late would never move again. The bot goes back
/// by what it walked since, as a player with a slow connection does.
fn fresh(eyes: &Eyes) -> bool {
    let old = eyes.view.tick.saturating_sub(eyes.fix.tick);
    old <= 1 || old <= LATE_TICKS && eyes.fix.tick > eyes.before
}

/// The first frame of the tick the position is from.
fn frame(eyes: &Eyes) -> u32 {
    u32::try_from(eyes.fix.tick * FRAMES_PER_TICK).unwrap_or(u32::MAX)
}

/// The start state of a walk to `to`; `None` without a fresh position.
fn start(eyes: &Eyes, to: Vec3) -> Option<pb::ClientStamp> {
    fresh(eyes).then(|| pb::ClientStamp {
        client_frame: frame(eyes),
        pos: Some(vec3(eyes.fix.pos)),
        angle: get_degree(to, eyes.fix.pos),
        state: OBJSTA_STAND,
        state_flags: 0,
    })
}

fn vec3(v: Vec3) -> pb::Vec3 {
    pb::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flyff_common::WorldId;
    use std::sync::Arc;

    /// Until #178: what the body cannot do ends at once as refused. Nothing is sent, and the walk under way goes on.
    #[test]
    fn what_the_body_cannot_do_yet_is_refused_and_harms_nothing() {
        let spawn = pb::SpawnSelf {
            obj: Some(pb::ObjCommon {
                pos: Some(pb::Vec3::default()),
                ..Default::default()
            }),
            mover: Some(pb::MoverCommon {
                hp: 100,
                ..Default::default()
            }),
            player: Some(Default::default()),
            self_: Some(Default::default()),
            ..Default::default()
        };
        let me = ObjId(7);
        let eyes = Eyes::new(Arc::default(), None, WorldId(1), 1, me.0, &spawn).unwrap();
        let (game, inbox) = flume::unbounded();
        let mut link = Link {
            game,
            session: SessionId(1),
            name: String::new(),
            seq: 0,
        };
        let (mut hands, mut ended) = (Hands::default(), Vec::new());
        let walk = Action::Walk { x: 5.0, z: 5.0 };
        hands.take(walk, &eyes, &mut link, &mut ended);
        assert_eq!((inbox.drain().count(), ended.len()), (1, 0), "the walk");
        for action in [
            Action::Shoot { target: me },
            Action::WandAttack { target: me },
            Action::CastSkill {
                skill: 1,
                target: me,
            },
            Action::SitDown,
            Action::StandUp,
            Action::Equip {
                storage_id: 1,
                part: 10,
            },
            Action::Buy {
                npc: me,
                item: 1,
                count: 1,
            },
            Action::Sell {
                npc: me,
                storage_id: 1,
                count: 1,
            },
            Action::RaiseSkill { skill: 1, level: 1 },
        ] {
            hands.take(action, &eyes, &mut link, &mut ended);
            let end = End::Refused;
            assert_eq!(std::mem::take(&mut ended), [Ended { action, end }]);
            assert_eq!(hands.pending().collect::<Vec<_>>(), [walk], "{action:?}");
            assert!(inbox.is_empty(), "{action:?} was sent");
        }
    }
}
