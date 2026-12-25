//! The load check: what a hundred bots cost, beside a hundred test players (`ours-actor`) at the same places (#165).
//!
//! Five measurements, each `#[ignore]`d, each a process of its own: bots and players, in one crowd and spread out. Run
//! them by turns on a quiet PC, on one build, and at least three times each: runs differ by about 20 %.
//!
//! ```text
//! cargo nextest run --cargo-profile fasttest -p ours-bots-tests --run-ignored only --no-capture -E 'test(/^trial::load::/)'
//! ```
//!
//! **The places.** Test players and bots have the same levels, 1 to 120 as the roster gives them (`OURS_LEVELS=60`: as in the check
//! of stage 2). The bots are of all classes, go to town and travel. The
//! test players have what a bot of their level has too, a second weapon from 60 on and the finished set from 70 on, but all are
//! Mercenaries from level 15 on and Blades from 60 on: they only swing, and use no skills.
//! - **spread**: at the homes that the server deals the bots, all over Madrigal. Each test player gets the home of the bot of
//!   its number ([`homes_of_bots`]).
//! - **crowd**: everybody on one field of 48 m. The bots get there because their hunting grounds are made from changed
//!   data, in which all monsters live on that field ([`one_field`]); the server's own data are not changed. As in
//!   `many_players.rs`, `/cn` keeps one living monster there for each player. Every kind of Madrigal lives there, not only one of
//!   each level, and each in its part of the field ([`PARTS`]): so there are homes for all.
//!
//! - **travel**, bots only: all begin in Flaris and are measured from the start on, for two minutes. That is the worst that
//!   trips and journeys can cost: two in three leave for another continent, most of them by way of a shop that sells the
//!   Blinkwing, and all look for the way to their ground.
//!
//! **The measuring** is that of `ours-actor`'s `many_players.rs`: the server's own time for a tick, in real time, one
//! tick every 66.7 ms; every [`POLL`]th tick is left out, for bots too. Before it they play seven minutes of game time as
//! fast as the PC can and 20 seconds in real time: by then the first of them run out of something and go to town.
//!
//! **A round of thinking** begins when the server's tick has ended, and is over when the last of all bots has had its
//! look at that tick: with the wait until its thread wakes up, the work of all bodies, and all brains. **A thread's time** is
//! from the beginning of its first bot's thoughts to the end of its last one's. Where one bot's look came a tick late, that tick in
//! between counts too: the worst values look worse than they are.
//!
//! **Lines and legs** are the two dearest questions to the map: whether a straight way is open, and the last step of a search that
//! found a way, which also straightens its legs. The steps before that one, and searches that fail, are not in it.
//!
//! **Processor time** is that of the whole process. With test players that contains the harness which plays them on one
//! thread, with bots the bots themselves.
//!
//! The limits of the issue are not checked here, as no single run can: they compare medians of runs. Each run prints one
//! line that begins with `RESULT`.

#![allow(clippy::indexing_slicing)]

use super::*;
use flyff_common::defs::define::OT_MOVER;
use flyff_common::defs::neuz::{PARTS_LWEAPON, PARTS_RWEAPON};
use flyff_common::rt::ReplyRx;
use flyff_common::{ObjId, WorldId};
use flyff_data::GameData;
use flyff_game::admin::actions::grants::{GrantBatch, GrantMode, GrantNow, ItemSpec, KeepUntil};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Req;
use flyff_proto::pb::server_msg::Msg;
use flyff_sim::types::{OBJMSG_ATK1, OBJSTA_STAND};
use ours_actor::EventLog;
use ours_actor::systems::{gm, items};
use ours_bots::roster::bands::Homes;
use ours_bots::roster::classes::{FIRST_JOB_LEVEL, job_name};
use ours_bots::roster::levels::{Start, level_within};
use ours_bots::roster::names;
use ours_bots::types::BotIndex;
use ours_bots::world::path::Maps;
use std::collections::BTreeSet;

const COUNT: u32 = 100;
/// The highest level of bots and test players.
const HIGHEST: u32 = 120;
/// Game time before the measuring: as fast as it goes, then in real time.
const PLAY: u64 = 7 * MINUTE;
const CALM: u64 = 20 * SECOND;
/// The measured time.
const MEASURED: u64 = MINUTE;
/// Every how many ticks the unmeasured one comes.
const POLL: u64 = 17;
/// One tick in real time.
const TICK: Duration = Duration::from_nanos(66_666_667);
/// The crowd's field: the flat one south of Flaris.
const FIELD: [i32; 4] = [6898, 2918, 6946, 2966];
/// The field is dealt out in so many parts a side. Each is a spot of its own with a few kinds of monsters: one spot has room for 15 bots
/// only, and those of the highest levels all hunt the same few levels (`hunt::hunts_as`).
const PARTS: i32 = 4;
/// Madrigal's data.
const MADRIGAL: &str = "wdmadrigal";
/// Ticks without a hit after which a test player gives its monster up.
const GIVE_UP: u64 = 250;
/// How far from the middle of its ground a test player looks for a monster, metres.
const HUNT: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Layout {
    Crowd,
    Spread,
    Travel,
}

#[test]
#[ignore = "a load measurement: minutes long, needs a quiet PC (run by hand, one at a time)"]
fn bots_crowd() {
    run("bots", Layout::Crowd);
}

#[test]
#[ignore = "a load measurement: minutes long, needs a quiet PC (run by hand, one at a time)"]
fn players_crowd() {
    run("players", Layout::Crowd);
}

#[test]
#[ignore = "a load measurement: minutes long, needs a quiet PC (run by hand, one at a time)"]
fn bots_spread() {
    run("bots", Layout::Spread);
}

#[test]
#[ignore = "a load measurement: minutes long, needs a quiet PC (run by hand, one at a time)"]
fn players_spread() {
    run("players", Layout::Spread);
}

#[test]
#[ignore = "a load measurement: minutes long, needs a quiet PC (run by hand, one at a time)"]
fn bots_travel() {
    run("bots", Layout::Travel);
}

// ---- the places ----

/// One kind of monster for each level from 1 to the last, or of the nearest level that has one: of Madrigal's hunting grounds.
fn kinds(grounds: &Grounds) -> Vec<u32> {
    (1..=top())
        .map(|level| {
            let here = grounds.list().iter().filter(|g| g.area.world.0 == 1);
            let g = here.min_by_key(|g| g.level.abs_diff(level));
            g.expect("a ground").monster
        })
        .collect()
}

/// Every kind of monster that Madrigal has a hunting ground of, up to the highest level.
fn all_kinds(grounds: &Grounds) -> BTreeSet<u32> {
    let all = grounds.list().iter();
    all.filter(|g| g.area.world.0 == 1 && g.level <= top())
        .map(|g| g.monster)
        .collect()
}

/// The data with these monsters on [`FIELD`], enough of each kind for the most bots a ground can hold, and no others in Madrigal.
fn one_field(data: &GameData, kinds: &BTreeSet<u32>) -> GameData {
    let mut data = data.clone();
    let folder = data.worlds.folders.get_mut(MADRIGAL).unwrap();
    let line = folder.respawns.iter().find(|r| r.obj_type == OT_MOVER);
    let line = line.unwrap().clone();
    let [x, z, x2, _] = FIELD;
    let side = (x2 - x) / PARTS;
    folder.respawns = (0..)
        .zip(kinds)
        .map(|(n, kind)| {
            let mut l = line.clone();
            l.index = *kind;
            l.max_count = 60;
            l.max_attack_num = 0;
            l.time_s = 20;
            let (x, z) = (x + n % PARTS * side, z + n / PARTS % PARTS * side);
            l.rect = [x, z, x + side, z + side];
            l
        })
        .collect();
    data
}

/// The levels go from 1 to this: `OURS_LEVELS`, or [`HIGHEST`].
fn top() -> u32 {
    std::env::var("OURS_LEVELS").map_or(HIGHEST, |l| l.parse().unwrap())
}

/// The level of bot and test player `i`.
fn level_of(i: u32) -> u32 {
    level_within(BotIndex(i), top())
}

/// The ground on which the server lets each new bot live, by the host's own rule.
fn homes_of_bots(grounds: &Grounds) -> Vec<Ground> {
    let mut homes = Homes::new(COUNT as usize);
    (0..COUNT)
        .map(|i| {
            let who = (BotIndex(i), names::personality(BotIndex(i)));
            let home = homes.settle(grounds, i as usize, who, level_of(i));
            grounds.get(home.expect("a home for each")).unwrap().clone()
        })
        .collect()
}

// ---- the test players ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    Idle,
    /// Walking to a random point; then looks for a monster.
    Roaming,
    /// Walking to this monster since this tick.
    Closing(u32, u64),
    /// Swinging at this monster; the tick of the last hit (or of the first swing).
    Fighting(u32, u64),
}

impl Doing {
    fn target(self) -> Option<u32> {
        match self {
            Doing::Closing(id, _) | Doing::Fighting(id, _) => Some(id),
            Doing::Idle | Doing::Roaming => None,
        }
    }
}

struct Player<'h> {
    actor: Actor<'h>,
    level: u32,
    home: Ground,
    doing: Doing,
    at: Option<[f32; 3]>,
    hits: u32,
    kills: u32,
}

struct Beast {
    at: [f32; 2],
    level: u32,
    taken: bool,
}

#[derive(Default)]
struct Players<'h> {
    all: Vec<Player<'h>>,
    monsters: BTreeMap<u32, Beast>,
    asked: Vec<ReplyRx<AdminQueryResult>>,
    rng: u64,
}

fn send(a: &mut Actor<'_>, m: Req) {
    a.send(m).unwrap_or_else(|e| panic!("{e}"));
}

fn swing(a: &mut Actor<'_>, target: u32) {
    let m = pb::MeleeAttackReq {
        atk_msg: OBJMSG_ATK1,
        target,
        param2: 0,
        param3: 0,
    };
    send(a, Req::MeleeAttackReq(m));
}

fn stamp(now: u64, at: [f32; 3]) -> pb::ClientStamp {
    pb::ClientStamp {
        client_frame: u32::try_from((now + 1) * 4).unwrap(),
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

fn line(a: &mut Actor<'_>, l: &str) {
    gm::line(a, l).unwrap_or_else(|e| panic!("{l}: {e}"));
}

/// What test player `i` starts with at `level`: as a bot's own start, a finished set from level 70 on.
fn start_of(data: &GameData, i: u32, level: u32) -> Start {
    let set = kit(
        data,
        BotIndex(i),
        Class::Blade,
        0,
        level,
        &Finery::default(),
    );
    Start::of(data, BotIndex(i), Class::Blade, 0, level).finished(set)
}

/// Test player `i` with the job and gear of `level`, its points spent. It cannot die.
fn grown<'h>(s: &'h TestServer, i: u32, level: u32) -> Actor<'h> {
    let data = s.handle().data();
    let start = start_of(&data, i, level);
    let mut a = Actor::spawn(s, &format!("Load{i:03}")).unwrap_or_else(|e| panic!("{e}"));
    // (up to the level of the job change this line makes Vagrants)
    line(&mut a, &format!("/lv {} {level}", job_name(start.job)));
    if level == FIRST_JOB_LEVEL {
        line(&mut a, &format!("/npcjob {}", job_name(start.job)));
    }
    // the sword of a new character: with it in the right hand a weapon for each hand goes into the left one, both of them
    let twice = |i: usize| start.gear[i + 1..].contains(&start.gear[i]);
    if (0..start.gear.len()).any(twice) || start.kit.iter().any(|p| p.part == Some(PARTS_LWEAPON)) {
        let mut worn = items::held(&a).into_iter().filter(|h| h.worn);
        let right = |id| data.item(id).is_some_and(|p| p.parts == PARTS_RWEAPON);
        if let Some(sword) = worn.find(|h| right(h.item_id)) {
            items::unequip(&mut a, sword.obj_id).unwrap_or_else(|e| panic!("{e}"));
        }
    }
    let wear = |a: &mut Actor<'_>, id: u32| {
        let held = items::held(a);
        let new = held.iter().find(|h| h.item_id == id && !h.worn);
        let new = new.unwrap_or_else(|| panic!("no item {id}")).obj_id;
        items::equip(a, new).unwrap_or_else(|e| panic!("{e}"));
    };
    for id in start.gear.iter().map(|p| p.item) {
        line(&mut a, &format!("/ci {id} 1"));
        wear(&mut a, id);
    }
    for (n, p) in (0..).zip(&start.kit) {
        give(s, &mut a, n, p);
        wear(&mut a, p.item);
    }
    // a bot has spent its points by the time it is measured
    line(&mut a, &format!("/stat str {}", 15 + 2 * (level - 1)));
    line(&mut a, "/undying2");
    a
}

/// Gives the finished piece `p`, the `n`th one of this player.
fn give(s: &TestServer, a: &mut Actor<'_>, n: u128, p: &Piece) {
    let item = ItemSpec {
        item_id: p.item,
        count: u16::try_from(p.count).unwrap(),
        upgrade: p.finish.upgrade,
        element: p.finish.element,
        element_level: p.finish.element_level,
        piercing: vec![p.card; usize::from(p.finish.cards)],
        keep_until: KeepUntil::None,
        ..Default::default()
    };
    let (reply, answer) = reply_pair();
    let batch = GrantBatch {
        request_id: u128::from(a.character.0) << 32 | n,
        mode: GrantMode::Direct,
        grants: vec![GrantNow {
            character: a.character,
            items: vec![item],
            gold: 0,
        }],
    };
    let input = GameInput::Admin {
        cmd: AdminCmd::GrantBatch(batch),
        actor: AdminActor::Owner {
            via: OwnerVia::Local,
            remote: IpAddr::V4(Ipv4Addr::LOCALHOST),
        },
        reply,
    };
    s.handle().game_sender().send(input).unwrap();
    a.wait_ticks(2).unwrap_or_else(|e| panic!("{e}"));
    let answer = answer.try_recv().unwrap();
    assert!(matches!(answer, AdminOutput::Granted(_)), "{answer:?}");
}

/// Test players have the levels, the job and the gear of the bots: all of it on, both weapons of a Blade too.
#[test]
fn test_players_are_as_grown_as_the_bots() {
    let Some(s) = server("", &[]) else { return };
    let data = s.handle().data();
    assert_eq!((0..COUNT).map(level_of).max(), Some(120));
    for (i, level) in [
        (0, 14),
        (1, 15),
        (2, 59),
        (3, 60),
        (4, 69),
        (5, 70),
        (6, 105),
        (7, 120),
    ] {
        let mut a = grown(&s, i, level);
        let sheet = a.detail().unwrap_or_else(|e| panic!("{e}"));
        let start = start_of(&data, i, level);
        assert_eq!((sheet.level, sheet.job), (level, start.job));
        let gear = start.gear.iter().map(|p| (p.item, 0));
        let set = start
            .kit
            .iter()
            .map(|p| (p.item, u32::from(p.finish.upgrade)));
        let mut wanted: Vec<_> = gear.chain(set).collect();
        let worn = items::held(&a).into_iter().filter(|h| h.worn);
        let mut worn: Vec<_> = worn.map(|h| (h.item_id, h.level)).collect();
        wanted.sort_unstable();
        worn.sort_unstable();
        assert_eq!(worn, wanted, "level {level}");
        a.leave().unwrap_or_else(|e| panic!("{e}"));
    }
}

/// The crowd's field has a home for each of the hundred, and half as many places again: a bot that leaves its ground has to find
/// another one. All of Madrigal has a home for each, too.
#[test]
fn there_is_a_home_for_everybody_in_the_load_check() {
    let Some(s) = server("", &[]) else { return };
    let data = s.handle().data();
    let maps = Maps::new(s.handle().derived().collision.clone(), &data);
    let grounds = Grounds::build(&data, &maps, SpawnRates::default());
    assert_eq!(homes_of_bots(&grounds).len(), COUNT as usize);
    let field = one_field(&data, &all_kinds(&grounds));
    let field = Grounds::build(&field, &maps, SpawnRates::default());
    let homes = homes_of_bots(&field);
    assert_eq!(homes.len(), COUNT as usize);
    let mut on = homes.iter().map(|g| on_field(g.entry.x, g.entry.z));
    assert!(on.all(|far| far < 0.0));
    let here = field.list().iter().filter(|g| g.area.world.0 == 1);
    let room: u32 = here.map(|g| g.room).sum();
    assert!(room >= COUNT * 3 / 2, "room for {room}");
}

impl<'h> Players<'h> {
    fn new(s: &'h TestServer, homes: &[Ground]) -> Self {
        let mut players = Self {
            rng: 0x9e37_79b9_7f4a_7c15,
            ..Self::default()
        };
        for (i, home) in (0..).zip(homes) {
            let level = level_of(i);
            let mut a = grown(s, i, level);
            line(
                &mut a,
                &format!("/teleport 1 {:.0} {:.0}", home.entry.x, home.entry.z),
            );
            players.all.push(Player {
                actor: a,
                level,
                home: home.clone(),
                doing: Doing::Idle,
                at: None,
                hits: 0,
                kills: 0,
            });
        }
        players
    }

    /// In `0.0..1.0`.
    fn unit(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % 2000) as f32 / 2000.0
    }

    /// Takes in and acts on what everybody received in the last tick.
    fn receive(&mut self, data: &GameData) {
        for p in &mut self.all {
            p.actor.drain().unwrap_or_else(|e| panic!("{e}"));
            let me = p.actor.obj_id;
            let log = std::mem::take::<EventLog>(&mut p.actor.log);
            for e in &log {
                match &e.msg {
                    Msg::SpawnNpc(s) => {
                        if let Some(o) = &s.obj
                            && let Some(at) = &o.pos
                            && let Some(m) = data.mover(o.index)
                            && m.killable != 0
                            && m.flying == 0
                            && (1..=top() + 4).contains(&m.level)
                        {
                            self.monsters.entry(e.obj_id).or_insert(Beast {
                                at: [at.x, at.z],
                                level: m.level,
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
                        if p.doing.target() == Some(e.obj_id) {
                            p.doing = Doing::Fighting(e.obj_id, e.tick);
                            swing(&mut p.actor, e.obj_id);
                        }
                    }
                    Msg::MoverDeath(d) => {
                        self.monsters.remove(&e.obj_id);
                        p.kills += u32::from(d.attacker == me);
                        if p.doing.target() == Some(e.obj_id) {
                            p.doing = Doing::Idle;
                        }
                    }
                    _ => {}
                }
            }
        }
        for p in &mut self.all {
            if let Doing::Closing(id, since) | Doing::Fighting(id, since) = p.doing {
                match self.monsters.get_mut(&id) {
                    Some(m) if p.actor.now() > since + GIVE_UP => m.taken = false,
                    Some(_) => continue,
                    None => {}
                }
                p.doing = Doing::Idle;
            }
        }
    }

    /// Before an unmeasured tick: forgets the monsters that nobody sees any more, and asks for everybody's position.
    fn ask(&mut self, s: &TestServer) {
        let seen: BTreeSet<u32> = self
            .all
            .iter()
            .flat_map(|p| p.actor.in_view.iter().copied())
            .collect();
        self.monsters.retain(|id, _| seen.contains(id));
        let ask = |p: &Player<'_>| {
            let (reply, rx) = reply_pair();
            let q = AdminQuery::InspectObject(ObjId(p.actor.obj_id));
            let input = GameInput::AdminView {
                conn: AdminConnId(0),
                op: AdminViewOp::Query { q, reply },
            };
            s.handle().game_sender().send(input).unwrap();
            rx
        };
        self.asked = self.all.iter().map(ask).collect();
    }

    /// After it: whoever stands, or has nothing to do, does something.
    fn decide(&mut self) {
        for (i, rx) in std::mem::take(&mut self.asked).into_iter().enumerate() {
            let AdminQueryResult::Object(d) = rx.try_recv().unwrap() else {
                panic!("no position of player {i}")
            };
            let now = [d.x, d.y, d.z];
            let then = self.all[i].at.replace(now).unwrap_or(now);
            let step = (now[0] - then[0]).hypot(now[2] - then[2]);
            if step < 0.05 || self.all[i].doing == Doing::Idle {
                self.act(i, now);
            }
        }
    }

    fn act(&mut self, i: usize, at: [f32; 3]) {
        let (u, v) = (self.unit(), self.unit());
        let p = &mut self.all[i];
        let start = Some(stamp(p.actor.now(), at));
        match p.doing {
            Doing::Fighting(..) => {}
            Doing::Idle => {
                let a = p.home.area;
                let within = |low: f32, high: f32, u: f32| low + (high - low) * (0.1 + 0.8 * u);
                // a short walk, as between two fights
                let near = |now: f32, to: f32| now + (to - now).clamp(-10.0, 10.0);
                let to = pb::Vec3 {
                    x: near(at[0], within(a.x1, a.x2, u)),
                    y: at[1],
                    z: near(at[2], within(a.z1, a.z2, v)),
                };
                let walk = pb::DestPosReq {
                    pos: Some(to),
                    forward: true,
                    start,
                };
                send(&mut p.actor, Req::DestPosReq(walk));
                p.doing = Doing::Roaming;
            }
            Doing::Roaming => {
                let middle = [p.home.entry.x, p.home.entry.z];
                let away = |m: &Beast, from: [f32; 2]| (m.at[0] - from[0]).hypot(m.at[1] - from[1]);
                // (they live and hunt where the bots do)
                let level = hunts_as(p.level);
                let levels = level.saturating_sub(4).max(1)..=level + 3;
                let free = self.monsters.iter_mut().filter(|(id, m)| {
                    !m.taken
                        && levels.contains(&m.level)
                        && away(m, middle) < HUNT
                        && p.actor.in_view.contains(id)
                });
                let me = [at[0], at[2]];
                let Some((id, m)) = free.min_by(|a, b| away(a.1, me).total_cmp(&away(b.1, me)))
                else {
                    p.doing = Doing::Idle;
                    return;
                };
                m.taken = true;
                let follow = pb::SetDestObjReq {
                    target_obj_id: *id,
                    range: 1.0,
                    start,
                };
                send(&mut p.actor, Req::SetDestObjReq(follow));
                p.doing = Doing::Closing(*id, p.actor.now());
            }
            Doing::Closing(id, _) => {
                p.doing = Doing::Fighting(id, p.actor.now());
                swing(&mut p.actor, id);
            }
        }
    }
}

// ---- the measuring ----

/// Processor seconds and working set (MB) of this process so far.
fn usage() -> (f64, f64) {
    let script = format!(
        "$p = Get-Process -Id {}; [string]::Format([cultureinfo]::InvariantCulture, '{{0}} {{1}}', $p.TotalProcessorTime.TotalSeconds, $p.WorkingSet64)",
        std::process::id()
    );
    let mut ask = std::process::Command::new("powershell");
    // no window of its own, whatever started this test
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut ask, 0x0800_0000);
    let out = ask
        .args(["-NoProfile", "-Command", &script])
        .output()
        .expect("powershell (processor time and memory are read through it)");
    let text = String::from_utf8_lossy(&out.stdout);
    let n: Vec<f64> = text
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    assert_eq!(n.len(), 2, "{text:?}");
    (n[0], n[1] / 1_048_576.0)
}

fn percentile(values: &[f64], percent: usize) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    v[(v.len() * percent).div_ceil(100).max(1) - 1]
}

/// How far a point is outside of [`FIELD`], metres; below 0: on it.
fn on_field(x: f32, z: f32) -> f32 {
    let far = |v: f32, low: i32, high: i32| (low as f32 - v).max(v - high as f32);
    far(x, FIELD[0], FIELD[2]).max(far(z, FIELD[1], FIELD[3]))
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len().max(1) as f64
}

fn ms(ns: u64) -> f64 {
    ns as f64 / 1e6
}

fn run(who: &str, layout: Layout) {
    let bots = who == "bots";
    let ours = format!(
        "[bots]\non = {bots}\ncount = {COUNT}\nactive_radius = 0\nlevel_spread = {}\n",
        top()
    );
    let Some(s) = server(&ours, &[]) else { return };
    let data = s.handle().data();
    let collision = s.handle().derived().collision.clone();
    let maps = Maps::new(collision.clone(), &data);
    let grounds = Grounds::build(&data, &maps, SpawnRates::default());
    let kinds = kinds(&grounds);
    let (theirs, changed) = match layout {
        Layout::Spread | Layout::Travel => (grounds, None),
        Layout::Crowd => {
            let changed = Arc::new(one_field(&data, &all_kinds(&grounds)));
            let g = Grounds::build(&changed, &maps, SpawnRates::default());
            (g, Some(changed))
        }
    };

    let mut players = Players::default();
    let mut host = None;
    let hunters = match changed {
        None => bots::hunters(s.handle()),
        Some(changed) => Hunters::make_with_shops(
            changed,
            collision,
            s.handle().derived().motions.clone(),
            SpawnRates::default(),
            bots::placed(s.handle()),
        ),
    };
    let watch = Watch::new(s.handle(), hunters.unwrap(), true);
    if bots {
        let brains = watch.brains(layout != Layout::Travel);
        host = bots::start_from(s.handle(), move |_| Ok(brains));
        assert!(host.is_some());
        all_in(&s, &watch, COUNT as usize);
    } else {
        players = Players::new(&s, &homes_of_bots(&theirs));
    }

    let telemetry = s.handle().telemetry();
    let names: Vec<(String, u32)> = (0..COUNT)
        .map(|i| {
            let name = if bots {
                watch.bots.lock()[&i].name.clone()
            } else {
                format!("Load{i:03}")
            };
            (name, level_of(i))
        })
        .collect();
    if bots && layout == Layout::Crowd {
        for (i, (name, _)) in (0..).zip(&names) {
            let (x, z) = (FIELD[0] + 6 + i % 10 * 4, FIELD[1] + 6 + i / 10 * 4);
            gm_line(&s, name, format!("/teleport 1 {x} {z}"));
        }
    }
    // a tick; `due`: in real time. `true`: it is one to measure
    let mut n = 0;
    let mut late = 0;
    let mut one = |players: &mut Players<'_>, due: Option<&mut Instant>| -> bool {
        n += 1;
        let poll = n % POLL == 0;
        if poll {
            players.ask(&s);
            if layout == Layout::Crowd {
                // Only at the feet of those who are on the field: in the town, on their way back from the lodestar, a
                // monster would get its HP back faster than they can hit it
                let (living, mut here): (usize, Vec<u32>) = if bots {
                    let all = watch.bots.lock();
                    let ids: BTreeSet<u32> =
                        all.values().flat_map(|b| &b.monsters).copied().collect();
                    let on = all.iter().filter(|(_, b)| {
                        let me = b.last.as_ref();
                        me.is_some_and(|me| !me.dead && on_field(me.place.x, me.place.z) < 0.0)
                    });
                    (ids.len(), on.map(|(i, _)| *i).collect())
                } else {
                    (players.monsters.len(), (0..COUNT).collect())
                };
                let missing = (COUNT as usize).saturating_sub(living).min(20);
                // other players' feet each time
                if !here.is_empty() {
                    let by = usize::try_from(n / POLL).unwrap() * 20 % here.len();
                    here.rotate_left(by);
                }
                for i in here.iter().take(missing) {
                    let (name, level) = &names[*i as usize];
                    let kind = kinds[hunts_as(*level) as usize - 1];
                    gm_line(&s, name, format!("/cn {kind} 1 0"));
                }
            }
        }
        if let Some(due) = due {
            *due += TICK;
            let now = Instant::now();
            if now < *due {
                std::thread::sleep(*due - now);
            } else if now - *due > TICK / 2 {
                late += 1;
                *due = now;
            }
            step(&s);
        } else if bots {
            tick(&s, &watch);
        } else {
            step(&s);
        }
        if !bots {
            players.receive(&data);
            if poll {
                players.decide();
            }
        }
        !poll
    };
    let travel = layout == Layout::Travel;
    let (play, calm, measured) = if travel {
        (0, 0, 2 * MEASURED)
    } else {
        (PLAY, CALM, MEASURED)
    };
    for _ in 0..play {
        one(&mut players, None);
    }
    let mut due = Instant::now();
    for _ in 0..calm {
        one(&mut players, Some(&mut due));
    }

    // measured from here
    for b in watch.bots.lock().values_mut() {
        b.ends.clear();
        b.ends.reserve(4000);
    }
    let kills = |players: &Players<'_>| -> u32 {
        if bots {
            watch.bots.lock().values().map(Seen::kills).sum()
        } else {
            players.all.iter().map(|p| p.kills).sum()
        }
    };
    let trips = |of: fn(&Tally) -> u32| -> u32 {
        let all = watch.bots.lock();
        all.values().map(|b| of(&b.tally)).sum()
    };
    let journeys = |t: &Tally| {
        let c = &t.travel;
        c.wings + c.no_wing + c.no_penya + c.no_way + c.back + c.failed
    };
    let (in_town, on_journey) = (trips(|t| t.town.trips), trips(journeys));
    let spent = &watch.shared().spent;
    let _ = (spent.lines.take(), spent.legs.take());
    let killed = kills(&players);
    let (cpu, _) = usage();
    let sent = telemetry.out_bytes.load(Ordering::Relaxed);
    let began = Instant::now();
    due = began;
    let mut ticks = Vec::new();
    let mut ends = Vec::new();
    for _ in 0..measured {
        if one(&mut players, Some(&mut due)) {
            let start = telemetry.tick_start_ns.load(Ordering::Acquire);
            let end = telemetry.last_tick_end_ns.load(Ordering::Acquire);
            ticks.push(ms(end.saturating_sub(start)));
            ends.push((telemetry.tick.load(Ordering::Relaxed), end));
        }
    }
    let took = began.elapsed().as_secs_f64();
    let (cpu_after, memory) = usage();
    let sent = telemetry.out_bytes.load(Ordering::Relaxed) - sent;
    let killed = kills(&players) - killed;

    let (reply, answer) = reply_pair();
    let q = AdminQuery::Census(WorldId(1));
    let input = GameInput::AdminView {
        conn: AdminConnId(0),
        op: AdminViewOp::Query { q, reply },
    };
    s.handle().game_sender().send(input).unwrap();
    step(&s);
    let AdminQueryResult::Census(census) = answer.try_recv().unwrap() else {
        panic!("no census")
    };

    // the rounds: until the last bot has looked at the tick or, when its thread missed that one, at the next
    let mut rounds = Vec::new();
    let mut thoughts = Vec::new();
    let mut missed = 0;
    // by thread: the host gives every fourth bot to the same one
    let mut threads = vec![Vec::new(); 4];
    let seen = watch.seen();
    if bots {
        assert_eq!(seen.values().filter(|b| b.thinks).count(), COUNT as usize);
        // the last ticks' looks may still be under way
        for (tick, end) in &ends[..ends.len() - 5] {
            let mut last = 0;
            let mut brains = 0;
            let mut spans = [(u64::MAX, 0); 4];
            for (index, b) in &seen {
                let i = b.ends.partition_point(|(t, ..)| t < tick);
                let Some((t, at, took)) = b.ends.get(i) else {
                    panic!("{} stopped thinking", b.name)
                };
                missed += u32::from(t != tick);
                last = last.max(*at);
                let (from, to) = &mut spans[*index as usize % 4];
                (*from, *to) = ((*from).min(at - took), (*to).max(*at));
                brains += took;
            }
            rounds.push(ms(last.saturating_sub(*end)));
            thoughts.push(ms(brains));
            for (all, (from, to)) in threads.iter_mut().zip(spans) {
                all.push(ms(to.saturating_sub(from)));
            }
        }
    }
    eprintln!(
        "RESULT {who} {layout:?}: tick avg {:.2} p95 {:.2} worst {:.2} ms; {memory:.0} MB; {:.2} cores; awake {}; sent {:.0} KB/tick; {killed} kills; {late} late",
        mean(&ticks),
        percentile(&ticks, 95),
        percentile(&ticks, 100),
        (cpu_after - cpu) / took,
        census.awake,
        sent as f64 / 1024.0 / measured as f64,
    );
    if bots {
        eprintln!(
            "RESULT rounds {layout:?}: avg {:.2} p95 {:.2} worst {:.2} ms; all brains together avg {:.2} p95 {:.2} worst {:.2} ms; {missed} looks missed",
            mean(&rounds),
            percentile(&rounds, 95),
            percentile(&rounds, 100),
            mean(&thoughts),
            percentile(&thoughts, 95),
            percentile(&thoughts, 100),
        );
    }
    if bots {
        for (i, t) in threads.iter().enumerate() {
            eprintln!(
                "RESULT thread {i} {layout:?}: avg {:.2} p95 {:.2} worst {:.2} ms",
                mean(t),
                percentile(t, 95),
                percentile(t, 100)
            );
        }
        let all: f64 = thoughts.iter().sum();
        for (what, c) in [("lines", &spent.lines), ("legs", &spent.legs)] {
            let [times, ns, longest] = c.take();
            eprintln!(
                "RESULT {what} {layout:?}: {times} times, {:.1} % of all brains' time, longest {:.2} ms",
                ms(ns) / all * 100.0,
                ms(longest)
            );
        }
        eprintln!(
            "RESULT trips {layout:?}: {} to town and {} journeys while measured, {in_town} and {on_journey} before",
            trips(|t| t.town.trips) - in_town,
            trips(journeys) - on_journey,
        );
    }
    // they really are where they should be, and play
    let there = online(&s, || {
        step(&s);
    });
    assert_eq!(there.len(), COUNT as usize);
    if layout == Layout::Crowd {
        let on = |e: &&OnlineEntry| on_field(e.pos[0], e.pos[2]) < 30.0;
        let n = there.iter().filter(on).count();
        eprintln!("{n} of them on the field");
        // (some bots are in town)
        assert!(n >= 70, "only {n} on the field");
    }
    assert!(
        travel || killed >= COUNT / 2,
        "only {killed} kills in a minute"
    );
    assert!(!travel || trips(journeys) > COUNT / 2, "nobody travels");
    drop(players);
    if let Some(host) = host {
        s.stepping(3000, || host.stop());
    }
}
