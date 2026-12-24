//! Behaviour: die, wait, revive (#163).

use super::{Behaviour, Mind, SECOND};
use crate::types::{Action, Actions, View};

/// How long a dead bot lies there, at least and at most: about the 10 s the old bots waited for a Resurrection.
const LIE: (u64, u64) = (6 * SECOND, 14 * SECOND);
/// A moment to look around at the lodestar.
const GET_UP: (u64, u64) = (SECOND, 4 * SECOND);
/// After a revival that did not come, the next try.
const AGAIN: u64 = 2 * SECOND;

/// See the module.
#[derive(Default)]
pub struct Death {
    /// Dead, and revives at this tick.
    revive_at: Option<u64>,
}

impl Behaviour for Death {
    fn name(&self) -> &'static str {
        "death"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let now = view.tick;
        if !view.me.dead {
            if self.revive_at.take().is_some() {
                mind.idle_until = now + mind.dice.ticks(GET_UP);
            }
            return None;
        }
        let at = match self.revive_at {
            Some(at) => at,
            None => {
                mind.tally.deaths += 1;
                if let Some(ground) = mind.ground {
                    let before = mind.killer.filter(|(g, _)| *g == ground);
                    mind.killer = Some((ground, before.map_or(1, |(_, n)| n + 1)));
                }
                mind.drop_target();
                // a journey ends here
                mind.errand = None;
                // its drops are too far away once it has walked back
                mind.kills.clear();
                *self.revive_at.insert(now + mind.dice.ticks(LIE))
            }
        };
        if now < at || view.pending.contains(&Action::Revive) {
            return Some(Actions::none());
        }
        // if nothing comes of it, it is asked again
        self.revive_at = Some(now + AGAIN);
        Some(Actions::one(Action::Revive))
    }
}
