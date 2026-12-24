//! Behaviour: rest, eat, and heal with a skill (#163, #180).
//!
//! Who has a heal casts it before it eats.
//! In a fight it eats and fights on. Out of one it eats only while it has plenty, and else stands still: standing, the
//! server gives HP back every 3 seconds (sitting is faster, but the body has no action for it).

use super::skills::{casting, heal};
use super::{Behaviour, Mind, SECOND};
use crate::types::{Action, Actions, BagItem, View};
use flyff_common::defs::itemkind::{IK2_FOOD, IK2_POTION};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_rules::consts::NULL_ID;
use flyff_rules::consts::dst::DST_HP;

/// Out of a fight it eats only while it has more than this; the rest is for fights.
const KEEP: u32 = 10;
/// The longest rest, and how long it hunts on after one that did not help.
const LONGEST: u64 = 90 * SECOND;
const NO_REST: u64 = 60 * SECOND;
/// The least time between two meals, and after a refused one.
const CHEW: u64 = SECOND;
/// A meal's cooldown is never taken for longer than this: a wrong value would starve the bot.
const LONGEST_CHEW: u64 = 30 * SECOND;

/// See the module.
#[derive(Default)]
pub struct Rest {
    /// Standing still since this tick.
    since: Option<u64>,
    /// No rest before this tick.
    not_before: u64,
    /// No meal before this tick.
    next_meal: u64,
}

/// The HP that `item` gives back at once; 0 when it is no food.
pub fn heals(item: &ItemProp) -> i32 {
    // what works over a time (`circle_time`) is no meal
    if !matches!(item.item_kind2, IK2_FOOD | IK2_POTION) || item.circle_time != NULL_ID {
        return 0;
    }
    let slots = item.dest_param.iter().zip(&item.adj_param_val);
    slots
        .filter(|(dst, v)| **dst == DST_HP && **v > 0)
        .map(|(_, v)| *v)
        .sum()
}

/// The food in the bag: the stack and the HP it gives back, the smallest first.
fn food(data: &GameData, view: &View) -> Vec<(BagItem, i32)> {
    let level = view.me.level;
    let mut all: Vec<_> = view
        .me
        .bag
        .iter()
        .filter_map(|b| {
            let p = data.item(b.item)?;
            let may = p.limit_level1 == NULL_ID || p.limit_level1 <= level;
            let hp = heals(p);
            (may && hp > 0).then_some((*b, hp))
        })
        .collect();
    all.sort_by_key(|(b, hp)| (*hp, b.storage_id));
    all
}

impl Rest {
    /// A meal for the `missing` HP: the smallest that gives all of it back, else the biggest. `None`: it has to wait,
    /// or has not more than `keep`.
    fn meal(&mut self, view: &View, mind: &mut Mind, keep: u32) -> Option<Actions> {
        if view.tick < self.next_meal {
            return None;
        }
        let data = &mind.shared.data;
        let food = food(data, view);
        if food.iter().map(|(b, _)| b.count).sum::<u32>() <= keep {
            return None;
        }
        let missing = view.me.hp.max - view.me.hp.now;
        let (b, _) = food.iter().find(|(_, hp)| *hp >= missing).or(food.last())?;
        let ready = data.item(b.item).map_or(NULL_ID, |p| p.skill_ready);
        let ready = if ready == NULL_ID { 0 } else { ready };
        let cooldown = (u64::from(ready) * SECOND).div_ceil(1000) + 1;
        self.next_meal = view.tick + cooldown.clamp(CHEW, LONGEST_CHEW);
        Some(Actions::one(Action::UseItem {
            storage_id: b.storage_id,
        }))
    }

    fn count_meals(&mut self, view: &View, mind: &mut Mind) {
        use crate::types::End;
        for e in &view.ended {
            if let Action::UseItem { storage_id } = e.action
                && !mind.casts.is_drink(storage_id)
            {
                if e.end == End::Done {
                    mind.tally.meals += 1;
                } else {
                    self.next_meal = self.next_meal.min(view.tick + CHEW);
                }
            }
        }
    }
}

impl Behaviour for Rest {
    fn name(&self) -> &'static str {
        "rest"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        self.count_meals(view, mind);
        let (now, hp) = (view.tick, view.me.hp);
        let share = hp.now as f32 / hp.max.max(1) as f32;
        // its own target counts once it was hit; before that it can still turn away and rest
        let fights = mind.target.is_some_and(|t| t.hit)
            || super::fight::struck(view, mind)
            || super::fight::attacker(view, mind).is_some();
        if fights {
            self.since = None;
            if share < mind.habits.eat_below && !casting(view) {
                return heal(view, mind, true).or_else(|| self.meal(view, mind, 0));
            }
            return None;
        }
        // hit by a monster it has left, or from further away: no fight of its own, but no time to save food either
        if share < mind.habits.eat_below
            && !casting(view)
            && mind.is_hurt(now)
            && let Some(eat) = self.meal(view, mind, 0)
        {
            return Some(eat);
        }
        // in town nobody rests: food is what it came for, and its time there is short
        if mind.trip.is_some() {
            self.since = None;
            return None;
        }
        // the end of a cast is awaited by the behaviour that comes next
        if casting(view) && self.since.is_none() {
            return None;
        }
        match self.since {
            None if share >= mind.habits.rest_below || now < self.not_before => return None,
            // the drop first: nobody sits down beside it
            None if super::loot::next(view, mind).is_some() => return None,
            None => {
                self.since = Some(now);
                mind.tally.rests += 1;
                // the next monster is a new thing to react to
                mind.in_flow = false;
                mind.drop_target();
            }
            Some(since) if share >= mind.habits.rest_until => {
                tracing::trace!(target: "ours::bots", bot = mind.index.0, ticks = now - since, "rested");
                self.since = None;
                return None;
            }
            Some(since) if now > since + LONGEST => {
                self.since = None;
                self.not_before = now + NO_REST;
                return None;
            }
            Some(_) => {}
        }
        let heals = heal(view, mind, false);
        Some(
            heals
                .or_else(|| self.meal(view, mind, KEEP))
                .unwrap_or_default(),
        )
    }
}
