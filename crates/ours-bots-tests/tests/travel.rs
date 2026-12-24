//! Tests: journeys to another continent (#184), and the way back to a far ground after a death, with VS19's data.
//!
//! What the shops sell and where it leads is asked of the loaded data. The journey is played by a whole brain in the made-up
//! town of `supplies.rs`, and once on the server. When a bot leaves and where it goes is tested beside the code
//! (`src/brain/travel.rs`), the walks to the grounds in `grounds.rs`.
//!
//! The numbers are decisions of the project (the issue), not of retail. Goals and prices of the Blinkwings are the data's.
//!
//! Not covered: a chaotic bot (its Blinkwing leads elsewhere), monsters on the way, other worlds than Madrigal, journeys of bots
//! above level 60 with a Blinkwing.

#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stderr)]

use crate::common::{start, start_with};
use crate::supplies::{Bot, Kit, Town, line, settle};
use flyff_common::{CharacterId, WorldId};
use flyff_game::world::Continents;
use flyff_game::world::continent::{
    CONT_DARKON12, CONT_FLARIS, CONT_HARMONIN, CONT_RICIS, CONT_SAINTMORNING,
};
use ours_actor::Actor;
use ours_bots::body::{Body, Parts, Stage};
use ours_bots::brain::travel::{BETWEEN, Counts, FULL, wings};
use ours_bots::brain::{Hunter, Shared, StuckKind};
use ours_bots::roster::levels::Start;
use ours_bots::types::{
    Action, Actions, BotIndex, Brain, Class, End, Ended, Ground, Identity, Personality, Place, View,
};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
use std::sync::Arc;

const SECOND: u64 = 15;

fn at(x: f32, z: f32) -> Place {
    let world = WorldId(1);
    Place { world, x, z }
}

/// A field in Flaris, far from the town.
fn field() -> Place {
    at(7600.0, 3700.0)
}

/// A town without maps, so that a walk is a straight line, and all grounds.
fn kit(server: &ours_testkit::TestServer) -> (Kit, Grounds) {
    let mut kit = Kit::new(server);
    let grounds = Grounds::build(&kit.data, &kit.maps, SpawnRates::default());
    kit.maps = Maps::default();
    (kit, grounds)
}

/// A bot of 25 in Flaris with everything it needs, and so much penya.
fn grown(kit: &Kit, gold: u32) -> Bot<'_> {
    let mut bot = kit.bot(Class::Blade, 25, 25).supplied();
    bot.me.gold = gold;
    bot
}

fn ground<'a>(t: &Town<'_>, grounds: &'a Grounds) -> &'a Ground {
    grounds.get(t.brain.ground().unwrap()).unwrap()
}

#[test]
fn the_wings_that_are_sold_lead_to_three_continents() {
    let Some(server) = start() else { return };
    let (kit, grounds) = kit(&server);
    let mut sold: Vec<_> = wings(&kit.data, &kit.shops, field(), 25)
        .iter()
        .map(|w| (w.item, w.cost, grounds.continent(w.to)))
        .collect();
    sold.sort_by_key(|(.., c)| *c);
    let wing = |name: &str| kit.id(&format!("II_SYS_BLI_BLI_{name}"));
    let expected = [
        (wing("FLARIS"), 500, CONT_FLARIS),
        (wing("SAINTMORNING"), 800, CONT_SAINTMORNING),
        (wing("DARKON"), 800, CONT_DARKON12),
    ];
    assert_eq!(sold, expected);
    // none is sold where there is no shop
    let nowhere = Place {
        world: WorldId(9999),
        ..field()
    };
    assert_eq!(wings(&kit.data, &kit.shops, nowhere, 25), []);
}

/// It buys one, uses it in town, and is there. Not even with a full bag and slow trades it is in town for too long.
#[test]
fn it_buys_one_blinkwing_and_uses_it() {
    let Some(server) = start() else { return };
    let (kit, grounds) = kit(&server);
    let wing = kit.id("II_SYS_BLI_BLI_SAINTMORNING");
    for (trade, full) in [(3, false), (3, true), (45, true)] {
        let mut bot = grown(&kit, 100_000);
        while full && bot.who().free_slots() > 3 {
            bot.add(kit.id("II_WEA_SWO_WOODEN"), 1);
        }
        let mut t = Town::new(&kit, bot, grounds.clone());
        t.trade = trade;
        let (mut town, mut ticks) = (0, 0);
        while t.brain.tally().travel.wings == 0 {
            t.tick();
            ticks += 1;
            let far = t.view.me.place.distance(field()).unwrap() > 300.0;
            town += u64::from(far);
            assert!(ticks < 100 * SECOND, "{:?}", t.brain.tally());
        }
        eprintln!("{} s in town, {:?}", town / SECOND, t.brain.tally().town);
        assert!(town < 46 * SECOND, "{town} ticks in town");
        // it flies from there, and does not go back to its field for that
        let back = |p: &Place| p.distance(field()).unwrap() < 300.0;
        assert!(!t.teleports().iter().any(|(_, p)| back(p)));
        let bought = t.log.iter().filter_map(|(_, a)| match a {
            Action::Buy { item, count, .. } if *item == wing => Some(*count),
            _ => None,
        });
        assert_eq!(bought.collect::<Vec<_>>(), [1]);
        assert!(t.view.me.bag.iter().all(|b| b.item != wing), "a spare one");
        let g = ground(&t, &grounds);
        assert_eq!(grounds.continent(g.entry), CONT_SAINTMORNING);
        assert!((23..=26).contains(&g.level), "{g:?}");
        let one = Counts {
            wings: 1,
            ..Counts::default()
        };
        assert_eq!(t.brain.tally().travel, one);
        // the ordinary trips go on as before: out of food, it does not wait five minutes for the next one
        let trips = t.brain.tally().town.trips;
        t.view.me.bag.retain(|b| b.worn);
        t.run(45 * SECOND);
        assert_eq!(t.brain.tally().town.trips, trips + 1);
    }
}

#[test]
fn without_penya_or_a_shop_the_server_moves_it() {
    let Some(server) = start() else { return };
    let (kit, grounds) = kit(&server);
    // with food the Blinkwing is all it has to pay; without, the food comes first
    let candy = kit.id("II_GEN_FOO_INS_STARCANDY");
    let goes = |gold: u32, fed: bool| {
        let mut bot = grown(&kit, gold);
        if !fed {
            bot.me.bag.retain(|b| b.item != candy);
        }
        let mut t = Town::new(&kit, bot, grounds.clone());
        t.run(100 * SECOND);
        assert_eq!(
            grounds.continent(ground(&t, &grounds).entry),
            CONT_SAINTMORNING
        );
        let c = t.brain.tally().travel.clone();
        (c.wings, c.no_penya, c.no_wing)
    };
    assert_eq!(goes(1210, true), (1, 0, 0));
    assert_eq!(goes(1190, true), (0, 1, 0));
    assert_eq!(goes(1210, false), (0, 1, 0));

    // the shop does not sell it after all
    let mut t = Town::new(&kit, grown(&kit, 100_000), grounds.clone());
    t.fails = |a| matches!(a, Action::Buy { count: 1, .. });
    t.run(100 * SECOND);
    let c = &t.brain.tally().travel;
    assert_eq!((c.wings, c.no_wing), (0, 1), "{:?}", t.brain.tally());
    // no Blinkwing leads to Rhisis, where the levels 45 to 50 are
    let mut bot = kit.bot(Class::Blade, 46, 46).supplied();
    bot.me.gold = 1_000_000;
    let mut t = Town::new(&kit, bot, grounds.clone());
    t.run(20 * SECOND);
    let g = ground(&t, &grounds);
    assert_eq!(grounds.continent(g.entry), CONT_RICIS);
    assert_eq!(t.brain.tally().travel.no_wing, 1);
}

/// Dead in town with the Blinkwing in its bag: that journey is over, and the next one takes the Blinkwing it has.
#[test]
fn a_death_in_town_ends_the_journey() {
    let Some(server) = start() else { return };
    let (kit, grounds) = kit(&server);
    let wing = kit.id("II_SYS_BLI_BLI_SAINTMORNING");
    let mut t = Town::new(&kit, grown(&kit, 100_000), grounds.clone());
    let has = |t: &Town<'_>| t.view.me.bag.iter().any(|b| b.item == wing);
    for _ in 0..100 * SECOND {
        t.tick();
        if has(&t) {
            break;
        }
    }
    assert!(has(&t));
    t.view.me.dead = true;
    t.run(15 * SECOND);
    t.view.me.dead = false;
    t.run(2 * SECOND);
    let travel = |t: &Town<'_>| t.brain.tally().travel.clone();
    assert_eq!((travel(&t).failed, travel(&t).wings), (1, 0));
    t.run(BETWEEN - 20 * SECOND);
    assert_eq!(travel(&t).wings, 0, "again at once");
    t.run(60 * SECOND);
    assert_eq!(travel(&t).wings, 1);
    let bought = t
        .log
        .iter()
        .filter(|(_, a)| matches!(a, Action::Buy { item, .. } if *item == wing));
    assert_eq!(bought.count(), 1);
}

/// A bot of 25 in Flaris, on the server: with a real Blinkwing to Saint Morning, and on foot to a ground of its level.
#[test]
fn from_flaris_to_a_ground_in_saint_morning() {
    // (no monsters: they would only take time)
    let Some(server) = start_with(&[("events.respawn", toml::Value::Integer(0))]) else {
        return;
    };
    let kit = Kit::new(&server);
    let derived = server.handle().derived();
    let grounds = Grounds::build(&kit.data, &kit.maps, SpawnRates::default());
    let mut a = Actor::spawn(&server, "Traveller").unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let parts = Parts::of(&server, derived.bounds.clone()).with_motions(derived.motions.clone());
    let mut body = Body::join(parts, a.account, a.character);
    settle(&server, &mut body);
    line(&server, &mut body, "/lv Mercenary 25");
    line(&server, &mut body, "/gg 60000");
    for g in Start::of(&kit.data, BotIndex(0), Class::Blade, 0, 25).gear {
        line(&server, &mut body, &format!("/ci {} {}", g.item, g.count));
    }
    line(&server, &mut body, "/teleport 1 7600 3700");
    let who = Identity {
        index: BotIndex(0),
        name: "Traveller".to_owned(),
        sex: 0,
        personality: Personality::Casual,
        class: Class::Blade,
    };
    let shared = Shared::new(Arc::clone(&kit.data), kit.maps.clone(), grounds);
    let shared = Arc::new(shared.with_shops(kit.shops.clone()));
    let mut brain = Hunter::new(Arc::clone(&shared), &who, a.character);
    let inside = |g: &Ground, p: Place| {
        (g.area.x1..=g.area.x2).contains(&p.x) && (g.area.z1..=g.area.z2).contains(&p.z)
    };
    let mut ticks = 0;
    let ground = loop {
        ticks += 1;
        assert!(
            ticks < 900 * SECOND,
            "{} {:?}",
            brain.doing(),
            brain.tally()
        );
        server.step(1).unwrap();
        assert_eq!(body.step(), Stage::InWorld);
        let view = body.view().unwrap();
        let own = brain.ground().and_then(|i| shared.grounds.get(i));
        let landed = brain.tally().travel.wings > 0;
        if let Some(g) = own.filter(|g| landed && inside(g, view.me.place)) {
            break g.clone();
        }
        let actions: Actions = brain.step(view);
        body.act(&actions);
    };
    eprintln!(
        "{} ({}) after {} s, {:?}",
        ground.name,
        ground.level,
        ticks / SECOND,
        brain.tally()
    );
    assert_eq!(shared.grounds.continent(ground.entry), CONT_SAINTMORNING);
    assert!((23..=26).contains(&ground.level));
    let expected = Counts {
        wings: 1,
        ..Counts::default()
    };
    assert_eq!(brain.tally().travel, expected, "it was moved");
}

fn identity(index: u32, personality: Personality) -> Identity {
    Identity {
        index: BotIndex(index),
        name: "Traveller".to_owned(),
        sex: 0,
        personality,
        class: Class::Blade,
    }
}

/// On the server: a bot hunts on the ground of `monster`, of its level, and dies. It wakes on continent `wakes`, and is back on
/// that ground. Returns how often it found no way, and the ticks it spent looking for one. (Before that it rests in town, for about a
/// minute here, as it has nothing to eat.)
fn dies_and_is_back(monster: &str, wakes: u8) -> Option<(u32, u64)> {
    // (no monsters: they would only take time)
    let server = start_with(&[("events.respawn", toml::Value::Integer(0))])?;
    let kit = Kit::new(&server);
    let derived = server.handle().derived();
    let grounds = Grounds::build(&kit.data, &kit.maps, SpawnRates::default());
    let mut all = grounds.list().iter();
    let own = all
        .position(|g| g.area.world == WorldId(1) && g.name == monster)
        .unwrap();
    // (without shops it does not go to town)
    let shared = Arc::new(Shared::new(
        Arc::clone(&kit.data),
        kit.maps.clone(),
        grounds,
    ));
    let g = shared.grounds.get(own).unwrap();
    let mut a = Actor::spawn(&server, "Traveller").unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let mut body = Body::join(
        Parts::of(&server, derived.bounds.clone()),
        a.account,
        a.character,
    );
    settle(&server, &mut body);
    line(&server, &mut body, &format!("/lv Blade {}", g.level));
    let to = shared.grounds.arrival(&shared.maps, own, BotIndex(0));
    let put = format!("/teleport 1 {} {}", to.x, to.z);
    line(&server, &mut body, &put);
    let who = identity(0, Personality::Casual);
    let mut brain = Hunter::new(Arc::clone(&shared), &who, a.character).at_home(own);
    let mut tick = |body: &mut Body| {
        server.step(1).unwrap();
        assert_eq!(body.step(), Stage::InWorld);
        let actions: Actions = brain.step(body.view().unwrap());
        body.act(&actions);
        (brain.ground(), brain.tally().clone(), brain.doing())
    };
    // a new bot of this level has points and skills to spend, and is given its gear
    let (mut ready, mut before) = (0, 0);
    while ready < 5 * SECOND {
        let (.., doing) = tick(&mut body);
        ready = if doing == "hunt" { ready + 1 } else { 0 };
        before += 1;
        assert!(before < 200 * SECOND, "{doing}");
    }
    line(&server, &mut body, "/kill Traveller");
    let mut ticks = 0;
    let mut woke = None;
    let mut looked = 0;
    loop {
        ticks += 1;
        let (ground, tally, doing) = tick(&mut body);
        assert!(ticks < 200 * SECOND, "{tally:?}");
        let me = &body.view().unwrap().me;
        let far = me.place.distance(g.entry).unwrap();
        if woke.is_none() && !me.dead && tally.deaths == 1 && far > 300.0 {
            assert_eq!(shared.grounds.continent(me.place), wakes, "{:?}", me.place);
            woke = Some(ticks);
        }
        looked += u64::from(woke.is_some() && doing == "hunt");
        if let Some(woke) = woke
            && far < 10.0
        {
            tick(&mut body);
            assert_eq!(ground, Some(own), "{tally:?}");
            let back = Counts {
                back: 1,
                ..Counts::default()
            };
            assert_eq!(tally.travel, back);
            let no_way = tally.stuck.get(&StuckKind::NoWay).copied().unwrap_or(0);
            let seconds = (ticks - woke) / SECOND;
            eprintln!(
                "{monster}: back after {seconds} s, {no_way} ways not found, looked for {looked} ticks"
            );
            return Some((no_way, looked));
        }
    }
}

/// Whoever wakes on the continent of its ground walks: so the towns where the dead wake have to lie on their continents. Rhisis has
/// none (and Darkon 3, below).
#[test]
fn the_dead_wake_on_their_own_continent_or_the_next() {
    let Some(server) = start() else { return };
    let (_, grounds) = kit(&server);
    let wakes = |c| {
        let p = Continents::revival_pos(c);
        grounds.continent(at(p.x, p.z))
    };
    for c in [CONT_FLARIS, CONT_SAINTMORNING, CONT_DARKON12] {
        assert_eq!(wakes(c), c);
    }
    assert_eq!(wakes(CONT_RICIS), CONT_SAINTMORNING);
}

/// Darkon 3 has no place where the dead wake: they do in Darken, on the next continent. There are grounds for level 72 too.
#[test]
fn who_dies_on_darkon_3_is_back_at_once() {
    let Some(looked) = dies_and_is_back("Small Boo", CONT_DARKON12) else {
        return;
    };
    assert_eq!(looked, (0, 0), "it tried to walk");
}

/// The Araknoids are 3.2 km from Shaduwar's town, too far for one search. After one try, two looks of 20 s, it is put there.
#[test]
fn who_dies_far_out_on_shaduwar_is_back_after_one_try() {
    let Some((no_way, looked)) = dies_and_is_back("Araknoid", CONT_HARMONIN) else {
        return;
    };
    assert_eq!(no_way, 1);
    assert!(looked <= 45 * SECOND, "{looked} ticks");
}

/// Above level 120 there are grounds for masters and heroes only. With all of Madrigal's grounds no other bot takes one: not when
/// Shaduwar has room, and not when it is full for longer than a bot waits.
#[test]
fn nobody_up_to_120_goes_to_a_ground_above_it() {
    let Some(server) = start() else { return };
    let (kit, grounds) = kit(&server);
    let levels = |low, high| {
        let all = grounds.list().iter().enumerate();
        all.filter(move |(_, g)| g.area.world == WorldId(1) && (low..=high).contains(&g.level))
    };
    // so there is something to keep them from, and none of 120
    assert!(levels(121, 200).count() > 50);
    assert_eq!(levels(120, 120).count(), 0);
    let town = at(5946.0, 5406.0);
    assert_eq!(grounds.continent(town), CONT_HARMONIN);
    let shared = Shared::new(Arc::clone(&kit.data), Maps::default(), grounds.clone());
    let shared = Arc::new(shared);
    let mut index = 0;
    let mut run = |level: u32, how: Personality, ticks: u64| {
        index += 1;
        let who = identity(index, how);
        let mut brain = Hunter::new(Arc::clone(&shared), &who, CharacterId(index));
        let mut me = kit.bot(Class::Blade, level, 60).me;
        me.place = town;
        let mut view = View {
            tick: 100,
            me,
            monsters: Vec::new(),
            npcs: Vec::new(),
            players: Vec::new(),
            items: Vec::new(),
            pending: Vec::new(),
            ended: Vec::new(),
        };
        let mut had = Vec::new();
        for _ in 0..ticks {
            view.tick += 1;
            let actions = brain.step(&view);
            let ended = actions.as_slice().iter().map(|a| {
                match *a {
                    Action::Teleport(to) => view.me.place = to,
                    Action::Walk { x, z } => view.me.place = at(x, z),
                    _ => {}
                }
                Ended {
                    action: *a,
                    end: End::Done,
                }
            });
            view.ended = ended.collect();
            let level = brain.ground().map(|i| grounds.get(i).unwrap().level);
            if had.last() != Some(&level) {
                had.push(level);
            }
        }
        (had, brain.tally().travel.clone())
    };
    let all = [Personality::Noob, Personality::Casual, Personality::Pro];
    for (how, level) in all
        .into_iter()
        .flat_map(|p| (117..=120).map(move |l| (p, l)))
    {
        let (had, travel) = run(level, how, 60 * SECOND);
        eprintln!("{how:?} of {level}: {had:?}");
        let own = had.last().unwrap().expect("a ground");
        assert!(
            (level - 3..=119).contains(&own),
            "{how:?} of {level}: {had:?}"
        );
        assert!(level < 120 || own == 119, "{how:?} of {level}: {had:?}");
        assert!(had.iter().flatten().all(|l| *l <= 119), "{had:?}");
        assert_eq!(travel, Counts::default());
    }
    // every place on Shaduwar is taken
    let mut others = Vec::new();
    for (i, g) in levels(1, 119).filter(|(_, g)| grounds.continent(g.entry) == CONT_HARMONIN) {
        for _ in 0..g.room {
            let n = 1000 + u32::try_from(others.len()).unwrap();
            let who = identity(n, Personality::Casual);
            others.push(Hunter::new(Arc::clone(&shared), &who, CharacterId(n)).at_home(i));
        }
    }
    for (how, level) in all
        .into_iter()
        .flat_map(|p| (117..=120).map(move |l| (p, l)))
    {
        let (had, travel) = run(level, how, FULL + 60 * SECOND);
        let nothing = (vec![None], Counts::default());
        assert_eq!((had, travel), nothing, "{how:?} of {level}");
    }
}
