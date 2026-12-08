//! Combat actions of the bot (Plan/60 §11.4 `target`, `attack_until_dead`, `wait_level`, `revive`; WP-TEST-13).
//!
//! `attack_until_dead` is the browser's melee loop reduced to its messages: the bot claims the target
//! (`SetTargetReq`), follows it with the shared sim (`start_follow`, the local `CmdFollow` of the browser's auto-attack),
//! and sends `MeleeAttackReq{ATK1}` every `swing_every_frames` frames while the target is within reach (or
//! `RangeAttackReq{ATK_RANGE1}` for a bow). A target that is not reached within `give_up` of making progress (the straight
//! walk of the follow ends at a wall) is given up: `stuck`.

use crate::bot::fight::DST_HP;
use crate::bot::mirror::EntityKind;
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_common::ObjId;
use flyff_proto::pb;
use flyff_sim::bounds::{is_range_obj, radius};
use flyff_sim::num::Vec3;
use flyff_sim::wire::input;
use flyff_sim::{OBJMSG_STOP, OBJSTA_ATK_ALL};
use std::time::Duration;

/// `OBJMSG_ATK1` (the first step of the combo).
pub const ATK1: u32 = 29;
/// `OBJMSG_ATK_RANGE1`.
pub const ATK_RANGE1: u32 = 35;
/// `OBJMSG_ATK_MAGIC1`.
pub const ATK_MAGIC1: u32 = 36;

/// Horizontal distance in metres.
pub fn dist(a: Vec3, b: Vec3) -> f32 {
    ((a.x - b.x).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

/// Frames a skill waits beyond its cool-down: the server starts the cool-down when the cast fires, after its motion has begun
/// (measured with Flame Arrow, `tests/playerbot_ranger_pace.rs`: 6 frames left 3 of 19 casts refused).
const COOL_MARGIN_FRAMES: u64 = 60;

/// The reach of a plain melee swing; a melee weapon that reaches further (the yoyo) is fought from its reach.
pub const MELEE_REACH_M: f32 = 2.2;

/// How the bot attacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttackKind {
    /// `MeleeAttackReq{ATK1}` within reach.
    Melee,
    /// `RangeAttackReq{ATK_RANGE1, item_id = power}` (a bow with an arrow in the bullet slot).
    Bow {
        /// Charge level 0..=4.
        power: u32,
    },
    /// `MagicAttackReq{ATK_MAGIC1, magic_power}`: a wand (`AR_RANGE`, 10 m; the damage comes with the server's projectile).
    Wand {
        /// Charge level 0..=4.
        power: u32,
    },
}

/// The tuning of [`Bot::attack_until_dead`].
#[derive(Clone, Copy, Debug)]
pub struct AttackOpts {
    /// Melee or bow.
    pub kind: AttackKind,
    /// The swing is sent when the target is this close (metres).
    pub reach_m: f32,
    /// Frames between two swings.
    pub swing_every_frames: u64,
    /// Give the target up when it comes no closer than 1 m in this long (and is out of reach).
    pub give_up: Duration,
    /// The whole fight may last this long.
    pub within: Duration,
    /// Stop (without having killed) when the own HP falls to this or below.
    pub stop_at_hp: Option<i32>,
    /// Stop (to drink) when the own MP falls to this or below while casting ([`AttackOpts::caster`]).
    pub stop_at_mp: Option<i32>,
    /// A skill cast in place of a swing every [`AttackOpts::skill_every_frames`] when the target is in reach (`UseSkillReq`, not
    /// waited for: a refusal, for want of MP or FP, leaves the plain swings).
    pub skill: Option<u32>,
    /// Frames between two casts of [`AttackOpts::skill`].
    pub skill_every_frames: u64,
    /// A caster (the Magicians: their damage is the skill): with [`AttackOpts::skill`] it casts from [`CAST_REACH_M`] every
    /// [`CAST_EVERY_FRAMES`] and swings no weapon in between; after [`CAST_GIVE_UP`] casts in a row that the server did not take
    /// (no MP), it closes in and fights with its weapon for the rest of the fight.
    pub caster: bool,
    /// A healer's watch: stop (without having killed) when one of these movers falls below its share of HP
    /// ([`Bot::hp_share_of`]), so that it heals first (session 46: a party's Ringmaster fought on while the player fell to 14 %).
    pub heal_watch: Option<HealWatch>,
}

/// The movers a healer looks after in a fight ([`AttackOpts::heal_watch`]): up to eight (a party), 0 for an empty place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HealWatch {
    /// The movers' object ids (its own among them, when it heals itself too).
    pub objs: [u32; 8],
    /// The HP share below which one is healed.
    pub below: f32,
}

impl HealWatch {
    /// One of them is alive and below [`HealWatch::below`].
    pub fn someone_low(&self, b: &Bot) -> bool {
        self.objs
            .iter()
            .filter(|o| **o != 0)
            .filter_map(|o| b.hp_share_of(*o))
            .any(|s| s > 0.0 && s < self.below)
    }
}

/// How far a caster casts from (the bolts reach about 10 m).
pub const CAST_REACH_M: f32 = 8.0;
/// Frames between two casts of a caster (a cast sent during the last one's motion is dropped by the server, silently).
pub const CAST_EVERY_FRAMES: u64 = 40;
/// Frames at least between a cast the server took and the next (its `UseSkillNtf` and the motion's state reach the own sim).
const CAST_MIN_GAP_FRAMES: u64 = 6;
/// Casts in a row without a `UseSkillNtf` before a caster takes up its weapon.
pub const CAST_GIVE_UP: u32 = 6;
/// The client's line-of-sight ray: static meshes and ctrl colliders, never the terrain (`IntersectObjLine(.., bWithTerrain FALSE)`;
/// the browser's `LOS_MASK`, `web/src/input/attack.ts`).
const LOS_MASK: f32 = 6.0;
/// The ray runs this far above both feet (`vStart.y += 0.5f`).
const LOS_LIFT: f32 = 0.5;

impl AttackOpts {
    /// A melee fight: reach 2.2 m, a swing every 1.1 s, 10 s to get close, 150 s in all.
    pub fn melee() -> AttackOpts {
        AttackOpts {
            kind: AttackKind::Melee,
            reach_m: MELEE_REACH_M,
            swing_every_frames: 66,
            give_up: Duration::from_secs(10),
            within: Duration::from_secs(150),
            stop_at_hp: None,
            stop_at_mp: None,
            skill: None,
            skill_every_frames: 180,
            caster: false,
            heal_watch: None,
        }
    }

    /// A wand fight: from 8 m (the wand reaches 10), a shot every 1.5 s at the charge `power`.
    pub fn wand(power: u32) -> AttackOpts {
        AttackOpts {
            kind: AttackKind::Wand { power },
            reach_m: 8.0,
            swing_every_frames: 90,
            give_up: Duration::from_secs(10),
            within: Duration::from_secs(150),
            stop_at_hp: None,
            stop_at_mp: None,
            skill: None,
            skill_every_frames: 180,
            caster: false,
            heal_watch: None,
        }
    }

    /// A yoyo fight: a melee swing from 5 m (the yoyo reaches 6, `AR_HRANGE`).
    pub fn yoyo() -> AttackOpts {
        AttackOpts {
            reach_m: 5.0,
            ..AttackOpts::melee()
        }
    }

    /// A bow fight: from 7 m, a shot every 1.5 s at the charge `power`.
    pub fn bow(power: u32) -> AttackOpts {
        AttackOpts {
            kind: AttackKind::Bow { power },
            reach_m: 7.0,
            swing_every_frames: 90,
            give_up: Duration::from_secs(10),
            within: Duration::from_secs(150),
            stop_at_hp: None,
            stop_at_mp: None,
            skill: None,
            skill_every_frames: 180,
            caster: false,
            heal_watch: None,
        }
    }
}

/// How a fight ended.
#[derive(Clone, Debug, PartialEq)]
pub struct AttackOutcome {
    /// The target.
    pub target: u32,
    /// The target died by the bot's hand (`MoverDeath` with the bot as the killer).
    pub killed: bool,
    /// The target died, killed by somebody else (another player took it).
    pub killed_by_other: bool,
    /// The bot died in the fight.
    pub died: bool,
    /// The target could not be reached.
    pub stuck: bool,
    /// The target vanished without a `MoverDeath`.
    pub vanished: bool,
    /// The fight was stopped by `stop_at_mp` (a caster low on MP).
    pub low_mp: bool,
    /// The fight was stopped by `stop_at_hp`.
    pub retreated: bool,
    /// The fight was stopped by [`AttackOpts::heal_watch`]: somebody needs a heal.
    pub to_heal: bool,
    /// The time ran out.
    pub timed_out: bool,
    /// Swings sent.
    pub swings: u32,
    /// Skill casts sent ([`AttackOpts::skill`]).
    pub casts: u32,
    /// Checks (one every 12 frames) that found the line of sight to the target blocked ([`Bot::los_blocked`]): nothing was sent.
    pub los_blocked: u32,
    /// The last known position of the target.
    pub last_pos: Vec3,
    /// The fight record's sequence number when the fight began (messages with a higher number belong to it).
    pub from_seq: u64,
    /// Bot frames the fight took.
    pub frames: u64,
    /// The fight broke off for an invitation ([`Bot::set_break_on_invite`]).
    pub invited: bool,
}

/// A monster the bot knows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonsterView {
    /// Object id.
    pub id: u32,
    /// `MoverProp` id.
    pub prop: u32,
    /// Level of the prop.
    pub level: u32,
    /// `RANK_*` (0 normal ... ).
    pub class: u32,
    /// `bKillable`.
    pub killable: bool,
    /// It flies.
    pub flying: bool,
    /// Horizontal distance from the bot.
    pub dist: f32,
    /// Its position now (extrapolated by the mirror).
    pub pos: Vec3,
    /// It attacks first (`NpcPart.active_attack`).
    pub aggressive: bool,
}

/// The living monsters of the bot's view, nearest first.
pub fn monsters_in_view(bot: &Bot) -> Vec<MonsterView> {
    let from = bot.pos().unwrap_or(Vec3::ZERO);
    let world = bot.world();
    let mut out: Vec<MonsterView> = world
        .entities
        .values()
        .filter(|e| e.kind == EntityKind::Monster)
        // a corpse stays in view for a few seconds after its MoverDeath; it is no target
        .filter(|e| !bot.fight.dead(e.id))
        .filter_map(|e| {
            let pos = world.pos_of(e.id).unwrap_or(e.spawn_pos);
            let row = bot.shared.mover(e.prop)?;
            Some(MonsterView {
                id: e.id,
                prop: e.prop,
                level: row.level,
                class: row.class,
                killable: row.killable,
                flying: row.flying != 0,
                dist: dist(from, pos),
                pos,
                aggressive: bot.fight.aggressive.contains(&e.id),
            })
        })
        .collect();
    out.sort_by(|a, b| a.dist.total_cmp(&b.dist));
    out
}

/// What [`Bot::revive`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviveKind {
    /// `RevivalToLodestarReq`.
    Lodestar,
    /// `RevivalReq` (a Resurrection scroll of the bag).
    InPlace,
}

/// What happened at a revival.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviveReport {
    /// `(level, exp)` when the bot died.
    pub at_death: Option<(u32, i64)>,
    /// `(level, exp)` after the revival's messages settled.
    pub after: (u32, i64),
    /// The position after the revival.
    pub pos: Vec3,
    /// The HP the pool messages set.
    pub hp: Option<i32>,
    /// A `SetExperience` followed the revival (the death penalty was sent).
    pub exp_message: bool,
    /// The fight record's sequence number when the request was sent.
    pub from_seq: u64,
}

impl Bot {
    /// `SetTargetReq{target, clear: 0}`: the focus click of the browser (claims the target).
    pub fn target(&mut self, id: u32) {
        self.send(pb::SetTargetReq {
            target: id,
            clear: 0,
        });
    }

    /// `SetTargetReq{target: 0, clear: 1}`: drops the claim.
    pub fn release_target(&mut self, id: u32) {
        self.send(pb::SetTargetReq {
            target: id,
            clear: 1,
        });
    }

    /// Follows `mon` and attacks it until it dies, the bot dies, it is given up or `opts.within` passes
    /// (see the module docs). The inbox is not touched: the combat messages land in [`Bot::fight`].
    pub async fn attack_until_dead(
        &mut self,
        mon: u32,
        first_pos: Vec3,
        opts: AttackOpts,
    ) -> Result<AttackOutcome, BotError> {
        self.step("attack_until_dead");
        let began = self.frame();
        let deadline = began + (opts.within.as_secs_f64() * 60.0) as u64;
        let give_up_frames = (opts.give_up.as_secs_f64() * 60.0) as u64;
        let from_seq = self.fight.seq();
        let mut out = AttackOutcome {
            target: mon,
            killed: false,
            killed_by_other: false,
            died: false,
            stuck: false,
            vanished: false,
            retreated: false,
            to_heal: false,
            low_mp: false,
            timed_out: false,
            swings: 0,
            casts: 0,
            los_blocked: 0,
            last_pos: first_pos,
            from_seq,
            frames: 0,
            invited: false,
        };
        let mut best = f32::MAX;
        let mut best_at = began;
        let mut last_swing = 0u64;
        // the last cast of this skill, in this fight or an earlier one (its cool-down does not start again with a new fight)
        let mut last_cast = opts
            .skill
            .and_then(|id| self.skill_sent_at.get(&id).copied())
            .unwrap_or(0);
        // a skill waits for its cool-down as well (the server refuses it within, step 16, and the turn's shot was lost: the user's
        // Rangers shot twice and paused, session 46: Flame Arrow 4 s against a cast every 3 s)
        let skill_gap = opts.skill.map_or(opts.skill_every_frames, |id| {
            let ms = self.shared.skill_cooldown_ms(id, self.skills.level_of(id));
            opts.skill_every_frames
                .max(u64::from(ms) * 60 / 1000 + COOL_MARGIN_FRAMES)
        });
        let mut hits_seen = 0usize;
        self.target(mon);
        // the follow stops at the distance the weapon reaches (a bow shoots from afar; a yoyo, a melee swing of `AR_HRANGE`, from
        // its 6 m: before, it walked up to 1 m like a sword, the user's Jesters "go close to the enemy", session 46)
        let mid_range = opts.kind == AttackKind::Melee && opts.reach_m > MELEE_REACH_M;
        let follow_range = match opts.kind {
            AttackKind::Melee if mid_range => (opts.reach_m - 1.0).max(1.0),
            AttackKind::Melee => 1.0,
            AttackKind::Bow { .. } | AttackKind::Wand { .. } => (opts.reach_m - 1.5).max(1.0),
        };
        // a caster with its skill: from afar, until the casts stop being taken
        let me_obj = self.obj_id();
        let mut casting =
            opts.caster && opts.skill.and_then(|id| self.skills.slot_of(id)).is_some();
        let mut unanswered = 0u32;
        let mut uses_seen = from_seq;
        // the line of sight is blocked and the bot walks closer
        let mut closing_in = false;
        let mut blocked_since = began;
        self.start_follow(
            mon,
            if casting {
                CAST_REACH_M - 1.5
            } else {
                follow_range
            },
        );
        loop {
            self.run_frames(12).await?;
            if self.invite_waiting() {
                out.invited = true;
                break;
            }
            if opts.heal_watch.is_some_and(|w| w.someone_low(self)) {
                out.to_heal = true;
                break;
            }
            // a player revives: only a death of this fight counts
            if let Some(d) = self
                .fight
                .deaths
                .iter()
                .rev()
                .find(|d| d.obj == mon && d.seq > from_seq)
            {
                // the killer is the bot, or its damage dealt the blow before another one finished it
                if d.attacker == self.fight.me
                    || self
                        .fight
                        .dealt
                        .iter()
                        .any(|h| h.defender == mon && h.seq > from_seq)
                {
                    out.killed = true;
                } else {
                    out.killed_by_other = true;
                }
                break;
            }
            if self.fight.vitals.dead {
                out.died = true;
                break;
            }
            let Some(me) = self.pos() else { break };
            if let Some(p) = self.world.pos_of(mon) {
                out.last_pos = p;
            } else {
                out.vanished = true;
                break;
            }
            if let Some(hp) = opts.stop_at_hp
                && self.fight.vitals.hp.is_some_and(|h| h <= hp)
            {
                out.retreated = true;
                break;
            }
            let d = dist(me, out.last_pos);
            // a hit of the bot on its target is progress as well: a long fight against a tougher monster that keeps its
            // distance is no stuck fight (session 32: a level-10 bot gave up 672 fights it was winning, 10-36 hits landed each)
            let landed = self
                .fight
                .dealt
                .iter()
                .filter(|h| h.defender == mon && h.seq > from_seq)
                .count();
            if landed > hits_seen {
                hits_seen = landed;
                best_at = self.frame();
            }
            if d < best - 1.0 {
                best = d;
                best_at = self.frame();
            } else if d > opts.reach_m && self.frame() > best_at + give_up_frames {
                out.stuck = true;
                break;
            }
            if self.frame() >= deadline {
                out.timed_out = true;
                break;
            }
            // in reach: the fixed distance, or (melee) the original's own test with both bodies' radii, as the client's attack command
            // does it (`IsRangeObj`, `0.8 Ra + 0.8 Rb + 2 m`): the follow stops a big monster's radius away, beyond the fixed 2.2 m,
            // and the bot stood there without a swing until it gave up (session 30, `tests/playerbots.rs` `stuck_spots`)
            // ranged weapons and casts the same way with their reach (session 43: the follow stops by that test too, so a big
            // monster left a caster standing 8.4-8.6 m off, "out of reach" by the plain distance, and it sent nothing until the fight
            // gave up: 204 of 561 fights of an Elementor at 72, `tests/playerbot_caster.rs`)
            let in_reach = d <= opts.reach_m
                || self.in_range_of(
                    mon,
                    if opts.kind == AttackKind::Melee && !mid_range {
                        2.0
                    } else {
                        opts.reach_m
                    },
                );
            let cast_reach = d <= CAST_REACH_M || self.in_range_of(mon, CAST_REACH_M);
            // the client's line of sight (wand, bow, yoyo, every skill; a plain melee swing has none): blocked, the bot sends
            // nothing, closes in to go round what is in the way, and being in reach is no progress (a wall or roof it cannot
            // get past ends the fight as stuck)
            let checks_los = !matches!(opts.kind, AttackKind::Melee)
                || casting
                || opts.skill.is_some()
                || self.holds_yoyo();
            // tested when it would act (in reach, as the client tests on arrival) and all along its walk round
            let acts_here = in_reach || (casting && cast_reach);
            let blocked = checks_los && (acts_here || closing_in) && self.los_blocked(mon);
            if blocked {
                out.los_blocked += 1;
                if !closing_in {
                    closing_in = true;
                    blocked_since = self.frame();
                    self.start_follow(mon, 1.0);
                } else if self.frame() > blocked_since + give_up_frames {
                    // no way round in the give-up time (on a roof over it, behind a wall): a stuck fight
                    out.stuck = true;
                    break;
                }
                continue;
            } else if closing_in {
                closing_in = false;
                self.start_follow(
                    mon,
                    if casting {
                        CAST_REACH_M - 1.5
                    } else {
                        follow_range
                    },
                );
            }
            if d > opts.reach_m && in_reach {
                best_at = self.frame();
            }
            let skill_slot = opts.skill.and_then(|id| self.skills.slot_of(id));
            if casting
                && let Some(mp) = opts.stop_at_mp
                && self.fight.vitals.mp.is_some_and(|m| m <= mp)
            {
                out.low_mp = true;
                break;
            }
            if casting {
                // a cast the server took (its `UseSkillNtf`): the run of unanswered ones starts over
                if let Some(s) = self
                    .skills
                    .uses
                    .iter()
                    .rev()
                    .find(|u| u.caster == me_obj && u.seq > uses_seen)
                    .map(|u| u.seq)
                {
                    uses_seen = s;
                    unanswered = 0;
                }
                if unanswered >= CAST_GIVE_UP {
                    // out of MP (or refused): the weapon, close up
                    casting = false;
                    self.start_follow(mon, follow_range);
                } else {
                    if cast_reach {
                        best_at = self.frame();
                    }
                    // the next cast once the last one's motion is over: a cast sent during it is dropped without a word (session 43:
                    // an Elementor's server took 532 of 1,450 casts sent every 40 frames). A taken cast (its `UseSkillNtf`) is
                    // followed when the own mover leaves its attack state; one without an answer is sent again after
                    // `CAST_EVERY_FRAMES`, as before
                    let answered = unanswered == 0;
                    let ready = if answered {
                        self.frame() >= last_cast + CAST_MIN_GAP_FRAMES
                            && self.own_attack_state() == 0
                    } else {
                        self.frame() >= last_cast + CAST_EVERY_FRAMES
                    };
                    if cast_reach
                        && let Some(slot) = skill_slot
                        && ready
                    {
                        last_cast = self.frame();
                        out.casts += 1;
                        unanswered += 1;
                        self.send(pb::UseSkillReq {
                            r#type: 0,
                            slot: slot as u32, // BOUNDS: below 45
                            target: mon,
                            use_type: 0,
                            control: false,
                        });
                    }
                    continue;
                }
            }
            // a melee combo in progress (ATK1..ATK4): the sim chains the next step at the end of each motion and the bot sends it
            // ([`Bot::step_frames`], `LocalAttack`), as the browser does; nothing new starts until the chain is over
            let in_combo = opts.kind == AttackKind::Melee && self.own_attack_state() != 0;
            if in_combo {
                continue;
            }
            if in_reach
                && let Some(slot) = skill_slot
                && self.frame() >= last_cast + skill_gap
                && self.frame() >= last_swing + opts.swing_every_frames
            {
                last_cast = self.frame();
                last_swing = self.frame();
                out.casts += 1;
                if let Some(id) = opts.skill {
                    self.skill_sent_at.insert(id, last_cast);
                }
                self.send(pb::UseSkillReq {
                    r#type: 0,
                    slot: slot as u32, // BOUNDS: below 45
                    target: mon,
                    use_type: 0,
                    control: false,
                });
            } else if in_reach
                && opts.kind == AttackKind::Melee
                && let Some(r) = self.local_melee(mon)
            {
                // the combo's first step started in the own sim (`doAttackMelee`: STOP, then ATK1); the rest follows by itself
                last_swing = self.frame();
                out.swings += 1;
                self.send(pb::MeleeAttackReq {
                    atk_msg: ATK1,
                    target: mon,
                    param2: 0,
                    param3: r << 16,
                });
            } else if in_reach && self.frame() >= last_swing + opts.swing_every_frames {
                last_swing = self.frame();
                out.swings += 1;
                match opts.kind {
                    // the own sim refused the swing (it does not know the target yet): the bare request, as before
                    AttackKind::Melee => self.send(pb::MeleeAttackReq {
                        atk_msg: ATK1,
                        target: mon,
                        param2: 0,
                        param3: 0,
                    }),
                    AttackKind::Bow { power } => self.send(pb::RangeAttackReq {
                        atk_msg: ATK_RANGE1,
                        target: mon,
                        item_id: power,
                    }),
                    AttackKind::Wand { power } => self.send(pb::MagicAttackReq {
                        atk_msg: ATK_MAGIC1,
                        target: mon,
                        param2: 0,
                        param3: 0,
                        magic_power: power as i32, // BOUNDS: 0..=4
                    }),
                }
            }
        }
        // the auto-attack is let go: no further combo step
        self.world.sim.local_input(&[input::NEXT_SKILL_NONE as i32]);
        self.stop();
        out.frames = self.frame() - began;
        Ok(out)
    }

    /// The 2006 client's line-of-sight test (v5 `MoverSkill.cpp` `DoAttackMagic` and `DoAttackRange`, `movermove.cpp`
    /// `ProcessMoveArrival` for skills and the yoyo; the same in V15): a static model between the bot and `target` (0.5 m above
    /// both) refuses the act with `TID_GAME_BLOCKTARGETING`. The 2006 server never checked; the bot skipped the client's test and
    /// so hit through walls and roofs like a modified client (session 43: Psykeepers on the rock over the Hoppre grounds; the
    /// user's call, 2026-12-08: the check in the bot, none on the server). `false` when either position is unknown.
    pub fn los_blocked(&self, target: u32) -> bool {
        let (Some(me), Some(to)) = (self.pos(), self.world.pos_of(target)) else {
            return false;
        };
        let (a, b) = (
            Vec3::new(me.x, me.y + LOS_LIFT, me.z),
            Vec3::new(to.x, to.y + LOS_LIFT, to.z),
        );
        let (dx, dy, dz) = (b.x - a.x, b.y - a.y, b.z - a.z);
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        if len < 1e-6 {
            return false;
        }
        let r =
            self.world
                .sim
                .ray_cast(&[a.x, a.y, a.z, dx / len, dy / len, dz / len, len, LOS_MASK]);
        r[0] != 0.0
    }

    /// The weapon in the right hand is a yoyo (the only melee weapon the client's line-of-sight test covers).
    fn holds_yoyo(&self) -> bool {
        self.items
            .equipped_at(flyff_common::defs::neuz::PARTS_RWEAPON)
            .and_then(|w| self.shared.item(w.item_id()))
            .is_some_and(|r| r.kind3 == flyff_common::defs::itemkind::IK3_YOYO)
    }

    /// Waits until the own cast or swing on the sim is over (its `OBJSTA_ATK_ALL` bits clear: [`Bot::start_own_cast`]), at most
    /// `max_frames`, and at least a few frames so the cast's `UseSkillNtf` has started it. A cast sent during the motion is
    /// refused at step 20 without a word; a fixed wait longer than the motion wasted time (session 48: a party healer waited 90
    /// frames after each Heal).
    pub async fn wait_cast_over(&mut self, max_frames: u64) -> Result<(), BotError> {
        let until = self.frame() + max_frames;
        self.run_frames(CAST_MIN_GAP_FRAMES).await?;
        while self.own_attack_state() != 0 && self.frame() < until {
            self.run_frames(2).await?;
        }
        Ok(())
    }

    /// The `OBJSTA_ATK_ALL` bits of the own mover in the sim (0: not attacking).
    fn own_attack_state(&self) -> u32 {
        self.world
            .sim
            .mover(ObjId(self.obj_id()))
            .map_or(0, |m| m.sim.act.state.bits() & OBJSTA_ATK_ALL)
    }

    /// The browser's `doAttackMelee` on the own sim: the auto-attack held (with the level, which gates ATK2 at 2, ATK3 at 8, ATK4 at
    /// 12), `STOP`, then `ATK1` against `mon`. `Some(flags)` when the swing started (the request is the caller's), `None` when the
    /// sim refused it.
    fn local_melee(&mut self, mon: u32) -> Option<i32> {
        // the weapon in hand, as the browser keeps it in the sim: without it every weapon chained the sword's ATK2..ATK4 (the user,
        // 2026-12-06: a Jester "attacks once with the proper animation, then like a mercenary")
        let right = self
            .items
            .equipped_at(flyff_common::defs::neuz::PARTS_RWEAPON)
            .and_then(|w| self.shared.item(w.item_id()));
        let kind3 = right.map_or(flyff_common::defs::itemkind::IK3_HAND, |r| r.kind3);
        // two-handed and dual (`IsDualWeapon()`: both hands hold a weapon) pick other motions too (the user, 2026-12-07: a Blade
        // with two swords swung like a Mercenary)
        let two_handed =
            right.is_some_and(|r| r.handed == Some(flyff_common::defs::attribute::HD_TWO));
        let dual = right.is_some()
            && self
                .items
                .equipped_at(flyff_common::defs::neuz::PARTS_LWEAPON)
                .is_some();
        let me = self.obj_id();
        self.world.set_stance(
            me,
            flyff_sim::mover::WeaponStance {
                kind3,
                two_handed,
                dual,
                ..Default::default()
            },
        );
        let level = i32::try_from(self.fight.vitals.level).unwrap_or(0);
        let sim = &mut self.world.sim;
        sim.local_input(&[
            (input::AUTO_ATTACK | input::NEXT_SKILL_NONE) as i32,
            0,
            0,
            level,
        ]);
        sim.local_act(OBJMSG_STOP, [0; 5]);
        let r = sim.local_act(ATK1, [mon as i32, 0, 0, 0, 0]); // BOUNDS: id bit pattern
        (r > 0).then_some(r)
    }

    /// `IsRangeObj(target, me, range)` with both movers' radii as the sim knows them (the client's own reach test, and the one its
    /// follow stops by; 2 m: `AR_SHORT`).
    fn in_range_of(&self, mon: u32, range: f32) -> bool {
        let sim = &self.world.sim;
        let (Some(me), Some(t)) = (sim.mover(ObjId(self.obj_id())), sim.mover(ObjId(mon))) else {
            return false;
        };
        is_range_obj(
            t.sim.pos,
            radius(&t.sim.params.bounds, t.sim.params.scale),
            me.sim.pos,
            radius(&me.sim.params.bounds, me.sim.params.scale),
            range,
        )
    }

    /// Waits until the character reaches `level` (the `SetExperience` stream), at most `within`.
    pub async fn wait_level(&mut self, level: u32, within: Duration) -> Result<(), BotError> {
        self.step("wait_level");
        self.wait_until(within, |b| b.fight.vitals.level >= level)
            .await
    }

    /// Waits until the own HP is at least `hp` (regeneration out of combat), at most `within`; `Ok(false)` on a timeout.
    pub async fn rest_until_hp(&mut self, hp: i32, within: Duration) -> Result<bool, BotError> {
        self.step("rest_until_hp");
        let r = self
            .wait_until(within, |b| {
                b.fight.vitals.dead || b.fight.vitals.hp.is_some_and(|h| h >= hp)
            })
            .await;
        match r {
            Ok(()) => Ok(true),
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// `ResurrectionMessage` offers received so far (an Assist's Resurrection on the dead bot).
    pub fn resurrection_offers(&self) -> u32 {
        self.resurrection_offers
    }

    /// `ResurrectionOk`: accepts the offered Resurrection and waits until the bot is alive (at most 5 s). `Ok(false)`: still dead.
    pub async fn accept_resurrection(&mut self) -> Result<bool, BotError> {
        self.step("accept_resurrection");
        self.fight.on_revival_request();
        self.send(pb::ResurrectionOk {});
        match self
            .wait_until(Duration::from_secs(5), |b| !b.fight.vitals.dead)
            .await
        {
            Ok(()) => Ok(true),
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Asks for the revival of a dead character and waits until the server's answer has settled: the `RevivalNtf`, the
    /// pools and (at the lodestar) the teleport.
    pub async fn revive(&mut self, kind: ReviveKind) -> Result<ReviveReport, BotError> {
        self.step("revive");
        let from_seq = self.fight.seq();
        let at_death = self.fight.vitals.exp_at_death;
        let before = self.fight.revivals.len();
        let teleports = self.teleports();
        let entries = self.world.world_entries;
        self.fight.on_revival_request();
        match kind {
            ReviveKind::Lodestar => {
                self.expect_teleport();
                self.send(pb::RevivalToLodestarReq {});
            }
            ReviveKind::InPlace => self.send(pb::RevivalReq {}),
        }
        let from_pos = self.pos();
        if let Err(e) = self
            .wait_until(Duration::from_secs(30), |b| {
                // the lodestar of another world comes as a world change (the level sweep, session 41: bots dying on
                // world 2's Criminal Glaphans revive in Flaris), the same world's as a `SetPos`
                b.fight.revivals.len() > before
                    && (kind == ReviveKind::InPlace
                        || b.teleports() > teleports
                        || b.world.world_entries > entries)
            })
            .await
        {
            // what it saw instead (the level sweep's high-level revive timeouts, session 41)
            tracing::warn!(target: "playerbots",
                "{}: no revival ({kind:?}): revivals {before} -> {}, teleports {teleports} -> {} ({} expected), dead {}, at {:?} (was {:?})",
                self.me().name,
                self.fight.revivals.len(),
                self.teleports(),
                self.world.requested_teleports,
                self.fight.vitals.dead,
                self.pos(),
                from_pos
            );
            return Err(e);
        }
        // the pools and the experience follow in the same frame; give the last of them a moment
        self.run_frames(30).await?;
        let hp = self
            .fight
            .pools
            .iter()
            .rev()
            .take_while(|p| p.0 > from_seq)
            .find(|p| p.2 == DST_HP)
            .map(|p| p.3);
        let exp_message = self.fight.exp.iter().any(|e| e.seq > from_seq);
        Ok(ReviveReport {
            at_death,
            after: (self.fight.vitals.level, self.fight.vitals.exp),
            pos: self.pos().unwrap_or(Vec3::ZERO),
            hp,
            exp_message,
            from_seq,
        })
    }
}
