//! Hunting grounds and routes on VS19 data (#161).
//!
//! **Expectations.** The known grounds are read off VS19's `World/WdMadrigal/WdMadrigal.rgn` (the `respawn7` lines) and
//! `propMover.txt` by hand. The supply is compared with upstream's own refill decision (`respawn::plan_refill`), played
//! through second by second. Routes are walked by an ordinary player on the server, which stops at whatever it collides
//! with: a route that only looks open on the map fails there.
//!
//! **Above level 60** a ground is walked to from the nearest one before it on the road from where the dead revive: so there is
//! a way on foot from there to all of them, piece by piece. In one go it is too far for a bot: a way from Darken to
//! 72 of the 93 grounds of Darkon 3, and from Shaduwar's town to 12 of its 24, takes longer to find than it looks (measured by
//! hand for PR 217 and its review). After a death there the server puts it back on its ground (`travel.rs`).
//!
//! Not covered: respawn lines with a time of day (VS19 has none for monsters), doors and other controls, grounds above level 119,
//! roads through towns.

#![allow(clippy::print_stdout)] // the table of grounds and the timings

use crate::{common, supplies};
use flyff_common::defs::define::RA_TOWN;
use flyff_common::math::Vec3;
use flyff_common::{CharacterId, WorldId, defs::attribute};
use flyff_data::GameData;
use flyff_game::world::Continents;
use flyff_game::world::continent::{
    CONT_DARKON3, CONT_DARKON12, CONT_FLARIS, CONT_HARMONIN, CONT_SAINTMORNING,
};
use flyff_game::world::object::ObjKind;
use flyff_game::world::respawn::{RespawnProto, RespawnState, plan_refill};
use ours_actor::systems::{gm, movement};
use ours_actor::{Actor, Failure};
use ours_bots::body::{Body, Parts};
use ours_bots::brain::{Hunter, Shared};
use ours_bots::types::{
    Action, Area, BotIndex, Brain, Class, Ground, Identity, Personality, Place,
};
use ours_bots::world::grounds::{Crowd, Grounds, PLAYER_WEIGHT, SpawnRates, Want, supply};
use ours_bots::world::path::{Maps, NoRoute};
use ours_testkit::TestServer;
use std::sync::Arc;
use std::time::Instant;

/// Flaris' lodestar: where new and revived characters stand (`region3`, key "flaris").
const LODESTAR: (f32, f32) = (6968.0, 3328.0);

fn at(x: f32, z: f32) -> Place {
    let world = WorldId(1);
    Place { world, x, z }
}

fn lodestar() -> Place {
    at(LODESTAR.0, LODESTAR.1)
}

fn must<T>(r: Result<T, Failure>) -> T {
    r.unwrap_or_else(|f| panic!("{f}"))
}

fn maps(server: &TestServer) -> Maps {
    let handle = server.handle();
    Maps::new(handle.derived().collision.clone(), &handle.data())
}

fn grounds(server: &TestServer) -> Grounds {
    Grounds::build(
        &server.handle().data(),
        &maps(server),
        SpawnRates::default(),
    )
}

/// Madrigal's grounds for the first version's bots.
fn low(grounds: &Grounds) -> impl Iterator<Item = (usize, &Ground)> {
    grounds
        .list()
        .iter()
        .enumerate()
        .filter(|(_, g)| g.area.world == WorldId(1) && g.level <= 14)
}

fn inside(a: &Area, p: Place) -> bool {
    a.world == p.world && a.x1 <= p.x && p.x <= a.x2 && a.z1 <= p.z && p.z <= a.z2
}

fn length(from: Place, legs: &[Place]) -> f32 {
    let mut at = from;
    let mut sum = 0.0;
    for leg in legs {
        sum += at.distance(*leg).expect("one world");
        at = *leg;
    }
    sum
}

/// A server without monsters: nothing disturbs a walk.
fn empty_world() -> Option<TestServer> {
    common::start_with(&[("events.respawn", toml::Value::Integer(0))])
}

fn put(a: &mut Actor<'_>, x: f32, z: f32) {
    must(gm::line(a, &format!("/teleport 1 {x} {z}")));
    must(a.wait_ticks(8));
}

/// Where the walker is, and its height.
fn stands(a: &mut Actor<'_>) -> (Place, f32) {
    let [x, y, z] = must(movement::position(a));
    (at(x, z), y)
}

/// Walks the legs one by one; `Err`: where it got stuck.
fn walk(a: &mut Actor<'_>, legs: &[Place]) -> Result<(), String> {
    for (i, leg) in legs.iter().enumerate() {
        movement::walk_to(a, leg.x, leg.z)
            .map_err(|f| format!("leg {} of {}: {}", i + 1, legs.len(), f.why))?;
    }
    Ok(())
}

#[test]
fn flaris_has_grounds_for_levels_1_to_14() {
    let Some(server) = common::start() else {
        return;
    };
    let t = Instant::now();
    let grounds = grounds(&server);
    println!("{} grounds in {:?}", grounds.list().len(), t.elapsed());
    println!("| Level | Monster | Attacks first | Monsters a minute | Room | Area (x, z) |");
    println!("| --- | --- | --- | --- | --- | --- |");
    for (_, g) in low(&grounds) {
        let (first, a) = (if g.aggressive { "yes" } else { "no" }, g.area);
        println!(
            "| {} | {} | {first} | {:.0} | {} | {}..{}, {}..{} |",
            g.level, g.name, g.supply, g.room, a.x1, a.x2, a.z1, a.z2
        );
    }

    // name, level, a point of one of its lines, attacks first, monsters of the lines that make up the ground
    for (name, level, x, z, first, count) in [
        ("Small Aibatt", 1, 6839.0, 3329.0, false, 18),
        ("Captain Aibatt", 2, 7062.0, 3496.0, false, 18),
        ("Small Mushpang", 3, 7112.0, 3483.0, false, 34),
        ("Captain Mushpang", 4, 7155.0, 3571.0, false, 24),
        ("Burudeng", 5, 6870.0, 3554.0, false, 15),
        ("Captain Burudeng", 6, 6670.0, 3582.0, false, 15),
        ("Pukepuke", 7, 7021.0, 3726.0, true, 16),
        ("Peakyturtle", 8, 6584.0, 3643.0, true, 10),
        ("Demian", 9, 7341.0, 3624.0, true, 8),
        ("Bad Demian", 10, 7381.0, 3602.0, true, 8),
        ("Doridoma", 11, 6856.0, 3785.0, true, 16),
        ("Captain Doridoma", 12, 6863.0, 3836.0, true, 16),
        ("Lawolf", 13, 7112.0, 3889.0, true, 16),
        ("Grownup Lawolf", 14, 7048.0, 4040.0, true, 8),
    ] {
        let there: Vec<_> = low(&grounds)
            .map(|(_, g)| g)
            .filter(|g| g.name == name && inside(&g.area, at(x, z)))
            .collect();
        let [g] = there.as_slice() else {
            panic!("{name} at ({x}, {z}): {} grounds, not one", there.len());
        };
        assert_eq!((g.level, g.aggressive), (level, first), "{name}");
        // 60 s in the data for levels 1, 2, 8; 55 s for the others
        let time = if matches!(level, 1 | 2 | 8) { 60 } else { 55 };
        // (an odd half of a line is lost to rounding down: up to 2 % here)
        let whole = supply(count, time);
        assert!(
            (g.supply / whole - 1.0).abs() < 0.03,
            "{name}: supply {} instead of {whole}",
            g.supply
        );
        // one bot kills 6 a minute; never more than 15 bots
        let room = ((g.supply / 6.0).round() as u32).min(15);
        assert_eq!(g.room, room, "{name}");
    }

    let data = server.handle().data();
    for g in grounds.list() {
        let m = data.mover(g.monster).expect("its monster");
        assert!(
            m.killable != 0 && m.flying == 0 && (1..=200).contains(&m.level),
            "no prey: {g:?}"
        );
        assert!((1..=15).contains(&g.room), "{g:?}");
        assert!(inside(&g.area, g.entry), "{g:?}");
        let (w, h) = (g.area.x2 - g.area.x1, g.area.z2 - g.area.z1);
        let one_line = data.worlds.folders.values().any(|f| {
            f.respawns
                .iter()
                .any(|r| r.index == g.monster && (r.rect[2] - r.rect[0]).abs() as f32 == w)
        });
        assert!((w <= 160.0 && h <= 160.0) || one_line, "too large: {g:?}");
    }
    // two Small Peakyturtles between the Pukepukes: too few
    let few = at(6957.0, 3707.0);
    assert!(
        grounds
            .list()
            .iter()
            .all(|g| g.name != "Small Peakyturtle" || !inside(&g.area, few))
    );
    no_boss_and_no_lone_monster(&data, &grounds);
}

#[test]
fn no_ground_covers_a_town_or_a_portal() {
    let Some(server) = common::start() else {
        return;
    };
    let data = server.handle().data();
    let grounds = grounds(&server);
    let (mut towns, mut portals) = (0, 0);
    for folder in data.worlds.folders.values() {
        for r in &folder.regions {
            let (town, portal) = (r.attribute & RA_TOWN != 0, r.tele_world != 0);
            if !town && !portal {
                continue;
            }
            towns += u32::from(town);
            portals += u32::from(portal);
            let [x1, z1, x2, z2] = r.rect.map(|v| v as f32);
            for g in grounds.list() {
                let a = &g.area;
                let apart = a.x2 < x1 || x2 < a.x1 || a.z2 < z1 || z2 < a.z1;
                assert!(
                    apart || !folder.world_ids.contains(&a.world.0),
                    "{} covers the town or portal {:?}: {a:?}",
                    g.name,
                    r.rect
                );
            }
        }
    }
    assert!(
        towns >= 3 && portals >= 7,
        "only {towns} town regions and {portals} portals: nothing was checked"
    );
    assert!(
        grounds.list().iter().all(|g| !inside(&g.area, lodestar())),
        "a ground at the lodestar"
    );
}

/// What VS19's data does not hold, on a changed copy: a spawn in a town, a town between two spawns, prey that cannot be
/// killed; and a server with ten times the monsters, on which a boss or a lone quest monster is still no prey.
#[test]
fn changed_data_changes_the_grounds() {
    let Some(server) = common::start() else {
        return;
    };
    let real = server.handle().data();
    let build = |data: &GameData, increased_spawn| {
        let rates = SpawnRates {
            increased_spawn,
            ..SpawnRates::default()
        };
        // without maps: only the spawn data counts here
        Grounds::build(data, &Maps::default(), rates)
    };
    let find = |grounds: &Grounds, name: &str, p: Place| {
        let mut all = grounds.list().iter();
        all.find(|g| g.name == name && inside(&g.area, p)).cloned()
    };
    // a ground of two lines of 8, x 6832..6880 and 6880..6928
    let (west, east) = (at(6856.0, 3785.0), at(6904.0, 3805.0));
    let usual = find(&build(&real, 1.0), "Doridoma", west).expect("Doridomas");
    assert!(inside(&usual.area, east));

    let with_town = |rect: [i32; 4]| {
        let mut data = GameData::clone(&real);
        let madrigal = data.worlds.folders.get_mut("wdmadrigal").expect("Madrigal");
        let town = madrigal
            .regions
            .iter_mut()
            .find(|r| r.attribute & RA_TOWN != 0)
            .expect("a town");
        town.rect = rect;
        build(&data, 1.0)
    };
    // a town in the corner of the western line: that line is gone, the other one stays
    let grounds = with_town([6820, 3750, 6840, 3770]);
    assert_eq!(find(&grounds, "Doridoma", west), None);
    let rest = find(&grounds, "Doridoma", east).expect("the eastern line");
    assert!(rest.supply < usual.supply * 0.6);
    // a town beside both lines, but inside the box around them: both stay, apart
    let grounds = with_town([6840, 3815, 6870, 3825]);
    let w = find(&grounds, "Doridoma", west).expect("the western line");
    let e = find(&grounds, "Doridoma", east).expect("the eastern line");
    assert_ne!(w.area, e.area, "joined over a town");

    let mut data = GameData::clone(&real);
    data.movers.get_mut(usual.monster).expect("it").killable = 0;
    assert_eq!(find(&build(&data, 1.0), "Doridoma", west), None);

    for class in [
        attribute::RANK_BOSS,
        attribute::RANK_MIDBOSS,
        attribute::RANK_SUPER,
        attribute::RANK_GUARD,
        attribute::RANK_MATERIAL,
    ] {
        let mut data = GameData::clone(&real);
        data.movers.get_mut(usual.monster).expect("it").class = class;
        let ground = find(&build(&data, 1.0), "Doridoma", west);
        assert_eq!(ground, None, "of class {class}");
    }

    let crowded = build(&real, 10.0);
    let more = find(&crowded, "Doridoma", west).expect("Doridomas");
    assert!(more.supply > usual.supply * 9.0 && more.room == 15);
    no_boss_and_no_lone_monster(&real, &crowded);
}

fn no_boss_and_no_lone_monster(data: &GameData, grounds: &Grounds) {
    for g in grounds.list() {
        let class = data.mover(g.monster).expect("its monster").class;
        assert!(
            matches!(
                class,
                attribute::RANK_LOW | attribute::RANK_NORMAL | attribute::RANK_CAPTAIN
            ),
            "a boss, guard or collectors' prey: {g:?}"
        );
    }
    // one of each alone in the field, for quests
    for lone in ["Babari", "Chaner", "Seido", "Shuraiture"] {
        assert!(
            data.worlds
                .folders
                .values()
                .flat_map(|f| &f.respawns)
                .any(|r| data.mover(r.index).is_some_and(|m| m.name == lone)),
            "{lone} spawns nowhere"
        );
        assert!(
            grounds.list().iter().all(|g| g.name != lone),
            "{lone} has a ground"
        );
    }
}

/// [`supply`] against upstream's refills: a line that is always hunted bare, for a week.
#[test]
fn the_supply_is_what_the_server_refills() {
    // count and time as in the data: the common lines, an odd count, a slow one
    for (count, time_s) in [(8, 55), (18, 60), (10, 60), (5, 90), (3, 2100)] {
        let proto = RespawnProto {
            // the first line of Madrigal has its own branch
            gm_index: 1,
            kind: ObjKind::Mover,
            index: 0,
            // upstream's `build_proto`: 0.7 of the time, then half of it
            base_time: (f64::from(time_s) * 0.7) as u16 / 2,
            max_count: count,
            giant: false,
            fixed: false,
            max_attack: 0,
            rect: [0; 4],
            vpos: Vec3::ZERO,
            y_base: 0.0,
            day: (1, 30),
            hour: (1, 24),
            item_count: (0, 0),
            ai_state: 0,
            angle: 0.0,
            patrol: None,
            patrol_cycle: false,
            ctrl: None,
            flying: false,
            points: Box::new([(0, 0); 100]),
        };
        let mut state = RespawnState::default();
        let (mut born, mut checks) = (0, 0);
        let seconds = 7 * 24 * 3600;
        for _ in 0..seconds {
            state.countdown -= 1;
            if state.countdown >= 0 {
                continue;
            }
            // every roll equally often, in a mixed order (37 and 100 have no common divisor)
            let roll = 50 + checks * 37 % 100;
            checks += 1;
            // nothing is alive: all of it was hunted
            let refill = plan_refill(&proto, &state, WorldId(1), roll);
            state.countdown = refill.countdown;
            state.half = refill.half;
            born += refill.dead.max(0);
        }
        let real = born as f32 * 60.0 / seconds as f32;
        let ours = supply(count, time_s);
        assert!(
            (ours / real - 1.0).abs() < 0.02,
            "{count} monsters, {time_s} s: {ours} a minute, the server refills {real}"
        );
    }
}

#[test]
fn a_bot_gets_a_ground_with_room_for_its_level() {
    let Some(server) = common::start() else {
        return;
    };
    let grounds = grounds(&server);
    let nobody = Crowd::default();
    let want = |level: u32| Want {
        from: lodestar(),
        level,
        likes: level,
        takes: level.saturating_sub(2)..=level + 1,
        bold: false,
        at: None,
        skip: Vec::new(),
    };
    let level_of = |i: usize| grounds.get(i).expect("a ground").level;

    for level in 1..=14 {
        let i = grounds.pick(&want(level), &nobody).expect("a ground");
        let g = grounds.get(i).expect("a ground");
        println!("level {level}: {} ({})", g.name, g.level);
        // Flaris has a monster of every level from 1 to 14, none of them two levels' worth of walking away
        assert!(level.abs_diff(g.level) <= 1, "level {level}: {g:?}");
        assert!(!g.aggressive || g.level <= level, "level {level}: {g:?}");
    }

    // full: the next best one, and none at all when every one is full
    let first = grounds.pick(&want(3), &nobody).expect("a ground");
    let room = grounds.get(first).expect("a ground").room;
    let mut crowd = Crowd::default();
    for _ in 1..room {
        crowd.add_bot(first);
    }
    assert_eq!(
        grounds.pick(&want(3), &crowd),
        Some(first),
        "the last place"
    );
    crowd.add_bot(first);
    let second = grounds.pick(&want(3), &crowd).expect("another ground");
    assert_ne!(second, first, "a full ground was picked");
    // a bot that hunts there already is not in its own way
    let stays = Want {
        at: Some(first),
        ..want(3)
    };
    assert_eq!(grounds.pick(&stays, &crowd), Some(first), "its own place");
    let mut full = Crowd::default();
    for (i, g) in grounds.list().iter().enumerate() {
        for _ in 0..g.room {
            full.add_bot(i);
        }
    }
    assert_eq!(grounds.pick(&want(3), &full), None, "everything is full");

    // no way there: never the same ground again, down to none
    let mut on = want(3);
    let mut tried = Vec::new();
    while let Some(i) = grounds.pick(&on, &nobody) {
        assert!(!tried.contains(&i), "ground {i} again after {tried:?}");
        tried.push(i);
        on.skip.push(i);
    }
    // all of its levels, 1 to 4: 19 + 9 + 2 + 1 in Flaris
    assert_eq!((tried[0], tried.len()), (first, 31));

    // a real player takes the room of two bots
    let there = grounds.get(first).expect("a ground").entry;
    let mut crowd = Crowd::default();
    crowd.add_player(&grounds, there);
    assert_eq!(
        (PLAYER_WEIGHT, crowd.taken(first), crowd.bots(first)),
        (2, 2, 0)
    );
    for _ in 2..room {
        crowd.add_bot(first);
    }
    assert!(
        !grounds.has_room(first, None, &crowd),
        "a player and {room} - 2 bots"
    );
    // nobody hunts at the lodestar
    let mut crowd = Crowd::default();
    crowd.add_player(&grounds, lodestar());
    assert!((0..grounds.list().len()).all(|i| crowd.taken(i) == 0));

    // where a bot hunts already goes before an empty ground that is nearer and suits better
    let other = low(&grounds)
        .find(|(i, g)| *i != first && g.level == 2)
        .map(|(i, _)| i)
        .expect("a ground of level 2");
    let mut crowd = Crowd::default();
    crowd.add_bot(other);
    assert_eq!(grounds.pick(&want(3), &crowd), Some(other), "bots together");
    // a real player there does not draw bots
    let mut crowd = Crowd::default();
    crowd.add_player(&grounds, grounds.get(other).expect("a ground").entry);
    assert_eq!(grounds.pick(&want(3), &crowd), Some(first), "a lone player");

    // above its level only the bold take monsters that attack first: Pukepukes (7) do, nothing below does
    let mut up = Want {
        takes: 7..=7,
        likes: 7,
        ..want(6)
    };
    assert_eq!(grounds.pick(&up, &nobody), None, "not bold");
    up.bold = true;
    let i = grounds.pick(&up, &nobody).expect("bold");
    assert_eq!(level_of(i), 7);

    // no ground of another continent, however well it suits
    let borders = Continents::from_registry(&server.handle().data().worlds);
    let continent = |p: Place| borders.continent_at(Vec3::new(p.x, 0.0, p.z));
    let saint_morning = at(8470.0, 3635.0);
    assert_ne!(continent(lodestar()), continent(saint_morning));
    let mut better_abroad = 0;
    for likes in 1..=100 {
        let [here, abroad] = [lodestar(), saint_morning].map(|from| {
            let far = Want {
                from,
                takes: 1..=200,
                likes,
                bold: true,
                ..want(likes)
            };
            let i = grounds.pick(&far, &nobody).expect("a ground");
            let g = grounds.get(i).expect("a ground");
            assert_eq!(continent(g.entry), continent(from), "level {likes}: {g:?}");
            g.level.abs_diff(likes)
        });
        better_abroad += u32::from(abroad + 10 < here);
    }
    assert!(
        better_abroad > 0,
        "nothing abroad suits better: no temptation"
    );
}

/// From the lodestar in 16 directions, 40 m: a walker that runs into something finds the way round from where it stands
/// pressed against it, and gets there.
#[test]
fn a_route_leads_around_a_fence() {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let mut a = must(Actor::spawn(&server, "Walker"));
    let (mut blocked, mut around) = (0, 0);
    for k in 0..16 {
        put(&mut a, LODESTAR.0, LODESTAR.1);
        let turn = k as f32 / 16.0 * std::f32::consts::TAU;
        let goal = at(
            (LODESTAR.0 + turn.cos() * 40.0).round(),
            (LODESTAR.1 + turn.sin() * 40.0).round(),
        );
        if movement::walk_to(&mut a, goal.x, goal.z).is_ok() {
            continue;
        }
        blocked += 1;
        let (from, y) = stands(&mut a);
        match maps.route(from, y, goal) {
            Ok(legs) => {
                println!("{goal:?}: {:.0} m around", length(from, &legs));
                assert!(legs.len() > 1, "{goal:?}: a straight line is blocked");
                assert_eq!(legs.last(), Some(&goal));
                walk(&mut a, &legs)
                    .unwrap_or_else(|why| panic!("{goal:?} from {from:?}: {why}: {legs:?}"));
                around += 1;
            }
            // some of the 16 are inside a house; no other answer will do
            Err(why) => assert_eq!(why, NoRoute::Closed, "{goal:?}"),
        }
    }
    println!("{blocked} of 16 blocked, {around} walked around");
    assert!(blocked >= 12, "only {blocked} blocked: nothing was checked");
    assert!(around >= 11, "only {around} of {blocked} walked around");
    // right behind the wall, less than a step of the grid away
    put(&mut a, LODESTAR.0, LODESTAR.1);
    assert!(movement::walk_to(&mut a, 6996.0, 3356.0).is_err());
    let (from, y) = stands(&mut a);
    let goal = at(from.x + 0.8, from.z + 0.8);
    let legs = maps.route(from, y, goal).expect("a way round");
    assert!(length(from, &legs) > 20.0, "through the wall: {legs:?}");
    walk(&mut a, &legs).unwrap_or_else(|why| panic!("{why}: {legs:?}"));
}

/// To spots on three grounds that a walker gets to from one side only, past a stone or a fence right beside them.
#[test]
fn a_route_leads_to_a_spot_beside_a_stone() {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let mut a = must(Actor::spawn(&server, "Walker"));
    for (from, goal) in [
        (at(7206.0, 3626.0), at(7215.5, 3638.3)),
        (at(8248.0, 2776.0), at(8223.6, 2746.4)),
        (at(8323.5, 1906.0), at(8308.5, 1948.8)),
    ] {
        put(&mut a, from.x, from.z);
        let (from, y) = stands(&mut a);
        let legs = maps.route(from, y, goal);
        let legs = legs.unwrap_or_else(|why| panic!("no route to {goal:?}: {why:?}"));
        walk(&mut a, &legs).unwrap_or_else(|why| panic!("{why}: {legs:?}"));
    }
}

/// Across each of Madrigal's portals from 8 sides, 15 m before it to 15 m behind it: the route goes round, and a walker on
/// it stays in Madrigal. (Most portals fill the mouth of a cave: there is no way round those.)
#[test]
fn a_route_leads_around_a_portal() {
    let Some(server) = empty_world() else {
        return;
    };
    let data = server.handle().data();
    let collision = server.handle().derived().collision.clone();
    let maps = maps(&server);
    // no data, no portals
    let blind = Maps::new(collision.clone(), &GameData::default());
    let madrigal = collision.expect("the maps");
    let madrigal = madrigal.world(1).expect("Madrigal");
    let mut a = must(Actor::spawn(&server, "Walker"));
    let (mut through, mut around) = (0, 0);
    for r in &data.worlds.folders["wdmadrigal"].regions {
        if r.tele_world == 0 {
            continue;
        }
        let [x1, z1, x2, z2] = r.rect.map(|v| v as f32);
        let crosses = |from: Place, legs: &[Place]| {
            let mut last = from;
            legs.iter().any(|leg| {
                let (a, b) = (last, *leg);
                last = b;
                (0..=100).any(|i| {
                    let k = i as f32 / 100.0;
                    let (x, z) = (a.x + (b.x - a.x) * k, a.z + (b.z - a.z) * k);
                    x1 <= x && x <= x2 && z1 <= z && z <= z2
                })
            })
        };
        let (mx, mz) = ((x1 + x2) * 0.5, (z1 + z2) * 0.5);
        for k in 0..8 {
            let (dz, dx) = (k as f32 / 8.0 * std::f32::consts::TAU).sin_cos();
            let from = at(mx + dx * 15.0, mz + dz * 15.0);
            let goal = at(mx - dx * 15.0, mz - dz * 15.0);
            let y = madrigal.land_height(from.x, from.z);
            if !blind.route(from, y, goal).is_ok_and(|l| crosses(from, &l)) {
                continue;
            }
            through += 1;
            let Ok(legs) = maps.route(from, y, goal) else {
                continue;
            };
            assert!(!crosses(from, &legs), "into {:?}: {legs:?}", r.rect);
            around += 1;
            put(&mut a, from.x, from.z);
            walk(&mut a, &legs).unwrap_or_else(|why| panic!("{why}: {legs:?}"));
            let me = a.obj_id;
            assert_eq!(must(a.inspect_object(me)).world, 1, "around {:?}", r.rect);
        }
    }
    println!("{through} ways through a portal, {around} around it");
    assert!(
        through >= 5 && around >= 2,
        "{through} and {around}: nothing was checked"
    );
}

/// Up onto the plateau north of the Lawolfs: straight on is a slope of 60 m over 30 m, too steep to climb.
#[test]
fn a_route_leads_around_a_steep_slope() {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let mut a = must(Actor::spawn(&server, "Walker"));
    let goal = at(7175.0, 4076.0);
    put(&mut a, 7130.0, 4076.0);
    let (from, y) = stands(&mut a);
    let straight = movement::walk_to(&mut a, goal.x, goal.z);
    println!("straight on: {straight:?}");
    assert!(straight.is_err(), "the slope can be climbed");
    put(&mut a, 7130.0, 4076.0);
    let route = maps.route(from, y, goal);
    let legs = route.unwrap_or_else(|why| panic!("no route up: {why:?}"));
    println!("{:.0} m around", length(from, &legs));
    walk(&mut a, &legs).unwrap_or_else(|why| panic!("{why}: {legs:?}"));
}

/// Out of the town to every ground for levels 1 to 14, and walked to the end.
fn out_of_flaris(part: usize) {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let grounds = grounds(&server);
    let mut a = must(Actor::spawn(&server, "Walker"));
    let mut ms = Vec::new();
    for (_, g) in low(&grounds).skip(part).step_by(4) {
        put(&mut a, LODESTAR.0, LODESTAR.1);
        let (from, y) = stands(&mut a);
        let t = Instant::now();
        let route = maps.route(from, y, g.entry);
        ms.push(t.elapsed().as_secs_f32() * 1000.0);
        let legs = route.unwrap_or_else(|why| panic!("no route to {g:?}: {why:?}"));
        let (way, straight) = (length(from, &legs), from.distance(g.entry).expect("near"));
        assert!(
            way < straight * 1.6,
            "{way} m to {g:?}, {straight} m away: a detour"
        );
        walk(&mut a, &legs).unwrap_or_else(|why| panic!("to {g:?}: {why}: {legs:?}"));
    }
    assert!(ms.len() >= 14, "only {} grounds", ms.len());
    ms.sort_by(f32::total_cmp);
    println!("routes in ms: {ms:.0?}");
}

#[test]
fn out_of_flaris_1() {
    out_of_flaris(0);
}

#[test]
fn out_of_flaris_2() {
    out_of_flaris(1);
}

#[test]
fn out_of_flaris_3() {
    out_of_flaris(2);
}

#[test]
fn out_of_flaris_4() {
    out_of_flaris(3);
}

/// Where a bot begins to walk on each continent: Flaris' lodestar, and where the Blinkwings of Saint Morning and Darkon lead
/// (`propItem.txt`). No shop sells one to Rhisis: there the server puts a bot on its ground, and it walks from one to the next.
fn first_step(grounds: &Grounds, continent: u8) -> Place {
    match continent {
        CONT_FLARIS => lodestar(),
        CONT_SAINTMORNING => at(8321.0, 3720.0),
        CONT_DARKON12 => at(3896.0, 4378.0),
        _ => {
            let here = |g: &&Ground| grounds.continent(g.entry) == continent && g.level >= 15;
            grounds.list().iter().find(here).expect("a ground").entry
        }
    }
}

/// So many bots may try to get to a ground, one after the other, and so many of the about 20 grounds of a test may need the second.
const BOTS: u32 = 2;
const SECOND_TRIES: usize = 1;

fn key(g: &Ground) -> (&str, i32, i32) {
    (g.name.as_str(), g.entry.x as i32, g.entry.z as i32)
}

/// How a bot's brain got to ground `i` from `start`, without monsters: steps aside and other tries. `Err`: it gave the ground up.
/// Nobody rescues it here.
fn bot_walks(
    server: &TestServer,
    body: &mut Body,
    shared: &Arc<Shared>,
    i: usize,
    start: Place,
    bot: u32,
) -> Result<(u32, u64), String> {
    let g = shared.grounds.get(i).expect("a ground");
    supplies::line(server, body, &format!("/lv Mercenary {}", g.level.max(16)));
    supplies::line(
        server,
        body,
        &format!("/teleport 1 {} {}", start.x, start.z),
    );
    let who = Identity {
        index: BotIndex(bot),
        name: String::new(),
        sex: 0,
        personality: Personality::Casual,
        class: Class::Blade,
    };
    let me = CharacterId(1);
    let mut brain = Hunter::new(Arc::clone(shared), &who, me).at_home(i);
    let near = Area {
        x1: g.area.x1 - 8.0,
        z1: g.area.z1 - 8.0,
        x2: g.area.x2 + 8.0,
        z2: g.area.z2 + 8.0,
        ..g.area
    };
    let log = |brain: &Hunter| {
        let all = brain.tally().stuck_log.iter();
        let all =
            all.map(|s| format!("{:?} at ({:.0}, {:.0}) {:?}", s.kind, s.at.x, s.at.z, s.why));
        all.collect::<Vec<_>>().join("; ")
    };
    for tick in 0..30 * 60 * 15 {
        server.step(1).expect("a tick");
        body.step();
        let view = body.view().expect("in the world");
        if inside(&near, view.me.place) {
            let rough = brain.tally().stuck.values().sum();
            if rough > 0 {
                println!("  {}", log(&brain));
            }
            return Ok((rough, tick / 15));
        }
        let actions = brain.step(view);
        let rescue = |a: &Action| matches!(a, Action::Teleport(_));
        if brain.ground() != Some(i) || actions.as_slice().iter().any(rescue) {
            return Err(log(&brain));
        }
        body.act(&actions);
    }
    Err(format!("30 minutes: {}", log(&brain)))
}

/// The grounds of Madrigal for levels 15 to 60.
fn high(grounds: &Grounds) -> impl Iterator<Item = (usize, &Ground)> {
    let all = grounds.list().iter().enumerate();
    all.filter(|(_, g)| g.area.world == WorldId(1) && (15..=60).contains(&g.level))
}

/// A bot gets to every ground for levels 15 to 60, nearly always at the first of [`BOTS`] tries. (Until #201 one of eight had to
/// do, and to six grounds hardly any bot came. Until #185 four were too far off for the time that a bot looks for a way.)
fn bots_up_to_60(part: usize) {
    let Some(server) = empty_world() else {
        return;
    };
    let shared = Shared::new(server.handle().data(), maps(&server), grounds(&server));
    let shared = Arc::new(shared);
    let mut a = must(Actor::spawn(&server, "Walker"));
    must(a.leave());
    let parts = Parts::of(&server, server.handle().derived().bounds.clone());
    let mut body = Body::join(parts, a.account, a.character);
    supplies::settle(&server, &mut body);
    let (mut again, mut never, mut walked) = (Vec::new(), Vec::new(), 0);
    for (i, g) in high(&shared.grounds).skip(part).step_by(PARTS) {
        let start = first_step(&shared.grounds, shared.grounds.continent(g.entry));
        walked += 1;
        let tries = (0..BOTS).take_while(|bot| {
            let way = bot_walks(&server, &mut body, &shared, i, start, *bot);
            println!("bot {bot} to {:?}: {way:?}", key(g));
            way.is_err()
        });
        match tries.count() as u32 {
            0 => {}
            BOTS => never.push(key(g)),
            _ => again.push(key(g)),
        }
    }
    assert!(walked >= 20, "only {walked}");
    assert!(never.is_empty(), "no bot got to {never:#?}");
    assert!(again.len() <= SECOND_TRIES, "not at once: {again:#?}");
}

/// An ordinary player that only follows the route, once, gets to every ground for levels 15 to 60. (Until #201 it stopped on the
/// way to 55 of these 164.)
fn up_to_60(part: usize) {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let grounds = grounds(&server);
    let mut a = must(Actor::spawn(&server, "Walker"));
    let (mut walked, mut wrong) = (0, Vec::new());
    for (_, g) in high(&grounds).skip(part).step_by(PARTS) {
        let continent = grounds.continent(g.entry);
        let start = first_step(&grounds, continent);
        put(&mut a, start.x, start.z);
        let (from, y) = stands(&mut a);
        let t = Instant::now();
        let route = maps.route(from, y, g.entry);
        let ms = t.elapsed().as_millis();
        let way = match &route {
            Ok(legs) => walk(&mut a, legs).map(|()| length(from, legs)),
            Err(why) => Err(format!("no route: {why:?}")),
        };
        let name = key(g);
        let (stopped, _) = stands(&mut a);
        match &way {
            Ok(m) => println!(
                "{} {name:?} on {continent}: {m:.0} m, route in {ms} ms",
                g.level
            ),
            Err(why) => println!(
                "STUCK {} {name:?} on {continent}: {why}; at ({:.0}, {:.0}), route in {ms} ms",
                g.level, stopped.x, stopped.z
            ),
        }
        walked += 1;
        if way.is_err() {
            wrong.push((name, way));
        }
    }
    assert!(walked >= 20, "only {walked}");
    assert!(wrong.is_empty(), "stopped on the way: {wrong:#?}");
}

/// Madrigal's grounds for levels 61 to 119.
fn highest(grounds: &Grounds) -> Vec<&Ground> {
    let all = grounds.list().iter();
    all.filter(|g| g.area.world == WorldId(1) && (61..=119).contains(&g.level))
        .collect()
}

/// Where the dead of a continent revive: the towns Darken and Shaduwar (`region3`, keys "darkon" and "harmonin"). Darkon 3 has no
/// such place of its own.
fn town(continent: u8) -> Place {
    match continent {
        CONT_DARKON12 | CONT_DARKON3 => at(3808.0, 4455.0),
        CONT_HARMONIN => at(5946.0, 5406.0),
        other => panic!("continent {other}"),
    }
}

/// How far along the road from the town ground `g` lies. Shaduwar's leads from level to level, all the way round. That of Darkon 3
/// begins at the Small Hoppres, nearest to Darken by foot.
fn along(continent: u8, g: &Ground) -> f32 {
    let from = match continent {
        CONT_HARMONIN => return g.level as f32,
        CONT_DARKON3 => at(2974.0, 4646.5),
        _ => town(continent),
    };
    from.distance(g.entry).expect("one world")
}

/// An ordinary player gets to every ground for levels 61 to 119, from the nearest one before it on the road, or from the town.
/// Each search ends within the time that a bot looks for a way (`brain::hunt`: 300 cells a tick, 300 ticks).
fn up_to_119(part: usize) {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let grounds = grounds(&server);
    let all = highest(&grounds);
    let mut a = must(Actor::spawn(&server, "Walker"));
    let (mut walked, mut wrong) = (0, Vec::new());
    for g in all.iter().skip(part).step_by(PARTS) {
        let continent = grounds.continent(g.entry);
        let before = all.iter().filter(|o| {
            grounds.continent(o.entry) == continent && along(continent, o) < along(continent, g)
                // (on Shaduwar a mountain is between the levels that are further apart)
                && (continent != CONT_HARMONIN || o.level + 1 == g.level)
        });
        // only Darkon 1 and 2 have grounds on all sides of the town
        let town = town(continent);
        let near = |p: &Place| p.distance(g.entry).expect("one world");
        let start = before
            .map(|o| o.entry)
            .chain((continent == CONT_DARKON12).then_some(town))
            .min_by(|p, q| near(p).total_cmp(&near(q)))
            .unwrap_or(town);
        put(&mut a, start.x, start.z);
        let (from, y) = stands(&mut a);
        let mut search = maps.search(from, y, g.entry).expect("a map");
        let mut ticks = 1;
        let route = loop {
            if let Some(found) = search.go_on(300) {
                break found;
            }
            ticks += 1;
        };
        let way = match &route {
            Ok(legs) => walk(&mut a, legs).map(|()| length(from, legs)),
            Err(why) => Err(format!("no route: {why:?}")),
        };
        let name = key(g);
        println!(
            "{} {name:?} from {start:?}: {way:?}, found in {ticks} ticks",
            g.level
        );
        walked += 1;
        if way.is_err() || ticks > 300 {
            wrong.push((name, start, way, ticks));
        }
    }
    assert!(walked >= 18, "only {walked}");
    assert!(
        wrong.is_empty(),
        "stopped on the way, or found too late: {wrong:#?}"
    );
}

/// The four camps of Darkon 3 and a field of Shaduwar have several monsters on one spot (`respawn7` lines): together they hold as
/// many bots as one ground can. All others are as they were.
#[test]
fn monsters_on_one_spot_count_as_one_ground() {
    let Some(server) = common::start() else {
        return;
    };
    let grounds = grounds(&server);
    let madrigal = || grounds.list().iter().filter(|g| g.area.world == WorldId(1));
    let mut shared = Vec::new();
    for (names, x, z) in [
        (
            vec![
                "Soldier Chimeradon",
                "Brigadier Chimeradon",
                "Major Chimeradon",
                "Lieutenant Chimeradon",
            ],
            3980.0,
            2820.0,
        ),
        (
            vec![
                "Private Bearnerky",
                "Specialist Bearnerky",
                "Sergeant Bearnerky",
                "Captian Bearnerky",
            ],
            4140.0,
            2825.0,
        ),
        (
            vec![
                "Trainee Chef Muffrin",
                "3rd Chef Muffrin",
                "2nd Chef Muffrin",
                "1st Chef Muffrin",
            ],
            3970.0,
            2645.0,
        ),
        (
            vec![
                "Pawn Popcrank",
                "Knight Popcrank",
                "Rook Popcrank",
                "Bishop Popcrank",
            ],
            4110.0,
            2650.0,
        ),
        (vec!["Brown Bolo", "Spotted Bolo"], 6600.0, 5840.0),
    ] {
        let there: Vec<_> = madrigal().filter(|g| inside(&g.area, at(x, z))).collect();
        let found: Vec<_> = there.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(found, names, "at ({x}, {z})");
        let rooms: Vec<_> = there.iter().map(|g| g.room).collect();
        println!("{names:?}: {rooms:?}");
        assert_eq!(rooms.iter().sum::<u32>(), 15, "{names:?}: {rooms:?}");
        assert!(rooms.iter().all(|r| *r >= 1), "{names:?}: {rooms:?}");
        shared.extend(there.iter().map(|g| key(g)));
    }
    for g in madrigal().filter(|g| !shared.contains(&key(g))) {
        let own = ((g.supply / 6.0).round() as u32).min(15);
        assert_eq!(g.room, own, "{:?}", key(g));
    }
    for levels in [
        1..=14,
        15..=59,
        60..=69,
        70..=76,
        77..=83,
        84..=104,
        105..=119,
    ] {
        let there = madrigal().filter(|g| levels.contains(&g.level));
        println!(
            "levels {levels:?}: room for {}",
            there.map(|g| g.room).sum::<u32>()
        );
    }
}

/// Where the server puts a bot on a ground for levels 60 to 119 (`Action::Teleport`: whole metres, on the first thing below a
/// height of 100 m) is the land. Or it is a floor, as in the temple of the Glaphans: then a walker comes down from it and gets to
/// the next ground. From the top of a tree it does not.
#[test]
fn a_bot_is_not_put_on_top_of_a_tree() {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let grounds = grounds(&server);
    let collision = server.handle().derived().collision.clone();
    let collision = collision.expect("the maps");
    let madrigal = collision.world(1).expect("Madrigal");
    // (`land_height` is up to half a metre off on a slope)
    let is_above = |p: Place| {
        let (x, z) = (p.x.trunc(), p.z.trunc());
        madrigal.full_height(Vec3::new(x, 100.0, z)) - madrigal.land_height(x, z) > 1.5
    };
    let mut a = must(Actor::spawn(&server, "Walker"));
    let all = || {
        let all = grounds.list().iter().enumerate();
        all.filter(|(_, g)| g.area.world == WorldId(1) && (60..=119).contains(&g.level))
    };
    let (mut things, mut floors) = (0, 0);
    for (i, g) in all() {
        let area = &g.area;
        let middle = at((area.x1 + area.x2) * 0.5, (area.z1 + area.z2) * 0.5);
        things += u32::from(is_above(middle));
        for bot in (0..12).step_by(3) {
            let p = grounds.arrival(&maps, i, BotIndex(bot));
            if !is_above(p) {
                continue;
            }
            floors += 1;
            let near = |o: &Ground| o.entry.distance(g.entry).expect("one world");
            let (_, next) = all()
                .filter(|(n, _)| *n != i)
                .min_by(|(_, x), (_, y)| near(x).total_cmp(&near(y)))
                .expect("another ground");
            put(&mut a, p.x, p.z);
            let (from, y) = stands(&mut a);
            let legs = maps.route(from, y, next.entry);
            let legs = legs.unwrap_or_else(|why| panic!("{:?} at {p:?}: {why:?}", key(g)));
            walk(&mut a, &legs).unwrap_or_else(|why| panic!("{:?} at {p:?}: {why}", key(g)));
        }
    }
    println!("something stands in the middle of {things} grounds; {floors} times put on a floor");
    assert!(
        things > 2 && floors > 0,
        "{things}, {floors}: nothing was checked"
    );
}

/// By hand: what the searches cost. Every ground of Madrigal with its entry; the search from where a bot begins to each ground
/// for levels 1 to 60; and from each entry to four places on its ground. `cells` is what a bot's tick counts (`brain::hunt`: 300
/// a tick, 90,000 before it gives a far search up, 9,000 for one near by).
/// `cargo nextest run --cargo-profile fasttest -p ours-bots-tests --run-ignored only -E 'test(/^grounds::search_cost/)' --no-capture`
#[test]
#[ignore = "a measurement, by hand"]
fn search_cost() {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let t = Instant::now();
    let grounds = grounds(&server);
    println!("build,{:.0} ms", t.elapsed().as_secs_f32() * 1000.0);
    let collision = server.handle().derived().collision.clone();
    let collision = collision.expect("the maps");
    let madrigal = collision.world(1).expect("Madrigal");
    let look = |from: Place, to: Place| {
        let t = Instant::now();
        let y = madrigal.full_height(Vec3::new(
            from.x,
            madrigal.land_height(from.x, from.z) + 1.0,
            from.z,
        ));
        let mut search = maps.search(from, y, to).expect("a map");
        let mut cells = 0;
        let found = loop {
            if let Some(found) = search.go_on(1) {
                break found;
            }
            cells += 1;
        };
        let how = match &found {
            Ok(legs) => format!("{:.0} m,{} legs", length(from, legs), legs.len()),
            Err(why) => format!("{why:?},"),
        };
        format!("{cells},{:.1} ms,{how}", t.elapsed().as_secs_f32() * 1000.0)
    };
    let all = || grounds.list().iter().filter(|g| g.area.world == WorldId(1));
    for g in all() {
        println!("ground,{},{:?},{:?}", g.level, key(g), g.area);
    }
    for g in all().filter(|g| g.level <= 60) {
        let start = if g.level < 15 {
            lodestar()
        } else {
            first_step(&grounds, grounds.continent(g.entry))
        };
        println!("far,{},{:?},{}", g.level, key(g), look(start, g.entry));
        let a = &g.area;
        for (u, v) in [(0.2, 0.3), (0.8, 0.3), (0.3, 0.8), (0.7, 0.7)] {
            let to = at(a.x1 + (a.x2 - a.x1) * u, a.z1 + (a.z2 - a.z1) * v);
            println!("near,{},{:?},{}", g.level, key(g), look(g.entry, to));
        }
    }
}

const PARTS: usize = 8;

#[test]
fn up_to_60_1() {
    up_to_60(0);
}

#[test]
fn up_to_60_2() {
    up_to_60(1);
}

#[test]
fn up_to_60_3() {
    up_to_60(2);
}

#[test]
fn up_to_60_4() {
    up_to_60(3);
}

#[test]
fn up_to_60_5() {
    up_to_60(4);
}

#[test]
fn up_to_60_6() {
    up_to_60(5);
}

#[test]
fn up_to_60_7() {
    up_to_60(6);
}

#[test]
fn up_to_60_8() {
    up_to_60(7);
}

#[test]
fn up_to_119_1() {
    up_to_119(0);
}

#[test]
fn up_to_119_2() {
    up_to_119(1);
}

#[test]
fn up_to_119_3() {
    up_to_119(2);
}

#[test]
fn up_to_119_4() {
    up_to_119(3);
}

#[test]
fn up_to_119_5() {
    up_to_119(4);
}

#[test]
fn up_to_119_6() {
    up_to_119(5);
}

#[test]
fn up_to_119_7() {
    up_to_119(6);
}

#[test]
fn up_to_119_8() {
    up_to_119(7);
}

#[test]
fn bots_on_rough_ways_1() {
    bots_up_to_60(0);
}

#[test]
fn bots_on_rough_ways_2() {
    bots_up_to_60(1);
}

#[test]
fn bots_on_rough_ways_3() {
    bots_up_to_60(2);
}

#[test]
fn bots_on_rough_ways_4() {
    bots_up_to_60(3);
}

#[test]
fn bots_on_rough_ways_5() {
    bots_up_to_60(4);
}

#[test]
fn bots_on_rough_ways_6() {
    bots_up_to_60(5);
}

#[test]
fn bots_on_rough_ways_7() {
    bots_up_to_60(6);
}

#[test]
fn bots_on_rough_ways_8() {
    bots_up_to_60(7);
}

#[test]
fn no_route_into_a_closed_place() {
    let Some(server) = empty_world() else {
        return;
    };
    let maps = maps(&server);
    let mut a = must(Actor::spawn(&server, "Walker"));
    // inside houses of the town
    for (x, z) in CLOSED {
        for k in 0..8 {
            let turn = k as f32 / 8.0 * std::f32::consts::TAU;
            put(&mut a, x + turn.cos() * 12.0, z + turn.sin() * 12.0);
            assert!(
                movement::walk_to(&mut a, x, z).is_err(),
                "({x}, {z}) is not closed: a walker came in from direction {k}"
            );
        }
        let t = Instant::now();
        assert_eq!(
            maps.route(lodestar(), 100.0, at(x, z)),
            Err(NoRoute::Closed)
        );
        println!("({x}, {z}): closed, in {:?}", t.elapsed());
    }

    let ground = at(7116.5, 3504.0);
    let elsewhere = Place {
        world: WorldId(2),
        ..ground
    };
    assert_eq!(
        maps.route(lodestar(), 100.0, elsewhere),
        Err(NoRoute::OtherWorld)
    );
    assert_eq!(
        Maps::default().route(lodestar(), 100.0, ground),
        Err(NoRoute::NoMap)
    );
    // in portions: the same answer, and not all at once
    let whole = maps.route(lodestar(), 100.0, ground).expect("a route");
    let mut search = maps.search(lodestar(), 100.0, ground).expect("a map");
    let mut portions = 1;
    let found = loop {
        if let Some(found) = search.go_on(100) {
            break found;
        }
        portions += 1;
        assert!(portions < 10_000, "no end");
    };
    assert_eq!(found, Ok(whole));
    assert!(portions > 3, "in {portions} portions");
}

/// Points behind the walls of Flaris' houses, found by trying to walk in from all sides.
const CLOSED: [(f32, f32); 3] = [(6923.0, 3231.0), (6995.0, 3331.0), (7193.0, 3226.0)];
