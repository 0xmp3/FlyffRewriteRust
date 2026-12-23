//! Behaviour: fight a monster (#163).
//!
//! The one [`super::hunt`] chose, or the one that attacks the bot. It walks up to it, around what is in the way, and
//! swings until it is dead. The body refuses a swing from out of reach: then the bot goes after it again.

use super::hunt::{Way, WayStep};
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

/// See the module.
#[derive(Default)]
pub struct Fight {
    /// The fight that the fields below are about: the monster, and [`Target::from`], which tells two fights with the same
    /// one apart (rest, a flight or a death can end one without this behaviour).
    of: Option<(ObjId, u64)>,
    /// When it began or last hit it, and when it last hit it or came nearer.
    began: u64,
    good: u64,
    nearest: f32,
    /// It stands in reach.
    near: bool,
    /// Around something on the way.
    way: Option<Way>,
    look_at: u64,
    refused: u32,
    /// Where it stands and since when, and where it last asked anew for a walk that did not go on.
    stood: Option<(Place, u64)>,
    anew: Option<Place>,
    /// Walks straight up to it that ended against something.
    blocked: u32,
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

/// A point to run to from `danger`: straight away from it, or as near to that as the way is open.
fn away(view: &View, mind: &Mind, danger: Place) -> Option<Place> {
    let me = view.me.place;
    let from = (me.z - danger.z).atan2(me.x - danger.x);
    [0.0_f32, 0.5, -0.5, 1.0, -1.0, 1.5, -1.5]
        .into_iter()
        .map(|turn| {
            let (sin, cos) = (from + turn).sin_cos();
            Place {
                x: me.x + cos * RUN_M,
                z: me.z + sin * RUN_M,
                ..me
            }
        })
        .find(|to| mind.shared.clear(view, *to))
}

impl Fight {
    fn begin(&mut self, target: &Target, now: u64) {
        *self = Self {
            of: Some((target.id, target.from)),
            began: now,
            good: now,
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
        let to = away(view, mind, from)?;
        mind.tally.fled += 1;
        mind.leave_target(now, RUN);
        self.no_run_before = now + RUN_AGAIN;
        let walk = Action::Walk { x: to.x, z: to.z };
        self.run = Some((walk, now + RUN));
        Some(Actions::one(walk))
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
                (Action::Attack { target: id }, End::Done) if id == target.id => {
                    target.hit = true;
                    self.good = view.tick;
                    self.began = view.tick;
                    self.nearest = f32::MAX;
                    self.refused = 0;
                    self.blocked = 0;
                }
                (Action::Attack { target: id }, End::Refused) if id == target.id => {
                    self.refused += 1;
                    self.near = false;
                }
                (Action::Follow { target: id, .. }, End::Done) if id == target.id => {
                    self.near = true;
                }
                (Action::Follow { target: id, .. }, End::TimedOut) if id == target.id => {
                    self.blocked += 1;
                }
                _ => {}
            }
        }
    }

    /// Up to the monster `m`. `None`: there is no way.
    fn approach(&mut self, view: &View, mind: &mut Mind, m: &Monster) -> Option<Actions> {
        let now = view.tick;
        let on_it = |a: &&Action| matches!(a, Action::Follow { target, .. } if *target == m.id);
        let following = view.pending.iter().find(on_it).copied();
        // The server ends a follow once the bot has come up to a monster, and when that one walks on in the same tick, the
        // body waits for a walk that is over. Then it is asked again, once for each place: with the other of the two ranges
        // that mean the same (0 counts as 1), as the body takes no action a second time
        let me = view.me.place;
        if self.stood.is_none_or(|(p, _)| p != me) {
            self.stood = Some((me, now));
        }
        let still = self.stood.map_or(0, |(_, since)| now - since);
        let anew = following.is_some() && still >= STOOD && self.anew != Some(me);
        let range = match following {
            Some(Action::Follow { range, .. }) if anew => 1.0 - range,
            Some(Action::Follow { range, .. }) => range,
            _ => 0.0,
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
        self.hear(view, &mut target);
        mind.target = Some(target);
        let Some(m) = view.monsters.iter().find(|m| m.id == target.id) else {
            self.of = None;
            mind.drop_target();
            // dead, or walked out of sight
            if target.hit && far(view, target.place) <= ATTACKER_M {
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
        if !target.hit && fought_by_other(view, m) || self.refused >= REFUSED {
            mind.tally.left_to_others += 1;
            return self.leave(now, mind, LEAVE_TO_OTHER);
        }
        if now < target.from || view.pending.contains(&Action::Attack { target: m.id }) {
            return Some(Actions::none());
        }
        let d = far(view, m.place);
        if d + 1.0 < self.nearest {
            self.nearest = d;
            self.good = now;
        }
        let late = now > self.good + GIVE_UP && self.way.is_none();
        if late || now > self.began + APPROACH {
            mind.stuck(view, StuckKind::Fight, m.place, None);
            return self.leave(now, mind, LEAVE);
        }
        if self.near {
            return Some(Actions::one(Action::Attack { target: m.id }));
        }
        match self.approach(view, mind, m) {
            Some(a) => Some(a),
            None => {
                mind.stuck(view, StuckKind::Fight, m.place, None);
                self.leave(now, mind, LEAVE)
            }
        }
    }
}
