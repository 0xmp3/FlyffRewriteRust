//! Tests: costumes (#214), with VS19's data: which there are, who wears what, and how a bot gets it on, in a made-up world ([`Mirror`])
//! and on the server. Who wears one at all is a unit test beside the code.
//!
//! The shares are decisions of the project, not of retail.
//!
//! Not covered: how it looks.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common::start;
use crate::supplies::{Bot, Kit, SECOND, line, settle};
use flyff_common::defs::neuz::{
    PARTS_BOOTS, PARTS_CLOTH, PARTS_GLOVE, PARTS_HAT, PARTS_UPPER_BODY,
};
use flyff_rules::consts::NULL_ID;
use flyff_rules::equip_rules::{Wearer, check_equip};
use flyff_rules::item::random_option::RandomOptWord;
use flyff_rules::names::NameLimits;
use ours_actor::Actor;
use ours_bots::body::act::goes_to;
use ours_bots::body::{Body, Out, Parts, Stage};
use ours_bots::brain::fashion::{Fashion, TRIES, Wardrobe, is_dressed, look};
use ours_bots::brain::gear::RESERVE;
use ours_bots::brain::{Hunter, Shared};
use ours_bots::host::BotHost;
use ours_bots::host::config::Config;
use ours_bots::host::run::Hunters;
use ours_bots::host::status::Status;
use ours_bots::types::{
    Action, Actions, BotIndex, Brain, Class, End, Ended, Finery, Finish, Identity, Me, Personality,
    View,
};
use ours_bots::world::grounds::Grounds;
use ours_bots::world::path::Maps;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

/// What the host was started with is what the brains go by, and what the admin panel changes while the bots run.
#[test]
fn the_settings_reach_the_brains() {
    let Some(s) = start() else { return };
    let data = s.handle().data();
    let hunters =
        Hunters::make_with(move || Shared::new(data, Maps::default(), Grounds::default())).unwrap();
    let finery = Finery {
        costumes: false,
        maxed: 33,
        ..Finery::default()
    };
    let config = Config {
        on: true,
        count: 1,
        finery,
        ..Config::default()
    };
    let parts = Parts::of(&s, None);
    let (limits, brains) = (NameLimits::default(), hunters.clone().brains());
    let host = BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap();
    let until = |wanted: Finery| {
        for _ in 0..3000 {
            if hunters.shared().is_some_and(|s| s.finery() == wanted) {
                return;
            }
            s.step(1).unwrap();
            std::thread::sleep(Duration::from_millis(3));
        }
        panic!("{:?}", hunters.shared().map(|s| s.finery()));
    };
    until(finery);
    let status = Status::of(s.home()).expect("it runs");
    let other = Finery {
        costumes_high: 50,
        ..Finery::default()
    };
    status.apply(&Config {
        finery: other,
        ..status.config()
    });
    until(other);
    assert_eq!(status.config().finery, other);
    drop(status);
    host.stop();
}

/// The suit first.
const PARTS: [u32; 4] = [PARTS_CLOTH, PARTS_HAT, PARTS_GLOVE, PARTS_BOOTS];

#[test]
fn the_costumes_of_the_data() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for (sex, sets) in [(0, 53), (1, 61)] {
        let own = Wardrobe::of(&kit.data, sex);
        assert_eq!((own.sets.len(), own.christmas.len()), (sets, 2), "{sex}");
        let wearer = Wearer {
            sex: u32::from(sex),
            job: 0,
            level: 1,
        };
        let is_christmas = |name: &str| name.contains("Santa") || name.contains("Rudolph");
        let check = |item: u32, part: u32| {
            let p = kit.data.item(item).unwrap();
            assert_eq!(p.parts, part, "{}", p.name);
            let may = check_equip(&kit.rules, &wearer, p, RandomOptWord(0), "", false, false);
            assert!(may.is_ok(), "{}", p.name);
            // it shows, and does nothing
            assert!(p.dest_param.iter().all(|d| *d == NULL_ID), "{}", p.name);
            assert!(!p.name.contains("Event") && !p.name.contains("duplicate"));
            p
        };
        for set in own.sets.iter().chain(&own.christmas) {
            for (item, part) in set.iter().zip(PARTS) {
                check(*item, part);
            }
        }
        for set in &own.christmas {
            let name = &kit.data.item(set[0]).unwrap().name;
            assert!(is_christmas(name), "{name}");
        }
        for (all, part) in own.pieces.iter().zip(PARTS) {
            assert!(all.len() > 60, "{part}: {}", all.len());
            for item in all {
                assert!(!is_christmas(&check(*item, part).name));
            }
        }
    }
}

#[test]
fn each_bot_has_its_own_look() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for sex in [0, 1] {
        let own = Wardrobe::of(&kit.data, sex);
        let all: Vec<_> = (0..3000)
            .map(|i| [false, true].map(|december| look(&own, BotIndex(i), december)))
            .collect();
        let is = |sets: &[[u32; 4]], l: &[(u32, u32)]| {
            let items: Vec<u32> = l.iter().map(|(i, _)| *i).collect();
            sets.iter().any(|s| s[..] == items[..])
        };
        let share = |n: usize| n * 100 / all.len();
        let full = all.iter().filter(|[l, _]| is(&own.sets, l)).count();
        assert!((64..=69).contains(&share(full)), "{full} full sets");
        let santas = all.iter().filter(|[_, l]| is(&own.christmas, l)).count();
        assert!((47..=53).contains(&share(santas)), "{santas} for Christmas");
        for [usual, december] in &all {
            // for Christmas only who has something else for each of the parts afterwards
            let changes = usual.len() == 4 && is(&own.christmas, december);
            assert!(usual == december || changes);
            // a suit, and nothing twice on one part
            assert_eq!(usual[0].1, PARTS_CLOTH);
            let parts: BTreeSet<u32> = usual.iter().map(|(_, part)| *part).collect();
            assert_eq!(parts.len(), usual.len());
            let christmas = own.christmas.iter().flatten();
            assert!(christmas.clone().all(|i| usual.iter().all(|(u, _)| u != i)));
        }
        // every set is worn by somebody, and few look the same
        let worn: BTreeSet<_> = all.iter().map(|[l, _]| l).collect();
        assert!(own.sets.iter().all(|s| worn.iter().any(|l| is(&[*s], l))));
        assert!(worn.len() > 900, "{} looks", worn.len());
    }
}

/// Somebody who only sees to its costume, and a server that gives and puts on.
struct Mirror<'a> {
    kit: &'a Kit,
    bot: Bot<'a>,
    fashion: Fashion,
    tick: u64,
    jobs: Vec<(Action, u64)>,
    log: Vec<Action>,
    /// What never comes about.
    fails: fn(&Action) -> bool,
    away: bool,
    december: bool,
    /// It did nothing for its costume at the last tick.
    free: bool,
}

impl<'a> Mirror<'a> {
    /// A Mercenary in its gear whose look is a full set, and another one for Christmas.
    fn new(kit: &'a Kit) -> Self {
        let mut bot = kit.bot(Class::Blade, 30, 30);
        let own = Wardrobe::of(&kit.data, 0);
        let full = |i: &BotIndex| {
            let [a, b] = [false, true].map(|d| look(&own, *i, d));
            a.len() == 4 && a != b
        };
        bot.index = (0..).map(BotIndex).find(full).unwrap();
        Self {
            kit,
            bot,
            fashion: Fashion::default(),
            tick: 1000,
            jobs: Vec::new(),
            log: Vec::new(),
            fails: |_| false,
            away: false,
            december: false,
            free: true,
        }
    }

    fn look(&self) -> Vec<(u32, u32)> {
        let own = Wardrobe::of(&self.kit.data, 0);
        look(&own, self.bot.index, self.december)
    }

    fn does(&mut self, action: Action) -> End {
        let room = self.bot.who().free_slots() > 0;
        match action {
            _ if (self.fails)(&action) => return End::Refused,
            Action::GiveFinished { item, finish, .. } if room => {
                assert_eq!(finish, Finish::default());
                self.bot.add(item, 1);
            }
            Action::Equip { storage_id, part } => {
                let me = &self.bot.me;
                let b = me.bag.iter().find(|b| b.storage_id == storage_id);
                assert_eq!(goes_to(&self.kit.data, me, b.unwrap().item), Some(part));
                let old = me.bag.iter().any(|b| b.part == Some(part));
                assert!(room || !old, "no room for the old one");
                self.bot.wear(storage_id);
            }
            _ => return End::Refused,
        }
        End::Done
    }

    fn run(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.tick += 1;
            let now = self.tick;
            let (over, open): (Vec<_>, Vec<_>) =
                self.jobs.drain(..).partition(|(_, at)| now >= *at);
            self.jobs = open;
            let ended = over.into_iter().map(|(action, _)| Ended {
                action,
                end: self.does(action),
            });
            let ended = ended.collect();
            let view = View {
                tick: now,
                me: self.bot.me.clone(),
                monsters: Vec::new(),
                npcs: Vec::new(),
                players: Vec::new(),
                items: Vec::new(),
                pending: self.jobs.iter().map(|(a, _)| *a).collect(),
                ended,
            };
            let (who, least) = (self.bot.who(), |(least, _)| least);
            let actions = self
                .fashion
                .dress(&view, &who, self.away, self.december, least);
            self.free = actions.is_none();
            for a in actions.iter().flat_map(|a| a.as_slice()) {
                assert!(!view.pending.contains(a));
                self.jobs.push((*a, now + 3));
                self.log.push(*a);
            }
        }
    }

    /// How many pieces it has asked for, and how many it has put on, since the last look.
    fn asked(&mut self) -> (usize, usize) {
        let log = std::mem::take(&mut self.log);
        let gifts = log.iter().filter(|a| gift(a).is_some()).count();
        (gifts, log.len() - gifts)
    }

    fn is_dressed(&self) -> bool {
        self.look().iter().all(|piece| wears(&self.bot.me, *piece))
    }
}

fn gift(a: &Action) -> Option<u32> {
    match a {
        Action::GiveFinished { item, .. } => Some(*item),
        _ => None,
    }
}

fn wears(me: &Me, (item, part): (u32, u32)) -> bool {
    let mut bag = me.bag.iter();
    bag.any(|b| b.item == item && b.part == Some(part))
}

#[test]
fn a_costume_is_given_once_and_changes_only_for_christmas() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut m = Mirror::new(&kit);
    let armour = |m: &Mirror<'_>| {
        let gear = m.bot.me.bag.iter().filter(|b| b.worn);
        let own = gear.filter(|b| !PARTS.contains(&b.part.unwrap()));
        own.map(|b| b.storage_id).collect::<Vec<_>>()
    };
    let gear = armour(&m);
    // none on a trip to town
    m.away = true;
    m.run(60 * SECOND);
    assert_eq!(m.asked(), (0, 0));
    m.away = false;
    // from the first asking until all is on, nothing else has a turn
    m.run(1);
    while !m.is_dressed() {
        m.run(1);
        assert!(m.tick < 1000 + 90 * SECOND, "{:?}", m.log);
        assert!(!m.free || m.is_dressed());
    }
    assert_eq!(m.asked(), (4, 4));
    m.run(600 * SECOND);
    assert!(m.free && m.log.is_empty(), "{:?}", m.log);
    assert_eq!(armour(&m), gear, "its armour came off");
    // it has one of the pieces already, and the bot is a new login
    let (item, part) = m.look()[1];
    m.bot.take(item);
    m.bot.add(m.look()[1].0, 1);
    m.fashion = Fashion::default();
    m.run(60 * SECOND);
    assert!(wears(&m.bot.me, (item, part)));
    assert_eq!(m.asked(), (0, 1));
    // for Christmas and back, three years long: four more pieces in the bag, and never again
    let bag = m.bot.me.bag.len();
    for year in 0..3 {
        for december in [true, false] {
            m.december = december;
            m.run(60 * SECOND);
            assert!(m.is_dressed());
            let new = if year == 0 && december { 4 } else { 0 };
            assert_eq!(m.asked(), (new, 4), "{year}");
            // and it does not sell what it does not wear
            assert_eq!(m.bot.who().junk(&[]), []);
        }
    }
    assert_eq!(m.bot.me.bag.len(), bag + 4);
}

#[test]
fn what_does_not_work_out_is_no_loop() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let tries = TRIES as usize;
    // nothing comes: another piece meanwhile, and a pause before the same one
    let mut m = Mirror::new(&kit);
    m.fails = |a| gift(a).is_some();
    m.run(60 * SECOND);
    assert!(m.free);
    assert_eq!(m.asked(), (4, 0));
    m.run(3600 * SECOND);
    assert_eq!(m.asked(), (4 * (tries - 1), 0));
    // nothing goes on: no second one is asked for
    let mut m = Mirror::new(&kit);
    m.fails = |a| matches!(a, Action::Equip { .. });
    m.run(3600 * SECOND);
    assert!(m.free);
    assert_eq!(m.asked(), (4, 4 * tries));
    // two failed tries to get a piece do not count when it is to be put on: that has as many of its own
    let mut m = Mirror::new(&kit);
    m.fails = |a| gift(a).is_some();
    m.run(400 * SECOND);
    assert_eq!(m.asked(), (4 * 2, 0));
    m.fails = |a| matches!(a, Action::Equip { .. });
    while m.log.iter().filter(|a| gift(a).is_none()).count() < 4 * (tries - 1) {
        m.run(1);
        assert!(m.tick < 1000 + 900 * SECOND, "{:?}", m.log);
    }
    m.run(4);
    m.fails = |_| false;
    m.run(60 * SECOND);
    assert!(m.is_dressed());
}

#[test]
fn a_full_bag_is_no_failed_try_of_a_costume() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let junk = kit.id("II_WEA_SWO_WOODEN");
    let fill = |m: &mut Mirror<'_>, free: usize| {
        while m.bot.who().free_slots() > free {
            m.bot.add(junk, 1);
        }
    };
    let mut m = Mirror::new(&kit);
    fill(&mut m, RESERVE);
    m.run(600 * SECOND);
    assert!(m.free, "it does not get to town");
    assert_eq!(m.asked(), (0, 0));
    // The bag fills up while a piece is on its way, more often than it would try
    for _ in 0..=TRIES {
        m.bot.take(junk);
        m.run(1);
        assert_eq!(m.asked(), (1, 0));
        fill(&mut m, 0);
        m.run(10);
        assert!(m.free);
    }
    m.bot.take(junk);
    m.run(60 * SECOND);
    assert!(m.is_dressed());
    // without room for the old piece the new one waits
    m.december = true;
    let (new, part) = m.look()[0];
    m.bot.add(new, 1);
    fill(&mut m, 0);
    m.run(60 * SECOND);
    assert!(m.free && !wears(&m.bot.me, (new, part)));
    // but a later piece goes onto an empty part, and leaves its slot to the first one
    let hat = m.look()[1];
    let old = m.bot.me.bag.iter().find(|b| b.part == Some(hat.1));
    m.bot.take(old.unwrap().item);
    m.bot.take(junk);
    m.bot.add(hat.0, 1);
    fill(&mut m, 0);
    m.run(60 * SECOND);
    assert!(wears(&m.bot.me, hat) && wears(&m.bot.me, (new, part)));
    m.bot.take(junk);
    m.run(60 * SECOND);
    assert!(m.is_dressed());
}

/// The server never lets it put on a piece that needs no room: it gives up, however full the bag is.
#[test]
fn a_lasting_no_leaves_the_bot_free_with_a_full_bag_too() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    for free in [0, 1] {
        let mut m = Mirror::new(&kit);
        m.fails = |a| matches!(a, Action::Equip { .. });
        m.bot.add(m.look()[0].0, 1);
        while m.bot.who().free_slots() > free {
            m.bot.add(kit.id("II_WEA_SWO_WOODEN"), 1);
        }
        m.run(60 * SECOND);
        assert_eq!(m.asked(), (0, TRIES as usize), "{free} free slots");
        for _ in 0..600 * SECOND {
            m.run(1);
            assert!(m.free, "{free} free slots");
        }
    }
}

/// A whole brain on the real server: a costume over the armour, each piece once, also with a new login in the middle.
#[test]
fn a_bot_is_given_its_costume_by_the_server_and_wears_it() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut a = Actor::spawn(&server, "Dandy").unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let derived = server.handle().derived();
    let join = || {
        let parts =
            Parts::of(&server, derived.bounds.clone()).with_motions(derived.motions.clone());
        let mut body = Body::join(parts, a.account, a.character);
        settle(&server, &mut body);
        body
    };
    let mut body = join();
    line(&server, &mut body, "/lv Mercenary 20");
    // food, so that it has no reason to go to town
    let food = kit.id("II_GEN_FOO_INS_STARCANDY");
    line(&server, &mut body, &format!("/ci {food} 99"));
    // one that is dressed at this level, the same in every month: the test runs in December too
    let own = Wardrobe::of(&kit.data, 0);
    let of = |i: BotIndex| [false, true].map(|d| look(&own, i, d));
    let fits = |i: &BotIndex| {
        let [usual, december] = of(*i);
        is_dressed(*i, 20, &Finery::default()) && usual.len() == 4 && usual == december
    };
    let index = (0..).map(BotIndex).find(fits).unwrap();
    let [look, _] = of(index);
    let who = Identity {
        index,
        name: "Dandy".to_owned(),
        sex: 0,
        personality: Personality::Casual,
        class: Class::Blade,
    };
    let shared = Shared::new(Arc::clone(&kit.data), kit.maps.clone(), Grounds::default());
    let shared = Arc::new(shared.with_shops(kit.shops.clone()));
    let costumes = |on| {
        shared.set_finery(Finery {
            costumes: on,
            ..Finery::default()
        });
    };
    let mut asked = Vec::new();
    // plays until `done`, or for so many seconds
    let mut play = |body: &mut Body, brain: &mut Hunter, s: u64, done: &dyn Fn(&View) -> bool| {
        for _ in 0..s * SECOND {
            server.step(1).unwrap();
            assert_eq!(body.step(), Stage::InWorld);
            let view = body.view().unwrap();
            if view.pending.is_empty() && done(view) {
                return true;
            }
            let actions = brain.step(view);
            let new = actions.as_slice().iter();
            asked.extend(new.filter(|a| !view.pending.contains(a)).filter_map(gift));
            body.act(&actions);
        }
        false
    };
    let worn = |v: &View| look.iter().filter(|p| wears(&v.me, **p)).count();

    // switched off: nothing in a minute, in which it gets its armour
    costumes(false);
    let mut brain = Hunter::new(Arc::clone(&shared), &who, a.character);
    play(&mut body, &mut brain, 60, &|_| false);
    assert_eq!(worn(body.view().unwrap()), 0);
    let armour = |v: &View| {
        let mut bag = v.me.bag.iter();
        let suit = bag.find(|b| b.part == Some(PARTS_UPPER_BODY));
        suit.map(|b| b.item).expect("no armour")
    };
    let suit = armour(body.view().unwrap());
    // on: it logs out when half of it is on
    costumes(true);
    assert!(play(&mut body, &mut brain, 120, &|v| worn(v) == 2));
    body.act(&Actions::none());
    body.leave();
    while body.stage() != Stage::Out(Out::Left) {
        server.step(1).unwrap();
        body.step();
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut body = join();
    let mut brain = Hunter::new(Arc::clone(&shared), &who, a.character);
    assert!(play(&mut body, &mut brain, 120, &|v| worn(v) == 4));
    play(&mut body, &mut brain, 60, &|_| false);
    let view = body.view().unwrap();
    assert_eq!((worn(view), armour(view)), (4, suit));
    let pieces: Vec<u32> = look.iter().map(|(item, _)| *item).collect();
    assert_eq!(asked, pieces, "each once");
}
