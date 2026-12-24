//! Tests: what a bot wears and is given (#182), with VS19's data. The made-up bot and town are those of `supplies.rs`.
//!
//! And what later pieces need to know of the data: the second jobs' names, and what their skills and weapons are held with (#214).
//! What the server does when it is put on is in `body.rs`.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common::start;
use crate::supplies::{Bot, Kit, SECOND, Town};
use flyff_common::defs::attribute::{HD_DUAL, HD_ONE, HD_TWO};
use flyff_common::defs::itemkind::{IK3_AXE, IK3_KNUCKLEHAMMER, IK3_SUIT, IK3_SWD};
use flyff_common::defs::job::JOB_ACROBAT;
use flyff_common::defs::neuz::{PARTS_BULLET, PARTS_RWEAPON};
use flyff_rules::consts::NULL_ID;
use flyff_rules::consts::job::JTYPE_PRO;
use ours_bots::brain::gear::Slot;
use ours_bots::brain::supplies::{Buy, Want, Why};
use ours_bots::roster::classes::{self, Beside};
use ours_bots::types::{Action, BotIndex, Class};
use ours_bots::world::grounds::Grounds;
use std::collections::BTreeSet;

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
