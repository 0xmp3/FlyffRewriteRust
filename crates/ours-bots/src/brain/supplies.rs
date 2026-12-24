//! Behaviour: go to town, to sell and to buy (#182).
//!
//! **When** ([`Who::due`]): looked at every 30 seconds, with at least five minutes between two trips. The bag is nearly full,
//! heals, drinks or arrows run out, or a shop sells better gear that the bot can pay.
//!
//! **The trip.** Far from town the bot uses a Town Blinkwing, if it has one, so that players see it leave. Then the server puts it
//! beside the shopkeeper, and it sells and buys through the shop as a player does, at three shops at most. After 20 to 40
//! seconds it is put back on its ground. The host logs a bot out when nobody was near it for a minute, and in town nobody may
//! be: so [`LONGEST`] has to stay well below that.
//!
//! **What came of an action is read from the bag and the place.** Its end is shown for one tick only, and a fight or a new helmet
//! may have taken that one.
//!
//! **An errand.** For a journey [`super::travel`] wants one Blinkwing to another continent ([`super::Mind::errand`]). Then a trip
//! begins at once, that Blinkwing is the first thing it buys, and with it in its bag the bot does not go back: the trip ends in
//! town. Its time there is shorter by what the flight takes. The time of the next ordinary trip stays as it was.
//!
//! **A purchase can fail without a word:** the price does not show a tax or the server's rates. Nothing is planned with more than
//! two thirds of the penya, and an item that did not come is left alone for a while ([`NOT_AGAIN`]).

use super::gear::{Dice, RESERVE, Slot, Who, can_use};
use super::rest::heals;
use super::skills::{Arms, Use, gives, plan, use_of};
use super::{Behaviour, Mind, SECOND, Shared};
use crate::roster::classes;
use crate::types::{Action, Actions, Area, BagItem, Ground, Identity, Me, Place, View};
use crate::world::shops::{Shops, price};
use flyff_common::defs::attribute::{DST_FP, DST_MP};
use flyff_common::defs::itemkind::{
    IK2_BLINKWING, IK2_RIDING, IK3_ARROW, IK3_BOW, IK3_EVENTMAIN, IK3_QUEST, IK3_STAFF,
    IK3_TOWNBLINKWING, IK3_WAND,
};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_data::props::item::ItemProp;
use flyff_rules::consts::NULL_ID;

/// How a supply is kept up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stock {
    /// With fewer than this a trip is due.
    pub low: u32,
    /// It buys up to this many.
    pub upto: u32,
    /// For at most one part in so many of its penya.
    pub share: u32,
}

/// Food and pills.
pub const HEALS: Stock = Stock {
    low: 3,
    upto: 20,
    share: 3,
};
/// Drinks, for MP and for FP each. A bot drinks only when it pays (the rule in [`super::skills`]): 2 to 6 times in 8 minutes in
/// short runs, so 40 last for about an hour or more. The share of the penya is that of our old bots.
pub const DRINKS: Stock = Stock {
    low: 5,
    upto: 40,
    share: 6,
};
/// Arrows.
pub const ARROWS: Stock = Stock {
    low: 150,
    upto: 1000,
    share: 2,
};
/// Town Blinkwings. Too few are no reason for a trip.
pub const WINGS: Stock = Stock {
    low: 5,
    upto: 10,
    share: 5,
};
/// A heal or a drink should give back at least a quarter of the whole; of those the one that gives the most for its price
/// is bought. Food for less than a tenth of the HP does not count as a heal at all.
const ENOUGH: i32 = 4;
const CRUMB: i32 = 10;
/// Gear is bought for at most two thirds of the penya.
const GEAR_SHARE: (u32, u32) = (2, 3);
/// With fewer free slots than this the bag is nearly full.
const BAG_LOW: usize = 5;

/// How often it looks whether a trip is due, and the least time between two.
const LOOK: u64 = 30 * SECOND;
const GAP: u64 = 300 * SECOND;
/// The most shops in one trip.
const SHOPS: usize = 3;
/// Its time in town, at least and at most. The upper end is left for what takes longer than planned.
const STAY: (u64, u64) = (20 * SECOND, 35 * SECOND);
/// It goes back after this long in town, whatever it is doing, and begins nothing new this long before.
pub const LONGEST: u64 = 40 * SECOND;
const LAST_CALL: u64 = 4 * SECOND;
/// Further away than this from every shop is far from town, metres.
const FAR_M: f32 = 120.0;
/// A Blinkwing takes the bot at least this far, metres. How long it may take beyond its own time.
const LEAP_M: f32 = 50.0;
const WING_LATE: u64 = 3 * SECOND;
/// This near to where it was to be put is there, metres.
const THERE_M: f32 = 5.0;
/// From one try of a teleport to the next, and how many there are.
const TRY_AGAIN: u64 = SECOND;
const TRIES: u32 = 3;
/// The shopkeeper comes in sight within this time, and serves from this near, metres.
const SEEN: u64 = 4 * SECOND;
const SERVES_M: f32 = 30.0;
/// From its arrival at a shop to the first trade, and from one trade to the next, at least and at most.
const HELLO: (u64, u64) = (SECOND, 2 * SECOND);
const NEXT: (u64, u64) = (2, 6);
/// An item that could not be bought is not tried again before this.
const NOT_AGAIN: u64 = 30 * 60 * SECOND;
/// Around its ground this far out is still on it, metres.
const EDGE_M: f32 = 8.0;

/// What a bot did about its gear and supplies since it logged in, for logs and tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Trips to town.
    pub trips: u32,
    /// Those that are over.
    pub ended: u32,
    /// Stacks sold.
    pub sold: u32,
    /// Purchases.
    pub bought: u32,
    /// Pieces of gear the server gave it.
    pub given: u32,
    /// Items it put on by itself.
    pub equipped: u32,
}

/// Why a trip is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The bag is nearly full, and there is something to sell.
    Bag,
    /// This supply runs out.
    Low(Want),
    /// A shop sells better gear that it can pay.
    Gear(Slot),
}

/// Something to buy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// Food or pills.
    Heals,
    /// Drinks for MP (`DST_MP`) or FP (`DST_FP`).
    Drinks(u32),
    /// Arrows.
    Arrows,
    /// A piece of gear.
    Gear(Slot),
    /// Town Blinkwings.
    Wings,
    /// The Blinkwing of an errand.
    Errand,
}

impl Want {
    /// The supplies, the most urgent first.
    const SUPPLIES: [Self; 5] = [
        Self::Heals,
        Self::Arrows,
        Self::Drinks(DST_MP),
        Self::Drinks(DST_FP),
        Self::Wings,
    ];
}

/// One purchase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buy {
    /// What for.
    pub want: Want,
    /// Which (`ItemProp` id).
    pub item: u32,
    /// How many.
    pub count: u32,
    /// It is worth a way to another shop. Else it is bought only where the bot is anyway.
    pub go: bool,
}

/// What there is to spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Purse {
    /// Penya now.
    pub gold: u32,
    /// Penya when it began to buy: the shares count from there.
    pub whole: u32,
    /// Of that, what is left for gear.
    pub gear: u32,
    /// Free bag slots.
    pub slots: usize,
}

impl Purse {
    /// With all of `gold` still to be spent.
    pub fn new(gold: u32, slots: usize) -> Self {
        let (part, of) = GEAR_SHARE;
        Self {
            gold,
            whole: gold,
            gear: gold / of * part,
            slots,
        }
    }
}

/// How long the use of a Blinkwing may take, in ticks.
pub(super) fn wing_ticks(p: &ItemProp) -> u64 {
    let ms = p.skill_ready_type;
    let cast = if ms == NULL_ID { 0 } else { u64::from(ms) };
    (cast * SECOND).div_ceil(1000) + WING_LATE
}

fn is_town_wing(p: &ItemProp) -> bool {
    p.item_kind2 == IK2_BLINKWING && p.item_kind3 == IK3_TOWNBLINKWING
}

/// Of `all` (item, what it gives) the one with the most for its price among those that give `enough`; without any, the one that
/// gives the most.
fn worth<'a>(all: &[(&'a ItemProp, i32)], enough: i32) -> Option<&'a ItemProp> {
    let cost = |p: &ItemProp| i64::from(price(p).unwrap_or(u32::MAX));
    let good = all.iter().filter(|(_, n)| *n >= enough);
    let best = good.max_by(|(a, x), (b, y)| {
        // x / cost(a) against y / cost(b)
        let (l, r) = (i64::from(*x) * cost(b), i64::from(*y) * cost(a));
        l.cmp(&r).then(x.cmp(y)).then(b.id.cmp(&a.id))
    });
    let most = || {
        all.iter()
            .max_by_key(|(p, n)| (*n, std::cmp::Reverse((price(p), p.id))))
    };
    best.or_else(most).map(|(p, _)| *p)
}

impl<'a> Who<'a> {
    /// `p` is a heal worth carrying for this bot, also when its level is still too low for it.
    fn is_heal(&self, p: &ItemProp) -> bool {
        let hp = heals(p);
        hp > 0 && hp >= self.me.hp.max / CRUMB
    }

    /// Its class shoots with a bow.
    fn shoots(&self) -> bool {
        classes::weapon(self.class, self.index) == IK3_BOW
    }

    /// It has a use for drinks for MP (`DST_MP`) or FP (`DST_FP`), by the rule in [`super::skills`]: a buff or a heal that it
    /// has learned costs that. Attack skills count only for those who fight with spells: they are the ones who always
    /// drink for them. (An archer does so against some monsters, and has drinks for its buffs.)
    fn drinks(&self, dst: u32) -> bool {
        let arms = Arms::of(self.data, self.me, self.class, self.index);
        let spells = matches!(arms.main, IK3_WAND | IK3_STAFF);
        self.me.skills.iter().filter(|s| s.level > 0).any(|s| {
            let Some(p) = self.data.skill(s.skill) else {
                return false;
            };
            let add = self.data.add_skill(p.sub_define, s.level);
            let costs = add.is_some_and(|a| if dst == DST_MP { a.req_mp } else { a.req_fp } > 0);
            costs
                && match use_of(self.data, p, &arms) {
                    Some(Use::Heal | Use::Buff) => true,
                    Some(Use::Strike) => spells,
                    None => false,
                }
        })
    }

    /// `p` is what `want` asks for, and the bot can use it.
    fn serves(&self, want: Want, p: &ItemProp) -> bool {
        can_use(p, self.me.level)
            && match want {
                Want::Heals => self.is_heal(p),
                Want::Drinks(dst) => gives(p, dst) > 0,
                Want::Arrows => p.item_kind3 == IK3_ARROW,
                Want::Wings => is_town_wing(p),
                Want::Gear(slot) => self.wears(p) == Some(slot),
                Want::Errand => false,
            }
    }

    /// How many it has, worn ones too.
    pub fn count(&self, want: Want) -> u32 {
        let all = self.items().filter(|(_, p)| self.serves(want, p));
        all.map(|(b, _)| b.count).sum()
    }

    /// How it keeps up `want`. `None`: it has no use for it, or it is gear.
    fn keeps(&self, want: Want) -> Option<Stock> {
        let job = self.me.job != JOB_VAGRANT;
        match want {
            Want::Heals => Some(HEALS),
            Want::Drinks(dst) => (job && self.drinks(dst)).then_some(DRINKS),
            Want::Arrows => (job && self.shoots()).then_some(ARROWS),
            Want::Wings => Some(WINGS),
            Want::Gear(_) | Want::Errand => None,
        }
    }

    /// The item of `stock` that it buys for the supply `want`.
    fn choice(
        &self,
        want: Want,
        stock: &[u32],
        purse: &Purse,
        skip: &[u32],
    ) -> Option<&'a ItemProp> {
        let data = self.data;
        let mut all: Vec<&ItemProp> = stock
            .iter()
            .filter(|i| !skip.contains(i))
            .filter_map(|i| data.item(*i))
            .filter(|p| price(p).is_some() && self.serves(want, p))
            .collect();
        // better plenty of the small ones than one big pill: only what it can pay enough of, if there is such a thing
        let pays = |p: &&ItemProp| {
            self.keeps(want).zip(price(p)).is_some_and(|(k, c)| {
                u64::from(c) * u64::from(k.low) <= u64::from(purse.whole / k.share)
            })
        };
        if all.iter().any(pays) {
            all.retain(pays);
        }
        let of = |gives: &dyn Fn(&ItemProp) -> i32, whole: i32| {
            let all: Vec<_> = all.iter().map(|p| (*p, gives(p))).collect();
            worth(&all, whole / ENOUGH)
        };
        match want {
            Want::Heals => of(&heals, self.me.hp.max),
            Want::Drinks(dst) => {
                let whole = if dst == DST_MP {
                    self.me.mp.max
                } else {
                    self.me.fp.max
                };
                of(&|p| gives(p, dst), whole)
            }
            _ => all.iter().copied().min_by_key(|p| (price(p), p.id)),
        }
    }

    /// The purchase for the supply `want` out of `stock`. `None`: it has enough, or no penya or room.
    fn supply(&self, want: Want, stock: &[u32], purse: &Purse, skip: &[u32]) -> Option<Buy> {
        let keeps = self.keeps(want)?;
        let have = self.count(want);
        if have >= keeps.upto || want == Want::Wings && have >= keeps.low {
            return None;
        }
        let p = self.choice(want, stock, purse, skip)?;
        let cost = price(p)?;
        let pays = purse.gold.min(purse.whole / keeps.share) / cost;
        // on top of the stacks it has, and in new ones
        let pack = p.pack_max.max(1);
        let same = self.me.bag.iter().filter(|b| b.item == p.id && !b.worn);
        let on_top: u32 = same.map(|b| pack.saturating_sub(b.count)).sum();
        let slots = u32::try_from(purse.slots.saturating_sub(RESERVE)).unwrap_or(0);
        let fits = on_top.saturating_add(slots.saturating_mul(pack));
        let count = (keeps.upto - have).min(pays).min(fits);
        (count > 0).then_some(Buy {
            want,
            item: p.id,
            count,
            go: have * 2 < keeps.upto,
        })
    }

    /// The gear it buys out of `stock`, weapon first. What is far behind it does not buy: that is given.
    fn gear(&self, stock: &[u32], purse: &Purse, done: &[Want], skip: &[u32]) -> Vec<Buy> {
        let mut left = purse.gear.min(purse.gold);
        let mut slots = purse.slots.saturating_sub(RESERVE);
        let mut all = Vec::new();
        for slot in Slot::ALL {
            let want = Want::Gear(slot);
            if slots == 0 || done.contains(&want) || self.is_behind(slot) {
                continue;
            }
            let pays = |p: &ItemProp| !skip.contains(&p.id) && price(p).is_some_and(|c| c <= left);
            if let Some(p) = self.better(slot, stock, pays) {
                left -= price(p).unwrap_or(0);
                slots -= 1;
                all.push(Buy {
                    want,
                    item: p.id,
                    count: 1,
                    go: true,
                });
            }
        }
        all
    }

    /// Everything it wants out of `stock`: the supplies that run out, then gear, then the other supplies. Without what is
    /// `done`, and without the items in `skip`.
    pub fn list(&self, stock: &[u32], purse: &Purse, done: &[Want], skip: &[u32]) -> Vec<Buy> {
        let open = Want::SUPPLIES.into_iter().filter(|w| !done.contains(w));
        let supplies = open.filter_map(|w| self.supply(w, stock, purse, skip));
        let (low, rest): (Vec<Buy>, Vec<Buy>) = supplies.partition(|b| self.is_low(b.want));
        let gear = self.gear(stock, purse, done, skip);
        low.into_iter().chain(gear).chain(rest).collect()
    }

    fn is_low(&self, want: Want) -> bool {
        want != Want::Wings && self.keeps(want).is_some_and(|k| self.count(want) < k.low)
    }

    /// What it sells: everything but supplies, quest items, Blinkwings, rides, paid items, and gear that is or will be the
    /// best it has for its class. Without the items in `unsold`.
    pub fn junk(&self, unsold: &[u32]) -> Vec<BagItem> {
        let best = |b: &BagItem, slot| {
            let has = self.has(slot);
            has.is_some_and(|(h, _)| h.storage_id == b.storage_id)
        };
        // for later: the best one, if it is better than what it has now
        let later = |b: &BagItem, slot| {
            let now = self.has(slot).map_or(0, |(_, p)| super::gear::score(p));
            let all = self
                .items()
                .filter(|(_, p)| self.will_wear(p) == Some(slot));
            let good = all
                .map(|(b, p)| (super::gear::score(p), b.storage_id))
                .max();
            good.is_some_and(|(s, id)| id == b.storage_id && s > now)
        };
        let keeps = |b: &BagItem, p: &ItemProp| {
            b.worn
                || unsold.contains(&b.item)
                || price(p).is_none()
                || (p.charged > 0)
                || matches!(p.item_kind3, IK3_QUEST | IK3_EVENTMAIN)
                || matches!(p.item_kind2, IK2_BLINKWING | IK2_RIDING)
                || self.is_heal(p)
                || gives(p, DST_MP) > 0
                || gives(p, DST_FP) > 0
                || p.item_kind3 == IK3_ARROW && self.shoots()
                || self.wears(p).is_some_and(|slot| best(b, slot))
                || self.will_wear(p).is_some_and(|slot| later(b, slot))
        };
        let junk = self.items().filter(|(b, p)| !keeps(b, p));
        junk.map(|(b, _)| *b).collect()
    }

    /// What it will have to spend once `junk` is sold: a shop pays a quarter of the price.
    fn after_sale(&self, junk: &[BagItem]) -> Purse {
        let pays = |b: &BagItem| {
            let one = self.data.item(b.item).and_then(price).unwrap_or(0) / 4;
            one.max(1).saturating_mul(b.count)
        };
        let gold = junk
            .iter()
            .fold(self.me.gold, |sum, b| sum.saturating_add(pays(b)));
        Purse::new(gold, self.free_slots() + junk.len())
    }

    /// Once its junk is sold it can pay something for `cost` beside the food it lacks. As always two thirds of the penya have to
    /// be enough: a price may be higher than the data says.
    pub(super) fn pays_beside_food(&self, cost: u32, stock: &[u32]) -> bool {
        let purse = self.after_sale(&self.junk(&[]));
        let food = self.supply(Want::Heals, stock, &purse, &[]);
        let food = food.map_or(0, |b| {
            let one = self.data.item(b.item).and_then(price).unwrap_or(0);
            one.saturating_mul(b.count)
        });
        cost.saturating_add(food) <= purse.gear
    }

    /// Why a trip is due now, if it is. `skip`: items it could not buy or sell lately.
    pub fn due(&self, stock: &[u32], skip: &[u32]) -> Option<Why> {
        if stock.is_empty() {
            return None;
        }
        let junk = self.junk(skip);
        if self.free_slots() < BAG_LOW && !junk.is_empty() {
            return Some(Why::Bag);
        }
        let purse = self.after_sale(&junk);
        // only when it comes back with enough: else it would go again and again
        let low = Want::SUPPLIES.into_iter().filter(|w| self.is_low(*w));
        let enough = |w: &Want| {
            let buy = self.supply(*w, stock, &purse, skip);
            let least = self.keeps(*w).map_or(0, |k| k.low);
            buy.is_some_and(|b| self.count(*w) + b.count >= least)
        };
        if let Some(w) = low.into_iter().find(enough) {
            return Some(Why::Low(w));
        }
        self.gear(stock, &purse, &[], skip)
            .first()
            .and_then(|b| match b.want {
                Want::Gear(slot) => Some(Why::Gear(slot)),
                _ => None,
            })
    }
}

/// The supplies that a new bot begins with, item and how many: what a trip to town would choose for it, as many as it keeps.
/// Without them nearly every bot would leave for town in its first half minute. `me`: the bot with its whole gear and penya. Its
/// skill points are not spent yet, so the skills it will have count.
pub fn first(shared: &Shared, me: &Me, who: &Identity) -> Vec<(u32, u32)> {
    let mut me = me.clone();
    let (data, rules) = (&shared.data, &shared.rules);
    let motions = shared.motions.as_deref();
    for (skill, level) in plan(data, rules, motions, &me, who.class, who.index) {
        let mut same = me.skills.iter_mut();
        if let Some(s) = same.find(|s| s.skill == skill) {
            s.level = level;
        }
    }
    let who = Who {
        data,
        rules,
        me: &me,
        sex: who.sex,
        class: who.class,
        index: who.index,
    };
    let stock = shared.shops.stock(me.place);
    let purse = Purse::new(me.gold, who.free_slots());
    let all = Want::SUPPLIES.into_iter().filter_map(|want| {
        let item = who.supply(want, stock, &purse, &[])?.item;
        let lacks = who.keeps(want)?.upto - who.count(want);
        let pack = data.item(item)?.pack_max.max(1);
        Some((item, lacks.min(pack)))
    });
    all.collect()
}

/// Where a bot that left from `here` is put back after a trip: there, if that is on its ground, else at the ground's entry.
fn home(here: Place, ground: Option<&Ground>) -> Place {
    let within = |a: &Area| {
        a.world == here.world
            && (a.x1 - EDGE_M..=a.x2 + EDGE_M).contains(&here.x)
            && (a.z1 - EDGE_M..=a.z2 + EDGE_M).contains(&here.z)
    };
    ground
        .filter(|g| !within(&g.area))
        .map_or(here, |g| g.entry)
}

/// What a bot on a trip is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    /// It thinks about the next thing until this tick.
    Choose(u64),
    /// It uses a Blinkwing at `from`, until then at the latest.
    Fly { from: Place, until: u64 },
    /// The server puts it at `to`, beside a shopkeeper; `None`: back home.
    Go {
        to: Place,
        keeper: Option<usize>,
        asked: Option<u64>,
        tries: u32,
    },
    /// Beside a shopkeeper, who has to come in sight.
    Look { until: u64 },
    /// It sells this stack.
    Sell { stack: u32, item: u32, count: u32 },
    /// It buys, and had so many before.
    Buy { item: u32, had: u32 },
}

/// One trip.
#[derive(Clone, Debug)]
struct Trip {
    /// Where it was.
    from: Place,
    doing: Doing,
    /// In town since this tick, and until that one if it has nothing more to do.
    town: Option<(u64, u64)>,
    /// The shopkeeper it is at, and all it was at.
    here: Option<usize>,
    visited: Vec<usize>,
    /// Set once everything is sold.
    purse: Option<Purse>,
    /// What it has bought, or tried to.
    done: Vec<Want>,
    /// It goes for this Blinkwing, and the flight takes so many ticks.
    errand: Option<(u32, u64)>,
}

impl Trip {
    /// The tick it goes back at, whatever it is doing. Not known before it is in town.
    fn latest(&self) -> u64 {
        let flight = self.errand.map_or(0, |(_, ticks)| ticks);
        self.town
            .map_or(u64::MAX, |(since, _)| since + LONGEST - flight)
    }

    /// It has the Blinkwing it went for.
    fn has_wing(&self, who: &Who<'_>) -> bool {
        self.errand.is_some_and(|(wing, _)| held(who, wing) > 0)
    }
}

/// See the module.
#[derive(Default)]
pub struct Supplies {
    trip: Option<Trip>,
    /// It looks whether a trip is due at this tick; 0: it has not looked yet.
    look_at: u64,
    /// Items that could not be bought or sold, until when.
    failed: Vec<(u32, u64)>,
    /// The Blinkwing it is to buy.
    errand: Option<u32>,
}

/// What to do next in town.
enum Next {
    Sell(BagItem),
    Buy(Buy),
    To(usize),
    Nothing,
}

/// How many of `item` are in its bag.
pub(super) fn held(who: &Who<'_>, item: u32) -> u32 {
    let same = who.me.bag.iter().filter(|b| b.item == item);
    same.map(|b| b.count).sum()
}

impl Supplies {
    /// It is on a trip.
    pub fn away(&self) -> bool {
        self.trip.is_some()
    }

    /// One tick. `None`: nothing to do, no trip is due. `ground`: the one it hunts on.
    pub fn look(
        &mut self,
        view: &View,
        who: &Who<'_>,
        shops: &Shops,
        ground: Option<&Ground>,
        dice: &mut Dice<'_>,
        counts: &mut Counts,
    ) -> Option<Actions> {
        let now = view.tick;
        if let Some(mut trip) = self.trip.take() {
            let actions = self.go_on(&mut trip, view, who, (shops, ground), dice, counts);
            if actions.is_some() {
                self.trip = Some(trip);
            } else {
                self.look_at = match trip.errand {
                    // the ordinary trips go on as if nothing had been
                    Some(_) => self.look_at.max(now + LOOK),
                    None => now + GAP,
                };
                counts.ended += 1;
                tracing::debug!(target: "ours::bots", bot = who.index.0, ?counts, gold = who.me.gold, "back from town");
            }
            return actions;
        }
        if self.look_at == 0 {
            // not all bots at once
            self.look_at = now + dice((1, LOOK));
        }
        let here = view.me.place;
        let stock = shops.stock(here);
        let errand = self.errand.filter(|wing| {
            held(who, *wing) == 0 && stock.contains(wing) && !self.skip().contains(wing)
        });
        if errand.is_none() && now < self.look_at {
            return None;
        }
        self.failed.retain(|(_, until)| now < *until);
        let mut why = None;
        if errand.is_none() {
            self.look_at = now + LOOK;
            why = Some(who.due(stock, &self.skip())?);
        }
        tracing::debug!(target: "ours::bots", bot = who.index.0, ?why, ?errand, gold = who.me.gold, "to town");
        counts.trips += 1;
        let mut trip = Trip {
            from: here,
            doing: Doing::Choose(now),
            town: None,
            here: None,
            visited: Vec::new(),
            purse: None,
            done: Vec::new(),
            errand: errand.and_then(|wing| Some((wing, wing_ticks(who.data.item(wing)?)))),
        };
        let far = shops.near(here).first().is_some_and(|(_, d)| *d > FAR_M);
        let mut bag = who.items();
        let wing = bag.find(|(b, p)| far && !b.worn && who.serves(Want::Wings, p));
        let actions = match wing {
            Some((b, p)) => {
                trip.doing = Doing::Fly {
                    from: here,
                    until: now + wing_ticks(p),
                };
                Actions::one(Action::UseItem {
                    storage_id: b.storage_id,
                })
            }
            None => Actions::none(),
        };
        self.trip = Some(trip);
        Some(actions)
    }

    fn skip(&self) -> Vec<u32> {
        self.failed.iter().map(|(item, _)| *item).collect()
    }

    /// The next step of a trip. `None`: it is over.
    fn go_on(
        &mut self,
        trip: &mut Trip,
        view: &View,
        who: &Who<'_>,
        (shops, ground): (&Shops, Option<&Ground>),
        dice: &mut Dice<'_>,
        counts: &mut Counts,
    ) -> Option<Actions> {
        let now = view.tick;
        let wait = Some(Actions::none());
        let back = |trip: &mut Trip| {
            trip.here = None;
            trip.doing = Doing::Go {
                to: home(trip.from, ground),
                keeper: None,
                asked: None,
                tries: 0,
            };
        };
        let going_back = matches!(trip.doing, Doing::Go { keeper: None, .. });
        if now >= trip.latest() && !going_back {
            if trip.has_wing(who) {
                return None;
            }
            back(trip);
        }
        match trip.doing {
            Doing::Choose(at) => {
                let last_call = trip.latest() - LAST_CALL;
                if now < at {
                    return wait;
                }
                let next = if now < last_call {
                    self.next(trip, view, who, shops)
                } else {
                    Next::Nothing
                };
                let npc = trip.here.and_then(|i| npc_of(view, shops, i));
                match (next, npc) {
                    (Next::To(i), _) => {
                        let spots = shops.list().get(i).map_or(&[][..], |k| &k.spots);
                        let n = who.index.0 as usize % spots.len().max(1);
                        trip.visited.push(i);
                        let to = *spots.get(n)?;
                        trip.here = None;
                        trip.doing = Doing::Go {
                            to,
                            keeper: Some(i),
                            asked: None,
                            tries: 0,
                        };
                        wait
                    }
                    (Next::Sell(b), Some(npc)) => {
                        trip.doing = Doing::Sell {
                            stack: b.storage_id,
                            item: b.item,
                            count: b.count,
                        };
                        Some(Actions::one(Action::Sell {
                            npc,
                            storage_id: b.storage_id,
                            count: b.count,
                        }))
                    }
                    (Next::Buy(b), Some(npc)) => {
                        trip.done.push(b.want);
                        trip.doing = Doing::Buy {
                            item: b.item,
                            had: held(who, b.item),
                        };
                        Some(Actions::one(Action::Buy {
                            npc,
                            item: b.item,
                            count: b.count,
                        }))
                    }
                    // the shopkeeper went out of sight
                    (Next::Sell(_) | Next::Buy(_), None) => {
                        trip.here = None;
                        wait
                    }
                    (Next::Nothing, _) => match trip.town {
                        // it never got there
                        None => None,
                        Some(_) if trip.has_wing(who) => None,
                        Some((_, until)) => {
                            if now >= until {
                                back(trip);
                            }
                            wait
                        }
                    },
                }
            }
            Doing::Fly { from, until } => {
                let flown = from.distance(view.me.place).is_none_or(|d| d > LEAP_M);
                if flown {
                    trip.town.get_or_insert((now, now + dice(STAY)));
                }
                if flown || now > until {
                    trip.doing = Doing::Choose(now + dice(NEXT));
                }
                wait
            }
            Doing::Go {
                to,
                keeper,
                asked,
                tries,
            } => {
                let action = Action::Teleport(to);
                if view.pending.contains(&action) {
                    return wait;
                }
                let there = view.me.place.distance(to).is_some_and(|d| d <= THERE_M);
                if there {
                    keeper?;
                    trip.town.get_or_insert((now, now + dice(STAY)));
                    trip.here = keeper;
                    trip.doing = Doing::Look { until: now + SEEN };
                    return wait;
                }
                if asked.is_some_and(|t| now < t + TRY_AGAIN) {
                    return wait;
                }
                if tries >= TRIES {
                    // from here it finds its way home on foot; another shop may do
                    keeper?;
                    trip.doing = Doing::Choose(now);
                    return wait;
                }
                trip.doing = Doing::Go {
                    to,
                    keeper,
                    asked: Some(now),
                    tries: tries + 1,
                };
                Some(Actions::one(action))
            }
            Doing::Look { until } => {
                let seen = trip.here.and_then(|i| npc_of(view, shops, i)).is_some();
                if seen {
                    trip.doing = Doing::Choose(now + dice(HELLO));
                } else if now > until {
                    trip.here = None;
                    trip.doing = Doing::Choose(now);
                }
                wait
            }
            Doing::Sell { stack, item, count } => {
                let asks = |a: &Action| matches!(a, Action::Sell { storage_id, .. } if *storage_id == stack);
                if view.pending.iter().any(asks) {
                    return wait;
                }
                let left = who.me.bag.iter().find(|b| b.storage_id == stack);
                if left.is_some_and(|b| b.item == item && b.count >= count) {
                    self.failed.push((item, now + NOT_AGAIN));
                } else {
                    counts.sold += 1;
                }
                trip.doing = Doing::Choose(now + dice(NEXT));
                wait
            }
            Doing::Buy { item, had } => {
                let asks = |a: &Action| matches!(a, Action::Buy { item: i, .. } if *i == item);
                if view.pending.iter().any(asks) {
                    return wait;
                }
                if held(who, item) > had {
                    counts.bought += 1;
                } else {
                    self.failed.push((item, now + NOT_AGAIN));
                }
                trip.doing = Doing::Choose(now + dice(NEXT));
                wait
            }
        }
    }

    /// What to do now: sell first, then buy what is sold here, then on to where the next thing is sold. At the last shop it
    /// takes what comes nearest to its wishes.
    fn next(&self, trip: &mut Trip, view: &View, who: &Who<'_>, shops: &Shops) -> Next {
        let skip = self.skip();
        let here = trip.here.and_then(|i| shops.list().get(i));
        let gold = who.me.gold;
        let errand = trip
            .errand
            .map(|(item, _)| Buy {
                want: Want::Errand,
                item,
                count: 1,
                go: true,
            })
            .filter(|b| !trip.done.contains(&b.want) && !trip.has_wing(who));
        // before anything else, also before the sale if it can: that may take all its time
        if let (Some(b), Some(k)) = (errand, here)
            && k.sells(b.item)
            && who
                .data
                .item(b.item)
                .and_then(price)
                .is_some_and(|c| c <= gold)
        {
            return Next::Buy(b);
        }
        let purse = match (&mut trip.purse, here) {
            (Some(p), _) => {
                // (only gear costs it part of what is meant for gear)
                *p = Purse {
                    gold,
                    slots: who.free_slots(),
                    ..*p
                };
                *p
            }
            (None, None) => who.after_sale(&who.junk(&skip)),
            (None, Some(_)) => {
                if let Some(b) = who.junk(&skip).first() {
                    return Next::Sell(*b);
                }
                *trip.purse.insert(Purse::new(gold, who.free_slots()))
            }
        };
        let place = view.me.place;
        let list = |stock: &[u32]| {
            let mut all = who.list(stock, &purse, &trip.done, &skip);
            all.splice(0..0, errand.filter(|b| stock.contains(&b.item)));
            all
        };
        let all = list(shops.stock(place));
        let found = here.and_then(|k| all.iter().find(|b| k.sells(b.item)).copied());
        let near = shops.near(place);
        let open = |i: &usize| !trip.visited.contains(i);
        let sells = |b: &Buy| {
            let shop = |i: &usize| shops.list().get(*i).is_some_and(|k| k.sells(b.item));
            near.iter().map(|(i, _)| *i).find(|i| open(i) && shop(i))
        };
        let further = trip.visited.len() < SHOPS;
        let to = || all.iter().filter(|b| b.go && further).find_map(sells);
        // (it has something to sell, and nothing to buy)
        let any = || {
            let unsold = further && trip.purse.is_none();
            near.iter().map(|(i, _)| *i).find(|i| unsold && open(i))
        };
        let rest = || here.and_then(|k| list(&k.stock).first().copied());
        let next = match found {
            Some(b) => Next::Buy(b),
            None => match to().or_else(any) {
                Some(i) => Next::To(i),
                None => rest().map_or(Next::Nothing, Next::Buy),
            },
        };
        if let (Next::Buy(b), Some(p)) = (&next, &mut trip.purse)
            && matches!(b.want, Want::Gear(_))
        {
            let cost = who.data.item(b.item).and_then(price).unwrap_or(0);
            p.gear = p.gear.saturating_sub(cost);
        }
        next
    }
}

/// The shopkeeper `i`, near enough to serve.
fn npc_of(view: &View, shops: &Shops, i: usize) -> Option<flyff_common::ObjId> {
    let k = shops.list().get(i)?;
    let near = |p: Place| view.me.place.distance(p).is_some_and(|d| d < SERVES_M);
    let mut same = view.npcs.iter().filter(|n| near(n.place));
    same.find(|n| n.key.eq_ignore_ascii_case(&k.key))
        .map(|n| n.id)
}

impl Behaviour for Supplies {
    fn name(&self) -> &'static str {
        "supplies"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let shared = std::sync::Arc::clone(&mind.shared);
        let who = Who::of(&shared, mind, view);
        let ground = mind.ground.and_then(|i| shared.grounds.get(i));
        self.errand = mind.errand;
        let Mind { dice, tally, .. } = &mut *mind;
        let mut dice = |between| dice.ticks(between);
        let (shops, town) = (&shared.shops, &mut tally.town);
        let was_away = self.away();
        let actions = self.look(view, &who, shops, ground, &mut dice, town);
        mind.trip = self.trip.as_ref().map(Trip::latest);
        if self.away() {
            // what it had chosen here is free for others
            mind.drop_target();
        } else if was_away {
            mind.pause(view.tick);
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{hunter, view};
    use super::*;
    use crate::types::Gauge;
    use crate::world::grounds::Grounds;
    use crate::world::path::Maps;
    use crate::world::shops::Keeper;
    use flyff_common::defs::attribute::DST_HP;
    use flyff_common::defs::itemkind::IK2_FOOD;
    use flyff_data::GameData;
    use std::sync::Arc;

    /// A shop sells bread, a feast that costs too much, and Town Blinkwings.
    fn shared() -> Arc<Shared> {
        let mut data = GameData::default();
        let item = |id, cost| ItemProp {
            id,
            cost,
            pack_max: 99,
            limit_level1: 1,
            circle_time: NULL_ID,
            ..Default::default()
        };
        for (id, cost, hp) in [(1, 10, 60), (2, 9000, 200)] {
            let mut food = item(id, cost);
            food.item_kind2 = IK2_FOOD;
            (food.dest_param[0], food.adj_param_val[0]) = (DST_HP, hp);
            let _ = data.items.insert(id, food);
        }
        let mut wing = item(3, 50);
        (wing.item_kind2, wing.item_kind3) = (IK2_BLINKWING, IK3_TOWNBLINKWING);
        let _ = data.items.insert(3, wing);
        let place = view(0, &[]).me.place;
        let keeper = Keeper {
            key: "baker".into(),
            place,
            spots: vec![place],
            stock: vec![1, 2, 3],
        };
        let shared = Shared::new(Arc::new(data), Maps::default(), Grounds::default());
        Arc::new(shared.with_shops(Shops::of(vec![keeper])))
    }

    #[test]
    fn a_new_bot_begins_with_what_a_trip_would_bring_and_needs_none() {
        let shared = shared();
        let bot = hunter(&shared, 1);
        let mut v = view(0, &[]);
        (v.me.level, v.me.gold) = (8, 6400);
        v.me.hp = Gauge { now: 200, max: 200 };
        let due = |v: &View| Who::of(&shared, &bot.mind, v).due(&[1, 2, 3], &[]);
        assert_eq!(due(&v), Some(Why::Low(Want::Heals)));
        let who = Identity {
            index: bot.mind.index,
            name: String::new(),
            sex: 0,
            personality: crate::types::Personality::Casual,
            class: bot.mind.class,
        };
        // the bread, as it could not pay the feast; and nothing that a Vagrant has no use for
        let given = first(&shared, &v.me, &who);
        assert_eq!(given, [(1, HEALS.upto), (3, WINGS.upto)]);
        for (n, (item, count)) in (0..).zip(given) {
            v.me.bag.push(BagItem {
                storage_id: n,
                item,
                count,
                worn: false,
                part: None,
                finish: Default::default(),
            });
        }
        assert_eq!(due(&v), None, "off to town all the same");
        assert_eq!(first(&shared, &v.me, &who), [], "a second time");
    }
}
