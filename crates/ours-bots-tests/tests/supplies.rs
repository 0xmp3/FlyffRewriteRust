//! Tests: gear, shops and supplies (#182), with VS19's data.
//!
//! What is worn, sold and bought, and when a trip is due, is asked of [`Who`] directly. The trip itself is played by a whole
//! brain in a made-up town ([`Town`]) that answers for the body: no server ticks. One test at the end runs a trip on the server.
//!
//! The numbers are decisions of the project (the issue), not of retail. Prices, levels and what a shop sells are the data's.
//!
//! Not covered: how high a tax or `rates.shop_cost` makes a price (only that one is higher), a bag of 168 slots, second jobs, a bot that is attacked on its trip.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common::start;
use flyff_common::defs::attribute::{DST_FP, DST_MP};
use flyff_common::defs::itemkind::{
    IK2_BLINKWING, IK3_AXE, IK3_BOOTS, IK3_BOW, IK3_CHEERSTICK, IK3_KNUCKLEHAMMER, IK3_SUIT,
    IK3_SWD, IK3_TOWNBLINKWING,
};
use flyff_common::defs::job::{JOB_ACROBAT, JOB_VAGRANT};
use flyff_common::defs::neuz::{PARTS_BULLET, PARTS_RWEAPON};
use flyff_common::{CharacterId, ObjId, WorldId};
use flyff_data::GameData;
use flyff_rules::data::RulesData;
use flyff_rules::jobs::{SkillSource, init_level_skill_layout, sp_init_for};
use ours_actor::Actor;
use ours_bots::body::{Body, Parts, Stage};
use ours_bots::brain::gear::{RESERVE, Slot, Who};
use ours_bots::brain::jobs;
use ours_bots::brain::rest::heals;
use ours_bots::brain::skills;
use ours_bots::brain::supplies::{ARROWS, Buy, DRINKS, HEALS, LONGEST, Purse, WINGS, Want, Why};
use ours_bots::brain::{Hunter, Shared};
use ours_bots::roster::classes;
use ours_bots::roster::levels::Start;
use ours_bots::types::{
    Action, Actions, BagItem, BotIndex, Brain, Class, End, Ended, Gauge, Identity, Me, Npc,
    Personality, Place, Skill, Stats, View,
};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
use ours_bots::world::shops::{Shops, price};
use ours_testkit::TestServer;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SECOND: u64 = 15;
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

    fn stock(&self) -> &[u32] {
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
    index: BotIndex,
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

    fn wear(&mut self, storage_id: u32) {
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

    /// It learns what a bot of its class and level has learned.
    fn learn(&mut self) {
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
        for (skill, to) in skills::plan(data, rules, None, &self.me, self.class, self.index) {
            let mut all = self.me.skills.iter_mut();
            all.find(|s| s.skill == skill).unwrap().level = to;
        }
        self.me.skill_points = 0;
    }

    fn take(&mut self, item: u32) {
        self.me.bag.retain(|b| b.item != item);
    }

    /// The names of what it sells.
    fn junk(&self) -> Vec<u32> {
        let all = self.who().junk(&[]);
        all.iter().map(|b| b.item).collect()
    }

    fn list(&self, gold: u32) -> Vec<Buy> {
        let purse = Purse::new(gold, self.who().free_slots());
        self.who().list(self.kit.stock(), &purse, &[], &[])
    }

    fn buys(&self, want: Want, gold: u32) -> Option<Buy> {
        self.list(gold).into_iter().find(|b| b.want == want)
    }

    fn due(&self) -> Option<Why> {
        self.who().due(self.kit.stock(), &[])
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

fn add(me: &mut Me, item: u32, count: u32) -> u32 {
    let storage_id = me.bag.iter().map(|b| b.storage_id).max().unwrap_or(0) + 1;
    me.bag.push(BagItem {
        storage_id,
        item,
        count,
        worn: false,
        part: None,
    });
    storage_id
}

fn wear(data: &GameData, me: &mut Me, storage_id: u32) {
    let item = |b: &BagItem| data.item(b.item).unwrap();
    let new = me.bag.iter().find(|b| b.storage_id == storage_id).unwrap();
    let part = item(new).parts;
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

// ---- gear ----

#[test]
fn it_wears_what_is_better_and_fits() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    // a Mercenary of 30 in the gear of 15, with an axe or a sword as its number says
    let mut bot = kit.bot(Class::Blade, 30, 15);
    let kind = classes::weapon(Class::Blade, bot.index);
    assert_eq!(bot.who().to_wear(&[]), None);
    let find = |kind: u32, level: u32| {
        let fits = kit.stock().iter().filter_map(|i| kit.data.item(*i));
        fits.filter(|p| p.item_kind3 == kind && p.limit_level1 == level)
            .max_by_key(|p| p.ability_max)
            .unwrap()
            .id
    };
    // not for its level, not of its kind, of another job
    let other = if kind == IK3_SWD { IK3_AXE } else { IK3_SWD };
    for (kind, level) in [(kind, 34), (other, 27), (IK3_KNUCKLEHAMMER, 27)] {
        bot.add(find(kind, level), 1);
        assert_eq!(bot.who().to_wear(&[]), None, "kind {kind} of {level}");
    }
    // not for its sex
    let suits: Vec<_> = kit
        .stock()
        .iter()
        .filter_map(|i| kit.data.item(*i))
        .filter(|p| p.item_job == bot.me.job && p.limit_level1 == 24)
        .filter(|p| bot.who().wears(p) == Some(Slot::Suit) || p.item_sex == 1)
        .collect();
    let hers = suits.iter().find(|p| p.item_sex == 1).unwrap();
    bot.add(hers.id, 1);
    assert_eq!(bot.who().to_wear(&[]), None, "a woman's");
    // of another job
    let acrobats = kit.stock().iter().filter_map(|i| kit.data.item(*i));
    let mut acrobats = acrobats.filter(|p| {
        let suit = p.item_kind3 == IK3_SUIT && p.item_sex == 0;
        suit && p.item_job == JOB_ACROBAT && p.limit_level1 == 24
    });
    bot.add(acrobats.next().unwrap().id, 1);
    assert_eq!(bot.who().to_wear(&[]), None, "an Acrobat's");
    // the better one, and after a no the next best
    let (good, best) = (find(kind, 22), find(kind, 27));
    let (a, b) = (bot.add(good, 1), bot.add(best, 1));
    let first = |bot: &Bot<'_>, refused: &[u32]| {
        let w = bot.who().to_wear(refused);
        w.map(|(b, part)| (b.storage_id, part))
    };
    assert_eq!(first(&bot, &[]), Some((b, PARTS_RWEAPON)));
    assert_eq!(first(&bot, &[best]), Some((a, PARTS_RWEAPON)));
    bot.wear(b);
    assert_eq!(first(&bot, &[]), None, "it puts the worse one on again");
    // an equally good one is no reason
    bot.add(best, 1);
    assert_eq!(first(&bot, &[]), None);

    // an archer without arrows in its quiver
    let mut bot = kit.bot(Class::Ranger, 30, 30);
    let arrows = kit.id("II_WEA_SEC_ACR_ARROW");
    bot.take(arrows);
    assert_eq!(first(&bot, &[]), None);
    let a = bot.add(arrows, 10);
    assert_eq!(first(&bot, &[]), Some((a, PARTS_BULLET)));

    // the stick is out for a buff: better knuckles wait until that is over
    let mut bot = kit.bot(Class::Billposter, 30, 15);
    let knuckles = bot.add(find(IK3_KNUCKLEHAMMER, 27), 1);
    assert_eq!(first(&bot, &[]), Some((knuckles, PARTS_RWEAPON)));
    let (stick, _) = bot.who().has(Slot::Spare).unwrap();
    let stick = stick.storage_id;
    bot.wear(stick);
    assert_eq!(first(&bot, &[]), None);
}

#[test]
fn what_is_eleven_levels_behind_or_missing_is_given() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let gifts = |bot: &Bot<'_>| {
        let all = bot.who().gifts(kit.stock());
        let p = all.iter().map(|i| kit.data.item(*i).unwrap());
        p.map(|p| (bot.who().wears(p).unwrap(), p.limit_level1))
            .collect::<Vec<_>>()
    };
    for class in Class::ALL {
        // nobody is given anything on top of its start
        for level in 1..=60 {
            let bot = kit.bot(class, level, level);
            assert_eq!(gifts(&bot), [], "{class:?} at {level}");
        }
        // nothing at all: every piece, of the best there is
        let mut bot = kit.bot(class, 40, 40);
        let start: BTreeSet<u32> = bot.me.bag.iter().map(|b| b.item).collect();
        bot.me.bag.clear();
        let given: BTreeSet<u32> = bot.who().gifts(kit.stock()).into_iter().collect();
        let arrows = kit.id("II_WEA_SEC_ACR_ARROW");
        let start = start.into_iter().filter(|i| *i != arrows).collect();
        assert_eq!(given, start, "{class:?}");
    }
    // the weapon of 15 is behind at 26, the armour of 15 too
    let slots = |level| {
        let bot = kit.bot(Class::Blade, level, 15);
        gifts(&bot).into_iter().map(|(s, _)| s).collect::<Vec<_>>()
    };
    let all = [
        Slot::Weapon,
        Slot::Suit,
        Slot::Helmet,
        Slot::Gauntlets,
        Slot::Boots,
    ];
    assert_eq!(slots(25), []);
    assert_eq!(slots(26), all);
    // however rich it is: what is behind is given, not bought
    let buys = |level, gear| {
        let mut bot = kit.bot(Class::Blade, level, gear).supplied();
        bot.me.gold = 10_000_000;
        let gear = |b: &Buy| match b.want {
            Want::Gear(slot) => Some(slot),
            _ => None,
        };
        let all: Vec<Slot> = bot.list(10_000_000).iter().filter_map(gear).collect();
        assert_eq!(bot.due(), all.first().map(|s| Why::Gear(*s)));
        all
    };
    assert_eq!(buys(26, 15), []);
    // one level less, and it is the other way round
    assert_eq!(buys(25, 15), all);
    // so it buys the suits of 43 and 53, which come 10 levels after the last one
    for level in [43, 53] {
        assert!(buys(level, level - 1).contains(&Slot::Suit), "{level}");
    }
    // any stick does for a Billposter's buffs
    let bot = kit.bot(Class::Billposter, 60, 15);
    assert!(!gifts(&bot).iter().any(|(s, _)| *s == Slot::Spare));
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
        assert_eq!(bot.who().due(kit.stock(), &all), None);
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
    assert_eq!(bot.who().due(&[], &[]), None);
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
    // a third of its penya pays no three pills: rather enough of something smaller
    let bot = empty(Class::Knight, 60, 6000);
    let (poor, rich) = (
        bot.buys(Want::Heals, 6000).unwrap(),
        bot.buys(Want::Heals, 1_000_000).unwrap(),
    );
    assert!(
        gives(rich) >= 1500 && gives(poor) < 1500,
        "{poor:?} {rich:?}"
    );
    assert!(poor.count >= HEALS.low && cost(poor) <= 2000);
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
            Action::Equip { storage_id, .. } => wear(data, &mut self.view.me, storage_id),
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

/// Gifts come one after the other and are put on; a piece the server does not put on is left alone after a while.
#[test]
fn gifts_are_put_on_and_a_no_is_remembered() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    // (with an old bow: without any, `brain::jobs` would give it its first one before)
    let mut bot = kit.bot(Class::Ranger, 40, 22).supplied();
    bot.me
        .bag
        .retain(|b| !b.worn || b.part == Some(PARTS_RWEAPON));
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.run(40 * SECOND);
    let town = t.brain.tally().town.clone();
    // bow, suit, helmet, gauntlets, boots; and the arrows from its bag
    assert_eq!((town.given, town.equipped), (5, 6));
    let worn = t.view.me.bag.iter().filter(|b| b.worn).count();
    assert_eq!(worn, 6);

    let mut bot = kit.bot(Class::Ranger, 40, 34).supplied();
    let better = bot.who().better(Slot::Weapon, kit.stock(), |_| true);
    bot.add(better.unwrap().id, 1);
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.fails = |a| matches!(a, Action::Equip { .. });
    t.run(120 * SECOND);
    let tries = t
        .log
        .iter()
        .filter(|(_, a)| matches!(a, Action::Equip { .. }));
    assert_eq!(tries.count(), 3);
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
