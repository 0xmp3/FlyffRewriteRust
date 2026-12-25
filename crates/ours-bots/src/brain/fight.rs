//! Behaviour: fight a monster (#163).
//!
//! The one [`super::hunt`] chose, or the one that attacks the bot. It walks up to it, around what is in the way, and
//! hits it until it is dead: with the best skill that is ready ([`super::skills::strike`]), else with its weapon. How near it
//! goes is what that reaches: archers and mages stay away. The body refuses a hit from out of reach: then the bot goes
//! after the monster again.
//!
//! Nobody else checks for walls, so before anything that reaches further than an arm it looks whether the way to the
//! monster is open, and else walks on until it is.
//!
//! **A monster that hits the bot from where the map knows no way** (on a steep slope, for example: monsters stand there) is
//! tried once without the map, unless a portal is in between: up to it goes mostly well enough. If nothing comes of it either, the bot runs some way off, and
//! the monster comes after it to where it can be hit. Else it would take it for its attacker again and again, and stand there
//! until it is dead.

use super::hunt::{Way, WayStep};
use super::skills::{arming, casting, drink, plain, rearm, strike};
use super::{Behaviour, Mind, SECOND, StuckKind, Target, far, fought_by_other};
use crate::types::{Action, Actions, End, Monster, Place, View};
use flyff_common::ObjId;

/// A monster that hit the bot is fought when it is not further away than this, metres.
const ATTACKER_M: f32 = 15.0;
/// No hit and no metre nearer for this long: it gives the monster up.
const GIVE_UP: u64 = 10 * SECOND;
/// The longest time without a hit, also when it seems to get nearer.
const APPROACH: u64 = 60 * SECOND;
/// It leaves a monster alone for this long after it gave it up, and after somebody else fought it.
const LEAVE: u64 = 60 * SECOND;
const LEAVE_TO_OTHER: u64 = 20 * SECOND;
/// A follow under which the bot stands still for this long is over.
const STOOD: u64 = 6;
/// How often it looks whether the way to its monster is still open.
const LOOK: u64 = 5;
/// This many refused swings in a row, although it went up to it each time: the monster is another's.
const REFUSED: u32 = 4;
/// It runs this far, metres, for at most this long.
const RUN_M: f32 = 30.0;
const RUN: u64 = 7 * SECOND;
/// It runs from one fight only once in this time: a monster is mostly as fast as the bot.
const RUN_AGAIN: u64 = 30 * SECOND;
/// It runs from a boss that attacks first when it is nearer than this, metres.
const BOSS_M: f32 = 20.0;

/// Who shoots kills from this far, metres: a monster that is gone after a hit counts as dead up to here.
const KILL_M: f32 = 20.0;
/// From this near nothing is in between any more, metres.
const BESIDE_M: f32 = 3.0;
/// The longest fight with one monster. Nobody tells whether a shot does it any harm.
const LONGEST: u64 = 300 * SECOND;

/// See the module.
#[derive(Default)]
pub struct Fight {
    /// The fight that the fields below are about: the monster, and [`Target::from`], which tells two fights with the same
    /// one apart (rest, a flight or a death can end one without this behaviour).
    of: Option<(ObjId, u64)>,
    /// When it began or last hit it, and when it last hit it or came nearer.
    began: u64,
    good: u64,
    /// The first tick of the fight.
    first: u64,
    /// The last tick in which it could hit the monster: not while it heals itself.
    turn: u64,
    nearest: f32,
    /// It has come up to the monster this near: the range of its last walk there. 0: beside it.
    near: Option<f32>,
    /// Around something on the way.
    way: Option<Way>,
    look_at: u64,
    refused: u32,
    /// Where it stands and since when, and where it last asked anew for a walk that did not go on.
    stood: Option<(Place, u64)>,
    anew: Option<Place>,
    /// Walks straight up to it that ended against something.
    blocked: u32,
    /// The map knows no way to the monster, and it goes for it all the same.
    blind: bool,
    /// Runs to there, until then.
    run: Option<(Action, u64)>,
    no_run_before: u64,
}

/// A monster it left alone is fought after all when it hits the bot from this near, metres.
const HITS_M: f32 = 5.0;

/// The nearest monster that attacks the bot and that it may fight back.
pub(super) fn attacker<'a>(view: &'a View, mind: &Mind) -> Option<&'a Monster> {
    view.monsters
        .iter()
        .filter(|m| {
            let d = far(view, m.place);
            m.fighting == Some(view.me.id)
                && d <= ATTACKER_M
                && (!mind.leaves(m.id, view.tick) || d <= HITS_M && mind.is_hurt(view.tick))
        })
        .min_by(|a, b| far(view, a.place).total_cmp(&far(view, b.place)))
}

/// A hit on its target has just landed, the first one perhaps.
pub(super) fn struck(view: &View, mind: &Mind) -> bool {
    view.ended.iter().any(|e| {
        let at = match e.action {
            Action::Attack { target }
            | Action::Shoot { target }
            | Action::WandAttack { target }
            | Action::CastSkill { target, .. } => target,
            _ => return false,
        };
        e.end == End::Done && mind.target.is_some_and(|t| t.id == at)
    })
}

/// A point `metres` away to run to from `danger`: straight away from it, or as near to that as the way is open.
fn away(view: &View, mind: &Mind, danger: Place, metres: f32) -> Option<Place> {
    let me = view.me.place;
    let from = (me.z - danger.z).atan2(me.x - danger.x);
    [0.0_f32, 0.5, -0.5, 1.0, -1.0, 1.5, -1.5]
        .into_iter()
        .map(|turn| {
            let (sin, cos) = (from + turn).sin_cos();
            Place {
                x: me.x + cos * metres,
                z: me.z + sin * metres,
                ..me
            }
        })
        .find(|to| mind.shared.clear(view, *to))
}

/// Where to when the map calls every way from here closed: by turns where the bot came from, and any way that leads away from
/// `danger`, another one each time. Not into a portal.
fn out_of_here(view: &View, mind: &mut Mind, danger: Place) -> Option<Place> {
    let me = view.me.place;
    let back = mind.crumbs.first().copied();
    let back = back.filter(|p| far(view, *p) > super::CRUMB_M);
    let to = back.filter(|_| mind.dice.unit() < 0.5).unwrap_or_else(|| {
        let from = (me.z - danger.z).atan2(me.x - danger.x);
        let (sin, cos) = (from + (mind.dice.unit() - 0.5) * std::f32::consts::PI).sin_cos();
        Place {
            x: me.x + cos * RUN_M / 3.0,
            z: me.z + sin * RUN_M / 3.0,
            ..me
        }
    });
    Some(to).filter(|to| !mind.shared.is_portal_between(view, *to))
}

impl Fight {
    fn begin(&mut self, target: &Target, now: u64) {
        *self = Self {
            of: Some((target.id, target.from)),
            began: now,
            good: now,
            first: now,
            turn: now,
            nearest: f32::MAX,
            no_run_before: self.no_run_before,
            ..Self::default()
        };
    }

    /// Runs when it has to. `None`: it does not.
    fn run(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let now = view.tick;
        if let Some((walk, until)) = self.run {
            if now < until && view.pending.contains(&walk) {
                return Some(Actions::none());
            }
            self.run = None;
        }
        let level = view.me.level;
        let danger = view.monsters.iter().find(|m| {
            let d = far(view, m.place);
            m.fighting == Some(view.me.id) && d <= RUN_M && mind.is_too_strong(m, level)
                || m.aggressive && d <= BOSS_M && mind.is_boss(m)
        });
        let hp = view.me.hp;
        let losing = || {
            mind.habits.careful
                && now >= self.no_run_before
                && (hp.now as f32) < hp.max as f32 * mind.habits.rest_below * 0.5
        };
        let from = match danger {
            Some(m) => m.place,
            None if losing() => attacker(view, mind)?.place,
            None => return None,
        };
        let to = away(view, mind, from, RUN_M)?;
        Some(self.run_to(to, now, mind))
    }

    fn run_to(&mut self, to: Place, now: u64, mind: &mut Mind) -> Actions {
        mind.tally.fled += 1;
        mind.leave_target(now, RUN);
        self.no_run_before = now + RUN_AGAIN;
        let walk = Action::Walk { x: to.x, z: to.z };
        self.run = Some((walk, now + RUN));
        Actions::one(walk)
    }

    /// It could not get at the monster `m`, or not harm it. One that is at the bot does not let it go: the bot runs, and further
    /// off another way may be open.
    fn give_up(&mut self, view: &View, mind: &mut Mind, m: &Monster) -> Option<Actions> {
        mind.stuck(view, StuckKind::Fight, m.place, None);
        let hits = m.fighting == Some(view.me.id) && mind.is_hurt(view.tick);
        let known = |metres| away(view, mind, m.place, metres);
        let to = known(RUN_M).or_else(|| known(RUN_M / 3.0));
        let to = if hits {
            to.or_else(|| out_of_here(view, mind, m.place))
        } else {
            None
        };
        match to {
            Some(to) => {
                self.of = None;
                Some(self.run_to(to, view.tick, mind))
            }
            None => self.leave(view.tick, mind, LEAVE),
        }
    }

    /// It gives its monster up for `ticks`.
    fn leave(&mut self, now: u64, mind: &mut Mind, ticks: u64) -> Option<Actions> {
        self.of = None;
        mind.leave_target(now, ticks);
        mind.pause(now);
        Some(Actions::none())
    }

    /// What became of the actions about monster `id`.
    fn hear(&mut self, view: &View, target: &mut Target) {
        for e in &view.ended {
            match (e.action, e.end) {
                // (also when somebody else killed it just before the swing landed)
                (
                    Action::Attack { target: id }
                    | Action::Shoot { target: id }
                    | Action::WandAttack { target: id }
                    | Action::CastSkill { target: id, .. },
                    End::Done,
                ) if id == target.id => {
                    target.hit = true;
                    self.good = view.tick;
                    self.began = view.tick;
                    self.nearest = f32::MAX;
                    self.refused = 0;
                    self.blocked = 0;
                }
                (
                    Action::Attack { target: id }
                    | Action::Shoot { target: id }
                    | Action::WandAttack { target: id },
                    End::Refused,
                ) if id == target.id => {
                    self.refused += 1;
                    self.near = None;
                }
                // that can have many reasons, and the skill waits a while now: not a sign of another player
                (Action::CastSkill { target: id, .. }, End::Refused) if id == target.id => {
                    self.near = None;
                }
                (Action::Follow { target: id, range }, End::Done) if id == target.id => {
                    self.near = Some(if range <= 1.0 { 0.0 } else { range });
                }
                (Action::Follow { target: id, .. }, End::TimedOut) if id == target.id => {
                    self.blocked += 1;
                }
                _ => {}
            }
        }
    }

    /// Up to `reach` metres from the monster `m`. `None`: there is no way.
    fn approach(
        &mut self,
        view: &View,
        mind: &mut Mind,
        m: &Monster,
        reach: f32,
    ) -> Option<Actions> {
        let now = view.tick;
        let on_it = |a: &&Action| matches!(a, Action::Follow { target, .. } if *target == m.id);
        let following = view.pending.iter().find(on_it).copied();
        // The server ends a follow once the bot has come up to a monster, and when that one walks on in the same tick, the
        // body waits for a walk that is over. Then it is asked again, once for each place: with the other of the two ranges
        // that mean the same (0 counts as 1; from afar half a metre less), as the body takes no action a second time
        let me = view.me.place;
        if self.stood.is_none_or(|(p, _)| p != me) {
            self.stood = Some((me, now));
        }
        let still = self.stood.map_or(0, |(_, since)| now - since);
        let anew = following.is_some() && still >= STOOD && self.anew != Some(me);
        let range = match following {
            Some(Action::Follow { range, .. }) if anew && range <= 1.0 => 1.0 - range,
            Some(Action::Follow { range, .. }) if anew && range == reach => range - 0.5,
            Some(Action::Follow { .. }) if anew => reach,
            Some(Action::Follow { range, .. }) => range,
            _ => reach,
        };
        let follow = Action::Follow {
            target: m.id,
            range,
        };
        if anew && self.way.is_none() && mind.shared.clear(view, m.place) {
            self.anew = Some(me);
            return Some(Actions::one(follow));
        }
        let following = following.is_some();
        if self.blind {
            // one try, straight on, but never into a portal
            let stop = self.blocked > 0 || mind.shared.is_portal_between(view, m.place);
            return (!stop).then(|| {
                if following {
                    Actions::none()
                } else {
                    Actions::one(follow)
                }
            });
        }
        let look = now >= self.look_at;
        if look {
            self.look_at = now + LOOK;
        }
        if let Some(way) = &mut self.way {
            // straight on as soon as that is possible, but not where that has just failed
            let open = look && self.blocked == 0 && mind.shared.clear(view, m.place);
            if !open {
                match way.step(view, mind) {
                    WayStep::Go(a) => return Some(a),
                    WayStep::NoWay => return None,
                    WayStep::There => {}
                }
            }
            self.way = None;
            // on the way round it may have been further away than before
            self.good = now;
            self.nearest = f32::MAX;
        } else if following && !look {
            return Some(Actions::none());
        }
        if self.blocked > 1 {
            return None;
        }
        let failed = std::mem::take(&mut self.blocked) > 0;
        // the way to a monster that walks can come to lead through a wall, or a portal
        if failed || !mind.shared.clear(view, m.place) {
            self.blocked = u32::from(failed);
            let mut way = Way::new(m.place, 1.5);
            let first = way.step(view, mind);
            self.way = Some(way);
            return match first {
                WayStep::Go(a) => Some(a),
                WayStep::There => Some(Actions::one(follow)),
                WayStep::NoWay => None,
            };
        }
        Some(if following {
            Actions::none()
        } else {
            Actions::one(follow)
        })
    }
}

impl Behaviour for Fight {
    fn name(&self) -> &'static str {
        "fight"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let now = view.tick;
        // whatever it asked for now would take the place of the cast
        if casting(view) {
            let on_itself =
                |a: &Action| matches!(a, Action::CastSkill { target, .. } if *target == view.me.id);
            if !view.pending.iter().any(on_itself) {
                self.turn = now;
            }
            return Some(Actions::none());
        }
        if let Some(run) = self.run(view, mind) {
            return Some(run);
        }
        // whoever attacks it comes before a monster it is only on its way to
        if !mind.target.is_some_and(|t| t.hit)
            && let Some(m) = attacker(view, mind)
            && mind.target.is_none_or(|t| t.id != m.id)
            && mind.shared.claim_attacker(m.id, mind.index, now)
        {
            mind.drop_target();
            mind.target = Some(Target {
                id: m.id,
                hit: false,
                place: m.place,
                from: now + mind.dice.ticks(mind.habits.react),
            });
        }
        let mut target = mind.target?;
        if self.of != Some((target.id, target.from)) {
            self.begin(&target, now.max(target.from));
        }
        // Healing itself takes a second, and in a hard fight it does so ten times in a row. That is no sign that it cannot reach the
        // monster: the clock stands still meanwhile (not that of the whole fight)
        let healed = now.saturating_sub(self.turn + 1);
        self.good += healed;
        self.began += healed;
        self.turn = self.turn.max(now);
        self.hear(view, &mut target);
        mind.target = Some(target);
        let Some(m) = view.monsters.iter().find(|m| m.id == target.id) else {
            self.of = None;
            mind.drop_target();
            // dead, or walked out of sight
            if target.hit && far(view, target.place) <= KILL_M {
                mind.tally.kills += 1;
                mind.kills.push((target.place, now));
                mind.pause_after_kill(now);
            } else {
                mind.pause(now);
            }
            return None;
        };
        target.place = m.place;
        mind.target = Some(target);
        if self.refused >= REFUSED && m.fighting == Some(view.me.id) {
            return self.give_up(view, mind, m);
        }
        if !target.hit && fought_by_other(view, m) || self.refused >= REFUSED {
            mind.tally.left_to_others += 1;
            return self.leave(now, mind, LEAVE_TO_OTHER);
        }
        let hits = |a: &Action| {
            matches!(
                a,
                Action::Attack { .. } | Action::Shoot { .. } | Action::WandAttack { .. }
            )
        };
        if now < target.from || view.pending.iter().any(hits) || arming(view) {
            return Some(Actions::none());
        }
        // the weapon it fights with, if it was caught with another one; and it drinks on the way
        if let Some(a) = rearm(view, mind).or_else(|| drink(view, mind).map(Actions::one)) {
            return Some(a);
        }
        let d = far(view, m.place);
        if d + 1.0 < self.nearest {
            self.nearest = d;
            self.good = now;
        }
        let late = now > self.good + GIVE_UP && self.way.is_none();
        if late || now > self.began + APPROACH || now > self.first + LONGEST {
            return self.give_up(view, mind, m);
        }
        let plain = plain(&mind.shared.data, &view.me, m.id);
        // (a bow without arrows and without a skill for it: nothing to fight with)
        let Some((hit, reach)) = strike(view, mind, m.id, m.kind).or(plain) else {
            mind.stuck(view, StuckKind::Fight, m.place, None);
            return self.leave(now, mind, LEAVE);
        };
        if self.near.is_some_and(|n| n <= reach) {
            if reach == 0.0 || d <= BESIDE_M || self.blind || mind.shared.clear(view, m.place) {
                return Some(Actions::one(hit));
            }
            self.near = None;
        }
        if let Some(a) = self.approach(view, mind, m, reach) {
            return Some(a);
        }
        if !self.blind && m.fighting == Some(view.me.id) {
            (self.blind, self.way, self.blocked) = (true, None, 0);
            if let Some(a) = self.approach(view, mind, m, reach) {
                return Some(a);
            }
        }
        self.give_up(view, mind, m)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{hunter, shared, view};
    use super::super::{HURT_TICKS, Shared};
    use super::*;
    use crate::types::{End, Ended};
    use crate::world::grounds::Grounds;
    use crate::world::path::tests::{FLAT, maps};
    use flyff_sim::num::Vec3;
    use std::sync::Arc;

    /// A monster hits the bot from 4 m away, and there are walls on all sides of a square around `x`, `half` as wide as that in
    /// metres. What the bot asks for until it runs, and where to and when that is.
    fn hit_from_behind_walls(x: f32, half: f32) -> (Vec<Action>, Option<(u64, f32)>) {
        let wall = |x1, z1, x2, z2| (Vec3::new(x1, 45.0, z1), Vec3::new(x2, 55.0, z2));
        let (a, b, c, d) = (x - half, x + half, 100.0 - half, 100.0 + half);
        let walls = [
            wall(a, c, a + 0.2, d),
            wall(b - 0.2, c, b, d),
            wall(a, c, b, c + 0.2),
            wall(a, d - 0.2, b, d),
        ];
        let shared = Shared::new(
            Arc::default(),
            maps(|_, _| FLAT, &walls),
            Grounds::default(),
        );
        let shared = Arc::new(shared);
        let mut bot = hunter(&shared, 1);
        let mut fight = Fight::default();
        let mut v = view(100, &[]);
        let here = v.me.place;
        let at = |x| Place {
            x,
            z: 100.0,
            ..here
        };
        (v.me.place, v.me.y) = (at(100.0), FLAT);
        let m = Monster {
            id: ObjId(7),
            kind: 1,
            level: 1,
            place: at(104.0),
            aggressive: true,
            fighting: Some(v.me.id),
        };
        v.monsters.push(m);
        let (mut asked, mut ran) = (Vec::new(), None);
        for tick in 100..100 + 10 * SECOND {
            v.tick = tick;
            bot.mind.look(&v);
            // a hit every second
            bot.mind.hurt_at = Some(tick - tick % SECOND);
            assert!(tick % SECOND <= HURT_TICKS);
            let actions = fight.step(&v, &mut bot.mind);
            v.ended.clear();
            // the walls stop it at once
            for a in actions.iter().flat_map(|a| a.as_slice()) {
                asked.push(*a);
                // (steps aside on a way are walks too)
                if let Action::Walk { x, z } = *a
                    && bot.mind.tally.fled > 0
                {
                    ran = Some((tick, Place { x, z, ..v.me.place }));
                }
                let end = End::TimedOut;
                v.ended.push(Ended { action: *a, end });
            }
            if ran.is_some() {
                break;
            }
        }
        let ran = ran.map(|(tick, to)| (tick - 100, to.distance(m.place).unwrap()));
        (asked, ran)
    }

    /// A Ringmaster of 118 heals itself ten times and more in a row, and stands beside its monster all the while (#229).
    #[test]
    fn healing_itself_for_long_is_no_reason_to_give_a_monster_up() {
        // the first look at the monster, `pause` seconds in which no hit lands, and then: does it fight on?
        let fights_on = |heals: bool, pause: u64| {
            let mut bot = hunter(&Arc::new(shared()), 1);
            let mut fight = Fight::default();
            let mut v = view(100, &[]);
            v.monsters.push(Monster {
                id: ObjId(7),
                kind: 1,
                level: 1,
                place: v.me.place,
                aggressive: true,
                fighting: Some(v.me.id),
            });
            bot.mind.target = Some(Target {
                id: ObjId(7),
                hit: true,
                place: v.me.place,
                from: 0,
            });
            fight.step(&v, &mut bot.mind);
            if heals {
                v.pending.push(Action::CastSkill {
                    skill: 44,
                    target: v.me.id,
                });
            }
            for _ in 0..pause * SECOND {
                v.tick += 1;
                fight.step(&v, &mut bot.mind);
            }
            v.pending.clear();
            v.tick += 1;
            fight.step(&v, &mut bot.mind);
            bot.mind.target.is_some() && bot.mind.tally.stuck.is_empty()
        };
        assert!(fights_on(true, 20));
        // longer than any approach may take
        assert!(fights_on(true, 90));
        assert!(fights_on(false, 9));
        assert!(!fights_on(false, 20), "it hits nothing, and stays");
        // but not for ever
        assert!(!fights_on(true, 301));
    }

    /// On a server it is a steep slope that the monster stands on, or the bot.
    #[test]
    fn it_does_not_stand_there_and_die_when_it_cannot_reach_what_hits_it() {
        for (around, x, half) in [("the monster", 105.0, 3.0), ("the bot", 100.0, 1.5)] {
            let (asked, ran) = hit_from_behind_walls(x, half);
            let follow = |a: &Action| matches!(a, Action::Follow { .. });
            assert!(
                asked.iter().any(follow),
                "{around}: no try without the map: {asked:?}"
            );
            let (tick, far) = ran.unwrap_or_else(|| panic!("{around}: it stands there: {asked:?}"));
            assert!(tick < 3 * SECOND, "{around}: only after {tick}");
            assert!(far > 8.0, "{around}: {far} m");
        }
    }
}
