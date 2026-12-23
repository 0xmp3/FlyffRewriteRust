//! Load baseline (issue #159, playerbots piece 2 of 8): what a server tick costs with 50, 100 and 200 players who walk
//! and fight, measured before any bot exists. Piece 8 compares its numbers with these.
//!
//! Not a rule test and no pass mark: every test here is `#[ignore]`. One case is one test, so one process: its memory
//! is its own. Run them one at a time on a quiet PC (`--no-capture` does both: shows the table, one test at a time):
//!
//! ```text
//! cargo nextest run --cargo-profile fasttest -p ours-actor --run-ignored only --no-capture \
//!     -E 'test(/^many_players::/)'
//! ```
//!
//! **What a case is.** One VS19 server, [`Case::players`] actors as Mercenary 30 with a sword (`/preset merc30field`,
//! up to level 60 where the monsters are stronger; `/undying2`: they take damage and never die), a warm-up, then
//! [`SECONDS`] of game time:
//! - **crowd**: everyone round one spot, and one living monster per player there (`/cn` refills them), so everyone
//!   sees everyone;
//! - **spread**: every player at a place of their own over Madrigal, on the monsters the world itself spawns there;
//! - **empty**: the server alone, no player (the zero line).
//!
//! A player walks to a random point round their spot, walks to the nearest free monster, swings until it dies, and
//! starts again; a spread one who hits nothing for [`MOVE_ON`] ticks is sent to another place. Only plain client
//! messages ([`Actor::send`]) go into the measured ticks: `DestPosReq`, `SetDestObjReq`, `MeleeAttackReq`.
//!
//! **What is measured.** The server's own tick time (`Telemetry`: start to end of the tick, on the game thread), its
//! phases, and the memory of this process (server and harness; read through PowerShell, so on Windows). The harness
//! decodes what the players receive between the ticks, on its own thread, so that is not in the tick time. The ticks
//! run in real time (one per 66.7 ms) and the server's wall clock is moved by exactly one tick per tick, so attack
//! speed and timers are those of a live server.
//!
//! **Unmeasured ticks.** A walk request carries the client's own position, which these players (no client simulation)
//! have to ask for. Every [`POLL`]th tick asks for all positions at once, refills the crowd's monsters and sends
//! players to other places; that tick is left out of the numbers. 17 shares no factor with the server's 15- and 16-tick
//! passes, so none of them hides there.
//!
//! **Not covered:** the network (the gateway's socket writes; the actor's sink takes the encoded batches), the web
//! client, a player's login, skills, parties, looting (the drops stay on the ground until they expire), and hours of
//! play.
//!
//! `OURS_LOAD_SECONDS=20` shortens a run, `OURS_LOAD_FLAT_OUT=1` does not wait between ticks (debugging only: idle time
//! between ticks is part of a live server).

#![allow(
    clippy::unwrap_used,
    clippy::print_stderr,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::cast_precision_loss
)]

use crate::common;

use common::{must, start};
use flyff_common::ObjId;
use flyff_common::WorldId;
use flyff_common::rt::{ReplyRx, Telemetry, TickPhase, WorldPhase, reply_pair};
use flyff_common::time::UnixMs;
use flyff_game::GameInput;
use flyff_game::admin::{AdminConnId, AdminQuery, AdminQueryResult, AdminViewOp};
use flyff_game::input::{AdminActor, AdminCmd, OwnerVia};
use flyff_game::tick::WallClockSource;
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Req;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::combat::ATK1;
use ours_actor::systems::movement::OBJSTA_STAND;
use ours_actor::{Actor, EventLog};
use ours_testkit::TestServer;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Game seconds measured per case.
const SECONDS: u32 = 60;
/// Game seconds the players play before the measuring starts.
const WARM_UP: u32 = 45;
/// Ticks without a hit after which a spread player moves on to another place (no monster left, or none in reach).
const MOVE_ON: u64 = 600;
/// Places kept free for those.
const SPARE: usize = 40;
const TICKS_PER_SECOND: u32 = 15;
/// One tick in real time.
const TICK: Duration = Duration::from_nanos(66_666_667);
/// Every how many ticks the unmeasured one comes.
const POLL: u32 = 17;
/// Madrigal.
const WORLD: u32 = 1;
/// The levels of the monsters hunted: nearly all of Madrigal's fields, up to what a Mercenary (level 60 at most) hunts.
const LEVELS: std::ops::RangeInclusive<u32> = 5..=55;
/// The crowd's spot: the flat field south of Flaris (the place of `/preset merc30field`).
const CROWD_AT: [f32; 2] = [6922.0, 2942.0];
/// The level of the crowd's monsters.
const CROWD_LEVEL: u32 = 15;
/// How far from their spot a player walks between two fights (m, on each axis).
const ROAM: f32 = 10.0;
/// How far from their spot a player looks for a monster (m).
const HUNT: f32 = 45.0;
/// Spread: how many of a respawn line's monsters one player has.
const PER_PLAYER: u32 = 4;
/// The most a player can walk between two polls (m; 0.4 a tick, and room to spare). A longer way is no walk: a portal took
/// the player away.
const LEAP: f32 = 20.0;
/// The least a player walks in the measured time to count as walking (m): one short trip.
const WALKED: f32 = 3.0;
/// Ticks on the way to a monster (0.4 m a tick), or without a hit on it, after which a player gives it up.
const GIVE_UP: u64 = 250;

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Empty,
    Crowd,
    Spread,
}

struct Case {
    name: &'static str,
    players: usize,
    layout: Layout,
}

#[test]
#[ignore = "a load measurement: minutes long, needs a quiet PC (run by hand, one at a time)"]
fn empty_server() {
    run(&Case {
        name: "empty server",
        players: 0,
        layout: Layout::Empty,
    });
}

macro_rules! cases {
    ($($test:ident: $players:literal $layout:ident;)*) => {$(
        #[test]
        #[ignore = "a load measurement: minutes long, needs a quiet PC (run by hand, one at a time)"]
        fn $test() {
            run(&Case { name: stringify!($test), players: $players, layout: Layout::$layout });
        }
    )*};
}

cases! {
    crowd_050: 50 Crowd;
    crowd_100: 100 Crowd;
    crowd_200: 200 Crowd;
    spread_050: 50 Spread;
    spread_100: 100 Spread;
    spread_200: 200 Spread;
}

/// What a player is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    /// Nothing to do: walks somewhere at the next poll.
    Idle,
    /// Walking to a random point; then looks for a monster.
    Roaming,
    /// Walking to this monster since this tick.
    Closing(u32, u64),
    /// Swinging at this monster; the tick of the last hit (or of the first swing).
    Fighting(u32, u64),
}

struct Player<'h> {
    actor: Actor<'h>,
    doing: Doing,
    /// Where the player hunts.
    spot: [f32; 2],
    /// The tick of the last hit, or of the arrival at the spot.
    lucky: u64,
    /// The position on the server at the last poll (`None` just after a move to another spot).
    at: Option<[f32; 3]>,
    /// Metres walked, by the polls, since the measuring began.
    walked: f32,
    hits: u32,
    kills: u32,
}

/// A monster as the players saw it last.
struct Monster {
    at: [f32; 2],
    taken: bool,
}

/// The measured ticks of a case.
#[derive(Default)]
struct Times {
    total: Vec<u64>,
    phases: [u64; TickPhase::ALL.len()],
    world: [u64; WorldPhase::ALL.len()],
}

impl Times {
    /// Adds the tick that just ended.
    fn add(&mut self, t: &Telemetry) {
        self.total.push(last_tick_ns(t));
        for (sum, last) in self.phases.iter_mut().zip(&t.last_phase_ns) {
            *sum += last.load(Ordering::Relaxed);
        }
        for (sum, last) in self.world.iter_mut().zip(&t.last_world_ns) {
            *sum += last.load(Ordering::Relaxed);
        }
    }

    fn average(&self) -> f64 {
        ms(self.total.iter().sum::<u64>()) / self.total.len() as f64
    }

    /// The value that `percent` of the ticks do not exceed (nearest rank).
    fn percentile(&self, percent: usize) -> f64 {
        let mut v = self.total.clone();
        v.sort_unstable();
        ms(v[(v.len() * percent).div_ceil(100).max(1) - 1])
    }

    fn worst(&self) -> f64 {
        ms(self.total.iter().copied().max().unwrap_or(0))
    }
}

fn last_tick_ns(t: &Telemetry) -> u64 {
    t.last_tick_end_ns
        .load(Ordering::Relaxed)
        .saturating_sub(t.tick_start_ns.load(Ordering::Acquire))
}

fn ms(ns: u64) -> f64 {
    ns as f64 / 1e6
}

/// Small repeatable random numbers for the players' choices (xorshift).
struct Rng(u64);

impl Rng {
    /// In `-1.0..=1.0`.
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % 2001) as f32 / 1000.0 - 1.0
    }
}

/// The working set and the private bytes of this process, MB.
fn memory() -> (f64, f64) {
    let script = format!(
        "$p = Get-Process -Id {}; \"$($p.WorkingSet64) $($p.PrivateMemorySize64)\"",
        std::process::id()
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .expect("powershell (the memory figures are read through it)");
    let text = String::from_utf8_lossy(&out.stdout);
    let mb: Vec<f64> = text
        .split_whitespace()
        .filter_map(|v| v.parse::<f64>().ok())
        .map(|b| b / 1_048_576.0)
        .collect();
    assert_eq!(mb.len(), 2, "no memory figures: {text:?}");
    (mb[0], mb[1])
}

/// A place to hunt.
#[derive(Clone, Copy, Debug)]
struct Place {
    prop: u32,
    level: u32,
    x: f32,
    z: f32,
}

fn send_query(server: &TestServer, q: AdminQuery) -> ReplyRx<AdminQueryResult> {
    let (reply, rx) = reply_pair();
    server
        .handle()
        .game_sender()
        .send(GameInput::AdminView {
            conn: AdminConnId(0),
            op: AdminViewOp::Query { q, reply },
        })
        .unwrap();
    rx
}

/// Places at Madrigal's respawn lines of walking monsters of [`LEVELS`], one per [`PER_PLAYER`] monsters alive (on the
/// diagonal of the line's rectangle), and every prop on those lines.
fn places(server: &TestServer) -> (Vec<Place>, BTreeSet<u32>) {
    let rx = send_query(server, AdminQuery::SpawnStatus(WorldId(WORLD)));
    server.step(1).unwrap();
    let AdminQueryResult::Spawns(s) = rx.try_recv().unwrap() else {
        panic!("no spawn status")
    };
    let lines: Vec<_> = s
        .lines
        .iter()
        .filter(|l| LEVELS.contains(&l.level) && !l.flying && !l.fixed && l.alive >= PER_PLAYER)
        .collect();
    let places = lines
        .iter()
        .flat_map(|l| {
            let n = (l.alive / PER_PLAYER).max(1);
            (0..n).map(move |i| {
                let part = (2 * i + 1) as f32 / (2 * n) as f32;
                let along = |a: i32, b: i32| a as f32 + (b - a) as f32 * part;
                Place {
                    prop: l.prop,
                    level: l.level,
                    x: along(l.rect[0], l.rect[2]),
                    z: along(l.rect[1], l.rect[3]),
                }
            })
        })
        .collect();
    (places, lines.iter().map(|l| l.prop).collect())
}

/// `n` of the places, each as far as it can be from those already taken (farthest first).
fn far_apart(all: &[Place], n: usize) -> Vec<Place> {
    let mut left = all.to_vec();
    let mut out = vec![left.swap_remove(0)];
    while out.len() < n {
        let gap = |p: &Place| {
            out.iter()
                .map(|q| (p.x - q.x).hypot(p.z - q.z))
                .fold(f32::MAX, f32::min)
        };
        let best = (0..left.len())
            .max_by(|a, b| gap(&left[*a]).total_cmp(&gap(&left[*b])))
            .expect("fewer places than players");
        out.push(left.swap_remove(best));
    }
    out
}

/// The running case.
struct World<'h> {
    server: &'h TestServer,
    telemetry: std::sync::Arc<Telemetry>,
    players: Vec<Player<'h>>,
    monsters: BTreeMap<u32, Monster>,
    props: BTreeSet<u32>,
    /// Free places of the spread layout, the next one first.
    spare: std::collections::VecDeque<Place>,
    /// The crowd's place: refilled to one monster per player.
    refill: Option<Place>,
    rng: Rng,
    /// The server's wall clock, in ticks since `epoch_ms`.
    epoch_ms: i64,
    clock_ticks: i64,
    due: Instant,
    paced: bool,
    /// Ticks that started more than half a tick late (the harness was too slow to keep real time).
    late: u32,
}

impl World<'_> {
    /// Runs one tick at its time, then takes and acts on what every player received.
    fn tick(&mut self) {
        self.step();
        self.receive();
        self.give_up();
    }

    /// Waits for the tick's time, moves the server's wall clock by one tick and runs the tick.
    fn step(&mut self) {
        self.clock_ticks += 1;
        let wall = self.epoch_ms + self.clock_ticks * 1000 / i64::from(TICKS_PER_SECOND);
        assert!(
            self.server
                .handle()
                .wall_clock()
                .set_manual_ms(UnixMs(wall))
        );
        if self.paced {
            self.due += TICK;
            let now = Instant::now();
            if now < self.due {
                std::thread::sleep(self.due - now);
            } else if now - self.due > TICK / 2 {
                self.late += 1;
                self.due = now;
            }
        }
        self.server.step(1).unwrap();
    }

    /// Decodes what the players got: the monsters they see, their hits and kills.
    fn receive(&mut self) {
        for p in &mut self.players {
            must(p.actor.drain());
            let me = p.actor.obj_id;
            // the log of one tick is enough: kept, it would be the harness's memory in the numbers
            let log = std::mem::take::<EventLog>(&mut p.actor.log);
            for e in &log {
                match &e.msg {
                    Msg::SpawnNpc(s) => {
                        if let Some(o) = &s.obj
                            && self.props.contains(&o.index)
                            && let Some(at) = &o.pos
                        {
                            self.monsters.entry(e.obj_id).or_insert(Monster {
                                at: [at.x, at.z],
                                taken: false,
                            });
                        }
                    }
                    Msg::DestPosNtf(d) => {
                        if let (Some(m), Some(at)) = (self.monsters.get_mut(&e.obj_id), &d.pos) {
                            m.at = [at.x, at.z];
                        }
                    }
                    Msg::Damage(d) if d.attacker == me => {
                        p.hits += 1;
                        p.lucky = e.tick;
                        if p.doing.target() == Some(e.obj_id) {
                            p.doing = Doing::Fighting(e.obj_id, e.tick);
                            swing(&mut p.actor, e.obj_id);
                        }
                    }
                    Msg::MoverDeath(d) => {
                        self.monsters.remove(&e.obj_id);
                        if d.attacker == me {
                            p.kills += 1;
                        }
                        if p.doing.target() == Some(e.obj_id) {
                            p.doing = Doing::Idle;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Players whose monster is gone, or who neither reach nor hit it, look for another.
    fn give_up(&mut self) {
        for p in &mut self.players {
            if let Doing::Closing(id, since) | Doing::Fighting(id, since) = p.doing {
                let late = p.actor.now() > since + GIVE_UP;
                match self.monsters.get_mut(&id) {
                    Some(m) if late => m.taken = false,
                    Some(_) => continue,
                    None => {}
                }
                p.doing = Doing::Idle;
            }
        }
    }

    /// The unmeasured tick: every player's position, the crowd's monsters, and what each player who stands or idles
    /// does next.
    fn poll(&mut self) {
        let asked: Vec<_> = self
            .players
            .iter()
            .map(|p| {
                send_query(
                    self.server,
                    AdminQuery::InspectObject(ObjId(p.actor.obj_id)),
                )
            })
            .collect();
        if let Some(place) = self.refill {
            // each new monster at another player's feet
            let missing = self.players.len().saturating_sub(self.monsters.len());
            for p in self.players.iter().take(missing) {
                gm(
                    self.server,
                    &p.actor.name,
                    &format!("/cn {} 1 0", place.prop),
                );
            }
        }
        let mut moved = BTreeSet::new();
        for (i, p) in self.players.iter_mut().enumerate() {
            if p.actor.now() > p.lucky + MOVE_ON
                && let Some(spot) = self.spare.pop_front()
            {
                if let Some(m) = p.doing.target().and_then(|id| self.monsters.get_mut(&id)) {
                    m.taken = false;
                }
                go(self.server, &p.actor.name, &spot);
                self.spare.push_back(spot);
                (p.spot, p.doing) = ([spot.x, spot.z], Doing::Idle);
                (p.lucky, p.at) = (p.actor.now(), None);
                moved.insert(i);
            }
        }
        self.tick();
        for (i, rx) in asked.into_iter().enumerate() {
            let AdminQueryResult::Object(d) = rx.try_recv().unwrap() else {
                panic!("no position of player {i}")
            };
            if moved.contains(&i) {
                continue;
            }
            let p = &mut self.players[i];
            let now = [d.x, d.y, d.z];
            let Some(then) = p.at.replace(now) else {
                continue;
            };
            let step = (now[0] - then[0]).hypot(now[2] - then[2]);
            if step <= LEAP {
                p.walked += step;
            }
            // an idle one may still walk: a follow goes on after its target was given up
            if step < 0.05 || p.doing == Doing::Idle {
                self.decide(i, now);
            }
        }
    }

    /// What a player who stands, or has nothing to do, does next.
    fn decide(&mut self, i: usize, at: [f32; 3]) {
        let p = &mut self.players[i];
        match p.doing {
            Doing::Fighting(..) => {}
            Doing::Idle => {
                let to = pb::Vec3 {
                    x: p.spot[0] + ROAM * self.rng.unit(),
                    y: at[1],
                    z: p.spot[1] + ROAM * self.rng.unit(),
                };
                let start = Some(stamp(p, at));
                send(
                    &mut p.actor,
                    Req::DestPosReq(pb::DestPosReq {
                        pos: Some(to),
                        forward: true,
                        start,
                    }),
                );
                p.doing = Doing::Roaming;
            }
            Doing::Roaming => {
                // the nearest free one, more or less: a monster out of reach is not picked for ever
                let mut free: Option<(f32, u32)> = None;
                for (id, m) in &self.monsters {
                    let far = (m.at[0] - p.spot[0]).hypot(m.at[1] - p.spot[1]) > HUNT;
                    if m.taken || far || !p.actor.in_view.contains(id) {
                        continue;
                    }
                    let away = (m.at[0] - at[0]).hypot(m.at[1] - at[2]);
                    let score = away * (2.0 + self.rng.unit());
                    if free.is_none_or(|(best, _)| score < best) {
                        free = Some((score, *id));
                    }
                }
                let Some((_, id)) = free else {
                    p.doing = Doing::Idle;
                    return;
                };
                if let Some(m) = self.monsters.get_mut(&id) {
                    m.taken = true;
                }
                let start = Some(stamp(p, at));
                send(
                    &mut p.actor,
                    Req::SetDestObjReq(pb::SetDestObjReq {
                        target_obj_id: id,
                        range: 1.0,
                        start,
                    }),
                );
                p.doing = Doing::Closing(id, p.actor.now());
            }
            Doing::Closing(id, _) => {
                p.doing = Doing::Fighting(id, p.actor.now());
                swing(&mut p.actor, id);
            }
        }
    }

    /// Runs `ticks` ticks, every [`POLL`]th an unmeasured one; the measured ones go into `times`.
    fn run(&mut self, ticks: u32, times: &mut Times) {
        for i in 1..=ticks {
            if i % POLL == 0 {
                self.poll();
            } else {
                self.tick();
                times.add(&self.telemetry);
            }
        }
    }
}

impl Doing {
    fn target(self) -> Option<u32> {
        match self {
            Doing::Closing(id, _) | Doing::Fighting(id, _) => Some(id),
            Doing::Idle | Doing::Roaming => None,
        }
    }
}

fn send(a: &mut Actor<'_>, m: Req) {
    must(a.send(m));
}

fn swing(a: &mut Actor<'_>, target: u32) {
    let m = pb::MeleeAttackReq {
        atk_msg: ATK1,
        target,
        param2: 0,
        param3: 0,
    };
    send(a, Req::MeleeAttackReq(m));
}

/// "I stand here, now": the client's half of a walk request (4 frames a tick; the server clamps it to its now).
fn stamp(p: &Player<'_>, at: [f32; 3]) -> pb::ClientStamp {
    pb::ClientStamp {
        client_frame: u32::try_from((p.actor.now() + 1) * 4).unwrap_or(u32::MAX),
        pos: Some(pb::Vec3 {
            x: at[0],
            y: at[1],
            z: at[2],
        }),
        angle: 0.0,
        state: OBJSTA_STAND,
        state_flags: 0,
    }
}

/// Queues a GM line as `name`, without waiting for the answer.
fn gm(server: &TestServer, name: &str, line: &str) {
    let (reply, _) = reply_pair();
    server
        .handle()
        .game_sender()
        .send(GameInput::Admin {
            cmd: AdminCmd::RunLine {
                line: line.to_owned(),
                as_character: Some(name.to_owned()),
            },
            actor: AdminActor::Owner {
                via: OwnerVia::Local,
                remote: IpAddr::V4(Ipv4Addr::LOCALHOST),
            },
            reply,
        })
        .unwrap();
}

/// Sends player `name` to `spot`, strong enough for its monsters: the preset's level 30, or five levels above them.
fn go(server: &TestServer, name: &str, spot: &Place) {
    let level = (spot.level + 5).clamp(30, 60);
    gm(server, name, &format!("/level mercenary {level}"));
    gm(
        server,
        name,
        &format!("/stat str {}", 60 + 8 * (level - 30)),
    );
    gm(
        server,
        name,
        &format!("/teleport {WORLD} {} {}", spot.x, spot.z),
    );
}

fn run(case: &Case) {
    let Some(server) = start() else { return };
    let seconds = std::env::var("OURS_LOAD_SECONDS")
        .ok()
        .map_or(SECONDS, |v| v.parse().unwrap());
    let telemetry = server.handle().telemetry();
    server.step(TICKS_PER_SECOND * 10).unwrap();
    let (places, props) = places(&server);
    let (before, _) = memory();

    let monster = places
        .iter()
        .min_by_key(|p| p.level.abs_diff(CROWD_LEVEL))
        .unwrap();
    let crowd = Place {
        x: CROWD_AT[0],
        z: CROWD_AT[1],
        ..*monster
    };
    let spots = match case.layout {
        Layout::Empty => Vec::new(),
        Layout::Crowd => vec![crowd; case.players],
        Layout::Spread => far_apart(&places, case.players + SPARE),
    };
    let mut players: Vec<Player<'_>> = Vec::new();
    for (i, spot) in spots.iter().take(case.players).enumerate() {
        let mut actor = must(Actor::spawn(&server, &format!("Load{i:03}")));
        must(actor.gm("/preset merc30field"));
        must(actor.gm("/undying2"));
        go(&server, &actor.name, spot);
        players.push(Player {
            actor,
            doing: Doing::Idle,
            spot: [spot.x, spot.z],
            lucky: telemetry.tick.load(Ordering::Relaxed),
            at: None,
            walked: 0.0,
            hits: 0,
            kills: 0,
        });
    }
    let clock = server.handle().wall_clock();
    clock.set_source(WallClockSource::Manual);
    let mut w = World {
        server: &server,
        telemetry: telemetry.clone(),
        players,
        monsters: BTreeMap::new(),
        spare: spots.iter().skip(case.players).copied().collect(),
        props,
        refill: (case.layout == Layout::Crowd).then_some(crowd),
        rng: Rng(0x9e37_79b9_7f4a_7c15),
        epoch_ms: clock.now_ms().0,
        clock_ticks: 0,
        due: Instant::now(),
        paced: std::env::var_os("OURS_LOAD_FLAT_OUT").is_none(),
        late: 0,
    };
    w.receive();
    w.run(WARM_UP * TICKS_PER_SECOND, &mut Times::default());

    for p in &mut w.players {
        (p.walked, p.hits, p.kills) = (0.0, 0, 0);
    }
    w.late = 0;
    let (msgs, bytes) = (
        telemetry.out_msgs.load(Ordering::Relaxed),
        telemetry.out_bytes.load(Ordering::Relaxed),
    );
    let ticks = seconds * TICKS_PER_SECOND;
    let mut t = Times::default();
    w.run(ticks, &mut t);
    let per_tick = |now: u64, then: u64| (now - then) as f64 / f64::from(ticks);
    let msgs = per_tick(telemetry.out_msgs.load(Ordering::Relaxed), msgs);
    let bytes = per_tick(telemetry.out_bytes.load(Ordering::Relaxed), bytes);
    let (working_set, private) = memory();
    let rx = send_query(&server, AdminQuery::Census(WorldId(WORLD)));
    server.step(1).unwrap();
    let AdminQueryResult::Census(census) = rx.try_recv().unwrap() else {
        panic!("no census")
    };

    report(
        case,
        &w,
        &t,
        seconds,
        [before, working_set, private],
        [msgs, bytes],
    );
    eprintln!(
        "monsters in Madrigal: {} alive, {} awake (a player sees them)",
        census.alive, census.awake
    );
    let online = telemetry.players_in_world.load(Ordering::Relaxed);
    check(case, &w, online, seconds);
}

fn report(case: &Case, w: &World<'_>, t: &Times, seconds: u32, mem: [f64; 3], out: [f64; 2]) {
    let n = case.players.max(1) as f64;
    let sees = w
        .players
        .iter()
        .map(|p| {
            w.players
                .iter()
                .filter(|q| p.actor.in_view.contains(&q.actor.obj_id))
                .count()
        })
        .sum::<usize>() as f64
        / n;
    let sum = |f: fn(&Player<'_>) -> f64| w.players.iter().map(f).sum::<f64>();
    eprintln!(
        "---- {}: {seconds} s, {} ticks measured ----",
        case.name,
        t.total.len()
    );
    eprintln!(
        "tick: average {:.2} ms, p95 {:.2} ms, worst {:.2} ms",
        t.average(),
        t.percentile(95),
        t.worst()
    );
    eprintln!(
        "memory: working set {:.0} MB (before the players {:.0} MB), private {:.0} MB",
        mem[1], mem[0], mem[2]
    );
    let ticks = t.total.len() as f64;
    let part = |names: Vec<&str>, sums: &[u64]| {
        names
            .iter()
            .zip(sums)
            .map(|(name, ns)| format!("{name} {:.2}", ms(*ns) / ticks))
            .collect::<Vec<_>>()
            .join(", ")
    };
    eprintln!(
        "phases (ms per tick): {}",
        part(TickPhase::ALL.iter().map(|p| p.name()).collect(), &t.phases)
    );
    eprintln!(
        "worlds, by step (ms per tick): {}",
        part(WorldPhase::ALL.iter().map(|p| p.name()).collect(), &t.world)
    );
    eprintln!(
        "sent: {:.0} messages, {:.1} KB per tick",
        out[0],
        out[1] / 1024.0
    );
    if w.players.is_empty() {
        return;
    }
    eprintln!(
        "players: {:.1} others in view, {:.0} m walked, {:.1} hits, {:.1} kills each; {} late ticks",
        sees,
        sum(|p| f64::from(p.walked)) / n,
        sum(|p| f64::from(p.hits)) / n,
        sum(|p| f64::from(p.kills)) / n,
        w.late
    );
}

/// The players really played: all of them are in the world, all but a few (one long fight, a spot without a monster in
/// reach) walked and hit something, and monsters died: one per player and minute at least.
fn check(case: &Case, w: &World<'_>, online: u64, seconds: u32) {
    assert_eq!(online as usize, case.players, "players in the world");
    let list = |idle: &dyn Fn(&Player<'_>) -> bool| -> Vec<String> {
        w.players
            .iter()
            .filter(|p| idle(p))
            .map(|p| {
                format!(
                    "{} at {:?}: {:.0} m, {} hits, {} kills, {:?}",
                    p.actor.name, p.at, p.walked, p.hits, p.kills, p.doing
                )
            })
            .collect()
    };
    let stood = list(&|p| p.walked < WALKED);
    assert!(
        stood.len() <= case.players / 20,
        "players who did not walk: {stood:#?}"
    );
    let peaceful = list(&|p| p.hits == 0);
    assert!(
        peaceful.len() <= case.players / 20,
        "players who hit nothing: {peaceful:#?}"
    );
    let kills: usize = w.players.iter().map(|p| p.kills as usize).sum();
    assert!(
        kills * 60 >= case.players * seconds as usize,
        "only {kills} monsters died in {seconds} s"
    );
}
