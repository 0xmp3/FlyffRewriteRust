//! Tests: finished sets, and the bots that start above level 60 (#214), with VS19's data. How a bot gets and wears a set:
//! `gear.rs`.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common::{start, start_with};
use flyff_common::defs::attribute::{
    DST_ATKPOWER_RATE, DST_CHR_DMG, DST_DEX, DST_HP_MAX, DST_HP_MAX_RATE, DST_INT, DST_STA,
    DST_STR, HD_ONE, HD_TWO,
};
use flyff_common::defs::define::OT_MOVER;
use flyff_common::defs::itemkind::{
    IK3_AXE, IK3_CHEERSTICK, IK3_SHIELD, IK3_SOCKETCARD2, IK3_SUIT, IK3_SWD, WEAPON_ULTIMATE,
};
use flyff_common::defs::neuz::*;
use flyff_common::rt::reply_pair;
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_data::worlds::RespawnDef;
use flyff_game::GameInput;
use flyff_game::admin::actions::grants::validate::{ValidateEnv, validate};
use flyff_game::admin::actions::grants::{ItemSpec, KeepUntil};
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput};
use flyff_game::item::env::ItemConfig;
use flyff_rules::data::RulesData;
use flyff_rules::equip_rules::{Wearer, Worn, check_equip, displaced_parts, equip_target};
use flyff_rules::item::random_option::RandomOptWord;
use flyff_rules::item::refine::UpgradeTables;
use flyff_rules::names::NameLimits;
use ours_bots::body::Parts;
use ours_bots::brain::Shared;
use ours_bots::brain::gear::score;
use ours_bots::brain::kit::{Piece, kit};
use ours_bots::host::config::Config;
use ours_bots::host::{BotHost, Brains, NewBrain, Stand};
use ours_bots::roster::classes::{self, Ask, Beside, luck};
use ours_bots::roster::levels::level_between;
use ours_bots::roster::store::Store;
use ours_bots::types::{BotIndex, Class, Finery, Finish};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
use ours_testkit::TestServer;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

/// The levels of everybody online. Takes a tick.
fn online(s: &TestServer) -> Vec<u32> {
    let (reply, answer) = reply_pair();
    let input = GameInput::Admin {
        cmd: AdminCmd::ListOnline { limit: None },
        actor: AdminActor::Console,
        reply,
    };
    s.handle().game_sender().send(input).unwrap();
    s.step(1).unwrap();
    std::thread::sleep(Duration::from_millis(3));
    match answer.try_recv().unwrap() {
        AdminOutput::Online(all) => all.iter().map(|e| u32::from(e.level)).collect(),
        other => panic!("{other:?}"),
    }
}

/// Madrigal with a single hunting ground, for monsters of level 63, that holds one bot.
fn one_ground(s: &TestServer) -> Shared {
    let maps = Maps::new(s.handle().derived().collision.clone(), &s.handle().data());
    for count in 1..100 {
        let mut data = (*s.handle().data()).clone();
        let is = |l: &RespawnDef| {
            let level = data.mover(l.index).map(|m| m.level);
            l.obj_type == OT_MOVER && level == Some(63)
        };
        let folder = &data.worlds.folders["wdmadrigal"];
        let mut line = folder.respawns.iter().find(|l| is(l)).unwrap().clone();
        line.max_count = count;
        data.worlds.folders.get_mut("wdmadrigal").unwrap().respawns = vec![line];
        let grounds = Grounds::build(&data, &maps, SpawnRates::default());
        let here = grounds.list().iter().filter(|g| g.area.world.0 == 1);
        if here.map(|g| g.room).collect::<Vec<_>>() == [1] {
            return Shared::new(Arc::new(data), maps, grounds);
        }
    }
    panic!("no count gives a ground for one");
}

/// The only place is for the only bot that can play: the one of level 60, though two of level 61 and 63 are asked before it.
#[test]
fn bots_that_stay_away_take_nobodys_ground() {
    let quiet = [("events.respawn", toml::Value::from(0))];
    let Some(s) = start_with(&quiet) else { return };
    let levels = [59, 61, 63, 60];
    let of = |i| level_between(BotIndex(i), 59, 63);
    assert_eq!([0, 1, 2, 3].map(of), levels);
    let shared = Arc::new(one_ground(&s));
    let config = Config {
        on: true,
        count: 4,
        active_radius: 0.0,
        level_lowest: 59,
        level_spread: 63,
        ..Config::default()
    };
    let brains = Brains {
        new: Arc::new(|_| Box::new(Stand)),
        shared: Some(Arc::new(move || Some(Arc::clone(&shared)))),
    };
    let parts = Parts::of(&s, None);
    let limits = NameLimits::default();
    let host = BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap();
    let mut ticks = 0;
    while online(&s) != [60] {
        ticks += 1;
        assert!(ticks < 3000, "it has no home");
    }
    for _ in 0..100 {
        assert_eq!(online(&s), [60]);
    }
    host.stop();
}

/// Two bots, for levels 60 and 61. The server gives a first job no level above 60, so the second one would log in and fail
/// again and again. It stays away, and is a new bot still.
#[test]
fn a_bot_that_is_dealt_a_level_above_its_job_stays_away() {
    let Some(s) = start() else { return };
    let config = Config {
        on: true,
        count: 2,
        active_radius: 0.0,
        level_lowest: 60,
        level_spread: 61,
        ..Config::default()
    };
    let brain: NewBrain = Arc::new(|_| Box::new(Stand));
    let parts = Parts::of(&s, None);
    let limits = NameLimits::default();
    let host = BotHost::start(parts, limits, s.home(), &config, brain, Box::new(|| {})).unwrap();
    let new = |s: &TestServer| -> Vec<bool> {
        let all = Store::peek(s.home());
        all.values().map(|r| r.new).collect()
    };
    let mut ticks = 0;
    while new(&s) != [false, true] {
        assert!(online(&s).len() <= 1);
        ticks += 1;
        assert!(ticks < 3000, "{:?}", new(&s));
    }
    // longer than a login that fails takes, and the wait after it
    for _ in 0..500 {
        assert_eq!(online(&s), [60]);
    }
    assert_eq!(new(&s), [false, true]);
    host.stop();
}

// ---- the sets ----

/// What a class wears and carries at 70 and above.
fn parts_of(class: Class, index: BotIndex) -> BTreeSet<Option<u32>> {
    let arms = classes::second_arms(class, index);
    let mut all = vec![
        PARTS_RWEAPON,
        PARTS_UPPER_BODY,
        PARTS_CAP,
        PARTS_HAND,
        PARTS_FOOT,
        PARTS_RING1,
        PARTS_RING2,
        PARTS_EARRING1,
        PARTS_EARRING2,
        PARTS_NECKLACE1,
    ];
    match arms.beside {
        Beside::Weapon => all.push(PARTS_LWEAPON),
        Beside::Shield => all.push(PARTS_SHIELD),
        Beside::Nothing => {}
    }
    if class == Class::Ranger {
        all.push(PARTS_BULLET);
    }
    let spare = (class == Class::Billposter).then_some(None);
    all.into_iter().map(Some).chain(spare).collect()
}

fn item(data: &GameData, id: u32) -> &ItemProp {
    data.item(id).unwrap()
}

/// For everybody at every level: all parts, in an order in which the server puts each on the part it is meant for, and nothing that the
/// server refuses to give or to put on.
#[test]
fn every_set_is_complete_and_goes_on_in_its_order() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let cfg = ItemConfig::default();
    let tables = UpgradeTables::from_data(
        data.lua.item_upgrade.as_ref(),
        &data.accessory,
        &data.collecting,
    );
    let env = ValidateEnv {
        data: &data,
        cfg: &cfg,
        tables: &tables,
        now: flyff_common::UnixTime(1_800_000_000),
    };
    // everybody of 120 maxed or nobody
    let all = [0, 100].map(|maxed| Finery {
        maxed,
        ..Finery::default()
    });
    let mut given: BTreeSet<(u32, u32, [u8; 4], u32)> = BTreeSet::new();
    for class in Class::ALL {
        let job = classes::second_job(class);
        for (index, sex, finery) in (0..6).map(BotIndex).flat_map(|i| {
            [0, 1]
                .into_iter()
                .flat_map(move |s| all.map(move |f| (i, s, f)))
        }) {
            assert_eq!(kit(&data, index, class, sex, 69, &finery), []);
            for level in 70..=120 {
                let set = kit(&data, index, class, sex, level, &finery);
                let who = format!("{class:?} {index:?} of {level}, sex {sex}");
                let parts: BTreeSet<_> = set.iter().map(|p| p.part).collect();
                assert_eq!(parts, parts_of(class, index), "{who}");
                assert_eq!(parts.len(), set.len(), "{who}: two for one part");
                assert_eq!(set, kit(&data, index, class, sex, level, &finery));
                // the sword that every new character holds. Only a Blade has to take it off before: both new ones would go left
                let mut worn = Worn::empty();
                let sword = data.defines.get("II_WEA_SWO_WOODEN").unwrap();
                if class != Class::Blade {
                    worn.parts[PARTS_RWEAPON as usize] = data.item(sword.cast_unsigned());
                }
                for piece in &set {
                    let p = item(&data, piece.item);
                    let f = piece.finish;
                    given.insert((
                        piece.item,
                        piece.count,
                        [f.upgrade, f.element, f.element_level, f.cards],
                        piece.card,
                    ));
                    let wearer = Wearer {
                        sex: u32::from(sex),
                        job: i32::try_from(job).unwrap(),
                        level: i32::try_from(level).unwrap(),
                    };
                    let bow = classes::second_arms(class, index).main
                        == flyff_common::defs::itemkind::IK3_BOW;
                    let ok = check_equip(&rules, &wearer, p, RandomOptWord(0), &p.name, bow, false);
                    assert!(ok.is_ok(), "{who}: {}", p.name);
                    assert!(p.limit_level1 <= level, "{who}: {}", p.name);
                    let Some(part) = piece.part else { continue };
                    let to = equip_target(i32::try_from(job).unwrap(), p, &worn);
                    assert_eq!(to, Some(part), "{who}: {}", p.name);
                    let first = part == PARTS_RWEAPON;
                    let gone = displaced_parts(p, part, &worn);
                    assert!(first || gone.is_empty(), "{who}: {}", p.name);
                    worn.parts[part as usize] = Some(p);
                }
            }
        }
    }
    // the same check as the grant's
    for (id, count, [upgrade, element, element_level, cards], card) in given {
        let spec = ItemSpec {
            item_id: id,
            count: u16::try_from(count).unwrap(),
            upgrade,
            element,
            element_level,
            piercing: vec![card; usize::from(cards)],
            keep_until: KeepUntil::None,
            ..Default::default()
        };
        let no = validate(&env, &spec).err();
        assert_eq!(no, None, "{}", item(&data, id).name);
    }
}

/// What is in the sets, and what is not.
#[test]
fn sets_hold_the_best_that_everybody_can_have() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let plain = Finery {
        maxed: 0,
        ..Finery::default()
    };
    let stat = |class| match class {
        Class::Blade | Class::Jester | Class::Billposter => DST_STR,
        Class::Knight => DST_STA,
        Class::Ranger => DST_DEX,
        _ => DST_INT,
    };
    // what the piece on `part` gives of `dst`
    let gives = |set: &[Piece], part, dst| {
        let p = set.iter().find(|p| p.part == Some(part)).unwrap();
        let p = item(&data, p.item);
        let mut all = p.dest_param.iter().zip(p.adj_param_val);
        all.find(|(d, _)| **d == dst).map(|(_, n)| n).unwrap()
    };
    for class in Class::ALL {
        for (index, level) in (0..10).flat_map(|i| (70..=120).map(move |l| (BotIndex(i), l))) {
            let set = kit(&data, index, class, 0, level, &plain);
            for piece in &set {
                let p = item(&data, piece.item);
                assert!(p.cost > 0 && p.cost != u32::MAX, "{} has no price", p.name);
                assert!(p.charged <= 0, "{} is paid for", p.name);
                assert_ne!(p.refer_stat1, WEAPON_ULTIMATE, "{}", p.name);
            }
            let arms = classes::second_arms(class, index);
            let hand = item(&data, set[0].item);
            let hands = if arms.two_handed { HD_TWO } else { HD_ONE };
            assert_eq!((hand.item_kind3, hand.handed), (arms.main, hands));
            // at most ten levels behind, also where the shops have nothing any more
            assert!(hand.limit_level1 + 15 >= level, "{} at {level}", hand.name);
            if arms.beside == Beside::Weapon {
                assert_eq!(set[0].item, set[1].item);
            }
            // armour of the second job, all of one level: a set
            let armour = [PARTS_UPPER_BODY, PARTS_CAP, PARTS_HAND, PARTS_FOOT].map(|part| {
                let p = set.iter().find(|p| p.part == Some(part)).unwrap();
                let p = item(&data, p.item);
                assert_eq!(p.item_job, classes::second_job(class), "{}", p.name);
                p.limit_level1
            });
            assert_eq!(armour, [armour[0]; 4], "{class:?} of {level}");
            // a Knight's rings are the only ones without a better kind
            let ring = match level {
                70 if class == Class::Knight => 6,
                _ if class == Class::Knight => 7,
                ..73 => 10,
                73..88 => 20,
                _ => 30,
            };
            assert_eq!(
                gives(&set, PARTS_RING1, stat(class)),
                ring,
                "{class:?} of {level}"
            );
            assert!(gives(&set, PARTS_NECKLACE1, DST_HP_MAX) > 300);
            // attack for those who hit, HP for the others
            let suit = set.iter().find(|p| p.part == Some(PARTS_UPPER_BODY));
            let mut cards = data.item_etc.piercing.iter();
            let card = cards.find(|c| c.item == suit.unwrap().card).unwrap();
            let hits = matches!(
                class,
                Class::Blade | Class::Jester | Class::Ranger | Class::Billposter
            );
            let dst = if hits {
                DST_ATKPOWER_RATE
            } else {
                DST_HP_MAX_RATE
            };
            let percent = if level < 100 { 4 } else { 7 };
            assert_eq!(
                card.params,
                [[dst.cast_signed(), percent]],
                "{class:?} of {level}"
            );
            if let Some(arrows) = set.iter().find(|p| p.part == Some(PARTS_BULLET)) {
                assert_eq!(arrows.count, 1000);
            }
            let spare = set.iter().find(|p| p.part.is_none());
            let spare = spare.map(|p| item(&data, p.item).item_kind3);
            assert_eq!(spare, arms.spare);
            assert!(spare.is_none_or(|k| k == IK3_CHEERSTICK));
        }
    }
    // both sorts of Blades
    let kinds = (0..20).map(|i| {
        let set = kit(&data, BotIndex(i), Class::Blade, 0, 90, &plain);
        assert!(gives(&set, PARTS_EARRING2, DST_CHR_DMG) == 200);
        item(&data, set[0].item).item_kind3
    });
    assert_eq!(kinds.collect::<BTreeSet<_>>(), [IK3_SWD, IK3_AXE].into());
}

/// The shares of the upgrades by level. (The numbers are the project's.)
#[test]
fn upgrades_rise_with_the_level_and_the_luck() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let finery = Finery::default();
    let suit = |i, level| {
        let set = kit(&data, BotIndex(i), Class::Ringmaster, 1, level, &finery);
        let is = |p: &&Piece| item(&data, p.item).item_kind3 == IK3_SUIT;
        let suit = *set.iter().find(is).unwrap();
        // the whole gear is upgraded alike: that counts for the bonus of a set
        for p in set
            .iter()
            .filter(|p| data.accessory.items.iter().all(|a| a.item != p.item))
        {
            let jewel = p
                .part
                .is_some_and(|p| (PARTS_NECKLACE1..=PARTS_EARRING2).contains(&p));
            assert_eq!(
                p.finish.upgrade,
                if jewel { 0 } else { suit.finish.upgrade }
            );
        }
        suit.finish
    };
    let bots = 1000;
    for (level, least, shares) in [
        (70, 6, &[50, 20, 15, 15][..]),
        (79, 6, &[50, 20, 15, 15]),
        (80, 7, &[40, 35, 25]),
        (104, 7, &[40, 35, 25]),
        (105, 8, &[40, 35, 25]),
        (119, 8, &[40, 35, 25]),
        (120, 9, &[50, 50]),
    ] {
        let all: Vec<(u32, Finish)> = (0..bots).map(|i| (i, suit(i, level))).collect();
        let maxed = |f: &Finish| f.element_level == 20;
        let top = all.iter().filter(|(_, f)| maxed(f)).count();
        if level < 120 {
            assert_eq!(top, 0, "maxed at {level}");
        } else {
            assert!((30..70).contains(&top), "{top} of {bots} are maxed");
        }
        for (i, f) in &all {
            assert_eq!(maxed(f), level == 120 && luck(BotIndex(*i), Ask::Maxed) < 5);
            assert_eq!(f.cards, if level < 100 { 3 } else { 4 });
            let element = if level < 100 { 4..=6 } else { 6..=10 };
            assert!(
                maxed(f) || element.contains(&f.element_level),
                "{f:?} at {level}"
            );
            assert!((1..=5).contains(&f.element));
            assert_eq!(
                f.element,
                suit(*i, 70).element,
                "another element at {level}"
            );
        }
        let others: Vec<_> = all.iter().filter(|(_, f)| !maxed(f)).collect();
        let of = |n: u8| others.iter().filter(|(_, f)| f.upgrade == n).count();
        let mut known = 0;
        for (n, share) in (least..).zip(shares) {
            let percent = of(n) * 100 / others.len();
            assert!(
                percent.abs_diff(*share) <= 5,
                "+{n} at {level}: {percent} %"
            );
            known += of(n);
        }
        assert_eq!(known, others.len(), "others at {level}");
        // more luck is never worse
        let mut by_luck: Vec<_> = others
            .iter()
            .map(|(i, f)| (luck(BotIndex(*i), Ask::Upgrade), f.upgrade, f.element_level))
            .collect();
        by_luck.sort_unstable();
        assert!(by_luck.is_sorted_by(|a, b| a.1 <= b.1 && a.2 <= b.2));
    }
    // all five elements
    let elements: BTreeSet<u8> = (0..50).map(|i| suit(i, 70).element).collect();
    assert_eq!(elements.len(), 5);
}

/// What is as high as it goes, and what a server without upgrades gives.
#[test]
fn maxed_sets_and_sets_without_upgrades() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let everybody = Finery {
        maxed: 100,
        ..Finery::default()
    };
    let off = Finery {
        upgrades: false,
        ..everybody
    };
    let nobody = Finery {
        maxed: 0,
        ..everybody
    };
    for class in Class::ALL {
        for index in (0..10).map(BotIndex) {
            let of = |level, finery| kit(&data, index, class, 0, level, finery);
            assert_eq!(of(119, &everybody), of(119, &nobody));
            for p in of(120, &everybody) {
                let (i, f) = (item(&data, p.item), p.finish);
                let is = (f.upgrade, f.element_level, f.cards);
                match p.part {
                    Some(PARTS_BULLET) => assert_eq!(is, (0, 0, 0)),
                    Some(PARTS_NECKLACE1..=PARTS_EARRING2) => assert_eq!(is, (20, 0, 0)),
                    Some(PARTS_UPPER_BODY) => assert_eq!(is, (10, 20, 4)),
                    Some(PARTS_CAP | PARTS_HAND | PARTS_FOOT) => assert_eq!(is, (10, 0, 0)),
                    // no element on a shield
                    _ if i.item_kind3 == IK3_SHIELD => assert_eq!(is, (10, 0, 10)),
                    _ => assert_eq!(is, (10, 20, 10), "{}", i.name),
                }
                assert_eq!(f.cards > 0, p.card > 0);
                if f.cards == 10 {
                    assert_eq!(item(&data, p.card).item_kind3, IK3_SOCKETCARD2);
                }
            }
            for level in 70..=120 {
                let same = |a: &[Piece]| {
                    a.iter()
                        .map(|p| (p.item, p.count, p.part))
                        .collect::<Vec<_>>()
                };
                let plain = of(level, &off);
                assert_eq!(
                    same(&plain),
                    same(&of(level, &nobody)),
                    "other items at {level}"
                );
                assert!(
                    plain
                        .iter()
                        .all(|p| p.finish == Finish::default() && p.card == 0)
                );
            }
        }
    }
}

/// From level to level no piece gives less, for the maxed ones neither.
#[test]
fn no_set_is_weaker_at_a_higher_level() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let finery = Finery {
        maxed: 50,
        ..Finery::default()
    };
    // what a card gives, all it gives together
    let card = |id: u32| {
        let mut all = data.item_etc.piercing.iter();
        let of = all.find(|c| c.item == id);
        of.map_or(0, |c| c.params.iter().map(|[_, n]| *n).sum::<i32>())
    };
    let worth = |p: &Piece| {
        let i = item(&data, p.item);
        let f = p.finish;
        // a jewel: the first thing that it gives
        let jewel = match data.accessory.bonus(p.item, usize::from(f.upgrade)) {
            Some(gives) => gives[0][1],
            None if i.ability_max == u32::MAX => i.adj_param_val[0],
            None => 0,
        };
        let upgrade = if jewel > 0 { 0 } else { f.upgrade };
        let gear = if jewel > 0 { 0 } else { score(i) };
        (
            gear,
            jewel,
            upgrade,
            f.element_level,
            i32::from(f.cards) * card(p.card),
        )
    };
    for class in Class::ALL {
        for (index, sex) in (0..12).map(|i| (BotIndex(i), (i % 2) as u8)) {
            let mut last = kit(&data, index, class, sex, 70, &finery);
            for level in 71..=120 {
                let set = kit(&data, index, class, sex, level, &finery);
                for (a, b) in last.iter().zip(&set) {
                    assert_eq!(a.part, b.part);
                    let (x, y) = (worth(a), worth(b));
                    let no_worse =
                        x.0 <= y.0 && x.1 <= y.1 && x.2 <= y.2 && x.3 <= y.3 && x.4 <= y.4;
                    assert!(
                        no_worse,
                        "{class:?} {index:?} of {level}: {x:?} and then {y:?}"
                    );
                }
                last = set;
            }
        }
    }
}
