//! The switch, bringing bots online and logging them out (#164).
//!
//! The host runs on its own threads, as on a real server. Most tests have the manual clock: they step the server until
//! something is so, with a few milliseconds of real time for each tick, because the host's threads and the database work
//! in real time. One test runs a server on its own, live clock.
//!
//! Who is online is always asked of the server itself (`ListOnline`), and a bot's level and gear are read from the
//! server's own sheet, not from what the host believes.
//!
//! The server is started with `runtime::start`, not by its binary: the one line in `cli.rs` that calls the hook is not
//! run here. Not covered either: a database that hangs, a disk that is full, a player in another world (the gate's unit
//! test has one), hundreds of bots at once.

#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stderr)]

use flyff_common::defs::define::OT_MOVER;
use flyff_common::defs::job::JOB_MAGICIAN;
use flyff_common::gm::ModeFlags;
use flyff_common::rt::reply_pair;
use flyff_common::time::UnixTime;
use flyff_common::{AccountId, CharacterId};
use flyff_data::worlds::RespawnDef;
use flyff_db::model::account::AccountListFilter;
use flyff_db::{PersistHandle, queries};
use flyff_game::GameInput;
use flyff_game::admin::watch::{CharacterDetail, ContainerSnapshot};
use flyff_game::admin::{AdminConnId, AdminQuery, AdminQueryResult, AdminViewOp, ContainerLoc};
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput, OnlineEntry};
use flyff_rules::names::NameLimits;
use flyff_server::data_load::DataMode;
use flyff_server::ours::bots;
use flyff_server::runtime::{LoggingMode, ServerHandle, ServerOptions, TickDriverKind};
use flyff_server::shutdown::ShutdownTrigger;
use ours_actor::systems::gm;
use ours_actor::{Actor, Host};
use ours_bots::body::{Body, Parts, Stage};
use ours_bots::brain::Shared;
use ours_bots::brain::kit::kit;
use ours_bots::host::config::Config;
use ours_bots::host::run::Hunters;
use ours_bots::host::status::Status;
use ours_bots::host::{BOTS_A_THREAD, BotHost, Brains, NewBrain, Stand};
use ours_bots::roster::bands::Home;
use ours_bots::roster::classes::{first_job, job_name, second_job, weapon};
use ours_bots::roster::levels::{Start, level_between, start_level};
use ours_bots::roster::{Bot, Roster, Wanted, store};
use ours_bots::types::{
    Action, Actions, BotIndex, Brain, Class, End, Finery, Gauge, Monster, Place, Shares, View,
};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
use ours_testkit::{TestServer, TestServerOptions};
use parking_lot::Mutex;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Real time for each tick of the manual clock: the host's threads need some.
const A_TICK: Duration = Duration::from_millis(3);
/// Ticks in which anything a test waits for has long happened (a minute of game time and more for a retry).
const LONG: u32 = 3000;

// ---- the server ----

/// A VS19 server on the manual clock, with this `ours.toml`.
fn start(ours: &str) -> Option<TestServer> {
    start_as(ours, |options| options)
}

fn start_as(
    ours: &str,
    change: impl FnOnce(TestServerOptions) -> TestServerOptions,
) -> Option<TestServer> {
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let options = TestServerOptions {
        resource: Some(ours_testkit::needs_resource_vs19()?),
        home_files: vec![("ours.toml".to_owned(), ours.to_owned())],
        ..Default::default()
    }
    .with("paths.npc_scripts_dir", npc);
    Some(TestServer::start(change(options)).unwrap())
}

fn step(s: &TestServer) {
    s.step(1).unwrap();
    std::thread::sleep(A_TICK);
}

fn steps(s: &TestServer, n: u32) {
    for _ in 0..n {
        step(s);
    }
}

/// Steps until `done` and returns how many ticks that took.
fn until(s: &TestServer, max: u32, what: &str, mut done: impl FnMut() -> bool) -> u32 {
    for n in 0..max {
        if done() {
            return n;
        }
        step(s);
    }
    panic!("{what}: not within {max} ticks");
}

/// Everybody online. Takes a tick.
fn online(s: &TestServer) -> Vec<OnlineEntry> {
    let (reply, answer) = reply_pair();
    let input = GameInput::Admin {
        cmd: AdminCmd::ListOnline { limit: None },
        actor: AdminActor::Console,
        reply,
    };
    s.game().send(input).unwrap();
    step(s);
    match answer.try_recv().unwrap() {
        AdminOutput::Online(all) => all,
        other => panic!("{other:?}"),
    }
}

/// The characters of `of` that are online. Takes a tick.
fn bots_online(s: &TestServer, of: &HashSet<CharacterId>) -> HashSet<CharacterId> {
    online(s)
        .iter()
        .map(|e| e.character_id)
        .filter(|c| of.contains(c))
        .collect()
}

/// Accounts of bots: name and number of characters.
fn accounts(persist: &PersistHandle) -> BTreeMap<String, u32> {
    let filter = AccountListFilter {
        name_substr: Some("pbot".to_owned()),
        ..AccountListFilter::default()
    };
    persist
        .read_blocking(move |c| queries::list_accounts(c, &filter, UnixTime(0)))
        .unwrap()
        .into_iter()
        .map(|a| (a.name, a.characters))
        .collect()
}

// ---- the bots ----

/// What the bots' file says of one of them.
#[derive(Clone, Debug, PartialEq)]
struct Known {
    character: CharacterId,
    level: u32,
    x: f64,
    new: bool,
    class: Class,
}

/// The bots' file, by index. Empty while there is none.
fn file(home: &Path) -> Vec<Known> {
    let Ok(text) = std::fs::read(home.join(store::FILE)) else {
        return Vec::new();
    };
    let v: serde_json::Value = serde_json::from_slice(&text).unwrap();
    let mut bots: Vec<(u32, Known)> = v["bots"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(index, b)| {
            let number = |v: &serde_json::Value| u32::try_from(v.as_u64().unwrap()).unwrap();
            let known = Known {
                character: CharacterId(number(&b["character"])),
                level: number(&b["level"]),
                x: b["place"]["x"].as_f64().unwrap(),
                new: b["new"].as_bool().unwrap(),
                class: serde_json::from_value(b["class"].clone()).unwrap(),
            };
            (index.parse().unwrap(), known)
        })
        .collect();
    bots.sort_by_key(|(index, _)| *index);
    bots.into_iter().map(|(_, k)| k).collect()
}

fn characters(home: &Path) -> HashSet<CharacterId> {
    file(home).iter().map(|k| k.character).collect()
}

/// Steps until `n` bots are online with their start given and written down; their characters by index.
fn all_in(s: &TestServer, n: usize) -> Vec<CharacterId> {
    until(s, LONG, "all bots in, with their start", || {
        let known = file(s.home());
        known.len() == n
            && known.iter().all(|k| !k.new)
            && bots_online(s, &characters(s.home())).len() == n
    });
    file(s.home()).iter().map(|k| k.character).collect()
}

/// Asserts that bot `index` has the start of the default settings, by the server's own sheet.
fn has_its_start(s: &TestServer, index: u32, character: CharacterId) {
    let start = start_of(s, index, character, start_level(BotIndex(index)));
    has_start(s, index, character, &start);
}

/// The start of a bot that is online, at `level`.
fn start_of(s: &TestServer, index: u32, character: CharacterId, level: u32) -> Start {
    start_with(s, index, character, level, &Finery::default())
}

fn start_with(
    s: &TestServer,
    index: u32,
    character: CharacterId,
    level: u32,
    finery: &Finery,
) -> Start {
    let sex = u8::from(sheet_is_female(s, character));
    let known = file(s.home());
    let class = known.iter().find(|k| k.character == character).unwrap();
    let (data, index) = (s.data(), BotIndex(index));
    let set = kit(&data, index, class.class, sex, level, finery);
    Start::of(&data, index, class.class, sex, level).finished(set)
}

/// Asserts that bot `index` has level, job, penya and gear of `start`, each piece once, by the server's own sheet.
fn has_start(s: &TestServer, index: u32, character: CharacterId, start: &Start) {
    let sheet = sheet(s, character);
    let worn = items(s, character, ContainerLoc::Equipment);
    let bag = items(s, character, ContainerLoc::Inventory);
    // each piece as item, how many, upgrade, element and its level, cards
    type Held = (u32, u32, u32, u32, u32, usize);
    let held = |c: &ContainerSnapshot| -> Vec<Held> {
        let small = |n: i32| u32::try_from(n).unwrap();
        let of = |i: &flyff_proto::pb::ItemElem| {
            let cards = i.piercing.iter().flat_map(|p| &p.card_item_ids);
            let cards = cards.filter(|c| **c != 0).count();
            let element = (i.item_resist, small(i.resist_ability_option));
            let (num, upgrade) = (small(i.num), small(i.ability_option));
            (i.item_id, num, upgrade, element.0, element.1, cards)
        };
        let gear = start.gear.iter().map(|p| p.item);
        let mine: HashSet<u32> = gear.chain(start.kit.iter().map(|p| p.item)).collect();
        let items = c.items.iter().filter(|i| mine.contains(&i.item_id));
        let mut all: Vec<Held> = items.map(of).collect();
        all.sort_unstable();
        all
    };
    let expected = |worn: bool| -> Vec<Held> {
        let gear = start.gear.iter().filter(|p| p.worn == worn);
        let gear = gear.map(|p| (p.item, p.count, 0, 0, 0, 0));
        let kit = start.kit.iter().filter(|p| p.part.is_some() == worn);
        let kit = kit.map(|p| {
            let f = p.finish;
            let element = (u32::from(f.element), u32::from(f.element_level));
            let (upgrade, cards) = (u32::from(f.upgrade), usize::from(f.cards));
            (p.item, p.count, upgrade, element.0, element.1, cards)
        });
        let mut all: Vec<Held> = gear.chain(kit).collect();
        all.sort_unstable();
        all
    };
    assert_eq!(
        (sheet.level, sheet.job, bag.gold),
        (start.level, start.job, u64::from(start.penya)),
        "bot {index}: level, job, penya"
    );
    assert!(start.gear.len() + start.kit.len() >= 4, "{start:?}");
    assert_eq!(held(&worn), expected(true), "bot {index}: worn");
    assert_eq!(held(&bag), expected(false), "bot {index}: in the bag");
}

fn sheet_is_female(s: &TestServer, character: CharacterId) -> bool {
    let account = online(s)
        .iter()
        .find(|e| e.character_id == character)
        .unwrap()
        .account_id;
    let list = s
        .persist()
        .read_blocking(move |c| queries::character_list(c, account))
        .unwrap();
    list[0].sex == 1
}

/// The bots of the server's own switch. They stand where they are, so that a test knows where to find them (what hunts is
/// `trial.rs`' matter).
fn hook(s: &TestServer) -> BotHost {
    standing(s.handle()).expect("switched on, yet no host")
}

fn standing(server: &ServerHandle) -> Option<BotHost> {
    bots::start_with(server, |_| Ok(Arc::new(|_| Box::new(Stand))))
}

fn stopped(s: &TestServer, host: BotHost) {
    s.stepping(LONG, || host.stop());
}

// ---- the switch ----

/// `features.exp_stop` of a server that starts with these settings. It needs no game data.
fn exp_stop(ours: Option<&str>, settings: bool, env: Option<&str>) -> bool {
    let home = tempfile::tempdir().unwrap();
    if let Some(ours) = ours {
        std::fs::write(home.path().join("ours.toml"), ours).unwrap();
    }
    std::fs::write(
        home.path().join("settings.toml"),
        format!("\"features.exp_stop\" = {settings}\n"),
    )
    .unwrap();
    // a Resource folder in name only
    let resource = home.path().join("Resource");
    std::fs::create_dir(&resource).unwrap();
    std::fs::write(resource.join("Masquerade.prj"), "").unwrap();
    let mut o = quiet(home.path().to_owned());
    o.data = DataMode::Empty;
    o.tick_driver = TickDriverKind::Manual;
    o.env = Some(
        env.map(|v| ("FLYFF__FEATURES__EXP_STOP".to_owned(), v.to_owned()))
            .into_iter()
            .collect(),
    );
    let server = flyff_server::runtime::start(o).unwrap();
    let on = server
        .lobby_core()
        .settings()
        .client_features
        .features
        .exp_stop;
    assert_eq!(server.shutdown(0), 0);
    on
}

/// A server for tests, without the kit.
fn quiet(home: PathBuf) -> ServerOptions {
    let mut o = ServerOptions::new(home);
    o.bind = Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
    o.logging = LoggingMode::Disabled;
    o.handle_signals = false;
    o.env = Some(Vec::new());
    o.interfaces = Some(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]);
    o
}

/// The first bots needed it, and switched it on for everybody.
#[test]
fn the_exp_stop_is_as_configured_with_the_bots_and_without() {
    for ours in [
        None,
        Some("[bots]\non = false\ncount = 5\n"),
        Some("[bots]\non = true\n"),
    ] {
        assert!(!exp_stop(ours, false, None), "{ours:?}");
        assert!(exp_stop(ours, true, None), "{ours:?}");
        assert!(!exp_stop(ours, true, Some("false")), "{ours:?}");
    }
}

/// Every file of a server's home but the logs, with its length; the database's own files without.
fn files(home: &Path) -> Vec<(PathBuf, u64)> {
    let mut all = Vec::new();
    let mut dirs = vec![home.to_owned()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                if !path.ends_with("logs") {
                    dirs.push(path);
                }
            } else {
                let len = std::fs::metadata(&path).map_or(0, |m| m.len());
                let database = path.to_string_lossy().contains(".db");
                all.push((path, if database { 0 } else { len }));
            }
        }
    }
    all.sort();
    all
}

#[test]
fn switched_off_nothing_starts_and_nothing_is_written() {
    let Some(s) = start("[base]\ncheck = \"off\"\n") else {
        return;
    };
    for ours in [
        "[base]\ncheck = \"off\"\n",
        "[bots]\ncount = 3\nactive_radius = 0\n",
        "[bots]\non = false\ncount = 3\nactive_radius = 0\n",
        "[bots]\non = \"true\"\ncount = 3\nactive_radius = 0\n",
    ] {
        std::fs::write(s.home().join("ours.toml"), ours).unwrap();
        let before = files(s.home());
        // no host: only a host has threads
        assert!(bots::start(s.handle()).is_none(), "{ours}");
        steps(&s, 100);
        assert_eq!(files(s.home()), before, "{ours}");
        assert_eq!(accounts(&s.persist()), BTreeMap::new(), "{ours}");
        assert_eq!(online(&s), [], "{ours}");
    }
    // the same, switched on: all of that is there
    let on = "[bots]\non = true\ncount = 3\nactive_radius = 0\n";
    std::fs::write(s.home().join("ours.toml"), on).unwrap();
    let host = hook(&s);
    all_in(&s, 3);
    assert_eq!(accounts(&s.persist()).len(), 3);
    stopped(&s, host);
}

// ---- coming and going ----

/// Far from where characters begin, by more than any radius here.
const FAR: &str = "/teleport 1 8400 3600";

#[test]
fn bots_come_with_a_player_and_go_after_them() {
    let Some(s) = start("[bots]\non = true\ncount = 5\nactive_radius = 100\nlogout_after_s = 20\n")
    else {
        return;
    };
    let host = hook(&s);
    until(&s, LONG, "the bots are made", || file(s.home()).len() == 5);
    let bots = characters(s.home());
    // nobody is there: nobody comes
    for _ in 0..200 {
        assert_eq!(online(&s), []);
    }
    assert!(file(s.home()).iter().all(|k| k.new));

    // a player where they live
    let mut player = Actor::spawn(&s, "Realplayer").unwrap();
    let begin = online(&s)[0].pos;
    // whoever comes into the player's sight is what it is to be already: no level-up, no change of clothes
    let mut in_sight = HashSet::new();
    until(&s, LONG, "all five in sight", || {
        for e in online(&s) {
            let index = file(s.home())
                .iter()
                .position(|k| k.character == e.character_id);
            if let Some(i) = index
                && (e.pos[0] - begin[0]).hypot(e.pos[2] - begin[2]) < 2000.0
                && in_sight.insert(i)
            {
                has_its_start(&s, u32::try_from(i).unwrap(), e.character_id);
            }
        }
        in_sight.len() == 5
    });
    let ids = all_in(&s, 5);
    let everybody = online(&s);
    assert_eq!(everybody.len(), 6);
    assert!(everybody.iter().all(|e| e.authority == 'F'));
    for (i, id) in (0..).zip(&ids) {
        has_its_start(&s, i, *id);
    }
    // while the player is there, they stay. Only one that is far away by now goes: its place is where it is
    let wanderer = everybody.iter().find(|e| e.character_id == ids[0]).unwrap();
    line(&s, wanderer, FAR);
    let others: HashSet<_> = ids[1..].iter().copied().collect();
    until(&s, 500, "the one far away leaves", || {
        bots_online(&s, &bots) == others
    });
    for _ in 0..200 {
        assert_eq!(bots_online(&s, &bots), others);
    }

    // the player goes where that one is: it comes back. The others stay for 20 s and are gone soon after, though they
    // are near each other
    player.drain().unwrap();
    gm::line(&mut player, "/ud").unwrap();
    gm::line(&mut player, FAR).unwrap();
    let at = online(&s)
        .into_iter()
        .find(|e| e.character_id == player.character)
        .unwrap();
    assert!((at.pos[0] - begin[0]).abs() > 1000.0, "{at:?}");
    for _ in 0..230 {
        assert!(
            bots_online(&s, &bots).is_superset(&others),
            "gone too early"
        );
    }
    let alone = HashSet::from([ids[0]]);
    until(&s, 250, "the others leave", || {
        bots_online(&s, &bots) == alone
    });
    for _ in 0..200 {
        assert_eq!(bots_online(&s, &bots), alone);
    }

    // back again: the same ones, and nothing is given twice
    player.drain().unwrap();
    gm::line(
        &mut player,
        &format!("/teleport 1 {} {}", begin[0], begin[2]),
    )
    .unwrap();
    until(&s, LONG, "the others come back", || {
        bots_online(&s, &bots) == others
    });
    for (i, id) in (0..).zip(&ids).skip(1) {
        has_its_start(&s, i, *id);
    }
    assert_eq!(characters(s.home()), bots);
    assert_eq!(accounts(&s.persist()).len(), 5);
    player.leave().unwrap();
    drop(player);
    stopped(&s, host);
    assert_eq!(online(&s), []);
}

/// The host as the server's hook starts it, with other brains.
fn host_with(s: &TestServer, count: u32, brains: NewBrain) -> BotHost {
    let parts = Parts::of(s, s.handle().derived().bounds.clone());
    let config = Config {
        on: true,
        count,
        active_radius: 0.0,
        ..Config::default()
    };
    let limits = NameLimits::default();
    BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap()
}

#[test]
fn a_start_that_was_cut_short_is_finished_and_not_given_twice() {
    let Some(s) = start("") else { return };
    // the server stopped after the level, one item in the bag and one worn, before that was written down
    let bot = Roster::open(&s, NameLimits::default(), s.home(), &Wanted::new(2)).bots()[1].clone();
    let mut body = join(&s, &bot);
    let sword = bot.start.gear[0].item;
    let suit = bot.start.gear[1].item;
    for l in [
        format!("/lv vagrant {}", bot.start.level),
        format!("/ci {sword} 1"),
        format!("/ci {suit} 1"),
    ] {
        assert!(body.run_line(&l));
        for _ in 0..5 {
            step(&s);
            body.step();
        }
        assert!(body.take_line_ends()[0].answer.is_ok(), "{l}");
    }
    let me = &body.view().unwrap().me;
    assert_eq!(me.level, bot.start.level);
    assert!(me.bag.iter().any(|b| b.item == suit && !b.worn));
    leave(&s, body);
    assert!(file(s.home())[1].new);

    let host = host_with(&s, 2, Arc::new(|_| Box::new(Stand)));
    let ids = all_in(&s, 2);
    assert_eq!(ids[1], bot.character);
    for (i, id) in (0..).zip(&ids) {
        has_its_start(&s, i, *id);
    }

    // the host itself is stopped: once that is done, everything is saved and written down
    let marked = online(&s)
        .into_iter()
        .find(|e| e.character_id == ids[0])
        .unwrap();
    mark(&s, &marked);
    stopped(&s, host);
    assert_eq!(saved(&s.persist(), marked.account_id).0, 13);
    assert_eq!(file(s.home())[0].level, 13);
}

/// One bot of each class, most of them with their first job. Two were cut short before: one between its level and its job,
/// one with everything but its gear.
#[test]
fn each_class_gets_its_whole_start_once() {
    let ours = "[bots]\non = true\ncount = 9\nactive_radius = 0\nlevel_spread = 60\n";
    let even: String = Class::ALL
        .iter()
        .map(|c| format!("share_{} = 1\n", c.key()))
        .collect();
    let Some(s) = start(&format!("{ours}{even}")) else {
        return;
    };
    let wanted = {
        let (c, warnings) = Config::read(s.home());
        assert_eq!(warnings, [""; 0]);
        Wanted {
            count: c.count,
            level_lowest: c.level_lowest,
            level_spread: c.level_spread,
            shares: c.shares,
            finery: c.finery,
        }
    };
    let roster = Roster::open(&s, NameLimits::default(), s.home(), &wanted);
    let bots = roster.bots().to_vec();
    let mut levels: Vec<u32> = bots.iter().map(|b| b.start.level).collect();
    assert_eq!(levels, [1, 24, 47, 10, 33, 56, 19, 42, 5]);
    let classes: HashSet<Class> = bots.iter().map(|b| b.identity.class).collect();
    assert_eq!(classes.len(), 9);
    let penya = bots[1].start.penya;
    for (bot, lines) in [
        (&bots[0], vec!["/lv Vagrant 15".to_owned()]),
        (
            &bots[1],
            vec![
                format!("/lv {} 24", job_name(bots[1].start.job)),
                format!("/gg {penya}"),
            ],
        ),
    ] {
        let mut body = join(&s, bot);
        for l in lines {
            assert!(body.run_line(&l));
            for _ in 0..5 {
                step(&s);
                body.step();
            }
            assert!(body.take_line_ends()[0].answer.is_ok(), "{l}");
        }
        leave(&s, body);
    }
    // the first one goes on at the level it was given
    levels[0] = 15;
    // one that was only in and out again, and has nothing yet
    leave(&s, join(&s, &bots[3]));
    // Other settings (#210): these three keep what they have. The others were never in the game
    let other = Wanted {
        count: 9,
        level_lowest: 60,
        level_spread: 60,
        shares: {
            let mut shares = Shares::default();
            for c in Class::ALL {
                shares.set(c, u32::from(c == Class::Jester));
            }
            shares
        },
        finery: Finery::default(),
    };
    let was: Vec<Class> = bots.iter().map(|b| b.identity.class).collect();
    let r = Roster::open(&s, NameLimits::default(), s.home(), &other);
    let fresh: Vec<u32> = r.fresh().iter().map(|i| i.0).collect();
    assert_eq!(fresh, [2, 4, 5, 6, 7, 8]);
    for (i, b) in r.bots().iter().enumerate() {
        let again = !matches!(i, 0 | 1 | 3);
        let class = if again { Class::Jester } else { was[i] };
        assert_eq!(b.identity.class, class, "bot {i}");
        assert!(b.new && (!again || b.start.level == 60), "bot {i}: {b:?}");
    }
    drop(r);
    // and back
    let r = Roster::open(&s, NameLimits::default(), s.home(), &wanted);
    let classes: HashSet<Class> = r.bots().iter().map(|b| b.identity.class).collect();
    assert_eq!(classes.len(), 9);
    drop(r);

    let host = hook(&s);
    let ids = all_in(&s, 9);
    for ((i, id), level) in (0..).zip(&ids).zip(&levels) {
        let start = start_of(&s, i, *id, *level);
        eprintln!("{:?} {start:?}", bots[i as usize].identity.class);
        assert_eq!(start.job == 0, *level < 15);
        has_start(&s, i, *id, &start);
    }
    stopped(&s, host);
}

/// One bot of each class from level 60 on, each given its whole start once, at a home of its level. Whatever is dealt above 70, the
/// shops' gear or a finished set, is what the server has. Two were cut short before: one by an older version, which made a first job of
/// level 60, one at level 120. A third has played at 60 with its first job.
#[test]
fn each_class_starts_with_its_second_job_and_lives_at_its_level() {
    // no monsters: they would kill who stands about
    let quiet = |o: TestServerOptions| o.with("events.respawn", toml::Value::from(0));
    let Some(s) = start_as("", quiet) else {
        return;
    };
    let mut shares = Shares::default();
    for c in Class::ALL {
        shares.set(c, 1);
    }
    let wanted = Wanted {
        level_lowest: 60,
        level_spread: 120,
        shares,
        ..Wanted::new(9)
    };
    let config = Config {
        on: true,
        count: 9,
        active_radius: 0.0,
        level_lowest: 60,
        level_spread: 120,
        shares,
        ..Config::default()
    };
    let mut r = Roster::open(&s, NameLimits::default(), s.home(), &wanted);
    let bots = r.bots().to_vec();
    let mut levels: Vec<u32> = bots.iter().map(|b| b.start.level).collect();
    assert_eq!(levels, [60, 83, 106, 68, 91, 114, 76, 99, 61]);
    let blade = bots.iter().position(|b| b.identity.class == Class::Blade);
    let blade = blade.unwrap();
    // (the Blade is the one of the older version, so that its second weapon comes after a first job's)
    let [last, played] = [1, 2].map(|n| (blade + n) % 9);
    let first = |i: usize| job_name(first_job(bots[i].identity.class));
    let second = job_name(second_job(bots[last].identity.class));
    let mut has: Vec<(u32, Vec<(u32, u32)>)> = vec![Default::default(); 9];
    for (i, lines) in [
        (blade, vec![format!("/lv {} 60", first(blade))]),
        (last, vec![format!("/lv {second} 120")]),
        (
            played,
            vec![
                format!("/lv {} 60", first(played)),
                "/gg 777".to_owned(),
                "/teleport 1 7100 3300".to_owned(),
            ],
        ),
    ] {
        let mut body = join(&s, &bots[i]);
        for l in lines {
            assert!(body.run_line(&l));
            for _ in 0..5 {
                step(&s);
                body.step();
            }
            assert!(body.take_line_ends()[0].answer.is_ok(), "{l}");
        }
        let me = &body.view().unwrap().me;
        has[i] = (me.gold, me.bag.iter().map(|b| (b.item, b.count)).collect());
        leave(&s, body);
    }
    (levels[blade], levels[last]) = (60, 120);
    let place = Place {
        x: 7100.0,
        z: 3300.0,
        ..bots[played].place
    };
    assert!(r.remember(bots[played].identity.index, place, 60));
    r.save().unwrap();
    drop(r);

    let collision = s.handle().derived().collision.clone();
    let hunters = Hunters::make(s.data(), collision, None, SpawnRates::default()).unwrap();
    let brains = Brains {
        new: Arc::new(|_| Box::new(Stand)),
        ..hunters.brains()
    };
    let parts = Parts::of(&s, s.handle().derived().bounds.clone());
    let limits = NameLimits::default();
    let host = BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap();
    let ids = all_in(&s, 9);
    steps(&s, 60);
    let known = file(s.home());
    let store = store::Store::open(s.home());
    for (i, id) in ids.iter().enumerate() {
        let n = u32::try_from(i).unwrap();
        let class = known[i].class;
        let level = if i == played { 60 } else { levels[i] };
        // at home, on a ground of its level
        let home = store.get(BotIndex(n)).unwrap().home.unwrap();
        assert_eq!(home.level, level, "bot {i}");
        let ground = home.ground.expect("a home");
        let monster = s.data().mover(ground.monster).unwrap().level;
        assert!(
            // (from 115 on they live where one of 114 does)
            monster.abs_diff(level.min(114)) <= 3,
            "bot {i} of {level}: {monster}"
        );
        let e = online(&s).into_iter().find(|e| e.character_id == *id);
        let at = e.unwrap().pos;
        let far = (at[0] - ground.entry.x).hypot(at[2] - ground.entry.z);
        assert!(far < 120.0, "bot {i} is {far} m from home");
        if i == played {
            let d = sheet(&s, *id);
            let now = (d.level, d.job, d.exp_permille);
            assert_eq!(now, (60, first_job(class), 0));
            let own = [ContainerLoc::Equipment, ContainerLoc::Inventory].map(|c| items(&s, *id, c));
            let mut all: Vec<(u32, u32)> = own
                .iter()
                .flat_map(|c| &c.items)
                .map(|i| (i.item_id, u32::try_from(i.num).unwrap()))
                .collect();
            let (gold, mut before) = has[i].clone();
            all.sort_unstable();
            before.sort_unstable();
            assert!(gold >= 777);
            assert_eq!((own[1].gold, all), (u64::from(gold), before));
            continue;
        }
        let start = start_of(&s, n, *id, level);
        eprintln!("{class:?} {start:?}");
        assert_eq!(start.job, second_job(class));
        has_start(&s, n, *id, &start);
        // a weapon in each hand, whichever it is
        if class == Class::Blade {
            let kind = weapon(class, BotIndex(n));
            let data = s.data();
            let worn = items(&s, *id, ContainerLoc::Equipment).items.into_iter();
            let kinds = worn.map(|i| data.item(i.item_id).unwrap().item_kind3);
            assert_eq!(kinds.filter(|k| *k == kind).count(), 2);
        }
    }
    stopped(&s, host);
}

/// A bot for each level from 70 to 120, as they are dealt: all classes, men and women. Each gets its whole start through the host,
/// is saved with it and lives at home; after another login it has the same things. What the start is, the finished set or (while
/// there is none) the shops' gear, does not matter here.
fn all_from_70_to_120_get_their_start_once(finery: Finery) {
    const BOTS: usize = 51;
    // no monsters: they would kill who stands about
    let quiet = |o: TestServerOptions| o.with("events.respawn", toml::Value::from(0));
    let Some(s) = start_as("", quiet) else {
        return;
    };
    let mut shares = Shares::default();
    for c in Class::ALL {
        shares.set(c, 1);
    }
    let config = Config {
        on: true,
        count: BOTS as u32,
        active_radius: 0.0,
        level_lowest: 70,
        level_spread: 120,
        shares,
        finery,
        ..Config::default()
    };
    let begin = || {
        let collision = s.handle().derived().collision.clone();
        let hunters = Hunters::make(s.data(), collision, None, SpawnRates::default()).unwrap();
        let brains = Brains {
            new: Arc::new(|_| Box::new(Stand)),
            ..hunters.brains()
        };
        let parts = Parts::of(&s, s.handle().derived().bounds.clone());
        let limits = NameLimits::default();
        BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap()
    };
    let host = begin();
    // from the first tick in the world to the start that is saved and written down
    let mut since = BTreeMap::new();
    let mut took = BTreeMap::new();
    until(&s, LONG, "all have their start", || {
        for e in online(&s) {
            since.entry(e.character_id).or_insert(Host::now(&s));
        }
        for k in file(s.home()).iter().filter(|k| !k.new) {
            let from = since.get(&k.character).copied().unwrap_or_default();
            took.entry(k.character)
                .or_insert(Host::now(&s).saturating_sub(from));
        }
        took.len() == BOTS
    });
    let ticks: Vec<u64> = took.values().copied().collect();
    eprintln!(
        "a start took {} to {} ticks, {} on average",
        ticks.iter().min().unwrap(),
        ticks.iter().max().unwrap(),
        ticks.iter().sum::<u64>() / ticks.len() as u64
    );
    let ids = all_in(&s, BOTS);
    let levels: Vec<u32> = (0..BOTS as u32)
        .map(|i| level_between(BotIndex(i), 70, 120))
        .collect();
    let everything = |id: CharacterId| -> Vec<(u32, i32, i32)> {
        let own = [ContainerLoc::Equipment, ContainerLoc::Inventory].map(|c| items(&s, id, c));
        let all = own.iter().flat_map(|c| &c.items);
        let mut all: Vec<_> = all.map(|i| (i.item_id, i.num, i.ability_option)).collect();
        all.sort_unstable();
        all
    };
    let check = |when: &str| {
        let store = store::Store::open(s.home());
        for (i, id) in (0..).zip(&ids) {
            let level = levels[i as usize];
            let start = start_with(&s, i, *id, level, &finery);
            has_start(&s, i, *id, &start);
            let ground = store.get(BotIndex(i)).unwrap().home.unwrap().ground;
            let ground = ground.expect("a home");
            let e = online(&s).into_iter().find(|e| e.character_id == *id);
            let at = e.unwrap().pos;
            let far = (at[0] - ground.entry.x).hypot(at[2] - ground.entry.z);
            assert!(far < 120.0, "{when}: bot {i} is {far} m from home");
        }
    };
    check("after the start");
    let before: Vec<_> = ids.iter().map(|id| everything(*id)).collect();
    let mut kinds = HashSet::new();
    for (id, k) in ids.iter().zip(file(s.home())) {
        kinds.insert((k.class, sheet_is_female(&s, *id)));
    }
    assert_eq!(kinds.len(), 18, "every class, men and women");
    // out and in again
    stopped(&s, host);
    let host = begin();
    assert_eq!(all_in(&s, BOTS), ids);
    steps(&s, 100);
    check("after another login");
    let after: Vec<_> = ids.iter().map(|id| everything(*id)).collect();
    assert_eq!(after, before);
    stopped(&s, host);
}

/// (Whoever is of level 120 has everything as high as it goes.)
#[test]
fn all_from_70_to_120_get_their_start_once_upgraded() {
    all_from_70_to_120_get_their_start_once(Finery {
        maxed: 100,
        ..Finery::default()
    });
}

#[test]
fn all_from_70_to_120_get_their_start_once_without_upgrades() {
    all_from_70_to_120_get_their_start_once(Finery {
        upgrades: false,
        ..Finery::default()
    });
}

/// The server's own sheet of a bot that is online. Takes a tick.
fn sheet(s: &TestServer, character: CharacterId) -> CharacterDetail {
    match ask(s, AdminQuery::InspectCharacter(character)) {
        AdminQueryResult::Character(d) => *d,
        other => panic!("{other:?}"),
    }
}

/// What it wears or has in its bag, by the server. Takes a tick.
fn items(s: &TestServer, character: CharacterId, container: ContainerLoc) -> ContainerSnapshot {
    let q = AdminQuery::Containers {
        character,
        container,
    };
    match ask(s, q) {
        AdminQueryResult::Container(c) => *c,
        other => panic!("{other:?}"),
    }
}

fn ask(s: &TestServer, q: AdminQuery) -> AdminQueryResult {
    let (reply, answer) = reply_pair();
    let input = GameInput::AdminView {
        conn: AdminConnId(0),
        op: AdminViewOp::Query { q, reply },
    };
    s.game().send(input).unwrap();
    step(s);
    answer.try_recv().unwrap()
}

/// Bots that stand still at home, so that no EXP comes but what the test and the time away give. Only bot 2 has a real
/// brain, for its stat points. It starts at level 15, where the job comes by a line of its own.
#[test]
fn a_bot_logs_in_at_home_with_its_ceiling_every_time() {
    // no monsters: they would kill who stands about
    let quiet = |o: TestServerOptions| o.with("events.respawn", toml::Value::from(0));
    let Some(s) = start_as("", quiet) else {
        return;
    };
    let mut shares = Shares::default();
    for c in Class::ALL {
        shares.set(c, u32::from(c == Class::Psykeeper));
    }
    let config = |reset| Config {
        on: true,
        count: 3,
        active_radius: 0.0,
        level_spread: 15,
        reset: Some(reset),
        shares,
        ..Config::default()
    };
    let begin = |config: &Config| {
        let collision = s.handle().derived().collision.clone();
        let motions = s.handle().derived().motions.clone();
        let hunters = Hunters::make(s.data(), collision, motions, SpawnRates::default()).unwrap();
        let Brains { new, shared } = hunters.brains();
        let brains = Brains {
            new: Arc::new(move |bot| match bot.identity.index {
                BotIndex(2) => new(bot),
                _ => Box::new(Stand),
            }),
            shared,
        };
        let parts = Parts::of(&s, s.handle().derived().bounds.clone());
        let limits = NameLimits::default();
        BotHost::start(parts, limits, s.home(), config, brains, Box::new(|| {})).unwrap()
    };
    let host = begin(&config(false));
    let ids = all_in(&s, 3);
    let entry = |i: usize| {
        let all = online(&s);
        all.into_iter().find(|e| e.character_id == ids[i]).unwrap()
    };
    let homes = || -> Vec<Home> {
        let file = store::Store::open(s.home());
        let home = |i| file.get(BotIndex(i)).unwrap().home.unwrap();
        (0..3).map(home).collect()
    };
    let first = homes();
    let levels = [0, 1, 2].map(|i: usize| first[i].level);
    assert_eq!(levels, [1, 8, 15]);
    let far_from_home = |i: usize| {
        let (at, home) = (entry(i), homes()[i].ground.unwrap().entry);
        assert_eq!(at.world, home.world.0);
        (at.pos[0] - home.x).hypot(at.pos[2] - home.z)
    };
    for i in 0..3 {
        let far = far_from_home(i);
        assert!(far < 120.0, "bot {i} is {far} m from home");
    }

    // its points go to its job's build (80 % INT, a noob less), not to a Vagrant's (all or most of it STR)
    until(&s, LONG, "bot 2 has spent its points", || {
        sheet(&s, ids[2]).stat_points == 0
    });
    let d = sheet(&s, ids[2]);
    assert_eq!((d.level, d.job), (15, JOB_MAGICIAN));
    assert!(d.int >= 15 + 18 && d.str <= 15 + 2, "{d:?}");

    // more EXP than all levels cost: it stops at the start of the level three above home
    let at_the_ceiling = |what: &str| {
        for (i, id) in ids.iter().enumerate() {
            line(&s, &entry(i), "/giveexp 1000000000000");
            let d = sheet(&s, *id);
            let now = (d.level, d.exp_permille);
            assert_eq!(now, (levels[i] + 3, 0), "{what}: bot {i}");
        }
    };
    at_the_ceiling("at the first login");

    // out and in again. Bot 0 is below its ceiling and gets EXP for the time away; bot 1 has walked off
    line(&s, &entry(0), "/lv vagrant 2");
    line(&s, &entry(1), FAR);
    // (what the old bots had, saved with the character)
    line(&s, &entry(1), "/ExpUpStop");
    let stopped_bit = |i: usize| sheet(&s, ids[i]).mode_flags & ModeFlags::EXPUP_STOP.bits() != 0;
    assert!(stopped_bit(1));
    assert_eq!(sheet(&s, ids[0]).exp_permille, 0);
    assert!(far_from_home(1) > 200.0);
    let mut player = Actor::spawn(&s, "Realplayer").unwrap();
    let c = s.handle().coordinator().clone();
    c.request(Some(600), None, ShutdownTrigger::Test);
    until(&s, 300, "all bots are out", || online(&s).len() == 1);
    steps(&s, 900);
    assert!(c.cancel(&ShutdownTrigger::Test));
    until(&s, LONG, "all bots are back", || online(&s).len() == 4);
    steps(&s, 100);
    let d = sheet(&s, ids[0]);
    assert!(
        (d.level, d.exp_permille) > (2, 0),
        "nothing for a minute away"
    );
    let far = far_from_home(1);
    assert!(far < 120.0, "bot 1 came in {far} m from home");
    assert!(!stopped_bit(1));
    // it has grown from level 8 to 11: another home, but the same home level
    let ground = homes()[1].ground.unwrap();
    assert_ne!(Some(ground), first[1].ground);
    let monster = s.data().mover(ground.monster).unwrap().level;
    assert!((9..=13).contains(&monster), "level {monster}");
    assert_eq!(homes()[1].level, 8);
    at_the_ceiling("after the relog");
    player.leave().unwrap();
    drop(player);
    stopped(&s, host);

    // the switch for the reset: once, though it stays on
    let host = begin(&config(true));
    let old: HashSet<_> = ids.iter().copied().collect();
    until(&s, LONG, "the bots are made anew", || {
        characters(s.home()).len() == 3 && characters(s.home()).is_disjoint(&old)
    });
    let new = all_in(&s, 3);
    stopped(&s, host);
    let host = begin(&config(true));
    assert_eq!(all_in(&s, 3), new);
    stopped(&s, host);
}

/// The time without a host is no time away. And the bots' jobs are known from their characters before anybody has seen them.
#[test]
fn the_time_the_server_was_down_does_not_count() {
    let quiet = |o: TestServerOptions| o.with("events.respawn", toml::Value::from(0));
    let Some(s) = start_as("", quiet) else {
        return;
    };
    let mut shares = Shares::default();
    for c in Class::ALL {
        shares.set(c, u32::from(c == Class::Psykeeper));
    }
    let config = Config {
        on: true,
        count: 3,
        active_radius: 0.0,
        level_spread: 15,
        shares,
        ..Config::default()
    };
    let begin = || {
        let collision = s.handle().derived().collision.clone();
        let hunters = Hunters::make(s.data(), collision, None, SpawnRates::default()).unwrap();
        let brains = Brains {
            new: Arc::new(|_| Box::new(Stand)),
            ..hunters.brains()
        };
        let parts = Parts::of(&s, s.handle().derived().bounds.clone());
        let limits = NameLimits::default();
        BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap()
    };
    let host = begin();
    let ids = all_in(&s, 3);
    stopped(&s, host);
    // ten minutes: worth more than a level at level 8
    s.step(9000).unwrap();
    let host = begin();
    until(&s, LONG, "all are back", || online(&s).len() == 3);
    steps(&s, 100);
    let d = sheet(&s, ids[1]);
    assert!(d.level == 8 && d.exp_permille < 200, "{d:?}");
    stopped(&s, host);

    let wanted = Wanted {
        count: 3,
        level_lowest: 1,
        level_spread: 15,
        shares,
        finery: Finery::default(),
    };
    let roster = Roster::open(&s, NameLimits::default(), s.home(), &wanted);
    assert_eq!([0, 2].map(|i| roster.bots()[i].job), [0, JOB_MAGICIAN]);
}

/// Madrigal with a single hunting ground, for monsters of level 1, that holds two bots.
fn one_small_ground(s: &TestServer) -> Shared {
    let maps = Maps::new(s.handle().derived().collision.clone(), &s.data());
    for count in 3.. {
        let mut data = (*s.data()).clone();
        let level = |l: &RespawnDef| {
            let m = s.data().mover(l.index).map(|m| m.level);
            m.filter(|_| l.obj_type == OT_MOVER)
        };
        let folder = data.worlds.folders.get_mut("wdmadrigal").unwrap();
        let first = folder.respawns.iter().find(|l| level(l) == Some(1));
        let mut line = first.unwrap().clone();
        line.max_count = count;
        folder.respawns = vec![line];
        let grounds = Grounds::build(&data, &maps, SpawnRates::default());
        let here = grounds.list().iter().filter(|g| g.area.world.0 == 1);
        match here.map(|g| g.room).collect::<Vec<_>>()[..] {
            [2] => return Shared::new(Arc::new(data), maps, grounds),
            [] | [1] => {}
            ref other => panic!("rooms {other:?}"),
        }
    }
    unreachable!()
}

/// The admin panel's limit (#210), changed while the bots run. Nobody loses its character over it.
#[test]
fn no_more_bots_are_online_than_the_panel_says() {
    let ours = "[bots]\non = true\ncount = 5\nactive_radius = 0\nmax_online = 2\n";
    let Some(s) = start(ours) else {
        return;
    };
    let host = hook(&s);
    until(&s, LONG, "the bots are made", || file(s.home()).len() == 5);
    let all = characters(s.home());
    let mut most = 0;
    let mut settle = |n: usize, what: &str| {
        until(&s, LONG, what, || {
            let there = bots_online(&s, &all).len();
            most = most.max(there);
            there == n
        });
        for _ in 0..200 {
            assert_eq!(bots_online(&s, &all).len(), n, "{what}");
        }
    };
    settle(2, "two come");
    let status = Status::of(s.home()).expect("it runs");
    assert_eq!((status.online(), status.config().max_online), (2, 2));
    let limit = |max_online| {
        let (c, _) = Config::read(s.home());
        status.apply(&Config { max_online, ..c });
    };
    limit(4);
    settle(4, "two more");
    limit(1);
    settle(1, "three leave");
    assert_eq!(most, 4);
    limit(0);
    until(&s, LONG, "all of them", || bots_online(&s, &all).len() == 5);
    assert_eq!(characters(s.home()), all);
    drop(status);
    stopped(&s, host);
    assert!(Status::of(s.home()).is_none());
}

/// Saving costumes and sets on the page (piece 11) reaches the host that runs, and the page shows what is in force. (That the brains
/// have it then: `fashion.rs`.)
#[test]
fn costumes_and_sets_saved_on_the_page_count_at_once() {
    const PAGE: &str = "/admin/api/ours/play-settings";
    let Some(s) = start("[bots]\non = true\ncount = 1\nlevel_spread = 5\n") else {
        return;
    };
    let host = hook(&s);
    let status = Status::of(s.home()).expect("it runs");
    assert_eq!(status.finery(), Finery::default());
    let put = |set: serde_json::Value| {
        let body = serde_json::json!({ "body": { "ours_set": set } });
        ours_testbot::put_json(s.addr(), PAGE, &body).unwrap()
    };
    let (code, doc) = put(serde_json::json!({
        "bots.costumes": false, "bots.costumes_to": 90, "bots.costumes_high": 95, "bots.upgrades": false, "bots.maxed": 50,
        "bots.level_spread": 9,
    }));
    assert_eq!(code, 200, "{doc}");
    let wanted = Finery {
        costumes: false,
        costumes_to: 90,
        costumes_high: 95,
        upgrades: false,
        maxed: 50,
        ..Finery::default()
    };
    assert_eq!(status.finery(), wanted);
    let fields = doc["bots"]["fields"].as_array().unwrap();
    let of = |key: &str| {
        let f = fields.iter().find(|f| f["key"] == key).unwrap();
        (f["applies"].as_str().unwrap(), f["running"].clone())
    };
    assert_eq!(of("costumes"), ("now", false.into()));
    assert_eq!(of("maxed"), ("now", 50.into()));
    // (this one waits)
    assert_eq!(of("level_spread"), ("new_bots", 5.into()));
    // what is refused changes nothing
    let (code, doc) = put(serde_json::json!({"bots.costumes_low": 6, "bots.maxed": 1}));
    assert!(code >= 400, "{doc}");
    assert_eq!(status.finery(), wanted);
    drop(status);
    stopped(&s, host);
}

/// A player sees the bots that live where the player is, and no more than the ground holds.
#[test]
fn a_bot_without_a_home_stays_away_until_one_is_free() {
    let quiet = |o: TestServerOptions| o.with("events.respawn", toml::Value::from(0));
    let Some(s) = start_as("", quiet) else {
        return;
    };
    let shared = Arc::new(one_small_ground(&s));
    let grounds = shared.grounds.list();
    let home = grounds.iter().find(|g| g.area.world.0 == 1).unwrap().entry;
    let config = Config {
        on: true,
        count: 3,
        active_radius: 100.0,
        logout_after_s: 5,
        level_spread: 1,
        ..Config::default()
    };
    let brains = Brains {
        new: Arc::new(|_| Box::new(Stand)),
        shared: Some(Arc::new(move || Some(Arc::clone(&shared)))),
    };
    let parts = Parts::of(&s, s.handle().derived().bounds.clone());
    let limits = NameLimits::default();
    let host = BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap();
    let mut player = Actor::spawn(&s, "Realplayer").unwrap();
    let go = |player: &mut Actor<'_>, to: &str| {
        player.drain().unwrap();
        gm::line(player, to).unwrap();
    };
    go(&mut player, FAR);
    until(&s, LONG, "the bots are made", || file(s.home()).len() == 3);
    let ids: Vec<_> = file(s.home()).iter().map(|k| k.character).collect();
    let all: HashSet<_> = ids.iter().copied().collect();
    for _ in 0..200 {
        assert!(
            bots_online(&s, &all).is_empty(),
            "nobody is near their home"
        );
    }

    // to their home: two come, and the third does not
    let near = format!("/teleport 1 {} {}", home.x, home.z);
    go(&mut player, &near);
    let two: HashSet<_> = ids[..2].iter().copied().collect();
    until(&s, LONG, "the two that live there come", || {
        bots_online(&s, &all) == two && file(s.home())[..2].iter().all(|k| !k.new)
    });
    for _ in 0..600 {
        assert_eq!(bots_online(&s, &all), two);
    }
    // each on a spot of its own
    let apart = |when: &str| {
        let at: Vec<[f32; 3]> = online(&s)
            .into_iter()
            .filter(|e| all.contains(&e.character_id))
            .map(|e| e.pos)
            .collect();
        let [a, b] = at[..] else {
            panic!("{when}: {at:?}")
        };
        assert!((a[0] - b[0]).hypot(a[2] - b[2]) > 1.5, "{when}: {at:?}");
    };
    apart("after their start");

    // the first one outgrows the ground, and no other one is of its level: its place is the third one's
    let first = online(&s).into_iter().find(|e| e.character_id == ids[0]);
    line(&s, &first.unwrap(), "/lv vagrant 10");
    // the second one is far off when it leaves the world. It lives here all the same
    let second = online(&s).into_iter().find(|e| e.character_id == ids[1]);
    let second = second.unwrap();
    line(&s, &second, "/teleport 1 8400 3000");
    go(&mut player, FAR);
    until(&s, 300, "all are out", || bots_online(&s, &all).is_empty());
    go(&mut player, &near);
    let later: HashSet<_> = ids[1..].iter().copied().collect();
    until(&s, LONG, "the third one comes", || {
        let there = bots_online(&s, &all);
        assert!(!there.contains(&ids[0]), "it has no home here any more");
        there == later
    });
    steps(&s, 100);
    apart("at a later login");
    // it came in on its own spot again
    let again = online(&s).into_iter().find(|e| e.character_id == ids[1]);
    let (now, before) = (again.unwrap().pos, second.pos);
    let off = (now[0] - before[0]).hypot(now[2] - before[2]);
    assert!(off < 1.0, "{off} m from its spot");
    player.leave().unwrap();
    drop(player);
    stopped(&s, host);
}

/// Makes the folder `path`. The host's own thread may be saving just now, and then a file of that name is there for a moment.
fn make_dir(path: &Path) {
    let t = Instant::now();
    while let Err(e) = std::fs::create_dir(path) {
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{e}");
        assert!(t.elapsed() < Duration::from_secs(10), "{e}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The bots' file cannot be written from the moment they are made until after their start: the disk is full, or a backup
/// holds the file.
#[test]
fn a_start_that_could_not_be_written_down_is_not_given_again() {
    let Some(s) = start("") else { return };
    let stand: NewBrain = Arc::new(|_| Box::new(Stand));
    let block = s.home().join("playerbots.json.tmp");
    let host = host_with(&s, 2, Arc::clone(&stand));
    until(&s, LONG, "the file is there", || file(s.home()).len() == 2);
    steps(&s, 5);
    make_dir(&block);
    let ids = file(s.home());
    until(&s, LONG, "both have their start and play", || {
        let there = online(&s);
        there.len() == 2 && there.iter().all(|e| e.pos[0] < 14_000.0)
    });
    steps(&s, 300);
    for (i, k) in (0..).zip(&ids) {
        has_its_start(&s, i, k.character);
    }
    stopped(&s, host);
    assert!(
        file(s.home()).iter().all(|k| k.new),
        "this test shows nothing"
    );

    std::fs::remove_dir(&block).unwrap();
    let r = Roster::open(&s, NameLimits::default(), s.home(), &Wanted::new(2));
    // (one of level 1, whose character looks almost as new as it was made, and one of level 6)
    let new: Vec<_> = r.bots().iter().map(|b| (b.start.level, b.new)).collect();
    assert_eq!(new, [(1, false), (6, false)], "they get everything again");
    drop(r);

    // while the server runs it is tried again until it works
    let mark_of = |s: &TestServer| std::fs::read(s.home().join(store::FILE)).unwrap();
    let host = host_with(&s, 3, stand);
    until(&s, LONG, "the third is made", || file(s.home()).len() == 3);
    steps(&s, 5);
    make_dir(&block);
    until(&s, LONG, "all play", || {
        let there = online(&s);
        there.len() == 3 && there.iter().all(|e| e.pos[0] < 14_000.0)
    });
    steps(&s, 300);
    assert!(file(s.home())[2].new);
    let before = mark_of(&s);
    std::fs::remove_dir(&block).unwrap();
    until(&s, 400, "it is written after all", || mark_of(&s) != before);
    assert!(!file(s.home())[2].new);
    stopped(&s, host);
}

/// Keeps the server from saving anything until it is dropped: another writer has the database.
fn no_saves(s: &TestServer) -> flyff_db::conn::WriterOpen {
    let path = s.home().join("data/flyff.db");
    let w = flyff_db::conn::open_writer(&path, &flyff_db::DbConfig::default()).unwrap();
    w.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    w
}

#[test]
fn a_start_counts_as_given_only_once_it_is_saved() {
    let Some(s) = start("[bots]\non = true\ncount = 2\nactive_radius = 0\n") else {
        return;
    };
    let host = hook(&s);
    until(&s, LONG, "both bots are in", || online(&s).len() == 2);
    // the second one has just come, and is given its start while the server cannot save
    let id = file(s.home())[1].character;
    let lock = no_saves(&s);
    for _ in 0..200 {
        step(&s);
        assert!(file(s.home())[1].new, "noted before it was saved");
    }
    has_its_start_but_unsaved(&s, 1, id);

    // the server is killed now: this is what is left of it on the disk
    let crashed = tempfile::tempdir().unwrap();
    std::fs::create_dir(crashed.path().join("data")).unwrap();
    for f in [
        "ours.toml",
        store::FILE,
        "data/flyff.db",
        "data/flyff.db-wal",
    ] {
        std::fs::copy(s.home().join(f), crashed.path().join(f)).unwrap();
    }

    // on the server that goes on it is not waited for for ever: the bot goes, and stays new
    until(&s, 600, "it is given up", || {
        !bots_online(&s, &HashSet::from([id])).contains(&id)
    });
    assert!(file(s.home())[1].new);
    // and once the server can save again, the bot comes back and has everything once
    drop(lock);
    let ids = all_in(&s, 2);
    for (i, id) in (0..).zip(&ids) {
        has_its_start(&s, i, *id);
    }
    stopped(&s, host);
    drop(s);

    // the start after the crash gives what was lost
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let options = TestServerOptions {
        resource: ours_testkit::needs_resource_vs19(),
        home: Some(crashed.path().to_owned()),
        ..Default::default()
    };
    let s = TestServer::start(options.with("paths.npc_scripts_dir", npc)).unwrap();
    let host = hook(&s);
    assert_eq!(all_in(&s, 2), ids);
    for (i, id) in (0..).zip(&ids) {
        has_its_start(&s, i, *id);
    }
    stopped(&s, host);
    assert_eq!(s.shutdown(), 0);
}

/// The bot has its start in the game, and the database does not know of it.
fn has_its_start_but_unsaved(s: &TestServer, index: u32, character: CharacterId) {
    has_its_start(s, index, character);
    let account = online(s)
        .iter()
        .find(|e| e.character_id == character)
        .unwrap()
        .account_id;
    let list = s
        .persist()
        .read_blocking(move |c| queries::character_list(c, account))
        .unwrap();
    let start = start_of(s, index, character, start_level(BotIndex(index)));
    let saved = list[0].equipment_preview;
    assert!(
        start.gear.iter().any(|p| !saved.contains(&p.item)),
        "all of it is saved: this test shows nothing"
    );
}

fn join(s: &TestServer, bot: &Bot) -> Body {
    let parts = Parts::of(s, None);
    let mut body = Body::join(parts, bot.account, bot.character);
    until(s, LONG, "the test's own body is in", || {
        body.step() == Stage::InWorld
    });
    body
}

fn leave(s: &TestServer, mut body: Body) {
    body.leave();
    until(s, LONG, "the test's own body is out", || {
        matches!(body.step(), Stage::Out(_))
    });
}

/// Fails at its bot's first login, once it has thought a few times.
struct Fails(u32);

impl Brain for Fails {
    fn step(&mut self, _: &View) -> Actions {
        self.0 += 1;
        assert!(self.0 < 5, "this brain fails on purpose");
        Actions::none()
    }
}

/// Takes long for every thought.
struct Slow;

impl Brain for Slow {
    fn step(&mut self, _: &View) -> Actions {
        std::thread::sleep(Duration::from_millis(25));
        Actions::none()
    }
}

#[test]
fn a_bot_that_fails_comes_back_later_and_harms_nobody() {
    let Some(s) = start("") else { return };
    let roster = Roster::open(&s, NameLimits::default(), s.home(), &Wanted::new(4));
    let [plain, slow, fails, taken] = [0, 1, 2, 3].map(|i: usize| roster.bots()[i].clone());
    // somebody else is online as the last one: its login is refused
    let holder = join(&s, &taken);
    let logins = Arc::new(AtomicU32::new(0));
    let brains: NewBrain = {
        let logins = Arc::clone(&logins);
        Arc::new(move |bot| match bot.identity.index {
            BotIndex(1) => Box::new(Slow),
            BotIndex(2) if logins.fetch_add(1, Ordering::Relaxed) == 0 => Box::new(Fails(0)),
            _ => Box::new(Stand),
        })
    };
    let host = host_with(&s, 4, brains);

    // since when each character is online, by the session
    let session = |s: &TestServer, bot: &Bot| {
        online(s)
            .iter()
            .find(|e| e.character_id == bot.character)
            .map(|e| e.session)
    };
    until(&s, LONG, "the failing one has failed", || {
        logins.load(Ordering::Relaxed) == 1 && session(&s, &fails).is_none()
    });
    let failed_at = Host::now(&s);
    until(&s, LONG, "the others are in", || {
        session(&s, &plain).is_some() && session(&s, &slow).is_some()
    });
    let before = [&plain, &slow, &taken].map(|b| session(&s, b).unwrap());
    until(&s, LONG, "it comes back", || session(&s, &fails).is_some());
    // 15 seconds, and some ticks for the login
    let away = Host::now(&s) - failed_at;
    eprintln!("the failing bot was away for {away} ticks");
    assert!((215..400).contains(&away), "{away} ticks");
    // the same logins all the while, and the refused one threw nobody out
    assert_eq!(
        [&plain, &slow, &taken].map(|b| session(&s, b).unwrap()),
        before
    );

    // the place is free: the refused one comes in too
    leave(&s, holder);
    until(&s, LONG, "the refused one is in", || {
        session(&s, &taken).is_some()
    });
    assert_eq!(
        [&plain, &slow].map(|b| session(&s, b).unwrap()),
        before[..2]
    );
    all_in(&s, 4);
    stopped(&s, host);
    assert_eq!(online(&s), []);
}

/// A bot whose login fails again and again has the first place under `max_online` (#210). It does not keep it while it waits.
#[test]
fn a_bot_that_waits_after_a_failure_takes_nobodys_place() {
    let Some(s) = start("") else { return };
    let brains: NewBrain = Arc::new(|bot| match bot.identity.index {
        BotIndex(0) => Box::new(Fails(0)),
        _ => Box::new(Stand),
    });
    let config = Config {
        on: true,
        count: 2,
        max_online: 1,
        active_radius: 0.0,
        ..Config::default()
    };
    let parts = Parts::of(&s, s.handle().derived().bounds.clone());
    let limits = NameLimits::default();
    let host = BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap();
    until(&s, LONG, "the bots are made", || file(s.home()).len() == 2);
    let second = file(s.home())[1].character;
    until(&s, LONG, "the other one comes in", || {
        online(&s).iter().any(|e| e.character_id == second)
    });
    // and stays, also when the first one's time to try again has come
    for _ in 0..400 {
        let there: Vec<_> = online(&s).iter().map(|e| e.character_id).collect();
        assert_eq!(there, [second]);
    }
    stopped(&s, host);
}

/// What the brains of the bots saw, by index.
type Walks = Arc<Mutex<BTreeMap<u32, Walker>>>;

/// One bot of the test below.
#[derive(Clone, Debug, Default)]
struct Walker {
    logins: u32,
    /// How far it got from where it began, at the last login at which it walked.
    far: f32,
    /// How it was when its brain was last asked: for the message when it did not get far.
    hp: Gauge,
    dead: bool,
    at: Option<Place>,
    /// The last walks: the tick, where it was, and how the walk before ended.
    trail: Vec<String>,
}

/// At every other login it swings at the monster next to it without a pause; at the others it walks.
struct SwingsThenWalks {
    index: u32,
    walks: Walks,
    swings: bool,
    tries: usize,
    begin: Option<Place>,
}

impl Brain for SwingsThenWalks {
    fn step(&mut self, v: &View) -> Actions {
        let begin = *self.begin.get_or_insert(v.me.place);
        {
            let mut walks = self.walks.lock();
            let me = walks.get_mut(&self.index).unwrap();
            (me.hp, me.dead, me.at) = (v.me.hp, v.me.dead, Some(v.me.place));
        }
        if !v.pending.is_empty() {
            return Actions::none();
        }
        if !self.swings {
            let mut walks = self.walks.lock();
            let me = walks.get_mut(&self.index).unwrap();
            me.far = me.far.max(begin.distance(v.me.place).unwrap());
            let ended: Vec<End> = v.ended.iter().map(|e| e.end).collect();
            let (x, z) = (v.me.place.x, v.me.place.z);
            me.trail.push(format!("{} {x:.1} {z:.1} {ended:?}", v.tick));
            // something may be in the way: another direction each time
            self.tries += 1;
            let (x, z) = [(8.0, 0.0), (0.0, 8.0), (-8.0, 0.0), (0.0, -8.0)][self.tries % 4];
            return Actions::one(Action::Walk {
                x: begin.x + x,
                z: begin.z + z,
            });
        }
        let near = |m: &&Monster| m.place.distance(v.me.place).unwrap();
        let Some(m) = v.monsters.iter().min_by(|a, b| near(a).total_cmp(&near(b))) else {
            return Actions::none();
        };
        let target = m.id;
        // out of reach the swing is refused: nearer first
        if v.ended.iter().any(|e| e.end == End::Refused) {
            Actions::one(Action::Follow { target, range: 0.0 })
        } else {
            Actions::one(Action::Attack { target })
        }
    }
}

#[test]
fn a_bot_that_leaves_in_a_fight_can_move_at_its_next_login() {
    const BOTS: u32 = 6;
    // outside of the town: between its houses a bot that can walk does not get far either
    const OPEN: &str = "/teleport 1 7100 3300";
    let Some(s) = start("") else { return };
    let walks = Walks::default();
    let brains: NewBrain = {
        let walks = Arc::clone(&walks);
        Arc::new(move |bot| {
            let index = bot.identity.index.0;
            let mut all = walks.lock();
            let mine = all.entry(index).or_default();
            mine.logins += 1;
            let swings = mine.logins % 2 == 1;
            if swings {
                mine.far = 0.0;
                mine.trail.clear();
            }
            Box::new(SwingsThenWalks {
                index,
                walks: Arc::clone(&walks),
                swings,
                tries: 0,
                begin: None,
            })
        })
    };
    let config = Config {
        on: true,
        count: BOTS,
        active_radius: 300.0,
        logout_after_s: 5,
        ..Config::default()
    };
    let parts = Parts::of(&s, s.handle().derived().bounds.clone());
    let mut player = Actor::spawn(&s, "Realplayer").unwrap();
    gm::line(&mut player, "/ud").unwrap();
    let limits = NameLimits::default();
    let host = BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap();
    let c = s.handle().coordinator().clone();
    let gone = |s: &TestServer| online(s).len() == 1;
    // While all bots are out: kills the monsters of the fight, wherever a bot has followed one to. They would kill the
    // bots, which are mortal again at the next login; and a bot that logs out dead cannot move after the next one either
    let clear = |player: &mut Actor<'_>| {
        let fought: Vec<Place> = walks.lock().values().filter_map(|w| w.at).collect();
        player.drain().unwrap();
        gm::line(player, "/ok").unwrap();
        let places = fought
            .iter()
            .map(|p| format!("/teleport 1 {} {}", p.x, p.z));
        for place in places.chain([OPEN.to_owned()]) {
            gm::line(player, &place).unwrap();
            for _ in 0..3 {
                gm::line(player, "/aroundkill").unwrap();
            }
        }
    };

    // once the server stops, once the player goes away
    for shutdown in [true, false] {
        all_in(&s, BOTS as usize);
        player.drain().unwrap();
        gm::line(&mut player, OPEN).unwrap();
        // all are immortal before the first monster comes
        for l in ["/ud", OPEN, "/cn MI_PUKEPUKE4 1 0"] {
            for bot in online(&s) {
                if bot.character_id != player.character {
                    line(&s, &bot, l);
                }
            }
        }
        steps(&s, 100);
        let dead: Vec<_> = walks
            .lock()
            .iter()
            .filter(|(_, w)| w.dead)
            .map(|w| *w.0)
            .collect();
        assert_eq!(dead, [0; 0], "died in the fight: this test is about swings");
        let t = Instant::now();
        if shutdown {
            c.request(Some(60), None, ShutdownTrigger::Test);
            until(&s, 300, "all bots are out", || gone(&s));
            assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
            clear(&mut player);
            assert!(c.cancel(&ShutdownTrigger::Test));
        } else {
            player.drain().unwrap();
            gm::line(&mut player, FAR).unwrap();
            until(&s, 600, "all bots are out", || gone(&s));
            // no bot comes in while the server is stopping
            c.request(Some(60), None, ShutdownTrigger::Test);
            clear(&mut player);
            assert!(c.cancel(&ShutdownTrigger::Test));
        }
        all_in(&s, BOTS as usize);
        for _ in 0..450 {
            if walks.lock().values().all(|w| w.far > 5.0) {
                break;
            }
            step(&s);
        }
        let got = walks.lock().clone();
        eprintln!("shutdown {shutdown}: {got:?}");
        assert!(got.values().all(|w| w.far > 5.0), "frozen: {got:?}");
        if shutdown {
            // out and in again, for another fight
            c.request(Some(60), None, ShutdownTrigger::Test);
            until(&s, 300, "all bots are out", || gone(&s));
            assert!(c.cancel(&ShutdownTrigger::Test));
        }
    }
    player.leave().unwrap();
    drop(player);
    stopped(&s, host);
}

// ---- the stop ----

/// Puts a bot somewhere else and gives it a level of its own, so that a lost save would show.
fn mark(s: &TestServer, bot: &OnlineEntry) {
    line(s, bot, "/teleport 1 7100 3300");
    line(s, bot, "/lv vagrant 13");
}

/// Runs a GM line for a bot that is online.
fn line(s: &TestServer, bot: &OnlineEntry, line: &str) {
    let (reply, answer) = reply_pair();
    let input = GameInput::Admin {
        cmd: AdminCmd::RunLine {
            line: line.to_owned(),
            as_character: Some(bot.name.clone()),
        },
        actor: AdminActor::Console,
        reply,
    };
    s.game().send(input).unwrap();
    steps(s, 10);
    let answer = answer.try_recv().unwrap();
    assert!(matches!(answer, AdminOutput::Lines(_)), "{answer:?}");
}

/// The saved level and place of a character that is not online.
fn saved(persist: &PersistHandle, account: AccountId) -> (u32, f32) {
    let list = persist
        .read_blocking(move |c| queries::character_list(c, account))
        .unwrap();
    (u32::from(list[0].level), list[0].pos[0])
}

/// The marked bot is the same again after a restart: the character, the database and the file.
fn the_same_after_a_restart(s: &TestServer, ids: &[CharacterId], marked: &OnlineEntry) {
    let (level, x) = saved(&s.persist(), marked.account_id);
    assert_eq!(level, 13);
    assert!((x - 7100.0).abs() < 5.0, "saved at {x}");
    let known = file(s.home());
    let of_marked = known
        .iter()
        .find(|k| k.character == marked.character_id)
        .unwrap();
    assert_eq!((of_marked.level, of_marked.new), (13, false));
    assert!((of_marked.x - 7100.0).abs() < 5.0, "{of_marked:?}");

    let host = hook(s);
    assert_eq!(all_in(s, ids.len()), ids);
    assert_eq!(accounts(&s.persist()).len(), ids.len());
    let now = online(s);
    let again = now
        .iter()
        .find(|e| e.character_id == marked.character_id)
        .unwrap();
    assert_eq!(again.level, 13);
    assert!((again.pos[0] - 7100.0).abs() < 5.0, "{again:?}");
    // the others have their start, once
    for (i, id) in (0..).zip(ids) {
        if *id != marked.character_id {
            has_its_start(s, i, *id);
        }
    }
    stopped(s, host);
}

const ALWAYS: &str = "[bots]\non = true\ncount = 4\nactive_radius = 0\n";

#[test]
fn before_the_server_stops_all_bots_log_out_and_are_the_same_afterwards() {
    let Some(mut s) = start(ALWAYS) else { return };
    let host = hook(&s);
    let ids = all_in(&s, 4);
    let marked = online(&s)
        .into_iter()
        .find(|e| e.character_id == ids[0])
        .unwrap();
    assert_ne!(start_level(BotIndex(0)), 13);
    mark(&s, &marked);

    // a player is there, so the countdown is theirs. The shutdown is asked for, and called off: the bots go and come back
    let mut player = Actor::spawn(&s, "Realplayer").unwrap();
    let c = s.handle().coordinator().clone();
    c.request(Some(60), None, ShutdownTrigger::Test);
    until(&s, 300, "all bots are out", || online(&s).len() == 1);
    for _ in 0..100 {
        assert_eq!(online(&s).len(), 1, "nobody logs in meanwhile");
    }
    assert!(c.cancel(&ShutdownTrigger::Test));
    all_in(&s, 4);

    // asked for in earnest: out and saved long before the countdown ends, while the game still runs
    c.request(Some(60), None, ShutdownTrigger::Test);
    let took = until(&s, 300, "all bots are out", || online(&s).len() == 1);
    eprintln!("all bots were out after {took} ticks of a countdown of 900");
    // the player leaves a little later: the countdown was theirs, and goes on
    steps(&s, 30);
    player.leave().unwrap();
    drop(player);
    steps(&s, 100);
    assert!(!host.ended(), "the countdown may still be called off");
    until(&s, 300, "the bots' file is written", || {
        file(s.home())[0].level == 13
    });

    s.restart().unwrap();
    until_ended(&host);
    drop(host);
    the_same_after_a_restart(&s, &ids, &marked);
}

/// After its server has gone the host ends by itself.
fn until_ended(host: &BotHost) {
    let t = Instant::now();
    while !host.ended() {
        assert!(t.elapsed() < Duration::from_secs(5), "the host goes on");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_shutdown_without_a_countdown_loses_nothing() {
    // more than one thread steps
    const BOTS: usize = BOTS_A_THREAD + 5;
    let ours = format!("[bots]\non = true\ncount = {BOTS}\nactive_radius = 0\n");
    let Some(mut s) = start(&ours) else { return };
    let host = hook(&s);
    let ids = all_in(&s, BOTS);
    let marked = online(&s)
        .into_iter()
        .find(|e| e.character_id == ids[0])
        .unwrap();
    mark(&s, &marked);
    // the countdown is 0: the game closes everybody at once and saves them
    s.restart().unwrap();
    until_ended(&host);
    drop(host);
    the_same_after_a_restart(&s, &ids, &marked);
}

#[test]
fn the_server_stops_while_the_bots_are_still_made() {
    const MANY: &str = "[bots]\non = true\ncount = 1000\nactive_radius = 0\n";
    let Some(mut s) = start(MANY) else { return };
    let host = hook(&s);
    let made = |s: &TestServer| accounts(&s.persist()).len();
    until(&s, LONG, "some bots are made", || made(&s) >= 5);

    // a countdown stops the making; called off, it goes on. (With nobody connected there would be none: the server
    // stops at once then)
    let mut player = Actor::spawn(&s, "Realplayer").unwrap();
    let c = s.handle().coordinator().clone();
    for _ in 0..6 {
        c.request(Some(60), None, ShutdownTrigger::Test);
        // some ticks at once: the game refuses to make the next character before the host has seen why
        s.step(10).unwrap();
        steps(&s, 60);
        let then = made(&s);
        steps(&s, 60);
        assert_eq!(made(&s), then, "bots are made while the server stops");
        assert!(c.cancel(&ShutdownTrigger::Test));
        until(&s, LONG, "more bots are made", || made(&s) >= then + 2);
    }
    assert_eq!(online(&s).len(), 1, "nobody plays before all are made");
    player.leave().unwrap();
    drop(player);

    // the server stops in the middle of it, and does not wait
    let t = Instant::now();
    s.restart().unwrap();
    until_ended(&host);
    drop(host);
    eprintln!("stopped and started again in {:?}", t.elapsed());

    // nothing is left half made: with a smaller number the same ones play, each with one character
    let before = accounts(&s.persist());
    assert!((10..1000).contains(&before.len()), "{}", before.len());
    std::fs::write(s.home().join("ours.toml"), ALWAYS).unwrap();
    let host = hook(&s);
    until(&s, LONG, "four bots are in", || online(&s).len() == 4);
    until(&s, LONG, "they have their start", || {
        file(s.home()).iter().take(4).all(|k| !k.new)
    });
    for (i, k) in (0..).zip(file(s.home()).iter().take(4)) {
        has_its_start(&s, i, k.character);
    }
    let after = accounts(&s.persist());
    assert_eq!(after.len(), before.len(), "an account was made twice");
    assert!(after.values().all(|n| *n <= 1), "{after:?}");
    stopped(&s, host);

    // the host alone is stopped, on a server that would go on making them
    std::fs::write(s.home().join("ours.toml"), MANY).unwrap();
    let host = hook(&s);
    until(&s, LONG, "more bots are made", || {
        made(&s) >= after.len() + 5
    });
    let t = Instant::now();
    stopped(&s, host);
    assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
    let then = made(&s);
    steps(&s, 60);
    assert_eq!(made(&s), then, "bots are made after the stop");
}

#[test]
fn bots_that_cannot_leave_do_not_hold_up_the_stop() {
    let Some(s) = start("[bots]\non = true\ncount = 2\nactive_radius = 0\n") else {
        return;
    };
    let host = hook(&s);
    all_in(&s, 2);
    // the server does not tick any more: nobody lets the bots go
    let t = Instant::now();
    host.stop();
    let took = t.elapsed();
    eprintln!("given up after {took:?}");
    // 8 s, before each bot gives up by itself after 10
    assert!((7000..9700).contains(&took.as_millis()), "{took:?}");
    // they were asked to go all the same
    until(&s, 100, "they leave", || online(&s).is_empty());
}

// ---- a live clock ----

fn live_online(server: &ServerHandle) -> Vec<OnlineEntry> {
    let (reply, answer) = reply_pair();
    let input = GameInput::Admin {
        cmd: AdminCmd::ListOnline { limit: None },
        actor: AdminActor::Console,
        reply,
    };
    server.game_sender().send(input).unwrap();
    match answer.recv_timeout(Duration::from_secs(5)).unwrap() {
        AdminOutput::Online(all) => all,
        other => panic!("{other:?}"),
    }
}

/// Waits until `done` in real time, and returns how long that took.
fn wait(max: u64, what: &str, mut done: impl FnMut() -> bool) -> Duration {
    let t = Instant::now();
    while !done() {
        assert!(t.elapsed() < Duration::from_secs(max), "{what}: too slow");
        std::thread::sleep(Duration::from_millis(20));
    }
    t.elapsed()
}

#[test]
fn it_runs_on_a_live_clock() {
    let Some(resource) = ours_testkit::needs_resource_vs19() else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let ours = "[bots]\non = true\ncount = 10\nactive_radius = 0\n";
    std::fs::write(home.path().join("ours.toml"), ours).unwrap();
    let server = || {
        let mut o = quiet(home.path().to_owned());
        o.resource = Some(resource.clone());
        o.config_overrides = vec![("assets.prewarm".to_owned(), toml::Value::Boolean(false))];
        flyff_server::runtime::start(o).unwrap()
    };
    let s = server();
    let host = standing(&s).expect("switched on, yet no host");

    // one after the other: 10 bots, 5 ticks apart, are 9 x 333 ms from the first to the last
    wait(60, "the first bot", || !live_online(&s).is_empty());
    let spread = wait(30, "all bots", || live_online(&s).len() == 10);
    eprintln!("from the first bot to the tenth: {spread:?}");
    assert!(spread > Duration::from_millis(2000), "a burst: {spread:?}");
    wait(30, "all have their start", || {
        file(home.path()).iter().all(|k| !k.new)
    });
    // nobody fails and comes back: the same logins ten seconds later
    let sessions = |s: &ServerHandle| -> HashSet<_> {
        live_online(s)
            .iter()
            .map(|e| (e.character_id, e.session))
            .collect()
    };
    let before = sessions(&s);
    std::thread::sleep(Duration::from_secs(10));
    assert_eq!(sessions(&s), before);
    let known = file(home.path());
    for (i, k) in (0..).zip(&known) {
        assert_eq!(k.level, start_level(BotIndex(i)));
    }

    // nobody but the bots is online: a countdown of a minute ends as soon as they are out. It stays the stop that was
    // asked for, here the restart of the admin console
    let t = Instant::now();
    let c = s.coordinator().clone();
    let restart = &s.admin_ops().admin.restart_requested;
    restart.store(true, Ordering::Relaxed);
    c.request(Some(60), None, ShutdownTrigger::Test);
    assert_eq!(s.wait(), flyff_server::exit::RESTART);
    eprintln!("a countdown of 60 s took {:?}", t.elapsed());
    assert!(t.elapsed() < Duration::from_secs(15), "{:?}", t.elapsed());
    assert_eq!(c.summary().reason, Some("test"));
    until_ended(&host);
    drop(host);

    // and the next start has the same ones
    let s = server();
    let host = standing(&s).unwrap();
    wait(60, "all bots again", || live_online(&s).len() == 10);
    let ids: HashSet<_> = live_online(&s).iter().map(|e| e.character_id).collect();
    assert_eq!(ids, known.iter().map(|k| k.character).collect());

    // somebody is connected and not in the world yet (choosing a character): the countdown is theirs
    let c = s.coordinator().clone();
    let mut client = TcpStream::connect(s.local_addr()).unwrap();
    let ask = format!(
        "GET /ws HTTP/1.1\r\nHost: {}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        s.local_addr()
    );
    client.write_all(ask.as_bytes()).unwrap();
    wait(5, "the client is connected", || {
        !s.gateway().directory.is_empty()
    });
    c.request(Some(60), None, ShutdownTrigger::Test);
    wait(5, "all bots are out", || live_online(&s).is_empty());
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(live_online(&s), [], "it still answers");
    assert!(!s.gateway().directory.is_empty());
    assert!(c.cancel(&ShutdownTrigger::Test));
    drop(client);
    wait(30, "all bots once more", || live_online(&s).len() == 10);

    // the other way round: the host first, on a running server
    let t = Instant::now();
    host.stop();
    eprintln!("the host stopped in {:?}", t.elapsed());
    assert_eq!(live_online(&s), []);
    assert_eq!(s.shutdown(0), 0);
}
