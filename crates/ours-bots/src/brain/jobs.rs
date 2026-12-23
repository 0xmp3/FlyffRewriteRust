//! Behaviour: change the job at level 15, and get the first weapon of the class (#183).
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
//! **Room.** Nobody changes its job without room in the bag for all of that: a mage with a sword would be worse off than the
//! Vagrant it was. So that there is room, a Vagrant leaves the last slots free ([`keeps_room`]).

use super::{Behaviour, Mind, SECOND};
use crate::roster::classes::{self, FIRST_JOB_LEVEL};
use crate::roster::levels::Start;
use crate::types::{Action, Actions, BagItem, BotIndex, Class, Me, View};
use flyff_common::defs::itemkind::{IK3_ARROW, IK3_SHIELD};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::neuz::PARTS_RWEAPON;
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_game::item::inventory::BAG_SLOTS_42;
use flyff_rules::consts::NULL_ID;

/// The most things any class gets: a Billposter's knuckles, shield and stick.
pub const MOST: usize = 3;
/// What did not work is tried again after this. It hunts meanwhile.
const AGAIN: u64 = 60 * SECOND;

/// See the module.
#[derive(Default)]
pub struct Jobs {
    /// What its class fights with, looked up once.
    arms: Option<Vec<Arm>>,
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

/// What has to be over before it asks for something: points on their way would be spent twice, and gifts and changes of gear
/// come one by one.
fn busy(a: &Action) -> bool {
    matches!(
        a,
        Action::SpendPoints(_)
            | Action::RaiseSkill { .. }
            | Action::ChangeJob { .. }
            | Action::Give { .. }
            | Action::Equip { .. }
    )
}

impl Behaviour for Jobs {
    fn name(&self) -> &'static str {
        "jobs"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let (me, now) = (&view.me, view.tick);
        // a bot of another job is none of its business: a second job, one day
        let own = me.job == JOB_VAGRANT || me.job == classes::first_job(mind.class);
        if me.level < FIRST_JOB_LEVEL || !own {
            return None;
        }
        let (data, index, class) = (&*mind.shared.data, mind.index, mind.class);
        let arms = self.arms.get_or_insert_with(|| arms(data, index, class));
        let Some(next) = next(data, me, class, arms) else {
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
        tracing::debug!(target: "ours::bots", bot = index.0, action = ?next, "first job");
        self.asked = Some(next);
        Some(Actions::one(next))
    }
}
