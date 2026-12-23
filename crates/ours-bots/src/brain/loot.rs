//! Behaviour: pick up what a kill dropped (#163).
//!
//! Only what lies where one of the bot's own kills fell. The drops of others are theirs, and the view does not say
//! whose an item is.

use super::hunt::{Way, WayStep};
use super::jobs::keeps_room;
use super::{Behaviour, Mind, SECOND, StuckKind, far};
use crate::types::{Action, Actions, End, GroundItem, View};
use flyff_common::ObjId;
use flyff_common::defs::itemkind::IK1_GOLD;

/// A drop lies at most this far from where its monster fell, metres.
const SPREAD_M: f32 = 4.0;
/// It does not go back further than this for a drop.
const REACH_M: f32 = 20.0;
/// From this near it bends down for it, whatever is beside it, metres.
const BESIDE_M: f32 = 1.5;
/// A kill's drops are forgotten after this.
const FORGET: u64 = 40 * SECOND;
/// Between two items, at least and at most.
const NEXT: (u64, u64) = (2, 6);
/// The items it could not get are remembered up to this many.
const SKIPPED: usize = 64;

/// See the module.
#[derive(Default)]
pub struct Loot {
    /// The item it is after, and the tick it bends down at.
    item: Option<(GroundItem, u64)>,
    /// To that item, when something is between.
    way: Option<Way>,
    /// The tick it was last done with an item.
    last: u64,
}

/// The nearest drop of the bot's own kills that it has not given up on. Penya only, when the bag has to keep its last slots
/// ([`keeps_room`]).
pub(super) fn next(view: &View, mind: &Mind) -> Option<GroundItem> {
    let own = |i: &GroundItem| {
        mind.kills.iter().any(|(p, at)| {
            view.tick.saturating_sub(*at) <= FORGET
                && p.distance(i.place).is_some_and(|d| d <= SPREAD_M)
        })
    };
    let penya = |i: &GroundItem| {
        let p = mind.shared.data.item(i.item);
        p.is_some_and(|p| p.item_kind1 == IK1_GOLD)
    };
    let full = keeps_room(&view.me);
    view.items
        .iter()
        .filter(|i| !full || penya(i))
        .filter(|i| far(view, i.place) <= REACH_M && !mind.no_loot.contains(&i.id) && own(i))
        .min_by(|a, b| far(view, a.place).total_cmp(&far(view, b.place)))
        .copied()
}

/// It does not try for this item again.
fn leave(mind: &mut Mind, item: ObjId) {
    mind.tally.loot_left += 1;
    if mind.no_loot.len() >= SKIPPED {
        mind.no_loot.remove(0);
    }
    mind.no_loot.push(item);
}

impl Behaviour for Loot {
    fn name(&self) -> &'static str {
        "loot"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let now = view.tick;
        mind.kills
            .retain(|(_, at)| now.saturating_sub(*at) <= FORGET);
        if let Some((item, _)) = self.item {
            let take = Action::PickUp { item: item.id };
            if let Some(e) = view.ended.iter().find(|e| e.action == take) {
                self.item = None;
                self.way = None;
                self.last = now;
                match e.end {
                    End::Done => {
                        mind.tally.looted += 1;
                        // the last one: up again, and only then to the next monster
                        let up = now + mind.dice.ticks(NEXT);
                        mind.idle_until = mind.idle_until.max(up);
                    }
                    // something else came first, a fight: it may come back for it
                    End::Replaced => {}
                    End::Refused => leave(mind, item.id),
                    End::TimedOut => {
                        mind.stuck(view, StuckKind::Loot, item.place, None);
                        leave(mind, item.id);
                    }
                }
            } else if view.pending.contains(&take) {
                return Some(Actions::none());
            }
        }
        // also when it already had one in mind: that one may be gone
        let Some(item) = next(view, mind) else {
            self.item = None;
            return None;
        };
        let from = match self.item {
            Some((i, from)) if i.id == item.id => from,
            _ => {
                let quick = now.saturating_sub(self.last) < SECOND;
                let wait = if quick { NEXT } else { mind.habits.react };
                self.way = None;
                let from = now + mind.dice.ticks(wait);
                self.item = Some((item, from));
                from
            }
        };
        if now < from {
            return Some(Actions::none());
        }
        // the body walks straight to it: around a fence (or a portal) first
        if self.way.is_none() && !mind.shared.clear(view, item.place) {
            self.way = Some(Way::new(item.place, BESIDE_M));
        }
        if let Some(way) = &mut self.way {
            match way.step(view, mind) {
                WayStep::Go(a) => return Some(a),
                WayStep::There => {}
                WayStep::NoWay => {
                    leave(mind, item.id);
                    self.item = None;
                    self.way = None;
                    return Some(Actions::none());
                }
            }
        }
        Some(Actions::one(Action::PickUp { item: item.id }))
    }
}
