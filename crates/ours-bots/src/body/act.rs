//! The bot's [`Action`]s as client messages, each with a time limit (#160).
//!
//! The server walks a player to a point or an object by itself, so nothing is simulated here. But it believes the
//! client about where it stands: every movement request carries a start position, and the server puts the player there.
//! So a request is sent only with a position the server itself gave a tick ago ([`super::view::Fix`]), or a few when the bot's
//! thread is late; without one it waits for the next tick. A guess would move the bot, through walls too.
//!
//! The server also believes the client that a target is in reach, and that nothing is in between. The body checks the
//! reach with the rule the web client uses ([`reach`]), so a bot cannot hit from afar. It does not know the walls: that
//! part is the brain's.
//!
//! **What the server does while the bot is busy.** A swing or shot asked for during another one waits in a queue and comes
//! next. Everything else is refused then: a skill and sitting down with an answer, putting an item on without a word.
//! These are asked again until the swing should be over ([`SWING_ON`]). A cast is another matter: what is queued during
//! one stays there, so nothing is sent before it is over ([`super::view::CastClock`]).

use super::view::{Eyes, FRAMES_PER_TICK, Note, flat, in_hand, stop_distance, worn_on};
use crate::types::{Action, End, Ended, Finish, Me, Place, Stats};
use flyff_common::defs::attribute::AS_BACK;
use flyff_common::defs::define::{EXT_AROUNDATK, EXT_SELFCHGPARAMET, WUI_NOW, WUI_TARGETCURSORPTZ};
use flyff_common::defs::itemkind::{IK1_GOLD, IK2_TOOLS, IK3_ARROW, IK3_BOW, IK3_WAND, IK3_YOYO};
use flyff_common::defs::neuz::PARTS_BULLET;
use flyff_common::defs::text::{
    TID_GAME_CANNOT_DO_USINGITEM, TID_GAME_DONOTUSEBUFF, TID_GAME_EQUIPTRADE, TID_GAME_LACKMONEY,
    TID_GAME_LACKSPACE, TID_GAME_NEVERKILLSTOP, TID_GAME_NPCBUFF_FAILED, TID_GAME_PRIORITYITEMPER,
    TID_GAME_PRIORITYITEMTRO, TID_GAME_PRIORITYMOB, TID_GAME_REQ_DARK, TID_GAME_REQFP,
    TID_GAME_REQLEVEL, TID_GAME_REQMP, TID_GAME_SECRETROOM_STORE_BUY, TID_GAME_SKILLWAITTIME,
    TID_GAME_TRADELIMITNPC, TID_GAME_WRONGITEM, TID_GAME_WRONGJOB, TID_GAME_WRONGSEX,
    TID_GMAE_PK_NOT_AREA, TID_RESKILLPOINT_ERROR, TID_SKILL_NOTELEWEAPON, TID_TIP_NEEDSATTACKITEM,
    TID_TIP_NEEDSKILLITEM,
};
use flyff_common::math::Vec3;
use flyff_common::rt::{ReplyRx, reply::ReplyError, reply_pair};
use flyff_common::{CharacterId, ObjId, SessionId};
use flyff_data::GameData;
use flyff_game::GameInput;
use flyff_game::admin::actions::grants::{
    GrantBatch, GrantMode, GrantNow, GrantOutcome, ItemSpec, KeepUntil,
};
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput, ClientMsg, OwnerVia};
use flyff_proto::pb;
use flyff_rules::equip_rules::{Worn, equip_target};
use flyff_sim::bounds::get_attack_range;
use flyff_sim::num::get_degree;
use flyff_sim::types::{
    ANILOOP_LOOP, AR_WAND, MTI_STAND, OBJMSG_ATK_MAGIC1, OBJMSG_ATK_RANGE1, OBJMSG_ATK1,
    OBJMSG_ATK2, OBJMSG_ATK3, OBJMSG_ATK4, OBJMSG_SITDOWN, OBJMSG_STANDUP, OBJSTA_STAND,
};
use std::net::{IpAddr, Ipv4Addr};

/// Ticks a movement may take before its first metre and for each metre (a player runs a metre in 2.5 ticks), and what a
/// follow gets on top because its target may move on.
const MOVE_TICKS: u64 = 60;
const TICKS_A_METRE: f32 = 4.0;
const FOLLOW_TICKS: u64 = 90;
/// Ticks a swing may take to land. A swing asked for during another one is queued behind it.
const SWING_TICKS: u64 = 60;
/// Ticks a swing or shot may go on after it has landed. At normal speed a bow's animation is 15 ticks long in all.
const SWING_ON: u64 = 30;
/// Ticks from the end of a stun until the server has taken note of it.
const STUN_ON: u64 = 3;
/// The next swing of a combo is asked for this soon after the last one landed. Later the bot has stood still in between,
/// and a player's combo begins anew.
const COMBO_TICKS: u64 = 5;
/// Ticks between two tries of what the server refuses without a word.
const AGAIN_TICKS: u64 = 3;
/// Ticks one purchase or sale may take, with opening the shop and the gap.
const TRADE_TICKS: u64 = 45;
/// The server ignores a purchase within 500 ms of the last one (`BUY_INTERVAL_MS`); 8 ticks are 533 ms.
const BUY_GAP: u64 = 8;
/// A shopkeeper serves from this near, metres (the server's `gameplay.npc_menu_range`).
const SHOP_M: f32 = 32.0;
/// A GM line that was answered has shown what it did after this many ticks.
const SHOWN_TICKS: u64 = 3;
/// This near to where it was to be put is there, metres: the server may move it off a wall.
const PUT_M: f32 = 3.0;
/// How far a bow is drawn and a wand charged: not at all, as in the web client's auto-attack. The server would believe any
/// charge at once, a player waits nearly two seconds for the full one. A wand pays MP at 3 only (`wand_pays_mp`).
const CHARGE: u32 = 0;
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
    pub character: CharacterId,
    pub name: String,
    /// Counts the `PlayerMoveState` messages, as a client does.
    pub seq: u32,
    /// Counts the grants it asked for.
    pub grants: u64,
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
        self.command(AdminCmd::RunLine {
            line: line.to_owned(),
            as_character: Some(self.name.clone()),
        })
    }

    /// A number for a grant that no other one has while the server runs: every login has a session of its own.
    fn new_request(&mut self) -> u128 {
        self.grants += 1;
        u128::from(self.session.0) << 64 | u128::from(self.grants)
    }

    /// Has the server give the bot an item. The same `request` again gives nothing more: the server remembers for ten
    /// minutes what became of it, and says that.
    fn grant(&self, request: u128, item: ItemSpec) -> Option<ReplyRx<AdminOutput>> {
        self.command(AdminCmd::GrantBatch(GrantBatch {
            request_id: request,
            // into the bag or not at all, never by mail
            mode: GrantMode::Direct,
            grants: vec![GrantNow {
                character: self.character,
                items: vec![item],
                gold: 0,
            }],
        }))
    }

    fn command(&self, cmd: AdminCmd) -> Option<ReplyRx<AdminOutput>> {
        let (reply, answer) = reply_pair();
        let input = GameInput::Admin {
            cmd,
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

/// What became of a grant.
enum Granted {
    /// It is in the bag.
    Yes,
    /// Nothing was given.
    No(String),
    /// Nobody will say: the game dropped the question, before or after it did it.
    Lost,
}

/// The answer to [`Link::grant`]. `None`: none yet.
fn granted(rx: &ReplyRx<AdminOutput>) -> Option<Granted> {
    Some(match rx.try_recv() {
        // one recipient, so one result
        Ok(AdminOutput::Granted(report)) => {
            match report.per_recipient.first().map(|r| &r.outcome) {
                Some(GrantOutcome::Delivered { .. }) => Granted::Yes,
                other => Granted::No(format!("{other:?}")),
            }
        }
        Ok(other) => Granted::No(format!("{other:?}")),
        Err(ReplyError::Disconnected) => Granted::Lost,
        Err(ReplyError::Empty) => return None,
    })
}

/// What a `GiveFinished` asks of the server. `None`: it cannot be told (a count beyond every stack, cards of no kind).
fn spec(data: &GameData, item: u32, count: u32, finish: Finish, card: u32) -> Option<ItemSpec> {
    let prop = data.item(item)?;
    if count == 0 || finish.cards > 0 && card == 0 {
        return None;
    }
    Some(ItemSpec {
        item_id: item,
        count: u16::try_from(count).ok()?,
        upgrade: finish.upgrade,
        element: finish.element,
        element_level: finish.element_level,
        piercing: vec![card; usize::from(finish.cards)],
        // as the server's own gift boxes and prizes do. (Most items have -1 there, which is no)
        charged: prop.charged > 0,
        keep_until: KeepUntil::None,
        ..Default::default()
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
    /// The answer to its GM line.
    line: Option<ReplyRx<AdminOutput>>,
    /// The tick in which its line was answered: it ran.
    ran: Option<u64>,
    /// `Attack`: which swing of the combo.
    swing: u32,
    /// `Buy`, `Give`: how many are still to come. `Sell`: how many of the stack are to be left.
    left: u32,
    /// `GiveFinished`: the number of its request, since it was first sent.
    request: Option<u128>,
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
    /// `UseItem`: the server showed a text. `Equip`, `CastSkill`: one that refuses it ([`refuses`]).
    text: bool,
    /// `CastSkill`, `SitDown`, `StandUp`: the server said no, which may only mean that the bot is busy.
    no: bool,
    /// `CastSkill`: it began, and is over in this tick.
    cast: Option<u64>,
    /// `Teleport`: the server put the bot somewhere.
    moved: bool,
    /// `Buy`, `Give`, `GiveFinished`: so many came.
    came: u32,
    /// `Revive`: revived, since this tick.
    revived: Option<u64>,
}

fn sum(s: &Stats) -> u64 {
    [s.str, s.sta, s.dex, s.int]
        .into_iter()
        .map(u64::from)
        .sum()
}

/// How far from its target the bot may be for this action, as the web client has it: the `range` of an
/// [`Action::Follow`] that brings it there. `None`: it cannot do that with what it holds, or the action has no target.
///
/// - A yoyo reaches as far as its data says, every other melee weapon as far as an arm (0).
/// - A bow (with an arrow worn) as far as its data says, a wand 15 metres, a skill as far as its own data says.
///
/// What makes a bot reach further (`DST_HAWKEYE_RATE`) is not counted.
pub fn reach(data: &GameData, me: &Me, action: &Action) -> Option<f32> {
    let hand = in_hand(data, me);
    let kind = hand.map(|h| h.item_kind3);
    match action {
        Action::Attack { .. } => match kind {
            Some(IK3_BOW | IK3_WAND) => None,
            Some(IK3_YOYO) => hand.map(|h| get_attack_range(h.attack_range, 0)),
            _ if hand.is_some_and(|h| h.item_kind2 == IK2_TOOLS) => None,
            _ => Some(0.0),
        },
        Action::Shoot { .. } => {
            let arrow = worn_on(data, me, PARTS_BULLET).is_some_and(|a| a.item_kind3 == IK3_ARROW);
            hand.filter(|_| arrow && kind == Some(IK3_BOW))
                .map(|h| get_attack_range(h.attack_range, 0))
        }
        Action::WandAttack { .. } => (kind == Some(IK3_WAND)).then(|| get_attack_range(AR_WAND, 0)),
        Action::CastSkill { skill, .. } => data
            .skill(*skill)
            .map(|p| get_attack_range(p.attack_range, 0)),
        _ => None,
    }
}

/// The part (`PARTS_*`) the server will put `item` on, with what the bot wears now: the one to ask for in [`Action::Equip`].
/// `None`: it is nothing to wear. Whether the bot may wear it (level, job, sex) is not looked at.
pub fn goes_to(data: &GameData, me: &Me, item: u32) -> Option<u32> {
    let mut worn = Worn::empty();
    for b in &me.bag {
        let slot = b.part.and_then(|p| usize::try_from(p).ok());
        if let Some(slot) = slot.and_then(|p| worn.parts.get_mut(p)) {
            *slot = data.item(b.item);
        }
    }
    equip_target(i32::try_from(me.job).ok()?, data.item(item)?, &worn)
}

/// The swing after `last` in a combo, by the web client's rule (`client_combo_chain`): the higher the level the longer it
/// gets, and a yoyo has two swings only.
fn next_swing(last: u32, level: u32, yoyo: bool) -> u32 {
    match last {
        OBJMSG_ATK1 if level >= 2 => OBJMSG_ATK2,
        OBJMSG_ATK2 if level >= 8 && !yoyo => OBJMSG_ATK3,
        OBJMSG_ATK3 if level >= 12 && !yoyo => OBJMSG_ATK4,
        _ => OBJMSG_ATK1,
    }
}

/// Done one after the other among themselves, in the order asked: each is told by what is in the bag or the skill table
/// afterwards, and the server takes only one purchase at a time.
fn lane(action: &Action) -> Option<u8> {
    match action {
        Action::Buy { .. }
        | Action::Sell { .. }
        | Action::Give { .. }
        | Action::GiveFinished { .. } => Some(0),
        Action::RaiseSkill { .. } => Some(1),
        _ => None,
    }
}

/// The place a teleport ends at: the server takes whole metres.
fn whole(p: Place) -> Place {
    Place {
        x: p.x.round(),
        z: p.z.round(),
        ..p
    }
}

/// The ticks an action may take from the moment it can be sent.
fn limit(action: &Action, eyes: &Eyes) -> u64 {
    let far = |to: Vec3| (flat(eyes.fix.pos, to) * TICKS_A_METRE) as u64;
    match *action {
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
        Action::Attack { .. } | Action::Shoot { .. } | Action::WandAttack { .. } => SWING_TICKS,
        // the end of a swing may have to be awaited
        Action::CastSkill { .. }
        | Action::SitDown
        | Action::StandUp
        | Action::Equip { .. }
        | Action::TakeOff { .. } => SWING_ON + ANSWER_TICKS,
        Action::UseItem { .. } | Action::SpendPoints(_) | Action::RaiseSkill { .. } => ANSWER_TICKS,
        Action::Buy { .. } | Action::Sell { .. } => TRADE_TICKS,
        Action::Revive | Action::Teleport(_) => REVIVE_TICKS,
        Action::ChangeJob { .. }
        | Action::Give { .. }
        | Action::GiveFinished { .. }
        | Action::StopExp(_) => LINE_TICKS,
    }
}

/// The shop's window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Window {
    #[default]
    Closed,
    /// Asked for.
    Asked(ObjId),
    Open(ObjId),
}

/// The pending actions of one body.
#[derive(Default)]
pub(super) struct Hands {
    jobs: Vec<Job>,
    /// The server may still be walking the bot: to this object, or to a point.
    heading: Option<Option<ObjId>>,
    /// The bot is to stand still.
    stop: bool,
    /// The bot's last swing, if it landed: at whom, which one, and when.
    combo: Option<(ObjId, u32, u64)>,
    /// Until then the bot may be in the middle of a swing or shot.
    swings_until: u64,
    /// Until then it casts.
    casts_until: u64,
    /// Until then it is stunned.
    stunned_until: u64,
    /// A cast was sent, and the server has not said yet whether it begins: until then at the latest.
    cast_asked: Option<u64>,
    /// The same for sitting down.
    sit_asked: Option<u64>,
    window: Window,
    /// The tick of the last purchase, or of what came of it.
    bought: Option<u64>,
    /// Grants that ended without an answer, with their requests: they may have been carried out. The same one asked for again
    /// goes on with its old request.
    unsure: Vec<(Action, u128)>,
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
        if action.is_exclusive() && !matches!(action, Action::Attack { .. }) {
            self.combo = None;
        }
        let now = eyes.view.tick;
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
            until: now + limit(&action, eyes),
            heard: Heard::default(),
            stats,
            line: None,
            ran: None,
            swing: OBJMSG_ATK1,
            left: match action {
                Action::Buy { count, .. } | Action::Give { count, .. } => count,
                _ => 0,
            },
            request: None,
        };
        self.send(&mut job, eyes, link);
        self.jobs.push(job);
    }

    /// The bot is in the middle of a cast, or is about to be, or it is stunned, and this has to wait until it is over. A
    /// `StandUp` waits until it is known whether the bot sits.
    fn held(&self, action: &Action, now: u64) -> bool {
        if now < self.stunned_until
            && (action.is_exclusive()
                || matches!(
                    action,
                    Action::Equip { .. } | Action::TakeOff { .. } | Action::UseItem { .. }
                ))
        {
            return true;
        }
        let asked = |until: Option<u64>| until.is_some_and(|t| now < t);
        if *action == Action::StandUp && asked(self.sit_asked) {
            return true;
        }
        (now < self.casts_until || asked(self.cast_asked))
            && (matches!(action, Action::Equip { .. } | Action::TakeOff { .. })
                || action.is_exclusive() && !matches!(action, Action::Teleport(_)))
    }

    /// Something asked for earlier comes first.
    fn in_line(&self, action: &Action) -> bool {
        lane(action).is_some_and(|l| self.jobs.iter().any(|j| lane(&j.action) == Some(l)))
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
        // the server would let a sitting bot walk and fight; a player has to stand up first
        let moves = action.is_exclusive()
            && !matches!(
                action,
                Action::SitDown | Action::StandUp | Action::Teleport(_)
            );
        if moves && me.sitting {
            return Some(End::Refused);
        }
        match *action {
            Action::Walk { x, z } => refuse(me.dead || !x.is_finite() || !z.is_finite()),
            Action::Follow { target, range } => {
                refuse(me.dead || !range.is_finite() || range < 0.0 || eyes.mover(target).is_none())
            }
            Action::Attack { target }
            | Action::Shoot { target }
            | Action::WandAttack { target } => {
                refuse(me.dead || !eyes.is_monster(target) || !in_reach(eyes, target, action))
            }
            Action::CastSkill { skill, target } => {
                refuse(me.dead || !castable(eyes, skill, target))
            }
            Action::SitDown => {
                if me.dead {
                    Some(End::Refused)
                } else {
                    eyes.seated().then_some(End::Done)
                }
            }
            Action::StandUp => {
                if me.dead {
                    Some(End::Refused)
                } else {
                    // it may be about to sit
                    let asked = self.sit_asked.is_some_and(|t| eyes.view.tick < t);
                    (!me.sitting && !asked).then_some(End::Done)
                }
            }
            Action::Equip { storage_id, part } => match eyes.held(storage_id) {
                Some(b) if b.part == Some(part) => Some(End::Done),
                Some(b) => refuse(me.dead || b.worn),
                None => Some(End::Refused),
            },
            Action::TakeOff { storage_id } => match eyes.held(storage_id) {
                Some(b) if !b.worn => Some(End::Done),
                Some(_) => refuse(me.dead),
                None => Some(End::Refused),
            },
            Action::Buy { npc, item, count } => {
                refuse(me.dead || count == 0 || !sells(eyes, npc, item))
            }
            Action::Sell {
                npc,
                storage_id,
                count,
            } => refuse(
                me.dead
                    || count == 0
                    || !serves(eyes, npc)
                    || eyes.held(storage_id).is_none_or(|b| b.worn),
            ),
            Action::RaiseSkill { skill, level } => match eyes.slot(skill) {
                Some((_, now)) if now >= level => Some(End::Done),
                Some(_) => None,
                None => Some(End::Refused),
            },
            Action::ChangeJob { job } => {
                if me.job == job {
                    Some(End::Done)
                } else {
                    refuse(me.dead || job_name(eyes.data(), job).is_none())
                }
            }
            Action::Give { item, count } => refuse(count == 0 || eyes.data().item(item).is_none()),
            Action::GiveFinished {
                item,
                count,
                finish,
                card,
            } => refuse(spec(eyes.data(), item, count, finish, card).is_none()),
            Action::Teleport(to) => {
                let to = whole(to);
                refuse(me.dead || !(1.0..1e6).contains(&to.x) || !(1.0..1e6).contains(&to.z))
            }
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
        }
    }

    /// Sends the action's message. It stays unsent while the position is not known well enough or the inbox is full;
    /// the next tick tries again.
    fn send(&mut self, job: &mut Job, eyes: &Eyes, link: &mut Link) {
        let now = eyes.view.tick;
        if self.in_line(&job.action) || self.held(&job.action, now) {
            // its time begins when its turn comes
            job.until = now + limit(&job.action, eyes);
            return;
        }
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
                job.swing = match self.combo {
                    Some((at, last, landed)) if at == target && now <= landed + COMBO_TICKS => {
                        let me = &eyes.view.me;
                        let yoyo =
                            in_hand(eyes.data(), me).is_some_and(|h| h.item_kind3 == IK3_YOYO);
                        next_swing(last, me.level, yoyo)
                    }
                    _ => OBJMSG_ATK1,
                };
                // else the server walks on to the old destination once the swing is over
                (self.heading.is_none() || self.stand(eyes, link))
                    && link.send(ClientMsg::MeleeAttackReq(pb::MeleeAttackReq {
                        atk_msg: job.swing,
                        target: target.0,
                        param2: 0,
                        param3: 0,
                    }))
            }
            Action::Shoot { target } => {
                (self.heading.is_none() || self.stand(eyes, link))
                    && link.send(ClientMsg::RangeAttackReq(pb::RangeAttackReq {
                        atk_msg: OBJMSG_ATK_RANGE1,
                        target: target.0,
                        item_id: CHARGE,
                    }))
            }
            Action::WandAttack { target } => {
                (self.heading.is_none() || self.stand(eyes, link))
                    && link.send(ClientMsg::MagicAttackReq(pb::MagicAttackReq {
                        atk_msg: OBJMSG_ATK_MAGIC1,
                        target: target.0,
                        magic_power: CHARGE.cast_signed(),
                        ..Default::default()
                    }))
            }
            // the server ends a walk by itself when the cast begins
            Action::CastSkill { skill, target } => eyes
                .slot(skill)
                .and_then(|(slot, _)| u32::try_from(slot).ok())
                .is_some_and(|slot| {
                    link.send(ClientMsg::UseSkillReq(pb::UseSkillReq {
                        slot,
                        target: aim(eyes, skill, target).0,
                        ..Default::default()
                    }))
                }),
            Action::SitDown | Action::StandUp => {
                let obj_msg = if job.action == Action::SitDown {
                    OBJMSG_SITDOWN
                } else {
                    OBJMSG_STANDUP
                };
                link.send(ClientMsg::MotionReq(pb::MotionReq { obj_msg }))
            }
            Action::Equip { storage_id, .. } => link.send(ClientMsg::DoEquipReq(pb::DoEquipReq {
                obj_id: storage_id,
                part: -1,
            })),
            // the same request with the part it is on takes it off
            Action::TakeOff { storage_id } => eyes
                .held(storage_id)
                .and_then(|b| i32::try_from(b.part?).ok())
                .is_some_and(|part| {
                    link.send(ClientMsg::DoEquipReq(pb::DoEquipReq {
                        obj_id: storage_id,
                        part,
                    }))
                }),
            Action::Buy { npc, .. } | Action::Sell { npc, .. } => {
                self.window_of(npc, link) && self.trade(job, eyes, link)
            }
            Action::RaiseSkill { skill, level } => {
                link.send(ClientMsg::DoUseSkillPointReq(pb::DoUseSkillPointReq {
                    skills: eyes.slots_with(skill, level),
                }))
            }
            Action::ChangeJob { job: to } => job_name(eyes.data(), to)
                .is_some_and(|name| run(job, link, &format!("/npcjob {name}"))),
            Action::Give { item, .. } => {
                // the server gives no more than a stack at once
                let stack = eyes.data().item(item).map_or(1, |p| p.pack_max.max(1));
                let count = job.left.min(stack);
                let line = format!("/ci {item} {count}");
                run(job, link, &line)
            }
            Action::GiveFinished {
                item,
                count,
                finish,
                card,
            } => {
                let known = self.unsure.iter().find(|(a, _)| *a == job.action);
                let known = job.request.or(known.map(|(_, r)| *r));
                let request = known.unwrap_or_else(|| link.new_request());
                job.request = Some(request);
                job.ran = None;
                job.line = spec(eyes.data(), item, count, finish, card)
                    .and_then(|item| link.grant(request, item));
                job.line.is_some()
            }
            Action::Teleport(to) => {
                let to = whole(to);
                let line = format!("/teleport {} {} {}", to.world.0, to.x, to.z);
                (self.heading.is_none() || self.stand(eyes, link)) && run(job, link, &line)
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
            Action::StopExp(_) => run(job, link, "/ExpUpStop"),
        };
        if sent {
            job.sent = Some(now);
            if matches!(
                job.action,
                Action::Attack { .. } | Action::Shoot { .. } | Action::WandAttack { .. }
            ) {
                self.swings_until = now + SWING_TICKS;
            }
            match job.action {
                Action::CastSkill { .. } => self.cast_asked = Some(now + ANSWER_TICKS),
                Action::SitDown => self.sit_asked = Some(now + ANSWER_TICKS),
                _ => {}
            }
        }
    }

    /// The window of `npc` is open; else it is asked for, after another's was closed.
    fn window_of(&mut self, npc: ObjId, link: &Link) -> bool {
        match self.window {
            Window::Open(at) if at == npc => return true,
            Window::Asked(at) if at == npc => {}
            Window::Closed => {
                let ask = pb::OpenShopWndReq { npc_obj_id: npc.0 };
                if link.send(ClientMsg::OpenShopWndReq(ask)) {
                    self.window = Window::Asked(npc);
                }
            }
            _ => self.close(link),
        }
        false
    }

    fn close(&mut self, link: &Link) {
        if link.send(ClientMsg::CloseShopWnd(pb::CloseShopWnd {})) {
            self.window = Window::Closed;
        }
    }

    /// Buys the next stack, or sells. The window is open.
    fn trade(&mut self, job: &mut Job, eyes: &Eyes, link: &Link) -> bool {
        let n = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        match job.action {
            Action::Buy { item, .. } => {
                let Some(ware) = eyes.ware(item) else {
                    job.heard.refused = true;
                    return false;
                };
                let now = eyes.view.tick;
                if self.bought.is_some_and(|t| now < t + BUY_GAP) {
                    return false;
                }
                let count = job.left.min(ware.stack);
                let ok = link.send(ClientMsg::BuyItem(pb::BuyItem {
                    tab: ware.tab,
                    obj_id: ware.obj_id,
                    num: n(count),
                    item_id: item,
                }));
                if ok {
                    self.bought = Some(now);
                }
                ok
            }
            Action::Sell {
                storage_id, count, ..
            } => {
                let Some(b) = eyes.held(storage_id) else {
                    job.heard.refused = true;
                    return false;
                };
                let sold = count.min(b.count);
                job.left = b.count - sold;
                link.send(ClientMsg::SellItem(pb::SellItem {
                    obj_id: storage_id,
                    num: n(sold),
                }))
            }
            _ => false,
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
    ///
    /// **Never while it is stunned**, as retail's client. Until PR 209 such a report made the server forget the stun but not that
    /// the character may do nothing, and the bot stood there until it died (#185). The server keeps the stun now.
    fn stand(&mut self, eyes: &Eyes, link: &mut Link) -> bool {
        if !fresh(eyes) || eyes.view.tick < self.stunned_until {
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
        if eyes.stunned() {
            self.stunned_until = now + STUN_ON;
        }
        for n in notes {
            match *n {
                // in the same world the bot walks on from the new place
                Note::Moved => {
                    self.stop = self.heading.is_some();
                    self.casts_until = 0;
                    self.cast_asked = None;
                }
                Note::Died(id) if id == eyes.view.me.id.0 => {
                    self.casts_until = 0;
                    self.cast_asked = None;
                    self.sit_asked = None;
                }
                Note::NoCast => self.cast_asked = None,
                Note::Motion(0) => self.sit_asked = None,
                // the server has ended the walk
                Note::Cast(until) => {
                    self.heading = None;
                    self.stop = false;
                    self.casts_until = until;
                    self.cast_asked = None;
                }
                Note::Motion(OBJMSG_SITDOWN) => {
                    self.heading = None;
                    self.stop = false;
                    self.sit_asked = None;
                }
                Note::Hit(_) | Note::Shot(_) => self.swings_until = now + SWING_ON,
                Note::Shop(id) if self.window == Window::Asked(ObjId(id)) => {
                    self.window = Window::Open(ObjId(id));
                }
                Note::Got(..) => self.bought = Some(now),
                _ => {}
            }
            for j in &mut self.jobs {
                hear(j, *n, now, data, eyes.view.me.id);
            }
        }
        for j in &mut self.jobs {
            let Some(line) = &j.line else { continue };
            let told = if j.request.is_some() {
                granted(line)
            } else {
                answer(line).map(|a| a.map_or_else(Granted::No, |_| Granted::Yes))
            };
            match told {
                Some(Granted::Yes) => j.ran = Some(now),
                Some(Granted::No(why)) => {
                    j.heard.refused = true;
                    tracing::warn!(target: "ours::bots", bot = %link.name, action = ?j.action, why, "the server refused");
                }
                // asked once more: the same request, so it is not given twice
                Some(Granted::Lost) => j.sent = None,
                None => continue,
            }
            j.line = None;
        }
        for mut j in std::mem::take(&mut self.jobs) {
            self.again(&mut j, now);
            let mut end = None;
            if j.sent.is_none() && !j.heard.done && !j.heard.refused {
                // what had to wait may be done, or impossible, by now
                if !self.held(&j.action, now) && !self.in_line(&j.action) {
                    end = self.at_once(&j.action, eyes);
                }
                if end.is_none() {
                    self.send(&mut j, eyes, link);
                }
            }
            let Some(end) = end.or_else(|| over(&j, eyes)) else {
                self.jobs.push(j);
                continue;
            };
            if let Some(request) = j.request {
                self.unsure.retain(|(_, r)| *r != request);
                if j.ran.is_none() && !j.heard.refused {
                    self.unsure.push((j.action, request));
                }
            }
            if let Action::Attack { target } = j.action {
                self.combo = (end == End::Done).then_some((target, j.swing, now));
            }
            if end != End::Done && j.ran.is_some() && !j.heard.refused {
                tracing::warn!(target: "ours::bots", bot = %link.name, action = ?j.action, "the server ran the line, but nothing came of it");
            }
            if j.action.is_exclusive() && end != End::Done {
                self.stop = self.heading.is_some();
            }
            ended.push(Ended {
                action: j.action,
                end,
            });
        }
        // a bot that sits stands still already, and this would make it stand up
        if self.stop && !eyes.view.me.dead && !eyes.view.me.sitting {
            self.stand(eyes, link);
        }
        let trades = |j: &Job| matches!(j.action, Action::Buy { .. } | Action::Sell { .. });
        if self.window != Window::Closed && !self.jobs.iter().any(trades) {
            self.close(link);
        }
    }

    /// What has to be sent once more: the next stack, and what the server refused while the bot was busy.
    fn again(&self, j: &mut Job, now: u64) {
        let busy = now <= self.swings_until;
        let h = &mut j.heard;
        let finished = matches!(j.action, Action::GiveFinished { .. });
        if h.came > 0 && !h.done && !finished {
            j.left = j.left.saturating_sub(h.came);
            h.came = 0;
            h.done = j.left == 0;
            j.sent = None;
            j.until = now + TRADE_TICKS;
        }
        if std::mem::take(&mut h.no) {
            if busy && !h.text {
                j.sent = None;
            } else {
                h.refused = true;
            }
        }
        if matches!(j.action, Action::Equip { .. } | Action::TakeOff { .. })
            && busy
            && !h.text
            && j.sent.is_some_and(|t| now >= t + AGAIN_TICKS)
        {
            j.sent = None;
        }
    }
}

/// Sends a GM line for `job`.
fn run(job: &mut Job, link: &Link, line: &str) -> bool {
    job.ran = None;
    job.line = link.line(line);
    job.line.is_some()
}

/// The name of a job, as a GM line takes it.
fn job_name(data: &GameData, job: u32) -> Option<&str> {
    let info = data.jobs.info.get(usize::try_from(job).ok()?)?.as_ref()?;
    Some(info.name.as_str()).filter(|n| !n.is_empty())
}

/// `target` is near enough for `action`, a fight action.
fn in_reach(eyes: &Eyes, target: ObjId, action: &Action) -> bool {
    let range = reach(eyes.data(), &eyes.view.me, action);
    range
        .zip(eyes.mover(target))
        .is_some_and(|(range, (at, r))| {
            flat(eyes.fix.pos, at) < stop_distance(eyes.radius, r, range) + SLACK_M
        })
}

/// Whom a skill is cast on, as the web client has it: one that works on or around its caster, on the caster.
fn aim(eyes: &Eyes, skill: u32, target: ObjId) -> ObjId {
    let own = eyes.data().skill(skill).is_some_and(|p| {
        p.use_chance == WUI_NOW || matches!(p.exe_target, EXT_SELFCHGPARAMET | EXT_AROUNDATK)
    });
    if own { eyes.view.me.id } else { target }
}

/// The bot has the skill and can reach whom it is for. MP, FP, the weapon and the cooldown are the server's to judge.
fn castable(eyes: &Eyes, skill: u32, target: ObjId) -> bool {
    let known = eyes.slot(skill).is_some_and(|(_, level)| level > 0);
    let Some(prop) = eyes.data().skill(skill).filter(|_| known) else {
        return false;
    };
    // Two kinds the body cannot do as a player would: a leap to a point of the ground, and a stab that the web client
    // allows only from behind (nobody tells which way a monster looks)
    if prop.use_chance == WUI_TARGETCURSORPTZ || prop.atk_style == AS_BACK {
        return false;
    }
    let target = aim(eyes, skill, target);
    if target == eyes.view.me.id {
        return true;
    }
    // no bot attacks a player
    (prop.evildoing >= 0 || eyes.is_monster(target))
        && in_reach(eyes, target, &Action::CastSkill { skill, target })
}

/// `npc` keeps a shop that takes penya, and is near.
fn serves(eyes: &Eyes, npc: ObjId) -> bool {
    eyes.npc(npc).is_some_and(|n| {
        let near = n.place.distance(eyes.view.me.place);
        near.is_some_and(|d| d < SHOP_M)
            && eyes
                .data()
                .npc(&n.key)
                .is_some_and(|d| d.is_vendor() && d.vendor.vendor_type != 1)
    })
}

/// `npc` sells `item`.
fn sells(eyes: &Eyes, npc: ObjId, item: u32) -> bool {
    serves(eyes, npc)
        && eyes
            .npc(npc)
            .and_then(|n| eyes.data().npc(&n.key))
            .is_some_and(|d| {
                let mut stock = d.vendor.tabs.iter().flat_map(|t| &t.stock);
                stock.any(|e| e.item == item)
            })
}

/// What `note` means for `job`.
fn hear(job: &mut Job, note: Note, now: u64, data: &GameData, me: ObjId) {
    let h = &mut job.heard;
    let sent = job.sent.is_some();
    if let (Action::Teleport(_), Note::Moved) = (&job.action, note) {
        h.moved = sent;
        return;
    }
    // nothing comes of a walk or a swing any more when the bot dies or is put elsewhere
    if job.action.is_exclusive() && (note == Note::Died(me.0) || note == Note::Moved) {
        h.refused = true;
        return;
    }
    match (&job.action, note) {
        // killed by another before the swing landed: so be it
        (Action::Attack { target }, Note::Hit(id) | Note::Died(id)) if target.0 == id => {
            h.done |= sent;
        }
        (
            Action::Shoot { target } | Action::WandAttack { target },
            Note::Shot(id) | Note::Died(id),
        ) if target.0 == id && sent => h.done = true,
        (
            Action::Attack { target }
            | Action::Shoot { target }
            | Action::WandAttack { target }
            | Action::Follow { target, .. },
            Note::Gone(id) | Note::Died(id),
        ) if target.0 == id => {
            h.refused = true;
        }
        // the monster is another player's
        (
            Action::Attack { .. } | Action::Shoot { .. } | Action::WandAttack { .. },
            Note::Text(TID_GAME_PRIORITYMOB),
        ) => h.refused = true,
        (Action::CastSkill { .. }, Note::Cast(until)) if sent => h.cast = Some(until),
        (Action::CastSkill { .. }, Note::NoCast) if sent => h.no = true,
        // it has not begun, and there is nobody left to cast it on
        (Action::CastSkill { target, .. }, Note::Gone(id))
            if target.0 == id && h.cast.is_none() =>
        {
            h.refused = true;
        }
        (Action::SitDown, Note::Motion(OBJMSG_SITDOWN)) if sent => h.done = true,
        (Action::SitDown | Action::StandUp, Note::Motion(0)) if sent => h.no = true,
        (
            Action::Buy { item, .. }
            | Action::Give { item, .. }
            | Action::GiveFinished { item, .. },
            Note::Got(id, n),
        ) if *item == id && sent => {
            h.came += n;
        }
        (
            Action::Buy { .. },
            Note::Text(TID_GAME_LACKMONEY | TID_GAME_LACKSPACE | TID_GAME_SECRETROOM_STORE_BUY),
        )
        | (Action::Sell { .. }, Note::Text(TID_GAME_EQUIPTRADE | TID_GAME_CANNOT_DO_USINGITEM))
        | (Action::RaiseSkill { .. }, Note::Text(TID_RESKILLPOINT_ERROR))
            if sent =>
        {
            h.refused = true;
        }
        (Action::Buy { .. } | Action::Sell { .. }, Note::Text(TID_GAME_TRADELIMITNPC)) => {
            h.refused = true;
        }
        (Action::PickUp { .. }, Note::Got(..) | Note::Gold) => {
            h.got |= match note {
                Note::Got(id, _) => job.kind == Some(id),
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
        (Action::UseItem { .. }, Note::Text(_)) => h.text |= sent,
        (
            Action::Equip { .. } | Action::TakeOff { .. } | Action::CastSkill { .. },
            Note::Text(tid),
        ) => {
            h.text |= sent && refuses(&job.action, tid);
        }
        (Action::Revive, Note::Revived) => h.revived = Some(now),
        (Action::Revive, Note::Moved) if h.revived.is_some() => h.done = true,
        _ => {}
    }
}

/// The text `tid` is one the server refuses `action` with, a cast (`pre_checks`), an `Equip` (`is_equip_able`) or a `TakeOff`. Any other
/// has nothing to do with it: what is told in the middle of a swing can be about the swing, or about the loot.
fn refuses(action: &Action, tid: u32) -> bool {
    match action {
        Action::CastSkill { .. } => matches!(
            tid,
            TID_GAME_DONOTUSEBUFF
                | TID_GAME_NEVERKILLSTOP
                | TID_GAME_NPCBUFF_FAILED
                | TID_GAME_PRIORITYMOB
                | TID_GAME_REQ_DARK
                | TID_GAME_REQFP
                | TID_GAME_REQMP
                | TID_GAME_SKILLWAITTIME
                | TID_GAME_WRONGITEM
                | TID_GMAE_PK_NOT_AREA
                | TID_SKILL_NOTELEWEAPON
                | TID_TIP_NEEDSATTACKITEM
                | TID_TIP_NEEDSKILLITEM
        ),
        Action::Equip { .. } => matches!(
            tid,
            TID_GAME_LACKSPACE | TID_GAME_REQLEVEL | TID_GAME_WRONGJOB | TID_GAME_WRONGSEX
        ),
        Action::TakeOff { .. } => tid == TID_GAME_LACKSPACE,
        _ => false,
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
        Action::CastSkill { .. } => {
            if let Some(until) = h.cast {
                return (now >= until).then_some(End::Done);
            }
        }
        // a hit does it too. Not sent: it still waits to hear whether the bot sits
        Action::StandUp => {
            if !me.sitting && job.sent.is_some() {
                return Some(End::Done);
            }
        }
        Action::Equip { storage_id, part } => match eyes.held(storage_id) {
            Some(b) if b.part == Some(part) => return Some(End::Done),
            Some(b) if !b.worn => {}
            // on another part, or gone
            _ => return Some(End::Refused),
        },
        Action::TakeOff { storage_id } => match eyes.held(storage_id) {
            Some(b) if b.worn => {}
            Some(_) => return Some(End::Done),
            None => return Some(End::Refused),
        },
        Action::Buy { npc, .. } | Action::Sell { npc, .. } => {
            if let Action::Sell { storage_id, .. } = job.action
                && job.sent.is_some()
                && eyes.held(storage_id).map_or(0, |b| b.count) <= job.left
            {
                return Some(End::Done);
            }
            if me.dead || !serves(eyes, npc) {
                return Some(End::Refused);
            }
        }
        Action::RaiseSkill { skill, level } => match eyes.slot(skill) {
            Some((_, l)) if l >= level => return Some(End::Done),
            Some(_) => {}
            // another job
            None => return Some(End::Refused),
        },
        Action::ChangeJob { job } => {
            if me.job == job {
                return Some(End::Done);
            }
        }
        Action::Give { .. } => {
            if ran_dry(job, now) {
                return Some(End::Refused);
            }
        }
        Action::GiveFinished {
            item,
            count,
            finish,
            ..
        } => {
            // Given, and seen. Its message may be missing: it was given at an earlier asking, or the bot came into another
            // world meanwhile, whose first message has the whole bag
            let mut bag = me.bag.iter();
            let there = bag.any(|b| b.item == item && b.finish == finish);
            let told = h.came >= count || job.ran.is_some_and(|t| now > t + SHOWN_TICKS);
            if job.ran.is_some() && there && told {
                return Some(End::Done);
            }
        }
        Action::Teleport(to) => {
            if h.moved {
                let there = me.place.distance(whole(to)).is_some_and(|d| d < PUT_M);
                return Some(if there { End::Done } else { End::Refused });
            }
            if ran_dry(job, now) {
                return Some(End::Refused);
            }
        }
        Action::Attack { .. }
        | Action::Shoot { .. }
        | Action::WandAttack { .. }
        | Action::SitDown
        | Action::UseItem { .. } => {}
    }
    (now > job.until).then_some(if h.text { End::Refused } else { End::TimedOut })
}

/// The line ran, and nothing came of it: the server says no more about a full bag or a place that is not there.
fn ran_dry(job: &Job, now: u64) -> bool {
    job.sent.is_some() && job.ran.is_some_and(|t| now > t + SHOWN_TICKS)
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
    use flyff_common::defs::attribute::{CHS_STUN, DST_CHRSTATE};
    use flyff_common::rt::Reply;
    use flyff_data::props::item::ItemProp;
    use flyff_proto::pb::server_msg::Msg;
    use std::sync::Arc;

    const ME: u32 = 7;

    /// A bot and the game's inbox, without a game: what comes back is up to the test.
    struct Rig {
        eyes: Eyes,
        hands: Hands,
        link: Link,
        inbox: flume::Receiver<GameInput>,
        lines: Vec<(String, Reply<AdminOutput>)>,
        grants: Vec<(GrantBatch, Reply<AdminOutput>)>,
    }

    impl Rig {
        /// It stands at (100, 100) with skill 1 and skill 2 at level 0.
        fn new() -> Self {
            Self::of(GameData::default(), 0)
        }

        /// The same with skill 1 learned: a buff for itself.
        fn caster() -> Self {
            let mut data = GameData::default();
            let buff = ItemProp {
                id: 1,
                evildoing: 1,
                exe_target: EXT_SELFCHGPARAMET,
                ..Default::default()
            };
            let _ = data.skills.insert(1, buff);
            Self::of(data, 1)
        }

        fn of(data: GameData, level: u32) -> Self {
            let skill = |skill_id| pb::Skill {
                skill_id,
                level: if skill_id == 1 { level } else { 0 },
            };
            let spawn = pb::SpawnSelf {
                obj: Some(pb::ObjCommon {
                    pos: Some(vec3(Vec3::new(100.0, 0.0, 100.0))),
                    ..Default::default()
                }),
                mover: Some(pb::MoverCommon {
                    hp: 100,
                    ..Default::default()
                }),
                player: Some(Default::default()),
                self_: Some(pb::PlayerSelf {
                    job_skills: vec![skill(1), skill(u32::MAX), skill(2)],
                    skill_point: 9,
                    ..Default::default()
                }),
                ..Default::default()
            };
            let none = (None, None);
            let eyes = Eyes::new(Arc::new(data), none, WorldId(1), 1, ME, &spawn).unwrap();
            let (game, inbox) = flume::unbounded();
            Self {
                eyes,
                hands: Hands::default(),
                link: Link {
                    game,
                    session: SessionId(1),
                    character: CharacterId(5),
                    name: "Rig".to_owned(),
                    seq: 0,
                    grants: 0,
                },
                inbox,
                lines: Vec::new(),
                grants: Vec::new(),
            }
        }

        fn take(&mut self, action: Action) -> Vec<End> {
            let mut ended = Vec::new();
            self.hands
                .take(action, &self.eyes, &mut self.link, &mut ended);
            ended.iter().map(|e| e.end).collect()
        }

        /// The next tick, with what the server told in it.
        fn tick(&mut self, told: Vec<Msg>) -> Vec<Ended> {
            let tick = self.eyes.view.tick + 1;
            for m in told {
                self.eyes.fold(tick, ME, m);
            }
            self.eyes.look(tick, tick * FRAMES_PER_TICK);
            let notes = self.eyes.take_notes();
            let mut ended = Vec::new();
            let data = GameData::default();
            self.hands
                .tick(&notes, &data, &self.eyes, &mut self.link, &mut ended);
            ended
        }

        /// Ticks in silence until something ends, and how long that took.
        fn wait(&mut self) -> (u64, Vec<Ended>) {
            let from = self.eyes.view.tick;
            loop {
                let ended = self.tick(vec![]);
                let took = self.eyes.view.tick - from;
                if !ended.is_empty() {
                    return (took, ended);
                }
                assert!(took < 1000, "never ended");
            }
        }

        /// What was sent since the last call. GM lines wait in `lines` for their answer.
        fn sent(&mut self) -> Vec<ClientMsg> {
            let mut out = Vec::new();
            for m in self.inbox.drain() {
                match m {
                    GameInput::Client { msg, .. } => out.push(msg),
                    GameInput::Admin {
                        cmd: AdminCmd::RunLine { line, as_character },
                        reply,
                        ..
                    } => {
                        assert_eq!(as_character.as_deref(), Some("Rig"));
                        self.lines.push((line, reply));
                    }
                    GameInput::Admin {
                        cmd: AdminCmd::GrantBatch(batch),
                        reply,
                        ..
                    } => self.grants.push((batch, reply)),
                    _ => panic!("something else was sent"),
                }
            }
            out
        }

        fn motions(&mut self) -> Vec<u32> {
            let motion = |m| match m {
                ClientMsg::MotionReq(m) => m.obj_msg,
                other => panic!("{other:?}"),
            };
            self.sent().into_iter().map(motion).collect()
        }
    }

    fn motion(obj_msg: u32) -> Msg {
        Msg::MotionNtf(pb::MotionNtf {
            obj_msg,
            server_frame: 0,
        })
    }

    fn only(action: Action, end: End) -> Vec<Ended> {
        vec![Ended { action, end }]
    }

    fn place(x: f32, z: f32) -> Place {
        Place {
            world: WorldId(1),
            x,
            z,
        }
    }

    /// The server never answers: each action still ends, once, and nothing is left of it.
    #[test]
    fn what_is_never_answered_ends_at_its_time_limit() {
        let raise = Action::RaiseSkill { skill: 1, level: 1 };
        let put = Action::Teleport(place(50.0, 60.0));
        for (action, ticks) in [
            (Action::SitDown, SWING_ON + ANSWER_TICKS),
            (raise, ANSWER_TICKS),
            (put, REVIVE_TICKS),
        ] {
            let mut rig = Rig::new();
            assert_eq!(rig.take(action), []);
            assert_eq!(rig.wait(), (ticks + 1, only(action, End::TimedOut)));
            assert_eq!(rig.hands.pending().count(), 0);
            for _ in 0..100 {
                assert_eq!(rig.tick(vec![]), [], "{action:?} ended twice");
            }
        }
    }

    /// Sitting down in the middle of a swing: the server says no, and the body asks again until the swing is over.
    #[test]
    fn a_refusal_in_the_middle_of_a_swing_is_not_the_end() {
        let mut rig = Rig::new();
        rig.hands.swings_until = rig.eyes.view.tick + 2;
        rig.take(Action::SitDown);
        assert_eq!(rig.motions(), [OBJMSG_SITDOWN]);
        assert_eq!(rig.tick(vec![motion(0)]), []);
        assert_eq!(rig.motions(), [OBJMSG_SITDOWN], "not asked again");
        assert_eq!(rig.tick(vec![]), []);
        // the swing is over by now, so this no is meant
        let ended = rig.tick(vec![motion(0)]);
        assert_eq!(ended, only(Action::SitDown, End::Refused));
        assert_eq!(rig.motions(), [0; 0]);
    }

    /// A walking bot is stunned for a second. It reports nothing in that time, as retail's client (see `stand`).
    #[test]
    fn a_stunned_bot_sends_nothing_that_moves_it() {
        let mut rig = Rig::new();
        // a tick in which the body also knows where it is
        let tick = |rig: &mut Rig, told| {
            rig.eyes.fix.tick = rig.eyes.view.tick + 1;
            rig.tick(told);
        };
        let walk = |x| Action::Walk { x, z: 100.0 };
        rig.take(walk(120.0));
        tick(&mut rig, vec![]);
        assert_eq!(rig.sent().len(), 1, "it does not walk");
        let stun = pb::SetStun { duration_ms: 1000 };
        tick(&mut rig, vec![Msg::SetStun(stun)]);
        // its walk has just come to nothing, so it is to stand still; and it is told to do something else
        rig.hands.stop = true;
        rig.take(Action::SitDown);
        let mut quiet = 0;
        while rig.sent().is_empty() {
            quiet += 1;
            tick(&mut rig, vec![]);
            assert!(quiet < 100, "it never goes on");
        }
        assert!((15..=15 + STUN_ON + 1).contains(&quiet), "{quiet} ticks");

        // a skill's stun lasts for as long as its buff, whatever was said
        let mut data = GameData::default();
        let mut skill = ItemProp {
            id: 3,
            ..Default::default()
        };
        (skill.dest_param[0], skill.adj_param_val[0]) = (DST_CHRSTATE, CHS_STUN as i32);
        let _ = data.skills.insert(3, skill);
        let mut rig = Rig::of(data, 0);
        let on = pb::SetSkillState {
            target: ME,
            buff_type: 1,
            buff_id: 3,
            level: 1,
            total_ms: 1000,
        };
        tick(&mut rig, vec![Msg::SetSkillState(on), Msg::SetStun(stun)]);
        // nor does it use or put on anything: the server allows neither
        for storage_id in [1, 2] {
            let b = crate::types::BagItem {
                storage_id,
                item: 9,
                count: 1,
                worn: false,
                part: None,
                finish: Finish::default(),
            };
            rig.eyes.give(b);
        }
        let part = 10;
        rig.take(walk(120.0));
        rig.take(Action::UseItem { storage_id: 1 });
        rig.take(Action::Equip {
            storage_id: 2,
            part,
        });
        for _ in 0..25 {
            tick(&mut rig, vec![]);
            assert!(rig.sent().is_empty(), "the buff is still there");
        }
        let off = pb::RemoveSkillInfluence {
            buff_type: 1,
            buff_id: 3,
        };
        tick(&mut rig, vec![Msg::RemoveSkillInfluence(off)]);
        for _ in 0..=STUN_ON {
            tick(&mut rig, vec![]);
        }
        assert_eq!(rig.sent().len(), 3, "it never goes on");
    }

    /// The server tells the start of a cast only. What it would lose or refuse meanwhile is sent when the cast is over.
    #[test]
    fn what_a_cast_does_not_allow_waits_until_it_is_over() {
        let mut rig = Rig::new();
        let cast = pb::UseSkillNtf {
            skill_id: 1,
            casting_time: 1,
            server_frame: 8,
            ani_speed: 1.0,
            ..Default::default()
        };
        rig.tick(vec![Msg::UseSkillNtf(cast)]);
        // no animation is known here: the longest one of a melee skill, from frame 8 on
        let over = 2 + (MELEE_FRAMES + 2) / FRAMES_PER_TICK + 1;
        assert_eq!(rig.take(Action::SitDown), []);
        while rig.eyes.view.tick < over - 1 {
            assert_eq!(rig.tick(vec![]), []);
            assert_eq!(rig.motions(), [0; 0], "tick {}", rig.eyes.view.tick);
        }
        rig.tick(vec![]);
        assert_eq!(rig.motions(), [OBJMSG_SITDOWN]);
        // its own time begins now
        let ended = rig.tick(vec![motion(OBJMSG_SITDOWN)]);
        assert_eq!(ended, only(Action::SitDown, End::Done));
    }
    const MELEE_FRAMES: u64 = 136;

    fn cast_begins() -> Msg {
        Msg::UseSkillNtf(pb::UseSkillNtf {
            skill_id: 1,
            casting_time: 1,
            server_frame: 8,
            ani_speed: 1.0,
            ..Default::default()
        })
    }

    /// Asked for after a cast that the server has not announced yet: sent now, the cast would swallow it.
    #[test]
    fn what_comes_after_an_unanswered_cast_waits_too() {
        let cast = Action::CastSkill {
            skill: 1,
            target: ObjId(ME),
        };
        let asked = |rig: &mut Rig| {
            assert_eq!(rig.take(cast), []);
            let sent = rig.sent();
            assert!(matches!(sent[..], [ClientMsg::UseSkillReq(_)]), "{sent:?}");
            assert_eq!(rig.take(Action::SitDown), [End::Replaced]);
            assert_eq!(rig.motions(), [0; 0], "sent before the answer");
        };
        // it begins
        let mut rig = Rig::caster();
        asked(&mut rig);
        assert_eq!(rig.tick(vec![cast_begins()]), []);
        assert_eq!(rig.motions(), [0; 0], "sent into the cast");
        while rig.eyes.view.tick < rig.hands.casts_until {
            assert_eq!(rig.motions(), [0; 0], "tick {}", rig.eyes.view.tick);
            assert_eq!(rig.tick(vec![]), []);
        }
        assert_eq!(rig.motions(), [OBJMSG_SITDOWN], "lost");
        // it does not
        let mut rig = Rig::caster();
        asked(&mut rig);
        rig.tick(vec![Msg::ClearUseSkill(pb::ClearUseSkill {})]);
        assert_eq!(rig.motions(), [OBJMSG_SITDOWN], "not sent after the no");
        // nobody says
        let mut rig = Rig::caster();
        asked(&mut rig);
        for _ in 0..ANSWER_TICKS {
            rig.tick(vec![]);
        }
        assert_eq!(rig.motions(), [OBJMSG_SITDOWN], "it waits for good");
    }

    /// Up again before the server has said that the bot sits.
    #[test]
    fn a_stand_up_right_after_a_sit_down_makes_it_stand() {
        let mut rig = Rig::new();
        rig.take(Action::SitDown);
        assert_eq!(rig.take(Action::StandUp), [End::Replaced]);
        assert_eq!(rig.motions(), [OBJMSG_SITDOWN]);
        assert_eq!(rig.tick(vec![]), [], "over before the answer");
        assert_eq!(rig.tick(vec![motion(OBJMSG_SITDOWN)]), []);
        assert_eq!(rig.motions(), [OBJMSG_STANDUP], "it stays seated");
        rig.tick(vec![motion(OBJMSG_STANDUP)]);
        assert_eq!(rig.wait().1, only(Action::StandUp, End::Done));
        // refused, so it stands already
        let mut rig = Rig::new();
        rig.take(Action::SitDown);
        rig.take(Action::StandUp);
        let ended = rig.tick(vec![motion(0)]);
        assert_eq!(ended, only(Action::StandUp, End::Done));
    }

    /// In the middle of a swing the server says no to a cast without a reason. A text about something else is none.
    #[test]
    fn only_a_text_about_it_is_a_refusal() {
        let cast = Action::CastSkill {
            skill: 1,
            target: ObjId(ME),
        };
        let equip = Action::Equip {
            storage_id: 3,
            part: 10,
        };
        for (tid, no) in [
            (TID_GAME_PRIORITYITEMPER, false),
            (TID_GAME_LACKSPACE, false),
            (TID_GAME_REQMP, true),
            (TID_GAME_SKILLWAITTIME, true),
        ] {
            assert_eq!(refuses(&cast, tid), no, "a cast, {tid}");
        }
        for (tid, no) in [
            (TID_GAME_PRIORITYITEMPER, false),
            (TID_GAME_REQMP, false),
            (TID_GAME_LACKSPACE, true),
            (TID_GAME_REQLEVEL, true),
        ] {
            assert_eq!(refuses(&equip, tid), no, "an equip, {tid}");
        }
        // and what comes of it while a swing is still on: asked again, or over
        let hands = Hands {
            swings_until: 20,
            ..Hands::default()
        };
        for (tid, no) in [(TID_GAME_PRIORITYITEMPER, false), (TID_GAME_REQMP, true)] {
            let mut job = sent_job(cast, 10);
            for note in [Note::Text(tid), Note::NoCast] {
                hear(&mut job, note, 11, &GameData::default(), ObjId(ME));
            }
            hands.again(&mut job, 11);
            assert_eq!((job.heard.refused, job.sent.is_none()), (no, !no), "{tid}");
        }
        let mut job = sent_job(equip, 10);
        hear(
            &mut job,
            Note::Text(TID_GAME_PRIORITYITEMPER),
            11,
            &GameData::default(),
            ObjId(ME),
        );
        hands.again(&mut job, 10 + AGAIN_TICKS);
        assert!(job.sent.is_none(), "the equip is not asked again");
    }

    fn sent_job(action: Action, now: u64) -> Job {
        Job {
            action,
            kind: None,
            sent: Some(now),
            until: now + 45,
            heard: Heard::default(),
            stats: Stats::default(),
            line: None,
            ran: None,
            swing: OBJMSG_ATK1,
            left: 0,
            request: None,
        }
    }

    #[test]
    fn a_sitting_bot_moves_only_after_it_stood_up_or_was_hit() {
        let walk = Action::Walk { x: 105.0, z: 100.0 };
        let hit = |damage| {
            Msg::Damage(pb::Damage {
                attacker: 99,
                damage,
                hp_after: 50,
                ..Default::default()
            })
        };
        let mut rig = Rig::new();
        rig.take(Action::SitDown);
        rig.tick(vec![motion(OBJMSG_SITDOWN)]);
        assert!(rig.eyes.view.me.sitting);
        assert_eq!(rig.take(Action::SitDown), [End::Done]);
        assert_eq!(rig.take(walk), [End::Refused]);
        rig.tick(vec![hit(0)]);
        assert!(rig.eyes.view.me.sitting, "a miss made it stand up");
        rig.tick(vec![hit(5)]);
        assert!(!rig.eyes.view.me.sitting, "a hit did not");
        rig.sent();
        // and by itself: it takes a while
        rig.tick(vec![motion(OBJMSG_SITDOWN)]);
        assert_eq!(rig.take(Action::StandUp), []);
        assert_eq!(rig.tick(vec![motion(OBJMSG_STANDUP)]), []);
        assert!(rig.eyes.view.me.sitting, "still on its way up");
        assert_eq!(rig.wait(), (24, only(Action::StandUp, End::Done)));
        assert_eq!(rig.take(walk), []);
    }

    /// Each request names all skills, so the second one is made from what came of the first.
    #[test]
    fn skills_are_raised_one_after_the_other() {
        let table = |a, b| {
            let of = |skill_id, level| pb::Skill { skill_id, level };
            vec![of(1, a), of(u32::MAX, 0), of(2, b)]
        };
        let (one, two) = (
            Action::RaiseSkill { skill: 1, level: 3 },
            Action::RaiseSkill { skill: 2, level: 1 },
        );
        let mut rig = Rig::new();
        assert_eq!(
            rig.take(Action::RaiseSkill { skill: 5, level: 1 }),
            [End::Refused]
        );
        rig.take(one);
        rig.take(two);
        let plans = |rig: &mut Rig| -> Vec<Vec<pb::Skill>> {
            let plan = |m| match m {
                ClientMsg::DoUseSkillPointReq(r) => r.skills,
                other => panic!("{other:?}"),
            };
            rig.sent().into_iter().map(plan).collect()
        };
        assert_eq!(plans(&mut rig), [table(3, 0)]);
        let told = Msg::DoUseSkillPointNtf(pb::DoUseSkillPointNtf {
            skills: table(3, 0),
            skill_point: 4,
        });
        assert_eq!(rig.tick(vec![told]), only(one, End::Done));
        assert_eq!(rig.eyes.view.me.skill_points, 4);
        assert_eq!(plans(&mut rig), [table(3, 1)]);
        let no = Msg::DefinedText(pb::DefinedText {
            tid: TID_RESKILLPOINT_ERROR.cast_signed(),
            ..Default::default()
        });
        assert_eq!(rig.tick(vec![no]), only(two, End::Refused));
    }

    const RING: u32 = 40;

    /// A bot in a world with one ring, and what it asks for.
    fn for_a_ring() -> (Rig, Action) {
        let mut data = GameData::default();
        let ring = ItemProp {
            id: RING,
            pack_max: 1,
            charged: -1,
            ..Default::default()
        };
        let _ = data.items.insert(RING, ring);
        let action = Action::GiveFinished {
            item: RING,
            count: 1,
            finish: plus(4),
            card: 0,
        };
        (Rig::of(data, 0), action)
    }

    fn plus(upgrade: u8) -> Finish {
        Finish {
            upgrade,
            ..Finish::default()
        }
    }

    /// The server puts a ring `+upgrade` into the bag.
    fn a_ring(storage_id: u32, upgrade: i32) -> Msg {
        Msg::CreateItem(Box::new(pb::CreateItem {
            item_type: 0,
            item: Some(pb::ItemElem {
                item_id: RING,
                ability_option: upgrade,
                ..Default::default()
            }),
            obj_ids: vec![storage_id],
            nums: vec![1],
        }))
    }

    fn says(batch: &GrantBatch, outcome: GrantOutcome) -> AdminOutput {
        use flyff_game::admin::actions::grants::{GrantedReport, RecipientResult};
        AdminOutput::Granted(GrantedReport {
            request_id: batch.request_id,
            per_recipient: vec![RecipientResult {
                character: CharacterId(5),
                outcome,
            }],
            replayed: false,
        })
    }

    fn delivered(batch: &GrantBatch) -> AdminOutput {
        let (serials, gold) = (vec![1], 0);
        says(batch, GrantOutcome::Delivered { serials, gold })
    }

    /// Takes the one grant that was sent since the last call.
    fn one_grant(rig: &mut Rig) -> (GrantBatch, Reply<AdminOutput>) {
        assert!(rig.sent().is_empty());
        assert_eq!(rig.grants.len(), 1, "grants sent");
        rig.grants.pop().unwrap()
    }

    #[test]
    fn a_finished_item_is_done_when_the_server_said_so_and_it_is_in_the_bag() {
        let (mut rig, ring) = for_a_ring();
        assert_eq!(rig.take(ring), []);
        let (batch, reply) = one_grant(&mut rig);
        assert_eq!(batch.mode, GrantMode::Direct);
        let [to] = &batch.grants[..] else {
            panic!("{batch:?}")
        };
        assert_eq!((to.character, to.gold), (CharacterId(5), 0));
        let expected = ItemSpec {
            item_id: RING,
            count: 1,
            upgrade: 4,
            keep_until: KeepUntil::None,
            ..Default::default()
        };
        assert_eq!(to.items, [expected]);
        // it has the item, and no answer; one of another finish is no reason either
        assert_eq!(rig.tick(vec![a_ring(1, 4), a_ring(2, 0)]), []);
        let _ = reply.send(delivered(&batch));
        assert_eq!(rig.tick(vec![]), only(ring, End::Done));

        // the other way round, with an equal one in the bag from before: it waits for the new one
        rig.take(ring);
        let (batch, reply) = one_grant(&mut rig);
        let _ = reply.send(delivered(&batch));
        assert_eq!(rig.tick(vec![]), []);
        assert_eq!(rig.tick(vec![a_ring(3, 4)]), only(ring, End::Done));
        assert!(rig.sent().is_empty() && rig.grants.is_empty(), "twice");

        // delivered, and only the plain one is there
        let (mut rig, ring) = for_a_ring();
        rig.take(ring);
        let (batch, reply) = one_grant(&mut rig);
        let _ = reply.send(delivered(&batch));
        assert_eq!(rig.tick(vec![a_ring(1, 0)]), []);
        assert_eq!(rig.wait().1, only(ring, End::TimedOut));
    }

    #[test]
    fn a_grant_that_nobody_answered_is_the_same_request_again() {
        let (mut rig, ring) = for_a_ring();
        rig.take(ring);
        let (first, kept) = one_grant(&mut rig);
        assert_eq!(rig.wait(), (LINE_TICKS + 1, only(ring, End::TimedOut)));
        // another one in between is another request
        let Action::GiveFinished {
            item, count, card, ..
        } = ring
        else {
            unreachable!()
        };
        let other = Action::GiveFinished {
            item,
            count,
            finish: plus(5),
            card,
        };
        rig.take(other);
        let (second, reply) = one_grant(&mut rig);
        assert_ne!(first.request_id, second.request_id);
        let _ = reply.send(delivered(&second));
        assert_eq!(rig.tick(vec![a_ring(1, 5)]), only(other, End::Done));
        // It was given late, and nobody was told. The server says so when it is asked again
        rig.tick(vec![a_ring(2, 4)]);
        rig.take(ring);
        let (again, reply) = one_grant(&mut rig);
        assert_eq!(again, first);
        let _ = reply.send(delivered(&again));
        assert_eq!(rig.wait().1, only(ring, End::Done));
        // answered: whoever asks now wants one more
        rig.take(ring);
        let (more, _reply) = one_grant(&mut rig);
        assert_ne!(more.request_id, first.request_id);
        drop(kept);
    }

    #[test]
    fn a_grant_whose_answer_is_lost_is_asked_again_at_once() {
        let (mut rig, ring) = for_a_ring();
        rig.take(ring);
        let (first, reply) = one_grant(&mut rig);
        drop(reply);
        assert_eq!(rig.tick(vec![]), []);
        let (again, reply) = one_grant(&mut rig);
        assert_eq!(again, first);
        let _ = reply.send(delivered(&again));
        assert_eq!(rig.tick(vec![a_ring(1, 4)]), only(ring, End::Done));
    }

    #[test]
    fn a_grant_the_server_refuses_gives_nothing() {
        use flyff_game::admin::{AdminErrorCode, AdminFailure};
        let (mut rig, ring) = for_a_ring();
        rig.take(ring);
        let (batch, reply) = one_grant(&mut rig);
        let full = AdminFailure {
            code: AdminErrorCode::NoSpace,
            message: String::new(),
        };
        let _ = reply.send(says(&batch, GrantOutcome::Failed(full)));
        assert_eq!(rig.tick(vec![]), only(ring, End::Refused));
        // these are not even asked for
        for (item, count, cards) in [(RING, 0, 0), (9, 1, 0), (RING, 70_000, 0), (RING, 1, 2)] {
            let finish = Finish {
                cards,
                ..Finish::default()
            };
            let no = Action::GiveFinished {
                item,
                count,
                finish,
                card: 0,
            };
            assert_eq!(rig.take(no), [End::Refused], "{no:?}");
        }
        assert!(rig.sent().is_empty() && rig.grants.is_empty());
    }

    /// One after the other with the other gifts: each is told by what comes into the bag.
    #[test]
    fn finished_items_wait_for_their_turn() {
        let (mut rig, ring) = for_a_ring();
        rig.take(Action::Give {
            item: RING,
            count: 1,
        });
        rig.take(ring);
        assert!(rig.sent().is_empty());
        assert_eq!((rig.lines.len(), rig.grants.len()), (1, 0));
        rig.tick(vec![a_ring(1, 0)]);
        one_grant(&mut rig);
    }

    #[test]
    fn a_teleport_is_told_by_where_the_bot_is() {
        let put = Action::Teleport(place(50.4, 59.6));
        let to = |x, z| {
            Msg::SetPos(pb::SetPos {
                pos: Some(vec3(Vec3::new(x, 0.0, z))),
                ..Default::default()
            })
        };
        let ok = || AdminOutput::Lines(Vec::new());
        for (told, answer, end) in [
            (vec![to(50.0, 60.0)], ok(), Some(End::Done)),
            (vec![to(150.0, 60.0)], ok(), Some(End::Refused)),
            (
                vec![],
                AdminOutput::Error("no".to_owned()),
                Some(End::Refused),
            ),
            // it ran, and moved nobody
            (vec![], ok(), None),
        ] {
            let mut rig = Rig::new();
            rig.take(put);
            assert!(rig.sent().is_empty());
            let (line, reply) = rig.lines.pop().unwrap();
            assert_eq!(line, "/teleport 1 50 60");
            let _ = reply.send(answer);
            let ended = rig.tick(told);
            match end {
                Some(end) => assert_eq!(ended, only(put, end)),
                None => {
                    assert_eq!(ended, []);
                    assert_eq!(rig.wait(), (SHOWN_TICKS + 1, only(put, End::Refused)));
                }
            }
        }
        // a place without ground
        assert_eq!(
            Rig::new().take(Action::Teleport(place(0.2, 60.0))),
            [End::Refused]
        );
    }

    #[test]
    fn the_combo_grows_with_the_level() {
        let combo = |level, yoyo| {
            let mut last = 0;
            [(); 5].map(|()| {
                last = next_swing(last, level, yoyo);
                last - OBJMSG_ATK1 + 1
            })
        };
        assert_eq!(combo(1, false), [1, 1, 1, 1, 1]);
        assert_eq!(combo(2, false), [1, 2, 1, 2, 1]);
        assert_eq!(combo(8, false), [1, 2, 3, 1, 2]);
        assert_eq!(combo(12, false), [1, 2, 3, 4, 1]);
        assert_eq!(combo(120, true), [1, 2, 1, 2, 1]);
    }
}
