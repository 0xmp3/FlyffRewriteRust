//! Tests: shops and supplies (#182), with VS19's data. What a bot wears: `gear.rs`, with the helpers from here.
//!
//! What is sold and bought, and when a trip is due, is asked of [`Who`] directly. The trip itself is played by a whole
//! brain in a made-up town ([`Town`]) that answers for the body: no server ticks. One test at the end runs a trip on the server.
//!
//! **From level 60 on** a test sets the job, the skills and the gear itself ([`second`]). The HP, MP and FP there are those that bots
//! had on a test server, see [`GROWN`].
//!
//! The numbers are decisions of the project (the issue), not of retail. Prices, levels and what a shop sells are the data's.
//!
//! Not covered: how high a tax or `rates.shop_cost` makes a price (only that one is higher), a bag of 168 slots, a bot that is attacked on its trip.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common::start;
use flyff_common::defs::attribute::{DST_FP, DST_MP};
use flyff_common::defs::itemkind::{
    IK1_ARMOR, IK1_WEAPON, IK2_BLINKWING, IK2_CHARM, IK2_CLOTH, IK2_CLOTHETC, IK2_CLOTHWIG,
    IK2_JEWELRY, IK3_BCHARM, IK3_BOOTS, IK3_BOW, IK3_CHEERSTICK, IK3_KNUCKLEHAMMER, IK3_SHIELD,
    IK3_SWD, IK3_TOWNBLINKWING,
};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::neuz::{PARTS_BULLET, PARTS_MASK, PARTS_RING1, PARTS_RING2, PARTS_RWEAPON};
use flyff_common::{CharacterId, ObjId, WorldId};
use flyff_data::GameData;
use flyff_rules::consts::{NULL_ID, dst::DST_HP};
use flyff_rules::data::RulesData;
use flyff_rules::jobs::{SkillSource, init_level_skill_layout, sp_init_for};
use flyff_rules::regen::potion_restore;
use ours_actor::Actor;
use ours_bots::body::act::goes_to;
use ours_bots::body::{Body, Parts, Stage};
use ours_bots::brain::gear::{RESERVE, Slot, Who};
use ours_bots::brain::jobs;
use ours_bots::brain::kit::{Piece, kit as set_of};
use ours_bots::brain::rest::{heals, is_pill};
use ours_bots::brain::skills;
use ours_bots::brain::supplies::{
    ARROWS, BEST_FOOD, BEST_FP, BEST_MP, Buy, DRINKS, HEALS, LONGEST, PILLS, PILLS_AGAIN,
    PILLS_FIRST, POSTERS, Purse, WINGS, Want, Why, first,
};
use ours_bots::brain::{Hunter, Shared};
use ours_bots::roster::classes;
use ours_bots::roster::levels::{Start, penya};
use ours_bots::types::{
    Action, Actions, BagItem, BotIndex, Brain, Class, End, Ended, Finery, Gauge, Identity, Me, Npc,
    Personality, Place, Skill, Stats, View,
};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
use ours_bots::world::shops::{Shops, price};
use ours_testkit::TestServer;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const SECOND: u64 = 15;
/// Hunts nowhere near a town.
const FIELD: Place = Place {
    world: WorldId(1),
    x: 7600.0,
    z: 3700.0,
};

pub fn id(data: &GameData, define: &str) -> u32 {
    data.defines.get(define).unwrap().cast_unsigned()
}

/// What all of these tests need of a server.
pub struct Kit {
    pub data: Arc<GameData>,
    pub rules: RulesData,
    pub maps: Maps,
    pub shops: Shops,
}

impl Kit {
    pub fn new(server: &TestServer) -> Self {
        let data = server.handle().data();
        let maps = Maps::new(server.handle().derived().collision.clone(), &data);
        let placed = flyff_server::ours::bots::placed(server.handle());
        Self {
            rules: RulesData::from_game_data(&data),
            shops: Shops::build(&data, &maps, &placed),
            data,
            maps,
        }
    }

    pub fn stock(&self) -> &[u32] {
        self.shops.stock(FIELD)
    }

    pub fn id(&self, define: &str) -> u32 {
        id(&self.data, define)
    }

    /// A bot of `class` with the gear it has at the start of `gear`, now at `level`, with plenty of everything.
    pub fn bot(&self, class: Class, level: u32, gear: u32) -> Bot<'_> {
        let start = Start::of(&self.data, BotIndex(0), class, 0, gear);
        let full = Gauge {
            now: 1000,
            max: 1000,
        };
        let me = Me {
            id: ObjId(1),
            place: FIELD,
            y: 0.0,
            dead: false,
            sitting: false,
            hp: full,
            mp: full,
            fp: full,
            level,
            job: classes::job_at(class, level),
            skills: Vec::new(),
            skill_points: 0,
            buffs: Vec::new(),
            exp: 0,
            exp_stopped: false,
            stats: Stats::default(),
            stat_points: 0,
            gold: 0,
            bag: Vec::new(),
        };
        let mut bot = Bot {
            kit: self,
            me,
            class,
            index: BotIndex(0),
        };
        for g in &start.gear {
            let id = bot.add(g.item, g.count);
            if g.worn {
                bot.wear(id);
            }
        }
        bot
    }
}

/// A made-up bot.
pub struct Bot<'a> {
    kit: &'a Kit,
    pub me: Me,
    class: Class,
    pub index: BotIndex,
}

impl Bot<'_> {
    pub fn who(&self) -> Who<'_> {
        Who {
            data: &self.kit.data,
            rules: &self.kit.rules,
            me: &self.me,
            sex: 0,
            class: self.class,
            index: self.index,
        }
    }

    /// Puts a stack into the bag; its storage id.
    pub fn add(&mut self, item: u32, count: u32) -> u32 {
        add(&mut self.me, item, count)
    }

    pub fn wear(&mut self, storage_id: u32) {
        wear(&self.kit.data, &mut self.me, storage_id);
    }

    /// Its weapon is the weakest of the same level instead.
    fn outdate_weapon(&mut self) {
        let data = &self.kit.data;
        let (b, p) = self.who().has(Slot::Weapon).unwrap();
        let (old, kind, level) = (b.storage_id, p.item_kind3, p.limit_level1);
        let all = self.kit.stock().iter().filter_map(|i| data.item(*i));
        let same = all.filter(|p| p.item_kind3 == kind && p.limit_level1 == level);
        let weak = same.min_by_key(|p| p.ability_max).unwrap().id;
        let b = self.me.bag.iter_mut().find(|b| b.storage_id == old);
        assert_ne!(std::mem::replace(&mut b.unwrap().item, weak), weak);
    }

    /// It has the skills of its job and all its points, and has spent none.
    fn unlearned(&mut self) {
        let n = |v: u32| i32::try_from(v).unwrap();
        let (data, rules) = (&*self.kit.data, &self.kit.rules);
        let (level, job) = (n(self.me.level), n(self.me.job));
        let source = SkillSource {
            skills: &data.skills,
            job_skills: &data.job_skills,
        };
        let all = init_level_skill_layout(rules, &source, job, level, false);
        let all = all.iter().filter(|s| !s.is_empty());
        let skill = |s: &flyff_rules::jobs::JobSkill| Skill {
            skill: s.skill_id,
            level: s.level,
        };
        self.me.skills = all.map(skill).collect();
        self.me.skill_points = sp_init_for(level, job).cast_unsigned();
    }

    /// It learns what a bot of its class and level has learned.
    fn learn(&mut self) {
        self.unlearned();
        let (data, rules) = (&*self.kit.data, &self.kit.rules);
        for (skill, to) in skills::plan(data, rules, None, &self.me, self.class, self.index) {
            let mut all = self.me.skills.iter_mut();
            all.find(|s| s.skill == skill).unwrap().level = to;
        }
        self.me.skill_points = 0;
    }

    pub fn take(&mut self, item: u32) {
        self.me.bag.retain(|b| b.item != item);
    }

    /// The names of what it sells.
    fn junk(&self) -> Vec<u32> {
        let all = self.who().junk(&[]);
        all.iter().map(|b| b.item).collect()
    }

    pub fn list(&self, gold: u32) -> Vec<Buy> {
        let purse = Purse::new(gold, self.who().free_slots());
        self.who().list(self.kit.stock(), &purse, &[], &[])
    }

    fn buys(&self, want: Want, gold: u32) -> Option<Buy> {
        self.list(gold).into_iter().find(|b| b.want == want)
    }

    pub fn due(&self) -> Option<Why> {
        self.who().due(self.kit.stock(), &[], &[])
    }

    /// With all the supplies it can want, and its skills.
    pub fn supplied(mut self) -> Self {
        let k = self.kit;
        self.add(k.id("II_GEN_FOO_INS_STARCANDY"), 20);
        self.add(k.id("II_GEN_REF_REF_FIFTH"), 40);
        self.add(k.id("II_GEN_POT_DRI_VITAL500"), 40);
        if self.class == Class::Ranger {
            self.add(k.id("II_WEA_SEC_ACR_ARROW"), 1000);
        }
        self.learn();
        self
    }
}

/// HP, MP and FP of a man of each class at 60, 70, 85, 100 and 120, with his second job and the points of a casual, in the set of
/// `BotIndex` 0 to 8 (below 70: the gear of the shops), and with the buffs he keeps up himself. Read from a test server on 2026-12-25.
/// (The Knight of 120 has everything as high as it goes.)
type Pools = [(i32, i32, i32); 5];
const LEVELS: [u32; 5] = [60, 70, 85, 100, 120];
const GROWN: [(Class, Pools); 9] = [
    (
        Class::Blade,
        [
            (1772, 175, 334),
            (2883, 192, 378),
            (4291, 215, 441),
            (7462, 233, 499),
            (9708, 257, 556),
        ],
    ),
    (
        Class::Knight,
        [
            (3428, 175, 669),
            (6912, 192, 845),
            (10018, 210, 998),
            (16195, 228, 1138),
            (57685, 263, 2238),
        ],
    ),
    (
        Class::Ranger,
        [
            (1772, 169, 235),
            (2977, 197, 281),
            (4463, 203, 333),
            (6928, 218, 359),
            (9708, 261, 417),
        ],
    ),
    (
        Class::Jester,
        [
            (1772, 149, 295),
            (3152, 182, 353),
            (4291, 183, 388),
            (5863, 198, 439),
            (11752, 223, 491),
        ],
    ),
    (
        Class::Psykeeper,
        [
            (1691, 2244, 157),
            (3143, 2986, 184),
            (4304, 4017, 208),
            (7417, 5352, 236),
            (12713, 5668, 278),
        ],
    ),
    (
        Class::Elementor,
        [
            (2237, 1830, 221),
            (4082, 2518, 263),
            (5748, 3627, 300),
            (9149, 4006, 346),
            (15878, 5786, 409),
        ],
    ),
    (
        Class::Billposter,
        [
            (2639, 331, 387),
            (4456, 396, 460),
            (6222, 408, 515),
            (10336, 474, 620),
            (19350, 541, 731),
        ],
    ),
    (
        Class::Ringmaster,
        [
            (2711, 2003, 249),
            (4688, 2655, 285),
            (7001, 4144, 348),
            (11598, 4205, 385),
            (18623, 6104, 437),
        ],
    ),
    (
        Class::FullAssist,
        [
            (1848, 2570, 151),
            (3254, 3319, 170),
            (4113, 5000, 174),
            (7879, 5209, 236),
            (11742, 7543, 255),
        ],
    ),
];

/// A bot of `class` with its second job at `level`, in its whole set from 70 on, and nothing else.
fn second(kit: &Kit, class: Class, level: u32) -> Bot<'_> {
    let mut bot = kit.bot(class, level, 59);
    bot.me.job = classes::second_job(class);
    let set = set(kit, &bot);
    if !set.is_empty() {
        bot.me.bag.clear();
    }
    for p in set {
        let id = bot.add(p.item, p.count);
        bot.me.bag.last_mut().unwrap().finish = p.finish;
        if p.part.is_some() {
            bot.wear(id);
        }
    }
    bot
}

/// The set that a bot is to have.
fn set(kit: &Kit, bot: &Bot<'_>) -> Vec<Piece> {
    let (index, level) = (bot.index, bot.me.level);
    set_of(&kit.data, index, bot.class, 0, level, &Finery::default())
}

fn add(me: &mut Me, item: u32, count: u32) -> u32 {
    let storage_id = me.bag.iter().map(|b| b.storage_id).max().unwrap_or(0) + 1;
    me.bag.push(BagItem {
        storage_id,
        item,
        count,
        worn: false,
        part: None,
        finish: Default::default(),
    });
    storage_id
}

fn wear(data: &GameData, me: &mut Me, storage_id: u32) {
    let new = me.bag.iter().find(|b| b.storage_id == storage_id).unwrap();
    let part = goes_to(data, me, new.item).unwrap();
    for b in &mut me.bag {
        if b.part == Some(part) {
            (b.worn, b.part) = (false, None);
        }
        if b.storage_id == storage_id {
            (b.worn, b.part) = (true, Some(part));
        }
    }
}

// ---- the shops ----

#[test]
fn the_shopkeepers_who_take_penya_and_where_they_stand() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let list = kit.shops.list();
    let at = |key: &str| list.iter().find(|k| k.key.eq_ignore_ascii_case(key));
    // Flaris: the general store and the weapon shop
    let (lui, boboko) = (at("MaFl_Lui").unwrap(), at("MaFl_Boboku").unwrap());
    assert!(
        lui.sells(kit.id("II_WEA_SEC_ACR_ARROW")) && !boboko.sells(kit.id("II_WEA_SEC_ACR_ARROW"))
    );
    let sword = kit
        .data
        .items
        .values()
        .find(|p| boboko.sells(p.id) && p.item_kind3 == IK3_SWD);
    assert!(sword.is_some() && !lui.sells(sword.unwrap().id));
    // whoever is in the list serves everybody, at any time, and a customer has a place beside each
    for k in list {
        let def = kit.data.npc(&k.key).unwrap();
        assert_eq!(def.vendor.vendor_type, 0, "{} takes Red Chips", k.key);
        assert!(!k.stock.is_empty() && !k.spots.is_empty(), "{}", k.key);
        for s in &k.spots {
            assert!(s.distance(k.place).unwrap() < 5.0, "{}: {s:?}", k.key);
        }
        // no two customers on one spot
        let spots: BTreeSet<_> = k.spots.iter().map(|s| format!("{s:?}")).collect();
        assert_eq!(spots.len(), k.spots.len(), "{}", k.key);
    }
    let most = list.iter().map(|k| k.spots.len()).max();
    assert!(most > Some(8), "one row of customers: {most:?}");
    // the nearest first, and only in one's own world
    let near = kit.shops.near(lui.place);
    assert_eq!(list[near[0].0].key, lui.key);
    assert!(near.is_sorted_by(|a, b| a.1 <= b.1));
    assert!(
        near.iter()
            .all(|(i, _)| list[*i].place.world == lui.place.world)
    );
    assert!(near.len() < list.len(), "no shop in another world");
    let nowhere = Place {
        world: WorldId(9999),
        ..FIELD
    };
    assert!(kit.shops.near(nowhere).is_empty() && kit.shops.stock(nowhere).is_empty());
}

/// A damaged file is told apart from a world without people, so that the log can name it.
#[test]
fn a_damaged_file_of_townspeople_is_an_error() {
    let Some(server) = start() else { return };
    let read = |bytes: &[u8]| flyff_server::ours::bots::townspeople(bytes, WorldId(1));
    let vfs = Arc::clone(&server.handle().assets().unwrap().vfs);
    let good = vfs.read("World/WdMadrigal/WdMadrigal.dyo").unwrap();
    assert!(read(&good).unwrap().len() > 100);
    let garbage: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251 + 3) as u8).collect();
    for bad in [&garbage[..], &[], &good[..good.len() / 2]] {
        assert!(read(bad).is_err(), "{} bytes", bad.len());
    }
}

// ---- when, and what ----

#[test]
fn a_trip_is_due_when_something_runs_out() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let ranger = || {
        let mut bot = kit.bot(Class::Ranger, 45, 45).supplied();
        bot.me.gold = 20_000;
        bot
    };
    assert_eq!(ranger().due(), None);
    // each supply at its limit, and one below it
    let supplies = [
        (Want::Heals, "II_GEN_FOO_INS_STARCANDY", HEALS.low),
        (Want::Arrows, "II_WEA_SEC_ACR_ARROW", ARROWS.low),
        (Want::Drinks(DST_MP), "II_GEN_REF_REF_FIFTH", DRINKS.low),
        (Want::Drinks(DST_FP), "II_GEN_POT_DRI_VITAL500", DRINKS.low),
    ];
    for (want, item, low) in supplies {
        let item = kit.id(item);
        let mut bot = ranger();
        bot.take(item);
        bot.add(item, low);
        assert_eq!(bot.who().count(want), low);
        assert_eq!(bot.due(), None, "{want:?}: {low} are enough");
        bot.take(item);
        bot.add(item, low - 1);
        assert_eq!(bot.due(), Some(Why::Low(want)));
        // without the penya for enough of it there is no use in going
        bot.me.gold = 0;
        assert_eq!(bot.due(), None, "{want:?} without penya");
        // nor for what it could not buy a moment ago
        bot.me.gold = 20_000;
        let all: Vec<u32> = kit.stock().to_vec();
        assert_eq!(bot.who().due(kit.stock(), &[], &all), None);
    }
    // penya for one meal only: it would be back at once
    let mut bot = ranger();
    bot.take(kit.id("II_GEN_FOO_INS_STARCANDY"));
    bot.me.gold = 300;
    assert_eq!(bot.buys(Want::Heals, 300).unwrap().count, 1);
    assert_eq!(bot.due(), None);
    // sweets are no heal for somebody with 1,000 HP
    let mut bot = ranger();
    bot.take(kit.id("II_GEN_FOO_INS_STARCANDY"));
    bot.add(kit.id("II_GEN_FOO_INS_LOLLIPOP"), 50);
    assert_eq!(bot.due(), Some(Why::Low(Want::Heals)));
    // a Blade spends no MP and needs no drinks for it, and a Vagrant none at all
    let mut bot = kit.bot(Class::Blade, 45, 45).supplied();
    bot.me.gold = 20_000;
    bot.take(kit.id("II_GEN_REF_REF_FIFTH"));
    assert_eq!(bot.due(), None);
    bot.take(kit.id("II_GEN_POT_DRI_VITAL500"));
    assert_eq!(bot.due(), Some(Why::Low(Want::Drinks(DST_FP))));
    let mut bot = kit.bot(Class::Ranger, 14, 14).supplied();
    bot.me.bag.retain(|b| b.worn);
    bot.add(kit.id("II_GEN_FOO_INS_STARCANDY"), 20);
    assert_eq!(bot.me.job, JOB_VAGRANT);
    assert_eq!(bot.due(), None);

    // the bag: fewer than 5 free slots, and something to sell
    let loot = kit.id("II_WEA_SWO_WOODEN");
    let mut bot = ranger();
    while bot.who().free_slots() > 5 {
        bot.add(loot, 1);
    }
    assert_eq!(bot.due(), None);
    bot.add(loot, 1);
    assert_eq!(bot.due(), Some(Why::Bag));
    let kept = kit.id("II_GEN_REF_REF_FIFTH");
    for b in bot.me.bag.iter_mut().filter(|b| b.item == loot) {
        b.item = kept;
    }
    assert_eq!(bot.due(), None, "it has nothing to sell");

    // gear: only what it can pay with two thirds
    let mut bot = kit.bot(Class::Ranger, 33, 32).supplied();
    let armour = kit.stock().iter().filter_map(|i| kit.data.item(*i));
    let better = armour.filter(|p| {
        let slot = bot.who().wears(p);
        slot.is_some_and(|s| bot.who().better(s, &[p.id], |_| true).is_some())
    });
    let least = better.filter_map(price).min().unwrap();
    bot.me.gold = least * 3 / 2 - 3;
    assert_eq!(bot.due(), None);
    bot.me.gold = least * 3 / 2 + 3;
    assert!(matches!(bot.due(), Some(Why::Gear(_))));
    bot.outdate_weapon();
    bot.me.gold = 1_000_000;
    assert_eq!(bot.due(), Some(Why::Gear(Slot::Weapon)));
    // no shop in this world
    assert_eq!(bot.who().due(&[], &[], &[]), None);
}

/// Who drinks for what is decided in `brain/skills.rs`. A bot has drinks for its buffs, for its heals, and a mage for its spells.
#[test]
fn it_has_drinks_only_for_what_it_drinks_for() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let buys = |class, level| {
        let mut bot = kit.bot(class, level, level);
        bot.learn();
        [DST_MP, DST_FP].map(|dst| bot.buys(Want::Drinks(dst), 1_000_000).is_some())
    };
    let (mp, fp) = ([true, false], [false, true]);
    for (class, from, what) in [
        // for buffs. A Blade's come later than the others'
        (Class::Blade, 30, fp),
        (Class::Knight, 15, fp),
        (Class::Jester, 20, fp),
        (Class::Ranger, 20, mp),
        // for spells
        (Class::Psykeeper, 15, mp),
        (Class::Elementor, 15, mp),
        // for heals and buffs, and not for a Billposter's knuckle skills
        (Class::Billposter, 15, mp),
        (Class::Ringmaster, 15, mp),
        (Class::FullAssist, 15, mp),
    ] {
        assert_eq!(buys(class, 14), [false; 2], "{class:?}, a Vagrant");
        assert_eq!(buys(class, 30), what, "{class:?}");
        assert_eq!(buys(class, from), what, "{class:?} at {from}");
    }
    // until then they only hit, and nobody but a mage drinks for that
    for (class, level) in [(Class::Blade, 20), (Class::Jester, 15), (Class::Ranger, 15)] {
        assert_eq!(buys(class, level), [false; 2], "{class:?} at {level}");
    }
    // one of an archer's later buffs costs FP
    assert_eq!(buys(Class::Ranger, 45), [true; 2]);
}

#[test]
fn it_sells_junk_and_keeps_what_it_needs() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let data = &kit.data;
    let of = |test: &dyn Fn(&flyff_data::props::item::ItemProp) -> bool| {
        let mut all: Vec<_> = data.items.values().filter(|p| test(p)).collect();
        all.sort_by_key(|p| p.id);
        all.first().unwrap().id
    };
    use flyff_common::defs::itemkind as ik;
    let priced = |p: &flyff_data::props::item::ItemProp| price(p).is_some();
    // a weapon of kind `kind` in the shops for `level`
    let weapon = |kind: u32, level: u32| {
        let all = kit.stock().iter().filter_map(|i| data.item(*i));
        let mut all = all.filter(|p| p.item_kind3 == kind && p.limit_level1 == level);
        all.next().unwrap().id
    };
    let mut bot = kit.bot(Class::Billposter, 30, 30).supplied();
    assert!(bot.junk().is_empty(), "of its start and its supplies");
    let keeps = [
        // quest items, Blinkwings, what was paid for, no price
        of(&|p| p.item_kind3 == ik::IK3_QUEST),
        of(&|p| p.item_kind3 == IK3_TOWNBLINKWING && priced(p) && p.charged <= 0),
        of(&|p| p.item_kind3 == ik::IK3_BLINKWING && priced(p)),
        of(&|p| p.charged > 0 && priced(p)),
        // a drink and a pill for later
        kit.id("II_GEN_REF_REF_FIRST"),
        kit.id("II_GEN_FOO_PIL_RED"),
        // better knuckles for level 40
        weapon(IK3_KNUCKLEHAMMER, 40),
    ];
    let sells = [
        // of other classes, and outgrown
        weapon(IK3_BOW, 27),
        weapon(IK3_SWD, 13),
        weapon(IK3_KNUCKLEHAMMER, 15),
        weapon(IK3_CHEERSTICK, 15),
        // it does not shoot, and sweets are no food for it
        kit.id("II_WEA_SEC_ACR_ARROW"),
        kit.id("II_GEN_FOO_INS_LOLLIPOP"),
        // plain loot
        of(&|p| p.item_kind3 == ik::IK3_GEM && priced(p) && p.charged <= 0),
    ];
    for item in keeps.into_iter().chain(sells) {
        bot.add(item, 1);
    }
    let name = |i: &u32| data.item(*i).unwrap().name.clone();
    let names = |all: &[u32]| all.iter().map(name).collect::<BTreeSet<_>>();
    assert_eq!(names(&bot.junk()), names(&sells));
    // a second one of the knuckles for later goes, and so does what a better one makes needless
    bot.add(weapon(IK3_KNUCKLEHAMMER, 40), 1);
    assert_eq!(bot.junk().len(), sells.len() + 1);
    // with the stick in hand its knuckles are in the bag, and stay
    let mut bot = kit.bot(Class::Billposter, 30, 30);
    let stick = bot.who().has(Slot::Spare).unwrap().0.storage_id;
    bot.wear(stick);
    assert!(bot.junk().is_empty());
    // an archer keeps its arrows
    let mut bot = kit.bot(Class::Ranger, 30, 30);
    bot.add(kit.id("II_WEA_SEC_ACR_ARROW"), 500);
    assert!(bot.junk().is_empty());
    // a Vagrant keeps the best weapon of the job it will have
    let mut bot = kit.bot(Class::Ranger, 14, 14);
    bot.add(weapon(IK3_BOW, 15), 1);
    bot.add(weapon(IK3_KNUCKLEHAMMER, 15), 1);
    assert_eq!(bot.junk(), [weapon(IK3_KNUCKLEHAMMER, 15)]);
    // what a shop did not take is no reason to go again
    assert_eq!(bot.who().junk(&bot.junk()), []);
}

#[test]
fn it_buys_within_its_means() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let cost = |b: Buy| price(kit.data.item(b.item).unwrap()).unwrap() * b.count;
    let gives = |b: Buy| heals(kit.data.item(b.item).unwrap());
    let empty = |class, level, hp| {
        let mut bot = kit.bot(class, level, level).supplied();
        bot.me.bag.retain(|b| b.worn);
        bot.me.hp.max = hp;
        bot
    };
    // heals: of a quarter of the HP, the most HP for the penya, for a third of it
    let bot = empty(Class::Blade, 40, 1200);
    let all = kit.stock().iter().filter_map(|i| kit.data.item(*i));
    let ratio =
        |p: &flyff_data::props::item::ItemProp| f64::from(heals(p)) / f64::from(price(p).unwrap());
    let best = all
        .filter(|p| heals(p) >= 300)
        .map(ratio)
        .fold(0.0, f64::max);
    let b = bot.buys(Want::Heals, 1_000_000).unwrap();
    assert!((ratio(kit.data.item(b.item).unwrap()) - best).abs() < 1e-9);
    assert_eq!((b.count, gives(b) >= 300), (HEALS.upto, true));
    let b = bot.buys(Want::Heals, 3000).unwrap();
    assert!(b.count < HEALS.upto && cost(b) <= 1000 && cost(b) + 300 > 1000);
    // a third of its penya pays no three of the best: rather enough of something smaller
    let bot = empty(Class::Knight, 59, 3900);
    let (poor, rich) = (
        bot.buys(Want::Heals, 2400).unwrap(),
        bot.buys(Want::Heals, 1_000_000).unwrap(),
    );
    assert!(
        gives(rich) == BEST_FOOD && gives(poor) < BEST_FOOD,
        "{poor:?} {rich:?}"
    );
    assert!(poor.count >= HEALS.low && cost(poor) <= 800);
    assert_eq!(rich.count, HEALS.upto);
    // it fills up, and does not go for the last few
    let mut bot = empty(Class::Blade, 40, 1200);
    bot.add(b.item, 15);
    let more = bot.buys(Want::Heals, 1_000_000).unwrap();
    assert_eq!((more.count, more.go), (5, false));

    // drinks for a sixth each, arrows, Blinkwings only when few are left
    let mut bot = empty(Class::Ranger, 45, 1200);
    for (want, upto) in [
        (Want::Drinks(DST_MP), DRINKS.upto),
        (Want::Drinks(DST_FP), DRINKS.upto),
        (Want::Wings, WINGS.upto),
        (Want::Arrows, ARROWS.upto - 1000),
    ] {
        let b = bot.buys(want, 1_000_000);
        assert_eq!(b.map_or(0, |b| b.count), upto, "{want:?}");
    }
    let b = bot.buys(Want::Drinks(DST_MP), 6000).unwrap();
    assert!(b.count < DRINKS.upto && cost(b) <= 1000);
    let wing = bot.buys(Want::Wings, 1_000_000).unwrap().item;
    bot.add(wing, WINGS.low);
    assert_eq!(bot.buys(Want::Wings, 1_000_000), None);
    bot.take(kit.id("II_WEA_SEC_ACR_ARROW"));
    assert_eq!(
        bot.buys(Want::Arrows, 1_000_000).unwrap().count,
        ARROWS.upto
    );

    // gear, weapon first, for two thirds in all; the next best weapon if the best is too dear
    let mut bot = kit.bot(Class::Blade, 33, 32).supplied();
    bot.outdate_weapon();
    let gear = |gold| {
        let mut all = bot.list(gold);
        all.retain(|b| matches!(b.want, Want::Gear(_)));
        all
    };
    let rich = gear(10_000_000);
    let slots: Vec<Want> = rich.iter().map(|b| b.want).collect();
    let order = [
        Slot::Weapon,
        Slot::Suit,
        Slot::Helmet,
        Slot::Gauntlets,
        Slot::Boots,
    ];
    assert_eq!(slots, order.map(Want::Gear));
    let whole: u32 = rich.iter().map(|b| cost(*b)).sum();
    for gold in [whole / 3, whole, whole * 3 / 2 - 5] {
        let some = gear(gold);
        assert!(some.len() < rich.len(), "{gold}");
        assert!(some.iter().map(|b| cost(*b)).sum::<u32>() <= gold / 3 * 2 + 2);
    }
    assert_eq!(gear(whole * 3 / 2 + 5), rich);

    // what runs out comes before gear, the rest after it
    let mut bot = kit.bot(Class::Blade, 33, 32).supplied();
    bot.outdate_weapon();
    let candy = kit.id("II_GEN_FOO_INS_STARCANDY");
    let place = |bot: &Bot<'_>| {
        let all = bot.list(10_000_000);
        let heals = all.iter().position(|b| b.want == Want::Heals).unwrap();
        (
            heals,
            all.iter()
                .position(|b| b.want == Want::Gear(Slot::Weapon))
                .unwrap(),
        )
    };
    bot.take(candy);
    assert!(place(&bot).0 < place(&bot).1);
    bot.add(candy, 5);
    assert!(place(&bot).0 > place(&bot).1);

    // two slots stay free, whatever it wants
    let mut bot = empty(Class::Blade, 33, 1200);
    let food = bot.buys(Want::Heals, 10_000_000).unwrap().item;
    while bot.who().free_slots() > RESERVE {
        bot.add(kit.id("II_WEA_SWO_WOODEN"), 1);
    }
    assert_eq!(bot.list(10_000_000), []);
    // but a stack that is there already can grow
    bot.me.bag.pop();
    bot.add(food, 1);
    let b = bot.list(10_000_000);
    let b: Vec<_> = b.iter().map(|b| (b.item, b.count)).collect();
    assert_eq!(b, [(food, HEALS.upto - 1)]);
}

// ---- from level 60 on ----

const POSTER: [(Class, &str, &str); 3] = [
    (
        Class::Ringmaster,
        "II_WEA_SEC_RIN_CHARM",
        "SI_RIN_SUP_SPIRITUREFORTUNE",
    ),
    (
        Class::FullAssist,
        "II_WEA_SEC_RIN_CHARM",
        "SI_RIN_SUP_SPIRITUREFORTUNE",
    ),
    (
        Class::Billposter,
        "II_WEA_SEC_BIL_CHARM",
        "SI_BIL_PST_ASMODEUS",
    ),
];

/// What the shopkeepers who stand in Madrigal have for the high levels. (KePe_Rocbin, KePe_Shun and KePe_Ciel stand nowhere.)
#[test]
fn how_far_the_shops_of_madrigal_go() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let all = || kit.stock().iter().filter_map(|i| kit.data.item(*i));
    let top = |kind: u32, shield: bool| {
        let same = all().filter(|p| p.item_kind1 == kind && p.limit_level1 != NULL_ID);
        let same = same.filter(|p| (p.item_kind3 == IK3_SHIELD) == shield);
        same.map(|p| p.limit_level1).max()
    };
    assert_eq!(top(IK1_WEAPON, false), Some(85));
    assert_eq!(top(IK1_ARMOR, false), Some(83));
    assert_eq!(top(IK1_ARMOR, true), Some(58));
    let food = all().filter(|p| !is_pill(p)).map(heals).max();
    let drink = |dst| all().map(|p| skills::gives(p, dst)).max();
    assert_eq!(
        (food, drink(DST_MP), drink(DST_FP)),
        (Some(BEST_FOOD), Some(BEST_MP), Some(BEST_FP))
    );
    let pills: BTreeSet<i32> = all().filter(|p| is_pill(p)).map(heals).collect();
    assert_eq!(pills, [1200, 2000, 4000, 8000].into());
    for (_, poster, _) in POSTER {
        assert!(kit.stock().contains(&kit.id(poster)), "{poster}");
    }
}

#[test]
fn posters_are_bought_by_who_casts_with_them_and_never_sold() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for (class, poster, skill) in POSTER {
        let (poster, skill) = (kit.id(poster), kit.id(skill));
        let other = POSTER.map(|(_, p, _)| kit.id(p));
        let other = other.into_iter().find(|p| *p != poster).unwrap();
        let mut bot = second(&kit, class, 90).supplied();
        bot.me.gold = 1_000_000;
        // a bot of 90 has learned it, by the plan of its class
        let level = |bot: &Bot<'_>| {
            bot.me
                .skills
                .iter()
                .find(|s| s.skill == skill)
                .unwrap()
                .level
        };
        assert!(level(&bot) > 0, "{class:?}");
        let b = bot.buys(Want::Posters, 1_000_000).unwrap();
        assert_eq!((b.item, b.count, b.go), (poster, POSTERS.upto, true));
        assert_eq!(bot.due(), Some(Why::Low(Want::Posters)), "{class:?}");
        // those of the other job are no use
        bot.add(other, 500);
        assert_eq!(bot.who().count(Want::Posters), 0);
        assert_eq!(bot.junk(), [other], "{class:?}");
        bot.take(other);
        bot.add(poster, POSTERS.low - 1);
        assert_eq!(bot.due(), Some(Why::Low(Want::Posters)), "{class:?}");
        bot.add(poster, 1);
        assert_eq!(bot.due(), None, "{class:?}");
        assert!(bot.junk().is_empty(), "{class:?}");
        // without the skill it buys none, and keeps those it has
        for s in &mut bot.me.skills {
            if kit.data.skill(s.skill).unwrap().link_kind_bullet == IK2_CHARM {
                s.level = 0;
            }
        }
        assert_eq!(bot.buys(Want::Posters, 1_000_000), None, "{class:?}");
        assert!(bot.junk().is_empty(), "{class:?}");
    }
    // nobody else, nor before the second job
    for class in Class::ALL {
        let mut young = kit.bot(class, 59, 59);
        young.me.job = classes::first_job(class);
        let mut all = vec![young];
        if !POSTER.iter().any(|(c, ..)| *c == class) {
            all.push(second(&kit, class, 90));
        }
        for mut bot in all {
            bot.learn();
            assert_eq!(bot.buys(Want::Posters, 1_000_000), None, "{class:?}");
        }
    }
}

/// Above 60 the pools grow and the food of the shops does not: more of it, for as much of the whole as before (five times all HP, ten times
/// all MP or FP).
#[test]
fn a_grown_bot_has_food_and_drinks_for_its_size() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    // what the server gives for it at 40 % of the pool, where a bot begins to eat and drink
    let real = |item: u32, dst: u32, max: i32, share: f32| {
        let p = kit.data.item(item).unwrap();
        let gives = if dst == DST_HP {
            heals(p)
        } else {
            skills::gives(p, dst)
        };
        let now = (max as f32 * share) as i32;
        let least = p.ability_min.cast_signed();
        potion_restore(dst, now, gives, max, least, false).0 - now
    };
    for (class, pools) in GROWN {
        for (level, (hp, mp, fp)) in LEVELS.into_iter().zip(pools) {
            let who = format!("{class:?} of {level}");
            let mut bot = second(&kit, class, level);
            bot.learn();
            let full = |max| Gauge { now: max, max };
            (bot.me.hp, bot.me.mp, bot.me.fp) = (full(hp), full(mp), full(fp));
            bot.me.gold = penya(level);
            for (want, dst, max, best, times) in [
                (Want::Heals, DST_HP, hp, BEST_FOOD, 5),
                (Want::Drinks(DST_MP), DST_MP, mp, BEST_MP, 10),
                (Want::Drinks(DST_FP), DST_FP, fp, BEST_FP, 10),
            ] {
                let Some(b) = bot.buys(want, penya(level)) else {
                    assert_ne!(want, Want::Heals, "{who} has no food");
                    continue;
                };
                let p = kit.data.item(b.item).unwrap();
                assert!(!is_pill(p), "{who} buys pills");
                let gives = if dst == DST_HP {
                    heals(p)
                } else {
                    skills::gives(p, dst)
                };
                let n = b.count.cast_signed();
                assert!(
                    gives * n >= times * max,
                    "{who}: {n} times {gives} for {max}"
                );
                // a quarter, or the best there is
                assert!(gives >= max / 4 || gives == best, "{who}: {gives} of {max}");
                // Food always gives all it promises, even to the biggest. A drink gives a mage only a third of that until its MP
                // are lower: then nothing else in the shops would give more either
                let got = real(b.item, dst, max, 0.4);
                if want == Want::Heals && max < 50_000 {
                    assert_eq!(got, gives, "{who}");
                } else {
                    let all = kit.stock().iter();
                    let good = |i: &&u32| {
                        let p = kit.data.item(**i).unwrap();
                        !is_pill(p) && (skills::gives(p, dst) > 0)
                    };
                    let most = all.filter(good).map(|i| real(*i, dst, max, 0.4)).max();
                    let least = most.unwrap_or(0).min(max / 4);
                    assert!(got >= least, "{who}: {got}, {most:?}");
                }
                bot.add(b.item, b.count);
            }
            // then it has enough: no trip for food or drinks
            let due = bot.due();
            assert!(
                !matches!(due, Some(Why::Low(Want::Heals | Want::Drinks(_)))),
                "{who}: {due:?}"
            );
            let food = |b: &u32| heals(kit.data.item(*b).unwrap()) > 0;
            assert!(!bot.junk().iter().any(food), "{who} sells its food");
        }
    }
    // the trap is there: a mage of 60 that drinks at 40 % gets 37 MP out of 125
    let fifth = kit.id("II_GEN_REF_REF_FIFTH");
    assert_eq!(real(fifth, DST_MP, 2244, 0.4), 37);
    assert_eq!(real(fifth, DST_MP, 2244, 0.3), 125);
    // one below 60 buys as many as ever, however big it is
    let mut bot = kit.bot(Class::Knight, 59, 59);
    bot.me.hp.max = 8000;
    assert_eq!(bot.buys(Want::Heals, 1_000_000).unwrap().count, HEALS.upto);
}

#[test]
fn pills_are_no_food_and_suit_the_hp() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let gold = kit.id("II_GEN_FOO_PIL_GOLD");
    for (hp, pill) in [
        (2883, "II_GEN_FOO_PIL_YELLOW"),
        (3600, "II_GEN_FOO_PIL_YELLOW"),
        (4291, "II_GEN_FOO_PIL_BLUE"),
        (7001, "II_GEN_FOO_PIL_RED"),
        (16195, "II_GEN_FOO_PIL_GOLD"),
        (57685, "II_GEN_FOO_PIL_GOLD"),
    ] {
        let mut bot = second(&kit, Class::Knight, 90);
        bot.me.hp = Gauge { now: hp, max: hp };
        let pill = kit.id(pill);
        let asks = |bot: &Bot<'_>| bot.who().pills(kit.stock());
        assert_eq!(asks(&bot), Some((pill, PILLS.1)), "{hp}");
        let id = bot.add(pill, PILLS.0 - 1);
        assert_eq!(asks(&bot), Some((pill, PILLS.1 - PILLS.0 + 1)), "{hp}");
        let mut bag = bot.me.bag.iter_mut();
        bag.find(|b| b.storage_id == id).unwrap().count = PILLS.0;
        assert_eq!(asks(&bot), None, "{hp}");
        // it buys food as if it had none, and sells none of them
        assert_eq!(bot.who().count(Want::Heals), 0);
        assert!(bot.buys(Want::Heals, 1_000_000).unwrap().count >= HEALS.upto);
        assert!(bot.junk().is_empty());
    }
    // without a set none are given
    for (level, job) in [
        (69, classes::second_job(Class::Knight)),
        (90, classes::first_job(Class::Knight)),
    ] {
        let mut bot = second(&kit, Class::Knight, level);
        bot.me.job = job;
        assert_eq!(bot.who().pills(kit.stock()), None, "{level}");
    }
    // one that is found below that level is kept, and is no food
    let mut bot = kit.bot(Class::Blade, 30, 30);
    bot.add(gold, 5);
    assert_eq!(bot.who().count(Want::Heals), 0);
    assert!(bot.junk().is_empty());
}

#[test]
fn its_jewels_and_all_costumes_are_no_junk() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for class in Class::ALL {
        let mut bot = second(&kit, class, 90);
        let set = set(&kit, &bot);
        let sells = |bot: &Bot<'_>| {
            let all = bot.who().sells(&set, &[]);
            all.iter().map(|b| b.storage_id).collect::<Vec<_>>()
        };
        assert!(sells(&bot).is_empty(), "{class:?}");
        // nothing is on: each piece of the set stays all the same, the second of two equal ones too
        for b in &mut bot.me.bag {
            (b.worn, b.part) = (false, None);
        }
        assert!(sells(&bot).is_empty(), "{class:?}");
        // a third one goes, and so do a jewel that is not its own and what it has outgrown
        let ring = set.iter().find(|p| p.part == Some(PARTS_RING1)).unwrap();
        assert_eq!(set.iter().filter(|p| p.item == ring.item).count(), 2);
        let third = bot.add(ring.item, 1);
        let mut jewels: Vec<_> = kit.data.items.values().collect();
        jewels.retain(|p| p.item_kind2 == IK2_JEWELRY && p.charged <= 0 && price(p).is_some());
        jewels.retain(|p| set.iter().all(|s| s.item != p.id));
        let other = bot.add(jewels.iter().map(|p| p.id).min().unwrap(), 1);
        let old = set_of(&kit.data, bot.index, class, 0, 70, &Finery::default());
        let old = old.iter().find(|p| set.iter().all(|s| s.item != p.item));
        let old = old.unwrap();
        let old_id = bot.add(old.item, 1);
        bot.me.bag.last_mut().unwrap().finish = old.finish;
        assert_eq!(sells(&bot), [third, other, old_id], "{class:?}");
    }
    // costumes, also those that nobody paid for
    let mut bot = kit.bot(Class::Blade, 30, 30);
    let mut costumes: Vec<_> = kit.data.items.values().collect();
    costumes.retain(|p| {
        matches!(p.item_kind2, IK2_CLOTH | IK2_CLOTHETC | IK2_CLOTHWIG)
            && p.charged <= 0
            && price(p).is_some()
    });
    let parts: BTreeSet<u32> = costumes.iter().map(|p| p.parts).collect();
    assert!(parts.contains(&PARTS_MASK) && parts.len() >= 5, "{parts:?}");
    for p in costumes {
        bot.add(p.id, 1);
    }
    assert!(bot.junk().is_empty());
}

// ---- a trip in a made-up town ----

/// Where a Blinkwing leads: Flaris.
const LODESTAR: Place = Place {
    world: WorldId(1),
    x: 6968.0,
    z: 3328.0,
};
const WING_TICKS: u64 = 10 * SECOND;

/// Which actions never come about.
pub type Fails = fn(&Action) -> bool;

/// A brain, what it is shown, and a body that does what it asks for.
pub struct Town<'a> {
    kit: &'a Kit,
    class: Class,
    pub brain: Hunter,
    pub view: View,
    /// What is on its way, and the tick it is done.
    jobs: Vec<(Action, u64)>,
    /// The flight of a Blinkwing: its end, and where it leads.
    flight: Option<(u64, Place)>,
    /// Ticks for a trade, and for a cast.
    pub trade: u64,
    cast: u64,
    /// What never comes about.
    pub fails: Fails,
    /// So many times the data's price is asked.
    dear: u32,
    /// All it asked for, and when.
    pub log: Vec<(u64, Action)>,
}

impl<'a> Town<'a> {
    pub fn new(kit: &'a Kit, bot: Bot<'a>, grounds: Grounds) -> Self {
        let shared = Shared::new(Arc::clone(&kit.data), kit.maps.clone(), grounds);
        // (it would dress first: `fashion.rs`)
        shared.set_finery(Finery {
            costumes: false,
            ..Finery::default()
        });
        let shared = Arc::new(shared.with_shops(kit.shops.clone()));
        let who = Identity {
            index: bot.index,
            name: String::new(),
            sex: 0,
            personality: Personality::Casual,
            class: bot.class,
        };
        let brain = Hunter::new(shared, &who, CharacterId(1));
        Self {
            kit,
            class: who.class,
            brain,
            view: View {
                tick: 100,
                me: bot.me,
                monsters: Vec::new(),
                npcs: Vec::new(),
                players: Vec::new(),
                items: Vec::new(),
                pending: Vec::new(),
                ended: Vec::new(),
            },
            jobs: Vec::new(),
            flight: None,
            trade: 3,
            cast: 2,
            fails: |_| false,
            dear: 1,
            log: Vec::new(),
        }
    }

    pub fn put(&mut self, at: Place) {
        self.view.me.place = at;
        let list = self.kit.shops.list();
        let near = self.kit.shops.near(at).into_iter();
        self.view.npcs = near
            .take_while(|(_, d)| *d < 60.0)
            .map(|(i, _)| Npc {
                id: ObjId(1000 + u32::try_from(i).unwrap()),
                key: Arc::clone(&list[i].key),
                place: list[i].place,
            })
            .collect();
    }

    /// The shopkeeper with this id, who has to be near.
    fn keeper(&self, npc: ObjId) -> &ours_bots::world::shops::Keeper {
        let k = &self.kit.shops.list()[usize::try_from(npc.0 - 1000).unwrap()];
        assert!(k.place.distance(self.view.me.place).unwrap() < 32.0);
        k
    }

    fn does(&mut self, action: Action) -> End {
        if (self.fails)(&action) {
            return End::TimedOut;
        }
        let data = &self.kit.data;
        let cost = |item: u32| price(data.item(item).unwrap()).unwrap();
        match action {
            Action::Teleport(to) => self.put(to),
            Action::Sell {
                npc,
                storage_id,
                count,
            } => {
                self.keeper(npc);
                let me = &mut self.view.me;
                let b = me.bag.iter_mut().find(|b| b.storage_id == storage_id);
                let b = b.unwrap();
                assert!(!b.worn && b.count >= count);
                b.count -= count;
                me.gold += (cost(b.item) / 4).max(1) * count;
                me.bag.retain(|b| b.count > 0);
            }
            Action::Buy { npc, item, count } => {
                assert!(self.keeper(npc).sells(item), "{item} is not sold here");
                let me = &mut self.view.me;
                let price = cost(item) * self.dear;
                let count = if self.dear > 1 {
                    // the server sells as many as the penya reaches for
                    count.min(me.gold / price)
                } else {
                    count
                };
                if count == 0 {
                    return End::TimedOut;
                }
                me.gold = me.gold.checked_sub(price * count).expect("too dear");
                match me
                    .bag
                    .iter_mut()
                    .find(|b| b.item == item && !b.worn && count > 1)
                {
                    Some(b) => b.count += count,
                    None => {
                        add(me, item, count);
                    }
                }
            }
            Action::ChangeJob { job } => self.view.me.job = job,
            Action::Give { item, count } => {
                add(&mut self.view.me, item, count);
            }
            Action::GiveFinished {
                item,
                count,
                finish,
                ..
            } => {
                let id = add(&mut self.view.me, item, count);
                let mut bag = self.view.me.bag.iter_mut();
                bag.find(|b| b.storage_id == id).unwrap().finish = finish;
            }
            Action::Equip { storage_id, .. } => wear(data, &mut self.view.me, storage_id),
            Action::TakeOff { storage_id } => {
                let mut bag = self.view.me.bag.iter_mut();
                let b = bag.find(|b| b.storage_id == storage_id).unwrap();
                (b.worn, b.part) = (false, None);
            }
            Action::UseItem { storage_id } => {
                let mut bag = self.view.me.bag.iter_mut();
                let b = bag.find(|b| b.storage_id == storage_id).unwrap();
                let p = data.item(b.item).unwrap();
                assert_eq!(p.item_kind2, IK2_BLINKWING);
                let to = if p.item_kind3 == IK3_TOWNBLINKWING {
                    LODESTAR
                } else {
                    b.count -= 1;
                    let [x, _, z, _] = p.item_atk_order;
                    Place {
                        x: x as f32,
                        z: z as f32,
                        ..LODESTAR
                    }
                };
                self.view.me.bag.retain(|b| b.count > 0);
                self.flight = Some((self.view.tick + WING_TICKS, to));
                // (the server says nothing until it is over)
                return End::TimedOut;
            }
            _ => {}
        }
        End::Done
    }

    pub fn tick(&mut self) {
        self.view.tick += 1;
        let now = self.view.tick;
        self.view.ended.clear();
        if let Some((_, to)) = self.flight.filter(|(t, _)| now >= *t) {
            self.flight = None;
            self.put(to);
        }
        let (over, open) = self.jobs.iter().partition(|(_, at)| now >= *at);
        self.jobs = open;
        let over: Vec<(Action, u64)> = over;
        for (action, _) in over {
            let end = self.does(action);
            self.view.ended.push(Ended { action, end });
        }
        self.view.pending = self.jobs.iter().map(|(a, _)| *a).collect();
        for a in self.brain.step(&self.view).as_slice() {
            if self.view.pending.contains(a) {
                continue;
            }
            let takes = match a {
                Action::Sell { .. } | Action::Buy { .. } => self.trade,
                Action::CastSkill { .. } => self.cast,
                _ => 2,
            };
            self.jobs.push((*a, now + takes));
            self.log.push((now, *a));
        }
    }

    pub fn run(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.tick();
        }
    }

    fn on_trip(&self) -> bool {
        let town = &self.brain.tally().town;
        town.trips > town.ended
    }

    /// Goes on until the bot is on a trip, or not on one any more.
    fn until(&mut self, trip: bool, ticks: u64) {
        for _ in 0..ticks {
            self.tick();
            if self.on_trip() == trip {
                return;
            }
        }
        panic!("on a trip: {} after {ticks} ticks", !trip);
    }

    pub fn teleports(&self) -> Vec<(u64, Place)> {
        let all = self.log.iter().filter_map(|(t, a)| match a {
            Action::Teleport(p) => Some((*t, *p)),
            _ => None,
        });
        all.collect()
    }

    fn who(&self) -> Who<'_> {
        Who {
            data: &self.kit.data,
            rules: &self.kit.rules,
            me: &self.view.me,
            sex: 0,
            class: self.class,
            index: BotIndex(0),
        }
    }
}

/// An archer with a full bag, no food and some penya.
fn needy(kit: &Kit) -> Bot<'_> {
    let mut bot = kit.bot(Class::Ranger, 40, 34);
    bot.learn();
    bot.take(kit.id("II_WEA_SEC_ACR_ARROW"));
    let a = bot.add(kit.id("II_WEA_SEC_ACR_ARROW"), 60);
    bot.wear(a);
    let junk = kit.id("II_WEA_SWO_WOODEN");
    while bot.who().free_slots() > 1 {
        bot.add(junk, 1);
    }
    bot.me.gold = 250_000;
    bot
}

#[test]
fn it_goes_to_town_and_comes_back_with_room_and_food() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut bot = needy(&kit);
    let wing = kit.id("II_SYS_BLI_TWO_TOWNBLINKWING");
    bot.add(wing, 1);
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.until(true, 31 * SECOND);
    let begun = t.view.tick;
    // the Blinkwing first, so that players see it leave
    assert!(matches!(t.log.last().unwrap().1, Action::UseItem { .. }));
    t.until(false, 60 * SECOND);
    let back = t.view.tick;
    let went = t.teleports();
    let keepers = &went[..went.len() - 1];
    assert!((1..=3).contains(&keepers.len()), "{went:?}");
    assert_eq!(went.last().unwrap().1, FIELD);
    // in town from the end of the flight on
    let town = back - (begun + WING_TICKS);
    assert!(
        (20 * SECOND..=LONGEST + SECOND).contains(&town),
        "{town} ticks"
    );

    let who = t.who();
    eprintln!(
        "{:?} {went:?}, {} penya left",
        t.brain.tally().town,
        who.me.gold
    );
    assert_eq!(who.junk(&[]), [], "not all is sold");
    for (want, low) in [
        (Want::Heals, HEALS.low),
        (Want::Arrows, ARROWS.low),
        (Want::Drinks(DST_MP), DRINKS.low),
    ] {
        assert!(who.count(want) >= low, "{want:?}: {}", who.count(want));
    }
    assert_eq!(who.count(Want::Drinks(DST_FP)), 0, "it has no use for them");
    assert!(who.free_slots() >= RESERVE);
    // it sold before it bought anything
    let first = |f: fn(&Action) -> bool| t.log.iter().position(|(_, a)| f(a)).unwrap();
    let last_sale = t
        .log
        .iter()
        .rposition(|(_, a)| matches!(a, Action::Sell { .. }));
    assert!(last_sale.unwrap() < first(|a| matches!(a, Action::Buy { .. })));
    // a better weapon, and it wears it soon
    t.run(10 * SECOND);
    let (b, p) = t.who().has(Slot::Weapon).unwrap();
    assert!(
        b.worn && p.limit_level1 == 40,
        "{} of {}",
        p.name,
        p.limit_level1
    );
    let town = &t.brain.tally().town;
    assert_eq!((town.trips, town.given), (1, 0));
    assert!(town.sold > 30 && town.bought >= 4 && town.equipped >= 1);

    // out of food again: not before five minutes are over
    t.view.me.bag.retain(|b| b.worn);
    t.run(back + 299 * SECOND - t.view.tick);
    assert_eq!(t.brain.tally().town.trips, 1);
    t.run(32 * SECOND);
    assert_eq!(t.brain.tally().town.trips, 2);
}

/// Nobody may be near in town, and the host logs a bot out that nobody was near for a minute: also when everything takes as long as
/// it can and nothing comes of it.
#[test]
fn it_is_never_away_for_long() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    // the body gives a trade up after 45 ticks; and if it ever did not
    let slow: [(u64, Fails); 4] = [
        (45, |_| false),
        (45, |a| {
            matches!(a, Action::Sell { .. } | Action::Buy { .. })
        }),
        (45, |a| matches!(a, Action::Buy { .. })),
        (400, |_| false),
    ];
    for (trade, fails) in slow {
        for index in 0..4 {
            let mut bot = needy(&kit);
            bot.index = BotIndex(index);
            let mut t = Town::new(&kit, bot, Grounds::default());
            (t.trade, t.fails) = (trade, fails);
            t.until(true, 31 * SECOND);
            let mut away = 0;
            while t.on_trip() {
                t.tick();
                away += u64::from(t.view.me.place != FIELD);
                assert!(away < 60 * SECOND);
            }
            eprintln!("bot {index}: away for {} s", away / SECOND);
            assert!((20 * SECOND..46 * SECOND).contains(&away), "{away} ticks");
            assert_eq!(t.view.me.place, FIELD);
        }
    }

    // Hurt after its arrival, without food: it shops all the same. And one whose buffs all run out there, again and again
    let away = |bot: Bot<'_>, hp: i32, cast: u64| {
        let mut t = Town::new(&kit, bot, Grounds::default());
        t.until(true, 31 * SECOND);
        let mut away = 0;
        while t.on_trip() {
            t.tick();
            if t.view.me.place != FIELD {
                away += 1;
                (t.view.me.hp.now, t.cast) = (hp, cast);
            }
            assert!(away < 60 * SECOND, "{}", t.brain.doing());
        }
        assert_eq!(t.view.me.place, FIELD);
        (away, t.who().count(Want::Heals))
    };
    let (time, heals) = away(needy(&kit), 150, 2);
    assert!((20 * SECOND..46 * SECOND).contains(&time), "{time} ticks");
    assert!(heals >= HEALS.low, "it came for food: {heals}");
    let mut bot = kit.bot(Class::Ringmaster, 60, 60);
    bot.learn();
    bot.me.gold = 100_000;
    let (time, _) = away(bot, 1000, 3 * SECOND);
    assert!((20 * SECOND..46 * SECOND).contains(&time), "{time} ticks");
}

#[test]
fn a_trip_that_goes_wrong_ends_too() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    // it is never put anywhere: it tries the shops, and hunts on
    let mut t = Town::new(&kit, needy(&kit), Grounds::default());
    t.fails = |a| matches!(a, Action::Teleport(_));
    t.until(true, 31 * SECOND);
    t.until(false, 30 * SECOND);
    let went = t.teleports();
    let shops: BTreeSet<_> = went.iter().map(|(_, p)| format!("{p:?}")).collect();
    assert_eq!((went.len(), shops.len()), (9, 3), "{went:?}");
    assert_eq!((t.view.me.place, t.brain.tally().town.trips), (FIELD, 1));

    // it does not get back: after three tries it walks
    let mut t = Town::new(&kit, needy(&kit), Grounds::default());
    t.fails = |a| matches!(a, Action::Teleport(p) if *p == FIELD);
    t.until(true, 31 * SECOND);
    t.until(false, 60 * SECOND);
    let home = t.teleports().iter().filter(|(_, p)| *p == FIELD).count();
    assert_eq!(home, 3);
    assert_ne!(t.view.me.place, FIELD);

    // the shop does not sell it the food after all: not again for half an hour, but the other things
    let mut t = Town::new(&kit, needy(&kit), Grounds::default());
    t.fails = |a| matches!(a, Action::Buy { count: 2..=20, .. });
    t.until(true, 31 * SECOND);
    t.until(false, 60 * SECOND);
    assert!(t.brain.tally().town.bought > 0);
    let food = |t: &Town<'_>| {
        let all = t.log.iter().filter_map(|(_, a)| match a {
            Action::Buy { item, .. } => Some(*item),
            _ => None,
        });
        all.filter(|i| heals(kit.data.item(*i).unwrap()) > 0)
            .collect::<Vec<_>>()
    };
    let tried = food(&t);
    assert_eq!(tried.len(), 1, "{tried:?}");
    t.run(400 * SECOND);
    assert_eq!(food(&t).iter().filter(|i| **i == tried[0]).count(), 1);
}

/// Prices three times as high as the data says (a tax, `rates.shop_cost`): the bot cannot pay the weapon it goes for, and nobody
/// tells it. It goes for the next best ones, one after the other, and then stays on its ground.
#[test]
fn what_is_too_dear_does_not_send_it_to_town_for_ever() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut bot = kit.bot(Class::Blade, 48, 48).supplied();
    let kind = bot.who().has(Slot::Weapon).unwrap().1.item_kind3;
    // the weakest weapon that is not so old that it would be given a new one
    let all = kit.stock().iter().filter_map(|i| kit.data.item(*i));
    let old = all.filter(|p| p.item_kind3 == kind && (38..=48).contains(&p.limit_level1));
    let old = old.min_by_key(|p| p.ability_max).unwrap().id;
    let mut bag = bot.me.bag.iter_mut();
    let hand = bag.find(|b| b.part == Some(PARTS_RWEAPON));
    hand.unwrap().item = old;
    let best = bot.who().better(Slot::Weapon, kit.stock(), |_| true);
    bot.me.gold = price(best.unwrap()).unwrap() / 2 * 3 + 5;
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.dear = 3;
    t.run(15 * 60 * SECOND);
    let trips = t.brain.tally().town.trips;
    assert!((2..=3).contains(&trips), "{trips} trips");
    t.run(14 * 60 * SECOND);
    assert_eq!(t.brain.tally().town.trips, trips);
}

#[test]
fn it_comes_back_to_its_own_ground() {
    let Some(server) = start() else { return };
    let mut kit = Kit::new(&server);
    let grounds = Grounds::build(&kit.data, &kit.maps, SpawnRates::default());
    // (its height is made up, so with a map it would find no way to the ground)
    kit.maps = Maps::default();
    for (off, home) in [(1.0, false), (500.0, true)] {
        let mut t = Town::new(&kit, needy(&kit), grounds.clone());
        // where there is a ground for it, it picks one at once
        let any = grounds.list().iter().find(|g| g.level == 40).unwrap();
        t.put(any.entry);
        // (its buffs come first)
        while t.brain.ground().is_none() {
            t.tick();
            assert!(!t.on_trip());
        }
        let entry = grounds.get(t.brain.ground().unwrap()).unwrap().entry;
        let from = Place {
            x: entry.x + off,
            ..entry
        };
        t.put(from);
        t.until(true, 31 * SECOND);
        t.until(false, 60 * SECOND);
        let to = t.teleports().last().unwrap().1;
        assert_eq!(to, if home { entry } else { from }, "{off} m away");
    }
}

/// The slots that stay free are enough for a Billposter to take its stick out, with a shield on.
#[test]
fn a_billposter_can_still_take_its_stick_out() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut bot = kit.bot(Class::Billposter, 30, 30).supplied();
    // things it keeps
    while bot.who().free_slots() > RESERVE {
        bot.add(kit.id("II_GEN_REF_REF_FIRST"), 1);
    }
    assert!(bot.list(10_000_000).is_empty(), "it would buy more");
    let stick = bot.who().has(Slot::Spare).unwrap().0.storage_id;
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.run(5 * SECOND);
    let out = |(_, a): &(u64, Action)| matches!(a, Action::Equip { storage_id, .. } if *storage_id == stick);
    assert!(t.log.iter().any(out), "{:?}", t.log);
}

/// Without room for what its job brings a Vagrant keeps waiting (`brain::jobs`). It sells first, and what both parts give
/// comes only once.
#[test]
fn a_vagrant_with_a_full_bag_sells_and_then_changes_its_job() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for class in [
        Class::Blade,
        Class::Ranger,
        Class::Psykeeper,
        Class::Billposter,
    ] {
        let mut bot = kit.bot(class, 15, 14);
        bot.me.job = JOB_VAGRANT;
        while bot.who().free_slots() > 0 {
            bot.add(kit.id("II_WEA_SWO_WOODEN"), 1);
        }
        let mut t = Town::new(&kit, bot, Grounds::default());
        t.run(120 * SECOND);
        let at = |f: fn(&Action) -> bool| {
            let all = t.log.iter().enumerate();
            all.filter(|(_, (_, a))| f(a))
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        let change = at(|a| matches!(a, Action::ChangeJob { .. }));
        let sold = at(|a| matches!(a, Action::Sell { .. }));
        assert_eq!(change.len(), 1, "{class:?}");
        assert!(sold.first() < change.first(), "{class:?}");
        assert_eq!(t.view.me.job, classes::first_job(class));
        // weapon, arrows, shield, stick: given once each, and on where they belong
        let mut given: Vec<u32> = t.log.iter().filter_map(|(_, a)| gift(a)).collect();
        let arms = jobs::arms(&kit.data, BotIndex(0), class);
        let mut want: Vec<u32> = arms.iter().map(|a| a.item).collect();
        given.sort_unstable();
        want.sort_unstable();
        assert_eq!(given, want, "{class:?}");
        for a in &arms {
            let mut bag = t.view.me.bag.iter();
            assert!(
                bag.any(|b| b.item == a.item && b.part == a.part),
                "{class:?} {a:?}"
            );
        }
    }
}

/// On a trip that it makes for its full bag it sells the loot, and neither a ring of its set that would not go on nor a mask.
#[test]
fn a_ring_that_did_not_go_on_is_not_sold_in_town() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut bot = second(&kit, Class::Ranger, 90).supplied();
    let ring = |b: &BagItem| b.part == Some(PARTS_RING2);
    let b = bot.me.bag.iter_mut().find(|b| ring(b)).unwrap();
    (b.worn, b.part) = (false, None);
    let own = b.storage_id;
    let masks = kit.data.items.values().filter(|p| p.parts == PARTS_MASK);
    let mask = masks.filter(|p| p.charged <= 0 && price(p).is_some());
    let mask = bot.add(mask.map(|p| p.id).min().unwrap(), 1);
    let loot = kit.id("II_WEA_SWO_WOODEN");
    while bot.who().free_slots() > 1 {
        bot.add(loot, 1);
    }
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.fails = |a| matches!(a, Action::Equip { .. });
    t.until(true, 120 * SECOND);
    t.until(false, 60 * SECOND);
    let bag = &t.view.me.bag;
    assert!(!bag.iter().any(|b| b.item == loot), "it sold nothing");
    for id in [own, mask] {
        assert!(bag.iter().any(|b| b.storage_id == id), "{id} is sold");
    }
}

/// A new bot of a job with posters has them from the start, with a set also pills. It puts the posters on by itself and does not
/// leave for town.
#[test]
fn a_new_bot_begins_with_posters_and_pills() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for (class, poster, _) in POSTER {
        let (_, pools) = GROWN.into_iter().find(|(c, _)| *c == class).unwrap();
        for (level, (hp, mp, fp)) in LEVELS.into_iter().zip(pools) {
            // (Spirit Fortune comes at 65)
            let level = level.max(66);
            let mut bot = second(&kit, class, level);
            let full = |max| Gauge { now: max, max };
            (bot.me.hp, bot.me.mp, bot.me.fp) = (full(hp), full(mp), full(fp));
            bot.me.gold = penya(level);
            bot.unlearned();
            let who = Identity {
                index: bot.index,
                name: String::new(),
                sex: 0,
                personality: Personality::Casual,
                class,
            };
            let shared = Shared::new(Arc::clone(&kit.data), Maps::default(), Grounds::default());
            let shared = shared.with_shops(kit.shops.clone());
            let given = first(&shared, &bot.me, &who);
            let poster = kit.id(poster);
            assert!(given.contains(&(poster, POSTERS.upto)), "{class:?} {level}");
            let pill = |(i, _): &&(u32, u32)| is_pill(kit.data.item(*i).unwrap());
            let pills: Vec<u32> = given.iter().filter(pill).map(|(_, n)| *n).collect();
            let some: &[u32] = if level >= 70 { &[PILLS.1] } else { &[] };
            assert_eq!(pills, some, "{class:?} {level}");
            for (item, count) in given {
                bot.add(item, count);
            }
            bot.learn();
            assert_eq!(first(&shared, &bot.me, &who), [], "a second time");
            let mut t = Town::new(&kit, bot, Grounds::default());
            t.run(65 * SECOND);
            assert_eq!(t.brain.tally().town.trips, 0, "{class:?} {level}");
            let mut bag = t.view.me.bag.iter();
            let on = bag.find(|b| b.part == Some(PARTS_BULLET)).map(|b| b.item);
            assert_eq!(on, Some(poster), "{class:?} {level}");
        }
    }
}

/// The server does not let the posters on: one try in five minutes, and in between everything goes on, the stick for the buffs too.
#[test]
fn posters_that_do_not_go_on_are_no_loop() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut bot = second(&kit, Class::Billposter, 90).supplied();
    let posters = bot.add(kit.id("II_WEA_SEC_BIL_CHARM"), 100);
    let stick = bot.who().has(Slot::Spare).unwrap().0.storage_id;
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.fails = |a| {
        matches!(
            a,
            Action::Equip {
                part: PARTS_BULLET,
                ..
            }
        )
    };
    t.run(14 * 60 * SECOND);
    let tries = |id: u32| {
        let on = |(_, a): &&(u64, Action)| matches!(a, Action::Equip { storage_id, .. } if *storage_id == id);
        t.log.iter().filter(on).map(|(t, _)| *t).collect::<Vec<_>>()
    };
    let asked = tries(posters);
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert!(!tries(stick).is_empty(), "no stick for its buffs");
    // and when nothing is wrong once
    let mut bot = second(&kit, Class::Billposter, 90).supplied();
    let posters = bot.add(kit.id("II_WEA_SEC_BIL_CHARM"), 100);
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.run(14 * 60 * SECOND);
    let on = |(_, a): &&(u64, Action)| matches!(a, Action::Equip { storage_id, .. } if *storage_id == posters);
    assert_eq!(t.log.iter().filter(on).count(), 1);
}

/// Pills come some minutes after the login when there are few, and then not for long.
#[test]
fn pills_are_given_now_and_then() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let red = kit.id("II_GEN_FOO_PIL_RED");
    let town = |level| {
        let mut bot = second(&kit, Class::Knight, level);
        bot.me.hp = Gauge {
            now: 8000,
            max: 8000,
        };
        bot.add(kit.id("II_GEN_FOO_INS_STARCANDY"), 99);
        Town::new(&kit, bot, Grounds::default())
    };
    let asked = |t: &Town<'_>| {
        let all = t.log.iter().filter_map(|(at, a)| match a {
            Action::Give { item, count } if *item == red => Some((*at - 100, *count)),
            _ => None,
        });
        all.collect::<Vec<_>>()
    };
    let near = |at: u64, due: u64| (due..due + 5).contains(&at);
    let mut t = town(90);
    t.run(PILLS_FIRST - 5);
    assert_eq!(asked(&t), []);
    t.run(60 * SECOND);
    let got = asked(&t);
    assert!(
        got.len() == 1 && near(got[0].0, PILLS_FIRST) && got[0].1 == PILLS.1,
        "{got:?}"
    );
    // two are gone at once
    let held = |t: &mut Town<'_>, n| {
        let mut bag = t.view.me.bag.iter_mut();
        bag.find(|b| b.item == red).unwrap().count = n;
    };
    held(&mut t, 1);
    t.run(PILLS_AGAIN - 90 * SECOND);
    assert_eq!(asked(&t).len(), 1, "too soon");
    t.run(60 * SECOND);
    let got = asked(&t);
    assert!(
        got.len() == 2 && near(got[1].0, PILLS_FIRST + PILLS_AGAIN),
        "{got:?}"
    );
    assert_eq!(got[1].1, 2);
    // enough is enough
    t.run(PILLS_AGAIN + 60 * SECOND);
    assert_eq!(asked(&t).len(), 2);

    // they do not come: no new try for half an hour
    let mut t = town(90);
    t.fails = |a| matches!(a, Action::Give { .. });
    t.run(PILLS_FIRST + PILLS_AGAIN - 60 * SECOND);
    assert_eq!(asked(&t).len(), 1);
    // no room for them
    let mut t = town(90);
    while t.who().free_slots() > RESERVE {
        add(&mut t.view.me, kit.id("II_GEN_FOO_PIL_YELLOW"), 1);
    }
    t.run(PILLS_FIRST + 60 * SECOND);
    assert_eq!(asked(&t), []);
    let mut t = town(69);
    t.run(PILLS_FIRST + 60 * SECOND);
    assert_eq!(asked(&t), [], "without a set");
}

fn gift(a: &Action) -> Option<u32> {
    match a {
        Action::Give { item, .. } => Some(*item),
        _ => None,
    }
}

// ---- on the server ----

pub fn settle(server: &TestServer, body: &mut Body) {
    let t = Instant::now();
    while body.stage() != Stage::InWorld {
        server.step(1).unwrap();
        body.step();
        assert!(t.elapsed() < Duration::from_secs(30), "{:?}", body.stage());
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub fn line(server: &TestServer, body: &mut Body, line: &str) {
    assert!(body.run_line(line), "{line}: not taken");
    for _ in 0..10 {
        server.step(1).unwrap();
        body.step();
        if let Some(e) = body.take_line_ends().pop() {
            e.answer.unwrap_or_else(|why| panic!("{line}: {why}"));
            server.step(3).unwrap();
            body.step();
            body.act(&Actions::none());
            return;
        }
    }
    panic!("{line}: no answer");
}

/// A whole trip on the server: with a Blinkwing to town, real sales and purchases, and back to where it was.
#[test]
fn a_whole_trip_on_the_server() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let derived = server.handle().derived();
    let grounds = Grounds::build(&kit.data, &kit.maps, SpawnRates::default());
    // a field where nobody fights it: it is too strong for those there, and they leave it alone
    let far = |p| kit.shops.near(p)[0].1 > 300.0;
    let calm = |g: &&ours_bots::types::Ground| {
        g.level < 10 && !g.aggressive && g.area.world == FIELD.world && far(g.entry)
    };
    let field = grounds.list().iter().find(calm).unwrap().entry;
    let mut a = Actor::spawn(&server, "Shopper").unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let parts = Parts::of(&server, derived.bounds.clone()).with_motions(derived.motions.clone());
    let mut body = Body::join(parts, a.account, a.character);
    settle(&server, &mut body);
    // of 23, in the gear of 21 and without boots, with a full bag, one Blinkwing and no food
    let junk = kit.id("II_WEA_SWO_WOODEN");
    line(&server, &mut body, "/lv Mercenary 23");
    line(&server, &mut body, "/gg 60000");
    for g in Start::of(&kit.data, BotIndex(0), Class::Blade, 0, 21).gear {
        let p = kit.data.item(g.item).unwrap();
        let part = p.parts;
        if p.item_kind3 == IK3_BOOTS {
            continue;
        }
        line(&server, &mut body, &format!("/ci {} 1", g.item));
        let mut bag = body.view().unwrap().me.bag.iter();
        let storage_id = bag.find(|b| b.item == g.item).unwrap().storage_id;
        body.act(&Actions::one(Action::Equip { storage_id, part }));
        server.step(5).unwrap();
        body.step();
        body.act(&Actions::none());
        let mut bag = body.view().unwrap().me.bag.iter();
        assert!(bag.any(|b| b.part == Some(part) && b.item == g.item));
    }
    line(
        &server,
        &mut body,
        &format!("/ci {} 1", kit.id("II_SYS_BLI_TWO_TOWNBLINKWING")),
    );
    let free = |b: &Body| 42 - b.view().unwrap().me.bag.iter().filter(|b| !b.worn).count();
    while free(&body) > 8 {
        line(&server, &mut body, &format!("/ci {junk} 1"));
    }
    line(
        &server,
        &mut body,
        &format!("/teleport {} {} {}", field.world.0, field.x, field.z),
    );
    let who = Identity {
        index: BotIndex(0),
        name: "Shopper".to_owned(),
        sex: 0,
        personality: Personality::Casual,
        class: Class::Blade,
    };
    let shared = Shared::new(Arc::clone(&kit.data), kit.maps.clone(), Grounds::default());
    let shared = Arc::new(shared.with_shops(kit.shops.clone()));
    let mut brain = Hunter::new(shared, &who, a.character);
    let (mut flew, mut away, mut ticks, mut back) = (false, 0, 0, 0);
    // until it is back and has put everything on
    while back < 15 * SECOND {
        ticks += 1;
        assert!(
            ticks < 240 * SECOND,
            "{} {:?}",
            brain.doing(),
            brain.tally()
        );
        server.step(1).unwrap();
        assert_eq!(body.step(), Stage::InWorld);
        let view = body.view().unwrap();
        let far = view.me.place.distance(field).is_none_or(|d| d > 300.0);
        away += u64::from(far);
        back += u64::from(away > 0 && !far);
        let actions = brain.step(view);
        flew |= actions.as_slice().iter().any(|a| match a {
            Action::UseItem { storage_id } => {
                let mut bag = view.me.bag.iter();
                let b = bag.find(|b| b.storage_id == *storage_id).unwrap();
                kit.data.item(b.item).unwrap().item_kind3 == IK3_TOWNBLINKWING
            }
            _ => false,
        });
        body.act(&actions);
    }
    let me = body.view().unwrap().me.clone();
    let seen = Who {
        data: &kit.data,
        rules: &kit.rules,
        me: &me,
        sex: 0,
        class: Class::Blade,
        index: BotIndex(0),
    };
    let town = &brain.tally().town;
    eprintln!(
        "{town:?}, away for {} s, {} penya left, {} heals, {} free slots",
        away / SECOND,
        me.gold,
        seen.count(Want::Heals),
        seen.free_slots()
    );
    assert!(flew, "it has not used its Blinkwing");
    assert_eq!(town.trips, 1);
    assert!((20 * SECOND..50 * SECOND).contains(&away), "{away} ticks");
    assert!(!me.bag.iter().any(|b| b.item == junk && !b.worn));
    assert!(seen.count(Want::Heals) >= 10 && seen.free_slots() > 20);
    // the server gave what it lacked, and it wears the best it has
    assert_eq!(
        (town.given, town.equipped),
        (1, 2),
        "boots, and a new weapon"
    );
    assert!(seen.has(Slot::Weapon).unwrap().1.limit_level1 == 22);
    assert!(seen.gifts(kit.stock()).is_empty());
    assert_eq!(seen.to_wear(&[]), None);
}

/// A Billposter on the server: it puts its posters on, casts with them, and has them on still after its stick was out. A pill and a meal
/// work right after each other, and a second pill does not.
#[test]
fn posters_and_pills_on_the_server() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut a = Actor::spawn(&server, "Posterman").unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let derived = server.handle().derived();
    let parts = Parts::of(&server, derived.bounds.clone()).with_motions(derived.motions.clone());
    let mut body = Body::join(parts, a.account, a.character);
    settle(&server, &mut body);
    line(&server, &mut body, "/lv Billposter 72");
    let (candy, poster) = (
        kit.id("II_GEN_FOO_INS_STARCANDY"),
        kit.id("II_WEA_SEC_BIL_CHARM"),
    );
    line(&server, &mut body, &format!("/ci {candy} 99"));
    line(&server, &mut body, &format!("/ci {poster} 100"));
    let pill = kit.id("II_GEN_FOO_PIL_BLUE");
    line(&server, &mut body, &format!("/ci {pill} 3"));
    let who = Identity {
        index: BotIndex(0),
        name: "Posterman".to_owned(),
        sex: 0,
        personality: Personality::Casual,
        class: Class::Billposter,
    };
    let shared = Shared::new(Arc::clone(&kit.data), kit.maps.clone(), Grounds::default());
    let shared = shared
        .with_shops(kit.shops.clone())
        .with_motions(derived.motions.clone());
    let mut brain = Hunter::new(Arc::new(shared), &who, a.character);
    let asmodeus = kit.id("SI_BIL_PST_ASMODEUS");
    let held = |body: &Body, item: u32| {
        let bag = &body.view().unwrap().me.bag;
        let same = bag.iter().filter(|b| b.item == item);
        same.map(|b| b.count).sum::<u32>()
    };
    let hand = |body: &Body, part: u32| {
        let bag = &body.view().unwrap().me.bag;
        let on = bag.iter().find(|b| b.part == Some(part))?;
        Some(kit.data.item(on.item).unwrap().item_kind3)
    };
    let (mut casts, mut sticks, mut out) = (0, 0, false);
    for _ in 0..200 * SECOND {
        server.step(1).unwrap();
        assert_eq!(body.step(), Stage::InWorld);
        let view = body.view().unwrap();
        for e in &view.ended {
            if matches!(e.action, Action::CastSkill { skill, .. } if skill == asmodeus) {
                casts += u32::from(e.end == End::Done);
            }
        }
        let stick = hand(&body, PARTS_RWEAPON) == Some(IK3_CHEERSTICK);
        sticks += u32::from(stick && !out);
        out = stick;
        // (with its knuckles back in hand)
        if casts >= 2 && sticks >= 1 && hand(&body, PARTS_RWEAPON) == Some(IK3_KNUCKLEHAMMER) {
            break;
        }
        let actions = brain.step(view);
        body.act(&actions);
    }
    eprintln!("{casts} casts, the stick was out {sticks} times");
    assert!(casts >= 2 && sticks >= 1, "{casts} {sticks}");
    assert_eq!(hand(&body, PARTS_BULLET), Some(IK3_BCHARM));
    assert_eq!(hand(&body, PARTS_RWEAPON), Some(IK3_KNUCKLEHAMMER));
    // each cast took one. (No trip: it has no penya)
    assert_eq!(held(&body, poster), 100 - casts);

    // a meal, a pill and another pill, one right after the other
    body.act(&Actions::none());
    server.step(60).unwrap();
    body.step();
    let before = held(&body, candy);
    let mut ends = Vec::new();
    for item in [candy, pill, pill] {
        let mut bag = body.view().unwrap().me.bag.iter();
        let storage_id = bag.find(|b| b.item == item).unwrap().storage_id;
        let eat = Action::UseItem { storage_id };
        body.act(&Actions::one(eat));
        let end = (0..150).find_map(|_| {
            server.step(1).unwrap();
            body.step();
            let mut ended = body.view().unwrap().ended.iter();
            let end = ended.find(|e| e.action == eat).map(|e| e.end);
            body.act(&Actions::none());
            end
        });
        ends.push(end);
    }
    assert_eq!(ends[..2], [Some(End::Done); 2]);
    assert!(
        matches!(ends[2], Some(End::Refused | End::TimedOut)),
        "{ends:?}"
    );
    assert_eq!(held(&body, candy), before - 1);
    assert_eq!(held(&body, pill), 2);
}
