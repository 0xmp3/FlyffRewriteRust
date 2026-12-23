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

use flyff_common::rt::reply_pair;
use flyff_common::time::UnixTime;
use flyff_common::{AccountId, CharacterId};
use flyff_db::model::account::AccountListFilter;
use flyff_db::{PersistHandle, queries};
use flyff_game::GameInput;
use flyff_game::admin::watch::ContainerSnapshot;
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
use ours_bots::host::config::Config;
use ours_bots::host::{BOTS_A_THREAD, BotHost, NewBrain, Stand};
use ours_bots::roster::classes::job_name;
use ours_bots::roster::levels::{Start, start_level};
use ours_bots::roster::{Bot, Roster, Wanted, store};
use ours_bots::types::{Action, Actions, BotIndex, Brain, Class, End, Gauge, Monster, Place, View};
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
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let options = TestServerOptions {
        resource: Some(ours_testkit::needs_resource_vs19()?),
        home_files: vec![("ours.toml".to_owned(), ours.to_owned())],
        ..Default::default()
    }
    .with("paths.npc_scripts_dir", npc);
    Some(TestServer::start(options).unwrap())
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
    let sex = u8::from(sheet_is_female(s, character));
    let known = file(s.home());
    let class = known.iter().find(|k| k.character == character).unwrap();
    Start::of(&s.data(), BotIndex(index), class.class, sex, level)
}

/// Asserts that bot `index` has level, job, penya and gear of `start`, each piece once, by the server's own sheet.
fn has_start(s: &TestServer, index: u32, character: CharacterId, start: &Start) {
    let ask = |q| {
        let (reply, answer) = reply_pair();
        let input = GameInput::AdminView {
            conn: AdminConnId(0),
            op: AdminViewOp::Query { q, reply },
        };
        s.game().send(input).unwrap();
        step(s);
        answer.try_recv().unwrap()
    };
    let AdminQueryResult::Character(sheet) = ask(AdminQuery::InspectCharacter(character)) else {
        panic!("bot {index} is not online");
    };
    let items = |container| -> ContainerSnapshot {
        match ask(AdminQuery::Containers {
            character,
            container,
        }) {
            AdminQueryResult::Container(c) => *c,
            other => panic!("{other:?}"),
        }
    };
    let worn = items(ContainerLoc::Equipment);
    let bag = items(ContainerLoc::Inventory);
    let count = |c: &ContainerSnapshot, item| -> Vec<u32> {
        let stacks = c.items.iter().filter(|i| i.item_id == item);
        stacks.map(|i| u32::try_from(i.num).unwrap()).collect()
    };
    assert_eq!(
        (sheet.level, sheet.job, bag.gold),
        (start.level, start.job, u64::from(start.penya)),
        "bot {index}: level, job, penya"
    );
    assert!(start.gear.len() >= 4, "{start:?}");
    for p in &start.gear {
        let (on, off) = if p.worn {
            (vec![p.count], vec![])
        } else {
            (vec![], vec![p.count])
        };
        assert_eq!(
            (count(&worn, p.item), count(&bag, p.item)),
            (on, off),
            "bot {index}, {p:?}: worn, in the bag"
        );
    }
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

#[test]
fn the_server_has_the_exp_stop_with_the_bots_and_as_configured_without() {
    let on = Some("[bots]\non = true\n");
    assert!(exp_stop(on, false, None), "settings.toml says off");
    assert!(exp_stop(on, false, Some("false")), "the environment too");
    for off in [None, Some("[bots]\non = false\ncount = 5\n")] {
        assert!(!exp_stop(off, false, None), "{off:?}");
        assert!(exp_stop(off, true, None), "{off:?}");
        assert!(!exp_stop(off, true, Some("false")), "{off:?}");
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
            level_spread: c.level_spread,
            shares: c.shares,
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
