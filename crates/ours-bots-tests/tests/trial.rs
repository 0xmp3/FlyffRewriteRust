//! All parts of the playerbots together, as the server runs them (#165): the switch, the host, bodies and brains.
//!
//! - **The trial:** twenty bots for thirty minutes of game time, with a restart of the server in the middle. A short one
//!   runs with the other tests.
//! - **A live clock:** the same bots on a server that ticks by itself, on several threads.
//! - **The ceiling and the homes:** with nothing but `[bots]` switched on. (The others have no homes: all of them begin
//!   where new characters do.)
//! - **The load check:** [`load`], a hundred bots beside a hundred test players, by hand.
//!
//! In the trial and on the live clock every brain sits in a [`Watched`], which looks at the same view and writes down
//! what must not be ([`Seen::wrong`]):
//! - standing still for [`STILL`] without a reason. A walk that comes to nothing is no reason: a bot that cannot move and
//!   asks for one walk after the other stands still. Reasons are only what shows an effect: a swing that lands, an item
//!   picked up or used, HP or EXP that come, lying dead, and resting while HP are missing;
//! - a level above its ceiling, EXP at the ceiling, or a level below the one it had;
//! - a first swing at a monster that is not of its levels and leaves it alone.
//!
//! On the manual clock a tick waits until every bot has had its look, however slow the PC is: so the bots play the same
//! number of ticks as on a server that keeps its time. The server's wall clock moves by one tick per tick.
//!
//! ```text
//! cargo nextest run --cargo-profile fasttest -p ours-bots-tests --run-ignored only --no-capture -E 'test(=trial::twenty_bots_for_thirty_minutes)'
//! ```
//!
//! `OURS_SEED` gives the server other random numbers, `OURS_MINUTES` makes each half of the trial longer than 15 minutes.
//!
//! Not covered: the game client, more than 100 bots, a full bag, start levels above 14, real players who hunt beside the bots.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::cast_precision_loss
)]

use flyff_common::CharacterId;
use flyff_common::gm::ModeFlags;
use flyff_common::rt::{Telemetry, reply_pair};
use flyff_common::time::UnixMs;
use flyff_game::GameInput;
use flyff_game::admin::watch::CharacterDetail;
use flyff_game::admin::{AdminConnId, AdminQuery, AdminQueryResult, AdminViewOp};
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput, OnlineEntry};
use flyff_game::tick::WallClockSource;
use flyff_server::ours::bots;
use flyff_server::runtime::{LoggingMode, ServerHandle, ServerOptions};
use flyff_server::shutdown::ShutdownTrigger;
use ours_actor::Actor;
use ours_bots::brain::{Habits, Tally};
use ours_bots::host::run::{Hunters, Hunting};
use ours_bots::host::{BotHost, NewBrain};
use ours_bots::roster::levels::{TOP_LEVEL, start_level};
use ours_bots::roster::store::Store;
use ours_bots::types::{Action, Actions, BotIndex, Brain, End, Me, Personality, Place, View};
use ours_bots::world::grounds::SpawnRates;
use ours_testkit::{TestServer, TestServerOptions};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

mod load;

const SECOND: u64 = 15;
const MINUTE: u64 = 60 * SECOND;
/// No bot stands still for longer than this without a reason. The longest thing it may do without a sign is to look for a
/// way to a far ground: 10 seconds, then a few steps aside, and 10 more.
const STILL: u64 = 14 * SECOND;
/// So far from where it stood is not standing still, metres.
const MOVED_M: f32 = 1.0;
/// Levels from a bot's home level, where it started, to its ceiling: the default setting.
const BAND: u32 = 3;
/// Ticks in which any setup is long done.
const LONG: u64 = 6000;

// ---- a brain that is watched ----

/// What was seen of one bot since the server's start.
#[derive(Clone, Default)]
struct Seen {
    name: String,
    personality: Option<Personality>,
    logins: u32,
    /// It has a brain now.
    thinks: bool,
    /// The last tick its brain was asked in, and how often it was.
    thought: u64,
    thoughts: u64,
    /// The bot at its first look, and at the last.
    first: Option<Me>,
    last: Option<Me>,
    /// Of the logins before, and of this one.
    before: Vec<Tally>,
    tally: Tally,
    /// The longest time without a sign of life, and what it did then.
    longest: (u64, String),
    /// The longest time between two kills, and what filled it.
    no_kill: (u64, Gap),
    /// Ticks from a kill to going for the next monster, and to the first swing at it, when it did not rest in between.
    goes: Vec<u64>,
    swings: Vec<u64>,
    /// What must not be.
    wrong: Vec<String>,
    /// When each thought ended, by the server's clock, and how long the brain took, ns. Only while [`Watch::timed`].
    ends: Vec<(u64, u64, u64)>,
    /// The monsters in view, once a second. Only while [`Watch::timed`].
    monsters: Vec<u32>,
}

impl Seen {
    fn kills(&self) -> u32 {
        self.before.iter().map(|t| t.kills).sum::<u32>() + self.tally.kills
    }
}

/// What a bot did since its last kill, in ticks.
#[derive(Clone, Copy, Debug, Default)]
struct Gap {
    deaths: u32,
    dead: u64,
    rests: u64,
    fights: u64,
    /// On its way, or looking for a monster.
    hunts: u64,
}

/// All bots of one server, by index.
#[derive(Clone)]
struct Watch {
    bots: Arc<Mutex<BTreeMap<u32, Seen>>>,
    telemetry: Arc<Telemetry>,
    /// The load check: write down times, and nothing that costs more.
    timed: bool,
}

impl Watch {
    fn new(server: &ServerHandle, timed: bool) -> Self {
        Self {
            bots: Arc::default(),
            telemetry: server.telemetry(),
            timed,
        }
    }

    /// The brains of `hunters`, watched.
    fn brains(&self, hunters: Hunters) -> NewBrain {
        let watch = self.clone();
        Arc::new(move |bot| {
            let index = bot.identity.index.0;
            let mut all = watch.bots.lock();
            let seen = all.entry(index).or_default();
            seen.name.clone_from(&bot.identity.name);
            seen.personality = Some(bot.identity.personality);
            seen.logins += 1;
            seen.thinks = true;
            seen.thought = watch.telemetry.tick.load(Ordering::Relaxed);
            Box::new(Watched {
                brain: hunters.brain(bot),
                index,
                habits: Habits::of(bot.identity.personality),
                watch: watch.clone(),
                level: bot.start.level,
                ceiling: bot.start.level + BAND,
                good: None,
                killed: None,
                after_kill: None,
            })
        })
    }

    fn seen(&self) -> BTreeMap<u32, Seen> {
        self.bots.lock().clone()
    }

    /// Every bot that has a brain was asked in tick `now`.
    fn all_thought(&self, now: u64) -> bool {
        self.bots
            .lock()
            .values()
            .all(|b| !b.thinks || b.thought >= now)
    }
}

/// The last sign of life.
struct Good {
    tick: u64,
    at: Place,
    hp: i32,
    exp: (u32, i64),
}

struct Watched {
    brain: Hunting,
    index: u32,
    habits: Habits,
    watch: Watch,
    /// The highest level it had.
    level: u32,
    /// The level at whose start it gains nothing more.
    ceiling: u32,
    good: Option<Good>,
    /// Kills, the tick of the last one, the deaths until then, and what came after it.
    killed: Option<(u32, u64, u32, Gap)>,
    /// The tick of a kill after which it has not swung again, and whether it has gone for the next monster.
    after_kill: Option<(u64, bool)>,
}

impl Watched {
    /// Looks at the bot as its brain did. Returns how long it has shown no sign of life.
    fn still(&mut self, view: &View) -> u64 {
        let (me, now) = (&view.me, view.tick);
        let doing = self.brain.hunter().map_or("", |h| h.doing());
        let shows = |a: &Action| {
            matches!(
                a,
                Action::Attack { .. } | Action::PickUp { .. } | Action::UseItem { .. }
            )
        };
        let reason = me.dead
            || doing == "rest" && me.hp.now < me.hp.max
            || view
                .ended
                .iter()
                .any(|e| e.end == End::Done && shows(&e.action));
        let exp = (me.level, me.exp);
        if let Some(g) = &mut self.good {
            let moved = g.at.distance(me.place).is_none_or(|d| d > MOVED_M);
            let more = me.hp.now > g.hp || exp > g.exp;
            g.hp = me.hp.now;
            g.exp = exp;
            if !(reason || moved || more) {
                return now.saturating_sub(g.tick);
            }
        }
        self.good = Some(Good {
            tick: now,
            at: me.place,
            hp: me.hp.now,
            exp,
        });
        0
    }

    /// What must not be, in this tick.
    fn wrong(&mut self, view: &View, actions: &Actions) -> Option<String> {
        let level = view.me.level;
        if level < self.level || level > self.ceiling {
            return Some(format!("level {level} after {}", self.level));
        }
        if level == self.ceiling && view.me.exp != 0 {
            return Some(format!("{} EXP at its ceiling {level}", view.me.exp));
        }
        self.level = level;
        let hunter = self.brain.hunter()?;
        let hit = |id| hunter.target().is_some_and(|t| t.id == id && t.hit);
        // without a ground of its levels it takes one up to 4 levels easier, or 2 harder
        let takes = self.habits.takes(level);
        let takes = takes.start().saturating_sub(4)..=takes.end() + 2;
        actions.as_slice().iter().find_map(|a| {
            let Action::Attack { target } = a else {
                return None;
            };
            let m = view.monsters.iter().find(|m| m.id == *target)?;
            (!hit(*target) && !takes.contains(&m.level) && m.fighting != Some(view.me.id)).then(
                || {
                    format!(
                        "at level {level} it goes for one of level {}: {m:?}",
                        m.level
                    )
                },
            )
        })
    }
}

impl Brain for Watched {
    fn step(&mut self, view: &View) -> Actions {
        let clock = Arc::clone(&self.watch.telemetry);
        let began = clock.now_ns();
        let actions = self.brain.step(view);
        let ended = clock.now_ns();
        let now = view.tick;
        if self.watch.timed {
            let mut all = self.watch.bots.lock();
            let seen = all.get_mut(&self.index).unwrap();
            seen.thought = now;
            seen.thoughts += 1;
            seen.ends.push((now, ended, ended - began));
            if (now + u64::from(self.index)).is_multiple_of(SECOND) {
                seen.last = Some(view.me.clone());
                seen.tally = self.tally();
                seen.monsters.clear();
                seen.monsters.extend(view.monsters.iter().map(|m| m.id.0));
            }
            return actions;
        }
        let still = self.still(view);
        let wrong = self.wrong(view, &actions);
        let tally = self.tally();
        let doing = self.brain.hunter().map_or("", |h| h.doing());
        let (kills, at, deaths, gap) =
            self.killed
                .get_or_insert((0, now, tally.deaths, Gap::default()));
        gap.deaths = tally.deaths - *deaths;
        match doing {
            _ if view.me.dead => gap.dead += 1,
            "rest" => gap.rests += 1,
            "fight" => gap.fights += 1,
            _ => gap.hunts += 1,
        }
        let no_kill = (now - *at, *gap);
        let (mut goes, mut swings) = (None, None);
        if doing == "rest" || view.me.dead {
            self.after_kill = None;
        }
        if tally.kills > *kills {
            self.after_kill = Some((now, false));
        }
        if let Some((since, gone)) = &mut self.after_kill {
            let asks = |f: fn(&Action) -> bool| actions.as_slice().iter().any(f);
            let swing = asks(|a| matches!(a, Action::Attack { .. }));
            if !*gone && (swing || asks(|a| matches!(a, Action::Follow { .. }))) {
                *gone = true;
                goes = Some(now - *since);
            }
            if swing {
                swings = Some(now - *since);
                self.after_kill = None;
            }
        }
        if tally.kills > *kills {
            self.killed = Some((tally.kills, now, tally.deaths, Gap::default()));
        }
        let what = || {
            let h = self.brain.hunter();
            format!(
                "level {}, HP {}/{}, ({:.1}, {:.1}), {}, target {:?}, asked {:?}, pending {:?}, ended {:?}, stuck {:?}",
                view.me.level,
                view.me.hp.now,
                view.me.hp.max,
                view.me.place.x,
                view.me.place.z,
                h.map_or("no grounds yet", |h| h.doing()),
                h.and_then(|h| h.target()),
                actions.as_slice(),
                view.pending,
                view.ended,
                tally.stuck_log.last(),
            )
        };
        let mut all = self.watch.bots.lock();
        let seen = all.get_mut(&self.index).unwrap();
        if still > seen.longest.0 {
            seen.longest = (still, what());
        }
        // once for each time it stands still
        if still == STILL + 1 {
            seen.wrong
                .push(format!("tick {now}: it stands still. {}", what()));
        }
        seen.goes.extend(goes);
        seen.swings.extend(swings);
        if let Some(why) = wrong {
            seen.wrong.push(format!("tick {now}: {why}. {}", what()));
        }
        if no_kill.0 > seen.no_kill.0 {
            seen.no_kill = no_kill;
        }
        if seen.first.is_none() {
            seen.first = Some(view.me.clone());
        }
        seen.last = Some(view.me.clone());
        seen.tally = tally;
        seen.thoughts += 1;
        // last: whoever steps the server goes on when it sees this
        seen.thought = now;
        drop(all);
        actions
    }
}

impl Watched {
    fn tally(&self) -> Tally {
        self.brain
            .hunter()
            .map_or_else(Tally::default, |h| h.tally().clone())
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let tally = self.tally();
        if let Some(seen) = self.watch.bots.lock().get_mut(&self.index) {
            seen.thinks = false;
            seen.tally = Tally::default();
            seen.before.push(tally);
        }
    }
}

// ---- a server and its bots on the manual clock ----

/// A VS19 server with this `ours.toml`, and with these keys.
fn server(ours: &str, keys: &[(&str, toml::Value)]) -> Option<TestServer> {
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let seed =
        std::env::var("OURS_SEED").map_or(ours_testkit::DEFAULT_SEED, |s| s.parse().unwrap());
    let mut options = TestServerOptions {
        resource: Some(ours_testkit::needs_resource_vs19()?),
        home_files: vec![("ours.toml".to_owned(), ours.to_owned())],
        seed,
        ..Default::default()
    }
    .with("paths.npc_scripts_dir", npc);
    for (k, v) in keys {
        options = options.with(k, v.clone());
    }
    let s = TestServer::start(options).unwrap();
    s.handle().wall_clock().set_source(WallClockSource::Manual);
    Some(s)
}

/// The host of the server's own switch, with watched brains.
fn hook(server: &ServerHandle, watch: &Watch) -> BotHost {
    bots::start_with(server, |server| {
        let collision = server.derived().collision.clone();
        let motions = server.derived().motions.clone();
        let hunters = Hunters::make(server.data(), collision, motions, SpawnRates::default())?;
        // two seconds of real time: here many ticks go by in that
        let t = Instant::now();
        while hunters.shared().is_none() {
            assert!(t.elapsed() < Duration::from_secs(60), "no hunting grounds");
            std::thread::sleep(Duration::from_millis(5));
        }
        eprintln!("hunting grounds after {:?}", t.elapsed());
        Ok(watch.brains(hunters))
    })
    .expect("switched on, yet no host")
}

/// Moves the server's wall clock on by its tick `n` and runs it.
fn step(s: &TestServer) -> u64 {
    let clock = s.handle().wall_clock();
    let telemetry = s.handle().telemetry();
    let next = telemetry.tick.load(Ordering::Relaxed) + 1;
    // 66 or 67 ms
    let ms = i64::try_from(next * 1000 / SECOND - (next - 1) * 1000 / SECOND).unwrap();
    assert!(clock.set_manual_ms(UnixMs(clock.now_ms().0 + ms)));
    s.step(1).unwrap();
    telemetry.tick.load(Ordering::Relaxed)
}

/// One tick, and then every bot's look at it. A bot that is on its way out is not asked any more: not for ever.
fn tick(s: &TestServer, watch: &Watch) {
    let now = step(s);
    let t = Instant::now();
    while !watch.all_thought(now) && t.elapsed() < Duration::from_millis(250) {
        std::thread::sleep(Duration::from_micros(100));
    }
}

/// Everybody online. Takes a tick.
fn online(s: &TestServer, tick: impl FnOnce()) -> Vec<OnlineEntry> {
    let (reply, answer) = reply_pair();
    let input = GameInput::Admin {
        cmd: AdminCmd::ListOnline { limit: None },
        actor: AdminActor::Console,
        reply,
    };
    s.handle().game_sender().send(input).unwrap();
    tick();
    match answer.try_recv().unwrap() {
        AdminOutput::Online(all) => all,
        other => panic!("{other:?}"),
    }
}

/// Ticks until `n` bots have a brain, which they get once their start is saved.
fn all_in(s: &TestServer, watch: &Watch, n: usize) {
    for _ in 0..LONG {
        if watch.bots.lock().values().filter(|b| b.thinks).count() == n {
            return;
        }
        tick(s, watch);
        // the making of characters and their saves are real time
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("not all {n} bots came");
}

/// Prints what each bot did, and returns what must not be.
fn report(what: &str, seen: &BTreeMap<u32, Seen>) -> Vec<String> {
    eprintln!("---- {what} ----");
    let mut wrong = Vec::new();
    for (i, b) in seen {
        let (first, last) = (b.first.as_ref().unwrap(), b.last.as_ref().unwrap());
        let all = b.before.iter().chain([&b.tally]);
        let sum = |f: fn(&Tally) -> u32| all.clone().map(f).sum::<u32>();
        let mut stuck = BTreeMap::new();
        for (kind, n) in all.clone().flat_map(|t| &t.stuck) {
            *stuck.entry(kind).or_insert(0) += n;
        }
        eprintln!(
            "{i:3} {:16} {:?} level {} -> {}: kills {} deaths {} meals {} rests {} looted {} left {}, no kill for {} s, still {} s, bag {}, stuck {stuck:?}",
            b.name,
            b.personality.unwrap(),
            first.level,
            last.level,
            b.kills(),
            sum(|t| t.deaths),
            sum(|t| t.meals),
            sum(|t| t.rests),
            sum(|t| t.looted),
            sum(|t| t.loot_left),
            b.no_kill.0 / SECOND,
            b.longest.0 / SECOND,
            last.bag.iter().filter(|b| !b.worn).count(),
        );
        wrong.extend(b.wrong.iter().map(|w| format!("{i} {}: {w}", b.name)));
        if b.logins != 1 {
            wrong.push(format!("{i} {}: {} logins", b.name, b.logins));
        }
    }
    for p in [Personality::Noob, Personality::Casual, Personality::Pro] {
        let of = |f: fn(&Seen) -> &Vec<u64>| {
            let bots = seen.values().filter(|b| b.personality == Some(p));
            let mut all: Vec<u64> = bots.flat_map(|b| f(b).iter().copied()).collect();
            all.sort_unstable();
            let ms = |part: usize| all.get(all.len() * part / 10).map(|t| t * 1000 / SECOND);
            format!("{:?} ms (1 of 10 over {:?})", ms(5), ms(9))
        };
        eprintln!(
            "{p:?}: from a kill to going for the next one {}, to the swing {}",
            of(|b| &b.goes),
            of(|b| &b.swings)
        );
    }
    let longest = seen.values().max_by_key(|b| b.longest.0).unwrap();
    eprintln!("longest still: {}: {:?}", longest.name, longest.longest);
    let gap = seen.values().max_by_key(|b| b.no_kill.0).unwrap();
    eprintln!(
        "longest without a kill: {}: {:?} ticks",
        gap.name, gap.no_kill
    );
    wrong
}

// ---- the trial ----

/// `count` bots for `minutes` of game time, a restart of the server, and as long again. Each bot must kill at least `kills`
/// monsters in each half, and never be without a kill for longer than `pause` ticks.
fn trial(count: u32, minutes: u64, kills: u32, pause: u64) {
    let n = count as usize;
    let ours = format!("[bots]\non = true\ncount = {count}\nactive_radius = 0\n");
    let Some(mut s) = server(&ours, &[]) else {
        return;
    };
    let t = Instant::now();
    let mut halves: Vec<BTreeMap<u32, Seen>> = Vec::new();
    let mut who: Vec<BTreeMap<String, CharacterId>> = Vec::new();
    for half in ["before the restart", "after the restart"] {
        let watch = Watch::new(s.handle(), false);
        let host = hook(s.handle(), &watch);
        all_in(&s, &watch, n);
        for m in 0..minutes {
            for _ in 0..MINUTE {
                tick(&s, &watch);
            }
            // by the server's own list: all of them are there, as ordinary players, and none is above the highest ceiling
            let there = online(&s, || tick(&s, &watch));
            assert_eq!(there.len(), n, "{half}, minute {m}");
            let bad: Vec<_> = there
                .iter()
                .filter(|e| {
                    e.authority != 'F' || u32::from(e.level) > TOP_LEVEL + BAND || e.world != 1
                })
                .collect();
            assert!(bad.is_empty(), "{half}, minute {m}: {bad:?}");
            if m + 1 == minutes {
                let ids = there.into_iter().map(|e| (e.name, e.character_id));
                who.push(ids.collect());
            }
        }
        let seen = watch.seen();
        let wrong = report(half, &seen);
        assert!(wrong.is_empty(), "{half}: {wrong:#?}");
        let now = s.handle().telemetry().tick.load(Ordering::Relaxed);
        for (i, b) in &seen {
            // all other checks sit in the brain's step: a bot that is not asked any more would pass them
            assert!(
                b.thinks && now - b.thought <= SECOND,
                "{half}, bot {i}: last asked in tick {} of {now}",
                b.thought
            );
            assert!(b.kills() >= kills, "{half}, bot {i}: {} kills", b.kills());
            assert!(
                b.no_kill.0 <= pause,
                "{half}, bot {i}: no kill for {:?} ticks",
                b.no_kill
            );
        }
        halves.push(seen);
        if halves.len() == 1 {
            // everybody is in the middle of something, and is saved by the server
            s.restart().unwrap();
        } else {
            s.stepping(3000, || host.stop());
            assert_eq!(online(&s, || tick(&s, &watch)), []);
            continue;
        }
        let stopped = Instant::now();
        while !host.ended() {
            assert!(
                stopped.elapsed() < Duration::from_secs(5),
                "the host goes on"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    eprintln!("{:?} for all of it", t.elapsed());

    // the same characters, who go on where they were
    assert_eq!(who[0], who[1]);
    for (i, was) in &halves[0] {
        let is = &halves[1][i];
        let (was, is) = (was.last.as_ref().unwrap(), is.first.as_ref().unwrap());
        // the tick in which the server stopped may have given it something, or killed it
        assert!(is.level >= was.level, "bot {i}: {} {}", is.level, was.level);
        if !was.dead && is.place.distance(was.place).is_some_and(|d| d < 10.0) {
            assert!(
                (is.level, is.exp) >= (was.level, was.exp),
                "bot {i} lost EXP: {was:?} {is:?}"
            );
            assert!(is.gold >= was.gold, "bot {i} lost penya: {was:?} {is:?}");
        } else {
            eprintln!(
                "bot {i}: {:?} (dead: {}) -> {:?}",
                was.place, was.dead, is.place
            );
        }
        let worn = |me: &Me| {
            let mut worn: Vec<u32> = me.bag.iter().filter(|b| b.worn).map(|b| b.item).collect();
            worn.sort_unstable();
            worn
        };
        assert_eq!(worn(is), worn(was), "bot {i}");
    }
}

/// The trial of the first version: 20 bots, half an hour.
#[test]
#[ignore = "half an hour of game time, minutes of real time: run by hand, on a quiet PC"]
fn twenty_bots_for_thirty_minutes() {
    let minutes = std::env::var("OURS_MINUTES").map_or(15, |m| m.parse().unwrap());
    trial(20, minutes, 15, 5 * MINUTE);
}

/// The same with fewer bots, for less long.
#[test]
fn a_few_bots_for_a_few_minutes() {
    trial(6, 4, 1, 4 * MINUTE);
}

// ---- the ceiling and the homes ----

/// The server's own sheet of an online character. Takes a tick.
fn sheet(s: &TestServer, character: CharacterId) -> CharacterDetail {
    let (reply, answer) = reply_pair();
    let q = AdminQuery::InspectCharacter(character);
    let input = GameInput::AdminView {
        conn: AdminConnId(0),
        op: AdminViewOp::Query { q, reply },
    };
    s.handle().game_sender().send(input).unwrap();
    live_step(s);
    match answer.try_recv().unwrap() {
        AdminQueryResult::Character(d) => *d,
        other => panic!("{other:?}"),
    }
}

/// A tick with some real time for the host's own threads.
fn live_step(s: &TestServer) {
    step(s);
    std::thread::sleep(Duration::from_millis(3));
}

/// Nothing but `[bots]` is switched on, and the brains and homes are those that the server gives its bots. Monsters give
/// ten times the EXP, which makes a level short.
#[test]
fn bots_stop_at_their_ceiling_with_nothing_else_switched_on() {
    // levels 1, 6, 11 and 2
    const COUNT: u32 = 4;
    let ours = format!("[bots]\non = true\ncount = {COUNT}\nactive_radius = 0\n");
    let rate = ("rates.monster_exp", toml::Value::from(10.0));
    let Some(s) = server(&ours, &[rate]) else {
        return;
    };
    // With somebody online the countdown below is theirs. (With nobody but bots the server stops once they are out.)
    let mut onlooker = Actor::spawn(&s, "Onlooker").unwrap();
    let me = onlooker.character;
    let bots_in = |s: &TestServer| -> Vec<CharacterId> {
        let all = online(s, || live_step(s));
        let ids = all.iter().map(|e| e.character_id);
        ids.filter(|id| *id != me).collect()
    };
    let host = bots::start(s.handle()).expect("switched on, yet no host");
    for _ in 0..LONG {
        let known = Store::open(s.home());
        let begun = |i| known.get(BotIndex(i)).is_some_and(|r| !r.new);
        if (0..COUNT).all(begun) {
            break;
        }
        live_step(&s);
    }
    // each has a home of its level, and is there when it comes in
    let known = Store::open(s.home());
    let there = online(&s, || live_step(&s));
    let ceilings: BTreeMap<u32, u32> = (0..COUNT)
        .map(|i| {
            let r = known.get(BotIndex(i)).unwrap();
            let home = r.home.unwrap();
            assert_eq!(home.level, start_level(BotIndex(i)));
            let entry = home.ground.expect("room for so few").entry;
            let bot = there.iter().find(|e| e.character_id == r.character);
            let at = bot.expect("it is online").pos;
            let far = (at[0] - entry.x).hypot(at[2] - entry.z);
            assert!(far < 250.0, "bot {i} is {far} m from home");
            (r.character.0, home.level + BAND)
        })
        .collect();
    // all bots' sheets, once every few seconds; nobody is ever above its ceiling, nor has EXP there
    let look = |s: &TestServer| -> Vec<CharacterDetail> {
        for _ in 0..3 * SECOND {
            live_step(s);
        }
        let all: Vec<_> = bots_in(s).into_iter().map(|id| sheet(s, id)).collect();
        for d in &all {
            let top = ceilings[&d.character_id];
            assert!(d.level <= top, "{} is level {}", d.name, d.level);
            assert!(d.level < top || d.exp_permille == 0, "{} has EXP", d.name);
            // the first bots had this one, which costs others their EXP
            assert_eq!(d.mode_flags & ModeFlags::EXPUP_STOP.bits(), 0, "{}", d.name);
        }
        all
    };
    let at_the_end = |all: &[CharacterDetail]| -> Vec<u32> {
        let ids = all.iter().filter(|d| d.level == ceilings[&d.character_id]);
        ids.map(|d| d.character_id).collect()
    };
    let mut stopped = Vec::new();
    let mut minutes = 0;
    while stopped.len() < 2 {
        minutes += 1;
        assert!(minutes <= 40, "only {stopped:?} came to the end");
        for _ in 0..15 {
            stopped = at_the_end(&look(&s));
        }
    }
    eprintln!("after {minutes} minutes: {stopped:?}");

    // they hunt on, and get no more EXP; the same after all have logged out and in
    for again in [false, true] {
        if again {
            let c = s.handle().coordinator().clone();
            c.request(Some(600), None, ShutdownTrigger::Test);
            let out = (0..300).any(|_| bots_in(&s).is_empty());
            assert!(out, "they did not log out");
            assert!(c.cancel(&ShutdownTrigger::Test), "too late to call it off");
            let back = (0..LONG).any(|_| bots_in(&s).len() == COUNT as usize);
            assert!(back, "they did not come back");
        }
        let mut walked: BTreeMap<u32, (f32, [f32; 2])> = BTreeMap::new();
        for _ in 0..60 {
            let all = look(&s);
            assert_eq!(all.len(), COUNT as usize, "logged in again: {again}");
            onlooker.drain().unwrap();
            for d in all.iter().filter(|d| stopped.contains(&d.character_id)) {
                let (far, at) = walked.entry(d.character_id).or_insert((0.0, [d.x, d.z]));
                *far += (d.x - at[0]).hypot(d.z - at[1]);
                *at = [d.x, d.z];
            }
        }
        eprintln!("logged in again: {again}: {walked:?}");
        assert_eq!(walked.len(), stopped.len());
        assert!(
            walked.values().all(|(far, _)| *far > 50.0),
            "they stand about: {walked:?}"
        );
    }
    onlooker.leave().unwrap();
    drop(onlooker);
    s.stepping(3000, || host.stop());
}

// ---- a live clock ----

/// `count` bots on a server that ticks by itself, for `seconds` once all are in.
fn live(count: u32, seconds: u64, kills: u32) {
    let Some(resource) = ours_testkit::needs_resource_vs19() else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let ours = format!("[bots]\non = true\ncount = {count}\nactive_radius = 0\n");
    std::fs::write(home.path().join("ours.toml"), ours).unwrap();
    let mut o = ServerOptions::new(home.path().to_owned());
    o.bind = Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
    o.logging = LoggingMode::Disabled;
    o.handle_signals = false;
    o.env = Some(Vec::new());
    o.interfaces = Some(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]);
    o.resource = Some(resource);
    o.config_overrides = vec![("assets.prewarm".to_owned(), toml::Value::Boolean(false))];
    let s = flyff_server::runtime::start(o).unwrap();
    let watch = Watch::new(&s, false);
    let host = hook(&s, &watch);
    let t = Instant::now();
    let limit = Duration::from_secs(60 + u64::from(count));
    while watch.bots.lock().values().filter(|b| b.thinks).count() < count as usize {
        assert!(t.elapsed() < limit, "not all bots came");
        std::thread::sleep(Duration::from_millis(50));
    }
    eprintln!("all in after {:?}", t.elapsed());
    let telemetry = s.telemetry();
    let ticks = || telemetry.tick.load(Ordering::Relaxed);
    let (from, before) = (ticks(), watch.seen());
    std::thread::sleep(Duration::from_secs(seconds));
    let (to, seen) = (ticks(), watch.seen());

    let wrong = report("on a live clock", &seen);
    let shares = seen
        .iter()
        .map(|(i, b)| (b.thoughts - before[i].thoughts) as f64 / (to - from) as f64);
    let least = shares.fold(1.0, f64::min);
    let all: u32 = seen.values().map(Seen::kills).sum();
    eprintln!(
        "{} ticks, {all} kills, the slowest bot had a look at {least:.3} of them",
        to - from
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(least > 0.9, "a bot was asked in {least:.3} of the ticks");
    assert!(all >= kills, "{all} kills");
    assert_eq!(seen.len(), count as usize);
    host.stop();
    assert_eq!(s.shutdown(0), 0);
}

/// 30 bots are more than one thread steps.
#[test]
fn they_hunt_on_a_live_clock_on_two_threads() {
    live(30, 90, 30);
}

#[test]
#[ignore = "ten minutes of real time: run by hand, on a quiet PC"]
fn a_hundred_hunt_on_a_live_clock_on_four_threads() {
    live(100, 600, 1000);
}
