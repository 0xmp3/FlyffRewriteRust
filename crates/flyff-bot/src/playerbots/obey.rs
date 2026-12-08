//! What a bot does with what is said and offered to it (session 47): the chat commands ([`super::talk`]) and the requests of the
//! player menu (alt + right click): trade and duel. The party invitation of the menu is [`super::brain`]'s (the level bands).
//!
//! - **Commands** act at once (a heal, a buff, a walk, an invitation) or set a standing order in party mode
//!   ([`super::party::PartyMind`]: stay, follow, the pulled monster). Heal, buff and rez also work for a player outside the party
//!   (a Ringmaster asked for a buff by a stranger gives it); the party orders need the party.
//! - **Trades** are answered by personality: a party member always, else a noob always, a casual mostly, a pro seldom. The bot
//!   puts nothing in (selling buffs is the Full Assist's later work); it presses OK after the player did and confirms, so a
//!   player can give it things. It cancels when nothing happens for [`TRADE_HOLD_FRAMES`].
//! - **Duels** (outside parties only: the server refuses a solo duel when either side is in a party, `DPSrvr.cpp`
//!   `OnDuelRequest`) are answered by personality, level and HP; an accepted duel is fought to its end.

use super::brain::{BUFF_GAP_FRAMES, BrainStats, Wits, band_decide, bump, fight, support};
use super::names::{Kind, Personality};
use super::party::{PartyMind, in_party};
use super::talk::{Answer, Cmd, Heard, Via, line, reply};
use crate::bot::actions::combat::{MonsterView, dist, monsters_in_view};
use crate::bot::trade::{EndKind, Request};
use crate::bot::{Bot, BotError, BotErrorKind, WalkMode};
use flyff_sim::num::Vec3;

/// A trade the player does nothing in is cancelled after this (90 s).
pub const TRADE_HOLD_FRAMES: u64 = 60 * 90;
/// A duel is fought at most this long (3 minutes).
const DUEL_FRAMES: u64 = 60 * 180;
/// `SetDuel` state of the countdown (`STATE_COUNTDOWN` of the server's duel module) ...
const DUEL_COUNTDOWN: i32 = 104;
/// ... and the result flags of `DuelStart` to the winner and the loser.
const DUEL_WON: i32 = 3;
/// An "attack" without a monster of the speaker's takes the nearest one this close to the speaker; "attack <name>" the nearest
/// of that name this close to the bot or the speaker (the user's first try, 2026-12-09: 15 m found nothing).
const PULL_NEAR_M: f32 = 30.0;
/// At most this many casts for one "buff" order.
const MAX_ORDER_BUFFS: usize = 10;

/// What the bot read this round.
pub struct Heeded {
    /// Commands, oldest first.
    pub heard: Vec<Heard>,
    /// The newest trade request.
    pub trade: Option<Request>,
    /// The newest duel request `(seq, frame, src, dst)`.
    pub duel: Option<(u64, u64, u32, u32)>,
}

/// Reads what came since the last look and marks it read ([`Bot::note_talk_seen`]).
pub fn heed(b: &mut Bot) -> Heeded {
    let after = b.talk_seen();
    let out = Heeded {
        heard: super::talk::heard(b, after),
        trade: b.trade.requests.last().filter(|r| r.seq > after).cloned(),
        duel: b.duel.requests.last().filter(|r| r.0 > after).copied(),
    };
    b.note_talk_seen();
    out
}

impl Heeded {
    /// Nothing came.
    pub fn is_empty(&self) -> bool {
        self.heard.is_empty() && self.trade.is_none() && self.duel.is_none()
    }
}

/// The speaker in view: `(object, character id, position)`.
fn speaker(b: &Bot, h: &Heard) -> Option<(u32, u32, Vec3)> {
    b.players_in_view()
        .into_iter()
        .find(|p| {
            p.name.eq_ignore_ascii_case(&h.from)
                || (h.from_obj != 0 && p.obj == h.from_obj)
                || (h.from_id != 0 && p.id_player == h.from_id)
        })
        .and_then(|p| b.world().pos_of(p.obj).map(|at| (p.obj, p.id_player, at)))
}

/// A monster an order may send the bot at: killable, a real level, not a collector's catcher. Giants and bosses too: the player
/// asked (the solo brain's [`huntable`] leaves them alone).
fn orderable(m: &MonsterView) -> bool {
    m.killable && (1..=200).contains(&m.level) && !super::hunting::is_left_alone_class(m.class)
}

/// The monster for "attack": by name (`arg`, a part of the name: the nearest such to the speaker), else the one the speaker
/// `obj` hit last (within 5 s), else the nearest one within [`PULL_NEAR_M`] of the speaker at `at`. The bot cannot see the
/// speaker's selection: the server does not send a player's target to others.
fn attack_target(b: &Bot, obj: u32, at: Vec3, arg: Option<&str>, w: &Wits<'_>) -> Option<u32> {
    let now = b.frame();
    let seen = monsters_in_view(b);
    let here = b.pos().unwrap_or(at);
    let near = |m: &MonsterView| dist(m.pos, at) < PULL_NEAR_M || dist(m.pos, here) < PULL_NEAR_M;
    if let Some(name) = arg {
        return seen
            .iter()
            .filter(|m| {
                orderable(m)
                    && near(m)
                    && w.table
                        .name_of(m.prop)
                        .is_some_and(|n| n.to_lowercase().contains(name))
            })
            .min_by(|a, c| dist(a.pos, at).total_cmp(&dist(c.pos, at)))
            .map(|m| m.id);
    }
    let hit = b
        .fight()
        .others
        .iter()
        .filter(|(_, (a, when))| *a == obj && when + 300 > now)
        .max_by_key(|(_, (_, when))| *when)
        .map(|(m, _)| *m)
        .filter(|m| seen.iter().any(|v| v.id == *m));
    hit.or_else(|| {
        seen.iter()
            .filter(|m| orderable(m) && dist(m.pos, at) < PULL_NEAR_M)
            .min_by(|a, c| dist(a.pos, at).total_cmp(&dist(c.pos, at)))
            .map(|m| m.id)
    })
}

/// What an order makes the bot do after its answer.
enum Act {
    Nothing,
    Walk(Vec3),
    Casts(Vec<(u32, u32)>),
    Leave,
}

/// Carries out one command.
#[allow(clippy::too_many_arguments)]
pub async fn obey(
    b: &mut Bot,
    h: &Heard,
    w: &Wits<'_>,
    party: &mut PartyMind,
    p: &Personality,
    level: u32,
    refused: &mut super::skills::Refusals,
    stats: &BrainStats,
    seed: u32,
) -> Result<(), BotError> {
    bump(&stats.commands);
    let in_pt = in_party(b);
    let members: Vec<u32> = b
        .party()
        .party
        .as_ref()
        .map(|p| p.members.clone())
        .unwrap_or_default();
    let who = speaker(b, h);
    let from_id = if h.from_id != 0 {
        h.from_id
    } else {
        who.map_or(0, |(_, id, _)| id)
    };
    let member = in_pt && (h.via == Via::Party || members.contains(&from_id));
    let sup = support(b, p, level, refused);
    tracing::debug!(target: "playerbots", "{} hears {:?} from {} ({:?})", b.me().name, h.cmd, h.from, h.via);
    let (answer, act): (Option<Answer>, Act) = match h.cmd {
        // `inv` asks the bot to invite: never in party chat (the speaker is in the party already)
        Cmd::Invite if h.via == Via::Party => (None, Act::Nothing),
        Cmd::Invite if in_pt => (Some(Answer::InParty), Act::Nothing),
        Cmd::Invite if from_id == 0 => (Some(Answer::CantSee), Act::Nothing),
        Cmd::Invite => match band_decide(b, from_id, b.player_level(from_id), w, false) {
            Err(why) => {
                bump(&stats.party_declines);
                let text = super::band::decline_line(why, seed);
                reply(b, h, text).await?;
                return Ok(());
            }
            Ok(_) => {
                let r = b.party_invite(from_id, false).await?;
                if r.refused.is_some() {
                    (Some(Answer::YouInParty), Act::Nothing)
                } else {
                    party.hand_lead_to(from_id, b.frame());
                    (Some(Answer::Ok(Cmd::Invite)), Act::Nothing)
                }
            }
        },
        Cmd::Leave if !in_pt => (Some(Answer::NoParty), Act::Nothing),
        Cmd::Leave => (Some(Answer::Ok(Cmd::Leave)), Act::Leave),
        Cmd::Follow | Cmd::Stay | Cmd::Attack | Cmd::Come if !member => {
            (Some(Answer::NotInParty), Act::Nothing)
        }
        Cmd::Follow => {
            party.follow();
            (Some(Answer::Ok(Cmd::Follow)), Act::Nothing)
        }
        Cmd::Stay => {
            match b.pos() {
                Some(here) => party.stay(here),
                None => party.follow(),
            }
            (Some(Answer::Ok(Cmd::Stay)), Act::Nothing)
        }
        Cmd::Come => {
            party.follow();
            match who {
                Some((_, _, at)) => (Some(Answer::Ok(Cmd::Come)), Act::Walk(at)),
                None => (Some(Answer::CantSee), Act::Nothing),
            }
        }
        Cmd::Attack if sup.pacifist() => (Some(Answer::Support), Act::Nothing),
        Cmd::Attack => {
            match who.and_then(|(obj, _, at)| attack_target(b, obj, at, h.arg.as_deref(), w)) {
                Some(m) => {
                    party.pull(m, b.frame());
                    (Some(Answer::Ok(Cmd::Attack)), Act::Nothing)
                }
                None if who.is_none() => (Some(Answer::CantSee), Act::Nothing),
                None => (Some(Answer::NoTarget), Act::Nothing),
            }
        }
        Cmd::Heal => match (super::skills::heal_skill(b, refused), who) {
            _ if !sup.knows_heal => (Some(Answer::NoHeal), Act::Nothing),
            (None, _) => (Some(Answer::Oom), Act::Nothing),
            (Some(_), None) => (Some(Answer::CantSee), Act::Nothing),
            (Some(skill), Some((obj, _, _))) => {
                (Some(Answer::Ok(Cmd::Heal)), Act::Casts(vec![(skill, obj)]))
            }
        },
        Cmd::Rez => match (sup.rez, who) {
            (None, _) => (Some(Answer::NoRez), Act::Nothing),
            (Some(_), None) => (Some(Answer::CantSee), Act::Nothing),
            (Some(skill), Some((obj, _, _))) => {
                if b.hp_share_of(obj) == Some(0.0) {
                    (Some(Answer::Ok(Cmd::Rez)), Act::Casts(vec![(skill, obj)]))
                } else {
                    (Some(Answer::NotDead), Act::Nothing)
                }
            }
        },
        Cmd::Buff { all } => {
            let any = !super::skills::party_buffs(
                b,
                level,
                p.archetype,
                &super::skills::Refusals::default(),
            )
            .is_empty();
            if !any {
                (Some(Answer::NoBuffs), Act::Nothing)
            } else if sup.buffs.is_empty() {
                (Some(Answer::Oom), Act::Nothing)
            } else {
                // the speaker, or every member in reach (and the speaker, when it is no member)
                let mut targets: Vec<u32> = Vec::new();
                if let Some((obj, _, _)) = who {
                    targets.push(obj);
                }
                if all && in_pt {
                    let here = b.pos();
                    for v in b.players_in_view() {
                        let near = here
                            .zip(b.world().pos_of(v.obj))
                            .is_some_and(|(a, c)| dist(a, c) < super::party::BUFF_REACH_M);
                        if members.contains(&v.id_player) && near && !targets.contains(&v.obj) {
                            targets.push(v.obj);
                        }
                    }
                    targets.push(b.me().obj_id);
                }
                if targets.is_empty() {
                    (Some(Answer::CantSee), Act::Nothing)
                } else {
                    let now = b.frame();
                    let me = b.me().obj_id;
                    let mut casts = Vec::new();
                    for o in targets {
                        party.forget_buffs(Some(o));
                        for &(skill, self_only) in &sup.buffs {
                            let has = if o == me {
                                b.buffs().has(crate::bot::buffs::BUFF_SKILL, skill)
                            } else {
                                b.buffs()
                                    .other_has(o, crate::bot::buffs::BUFF_SKILL, skill, now)
                            };
                            if !has && (!self_only || o == me) {
                                casts.push((skill, o));
                            }
                        }
                    }
                    casts.truncate(MAX_ORDER_BUFFS);
                    if casts.is_empty() {
                        (Some(Answer::HasBuffs), Act::Nothing)
                    } else {
                        (Some(Answer::Ok(Cmd::Buff { all })), Act::Casts(casts))
                    }
                }
            }
        }
    };
    if let Some(a) = answer {
        reply(b, h, line(a, seed)).await?;
    }
    match act {
        Act::Nothing => {}
        Act::Walk(at) => match b.walk_to(at, WalkMode::Click, 2.0).await {
            Ok(_) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
            Err(e) => return Err(e),
        },
        Act::Casts(casts) => {
            for (skill, target) in casts {
                // a Billposter's stick for Heal, Resurrection and its cheers
                super::brain::hold_for(b, skill).await?;
                let me = b.me().obj_id;
                let r = if target == me {
                    b.use_skill_on_self(skill).await?
                } else {
                    b.use_skill(skill, target).await?
                };
                if r.accepted() {
                    bump(&stats.skill_casts);
                    b.run_frames(BUFF_GAP_FRAMES).await?;
                } else {
                    if !r.texts.is_empty() {
                        refused.note(skill, b.frame());
                    }
                    b.run_frames(20).await?;
                }
            }
        }
        Act::Leave => match b.party_leave().await {
            Ok(()) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
            Err(e) => return Err(e),
        },
    }
    Ok(())
}

/// The name of the player with object `obj` in view.
fn name_of_obj(b: &Bot, obj: u32) -> Option<(String, u32)> {
    b.players_in_view()
        .into_iter()
        .find(|p| p.obj == obj)
        .map(|p| (p.name, p.id_player))
}

/// Whispers `text` to `name`.
async fn tell(b: &mut Bot, name: &str, text: &str) -> Result<(), BotError> {
    b.say_line(&format!("/w {name} {text}")).await.map(|_| ())
}

/// Answers a trade request from the menu: accepts by personality, then OKs and confirms after the player (a gift); cancels
/// after [`TRADE_HOLD_FRAMES`] without an OK.
pub async fn answer_trade(
    b: &mut Bot,
    req: &Request,
    p: &Personality,
    stats: &BrainStats,
    roll: f32,
    seed: u32,
) -> Result<(), BotError> {
    let who = name_of_obj(b, req.from);
    if b.trade.is_open() {
        return Ok(());
    }
    let member = who.as_ref().is_some_and(|(_, id)| {
        b.party()
            .party
            .as_ref()
            .is_some_and(|pt| pt.members.contains(id))
    });
    let yes = member
        || match p.kind {
            Kind::Noob => true,
            Kind::Casual => roll < 0.75,
            Kind::Pro => roll < 0.4,
        };
    if !yes {
        b.trade_decline(req.from).await?;
        bump(&stats.trade_declines);
        if let Some((name, _)) = &who {
            let text = ["no thx", "busy sry", "nah", "not now"][seed as usize % 4];
            tell(b, name, text).await?;
        }
        return Ok(());
    }
    let ended0 = b.trade.ended.len();
    match b.trade_accept(req.from).await {
        Ok(()) => {}
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => return Ok(()),
        Err(e) => return Err(e),
    }
    bump(&stats.trades);
    let until = b.frame() + TRADE_HOLD_FRAMES;
    loop {
        b.run_frames(10).await?;
        if b.trade.ended.len() > ended0 {
            break;
        }
        let Some(s) = b.trade.session.clone() else {
            break;
        };
        if b.frame() > until {
            match b.trade_cancel().await {
                Ok(()) => {}
                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
            break;
        }
        if s.theirs.ok && !s.mine.ok {
            match b.trade_ok().await {
                Ok(()) => {}
                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
        } else if s.last_confirm && !s.mine.confirmed {
            b.trade_confirm().await?;
        }
    }
    let gift = b.trade.ended.get(ended0).is_some_and(|e| {
        e.kind == EndKind::Consent
            && (!e.session.theirs.items.is_empty() || e.session.theirs.gold > 0)
    });
    if gift {
        bump(&stats.trade_gifts);
        if let Some((name, _)) = &who {
            let text = ["ty!!", "thx :)", "omg ty", "ty"][seed as usize % 4];
            tell(b, name, text).await?;
        }
    }
    Ok(())
}

/// Answers a duel request from the menu: accepts by personality, its level against the challenger's and its HP, then fights
/// until the duel ends.
#[allow(clippy::too_many_arguments)]
pub async fn answer_duel(
    b: &mut Bot,
    req: (u64, u64, u32, u32),
    p: &Personality,
    level: u32,
    me: u32,
    stats: &BrainStats,
    refused: &mut super::skills::Refusals,
    roll: f32,
    seed: u32,
) -> Result<(), BotError> {
    let src = req.2;
    let who = b.players_in_view().into_iter().find(|v| v.id_player == src);
    let theirs = b.player_level(src);
    let v = &b.fight().vitals;
    let healthy =
        v.hp.is_none_or(|h| h as f32 >= 0.7 * v.hp_max_seen.max(1) as f32);
    let yes = !in_party(b)
        && healthy
        && match p.kind {
            Kind::Noob => true,
            Kind::Casual => theirs.is_none_or(|l| l <= level + 3) && roll < 0.7,
            Kind::Pro => theirs.is_none_or(|l| l <= level + 10) && roll < 0.85,
        };
    if !yes {
        b.duel_decline(src).await?;
        bump(&stats.duel_declines);
        if let Some(w) = &who {
            let text = if !healthy {
                "low hp, later"
            } else {
                ["nah im grinding", "lol no", "maybe later", "no thx"][seed as usize % 4]
            };
            tell(b, &w.name, text).await?;
        }
        return Ok(());
    }
    let starts0 = b.duel.starts.len();
    b.duel_accept(src).await?;
    // the countdown
    match b
        .wait_duel_state(60 * 12, "the fight after the countdown", |duel, state| {
            duel != 0 && state != DUEL_COUNTDOWN
        })
        .await
    {
        Ok(()) => {}
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => return Ok(()),
        Err(e) => return Err(e),
    }
    bump(&stats.duels);
    let until = b.frame() + DUEL_FRAMES;
    while b.duel.own.0 != 0 && !b.fight().vitals.dead && b.frame() < until {
        let foe = b
            .players_in_view()
            .into_iter()
            .find(|v| v.id_player == src)
            .and_then(|v| b.world().pos_of(v.obj).map(|at| (v.obj, at)));
        let Some((obj, at)) = foe else {
            b.run_frames(30).await?;
            continue;
        };
        let here = b.pos().unwrap_or(at);
        let m = MonsterView {
            id: obj,
            prop: 0,
            level: theirs.unwrap_or(level),
            class: 0,
            killable: true,
            flying: false,
            dist: dist(here, at),
            pos: at,
            aggressive: true,
        };
        fight(b, &m, p, stats, me, level, refused).await?;
    }
    let won = b
        .duel
        .starts
        .get(starts0..)
        .is_some_and(|s| s.iter().any(|d| d.flag == DUEL_WON));
    if won {
        bump(&stats.duel_wins);
    }
    if let Some(w) = &who {
        let text = if won {
            ["gg", "gg ez", "gg :)"][seed as usize % 3]
        } else {
            ["gg", "gg wp", "nice"][seed as usize % 3]
        };
        tell(b, &w.name, text).await?;
    }
    Ok(())
}
