//! Behaviour: wear what is better than what it has on, and be given what is far behind (#182). And what [`supplies`] needs to
//! know of gear: what a bot has for each [`Slot`], and what a shop sells that is better.
//!
//! **How good a piece is** ([`score`]) is told by its attack or defence, as for the gear a bot starts with
//! (`roster::levels`). Upgrades and other properties do not count.
//!
//! **The safety net.** A piece that is missing, or [`BEHIND`] levels below the bot, is given by the server for free: the best
//! that any shop sells for it. Everything else the bot buys with its own penya ([`supplies`]).
//!
//! **The set.** From level 70 on, with its second job, a bot has a finished set instead ([`super::kit`]), jewels too. All of it is
//! given for free, one piece after the other, and it wears nothing else: what it finds is sold, and it buys no gear. When the set
//! changes, with the level or the settings, the new piece is there before the old one comes off. The old ones are sold.
//!
//! What counts is always read from the bag, so a new login goes on where the last one ended. From asking for a piece until it is on,
//! the bot does not go to town, travel or look for the next monster: on a trip the piece would be sold with the loot. What comes before
//! gear goes on: death, rest, a fight, loot, the job, points and skills. On a trip it asks for none.
//!
//! **What does not go on** is tried [`TRIES`] times, and then neither tried nor asked for again until the set changes. Once something went on, its
//! failed tries are forgotten. Without room for what comes off it does not try, and is free to go to town and sell.
//!
//! [`supplies`]: super::supplies

use super::kit::{Piece, SET_LEVEL, kit};
use super::supplies::Counts;
use super::{Behaviour, Mind, SECOND, Shared};
use crate::body::act::goes_to;
use crate::roster::classes::{self, Arms, Beside};
use crate::types::{Action, Actions, BagItem, BotIndex, Class, End, Finery, Finish, Me, View};
use crate::world::shops::Shops;
use flyff_common::defs::attribute::{HD_ONE, HD_TWO};
use flyff_common::defs::itemkind::{
    IK3_ARROW, IK3_AXE, IK3_BOOTS, IK3_BOW, IK3_GAUNTLET, IK3_HELMET, IK3_SHIELD, IK3_SUIT, IK3_SWD,
};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::neuz::{
    PARTS_BULLET, PARTS_EARRING1, PARTS_EARRING2, PARTS_LWEAPON, PARTS_RING1, PARTS_RING2,
    PARTS_RWEAPON, PARTS_SHIELD,
};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_game::item::inventory::BAG_SLOTS_42;
use flyff_rules::consts::NULL_ID;
use flyff_rules::data::RulesData;
use flyff_rules::equip_rules::{Worn, displaced_parts};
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
    /// The weapon in a Blade's other hand, of the same kind.
    Second,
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
    pub const ALL: [Self; 8] = [
        Self::Weapon,
        Self::Second,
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

/// How much was done to a piece: of two equal ones the better.
fn worked(f: &Finish) -> (u8, u8, u8) {
    (f.upgrade, f.element_level, f.cards)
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

    /// What it fights with after its second job change; `None` before.
    fn arms(&self, job: u32) -> Option<Arms> {
        let grown = job == classes::second_job(self.class);
        grown.then(|| classes::second_arms(self.class, self.index))
    }

    /// It has a weapon in each hand.
    fn is_dual(&self) -> bool {
        self.arms(self.me.job)
            .is_some_and(|a| a.beside == Beside::Weapon)
    }

    /// Its gear is a finished set ([`super::kit`]): it buys none, and wears nothing that it finds.
    pub fn has_set(&self) -> bool {
        self.arms(self.me.job).is_some() && self.me.level >= SET_LEVEL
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
        let arms = self.arms(job);
        let shield = arms.map_or(classes::has_shield(self.class), |a| {
            a.beside == Beside::Shield
        });
        let held = |a: Arms| p.handed == if a.two_handed { HD_TWO } else { HD_ONE };
        match kind {
            IK3_SUIT => Some(Slot::Suit),
            IK3_HELMET => Some(Slot::Helmet),
            IK3_GAUNTLET => Some(Slot::Gauntlets),
            IK3_BOOTS => Some(Slot::Boots),
            IK3_SHIELD => (!vagrant && shield).then_some(Slot::Shield),
            IK3_SWD | IK3_AXE if vagrant => Some(Slot::Weapon),
            _ if vagrant => None,
            _ if kind == main => arms.is_none_or(held).then_some(Slot::Weapon),
            _ if classes::spare_weapon(self.class) == Some(kind) => Some(Slot::Spare),
            _ => None,
        }
    }

    /// The slot that `p` is for if the bot can wear it now. For both hands of a Blade: [`Slot::Weapon`].
    pub fn wears(&self, p: &ItemProp) -> Option<Slot> {
        self.slot(p, self.me.job)
            .filter(|_| p.limit_level1 <= self.me.level)
    }

    /// The slot that `p` will be for at a higher level, or after the change to the first job of the bot's class.
    pub fn will_wear(&self, p: &ItemProp) -> Option<Slot> {
        if self.wears(p).is_some() || self.has_set() {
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

    /// The best it has for `slot`, on or in the bag; of equally good ones what it wears. Of a set: what it wears, and of what
    /// has given way to the stick the most upgraded.
    pub fn has(&self, slot: Slot) -> Option<(&'a BagItem, &'a ItemProp)> {
        let set = self.has_set();
        let good = |(b, p): &(&BagItem, &ItemProp)| {
            let on = set && b.worn && slot != Slot::Spare;
            let work = if set { worked(&b.finish) } else { (0, 0, 0) };
            let first = std::cmp::Reverse(b.storage_id);
            (on, score(p), work, b.worn, first)
        };
        if slot == Slot::Second {
            let mut all: Vec<_> = self
                .items()
                .filter(|(_, p)| self.is_dual() && self.wears(p) == Some(Slot::Weapon))
                .collect();
            all.sort_by_key(|i| std::cmp::Reverse(good(i)));
            return all.get(1).copied();
        }
        self.items()
            .filter(|(_, p)| self.wears(p) == Some(slot))
            .max_by_key(good)
    }

    /// It has a use for `slot`. A weapon for both hands leaves none for a shield, and only a Blade has a second one.
    pub fn wants(&self, slot: Slot) -> bool {
        match slot {
            Slot::Second => self.is_dual(),
            Slot::Shield => self
                .has(Slot::Weapon)
                .is_none_or(|(_, p)| p.handed != HD_TWO),
            _ => true,
        }
    }

    /// The best of `stock` for `slot` that is better than what it has, among those that `may` be taken. None for who has a set.
    pub fn better(
        &self,
        slot: Slot,
        stock: &[u32],
        may: impl Fn(&ItemProp) -> bool,
    ) -> Option<&'a ItemProp> {
        let has = self.has(slot);
        if self.has_set() || !self.wants(slot) || slot == Slot::Spare && has.is_some() {
            return None;
        }
        let kind = if slot == Slot::Second {
            Slot::Weapon
        } else {
            slot
        };
        let data = self.data;
        stock
            .iter()
            .filter_map(|i| data.item(*i))
            .filter(|p| self.wears(p) == Some(kind) && may(p))
            .filter(|p| has.is_none_or(|(_, h)| score(p) > score(h)))
            .max_by_key(|p| {
                let common = std::cmp::Reverse((p.item_rare, p.id));
                (score(p), common)
            })
    }

    /// What it has for `slot` is missing or [`BEHIND`]: the server gives it a piece, and it buys none. Never of a set.
    pub fn is_behind(&self, slot: Slot) -> bool {
        !self.has_set()
            && self.wants(slot)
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

    /// What is on `part`.
    fn on(&self, part: u32) -> Option<(&'a BagItem, &'a ItemProp)> {
        self.items().find(|(b, _)| b.part == Some(part))
    }

    /// The stick is out for a buff: what gave way to it comes back by itself (`skills::rearm`).
    fn is_buffing(&self) -> bool {
        let spare = classes::spare_weapon(self.class).filter(|_| self.me.job != JOB_VAGRANT);
        let hand = self.on(PARTS_RWEAPON).map(|(_, p)| p.item_kind3);
        spare.is_some() && hand == spare && self.has(Slot::Weapon).is_some()
    }

    /// How `b` gets on without taking the place of anything that `stays`. The server chooses the part: when that one is taken by
    /// something that stays, what is on the other part of the pair has to come off first.
    fn put_on(&self, b: BagItem, stays: impl Fn(&BagItem) -> bool) -> Option<Step> {
        let part = goes_to(self.data, self.me, b.item)?;
        if self.on(part).is_none_or(|(old, _)| !stays(old)) {
            return Some(Step::On(b, part));
        }
        let other = match part {
            PARTS_LWEAPON => PARTS_RWEAPON,
            // (a Blade with a shield: its second weapon would take the place of the first)
            PARTS_RWEAPON => PARTS_SHIELD,
            PARTS_RING1 => PARTS_RING2,
            PARTS_EARRING1 => PARTS_EARRING2,
            _ => return None,
        };
        let (old, _) = self.on(other).filter(|(old, _)| !stays(old))?;
        Some(Step::Off(*old))
    }

    /// What it should put on now, and where, without the items in `refused`.
    pub fn to_wear(&self, refused: &[u32]) -> Option<(BagItem, u32)> {
        match self.next_step(refused)? {
            Step::On(b, part) => Some((b, part)),
            Step::Off(_) => None,
        }
    }

    /// What it should put on or take off now, without a set and without the items in `refused`.
    pub fn next_step(&self, refused: &[u32]) -> Option<Step> {
        if self.is_buffing() {
            return None;
        }
        let may = |b: &BagItem| b.worn || !refused.contains(&b.item);
        let worn_for = Slot::ALL
            .into_iter()
            .filter(|s| !matches!(s, Slot::Spare | Slot::Second));
        for slot in worn_for.filter(|s| self.wants(*s)) {
            let mut all: Vec<_> = self
                .items()
                .filter(|(b, p)| may(b) && self.wears(p) == Some(slot))
                .collect();
            all.sort_by_key(|(b, p)| {
                std::cmp::Reverse((score(p), b.worn, std::cmp::Reverse(b.storage_id)))
            });
            all.truncate(if slot == Slot::Weapon && self.is_dual() {
                2
            } else {
                1
            });
            let stays = |b: &BagItem| all.iter().any(|(a, _)| a.storage_id == b.storage_id);
            let new = all.iter().filter(|(b, _)| !b.worn);
            // (what does not come off does not make room)
            let stuck = |s: &Step| matches!(s, Step::Off(old) if refused.contains(&old.item));
            let mut steps = new.filter_map(|(b, _)| self.put_on(**b, stays));
            let step = steps.find(|s| !stuck(s));
            if step.is_some() {
                return step;
            }
        }
        // a new bow, or a login after the last arrow: the server puts on the next stack only when one is used up
        self.arrows(refused)
    }

    /// The arrows for the bow in its hand, when none are worn.
    fn arrows(&self, refused: &[u32]) -> Option<Step> {
        let bow = self.on(PARTS_RWEAPON)?.1.item_kind3 == IK3_BOW;
        if !bow || self.on(PARTS_BULLET).is_some() {
            return None;
        }
        let mut arrows = self
            .items()
            .filter(|(b, p)| !refused.contains(&b.item) && self.is_arrow(p));
        arrows.next().map(|(b, _)| Step::On(*b, PARTS_BULLET))
    }

    fn is_arrow(&self, p: &ItemProp) -> bool {
        p.item_kind3 == IK3_ARROW && can_use(p, self.me.level)
    }

    /// What it should put on or take off now for its `set`, without the items in `refused`. Nothing else is put on.
    pub fn dresses(&self, set: &[Piece], refused: &[u32]) -> Option<Step> {
        if self.is_buffing() {
            return None;
        }
        let stays = |b: &BagItem| set.iter().any(|p| p.part == b.part && p.is(b));
        let step = set
            .iter()
            .filter(|p| p.part.is_some() && p.part != Some(PARTS_BULLET))
            .filter(|p| !self.me.bag.iter().any(|b| b.part == p.part && p.is(b)))
            .find_map(|p| {
                let mut new = self.me.bag.iter().filter(|b| !b.worn && p.is(b));
                let new = new.find(|b| !refused.contains(&b.item))?;
                let step = self.put_on(*new, stays)?;
                // (what does not come off does not make room)
                let stuck = matches!(step, Step::Off(old) if refused.contains(&old.item));
                (!stuck).then_some(step)
            });
        step.or_else(|| self.arrows(refused))
    }

    /// The bag has room for all that comes off with `step`.
    pub(super) fn has_room(&self, step: &Step) -> bool {
        let off = match step {
            Step::Off(_) => 1,
            Step::On(b, part) => {
                let mut worn = Worn::empty();
                for (b, p) in self.items() {
                    let part = b.part.and_then(|p| usize::try_from(p).ok());
                    if let Some(on) = part.and_then(|p| worn.parts.get_mut(p)) {
                        *on = Some(p);
                    }
                }
                let new = self.data.item(b.item);
                new.map_or(0, |p| displaced_parts(p, *part, &worn).len())
            }
        };
        off <= self.free_slots()
    }

    /// An item in its bag that belongs on a part where something else is, after [`Who::dresses`] found nothing to do for it.
    fn left_over(&self, set: &[Piece], refused: &[u32]) -> Option<u32> {
        let bag = &self.me.bag;
        let open = |p: &&Piece| !bag.iter().any(|b| b.part == p.part && p.is(b));
        let worn = set
            .iter()
            .filter(|p| p.part.is_some() && p.part != Some(PARTS_BULLET));
        worn.filter(open)
            .find(|p| !refused.contains(&p.item) && bag.iter().any(|b| !b.worn && p.is(b)))
            .map(|p| p.item)
    }

    /// The first piece of `set` that it has not, on or in the bag, and that `may` be asked for. Of two equal ones it needs two.
    pub fn misses<'s>(&self, set: &'s [Piece], may: impl Fn(&Piece) -> bool) -> Option<&'s Piece> {
        let missing = |(i, piece): &(usize, &'s Piece)| {
            let Some(p) = self.data.item(piece.item) else {
                return false;
            };
            // any arrows will do: those of the shops are as good
            if piece.part == Some(PARTS_BULLET) {
                return !self.items().any(|(_, p)| self.is_arrow(p));
            }
            // and any stick that is as good: the better one of two is kept (`has`), so that asking for a worse one had no end
            if piece.part.is_none() {
                let need = (score(p), worked(&piece.finish));
                let has = self.has(Slot::Spare);
                return has.is_none_or(|(b, h)| (score(h), worked(&b.finish)) < need);
            }
            let equal = |q: &&Piece| (q.item, q.finish) == (piece.item, piece.finish);
            let before = set.iter().take(*i).filter(equal).count();
            self.me.bag.iter().filter(|b| piece.is(b)).count() <= before
        };
        let mut all = set.iter().enumerate().filter(|(_, p)| may(p));
        all.find(missing).map(|(_, p)| p)
    }
}

/// One change of what a bot wears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// This goes on, on that part.
    On(BagItem, u32),
    /// This comes off, to make room for the next.
    Off(BagItem),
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
    /// What it asked for: which stack, which item, and whether that is to be worn then.
    asked: Option<(u32, u32, bool)>,
    /// The gift it asked for, and how many of these it had.
    gift: Option<(u32, usize)>,
    /// Items that were not put on, how often, and not again before this tick.
    failed: Vec<(u32, u32, u64)>,
    /// It looks for gifts at this tick.
    look_at: u64,
    /// Its set, and for which level and settings.
    set: Option<((u32, Finery), Vec<Piece>)>,
    /// Items of the set that did not come, and not again before this tick. (The second of two equal ones waits too: to ask for it would
    /// be to ask for the same again.)
    late: Vec<(u32, u64)>,
}

/// How many stacks of `item` are in its bag or worn.
fn stacks(me: &Me, item: u32) -> usize {
    me.bag.iter().filter(|b| b.item == item).count()
}

impl Gear {
    /// What came of the last try. Told by the bag: the end of an action is shown for one tick, and another behaviour may have
    /// taken that one.
    fn hear(&mut self, view: &View, who: &Who<'_>, counts: &mut Counts) {
        let Some((stack, item, on)) = self.asked.take() else {
            return;
        };
        let mut same = who.me.bag.iter().filter(|b| b.storage_id == stack);
        if same.any(|b| b.worn) == on {
            counts.equipped += u32::from(on);
            self.failed.retain(|(f, ..)| *f != item);
            return;
        }
        let end = view.ended.iter().find_map(|e| match e.action {
            Action::Equip { storage_id, .. } | Action::TakeOff { storage_id }
                if storage_id == stack =>
            {
                Some(e.end)
            }
            _ => None,
        });
        // a clear no, and not for want of room: no further try
        let no = end == Some(End::Refused) && who.free_slots() >= RESERVE && !who.me.dead;
        let known = self.failed.iter().position(|(f, ..)| *f == item);
        let (_, tries, _) = known.map_or((item, 0, 0), |i| self.failed.swap_remove(i));
        let tries = if no { TRIES } else { tries + 1 };
        self.failed.push((item, tries, view.tick + AGAIN));
    }

    /// The items that it does not try to put on now.
    fn refused(&self, now: u64) -> Vec<u32> {
        let refused = |(item, tries, until): &(u32, u32, u64)| {
            (*tries >= TRIES || now < *until).then_some(*item)
        };
        self.failed.iter().filter_map(refused).collect()
    }

    /// Does `step` after a moment. `None`: not yet.
    fn change(&mut self, step: Step, now: u64, dice: &mut Dice<'_>) -> Option<Action> {
        let (Step::On(b, _) | Step::Off(b)) = step;
        let at = match self.next {
            Some((stack, at)) if stack == b.storage_id => at,
            _ => now + dice(CLICK),
        };
        self.next = Some((b.storage_id, at));
        if now < at {
            return None;
        }
        self.next = None;
        let storage_id = b.storage_id;
        self.asked = Some((storage_id, b.item, matches!(step, Step::On(..))));
        Some(match step {
            Step::On(_, part) => Action::Equip { storage_id, part },
            Step::Off(_) => Action::TakeOff { storage_id },
        })
    }

    /// What came of the last gift: the item when it did not come.
    fn unwrap_gift(&mut self, me: &Me, counts: &mut Counts) -> Option<u32> {
        let (item, had) = self.gift.take()?;
        if stacks(me, item) > had {
            counts.given += 1;
            return None;
        }
        Some(item)
    }

    /// One tick. `None`: nothing to do now. `away`: it is on a trip to town.
    pub fn look(
        &mut self,
        view: &View,
        who: &Who<'_>,
        shops: &Shops,
        away: bool,
        dice: &mut Dice<'_>,
        counts: &mut Counts,
    ) -> Option<Actions> {
        let now = view.tick;
        // two equal weapons: the second one would be sold as loot if it went to town before it is on
        let holds = (who.is_dual() && !away).then(Actions::none);
        if super::skills::arming(view) {
            return None;
        }
        // (what became of it is not to be seen yet)
        let takes_off = |a: &Action| matches!(a, Action::TakeOff { .. });
        if view.pending.iter().any(takes_off) {
            return holds;
        }
        self.hear(view, who, counts);
        if let Some(step) = who.next_step(&self.refused(now)) {
            // it is free to go to town and sell: with a full bag nothing comes off, however often it is asked for
            if !who.has_room(&step) {
                return None;
            }
            // it goes on with something else until then
            return self.change(step, now, dice).map(Actions::one).or(holds);
        }
        if view
            .pending
            .iter()
            .any(|a| matches!(a, Action::Give { .. }))
        {
            return holds;
        }
        if self.unwrap_gift(who.me, counts).is_some() {
            self.look_at = now + NO_GIFT;
        }
        if now < self.look_at || who.is_dual() && away {
            return None;
        }
        self.look_at = now + LOOK;
        // one at a time
        let gift = who.gifts(shops.stock(view.me.place)).into_iter().next();
        let item = gift.filter(|_| who.free_slots() > RESERVE)?;
        self.look_at = now + SECOND;
        self.gift = Some((item, stacks(who.me, item)));
        tracing::debug!(target: "ours::bots", bot = who.index.0, item, "given");
        Some(Actions::one(Action::Give { item, count: 1 }))
    }

    /// One tick of a bot that has a set ([`Who::has_set`]). `None`: nothing to do now.
    pub fn dress(
        &mut self,
        view: &View,
        who: &Who<'_>,
        finery: Finery,
        away: bool,
        dice: &mut Dice<'_>,
        counts: &mut Counts,
    ) -> Option<Actions> {
        if away {
            return None;
        }
        let now = view.tick;
        let holds = Some(Actions::none());
        let on_its_way = |a: &Action| {
            matches!(
                a,
                Action::Equip { .. } | Action::TakeOff { .. } | Action::GiveFinished { .. }
            )
        };
        if view.pending.iter().any(on_its_way) {
            return holds;
        }
        self.hear(view, who, counts);
        let of = (who.me.level, finery);
        if self.set.as_ref().is_none_or(|(known, _)| *known != of) {
            let set = kit(who.data, who.index, who.class, who.sex, of.0, &of.1);
            self.set = Some((of, set));
            self.look_at = now;
            self.failed.clear();
        }
        if let Some(item) = self.unwrap_gift(who.me, counts) {
            tracing::debug!(target: "ours::bots", bot = who.index.0, item, "a piece of its set did not come");
            self.late.push((item, now + NO_GIFT));
        }
        let refused = self.refused(now);
        let set = self.set.as_ref().map_or(&[][..], |(_, set)| set);
        if let Some(step) = who.dresses(set, &refused) {
            if !who.has_room(&step) {
                return None;
            }
            return self.change(step, now, dice).map(Actions::one).or(holds);
        }
        // one that was not put on is tried again in a moment
        let again = |(_, tries, until): &(u32, u32, u64)| *tries < TRIES && now < *until;
        if self.failed.iter().any(again) {
            return holds;
        }
        if who.is_buffing() {
            return None;
        }
        // The old piece does not come off for it. It will be sold, and must not be asked for again
        if let Some(item) = who.left_over(set, &refused) {
            self.failed.push((item, TRIES, now));
            return None;
        }
        if now < self.look_at {
            return None;
        }
        self.look_at = now + LOOK;
        self.late.retain(|(_, until)| now < *until);
        // what it cannot put on is not asked for again
        let may = |p: &Piece| {
            !refused.contains(&p.item) && !self.late.iter().any(|(item, _)| *item == p.item)
        };
        // one at a time, and with room for what comes off for it
        let piece = who
            .misses(set, may)
            .filter(|_| who.free_slots() > RESERVE)?;
        self.look_at = now;
        self.gift = Some((piece.item, stacks(who.me, piece.item)));
        tracing::debug!(target: "ours::bots", bot = who.index.0, item = piece.item, "given for its set");
        Some(Actions::one(piece.gift()))
    }
}

impl Behaviour for Gear {
    fn name(&self) -> &'static str {
        "gear"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let shared = std::sync::Arc::clone(&mind.shared);
        let who = Who::of(&shared, mind, view);
        let Mind {
            dice, tally, trip, ..
        } = mind;
        let mut dice = |between| dice.ticks(between);
        let (away, counts) = (trip.is_some(), &mut tally.town);
        if who.has_set() {
            return self.dress(view, &who, shared.finery(), away, &mut dice, counts);
        }
        self.look(view, &who, &shared.shops, away, &mut dice, counts)
    }
}
