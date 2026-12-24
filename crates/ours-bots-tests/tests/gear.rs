//! Tests: what a bot wears and is given (#182), with VS19's data. The made-up bot and town are those of `supplies.rs`.
//!
//! And what later pieces need to know of the data: the second jobs' names, and what their skills and weapons are held with (#214).
//! What the server does when it is put on is in `body.rs`.
//!
//! And how a bot gets and wears its finished set, in a made-up world ([`Closet`]) and on the server. What is in a set: `kit.rs`.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common::start;
use crate::supplies::{Bot, Kit, SECOND, Town, line, settle};
use flyff_common::defs::attribute::{HD_DUAL, HD_ONE, HD_TWO};
use flyff_common::defs::itemkind::{
    IK3_AXE, IK3_BOOTS, IK3_GAUNTLET, IK3_HELMET, IK3_KNUCKLEHAMMER, IK3_SHIELD, IK3_SUIT, IK3_SWD,
};
use flyff_common::defs::job::{JOB_ACROBAT, JOB_VAGRANT};
use flyff_common::defs::neuz::{
    PARTS_BULLET, PARTS_LWEAPON, PARTS_NECKLACE1, PARTS_RING1, PARTS_RING2, PARTS_RWEAPON,
    PARTS_SHIELD, PARTS_UPPER_BODY,
};
use flyff_rules::consts::NULL_ID;
use flyff_rules::consts::job::JTYPE_PRO;
use flyff_rules::equip_rules::{Wearer, Worn, check_equip, displaced_parts};
use flyff_rules::item::random_option::RandomOptWord;
use ours_actor::Actor;
use ours_bots::body::act::goes_to;
use ours_bots::body::{Body, Parts, Stage};
use ours_bots::brain::gear::{Gear, RESERVE, Slot, Who, score};
use ours_bots::brain::kit::{Piece, kit as set_of};
use ours_bots::brain::supplies::{Buy, Counts, Want, Why};
use ours_bots::brain::{Hunter, Shared};
use ours_bots::roster::classes::{self, Beside};
use ours_bots::roster::levels::Start;
use ours_bots::types::{
    Action, Actions, BagItem, BotIndex, Brain, Class, End, Ended, Finery, Finish, Identity, Me,
    Personality, View,
};
use ours_bots::world::grounds::Grounds;
use std::collections::BTreeSet;
use std::sync::Arc;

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
        for level in 1..=69 {
            let mut bot = kit.bot(class, level, level);
            // the job that its start is made for
            bot.me.job = Start::of(&kit.data, bot.index, class, 0, level).job;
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

// ---- the second jobs ----

/// What `classes::second_arms` says, against the skills and weapons of the data.
#[test]
fn each_second_job_fights_with_what_its_skills_need() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    for class in Class::ALL {
        let job = classes::second_job(class);
        let info = data.jobs.info[job as usize].as_ref().unwrap();
        assert_eq!(info.name, classes::job_name(job));
        assert_eq!(info.job_base, classes::first_job(class), "{class:?}");
        let skills = data.skills.values();
        let skills: Vec<_> = skills
            .filter(|p| p.item_kind1 == JTYPE_PRO && p.item_kind2 == job)
            .collect();
        assert!(skills.len() >= 8, "{class:?}: {} skills", skills.len());
        // both sorts of Mercenaries
        for index in (0..20).map(BotIndex) {
            let arms = classes::second_arms(class, index);
            // its own weapon does for some of the skills, and no skill needs one that is held in another way
            let kinds = skills.iter().map(|p| p.link_kind);
            assert!(
                kinds.clone().any(|k| k == arms.main),
                "{class:?}: {}",
                arms.main
            );
            let held = match (arms.two_handed, arms.beside) {
                (true, Beside::Nothing) => HD_TWO,
                (false, Beside::Weapon) => HD_DUAL,
                (false, Beside::Shield) => HD_ONE,
                other => panic!("{class:?}: {other:?}"),
            };
            for p in &skills {
                assert!(p.handed == NULL_ID || p.handed == held, "{}", p.name);
            }
            // there are such weapons for it at 60, and at 120
            let handed = if arms.two_handed { HD_TWO } else { HD_ONE };
            for level in [60, 120] {
                let mut all = data.items.values().filter(|p| {
                    p.item_kind3 == arms.main && [job, info.job_base].contains(&p.item_job)
                });
                assert!(
                    all.any(|p| p.handed == handed && p.limit_level1 == level),
                    "{class:?}: none of level {level}"
                );
            }
        }
    }
}

// ---- the finished set ----

/// Somebody who only sees to its gear, and a server that gives, puts on and takes off by the real rules.
struct Closet<'a> {
    kit: &'a Kit,
    class: Class,
    index: BotIndex,
    sex: u8,
    finery: Finery,
    gear: Gear,
    view: View,
    counts: Counts,
    jobs: Vec<(Action, u64)>,
    log: Vec<Action>,
    /// What never comes about.
    fails: fn(&Action) -> bool,
    /// Whenever it has nothing to do for its gear, all its junk is sold: a trip to town at the worst moment.
    sells: bool,
    /// It is on a trip to town.
    away: bool,
    /// So many times it is not told what became of putting on a weapon, and it did not go on.
    lost: u32,
}

impl<'a> Closet<'a> {
    /// Of the second job, with nothing at all.
    fn new(kit: &'a Kit, class: Class, index: u32, sex: u8, level: u32) -> Self {
        let mut bot = kit.bot(class, level, 60);
        bot.me.job = classes::second_job(class);
        bot.me.bag.clear();
        Self::of(kit, bot.me, class, index, sex)
    }

    fn of(kit: &'a Kit, me: Me, class: Class, index: u32, sex: u8) -> Self {
        Self {
            kit,
            class,
            index: BotIndex(index),
            sex,
            finery: Finery::default(),
            gear: Gear::default(),
            view: View {
                tick: 1000,
                me,
                monsters: Vec::new(),
                npcs: Vec::new(),
                players: Vec::new(),
                items: Vec::new(),
                pending: Vec::new(),
                ended: Vec::new(),
            },
            counts: Counts::default(),
            jobs: Vec::new(),
            log: Vec::new(),
            fails: |_| false,
            sells: true,
            away: false,
            lost: 0,
        }
    }

    fn who(&self) -> Who<'_> {
        Who {
            data: &self.kit.data,
            rules: &self.kit.rules,
            me: &self.view.me,
            sex: self.sex,
            class: self.class,
            index: self.index,
        }
    }

    fn set(&self) -> Vec<Piece> {
        let level = self.view.me.level;
        set_of(
            &self.kit.data,
            self.index,
            self.class,
            self.sex,
            level,
            &self.finery,
        )
    }

    fn add(&mut self, item: u32, count: u32, finish: Finish) -> u32 {
        let bag = &mut self.view.me.bag;
        let storage_id = bag.iter().map(|b| b.storage_id).max().unwrap_or(0) + 1;
        bag.push(BagItem {
            storage_id,
            item,
            count,
            worn: false,
            part: None,
            finish,
        });
        storage_id
    }

    fn take(&mut self, item: u32) {
        self.view.me.bag.retain(|b| b.item != item);
    }

    fn on(&self, part: u32) -> Option<BagItem> {
        let mut bag = self.view.me.bag.iter();
        bag.find(|b| b.part == Some(part)).copied()
    }

    /// `false`: refused, and nothing has changed.
    fn wear(&mut self, storage_id: u32, part: u32) -> bool {
        let (data, me) = (&self.kit.data, &self.view.me);
        let b = me.bag.iter().find(|b| b.storage_id == storage_id).unwrap();
        let p = data.item(b.item).unwrap();
        let mut worn = Worn::empty();
        for b in me.bag.iter().filter(|b| b.worn) {
            worn.parts[b.part.unwrap() as usize] = data.item(b.item);
        }
        let wearer = Wearer {
            sex: u32::from(self.sex),
            job: i32::try_from(me.job).unwrap(),
            level: i32::try_from(me.level).unwrap(),
        };
        let bow = self.who().items().any(|(b, p)| {
            b.part == Some(PARTS_RWEAPON) && p.item_kind3 == flyff_common::defs::itemkind::IK3_BOW
        });
        let may = check_equip(
            &self.kit.rules,
            &wearer,
            p,
            RandomOptWord(0),
            "",
            bow,
            false,
        );
        let gone = displaced_parts(p, part, &worn);
        if may.is_err()
            || goes_to(data, me, b.item) != Some(part)
            || gone.len() > self.who().free_slots()
        {
            return false;
        }
        for b in &mut self.view.me.bag {
            if b.part.is_some_and(|p| gone.contains(&p)) {
                (b.worn, b.part) = (false, None);
            }
            if b.storage_id == storage_id {
                (b.worn, b.part) = (true, Some(part));
            }
        }
        true
    }

    fn does(&mut self, action: Action) -> End {
        if (self.fails)(&action) {
            return End::Refused;
        }
        if let Action::Equip { part, .. } = action
            && part == PARTS_RWEAPON
            && self.lost > 0
        {
            self.lost -= 1;
            return End::TimedOut;
        }
        let room = self.who().free_slots() > 0;
        let done = match action {
            Action::Give { item, count } if room => {
                self.add(item, count, Finish::default());
                true
            }
            Action::GiveFinished {
                item,
                count,
                finish,
                ..
            } if room => {
                self.add(item, count, finish);
                true
            }
            Action::Equip { storage_id, part } => self.wear(storage_id, part),
            Action::TakeOff { storage_id } if room => {
                // never before the new one is there
                let set = self.set();
                let new = |b: &&BagItem| !b.worn && set.iter().any(|p| p.is(b));
                let has_set = self.who().has_set();
                assert!(!has_set || self.view.me.bag.iter().any(|b| new(&b)));
                let mut from = None;
                for b in &mut self.view.me.bag {
                    if b.storage_id == storage_id {
                        from = b.part.take();
                        b.worn = false;
                    }
                }
                if from == Some(PARTS_RWEAPON) {
                    let mut bag = self.view.me.bag.iter_mut();
                    if let Some(b) = bag.find(|b| b.part == Some(PARTS_LWEAPON)) {
                        b.part = Some(PARTS_RWEAPON);
                    }
                }
                from.is_some()
            }
            _ => false,
        };
        if done { End::Done } else { End::Refused }
    }

    fn run(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.view.tick += 1;
            let now = self.view.tick;
            self.view.ended.clear();
            let (over, open): (Vec<_>, Vec<_>) =
                self.jobs.drain(..).partition(|(_, at)| now >= *at);
            self.jobs = open;
            for (action, _) in over {
                let end = self.does(action);
                self.view.ended.push(Ended { action, end });
            }
            self.view.pending = self.jobs.iter().map(|(a, _)| *a).collect();
            let mut gear = std::mem::take(&mut self.gear);
            let mut counts = std::mem::take(&mut self.counts);
            let mut dice = |(least, _): (u64, u64)| least;
            let (view, who, finery, away) = (&self.view, self.who(), self.finery, self.away);
            let actions = if who.has_set() {
                gear.dress(view, &who, finery, away, &mut dice, &mut counts)
            } else {
                gear.look(view, &who, &self.kit.shops, away, &mut dice, &mut counts)
            };
            (self.gear, self.counts) = (gear, counts);
            let Some(actions) = actions else {
                if self.sells && self.jobs.is_empty() {
                    let junk = self.who().junk(&[]);
                    self.view.me.bag.retain(|b| !junk.contains(b));
                }
                continue;
            };
            for a in actions.as_slice() {
                assert!(!self.view.pending.contains(a));
                self.jobs.push((*a, now + 3));
                self.log.push(*a);
            }
        }
    }

    /// What it has asked the server for since the last look.
    fn asked(&mut self) -> Vec<Action> {
        let gives = |a: &Action| matches!(a, Action::Give { .. } | Action::GiveFinished { .. });
        std::mem::take(&mut self.log)
            .into_iter()
            .filter(gives)
            .collect()
    }

    /// It wears its whole set, each piece where it belongs, and nothing else.
    fn is_dressed(&self) {
        let set = self.set();
        let name = |i| &self.kit.data.item(i).unwrap().name;
        for p in &set {
            let who = format!("{:?} of {}", self.class, self.view.me.level);
            match p.part {
                Some(part) => {
                    let on = self.on(part);
                    assert!(
                        on.is_some_and(|b| p.is(&b)),
                        "{who}: {on:?} in the place of {} {p:?}",
                        name(p.item)
                    );
                }
                None => assert!(self.view.me.bag.iter().any(|b| p.is(b) && !b.worn), "{who}"),
            }
        }
        let worn = self.view.me.bag.iter().filter(|b| b.worn).count();
        assert_eq!(worn, set.iter().filter(|p| p.part.is_some()).count());
    }
}

/// How many pieces of `new` are not in `old`.
fn differ(old: &[Piece], new: &[Piece]) -> usize {
    let mut left: Vec<_> = old.iter().map(|p| (p.item, p.finish)).collect();
    let is_new = |p: &&Piece| {
        let at = left.iter().position(|q| *q == (p.item, p.finish));
        at.map(|i| left.swap_remove(i)).is_none()
    };
    new.iter().filter(is_new).count()
}

/// Every class from level 70 to 120: what is new in its set is asked for once and put on in the place of the old, though everything that
/// is junk is sold whenever it can be. Then it asks for nothing more.
#[test]
fn a_set_is_given_once_and_follows_the_level() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for (class, index, sex) in Class::ALL
        .into_iter()
        .flat_map(|c| [(c, 0, 0), (c, 1, 1), (c, 2, 0)])
    {
        let mut c = Closet::new(&kit, class, index, sex, 70);
        let mut old = Vec::new();
        for level in [70, 71, 73, 75, 80, 88, 90, 95, 100, 105, 107, 110, 113, 120] {
            c.view.me.level = level;
            let set = c.set();
            c.run(150 * SECOND);
            c.is_dressed();
            assert_eq!(c.asked().len(), differ(&old, &set), "{class:?} at {level}");
            c.run(400 * SECOND);
            assert_eq!(c.log, [], "{class:?} at {level}");
            old = set;
        }
        // everything else is sold
        assert_eq!(c.view.me.bag.len(), old.len());
    }
}

/// The right weapon of a Blade and the second ring, which the server does not replace by itself.
#[test]
fn both_weapons_and_both_rings_are_replaced() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut c = Closet::new(&kit, Class::Blade, 0, 0, 72);
    c.run(150 * SECOND);
    c.is_dressed();
    c.log.clear();
    // the weapons change at 75, the rings at 73
    c.view.me.level = 75;
    c.run(100 * SECOND);
    c.is_dressed();
    let off = c.log.iter().filter(|a| matches!(a, Action::TakeOff { .. }));
    assert_eq!(off.count(), 2, "one weapon and one ring");
    let hands = [PARTS_RWEAPON, PARTS_LWEAPON].map(|p| c.on(p).unwrap());
    assert_eq!(hands[0].item, hands[1].item);
    let rings = [PARTS_RING1, PARTS_RING2].map(|p| c.on(p).unwrap());
    assert_eq!(rings[0].item, rings[1].item);

    // the sword that every new character holds: the server puts the first new weapon into the left hand then
    let mut c = Closet::new(&kit, Class::Blade, 0, 0, 72);
    let sword = c.add(kit.id("II_WEA_SWO_WOODEN"), 1, Finish::default());
    assert!(c.wear(sword, PARTS_RWEAPON));
    c.sells = false;
    c.run(150 * SECOND);
    c.is_dressed();

    // a shield keeps the second weapon out of the left hand
    let mut c = Closet::new(&kit, Class::Blade, 0, 0, 72);
    let shield = kit
        .data
        .items
        .values()
        .find(|p| p.item_kind3 == IK3_SHIELD && p.limit_level1 <= 60);
    let shield = c.add(shield.unwrap().id, 1, Finish::default());
    assert!(c.wear(shield, PARTS_SHIELD));
    c.sells = false;
    c.run(150 * SECOND);
    c.is_dressed();
}

#[test]
fn a_set_follows_the_settings_without_end() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let of = |upgrades, maxed| Finery {
        upgrades,
        maxed,
        ..Finery::default()
    };
    for (class, sells) in Class::ALL.into_iter().flat_map(|c| [(c, true), (c, false)]) {
        let mut c = Closet::new(&kit, class, 1, 0, 120);
        c.sells = sells;
        for finery in [of(true, 0), of(true, 100), of(false, 100), of(true, 0)] {
            c.finery = finery;
            c.run(200 * SECOND);
            let mut set = c.set();
            let asked = c.asked().len();
            assert!(asked <= set.len(), "{class:?}: {asked} for {finery:?}");
            // a stick that is better than the set's is as good
            if class == Class::Billposter {
                let stick = set.pop().unwrap();
                let mut bag = c.view.me.bag.iter();
                assert!(
                    bag.any(|b| b.item == stick.item && b.finish.upgrade >= stick.finish.upgrade)
                );
            }
            for p in &set {
                assert!(
                    c.on(p.part.unwrap()).is_some_and(|b| p.is(&b)),
                    "{class:?}: {p:?}"
                );
            }
            c.run(400 * SECOND);
            assert_eq!(c.log, [], "{class:?}: {finery:?}");
            // what came off is sold, also when it was upgraded further
            let left = c.view.me.bag.len();
            assert!(!sells || left == c.set().len(), "{class:?}: {left} left");
        }
    }
}

/// A piece that is refused does not hold up the others, and is asked for again only after some minutes. Without room it asks for none.
#[test]
fn a_piece_that_does_not_come_is_no_loop() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    // (only the suit has cards)
    let suit = |a: &Action| matches!(a, Action::GiveFinished { card, .. } if *card != 0);
    let mut c = Closet::new(&kit, Class::Elementor, 0, 0, 80);
    c.fails = suit;
    c.run(280 * SECOND);
    let (suits, others): (Vec<_>, Vec<_>) = c.asked().into_iter().partition(suit);
    assert_eq!((suits.len(), others.len()), (1, c.set().len() - 1));
    c.run(600 * SECOND);
    assert_eq!(c.asked().len(), 2);
    c.fails = |_| false;
    c.run(400 * SECOND);
    c.is_dressed();

    // never put on: three tries, and it is not asked for again when it is sold
    let mut c = Closet::new(&kit, Class::Elementor, 0, 0, 80);
    c.fails = |a| matches!(a, Action::Equip { part, .. } if *part == PARTS_NECKLACE1);
    c.run(1000 * SECOND);
    assert_eq!(c.asked().len(), c.set().len());
    assert_eq!(c.on(PARTS_NECKLACE1), None);

    let mut c = Closet::new(&kit, Class::Elementor, 0, 0, 80);
    let kept = kit.id("II_GEN_REF_REF_FIFTH");
    while c.who().free_slots() > RESERVE {
        c.add(kept, 1, Finish::default());
    }
    c.run(100 * SECOND);
    assert_eq!(c.log, []);
    c.view.me.bag.truncate(20);
    // nor on a trip to town, where it would be sold
    c.away = true;
    c.run(100 * SECOND);
    assert_eq!(c.log, []);
    c.away = false;
    c.run(200 * SECOND);
    c.is_dressed();
}

/// Tries that fail now and then, hours apart, do not add up: after each change of its set it wears the new one.
#[test]
fn a_failed_try_is_forgotten() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut c = Closet::new(&kit, Class::Elementor, 0, 0, 119);
    for n in 0..8 {
        c.finery.upgrades = n % 2 == 1;
        c.lost = 1;
        c.run(200 * SECOND);
        assert_eq!(c.lost, 0);
        c.is_dressed();
    }
    // two in a row for each of the two weapons of a Blade, which are the same item
    let mut c = Closet::new(&kit, Class::Blade, 0, 0, 72);
    c.lost = 2;
    c.run(200 * SECOND);
    c.is_dressed();
    c.view.me.bag.retain(|b| b.part != Some(PARTS_LWEAPON));
    let on = c.on(PARTS_RWEAPON).unwrap().storage_id;
    c.view.me.bag.retain(|b| b.storage_id != on);
    c.lost = 2;
    c.run(200 * SECOND);
    c.is_dressed();
    // given up in one set, tried again in the next
    let necklace = |a: &Action| matches!(a, Action::Equip { part, .. } if *part == PARTS_NECKLACE1);
    let mut c = Closet::new(&kit, Class::Elementor, 0, 0, 80);
    c.fails = necklace;
    c.run(400 * SECOND);
    assert_eq!(c.on(PARTS_NECKLACE1), None);
    c.fails = |_| false;
    c.run(400 * SECOND);
    assert_eq!(c.on(PARTS_NECKLACE1), None);
    c.view.me.level = 81;
    c.run(200 * SECOND);
    c.is_dressed();
}

/// The bag is full just when a piece should go on: it waits, free to go to town, and puts it on once there is room.
#[test]
fn a_full_bag_is_no_failed_try() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut c = Closet::new(&kit, Class::Elementor, 0, 0, 72);
    c.run(200 * SECOND);
    c.is_dressed();
    c.sells = false;
    c.view.me.level = 73;
    c.log.clear();
    while c.asked().is_empty() {
        c.run(1);
    }
    c.run(4);
    let set = c.set();
    let new = |c: &Closet<'_>| {
        let mut bag = c.view.me.bag.iter();
        bag.any(|b| !b.worn && set.iter().any(|p| p.is(b)))
    };
    assert!(new(&c), "the new ring is not there yet");
    let loot = kit.id("II_WEA_SWO_WOODEN");
    while c.who().free_slots() > 0 {
        c.add(loot, 1, Finish::default());
    }
    c.log.clear();
    c.run(300 * SECOND);
    assert_eq!(c.log, []);
    c.take(loot);
    c.run(200 * SECOND);
    c.is_dressed();
    // the same when the loot is sold on a trip, and the ring with it
    let mut c = Closet::new(&kit, Class::Elementor, 0, 0, 72);
    c.run(200 * SECOND);
    c.view.me.level = 73;
    while !new(&c) {
        c.run(1);
    }
    while c.who().free_slots() > 0 {
        c.add(loot, 1, Finish::default());
    }
    c.run(200 * SECOND);
    c.is_dressed();
}

/// The old right weapon and the second ring do not come off: that is tried once each, the rest goes on, and what has no place is
/// not asked for again and again when it is sold.
#[test]
fn an_old_piece_that_does_not_come_off_is_no_loop() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for sells in [false, true] {
        let mut c = Closet::new(&kit, Class::Blade, 0, 0, 72);
        c.run(200 * SECOND);
        c.is_dressed();
        let old = c.set();
        let [weapon, ring] = [PARTS_RWEAPON, PARTS_RING2].map(|p| c.on(p).unwrap());
        c.sells = sells;
        c.fails = |a| matches!(a, Action::TakeOff { .. });
        c.log.clear();
        c.view.me.level = 75;
        c.run(1000 * SECOND);
        let log = std::mem::take(&mut c.log);
        let off = log.iter().filter(|a| matches!(a, Action::TakeOff { .. }));
        assert_eq!(off.count(), 2, "sells: {sells}");
        let gives = |a: &&Action| matches!(a, Action::GiveFinished { .. });
        let gives = log.iter().filter(gives).count();
        assert_eq!(gives, differ(&old, &c.set()), "sells: {sells}");
        for p in c.set() {
            let on = c.on(p.part.unwrap()).unwrap();
            let stays = [weapon, ring].contains(&on);
            assert!(p.is(&on) || stays, "{p:?}");
        }
        assert_eq!(c.on(PARTS_RWEAPON), Some(weapon));
        assert_eq!(c.on(PARTS_RING2), Some(ring));
        // the next set comes on as ever
        c.fails = |_| false;
        c.view.me.level = 90;
        c.run(300 * SECOND);
        c.is_dressed();
    }
}

/// A new login remembers nothing. What the bot has, worn or in the bag, is not asked for again.
#[test]
fn a_new_login_asks_only_for_what_is_missing() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for (class, level) in Class::ALL.into_iter().flat_map(|c| [(c, 72), (c, 120)]) {
        let mut c = Closet::new(&kit, class, 1, 0, level);
        c.run(200 * SECOND);
        c.is_dressed();
        let (dressed, set) = (c.view.me.clone(), c.set());
        c.log.clear();
        // all of it on
        c.gear = Gear::default();
        c.run(400 * SECOND);
        assert_eq!(c.log, [], "{class:?} of {level}");
        assert_eq!(c.view.me.bag, dressed.bag, "{class:?} of {level}");
        // all of it in the bag: it only puts it on
        c.gear = Gear::default();
        for b in &mut c.view.me.bag {
            (b.worn, b.part) = (false, None);
        }
        c.run(200 * SECOND);
        c.is_dressed();
        let only_on = |a: &Action| matches!(a, Action::Equip { .. });
        assert!(
            c.log.iter().all(only_on),
            "{class:?} of {level}: {:?}",
            c.log
        );
        c.log.clear();
        // every second piece is missing, also one of two equal ones
        c.gear = Gear::default();
        c.view.me = dressed;
        let gone: Vec<Piece> = set.iter().skip(1).step_by(2).copied().collect();
        for p in &gone {
            let mut bag = c.view.me.bag.iter();
            let at = bag.position(|b| p.is(b) && b.part == p.part).unwrap();
            c.view.me.bag.remove(at);
        }
        c.run(200 * SECOND);
        c.is_dressed();
        let gifts: Vec<Action> = gone.iter().map(Piece::gift).collect();
        assert_eq!(c.asked(), gifts, "{class:?} of {level}");
        c.run(400 * SECOND);
        assert_eq!(c.log, [], "{class:?} of {level}");
    }
}

/// What it finds is sold, and what belongs to its set never, also while the stick is out.
#[test]
fn a_find_takes_no_place_in_a_set() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for class in Class::ALL {
        let mut c = Closet::new(&kit, class, 0, 0, 80);
        c.run(150 * SECOND);
        c.is_dressed();
        c.log.clear();
        assert_eq!(c.who().junk(&[]), []);
        c.view.me.gold = 100_000_000;
        assert!(c.who().gifts(kit.stock()).is_empty());
        for slot in Slot::ALL {
            assert!(!c.who().is_behind(slot), "{slot:?}");
            assert_eq!(
                c.who().better(slot, kit.stock(), |_| true).map(|p| p.id),
                None
            );
        }
        // nor does it buy a suit when its own is missing
        let suit = c.on(PARTS_UPPER_BODY).unwrap();
        c.view.me.bag.retain(|b| *b != suit);
        let shops = c.who().better(Slot::Suit, kit.stock(), |_| true);
        assert!(shops.is_none(), "{class:?}");
        c.view.me.bag.push(suit);
        // the same without an upgrade, and the best of ten levels later
        c.sells = false;
        let later = set_of(&kit.data, c.index, class, 0, 90, &c.finery);
        let mut found = Vec::new();
        for p in c.set().iter().chain(&later) {
            if p.part != Some(PARTS_BULLET) {
                found.push(c.add(p.item, 1, Finish::default()));
            }
        }
        c.run(100 * SECOND);
        assert_eq!(c.log, [], "{class:?}");
        c.is_dressed();
        let junk: Vec<u32> = c.who().junk(&[]).iter().map(|b| b.storage_id).collect();
        assert_eq!(junk, found, "{class:?}");
        if class != Class::Billposter {
            continue;
        }
        let set = c.set();
        let stick = |b: &&BagItem| !b.worn && set.last().unwrap().is(b);
        let stick = c.view.me.bag.iter().find(stick).unwrap().storage_id;
        assert!(c.wear(stick, PARTS_RWEAPON));
        assert_eq!(c.on(PARTS_SHIELD), None);
        c.run(100 * SECOND);
        assert_eq!(c.log, [], "the buffs put the weapon back");
        let junk: Vec<u32> = c.who().junk(&[]).iter().map(|b| b.storage_id).collect();
        assert_eq!(junk, found, "the knuckles or the shield are sold");
    }
}

/// Somebody of 60 to 69 with the best that the shops have for its second job, or for its first one where that is better, is given
/// nothing on top and changes nothing.
#[test]
fn the_best_of_the_shops_is_enough_for_a_second_job() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for class in Class::ALL {
        for (level, sex) in (60..70).flat_map(|l| [(l, 0), (l, 1)]) {
            let mut c = Closet::new(&kit, class, 0, sex, level);
            let arms = classes::second_arms(class, c.index);
            let hands = if arms.two_handed { HD_TWO } else { HD_ONE };
            let jobs = [
                JOB_VAGRANT,
                classes::first_job(class),
                classes::second_job(class),
            ];
            let best = |kind| {
                let all = kit.data.items.values().filter(|p| {
                    p.item_kind3 == kind
                        && jobs.contains(&p.item_job)
                        && (p.item_sex == NULL_ID || p.item_sex == u32::from(sex))
                        && p.limit_level1 <= level
                        && p.shop_able == 1
                        && (kind != arms.main || p.handed == hands)
                });
                let good = all.max_by_key(|p| {
                    let common = std::cmp::Reverse((p.item_rare, p.id));
                    (score(p), common)
                });
                good.unwrap().id
            };
            let mut all = vec![arms.main, IK3_SUIT, IK3_HELMET, IK3_GAUNTLET, IK3_BOOTS];
            match arms.beside {
                Beside::Weapon => all.insert(0, arms.main),
                Beside::Shield => all.push(IK3_SHIELD),
                Beside::Nothing => {}
            }
            for kind in all {
                let id = c.add(best(kind), 1, Finish::default());
                let to = goes_to(&kit.data, &c.view.me, best(kind)).unwrap();
                assert!(c.wear(id, to));
            }
            if let Some(kind) = arms.spare {
                c.add(best(kind), 1, Finish::default());
            }
            assert!(
                c.who().gifts(kit.stock()).is_empty(),
                "{class:?} at {level}"
            );
            assert_eq!(c.who().next_step(&[]), None, "{class:?} at {level}");
            assert!(c.who().junk(&[]).is_empty(), "{class:?} at {level}");
        }
    }
}

/// Between the second job and the first set: the shops' gear by the same rules, with what the second job fights with.
#[test]
fn from_60_to_69_it_has_the_shops_gear_for_its_second_job() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for class in Class::ALL {
        // the job has just changed, with the gear of the first one
        let mut bot = kit.bot(class, 60, 60);
        bot.me.job = classes::second_job(class);
        let arms = classes::second_arms(class, bot.index);
        let mut c = Closet::of(&kit, bot.me, class, 0, 0);
        c.run(100 * SECOND);
        let weapon = |part| c.on(part).map(|b| kit.data.item(b.item).unwrap());
        let hand = weapon(PARTS_RWEAPON).unwrap();
        let hands = if arms.two_handed { HD_TWO } else { HD_ONE };
        assert_eq!(
            (hand.item_kind3, hand.handed),
            (arms.main, hands),
            "{class:?}"
        );
        assert_eq!(
            weapon(PARTS_LWEAPON).is_some(),
            arms.beside == Beside::Weapon
        );
        assert_eq!(
            weapon(PARTS_SHIELD).is_some(),
            arms.beside == Beside::Shield
        );
        assert!(c.on(PARTS_RING1).is_none(), "no jewels yet");
        let few = c.asked();
        assert!(few.len() <= 1, "{class:?}: {few:?}");
        assert!(!few.iter().any(|a| matches!(a, Action::GiveFinished { .. })));
        c.run(400 * SECOND);
        assert_eq!(c.log, [], "{class:?}");
    }

    // a Blade buys two better ones and has both in its hands in the end
    let mut bot = kit.bot(Class::Blade, 60, 60);
    bot.me.job = classes::second_job(Class::Blade);
    let mut c = Closet::of(&kit, bot.me, Class::Blade, 0, 0);
    c.run(100 * SECOND);
    c.view.me.level = 66;
    let better = |c: &Closet<'_>, slot| {
        let p = c.who().better(slot, kit.stock(), |_| true);
        p.map(|p| p.id)
    };
    let new = better(&c, Slot::Weapon).unwrap();
    assert_eq!(better(&c, Slot::Second), Some(new));
    c.add(new, 1, Finish::default());
    c.run(20 * SECOND);
    // (one of them is still the old one)
    assert_eq!(better(&c, Slot::Weapon), None);
    assert_eq!(better(&c, Slot::Second), Some(new));
    c.add(new, 1, Finish::default());
    c.run(20 * SECOND);
    let hands = [PARTS_RWEAPON, PARTS_LWEAPON].map(|p| c.on(p).unwrap().item);
    assert_eq!(hands, [new; 2]);
    assert_eq!(better(&c, Slot::Second), None);
    // two worse ones and one that is as good change nothing
    c.log.clear();
    c.sells = false;
    c.add(new, 1, Finish::default());
    c.run(20 * SECOND);
    assert_eq!(c.log, []);
}

/// A whole brain on the real server: a Blade gets its set and wears it, then that of a higher level, and asks for nothing more.
#[test]
fn a_bot_is_given_its_set_by_the_server_and_wears_it() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut a = Actor::spawn(&server, "Dresser").unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let derived = server.handle().derived();
    let parts = Parts::of(&server, derived.bounds.clone()).with_motions(derived.motions.clone());
    let mut body = Body::join(parts, a.account, a.character);
    settle(&server, &mut body);
    line(&server, &mut body, "/lv Blade 72");
    // food, so that it has no reason to go to town
    let food = kit.id("II_GEN_FOO_INS_STARCANDY");
    line(&server, &mut body, &format!("/ci {food} 99"));
    let who = Identity {
        index: BotIndex(0),
        name: "Dresser".to_owned(),
        sex: 0,
        personality: Personality::Casual,
        class: Class::Blade,
    };
    let shared = Shared::new(Arc::clone(&kit.data), kit.maps.clone(), Grounds::default());
    let shared = Arc::new(shared.with_shops(kit.shops.clone()));
    let mut brain = Hunter::new(Arc::clone(&shared), &who, a.character);
    let mut old = Vec::new();
    for (level, upgrades) in [(72, true), (90, true), (90, false)] {
        body.act(&Actions::none());
        line(&server, &mut body, &format!("/lv Blade {level}"));
        shared.set_finery(Finery {
            upgrades,
            costumes: false,
            ..Finery::default()
        });
        let set = set_of(
            &kit.data,
            who.index,
            who.class,
            who.sex,
            level,
            &shared.finery(),
        );
        let on = |me: &Me| {
            let is = |p: &&Piece| me.bag.iter().any(|b| b.part == p.part && p.is(b));
            set.iter().filter(is).count()
        };
        let (mut asked, mut ticks, mut quiet) = (Vec::new(), 0, 0);
        while quiet < 60 * SECOND {
            ticks += 1;
            server.step(1).unwrap();
            assert_eq!(body.step(), Stage::InWorld);
            let view = body.view().unwrap();
            assert!(
                ticks < 300 * SECOND,
                "{} of {}: {:?}",
                on(&view.me),
                set.len(),
                view.me.bag
            );
            let actions = brain.step(view);
            // (on a trip it may buy drinks and Blinkwings, but no gear)
            let gives = |a: &&Action| match a {
                Action::GiveFinished { .. } | Action::Give { .. } => !view.pending.contains(a),
                Action::Buy { item, .. } => kit.data.item(*item).unwrap().pack_max == 1,
                _ => false,
            };
            asked.extend(actions.as_slice().iter().filter(gives).copied());
            quiet = if on(&view.me) == set.len() {
                quiet + 1
            } else {
                0
            };
            body.act(&actions);
        }
        assert_eq!(asked.len(), differ(&old, &set), "at {level}: {asked:?}");
        old = set;
    }
}
