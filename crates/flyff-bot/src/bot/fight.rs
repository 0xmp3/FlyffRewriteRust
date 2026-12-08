//! What the bot saw of fights (Plan/60 §11.1, WP-TEST-13): a record of the combat messages with a global message
//! sequence number (so that "`ProjectileHit` before the matching `Damage`" is an exact statement), and the own
//! character's numbers (`Vitals`: HP, MP, FP, EXP, level, stat and skill points, death) checked **online** against the
//! invariants of the milestone:
//!
//! * **EXP is monotone**: `(level, exp)` never goes down, except once per revival (the death penalty of KQ-09 is applied at
//!   the revival, never at the death, and the level never goes down).
//! * **HP is consistent**: never negative; a `Damage` to the bot leaves `hp_after` at most the HP known before the hit
//!   minus the damage plus the regeneration of the time between; a dead character takes no damage and is not healed before
//!   the revival; the pools the server sends are never negative.
//!
//! A violation is a text in [`Vitals::violations`]; the scenarios and tests assert that the list is empty.

use flyff_proto::pb;
use flyff_sim::num::Vec3;
use std::collections::{BTreeMap, BTreeSet};

/// `DST_HP`, `DST_MP`, `DST_FP` of `SetPointParam`.
pub const DST_HP: i32 = 38;
/// See [`DST_HP`].
pub const DST_MP: i32 = 39;
/// See [`DST_HP`].
pub const DST_FP: i32 = 40;
/// `DST_GOLD`.
pub const DST_GOLD: i32 = 10000;

/// Records kept per list (the oldest go first; a soak of 20 minutes produces far more).
const CAP: usize = 20_000;
/// Violations kept.
const VIOLATION_CAP: usize = 200;
/// More HP than this does not exist at the levels of the game (the highest maximum is a few ten thousand).
const MAX_PLAUSIBLE_HP: i32 = 2_000_000;
/// The HP a character may regenerate between two messages without it being a violation: a fixed part plus a share of
/// the highest HP seen per second.
const REGEN_FIXED: i32 = 4;
const REGEN_PER_SECOND_PERMILLE: i64 = 30;

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

/// One resolved hit (`Damage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The attacking object.
    pub attacker: u32,
    /// The defending object (`ServerMsg.obj_id`).
    pub defender: u32,
    /// The damage (0 for a miss).
    pub damage: u32,
    /// `AF_*` flags.
    pub flags: u32,
    /// The defender's HP after the hit.
    pub hp_after: i32,
    /// `Damage.server_frame`: the first frame of the damage motion on the defender (the attacker's hit frame + 1).
    pub server_frame: u64,
}

/// A `MoverDeath`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Death {
    /// Message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The object that died.
    pub obj: u32,
    /// The killer (0: none).
    pub attacker: u32,
}

/// A server projectile, from `ProjectileSpawn` to its `ProjectileHit`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projectile {
    /// `ProjectileSpawn.projectile_id`.
    pub id: u32,
    /// Who shot (`ServerMsg.obj_id`).
    pub shooter: u32,
    /// The homing target.
    pub target: u32,
    /// `ProjectileKind` number.
    pub kind: i32,
    /// Sequence number of the spawn.
    pub spawn_seq: u64,
    /// The bot's local sim frame at the spawn.
    pub spawn_frame: u64,
    /// Sequence number of the `ProjectileHit` (`None`: still flying).
    pub hit_seq: Option<u64>,
    /// The hit was an expiry (timeout or lost target).
    pub expired: bool,
}

/// A `SetExperience` to the bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExpRecord {
    /// Message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// EXP of the level.
    pub exp: i64,
    /// Level.
    pub level: u32,
    /// Skill points.
    pub skill_point: i32,
}

/// A revival of the bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revival {
    /// Message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// `true`: at the lodestar (`RevivalToLodestarNtf`), `false`: in place (`RevivalNtf`).
    pub lodestar: bool,
}

/// The own character's numbers as the server last said them, and what was wrong with them.
#[derive(Clone, Debug, Default)]
pub struct Vitals {
    /// HP (`None` before the join).
    pub hp: Option<i32>,
    /// MP.
    pub mp: Option<i32>,
    /// FP.
    pub fp: Option<i32>,
    /// The highest HP the server said (a floor for the maximum).
    pub hp_max_seen: i32,
    /// The highest MP the server said (a floor for the maximum).
    pub mp_max_seen: i32,
    /// The highest FP the server said.
    pub fp_max_seen: i32,
    /// EXP of the level.
    pub exp: i64,
    /// Level.
    pub level: u32,
    /// Skill points.
    pub skill_points: i32,
    /// Remaining stat points (GP).
    pub gp: i32,
    /// Base intelligence (the spawn, `SetStatLevel`, `SetState`; without gear and buffs): the size of its own heals
    /// ([`crate::bot::Bot::heal_size`]).
    pub int: i32,
    /// The character is dead (`MoverDeath` seen, no revival yet).
    pub dead: bool,
    /// `(level, exp)` when the character died (`None` while alive).
    pub exp_at_death: Option<(u32, i64)>,
    /// A decrease of EXP is allowed once: the revival of a dead character (granted by the revival request or, for a revival
    /// the bot did not ask for, by the `Revival*Ntf`; the server sends the penalty before its notification).
    penalty_open: bool,
    /// The revival of this death was requested (the `Revival*Ntf` grants nothing more).
    revival_requested: bool,
    /// The local frame of the last HP message.
    hp_frame: u64,
    /// Everything that broke an invariant, in order (at most 200).
    pub violations: Vec<String>,
    /// `SetExperience` messages seen.
    pub exp_messages: u64,
    /// Level-ups seen (`SetExperience.level` rose).
    pub level_ups: u32,
}

impl Vitals {
    fn violate(&mut self, text: String) {
        if self.violations.len() < VIOLATION_CAP {
            self.violations.push(text);
        }
    }

    fn set_hp(&mut self, hp: i32, frame: u64) {
        if !(0..=MAX_PLAUSIBLE_HP).contains(&hp) {
            self.violate(format!(
                "frame {frame}: the server said HP {hp}, which no character has"
            ));
        }
        self.hp = Some(hp);
        self.hp_max_seen = self.hp_max_seen.max(hp);
        self.hp_frame = frame;
    }

    fn regen_allowance(&self, frame: u64) -> i32 {
        let secs = frame.saturating_sub(self.hp_frame) as f64 / 60.0;
        let share = (i64::from(self.hp_max_seen) * REGEN_PER_SECOND_PERMILLE / 1000) as f64 * secs;
        REGEN_FIXED + share.min(f64::from(i32::MAX / 2)) as i32 // BOUNDS: clamped above
    }
}

/// The record of a bot's fights (see the module docs).
#[derive(Clone, Debug, Default)]
pub struct FightLog {
    /// The bot's object id.
    pub me: u32,
    seq: u64,
    /// Hits the bot dealt (attacker = the bot).
    pub dealt: Vec<Hit>,
    /// Hits the bot took (defender = the bot).
    pub taken: Vec<Hit>,
    /// Every `MoverDeath` in view.
    pub deaths: Vec<Death>,
    /// Server projectiles in view.
    pub projectiles: Vec<Projectile>,
    /// `SetExperience` messages.
    pub exp: Vec<ExpRecord>,
    /// `(seq, remain_gp)` of `SetGrowthLearningPoint`.
    pub gp: Vec<(u64, i32)>,
    /// Revivals of the bot.
    pub revivals: Vec<Revival>,
    /// `(seq, frame, dst, value)` of the pool messages to the bot (HP, MP, FP, gold).
    pub pools: Vec<(u64, u64, i32, i32)>,
    /// `(seq, tid)` of `DefinedText`.
    pub texts: Vec<(u64, i32)>,
    /// `(seq, frame, object, prop, pos)` of every `SpawnNpc`.
    pub spawned: Vec<(u64, u64, u32, u32, Vec3)>,
    /// Objects of the monsters that attack first (`NpcPart.active_attack` of their `SpawnNpc`).
    pub aggressive: BTreeSet<u32>,
    /// The last hit between two others in view: defender -> (attacker, frame). The playerbots leave a monster alone that another player fights.
    pub others: BTreeMap<u32, (u32, u64)>,
    /// The HP of others as last seen (`Damage.hp_after`, `SetPointParam{DST_HP}`): object -> (HP, the most seen, frame). The playerbots
    /// heal their party with it; the most seen stands in for the maximum, which no message tells.
    pub others_hp: BTreeMap<u32, (i32, i32, u64)>,
    /// `(seq, frame, object, pos, item_id, count, gold)` of every `SpawnItem`.
    pub items_spawned: Vec<(u64, u64, u32, Vec3, u32, i32, i32)>,
    /// `(seq, frame, object)` of every `DelObj`.
    pub deleted: Vec<(u64, u64, u32)>,
    /// `MeleeAttackNtf` / `RangeAttackNtf` / `SpAttack` received (other movers' attacks).
    pub attack_ntfs: u64,
    /// Monsters that named the bot as their target (`SetDestObjNtf`).
    pub aggro_msgs: u64,
    /// The own numbers.
    pub vitals: Vitals,
}

fn pos_of(o: Option<&pb::ObjCommon>) -> Vec3 {
    o.and_then(|o| o.pos.as_ref())
        .map_or(Vec3::ZERO, |p| Vec3::new(p.x, p.y, p.z))
}

impl FightLog {
    /// The sequence number of the last message recorded.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// A new global sequence number for a message of another mirror (skills, party, duel, flight), so that "A before B" holds
    /// across the mirrors too.
    pub fn stamp(&mut self) -> u64 {
        self.next()
    }

    /// `true` once the bot saw the death of `obj`.
    pub fn dead(&self, obj: u32) -> bool {
        self.deaths.iter().any(|d| d.obj == obj)
    }

    /// The projectile `id`.
    pub fn projectile(&self, id: u32) -> Option<&Projectile> {
        self.projectiles.iter().rev().find(|p| p.id == id)
    }

    // ---- handlers -------------------------------------------------------------------------------------------------

    /// `SpawnSelf`.
    pub fn on_spawn_self(&mut self, obj_id: u32, m: &pb::SpawnSelf, frame: u64) {
        self.next();
        self.me = obj_id;
        let v = &mut self.vitals;
        v.violations.clear();
        v.dead = false;
        v.exp_at_death = None;
        v.penalty_open = false;
        v.revival_requested = false;
        if let Some(mc) = &m.mover {
            v.set_hp(mc.hp, frame);
        }
        if let Some(p) = &m.player {
            v.level = p.level;
            v.int = i32::try_from(p.r#int).unwrap_or(0);
        }
        if let Some(s) = m.self_.as_ref() {
            v.mp = Some(s.mp);
            v.fp = Some(s.fp);
            v.mp_max_seen = v.mp_max_seen.max(s.mp);
            v.fp_max_seen = v.fp_max_seen.max(s.fp);
            v.exp = s.exp;
            v.skill_points = s.skill_point;
            v.gp = s.remain_gp;
        }
        if v.hp.is_some_and(|h| h < 0) {
            v.violate(format!("joined with HP {:?}", v.hp));
        }
    }

    /// `Damage` (`obj_id` = the defender).
    pub fn on_damage(&mut self, obj_id: u32, m: &pb::Damage, frame: u64) {
        let seq = self.next();
        let hit = Hit {
            seq,
            frame,
            attacker: m.attacker,
            defender: obj_id,
            damage: m.damage,
            flags: m.atk_flags,
            hp_after: m.hp_after,
            server_frame: m.server_frame,
        };
        if m.attacker == self.me && self.me != 0 {
            push_capped(&mut self.dealt, hit);
        } else if obj_id != self.me {
            if self.others.len() > 256 {
                self.others.retain(|_, (_, f)| *f + 1200 > frame);
            }
            self.others.insert(obj_id, (m.attacker, frame));
            self.note_hp(obj_id, m.hp_after, frame);
        }
        if obj_id == self.me && self.me != 0 {
            push_capped(&mut self.taken, hit);
            let v = &mut self.vitals;
            if v.dead {
                v.violate(format!(
                    "frame {frame}: damage {} to the dead character (hp_after {})",
                    m.damage, m.hp_after
                ));
            }
            if m.hp_after < 0 {
                v.violate(format!(
                    "frame {frame}: hp_after {} is negative",
                    m.hp_after
                ));
            }
            if let Some(prev) = v.hp {
                let allowed = prev
                    .saturating_sub(i32::try_from(m.damage).unwrap_or(i32::MAX))
                    .max(0)
                    .saturating_add(v.regen_allowance(frame));
                if m.hp_after > allowed {
                    v.violate(format!(
                        "frame {frame}: hit for {} left {} HP, but the character had {prev} (at most {allowed} expected)",
                        m.damage, m.hp_after
                    ));
                }
            }
            v.set_hp(m.hp_after.max(0), frame);
        }
    }

    /// `MoverDeath`.
    pub fn on_death(&mut self, obj_id: u32, m: &pb::MoverDeath, frame: u64) {
        let seq = self.next();
        push_capped(
            &mut self.deaths,
            Death {
                seq,
                frame,
                obj: obj_id,
                attacker: m.attacker,
            },
        );
        if obj_id == self.me && self.me != 0 {
            let v = &mut self.vitals;
            v.dead = true;
            v.exp_at_death = Some((v.level, v.exp));
            v.penalty_open = false;
            v.revival_requested = false;
            v.hp = Some(0);
            v.hp_frame = frame;
        } else if obj_id != 0 {
            // another mover died: its HP is 0 until it revives (a party Assist's Resurrection, session 46)
            self.note_hp(obj_id, 0, frame);
        }
    }

    /// `RevivalNtf` / `RevivalToLodestarNtf` of the bot.
    pub fn on_revival(&mut self, obj_id: u32, lodestar: bool, frame: u64) {
        let seq = self.next();
        if obj_id != self.me || self.me == 0 {
            // another mover is alive again: its HP of 0 is stale (a party Assist would revive it twice)
            self.others_hp.remove(&obj_id);
            return;
        }
        push_capped(
            &mut self.revivals,
            Revival {
                seq,
                frame,
                lodestar,
            },
        );
        let v = &mut self.vitals;
        if !v.dead {
            v.violate(format!(
                "frame {frame}: a revival of a character that is alive"
            ));
        }
        v.dead = false;
        if !v.revival_requested {
            v.penalty_open = true;
        }
        v.revival_requested = false;
        v.hp_frame = frame;
    }

    /// The bot asked for its revival (`RevivalToLodestarReq` / `RevivalReq`): the death penalty may follow, once. The
    /// server applies it first and announces the revival after it.
    pub fn on_revival_request(&mut self) {
        let v = &mut self.vitals;
        if v.dead {
            v.penalty_open = true;
            v.revival_requested = true;
        }
    }

    /// Notes the HP of another mover.
    fn note_hp(&mut self, obj: u32, hp: i32, frame: u64) {
        if self.others_hp.len() > 256 {
            self.others_hp.retain(|_, (_, _, f)| *f + 60 * 60 > frame);
        }
        let e = self.others_hp.entry(obj).or_insert((hp, hp, frame));
        *e = (hp.max(0), e.1.max(hp), frame);
    }

    /// `SetPointParam` (`obj_id` = the mover; the bot's own pools and gold, the HP of others).
    pub fn on_pool(&mut self, obj_id: u32, m: &pb::SetPointParam, frame: u64) {
        let seq = self.next();
        if obj_id != self.me || self.me == 0 {
            if m.dst == DST_HP && obj_id != 0 {
                self.note_hp(obj_id, m.value, frame);
            }
            return;
        }
        push_capped(&mut self.pools, (seq, frame, m.dst, m.value));
        let v = &mut self.vitals;
        if matches!(m.dst, DST_HP | DST_MP | DST_FP) && m.value < 0 {
            v.violate(format!("frame {frame}: pool {} set to {}", m.dst, m.value));
        }
        match m.dst {
            DST_HP => {
                if v.dead && m.value > 0 {
                    v.violate(format!(
                        "frame {frame}: HP set to {} while dead and not revived",
                        m.value
                    ));
                }
                v.set_hp(m.value.max(0), frame);
            }
            DST_MP => {
                v.mp = Some(m.value);
                v.mp_max_seen = v.mp_max_seen.max(m.value);
            }
            DST_FP => {
                v.fp = Some(m.value);
                v.fp_max_seen = v.fp_max_seen.max(m.value);
            }
            _ => {}
        }
    }

    /// `SetExperience` to the bot.
    pub fn on_experience(&mut self, m: &pb::SetExperience, frame: u64) {
        let seq = self.next();
        push_capped(
            &mut self.exp,
            ExpRecord {
                seq,
                frame,
                exp: m.exp,
                level: m.level,
                skill_point: m.skill_point,
            },
        );
        let v = &mut self.vitals;
        v.exp_messages += 1;
        if m.exp < 0 {
            v.violate(format!("frame {frame}: negative EXP {}", m.exp));
        }
        let before = (v.level, v.exp);
        let now = (m.level, m.exp);
        if v.exp_messages > 1 || before.0 != 0 {
            if now.0 < before.0 {
                v.violate(format!(
                    "frame {frame}: the level went down from {} to {} (level-down is disabled, KQ-09)",
                    before.0, now.0
                ));
            } else if now < before {
                if v.penalty_open {
                    // the penalty of the revival, once
                    v.penalty_open = false;
                } else if v.dead {
                    v.violate(format!(
                        "frame {frame}: EXP fell from {} to {} at the death (the penalty belongs to the revival, KQ-09)",
                        before.1, now.1
                    ));
                } else {
                    v.violate(format!(
                        "frame {frame}: EXP fell from {} to {} without a revival",
                        before.1, now.1
                    ));
                }
            }
        }
        if now.0 > before.0 && before.0 != 0 {
            v.level_ups += now.0 - before.0;
        }
        v.exp = m.exp;
        v.level = m.level;
        v.skill_points = m.skill_point;
    }

    /// `SetGrowthLearningPoint`.
    pub fn on_gp(&mut self, m: &pb::SetGrowthLearningPoint) {
        let seq = self.next();
        push_capped(&mut self.gp, (seq, m.remain_gp));
        self.vitals.gp = m.remain_gp;
    }

    /// `ProjectileSpawn` (`obj_id` = the shooter).
    pub fn on_projectile_spawn(&mut self, obj_id: u32, m: &pb::ProjectileSpawn, frame: u64) {
        let seq = self.next();
        push_capped(
            &mut self.projectiles,
            Projectile {
                id: m.projectile_id,
                shooter: obj_id,
                target: m.target_obj_id,
                kind: m.kind,
                spawn_seq: seq,
                spawn_frame: frame,
                hit_seq: None,
                expired: false,
            },
        );
    }

    /// `ProjectileHit`.
    pub fn on_projectile_hit(&mut self, m: &pb::ProjectileHit) {
        let seq = self.next();
        if let Some(p) = self
            .projectiles
            .iter_mut()
            .rev()
            .find(|p| p.id == m.projectile_id)
        {
            p.hit_seq = Some(seq);
            p.expired = m.expired;
        }
    }

    /// `SpawnNpc`.
    pub fn on_spawn_npc(&mut self, obj_id: u32, m: &pb::SpawnNpc, frame: u64) {
        let seq = self.next();
        let o = m.obj.as_ref();
        push_capped(
            &mut self.spawned,
            (seq, frame, obj_id, o.map_or(0, |o| o.index), pos_of(o)),
        );
        if m.npc.as_ref().is_some_and(|n| n.active_attack) {
            self.aggressive.insert(obj_id);
        }
    }

    /// `SpawnItem`.
    pub fn on_spawn_item(&mut self, obj_id: u32, m: &pb::SpawnItem, frame: u64) {
        let seq = self.next();
        let item = m.item.as_ref();
        push_capped(
            &mut self.items_spawned,
            (
                seq,
                frame,
                obj_id,
                pos_of(m.obj.as_ref()),
                item.map_or(0, |x| x.item_id),
                item.map_or(0, |x| x.num),
                item.map_or(0, |x| x.hit_point),
            ),
        );
    }

    /// `DelObj`.
    pub fn on_del_obj(&mut self, obj_id: u32, frame: u64) {
        let seq = self.next();
        self.others_hp.remove(&obj_id);
        push_capped(&mut self.deleted, (seq, frame, obj_id));
    }

    /// `DefinedText`.
    pub fn on_text(&mut self, m: &pb::DefinedText) {
        let seq = self.next();
        push_capped(&mut self.texts, (seq, m.tid));
    }

    /// A monster's attack relay or a target message that names the bot.
    pub fn on_attack_ntf(&mut self) {
        self.next();
        self.attack_ntfs += 1;
    }

    /// `SetDestObjNtf{target = the bot}` from another mover.
    pub fn on_aggro(&mut self) {
        self.aggro_msgs += 1;
    }

    // ---- queries --------------------------------------------------------------------------------------------------

    /// The `DelObj` of `obj` after sequence number `after`.
    pub fn deleted_after(&self, obj: u32, after: u64) -> Option<(u64, u64)> {
        self.deleted
            .iter()
            .find(|d| d.2 == obj && d.0 > after)
            .map(|d| (d.0, d.1))
    }

    /// Hits the bot dealt to `defender` after sequence number `after`.
    pub fn dealt_to(&self, defender: u32, after: u64) -> impl Iterator<Item = &Hit> {
        self.dealt
            .iter()
            .filter(move |h| h.defender == defender && h.seq > after)
    }
}

/// The projectile checks of S-FIGHT-03 for one shot: the `ProjectileSpawn` came first, the `ProjectileHit` after it and
/// before the `Damage` it caused (if any). Returns the problems (empty: fine).
pub fn check_projectile_order(log: &FightLog, p: &Projectile) -> Vec<String> {
    let mut out = Vec::new();
    let Some(hit_seq) = p.hit_seq else {
        out.push(format!("projectile {}: no ProjectileHit", p.id));
        return out;
    };
    if hit_seq <= p.spawn_seq {
        out.push(format!(
            "projectile {}: ProjectileHit (#{hit_seq}) is not after ProjectileSpawn (#{})",
            p.id, p.spawn_seq
        ));
    }
    if !p.expired {
        // the damage of this arrow: the first Damage to the target, dealt by the shooter, after the spawn
        let dmg = log
            .dealt
            .iter()
            .find(|h| h.defender == p.target && h.attacker == p.shooter && h.seq > p.spawn_seq);
        if let Some(d) = dmg
            && d.seq < hit_seq
        {
            out.push(format!(
                "projectile {}: the Damage (#{}) came before the ProjectileHit (#{hit_seq})",
                p.id, d.seq
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> FightLog {
        let mut l = FightLog::default();
        let join = pb::SpawnSelf {
            mover: Some(pb::MoverCommon {
                hp: 100,
                ..pb::MoverCommon::default()
            }),
            player: Some(pb::PlayerPublic {
                level: 3,
                ..pb::PlayerPublic::default()
            }),
            self_: Some(pb::PlayerSelf {
                exp: 10,
                skill_point: 4,
                ..pb::PlayerSelf::default()
            }),
            ..pb::SpawnSelf::default()
        };
        l.on_spawn_self(7, &join, 0);
        l
    }

    fn dmg(attacker: u32, damage: u32, hp_after: i32) -> pb::Damage {
        pb::Damage {
            attacker,
            damage,
            hp_after,
            ..pb::Damage::default()
        }
    }

    fn exp(exp: i64, level: u32) -> pb::SetExperience {
        pb::SetExperience {
            exp,
            level,
            ..pb::SetExperience::default()
        }
    }

    #[test]
    fn hp_follows_damage_and_a_hit_that_heals_is_a_violation() {
        let mut l = log();
        l.on_damage(7, &dmg(99, 30, 70), 10);
        assert!(l.vitals.violations.is_empty());
        assert_eq!(l.vitals.hp, Some(70));
        assert_eq!(l.taken.len(), 1);
        // 70 HP, a hit of 30 that leaves 95: not explainable by regeneration
        l.on_damage(7, &dmg(99, 30, 95), 20);
        assert_eq!(l.vitals.violations.len(), 1, "{:?}", l.vitals.violations);
        // a hit of the bot is recorded as dealt
        l.on_damage(55, &dmg(7, 12, 40), 30);
        assert_eq!(l.dealt.len(), 1);
        assert_eq!(l.vitals.violations.len(), 1);
    }

    #[test]
    fn regeneration_between_hits_is_allowed() {
        let mut l = log();
        l.on_damage(7, &dmg(99, 30, 70), 10);
        // five seconds later the character regenerated a few points
        l.on_damage(7, &dmg(99, 10, 68), 10 + 300);
        assert!(l.vitals.violations.is_empty(), "{:?}", l.vitals.violations);
    }

    #[test]
    fn a_dead_character_takes_no_damage_and_the_penalty_belongs_to_the_revival() {
        let mut l = log();
        l.on_experience(&exp(500, 25), 5);
        l.on_death(7, &pb::MoverDeath::default(), 10);
        assert!(l.vitals.dead);
        assert_eq!(l.vitals.exp_at_death, Some((25, 500)));
        // EXP falls at the death: a violation
        l.on_experience(&exp(400, 25), 11);
        assert_eq!(l.vitals.violations.len(), 1, "{:?}", l.vitals.violations);
        // damage after the death: a violation
        l.on_damage(7, &dmg(99, 5, 0), 12);
        assert_eq!(l.vitals.violations.len(), 2);

        // the clean sequence: death, the request, the penalty (the server sends it before the notification), the notification
        let mut l = log();
        l.on_experience(&exp(500, 25), 5);
        l.on_death(7, &pb::MoverDeath::default(), 10);
        l.on_revival_request();
        l.on_experience(&exp(440, 25), 19);
        l.on_revival(7, true, 20);
        assert!(l.vitals.violations.is_empty(), "{:?}", l.vitals.violations);
        // only once
        l.on_experience(&exp(400, 25), 22);
        assert_eq!(l.vitals.violations.len(), 1);

        // a revival nobody asked for (the browser's dialog) grants the penalty with its notification
        let mut l = log();
        l.on_experience(&exp(500, 25), 5);
        l.on_death(7, &pb::MoverDeath::default(), 10);
        l.on_revival(7, true, 20);
        l.on_experience(&exp(440, 25), 21);
        assert!(l.vitals.violations.is_empty(), "{:?}", l.vitals.violations);
    }

    #[test]
    fn exp_is_monotone_and_the_level_never_goes_down() {
        let mut l = log();
        l.on_experience(&exp(20, 3), 1);
        l.on_experience(&exp(5, 4), 2); // a level-up resets the bar: fine
        assert!(l.vitals.violations.is_empty());
        assert_eq!(l.vitals.level_ups, 1);
        l.on_experience(&exp(4, 4), 3); // EXP fell without a revival
        assert_eq!(l.vitals.violations.len(), 1);
        l.on_experience(&exp(0, 3), 4); // level-down
        assert_eq!(l.vitals.violations.len(), 2);
    }

    #[test]
    fn projectiles_are_checked_against_the_damage() {
        let mut l = log();
        let spawn = pb::ProjectileSpawn {
            projectile_id: 1,
            target_obj_id: 55,
            ..pb::ProjectileSpawn::default()
        };
        l.on_projectile_spawn(7, &spawn, 1);
        l.on_projectile_hit(&pb::ProjectileHit {
            projectile_id: 1,
            target_obj_id: 55,
            ..pb::ProjectileHit::default()
        });
        l.on_damage(55, &dmg(7, 12, 40), 5);
        let p = *l.projectile(1).expect("the projectile");
        assert!(check_projectile_order(&l, &p).is_empty());
        // damage before the hit
        let mut bad = log();
        bad.on_projectile_spawn(7, &spawn, 1);
        bad.on_damage(55, &dmg(7, 12, 40), 2);
        bad.on_projectile_hit(&pb::ProjectileHit {
            projectile_id: 1,
            ..pb::ProjectileHit::default()
        });
        let p = *bad.projectile(1).expect("the projectile");
        assert_eq!(check_projectile_order(&bad, &p).len(), 1);
        // no hit at all
        let mut none = log();
        none.on_projectile_spawn(7, &spawn, 1);
        let p = *none.projectile(1).expect("the projectile");
        assert_eq!(check_projectile_order(&none, &p).len(), 1);
    }
}
