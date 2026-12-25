//! Behaviour: rest, eat, and heal with a skill (#163, #180).
//!
//! Who has a heal casts it before it eats.
//! In a fight it eats and fights on. Out of one it eats only while it has plenty, and else stands still: standing, the
//! server gives HP back every 3 seconds (sitting is faster, but the body has no action for it).
//!
//! **Pills are for emergencies** ([`EMERGENCY`]): never a meal, and never while it rests. For the server they are no food either:
//! each has a cooldown of its own, so a bot can take a pill right after a meal, and the other way round.

use super::skills::{casting, heal};
use super::{Behaviour, Mind, SECOND};
use crate::types::{Action, Actions, BagItem, View};
use flyff_common::defs::itemkind::{IK2_FOOD, IK2_POTION, IK3_PILL};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_rules::consts::NULL_ID;
use flyff_rules::consts::dst::DST_HP;

/// Out of a fight it eats only while it has more than this; the rest is for fights.
const KEEP: u32 = 10;
/// In a fight it takes a pill when its HP is below this part of the share that it eats at: at 20 % of its HP, a noob at 12.5 %.
const EMERGENCY: f32 = 0.5;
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
    /// No meal before this tick, and no pill before that one.
    next_meal: u64,
    next_pill: u64,
    /// The pill it is taking: which stack.
    pill: Option<u32>,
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

/// `item` is a pill that heals.
pub fn is_pill(item: &ItemProp) -> bool {
    item.item_kind3 == IK3_PILL && heals(item) > 0
}

/// The food in the bag, or the `pills`: the stack and the HP it gives back, the smallest first.
fn food(data: &GameData, view: &View, pills: bool) -> Vec<(BagItem, i32)> {
    let level = view.me.level;
    let mut all: Vec<_> = view
        .me
        .bag
        .iter()
        .filter_map(|b| {
            let p = data.item(b.item)?;
            let may = p.limit_level1 == NULL_ID || p.limit_level1 <= level;
            let hp = heals(p);
            (may && hp > 0 && is_pill(p) == pills).then_some((*b, hp))
        })
        .collect();
    all.sort_by_key(|(b, hp)| (*hp, b.storage_id));
    all
}

/// Of the food in its bag, or of the `pills`, the smallest that gives all of the missing HP back, else the biggest; and the ticks until it can
/// have the next. `None`: it has not more than `keep`.
fn pick(view: &View, mind: &Mind, pills: bool, keep: u32) -> Option<(BagItem, u64)> {
    let data = &mind.shared.data;
    let food = food(data, view, pills);
    if food.iter().map(|(b, _)| b.count).sum::<u32>() <= keep {
        return None;
    }
    let missing = view.me.hp.max - view.me.hp.now;
    let (b, _) = food.iter().find(|(_, hp)| *hp >= missing).or(food.last())?;
    let ready = data.item(b.item).map_or(NULL_ID, |p| p.skill_ready);
    let ready = if ready == NULL_ID { 0 } else { ready };
    let cooldown = (u64::from(ready) * SECOND).div_ceil(1000) + 1;
    Some((*b, cooldown.clamp(CHEW, LONGEST_CHEW)))
}

fn eat(b: BagItem) -> Actions {
    Actions::one(Action::UseItem {
        storage_id: b.storage_id,
    })
}

impl Rest {
    /// A meal for the `missing` HP: the smallest that gives all of it back, else the biggest. `None`: it has to wait,
    /// or has not more than `keep`.
    fn meal(&mut self, view: &View, mind: &Mind, keep: u32) -> Option<Actions> {
        if view.tick < self.next_meal {
            return None;
        }
        let (b, cooldown) = pick(view, mind, false, keep)?;
        self.next_meal = view.tick + cooldown;
        Some(eat(b))
    }

    /// A pill, by the same rule. `None`: it has none, or has just had one.
    fn pill(&mut self, view: &View, mind: &Mind) -> Option<Actions> {
        if view.tick < self.next_pill {
            return None;
        }
        let (b, cooldown) = pick(view, mind, true, 0)?;
        self.next_pill = view.tick + cooldown;
        self.pill = Some(b.storage_id);
        Some(eat(b))
    }

    fn count_meals(&mut self, view: &View, mind: &mut Mind) {
        use crate::types::End;
        for e in &view.ended {
            if let Action::UseItem { storage_id } = e.action
                && !mind.casts.is_drink(storage_id)
            {
                let next = if self.pill.take_if(|p| *p == storage_id).is_some() {
                    &mut self.next_pill
                } else {
                    &mut self.next_meal
                };
                if e.end == End::Done {
                    mind.tally.meals += 1;
                } else {
                    *next = (*next).min(view.tick + CHEW);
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
                if share < mind.habits.eat_below * EMERGENCY
                    && let Some(pill) = self.pill(view, mind)
                {
                    return Some(pill);
                }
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

#[cfg(test)]
mod tests {
    use super::super::tests::{hunter, view};
    use super::super::{Shared, Target};
    use super::*;
    use crate::types::{End, Ended, Gauge};
    use crate::world::grounds::Grounds;
    use crate::world::path::Maps;
    use flyff_common::ObjId;
    use std::sync::Arc;

    const BREAD: u32 = 1;
    const PILL: u32 = 2;

    /// Bread for 100 HP every 2.5 seconds, and a pill for 500 every 10, as in V15.
    fn shared() -> Arc<Shared> {
        let mut data = GameData::default();
        for (id, hp, ready, kind) in [(BREAD, 100, 2500, 0), (PILL, 500, 10_000, IK3_PILL)] {
            let mut p = ItemProp {
                id,
                item_kind2: IK2_FOOD,
                item_kind3: kind,
                skill_ready: ready,
                circle_time: NULL_ID,
                limit_level1: NULL_ID,
                ..Default::default()
            };
            (p.dest_param[0], p.adj_param_val[0]) = (DST_HP, hp);
            let _ = data.items.insert(id, p);
        }
        let shared = Shared::new(Arc::new(data), Maps::default(), Grounds::default());
        Arc::new(shared)
    }

    /// What it takes, and when, in so many ticks with `hp` of 1,000 HP and all of `bag`. Its stacks have the numbers of the items.
    fn takes(hp: i32, fights: bool, bag: &[u32], ticks: u64, end: End) -> Vec<(u64, u32)> {
        let shared = shared();
        let mut bot = hunter(&shared, 1);
        let mut rest = Rest::default();
        let mut v = view(0, &[]);
        v.me.hp = Gauge { now: hp, max: 1000 };
        let stack = |item: &u32| BagItem {
            storage_id: *item,
            item: *item,
            count: 50,
            worn: false,
            part: None,
            finish: Default::default(),
        };
        v.me.bag = bag.iter().map(stack).collect();
        let mut all = Vec::new();
        for tick in 0..ticks {
            v.tick = tick;
            bot.mind.target = fights.then_some(Target {
                id: ObjId(7),
                hit: true,
                place: v.me.place,
                from: 0,
            });
            let actions = rest.step(&v, &mut bot.mind).unwrap_or_default();
            v.ended.clear();
            for a in actions.as_slice() {
                let Action::UseItem { storage_id } = *a else {
                    continue;
                };
                all.push((tick, storage_id));
                v.ended.push(Ended { action: *a, end });
            }
        }
        all
    }

    /// (A casual eats in a fight below 40 %.)
    #[test]
    fn a_pill_is_for_an_emergency_in_a_fight_only() {
        let both = [BREAD, PILL];
        let pills = |hp, fights, bag: &[u32]| {
            let all = takes(hp, fights, bag, 100 * SECOND, End::Done);
            all.iter().filter(|(_, i)| *i == PILL).count()
        };
        assert_eq!(pills(199, true, &both), 10);
        assert_eq!(pills(200, true, &both), 0, "not low enough");
        assert_eq!(pills(50, false, &both), 0, "while it rests");
        // also when there is nothing else to eat
        assert_eq!(pills(200, true, &[PILL]), 0);
        assert_eq!(pills(50, false, &[PILL]), 0);
        // bread it eats in all of these
        for (hp, fights) in [(199, true), (200, true), (50, false)] {
            let all = takes(hp, fights, &both, SECOND, End::Done);
            assert!(all.iter().any(|(_, i)| *i == BREAD), "{hp} {fights}");
        }
    }

    #[test]
    fn a_pill_and_a_meal_do_not_wait_for_each_other() {
        let at = |all: &[(u64, u32)], item| {
            let same = all.iter().filter(|(_, i)| *i == item);
            same.map(|(t, _)| *t).collect::<Vec<_>>()
        };
        let all = takes(100, true, &[BREAD, PILL], 21 * SECOND, End::Done);
        // 10 seconds and 2.5, and a tick
        assert_eq!(at(&all, PILL), [0, 151, 302]);
        assert_eq!(at(&all, BREAD)[..4], [1, 40, 79, 118]);
        // what the server refuses is tried again after a second, each for itself
        let all = takes(100, true, &[BREAD, PILL], 2 * SECOND, End::Refused);
        assert_eq!(at(&all, PILL), [0, 16]);
        assert_eq!(at(&all, BREAD), [1, 17]);
    }
}
