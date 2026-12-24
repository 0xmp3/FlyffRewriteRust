//! Behaviour: wear what is better than what it has on, and be given what is far behind (#182). And what [`supplies`] needs to
//! know of gear: what a bot has for each [`Slot`], and what a shop sells that is better.
//!
//! **How good a piece is** ([`score`]) is told by its attack or defence, as for the gear a bot starts with
//! (`roster::levels`). The view shows no upgrades and no other properties, so they do not count.
//!
//! **The safety net.** A piece that is missing, or [`BEHIND`] levels below the bot, is given by the server for free: the best
//! that any shop sells for it. Everything else the bot buys with its own penya ([`supplies`]).
//!
//! [`supplies`]: super::supplies

use super::supplies::Counts;
use super::{Behaviour, Mind, SECOND, Shared};
use crate::roster::classes;
use crate::types::{Action, Actions, BagItem, BotIndex, Class, End, Me, View};
use crate::world::shops::Shops;
use flyff_common::defs::attribute::HD_TWO;
use flyff_common::defs::itemkind::{
    IK3_ARROW, IK3_AXE, IK3_BOOTS, IK3_BOW, IK3_GAUNTLET, IK3_HELMET, IK3_SHIELD, IK3_SUIT, IK3_SWD,
};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::neuz::{PARTS_BULLET, PARTS_RWEAPON};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_game::item::inventory::BAG_SLOTS_42;
use flyff_rules::consts::NULL_ID;
use flyff_rules::data::RulesData;
use flyff_rules::jobs::is_interiority_job;

/// A piece so many levels below the bot is behind. Not 10: at 43 and 53 the shops' next suit comes exactly 10 levels after the
/// last one, and the bots are to buy those.
pub const BEHIND: u32 = 11;
/// Bag slots that stay free on purpose: a weapon swap needs one, and with a shield two.
pub const RESERVE: usize = 2;
/// How often it looks for a piece that is far behind, and how long it waits after a gift that did not come.
const LOOK: u64 = 30 * SECOND;
const NO_GIFT: u64 = 300 * SECOND;
/// From something new in the bag to putting it on, at least and at most.
const CLICK: (u64, u64) = (SECOND, 4 * SECOND);
/// An item that was not put on is tried again after this, and so often in all: the server says nothing when the bot is only
/// busy.
const AGAIN: u64 = 5 * SECOND;
const TRIES: u32 = 3;

/// What a bot wears, one piece each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    /// What it fights with.
    Weapon,
    /// The suit.
    Suit,
    /// The shield, beside a weapon for one hand.
    Shield,
    /// The helmet.
    Helmet,
    /// The gauntlets.
    Gauntlets,
    /// The boots.
    Boots,
    /// A second weapon that stays in the bag: a Billposter's stick. Any will do, so only a missing one counts.
    Spare,
}

impl Slot {
    /// In the order the penya goes.
    pub const ALL: [Self; 7] = [
        Self::Weapon,
        Self::Suit,
        Self::Shield,
        Self::Helmet,
        Self::Gauntlets,
        Self::Boots,
        Self::Spare,
    ];
}

/// Who wants to know: a bot, and what the view does not show of it.
#[derive(Clone, Copy)]
pub struct Who<'a> {
    /// The loaded data.
    pub data: &'a GameData,
    /// What the server's rules read of it.
    pub rules: &'a RulesData,
    /// The bot as it sees itself.
    pub me: &'a Me,
    /// 0 male, 1 female.
    pub sex: u8,
    /// What it is meant to become.
    pub class: Class,
    /// Its number.
    pub index: BotIndex,
}

/// How good a piece of gear is, among those for one slot.
pub fn score(p: &ItemProp) -> u64 {
    u64::from(p.ability_min) + u64::from(p.ability_max)
}

impl<'a> Who<'a> {
    /// The bot that has this in `mind`.
    pub(super) fn of(shared: &'a Shared, mind: &Mind, view: &'a View) -> Self {
        Self {
            data: &shared.data,
            rules: &shared.rules,
            me: &view.me,
            sex: mind.sex,
            class: mind.class,
            index: mind.index,
        }
    }

    fn slot(&self, p: &ItemProp, job: u32) -> Option<Slot> {
        let own = i32::try_from(job).unwrap_or(-1);
        let of = i32::try_from(p.item_job).unwrap_or(-1);
        let fits = (p.item_job == NULL_ID || is_interiority_job(self.rules, own, of))
            && (p.item_sex == NULL_ID || p.item_sex == u32::from(self.sex))
            // an item without a level is a toy (a parasol, a bamboo stick)
            && p.limit_level1 != NULL_ID;
        if !fits {
            return None;
        }
        let kind = p.item_kind3;
        let vagrant = job == JOB_VAGRANT;
        let main = classes::weapon(self.class, self.index);
        match kind {
            IK3_SUIT => Some(Slot::Suit),
            IK3_HELMET => Some(Slot::Helmet),
            IK3_GAUNTLET => Some(Slot::Gauntlets),
            IK3_BOOTS => Some(Slot::Boots),
            IK3_SHIELD => (!vagrant && classes::has_shield(self.class)).then_some(Slot::Shield),
            IK3_SWD | IK3_AXE if vagrant => Some(Slot::Weapon),
            _ if vagrant => None,
            _ if kind == main => Some(Slot::Weapon),
            _ if classes::spare_weapon(self.class) == Some(kind) => Some(Slot::Spare),
            _ => None,
        }
    }

    /// The slot that `p` is for if the bot can wear it now.
    pub fn wears(&self, p: &ItemProp) -> Option<Slot> {
        self.slot(p, self.me.job)
            .filter(|_| p.limit_level1 <= self.me.level)
    }

    /// The slot that `p` will be for at a higher level, or after the change to the first job of the bot's class.
    pub fn will_wear(&self, p: &ItemProp) -> Option<Slot> {
        if self.wears(p).is_some() {
            return None;
        }
        self.slot(p, self.me.job).or_else(|| {
            let first = classes::first_job(self.class);
            self.slot(p, first).filter(|_| self.me.job == JOB_VAGRANT)
        })
    }

    /// Its items with their data.
    pub fn items(&self) -> impl Iterator<Item = (&'a BagItem, &'a ItemProp)> + use<'a> {
        let data = self.data;
        let all = self.me.bag.iter();
        all.filter_map(move |b| Some((b, data.item(b.item)?)))
    }

    /// The best it has for `slot`, on or in the bag; of equally good ones what it wears.
    pub fn has(&self, slot: Slot) -> Option<(&'a BagItem, &'a ItemProp)> {
        self.items()
            .filter(|(_, p)| self.wears(p) == Some(slot))
            .max_by_key(|(b, p)| (score(p), b.worn, std::cmp::Reverse(b.storage_id)))
    }

    /// It has a use for `slot`. A weapon for both hands leaves none for a shield.
    pub fn wants(&self, slot: Slot) -> bool {
        slot != Slot::Shield
            || self
                .has(Slot::Weapon)
                .is_none_or(|(_, p)| p.handed != HD_TWO)
    }

    /// The best of `stock` for `slot` that is better than what it has, among those that `may` be taken.
    pub fn better(
        &self,
        slot: Slot,
        stock: &[u32],
        may: impl Fn(&ItemProp) -> bool,
    ) -> Option<&'a ItemProp> {
        let has = self.has(slot);
        if !self.wants(slot) || slot == Slot::Spare && has.is_some() {
            return None;
        }
        let data = self.data;
        stock
            .iter()
            .filter_map(|i| data.item(*i))
            .filter(|p| self.wears(p) == Some(slot) && may(p))
            .filter(|p| has.is_none_or(|(_, h)| score(p) > score(h)))
            .max_by_key(|p| {
                let common = std::cmp::Reverse((p.item_rare, p.id));
                (score(p), common)
            })
    }

    /// What it has for `slot` is missing or [`BEHIND`]: the server gives it a piece, and it buys none.
    pub fn is_behind(&self, slot: Slot) -> bool {
        self.wants(slot)
            && self
                .has(slot)
                .is_none_or(|(_, p)| p.limit_level1 + BEHIND <= self.me.level)
    }

    /// The pieces the server gives it, out of all that the shops sell.
    pub fn gifts(&self, stock: &[u32]) -> Vec<u32> {
        let behind = Slot::ALL.into_iter().filter(|s| self.is_behind(*s));
        behind
            .filter_map(|s| self.better(s, stock, |_| true))
            .map(|p| p.id)
            .collect()
    }

    /// Bag slots without anything in them, counted as in retail's bag of 42.
    pub fn free_slots(&self) -> usize {
        let full = self.me.bag.iter().filter(|b| !b.worn).count();
        usize::from(BAG_SLOTS_42).saturating_sub(full)
    }

    /// What it should put on now, and where, without the items in `refused`.
    pub fn to_wear(&self, refused: &[u32]) -> Option<(BagItem, u32)> {
        let on = |part| self.items().find(|(b, _)| b.part == Some(part));
        let hand = on(PARTS_RWEAPON).map(|(_, p)| p.item_kind3);
        // the stick is out for a buff: what gave way to it comes back by itself (`skills::rearm`)
        let spare = classes::spare_weapon(self.class).filter(|_| self.me.job != JOB_VAGRANT);
        if spare.is_some() && hand == spare && self.has(Slot::Weapon).is_some() {
            return None;
        }
        let may = |b: &BagItem| b.worn || !refused.contains(&b.item);
        let worn_for = Slot::ALL.into_iter().filter(|s| *s != Slot::Spare);
        for slot in worn_for.filter(|s| self.wants(*s)) {
            let best = self
                .items()
                .filter(|(b, p)| may(b) && self.wears(p) == Some(slot))
                .max_by_key(|(b, p)| (score(p), b.worn, std::cmp::Reverse(b.storage_id)));
            if let Some((b, p)) = best.filter(|(b, _)| !b.worn) {
                return Some((*b, p.parts));
            }
        }
        // a new bow, or a login after the last arrow: the server puts on the next stack only when one is used up
        if hand == Some(IK3_BOW) && on(PARTS_BULLET).is_none() {
            let mut arrows = self
                .items()
                .filter(|(b, p)| may(b) && p.item_kind3 == IK3_ARROW && can_use(p, self.me.level));
            return arrows.next().map(|(b, _)| (*b, PARTS_BULLET));
        }
        None
    }
}

/// `level` is enough to use `p`.
pub(super) fn can_use(p: &ItemProp, level: u32) -> bool {
    p.limit_level1 == NULL_ID || p.limit_level1 <= level
}

/// Picks a number of ticks, at least the first and at most the second.
pub type Dice<'a> = dyn FnMut((u64, u64)) -> u64 + 'a;

/// See the module.
#[derive(Default)]
pub struct Gear {
    /// What it is about to put on, and when.
    next: Option<(u32, u64)>,
    /// What it asked for: which stack, which item.
    asked: Option<(u32, u32)>,
    /// The gift it asked for.
    gift: Option<u32>,
    /// Items that were not put on, how often, and not again before this tick.
    failed: Vec<(u32, u32, u64)>,
    /// It looks for gifts at this tick.
    look_at: u64,
}

impl Gear {
    /// What came of the last try. Told by the bag: the end of an action is shown for one tick, and another behaviour may have
    /// taken that one.
    fn hear(&mut self, view: &View, who: &Who<'_>, counts: &mut Counts) {
        let Some((stack, item)) = self.asked.take() else {
            return;
        };
        if who.me.bag.iter().any(|b| b.storage_id == stack && b.worn) {
            counts.equipped += 1;
            return;
        }
        let end = view.ended.iter().find_map(|e| match e.action {
            Action::Equip { storage_id, .. } if storage_id == stack => Some(e.end),
            _ => None,
        });
        // a clear no, and not for want of room: never again
        let no = end == Some(End::Refused) && who.free_slots() >= RESERVE && !who.me.dead;
        let known = self.failed.iter().position(|(f, ..)| *f == item);
        let (_, tries, _) = known.map_or((item, 0, 0), |i| self.failed.swap_remove(i));
        let tries = if no { TRIES } else { tries + 1 };
        self.failed.push((item, tries, view.tick + AGAIN));
    }

    /// One tick. `None`: nothing to do now.
    pub fn look(
        &mut self,
        view: &View,
        who: &Who<'_>,
        shops: &Shops,
        dice: &mut Dice<'_>,
        counts: &mut Counts,
    ) -> Option<Action> {
        let now = view.tick;
        if super::skills::arming(view) {
            return None;
        }
        self.hear(view, who, counts);
        let refused = |(item, tries, until): &(u32, u32, u64)| {
            (*tries >= TRIES || now < *until).then_some(*item)
        };
        let refused: Vec<u32> = self.failed.iter().filter_map(refused).collect();
        if let Some((b, part)) = who.to_wear(&refused) {
            let at = match self.next {
                Some((stack, at)) if stack == b.storage_id => at,
                _ => now + dice(CLICK),
            };
            self.next = Some((b.storage_id, at));
            // it goes on with something else until then
            if now < at {
                return None;
            }
            self.next = None;
            self.asked = Some((b.storage_id, b.item));
            return Some(Action::Equip {
                storage_id: b.storage_id,
                part,
            });
        }
        if view
            .pending
            .iter()
            .any(|a| matches!(a, Action::Give { .. }))
        {
            return None;
        }
        if let Some(item) = self.gift.take() {
            if who.me.bag.iter().any(|b| b.item == item) {
                counts.given += 1;
            } else {
                self.look_at = now + NO_GIFT;
            }
        }
        if now < self.look_at {
            return None;
        }
        self.look_at = now + LOOK;
        // one at a time
        let gift = who.gifts(shops.stock(view.me.place)).into_iter().next();
        let item = gift.filter(|_| who.free_slots() > RESERVE)?;
        self.look_at = now + SECOND;
        self.gift = Some(item);
        tracing::debug!(target: "ours::bots", bot = who.index.0, item, "given");
        Some(Action::Give { item, count: 1 })
    }
}

impl Behaviour for Gear {
    fn name(&self) -> &'static str {
        "gear"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let shared = std::sync::Arc::clone(&mind.shared);
        let who = Who::of(&shared, mind, view);
        let Mind { dice, tally, .. } = mind;
        let mut dice = |between| dice.ticks(between);
        let shops = &shared.shops;
        self.look(view, &who, shops, &mut dice, &mut tally.town)
            .map(Actions::one)
    }
}
