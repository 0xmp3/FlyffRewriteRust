//! Behaviour: change the job at level 15 and at 60, and get the first weapon for it (#183, #221).
//!
//! The server does both for the bot: it changes the job as the NPC does ([`Action::ChangeJob`]), and gives what the class
//! fights with ([`Action::Give`]), which the bot then puts on. The new stat and skill points are spent by [`super::points`]
//! and [`super::skills`], as any others.
//!
//! **What it gets** ([`arms`]): weapon, arrows, shield and second weapon of a bot that starts at level 15
//! (`roster::levels::Start`), each only when it has nothing of the kind. No armour: what it wore as a Vagrant still fits.
//!
//! **Nothing is remembered.** What is missing is read from the bag at every look, so a bot that left the world between its new
//! job and its weapon goes on there at its next login.
//!
//! **The second job** ([`second`]) comes at level 60, where a first job earns no more EXP. Stats stay, and most go on with the weapon
//! they have. A Blade needs one in each hand now and a Knight one for both, so these two are given what a shop would sell them
//! at 60 ([`new_weapon`]): two for the Blade, unless it has some that are as good. From then on [`super::gear`] sees to it, and
//! from level 70 on to all of it. It is not done on a trip to town, where a weapon that is not on yet would be sold.
//!
//! **Room.** Nobody changes its job without room in the bag for all of that: a mage with a sword would be worse off than the
//! Vagrant it was. So that there is room, a Vagrant leaves the last slots free ([`keeps_room`]). A bot of 60 does not: it goes to
//! town when its bag is nearly full, and has room once it has sold its loot. The same when the bag fills up between its new weapons.

use super::gear::{self, Slot, Step, Who};
use super::{Behaviour, Mind, SECOND};
use crate::roster::classes::{self, Beside, FIRST_JOB_LEVEL, SECOND_JOB_LEVEL};
use crate::roster::levels::Start;
use crate::types::{Action, Actions, BagItem, BotIndex, Class, Me, View};
use flyff_common::defs::itemkind::{IK3_ARROW, IK3_SHIELD};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::neuz::{PARTS_LWEAPON, PARTS_RWEAPON, PARTS_SHIELD};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_game::item::inventory::BAG_SLOTS_42;
use flyff_rules::consts::NULL_ID;

/// The most things any class gets: a Billposter's knuckles, shield and stick. As many slots do for a second job: a Knight's
/// weapon, and the two things that come off for it.
pub const MOST: usize = 3;
/// What did not work is tried again after this. It hunts meanwhile.
const AGAIN: u64 = 60 * SECOND;

/// See the module.
#[derive(Default)]
pub struct Jobs {
    /// What its class fights with, looked up once.
    arms: Option<Vec<Arm>>,
    /// The weapon that its second job brings, looked up once ([`new_weapon`]).
    new_weapon: Option<Option<u32>>,
    /// What it asked for last.
    asked: Option<Action>,
    /// Nothing more before this tick.
    not_before: u64,
}

/// One thing a class fights with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arm {
    /// What the server gives (`ItemProp` id).
    pub item: u32,
    /// How many.
    pub count: u32,
    /// Its kind (`IK3_*`): something else of that kind will do as well.
    pub kind: u32,
    /// The part it is worn on; `None`: it stays in the bag.
    pub part: Option<u32>,
    /// Something of that kind has to be at least this good. Else the sword of a Vagrant would do for a Mercenary.
    least: u64,
}

fn score(p: &ItemProp) -> u64 {
    u64::from(p.ability_min) + u64::from(p.ability_max)
}

/// What bot `index` of `class` fights with from the job change on, the most important first.
pub fn arms(data: &GameData, index: BotIndex, class: Class) -> Vec<Arm> {
    let main = classes::weapon(class, index);
    // (of all this nothing is made for men or women only)
    let start = Start::of(data, index, class, 0, FIRST_JOB_LEVEL);
    let all = start.gear.iter().filter_map(|g| {
        let p = data.item(g.item)?;
        let kind = p.item_kind3;
        let own = kind == main || matches!(kind, IK3_ARROW | IK3_SHIELD) || !g.worn;
        own.then(|| Arm {
            item: g.item,
            count: g.count,
            kind,
            part: g.worn.then_some(p.parts),
            least: if kind == main { score(p) } else { 0 },
        })
    });
    let mut all: Vec<Arm> = all.collect();
    // (the arrows need the bow in hand)
    all.sort_by_key(|a| (a.kind != main, a.part.is_none()));
    all
}

impl Arm {
    /// `p` will do for this, for a bot of this level and job.
    fn is(&self, p: &ItemProp, level: u32, job: u32) -> bool {
        p.item_kind3 == self.kind
            && score(p) >= self.least
            && (p.limit_level1 == NULL_ID || p.limit_level1 <= level)
            && (p.item_job == NULL_ID || p.item_job == JOB_VAGRANT || p.item_job == job)
    }

    /// The best the bot has for this, once it has `job`; of equally good ones what it wears.
    fn held<'a>(&self, data: &GameData, me: &'a Me, job: u32) -> Option<&'a BagItem> {
        let fits = |b: &&BagItem| data.item(b.item).is_some_and(|p| self.is(p, me.level, job));
        let good = |b: &&BagItem| (data.item(b.item).map_or(0, score), b.worn);
        me.bag.iter().filter(fits).max_by_key(good)
    }
}

/// The free slots of the bag, counted as in retail's bag of 42.
fn free(me: &Me) -> usize {
    let full = me.bag.iter().filter(|b| !b.worn).count();
    usize::from(BAG_SLOTS_42).saturating_sub(full)
}

/// The bot leaves items where they are: the last free slots are for what its first job brings.
pub(super) fn keeps_room(me: &Me) -> bool {
    me.job == JOB_VAGRANT && free(me) <= MOST
}

/// What a bot whose class fights with `arms` has to ask for next. `None`: nothing, or there is no room for it. (The weapons
/// for two hands that leave no place for a shield are for second jobs.)
fn next(data: &GameData, me: &Me, class: Class, arms: &[Arm]) -> Option<Action> {
    let job = classes::first_job(class);
    if me.job == JOB_VAGRANT {
        let missing = arms.iter().filter(|a| a.held(data, me, job).is_none());
        return (missing.count() <= free(me)).then_some(Action::ChangeJob { job });
    }
    let on = |part| {
        let worn = me.bag.iter().find(|b| b.part == Some(part))?;
        data.item(worn.item)
    };
    let hand = on(PARTS_RWEAPON);
    let spare = classes::spare_weapon(class);
    // the stick is out for a buff: what gave way to it comes back by itself (`skills::rearm`)
    let buffs = spare.is_some() && hand.map(|p| p.item_kind3) == spare;
    // arrows are given with the job only. Later it has to buy them, so not to an archer who has grown out of its first bow
    let is_first = |b: &BagItem| arms.first().is_some_and(|a| a.item == b.item);
    let begins = me.level == FIRST_JOB_LEVEL || me.bag.iter().any(is_first);
    let mut wanted = arms.iter().filter(|a| a.kind != IK3_ARROW || begins);
    wanted.find_map(|a| {
        let Some(b) = a.held(data, me, job) else {
            let (item, count) = (a.item, a.count);
            return (free(me) > 0).then_some(Action::Give { item, count });
        };
        let part = a.part.filter(|_| !buffs)?;
        let there = on(part).is_some_and(|p| a.is(p, me.level, job));
        (!there && !b.worn).then_some(Action::Equip {
            storage_id: b.storage_id,
            part,
        })
    })
}

/// The weapon (`ItemProp` id) that the server gives a bot of `class` and `sex` (0 male, 1 female) for its second job: the best of
/// the shops at level 60 for the way it fights from now on. `None`: it goes on with what it has.
pub fn new_weapon(who: &Who<'_>) -> Option<u32> {
    let arms = classes::second_arms(who.class, who.index);
    let other_hold = arms.beside == Beside::Weapon
        || arms.beside == Beside::Nothing && classes::has_shield(who.class);
    if !other_hold {
        return None;
    }
    let me = Me {
        level: SECOND_JOB_LEVEL,
        job: classes::second_job(who.class),
        bag: Vec::new(),
        ..who.me.clone()
    };
    let all = who.data.items.values().filter(|p| p.shop_able == 1);
    let stock: Vec<u32> = all.map(|p| p.id).collect();
    let grown = Who { me: &me, ..*who };
    grown.better(Slot::Weapon, &stock, |_| true).map(|p| p.id)
}

/// What a bot of level 60 or more has to ask for next: the second job, then its `new` weapon, one for each hand that wants one.
/// `None`: nothing, or there is no room for it.
///
/// What it has is put on before the next one is asked for. So no two gifts follow each other, and an equal one is always a
/// new wish.
fn second(who: &Who<'_>, new: Option<u32>) -> Option<Action> {
    let (me, job) = (who.me, classes::second_job(who.class));
    if me.job != job {
        let room = new.is_none() || free(me) >= MOST;
        return room.then_some(Action::ChangeJob { job });
    }
    let new = who.data.item(new?)?;
    let good =
        |p: &ItemProp| who.wears(p) == Some(Slot::Weapon) && gear::score(p) >= gear::score(new);
    let all = who.items().filter(|(_, p)| good(p));
    let (on, off): (Vec<_>, Vec<_>) = all.partition(|(b, _)| b.worn);
    let hands = if who.wants(Slot::Second) { 2 } else { 1 };
    // from here on it is the business of `gear`
    if on.len() >= hands {
        return None;
    }
    let of_hands = |part: Option<u32>| matches!(part, Some(PARTS_RWEAPON | PARTS_LWEAPON));
    let step = who.next_step(&[]);
    // with a full bag nothing comes off. It hunts on until it has sold something
    if step.as_ref().is_some_and(|s| !who.has_room(s)) {
        return None;
    }
    match step {
        Some(Step::On(b, part)) if of_hands(Some(part)) => {
            let storage_id = b.storage_id;
            return Some(Action::Equip { storage_id, part });
        }
        // (or the shield, which is in the way of the second weapon)
        Some(Step::Off(b)) if of_hands(b.part) || b.part == Some(PARTS_SHIELD) => {
            let storage_id = b.storage_id;
            return Some(Action::TakeOff { storage_id });
        }
        _ => {}
    }
    (on.len() + off.len() < hands && free(me) > 0).then_some(Action::Give {
        item: new.id,
        count: 1,
    })
}

/// What has to be over before it asks for something: points on their way would be spent twice, and gifts and changes of gear
/// come one by one.
fn busy(a: &Action) -> bool {
    matches!(
        a,
        Action::SpendPoints(_)
            | Action::RaiseSkill { .. }
            | Action::ChangeJob { .. }
            | Action::Give { .. }
            | Action::GiveFinished { .. }
            | Action::Equip { .. }
            | Action::TakeOff { .. }
    )
}

impl Behaviour for Jobs {
    fn name(&self) -> &'static str {
        "jobs"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let (me, now) = (&view.me, view.tick);
        if me.level < FIRST_JOB_LEVEL {
            return None;
        }
        let shared = std::sync::Arc::clone(&mind.shared);
        let (data, index, class) = (&*shared.data, mind.index, mind.class);
        let (first_job, second_job) = (classes::first_job(class), classes::second_job(class));
        let grows = me.job == first_job && me.level >= SECOND_JOB_LEVEL;
        let next = if grows || me.job == second_job {
            let who = Who::of(&shared, mind, view);
            // (its set holds its weapons)
            if mind.trip.is_some() || who.has_set() {
                return None;
            }
            let new = *self.new_weapon.get_or_insert_with(|| new_weapon(&who));
            second(&who, new)
        } else if me.job == JOB_VAGRANT || me.job == first_job {
            let arms = self.arms.get_or_insert_with(|| arms(data, index, class));
            next(data, me, class, arms)
        } else {
            // a bot of another job is none of its business
            return None;
        };
        let Some(next) = next else {
            self.asked = None;
            return None;
        };
        if view.pending.contains(&next) {
            return Some(Actions::none());
        }
        // it is over, and there is still the same to do. (Its end is shown for one tick only, and a fight may have taken that)
        if self.asked.take() == Some(next) {
            tracing::debug!(target: "ours::bots", bot = index.0, action = ?next, "did not work, again later");
            self.not_before = now + AGAIN;
        }
        if now < self.not_before {
            return None;
        }
        if view.pending.iter().any(busy) {
            return Some(Actions::none());
        }
        tracing::debug!(target: "ours::bots", bot = index.0, action = ?next, "new job");
        self.asked = Some(next);
        Some(Actions::one(next))
    }
}
