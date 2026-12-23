//! The body on the manual clock: join, walk, kill, pick up, die and revive, leave and rejoin (#160).
//!
//! The body runs on the test's own thread, the one that also steps the server, so a body that waited for a tick would
//! wait for good.
//!
//! What the body believes is compared with the server's own state, read by upstream's admin queries (`InspectObject`,
//! `InspectCharacter`, `Containers`). The position queries are the ones the body asks about itself; about monsters it
//! asks nothing, so there the comparison measures the tracking.
//!
//! Characters are made by `ours_actor::Actor` (an account, a new Vagrant), which leaves before the body joins.
//! Stand-ins for what a player would do: GM lines run for the bot (`/teleport`, `/cn`, `/kill`, `/ci`, `/p`), which is
//! also how the body will be used later.
//!
//! Not covered: a full bag, another player's drop and another player's monster (the texts that refuse them), another
//! world, monsters that shoot, fly or knock a player away, a real player steering by keys, a failed save, a body that
//! is not stepped for so long that messages are lost.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::start;
use flyff_common::defs::obj::MI_AIBATT1;
use flyff_common::rt::reply_pair;
use flyff_common::{AccountId, CharacterId, ObjId};
use flyff_game::GameInput;
use flyff_game::admin::events::EntityDetail;
use flyff_game::admin::map::EntityKind;
use flyff_game::admin::watch::{CharacterDetail, ContainerSnapshot};
use flyff_game::admin::{AdminConnId, AdminQuery, AdminQueryResult, AdminViewOp, ContainerLoc};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{gm, items};
use ours_bots::body::{Body, Out, Parts, Stage};
use ours_bots::types::{Action, Actions, BagItem, End, Ended, Me, Monster, Place, Stats, View};
use ours_testkit::TestServer;
use std::time::{Duration, Instant};

/// Real time a join or a leave may take: the database works on the wall clock.
const DB_LIMIT: Duration = Duration::from_secs(30);

fn parts(server: &TestServer) -> Parts {
    let bounds = server.handle().derived().bounds.clone();
    assert!(bounds.is_some(), "the test server has no model bounds");
    Parts::of(server, bounds)
}

/// A saved character that is not in the world.
fn character(server: &TestServer, name: &str) -> (AccountId, CharacterId) {
    let mut a = Actor::spawn(server, name).unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    (a.account, a.character)
}

/// Ticks until the body is on its way no longer, and says where it ended up.
fn settle(server: &TestServer, body: &mut Body) -> Stage {
    let t = Instant::now();
    loop {
        server.step(1).unwrap();
        let stage = body.step();
        if !matches!(stage, Stage::Joining | Stage::Leaving) {
            return stage;
        }
        assert!(t.elapsed() < DB_LIMIT, "still {stage:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn joined(server: &TestServer, who: (AccountId, CharacterId)) -> Body {
    let mut body = Body::join(parts(server), who.0, who.1);
    assert_eq!(body.stage(), Stage::Joining);
    assert!(body.view().is_none(), "a view before it is in the world");
    assert_eq!(settle(server, &mut body), Stage::InWorld);
    body
}

fn view(body: &Body) -> &View {
    body.view().expect("not in the world")
}

/// One tick of the server and the body.
fn tick(server: &TestServer, body: &mut Body) {
    server.step(1).unwrap();
    assert_eq!(body.step(), Stage::InWorld);
}

/// Ticks until `done`; fails after `max` ticks.
fn until(server: &TestServer, body: &mut Body, max: u32, what: &str, done: impl Fn(&View) -> bool) {
    for _ in 0..max {
        if done(view(body)) {
            return;
        }
        tick(server, body);
    }
    panic!("{what}: not within {max} ticks: {:#?}", view(body).me);
}

/// Asks for one action and ticks until it ended.
fn run(server: &TestServer, body: &mut Body, action: Action) -> End {
    body.act(&Actions::one(action));
    for _ in 0..1000 {
        tick(server, body);
        let ended = view(body).ended.clone();
        body.act(&Actions::none());
        if let Some(e) = ended.iter().find(|e| e.action == action) {
            return e.end;
        }
    }
    panic!("{action:?} never ended");
}

/// Runs a GM line for the bot and ticks until it answered.
fn line(server: &TestServer, body: &mut Body, line: &str) -> Result<Vec<String>, String> {
    assert!(body.run_line(line), "{line}: not taken");
    for _ in 0..10 {
        tick(server, body);
        if let Some(e) = body.take_line_ends().pop() {
            assert_eq!(e.line, line);
            // its effects arrive with the world phase of the tick
            tick(server, body);
            tick(server, body);
            return e.answer;
        }
    }
    panic!("{line}: no answer");
}

/// Asks the server itself; every question is answered at the start of the next tick.
fn ask(server: &TestServer, questions: Vec<AdminQuery>) -> Vec<AdminQueryResult> {
    let rx: Vec<_> = questions
        .into_iter()
        .map(|q| {
            let (reply, rx) = reply_pair();
            let input = GameInput::AdminView {
                conn: AdminConnId(0),
                op: AdminViewOp::Query { q, reply },
            };
            server.handle().game_sender().send(input).unwrap();
            rx
        })
        .collect();
    server.step(1).unwrap();
    rx.iter().map(|r| r.try_recv().unwrap()).collect()
}

fn objects(server: &TestServer, ids: &[ObjId]) -> Vec<Option<EntityDetail>> {
    let q = ids.iter().map(|i| AdminQuery::InspectObject(*i)).collect();
    ask(server, q)
        .into_iter()
        .map(|r| match r {
            AdminQueryResult::Object(d) => Some(*d),
            _ => None,
        })
        .collect()
}

fn object(server: &TestServer, id: ObjId) -> EntityDetail {
    objects(server, &[id]).remove(0).expect("no such object")
}

/// The server's own character sheet, bag and worn items.
fn sheet(
    server: &TestServer,
    c: CharacterId,
) -> (CharacterDetail, ContainerSnapshot, ContainerSnapshot) {
    let bag = |container| AdminQuery::Containers {
        character: c,
        container,
    };
    let mut r = ask(
        server,
        vec![
            AdminQuery::InspectCharacter(c),
            bag(ContainerLoc::Inventory),
            bag(ContainerLoc::Equipment),
        ],
    )
    .into_iter();
    match (r.next(), r.next(), r.next()) {
        (
            Some(AdminQueryResult::Character(d)),
            Some(AdminQueryResult::Container(i)),
            Some(AdminQueryResult::Container(w)),
        ) => (*d, *i, *w),
        other => panic!("{other:?}"),
    }
}

/// The view of the bot itself against the server's own sheet.
fn same_as_server(server: &TestServer, body: &mut Body, c: CharacterId) {
    let (d, bag, worn) = sheet(server, c);
    assert_eq!(body.step(), Stage::InWorld);
    let me = &view(body).me;
    assert_eq!(
        (me.level, me.stat_points, u64::from(me.gold)),
        (d.level, d.stat_points, bag.gold)
    );
    assert_eq!(
        me.stats,
        Stats {
            str: d.str,
            sta: d.sta,
            dex: d.dex,
            int: d.int
        }
    );
    let n = |v: u32| i32::try_from(v).unwrap();
    assert_eq!((me.hp.now, me.hp.max), (n(d.hp), n(d.hp_max)), "HP");
    assert_eq!((me.mp.now, me.mp.max), (n(d.mp), n(d.mp_max)), "MP");
    assert_eq!((me.fp.now, me.fp.max), (n(d.fp), n(d.fp_max)), "FP");
    let mut seen: Vec<_> = me.bag.iter().map(|b| (b.worn, b.item, b.count)).collect();
    let mut real: Vec<_> = [(false, &bag), (true, &worn)]
        .into_iter()
        .flat_map(|(w, c)| {
            c.items
                .iter()
                .map(move |i| (w, i.item_id, u32::try_from(i.num).unwrap()))
        })
        .collect();
    seen.sort_unstable();
    real.sort_unstable();
    assert_eq!(seen, real, "the bag");
}

fn off(p: Place, d: &EntityDetail) -> f32 {
    assert_eq!(p.world.0, d.world);
    (p.x - d.x).hypot(p.z - d.z)
}

/// Gives the bot `count` of the item `define`, as a new stack.
fn given(server: &TestServer, body: &mut Body, define: &str, count: u32) -> BagItem {
    let known: Vec<u32> = view(body).me.bag.iter().map(|b| b.storage_id).collect();
    line(server, body, &format!("/ci {define} {count}")).unwrap();
    let bag = &view(body).me.bag;
    let new = bag.iter().find(|b| !known.contains(&b.storage_id));
    let new = *new.unwrap_or_else(|| panic!("no {define}"));
    assert_eq!((new.count, new.worn), (count, false));
    new
}

/// Out of town, at a spot where the data's own Aibatts live.
fn to_the_field(server: &TestServer, body: &mut Body) {
    let AdminQueryResult::Find(hits) =
        ask(server, vec![AdminQuery::Find("Aibatt".to_owned())]).remove(0)
    else {
        panic!("no answer to Find");
    };
    let h = hits.iter().find(|h| h.world == 1).expect("no Aibatt");
    line(server, body, &format!("/teleport 1 {} {}", h.x, h.z)).unwrap();
    let p = view(body).me.place;
    assert!((p.x - h.x).hypot(p.z - h.z) < 2.0, "not there: {p:?}");
}

fn monster(body: &Body, id: ObjId) -> Option<Monster> {
    view(body).monsters.iter().find(|m| m.id == id).copied()
}

/// Goes up to a monster that may walk on: a bot that has stopped is not taken along, and its follow then times out.
fn go_to(server: &TestServer, body: &mut Body, target: ObjId, range: f32) {
    for _ in 0..5 {
        match run(server, body, Action::Follow { target, range }) {
            End::Done => return,
            End::TimedOut => {}
            end => panic!("to {range} m: {end:?}"),
        }
    }
    panic!("not within {range} m in 5 tries");
}

/// Swings at `target`, going after it when it is out of reach, until it is dead.
fn fight(server: &TestServer, body: &mut Body, target: ObjId) {
    let mut swings = 0;
    let alive = |b: &Body| monster(b, target).is_some();
    for _ in 0..60 {
        if !alive(body) {
            return;
        }
        match run(server, body, Action::Attack { target }) {
            End::Done => swings += 1,
            // it walked off, or was not reached yet
            End::Refused if alive(body) => {
                let end = run(server, body, Action::Follow { target, range: 0.0 });
                assert!(end == End::Done || !alive(body), "the follow: {end:?}");
            }
            End::Refused => {}
            end => panic!("the swing: {end:?}"),
        }
        // a monster that is dead on the server is gone from the view, though its corpse still lies there
        let real = objects(server, &[target]).remove(0);
        assert_eq!(body.step(), Stage::InWorld);
        let dead = real.is_none_or(|d| d.hp == 0);
        assert!(!dead || !alive(body), "a corpse among the living");
    }
    panic!("#{} alive after {swings} swings", target.0);
}

#[test]
fn it_joins_as_an_ordinary_player_and_sees_who_is_there() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodyjoin");
    let mut witness = Actor::spawn(&server, "Bodywit").unwrap();
    let mut body = joined(&server, who);
    for _ in 0..5 {
        tick(&server, &mut body);
    }
    same_as_server(&server, &mut body, who.1);
    let me = view(&body).me.clone();
    assert!(!me.dead && me.hp.now > 0 && me.level == 1, "{me:?}");
    assert!(me.bag.iter().any(|b| b.worn), "a new Vagrant wears clothes");
    let real = object(&server, me.id);
    assert!(off(me.place, &real) < 0.01 && (me.y - real.y).abs() < 0.01);

    // the witness: the body is there, and has no GM rights (authority `F`)
    witness.drain().unwrap();
    let (name, authority) = witness
        .log
        .iter()
        .filter(|e| e.obj_id == me.id.0)
        .find_map(|e| match &e.msg {
            Msg::SpawnPlayer(s) => s.player.as_ref().map(|p| (p.name.clone(), p.authorization)),
            _ => None,
        })
        .expect("the witness never saw the body");
    assert_eq!((name.as_str(), authority), ("Bodyjoin", i32::from(b'F')));

    // the body sees the witness
    body.step();
    let v = view(&body);
    let p = v
        .players
        .iter()
        .find(|p| p.character == witness.character)
        .expect("the body does not see the witness");
    assert_eq!(
        (p.id.0, p.name.as_str(), p.level, p.dead),
        (witness.obj_id, "Bodywit", 1, false)
    );
    assert!(
        v.players.iter().all(|p| p.id != me.id),
        "it sees itself as another player"
    );
    // townspeople are no monsters: every monster it sees is one, and it sees all the witness was told of
    let seen: Vec<ObjId> = v.monsters.iter().map(|m| m.id).collect();
    let told: Vec<ObjId> = witness.in_view.iter().map(|id| ObjId(*id)).collect();
    let mut real = told.clone();
    let mut kinds = objects(&server, &told).into_iter();
    let mut townspeople = 0;
    real.retain(|_| {
        let kind = kinds.next().flatten().map(|d| d.kind);
        townspeople += u32::from(kind == Some(EntityKind::Npc));
        kind == Some(EntityKind::Monster)
    });
    assert!(townspeople > 0, "nobody in town");
    assert!(!real.is_empty(), "no monster near the start");
    assert_eq!(seen, real);
    // and it is gone from the view when it leaves
    witness.leave().unwrap();
    until(&server, &mut body, 5, "the witness left", |v| {
        v.players.is_empty()
    });
}

#[test]
fn a_refused_join_is_reported_once_and_harms_nobody() {
    let Some(server) = start() else { return };
    let mut there = Actor::spawn(&server, "Bodytwice").unwrap();
    let mut body = Body::join(parts(&server), there.account, there.character);
    let Stage::Out(Out::Refused(why)) = settle(&server, &mut body) else {
        panic!("joined twice: {:?}", body.stage());
    };
    assert!(why.contains("refused the join"), "{why}");
    // it stays out, and dropping it does not kick the one who is there
    for _ in 0..100 {
        server.step(1).unwrap();
        assert!(matches!(body.step(), Stage::Out(Out::Refused(_))));
    }
    assert!(!body.run_line("/ud"), "a line from outside the world");
    drop(body);
    there.wait_ticks(5).unwrap();
    assert!(there.detail().unwrap().online);

    // a character that does not exist
    let mut nobody = Body::join(parts(&server), there.account, CharacterId(999_999));
    let Stage::Out(Out::Refused(why)) = settle(&server, &mut nobody) else {
        panic!("joined as nobody: {:?}", nobody.stage());
    };
    assert!(why.contains("reading the character"), "{why}");
}

#[test]
fn it_walks_follows_and_knows_where_it_is() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodywalk");
    let mut body = joined(&server, who);
    to_the_field(&server, &mut body);
    let id = view(&body).me.id;
    let from = view(&body).me.place;
    let to = Action::Walk {
        x: from.x + 15.0,
        z: from.z,
    };
    // on the way its own place is at most a tick old
    body.act(&Actions::one(to));
    assert_eq!(view(&body).pending, [to]);
    let mut worst = 0.0_f32;
    let mut ended = Vec::new();
    for _ in 0..200 {
        let real = object(&server, id);
        worst = worst.max(off(view(&body).me.place, &real));
        assert_eq!(body.step(), Stage::InWorld);
        ended.extend(view(&body).ended.clone());
        body.act(&Actions::one(to)); // asked again: nothing new
        if !ended.is_empty() {
            break;
        }
        assert_eq!(view(&body).pending, [to]);
    }
    let done = Ended {
        action: to,
        end: End::Done,
    };
    assert_eq!(ended, [done], "one end for one action");
    let me = view(&body).me.place;
    assert!((me.x - from.x - 15.0).hypot(me.z - from.z) < 0.6, "{me:?}");
    eprintln!("own place while walking: at most {worst:.2} m behind the server's");
    assert!(worst < 0.9, "{worst} m off");

    // a later walk takes the place of the pending one, and the bot goes there
    let far = Action::Walk {
        x: from.x + 60.0,
        z: from.z,
    };
    let back = Action::Walk {
        x: from.x,
        z: from.z,
    };
    body.act(&Actions::one(far));
    for _ in 0..5 {
        tick(&server, &mut body);
    }
    let mut two = Actions::one(back);
    assert!(two.push(Action::StopExp(false)));
    body.act(&two);
    tick(&server, &mut body);
    assert_eq!(
        view(&body).ended,
        [
            Ended {
                action: far,
                end: End::Replaced
            },
            // it is off already
            Ended {
                action: Action::StopExp(false),
                end: End::Done
            }
        ]
    );
    body.act(&Actions::none());
    assert_eq!(run(&server, &mut body, back), End::Done);
    let real = object(&server, id);
    assert!(off(from, &real) < 0.6, "not back: {} {}", real.x, real.z);

    // what cannot be sent is refused at once, and takes nobody's place
    body.act(&Actions::one(to));
    let nowhere = Action::Walk {
        x: f32::NAN,
        z: 0.0,
    };
    let nobody = Action::Follow {
        target: ObjId(1),
        range: 1.0,
    };
    let mut bad = Actions::one(nowhere);
    assert!(bad.push(nobody));
    body.act(&bad);
    assert_eq!(view(&body).pending, [to]);
    tick(&server, &mut body);
    let ends: Vec<_> = view(&body).ended.iter().map(|e| e.end).collect();
    assert_eq!(ends, [End::Refused, End::Refused]);
}

/// How far a tracked monster is from the real one: wandering, chasing the bot, and swinging at it.
#[test]
fn it_tracks_moving_monsters() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodytrack");
    let mut body = joined(&server, who);
    line(&server, &mut body, "/ud").unwrap();
    to_the_field(&server, &mut body);
    let home = view(&body).me.place;
    let (quiet, q) = measure(&server, &mut body, 900, |_| true, |_, _| {});
    // twelve that attack, of three kinds, and a bot that runs from them in a square
    for kind in ["MI_AIBATT1", "MI_MUSHPANG1", "MI_BURUDENG1"] {
        line(&server, &mut body, &format!("/cn {kind} 4 1")).unwrap();
    }
    // (the data's own around here wander and are not looked at again)
    let (chase, c) = measure(
        &server,
        &mut body,
        900,
        |m| m.aggressive,
        |body, i| {
            if i % 45 == 0 {
                let (x, z) = [(15.0, 0.0), (15.0, 15.0), (0.0, 15.0), (0.0, 0.0)][(i / 45) % 4];
                body.act(&Actions::one(Action::Walk {
                    x: home.x + x,
                    z: home.z + z,
                }));
            }
        },
    );
    eprintln!("wandering: {quiet}\nchasing:   {chase}");
    assert!(q.moving > 300, "nothing wandered: {quiet}");
    assert!(c.moving > 300, "nothing chased: {chase}");
    for (name, m) in [("wandering", q), ("chasing", c)] {
        assert!(m.p95 < 1.5, "{name}: 95 % within {} m", m.p95);
        assert_eq!(m.ghosts, 0, "{name}: monsters that are not there");
    }
}

#[derive(Clone, Copy)]
struct Errors {
    /// Samples of a monster that moved in that tick.
    moving: usize,
    p95: f32,
    ghosts: usize,
}

/// Compares the monsters `which` in the view with the real ones at each of `ticks` ticks.
fn measure(
    server: &TestServer,
    body: &mut Body,
    ticks: usize,
    which: impl Fn(&Monster) -> bool,
    mut each: impl FnMut(&mut Body, usize),
) -> (String, Errors) {
    let (mut moving, mut all) = (Vec::new(), Vec::new());
    let mut ghosts = 0;
    let mut last = std::collections::BTreeMap::new();
    for i in 0..ticks {
        each(body, i);
        let mut seen = view(body).monsters.clone();
        seen.retain(&which);
        let ids: Vec<ObjId> = seen.iter().map(|m| m.id).collect();
        // answered before the tick's first frame: the world as the view has it
        for (m, real) in seen.iter().zip(objects(server, &ids)) {
            let Some(real) = real else {
                ghosts += 1;
                continue;
            };
            assert_eq!((m.kind, m.level), (real.prop, real.level));
            let e = off(m.place, &real);
            all.push(e);
            let before = last.insert(m.id.0, (real.x, real.z));
            if before.is_some_and(|(x, z): (f32, f32)| (x - real.x).hypot(z - real.z) > 0.01) {
                moving.push(e);
            }
        }
        assert_eq!(body.step(), Stage::InWorld);
    }
    let stat = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        let at = |q: f32| v[((v.len() - 1) as f32 * q) as usize];
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        (
            format!(
                "{} samples, mean {mean:.2} m, median {:.2}, 95 % {:.2}, 99 % {:.2}, worst {:.2}",
                v.len(),
                at(0.5),
                at(0.95),
                at(0.99),
                at(1.0)
            ),
            at(0.95),
        )
    };
    let ((m, p95), n) = (stat(&mut moving), moving.len());
    let (a, _) = stat(&mut all);
    (
        format!("moving: {m}; all: {a}; {ghosts} gone already"),
        Errors {
            moving: n,
            p95,
            ghosts,
        },
    )
}

#[test]
fn it_kills_a_monster_and_picks_up_its_drop() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodykill");
    let mut body = joined(&server, who);
    to_the_field(&server, &mut body);
    let mut drop = None;
    for kill in 1..=20 {
        let known: Vec<ObjId> = view(&body).monsters.iter().map(|m| m.id).collect();
        line(&server, &mut body, "/cn MI_AIBATT1 1 0").unwrap();
        let m = *view(&body)
            .monsters
            .iter()
            .find(|m| m.kind == MI_AIBATT1 && !known.contains(&m.id))
            .expect("no new Aibatt");
        assert_eq!((m.level, m.aggressive, m.fighting), (1, false, None));
        // walk off, so that it has to come back to reach it
        let p = view(&body).me.place;
        let away = Action::Walk {
            x: p.x + 12.0,
            z: p.z,
        };
        assert_eq!(run(&server, &mut body, away), End::Done);
        assert_eq!(
            run(&server, &mut body, Action::Attack { target: m.id }),
            End::Refused,
            "a swing from 12 m"
        );
        let before = view(&body).me.clone();
        // near, then nearer: the same target with a new range, the first time while it is still on its way to it
        let at_once = Action::Follow {
            target: m.id,
            range: 0.0,
        };
        body.act(&Actions::one(at_once));
        tick(&server, &mut body);
        // the server stops the bot 1.8 m from an Aibatt, or 4.8 m, and the body calls it done within 0.5 m more. Measured
        // from where the Aibatt was then, up to 3 ticks of 0.15 m later: it may walk on, while the bot comes to a stop
        for (range, low, high) in [(4.0, 4.0, 5.8), (0.0, 0.0, 2.8)] {
            go_to(&server, &mut body, m.id, range);
            let it = object(&server, m.id);
            assert_eq!(body.step(), Stage::InWorld);
            for _ in 0..10 {
                tick(&server, &mut body);
            }
            let me = object(&server, before.id);
            assert_eq!(body.step(), Stage::InWorld);
            let d = (me.x - it.x).hypot(me.z - it.z);
            assert!((low..high).contains(&d), "{d:.1} m away, asked for {range}");
        }
        // a swing ends the walk that was on, for good
        let mut tries = 0;
        loop {
            let (p, q) = (view(&body).me.place, monster(&body, m.id).unwrap().place);
            let through = Action::Walk {
                x: p.x + (q.x - p.x) * 30.0,
                z: p.z + (q.z - p.z) * 30.0,
            };
            body.act(&Actions::one(through));
            tick(&server, &mut body);
            match run(&server, &mut body, Action::Attack { target: m.id }) {
                End::Done => break,
                // it has walked out of reach: up to it again
                End::Refused if tries < 5 => go_to(&server, &mut body, m.id, 0.0),
                end => panic!("the swing: {end:?} after {tries} more tries"),
            }
            tries += 1;
        }
        let hit = view(&body).me.place;
        for _ in 0..20 {
            tick(&server, &mut body);
        }
        let on = view(&body).me.place.distance(hit).unwrap();
        assert!(on < 1.0, "it walked on after the swing: {on:.1} m");
        if let Some(now) = monster(&body, m.id) {
            assert_eq!(now.fighting, Some(view(&body).me.id), "it was just hit");
        }
        fight(&server, &mut body, m.id);
        let me = &view(&body).me;
        assert!(
            me.exp > before.exp || me.level > before.level,
            "a kill without EXP"
        );
        for _ in 0..5 {
            tick(&server, &mut body);
        }
        if let Some(i) = view(&body).items.first() {
            eprintln!("a drop after {kill} kills: item {}", i.item);
            drop = Some(*i);
            break;
        }
    }
    let drop = drop.expect("no drop from 20 kills");
    let real = object(&server, drop.id);
    assert_eq!(drop.item, real.prop);
    assert!(off(drop.place, &real) < 0.01);

    let before = view(&body).me.clone();
    let take = Action::PickUp { item: drop.id };
    assert_eq!(run(&server, &mut body, take), End::Done);
    let v = view(&body);
    assert!(v.items.iter().all(|i| i.id != drop.id), "still there");
    let held = |me: &Me| -> u32 {
        me.bag
            .iter()
            .filter(|b| b.item == drop.item)
            .map(|b| b.count)
            .sum()
    };
    assert!(
        held(&v.me) > held(&before) || v.me.gold > before.gold,
        "nothing came into the bag"
    );
    // gone: refused, not waited for
    assert_eq!(run(&server, &mut body, take), End::Refused);
    same_as_server(&server, &mut body, who.1);
}

/// An item goes into the bag, where penya (the drop above) does not.
#[test]
fn it_picks_up_an_item() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodypick");
    let mut other = Actor::spawn(&server, "Bodydrop").unwrap();
    let mut body = joined(&server, who);
    // `drop_item_remove` off, else a dropped item is destroyed
    for line in ["/ci II_CHR_FOO_COO_REMANTIS 3", "/le 16 0"] {
        gm::line(&mut other, line).unwrap_or_else(|e| panic!("{e}"));
    }
    let food = items::find(&other, "II_CHR_FOO_COO_REMANTIS", None).unwrap();
    items::drop(&mut other, food.obj_id, 3).unwrap_or_else(|e| panic!("{e}"));
    tick(&server, &mut body);
    let ground = view(&body).items.clone();
    assert_eq!(ground.len(), 1, "{ground:?}");
    assert_eq!(ground[0].item, food.item_id);
    let take = Action::PickUp { item: ground[0].id };
    assert_eq!(run(&server, &mut body, take), End::Done);
    let v = view(&body);
    assert!(v.items.is_empty(), "still on the ground");
    let got = v.me.bag.iter().find(|b| b.item == food.item_id);
    assert_eq!(got.map(|b| (b.count, b.worn)), Some((3, false)));
    same_as_server(&server, &mut body, who.1);
}

/// Stepped again and again while the server stands still: whatever is awaited, the body returns.
#[test]
fn it_never_waits_for_the_server() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodyidle");
    let t = Instant::now();
    let idle = |body: &mut Body, want: Stage| {
        for _ in 0..200 {
            assert_eq!(body.step(), want);
        }
    };
    let mut body = Body::join(parts(&server), who.0, who.1);
    // the database works on; the game does not take it in without a tick
    for _ in 0..200 {
        assert_eq!(body.step(), Stage::Joining);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(settle(&server, &mut body), Stage::InWorld);
    let p = view(&body).me.place;
    let mut all = Actions::one(Action::Walk {
        x: p.x + 5.0,
        z: p.z,
    });
    assert!(all.push(Action::StopExp(true)));
    assert!(body.run_line("/ud"));
    body.act(&all);
    idle(&mut body, Stage::InWorld);
    assert_eq!(view(&body).pending, all.as_slice());
    body.leave();
    idle(&mut body, Stage::Leaving);
    assert_eq!(settle(&server, &mut body), Stage::Out(Out::Left));
    assert!(t.elapsed() < DB_LIMIT, "it waited: {:?}", t.elapsed());
}

/// A body whose join waits in the game's inbox: the server has not ticked since.
fn asked_to_join(server: &TestServer, who: (AccountId, CharacterId)) -> Body {
    let mut body = Body::join(parts(server), who.0, who.1);
    let t = Instant::now();
    while server.handle().game_sender().is_empty() {
        assert_eq!(body.step(), Stage::Joining);
        assert!(t.elapsed() < DB_LIMIT, "it never asked");
        std::thread::sleep(Duration::from_millis(1));
    }
    body
}

/// Steps the body without a tick of the server until it is out, at most `limit` of real time.
fn out_without_ticks(body: &mut Body, limit: Duration, what: &str) -> Out {
    let t = Instant::now();
    loop {
        if let Stage::Out(why) = body.step() {
            return why;
        }
        assert!(t.elapsed() < limit, "{what}: still {:?}", body.stage());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The server stops under bodies in every state: none is left waiting for ticks that never come.
#[test]
fn it_ends_when_the_server_stops_under_it() {
    let Some(server) = start() else { return };
    let who: Vec<_> = ["Bodystopa", "Bodystopb", "Bodystopc", "Bodystopd"]
        .into_iter()
        .map(|n| character(&server, n))
        .collect();
    let there = joined(&server, who[0]);
    let mut leaving = joined(&server, who[1]);
    // no tick from here on
    leaving.leave();
    let mut joining = Body::join(parts(&server), who[2].0, who[2].1);
    let mut both = Body::join(parts(&server), who[3].0, who[3].1);
    for _ in 0..200 {
        assert_eq!(joining.step(), Stage::Joining);
        assert_eq!(both.step(), Stage::Joining);
        std::thread::sleep(Duration::from_millis(1));
    }
    both.leave();
    server.shutdown();
    let limit = Duration::from_secs(5);
    for (what, mut body) in [
        ("in the world", there),
        ("leaving", leaving),
        ("joining", joining),
        ("leaving while it joins", both),
    ] {
        let why = out_without_ticks(&mut body, limit, what);
        eprintln!("{what}: {why:?}");
        assert_ne!(why, Out::Left, "{what}: nobody can tell that it is saved");
    }
}

/// The server is there but stands still: the wait ends in real time.
#[test]
fn it_gives_up_on_a_server_that_stands_still() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodystill");
    let other = character(&server, "Bodystall");
    let mut leaving = joined(&server, who);
    let mut joining = asked_to_join(&server, other);
    leaving.leave();
    let limit = Duration::from_secs(20);
    let why = out_without_ticks(&mut leaving, limit, "leaving");
    assert!(matches!(why, Out::NotSaved(_)), "{why:?}");
    let why = out_without_ticks(&mut joining, limit, "joining");
    assert!(matches!(why, Out::Refused(_)), "{why:?}");
}

/// A body that goes before its join is answered: whoever is online on the account stays, and it does not.
#[test]
fn leaving_an_unanswered_join_harms_nobody() {
    let Some(server) = start() else { return };
    let mut there = Actor::spawn(&server, "Bodyfirst").unwrap();
    let who = (there.account, there.character);
    let mut second = asked_to_join(&server, who);
    second.leave();
    assert_eq!(second.stage(), Stage::Leaving);
    assert_eq!(settle(&server, &mut second), Stage::Out(Out::Left));
    drop(asked_to_join(&server, who));
    there.wait_ticks(5).unwrap();
    assert!(there.detail().unwrap().online);
    there.leave().unwrap();

    // nobody else there: it comes in and goes again
    let mut alone = asked_to_join(&server, who);
    alone.leave();
    assert_eq!(settle(&server, &mut alone), Stage::Out(Out::Left));
    let AdminQueryResult::Character(d) =
        ask(&server, vec![AdminQuery::InspectCharacter(who.1)]).remove(0)
    else {
        panic!("no answer");
    };
    assert!(!d.online, "it stayed behind");
}

#[test]
fn it_dies_and_revives() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodydie");
    let mut body = joined(&server, who);
    to_the_field(&server, &mut body);
    assert_eq!(
        run(&server, &mut body, Action::Revive),
        End::Done,
        "alive already"
    );
    let field = view(&body).me.place;
    let walk = Action::Walk {
        x: field.x + 40.0,
        z: field.z,
    };
    body.act(&Actions::one(walk));
    tick(&server, &mut body);
    assert!(body.run_line("/kill Bodydie"));
    until(&server, &mut body, 30, "dead", |v| v.me.dead);
    assert_eq!(view(&body).me.hp.now, 0);
    // the walk is over, and none begins
    assert!(view(&body).pending.is_empty(), "{:?}", view(&body).pending);
    assert_eq!(
        view(&body).ended,
        [Ended {
            action: walk,
            end: End::Refused
        }]
    );
    body.act(&Actions::none());
    assert_eq!(run(&server, &mut body, walk), End::Refused);

    assert_eq!(run(&server, &mut body, Action::Revive), End::Done);
    let me = view(&body).me.clone();
    assert!(!me.dead && me.hp.now > 0, "{me:?}");
    let far = me.place.distance(field).expect("another world");
    assert!(far > 20.0, "revived where it died: {far:.0} m");
    let real = object(&server, me.id);
    assert!(off(me.place, &real) < 0.1);
    body.step();
    same_as_server(&server, &mut body, who.1);
    // and it walks again
    let on = Action::Walk {
        x: me.place.x + 5.0,
        z: me.place.z,
    };
    assert_eq!(run(&server, &mut body, on), End::Done);
}

#[test]
fn it_uses_items_spends_points_and_stops_its_exp() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodyacts");
    let mut body = joined(&server, who);
    // a line that does not run says so
    assert!(line(&server, &mut body, "/nosuchline").is_err());

    // a sword, put on in place of the one it wears; put on again: it is on already
    let has = |b: &Body, id| view(b).me.bag.iter().find(|i| i.storage_id == id).copied();
    let sword = given(&server, &mut body, "II_WEA_SWO_WOODEN", 1);
    let wear = Action::UseItem {
        storage_id: sword.storage_id,
    };
    for _ in 0..2 {
        assert_eq!(run(&server, &mut body, wear), End::Done);
        assert!(has(&body, sword.storage_id).unwrap().worn);
    }
    same_as_server(&server, &mut body, who.1);
    // food, down to none
    let food = given(&server, &mut body, "II_CHR_FOO_COO_REMANTIS", 2);
    let eat = Action::UseItem {
        storage_id: food.storage_id,
    };
    // at full HP and between two meals the server may refuse; then no food is gone
    let (mut eaten, mut refused) = (0, 0);
    while let Some(b) = has(&body, food.storage_id) {
        match run(&server, &mut body, eat) {
            End::Done => {
                eaten += 1;
                let left = has(&body, food.storage_id).map_or(0, |b| b.count);
                assert_eq!(left, b.count - 1);
            }
            End::Refused | End::TimedOut => {
                refused += 1;
                assert_eq!(has(&body, food.storage_id), Some(b));
                assert!(refused < 40, "never eaten");
            }
            End::Replaced => panic!("nothing replaces a meal"),
        }
    }
    assert_eq!(eaten, 2);
    assert_eq!(run(&server, &mut body, eat), End::Refused, "none left");

    // stat points: two requests at once, then more than there are
    line(&server, &mut body, "/lv vagrant 10").unwrap();
    let before = view(&body).me.clone();
    assert!(before.stat_points >= 10, "{before:?}");
    let add = |str, sta| {
        Action::SpendPoints(Stats {
            str,
            sta,
            dex: 0,
            int: 0,
        })
    };
    let mut two = Actions::one(add(3, 1));
    assert!(two.push(add(0, 2)));
    assert!(two.push(add(before.stat_points, 0)));
    body.act(&two);
    tick(&server, &mut body);
    tick(&server, &mut body);
    let ends: Vec<_> = view(&body)
        .ended
        .iter()
        .map(|e| (e.action, e.end))
        .collect();
    assert_eq!(
        ends,
        [
            (add(before.stat_points, 0), End::Refused),
            (add(3, 1), End::Done),
            (add(0, 2), End::Done)
        ]
    );
    body.act(&Actions::none());
    let me = &view(&body).me;
    assert_eq!(me.stat_points, before.stat_points - 6);
    assert_eq!(
        (me.stats.str, me.stats.sta),
        (before.stats.str + 3, before.stats.sta + 3)
    );

    // the EXP stop: on, on again, off; the other value while one is pending
    let mut both = Actions::one(Action::StopExp(true));
    assert!(both.push(Action::StopExp(false)));
    body.act(&both);
    until(&server, &mut body, 10, "the EXP stop", |v| {
        v.pending.is_empty()
    });
    let ends: Vec<_> = view(&body)
        .ended
        .iter()
        .map(|e| (e.action, e.end))
        .collect();
    assert_eq!(
        ends,
        [
            (Action::StopExp(false), End::Refused),
            (Action::StopExp(true), End::Done)
        ]
    );
    body.act(&Actions::none());
    assert!(view(&body).me.exp_stopped);
    assert_eq!(run(&server, &mut body, Action::StopExp(true)), End::Done);
    assert!(view(&body).me.exp_stopped, "asked twice, toggled back");
    assert_eq!(run(&server, &mut body, Action::StopExp(false)), End::Done);
    assert!(!view(&body).me.exp_stopped);
    same_as_server(&server, &mut body, who.1);
}

/// A request the server drops without a word ends by its time limit.
#[test]
fn a_silent_refusal_times_out() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodymute");
    let mut body = joined(&server, who);
    let food = given(&server, &mut body, "II_CHR_FOO_COO_REMANTIS", 1);
    let eat = Action::UseItem {
        storage_id: food.storage_id,
    };
    // dead on the server, which ignores the request; the body learns it only with the same tick's messages
    assert!(body.run_line("/kill Bodymute"));
    body.act(&Actions::one(eat));
    let asked = view(&body).tick;
    let mut end = None;
    for _ in 0..60 {
        tick(&server, &mut body);
        if let Some(e) = view(&body).ended.iter().find(|e| e.action == eat) {
            end = Some((e.end, view(&body).tick - asked));
            break;
        }
    }
    let (end, ticks) = end.expect("never ended");
    assert_eq!(end, End::TimedOut);
    assert!((10..=20).contains(&ticks), "after {ticks} ticks");
}

#[test]
fn it_leaves_and_comes_back_with_the_same_state() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodyback");
    let mut body = joined(&server, who);
    to_the_field(&server, &mut body);
    line(&server, &mut body, "/lv vagrant 8").unwrap();
    line(&server, &mut body, "/ci II_CHR_FOO_COO_REMANTIS 7").unwrap();
    let spend = Action::SpendPoints(Stats {
        str: 2,
        ..Stats::default()
    });
    assert_eq!(run(&server, &mut body, spend), End::Done);
    let p = view(&body).me.place;
    let walk = Action::Walk {
        x: p.x + 8.0,
        z: p.z + 8.0,
    };
    assert_eq!(run(&server, &mut body, walk), End::Done);
    for _ in 0..10 {
        tick(&server, &mut body);
    }
    let before = view(&body).me.clone();

    // leaving drops what is pending
    body.act(&Actions::one(Action::Walk { x: p.x, z: p.z }));
    body.leave();
    assert_eq!(body.stage(), Stage::Leaving);
    assert!(body.view().is_none(), "a view while it leaves");
    assert_eq!(settle(&server, &mut body), Stage::Out(Out::Left));
    // "left" means saved: what the database has at this very moment
    let (account, character) = who;
    let saved = parts(&server)
        .persist
        .read_blocking(move |c| flyff_db::queries::load_character(c, account, character))
        .unwrap()
        .row;
    let at = (saved.pos[0] - before.place.x).hypot(saved.pos[2] - before.place.z);
    assert_eq!(u32::from(saved.level), before.level, "the final save");
    assert!(at < 1.0, "saved {at:.1} m from where it left");
    let gone = objects(&server, &[before.id]).remove(0);
    assert!(gone.is_none(), "the avatar is still there");

    // at once: the final save was awaited
    let mut again = joined(&server, who);
    for _ in 0..5 {
        tick(&server, &mut again);
    }
    let after = view(&again).me.clone();
    let far = after.place.distance(before.place).expect("another world");
    assert!(far < 0.6, "{far} m from where it left");
    // pools regenerate, and the object id is new at every login
    let same = Me {
        id: before.id,
        place: before.place,
        y: before.y,
        hp: before.hp,
        mp: before.mp,
        fp: before.fp,
        ..after.clone()
    };
    assert_eq!(same, before);
    assert_eq!(after.hp.max, before.hp.max);
    assert!(after.hp.now >= before.hp.now);

    // asked to leave before it is in: out, and nobody stays behind
    again.leave();
    assert_eq!(settle(&server, &mut again), Stage::Out(Out::Left));
    let mut early = Body::join(parts(&server), who.0, who.1);
    early.leave();
    assert_eq!(settle(&server, &mut early), Stage::Out(Out::Left));
    // kicked: it says so, and the next login works
    let mut body = joined(&server, who);
    server
        .handle()
        .game_sender()
        .send(GameInput::KickAccount {
            account: who.0,
            reason: flyff_common::rt::KickReason::GmKick,
            reply: None,
        })
        .unwrap();
    let mut stage = Stage::InWorld;
    for _ in 0..500 {
        server.step(1).unwrap();
        stage = body.step();
        if matches!(stage, Stage::Out(_)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let Stage::Out(Out::Ended(why)) = stage else {
        panic!("kicked: {stage:?}");
    };
    assert!(why.contains("GmKick"), "{why}");
    joined(&server, who);
}

/// 50 bodies on one thread, the one that steps the server: they join together, walk, and leave together.
#[test]
fn fifty_bodies_share_one_thread() {
    const N: usize = 50;
    let Some(server) = start() else {
        return;
    };
    let who: Vec<_> = (0..N)
        .map(|i| character(&server, &format!("Bodyno{i:02}")))
        .collect();
    let p = parts(&server);
    let mut bodies: Vec<Body> = who
        .iter()
        .map(|w| Body::join(p.clone(), w.0, w.1))
        .collect();
    let all = |bodies: &mut Vec<Body>, want: &dyn Fn(&Stage) -> bool| {
        let t = Instant::now();
        loop {
            server.step(1).unwrap();
            let there = bodies
                .iter_mut()
                .filter_map(|b| Some(b.step()).filter(|s| want(s)));
            if there.count() == N {
                return;
            }
            assert!(t.elapsed() < DB_LIMIT, "not all of them made it");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    all(&mut bodies, &|s| *s == Stage::InWorld);

    let goals: Vec<Action> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (at, turn) = (
                view(b).me.place,
                i as f32 / N as f32 * std::f32::consts::TAU,
            );
            Action::Walk {
                x: at.x + 6.0 * turn.cos(),
                z: at.z + 6.0 * turn.sin(),
            }
        })
        .collect();
    for (b, g) in bodies.iter_mut().zip(&goals) {
        b.act(&Actions::one(*g));
    }
    let mut ends = vec![None; N];
    let (mut spent, mut slowest, mut ticks) = (Duration::ZERO, Duration::ZERO, 0_u32);
    while ends.iter().any(Option::is_none) {
        server.step(1).unwrap();
        let t = Instant::now();
        for (b, end) in bodies.iter_mut().zip(&mut ends) {
            assert_eq!(b.step(), Stage::InWorld);
            if let Some(e) = view(b).ended.first() {
                *end = Some(e.end);
            }
            b.act(&Actions::none());
        }
        spent += t.elapsed();
        slowest = slowest.max(t.elapsed());
        ticks += 1;
        assert!(ticks < 300, "not all ended: {ends:?}");
    }
    let there = ends.iter().filter(|e| **e == Some(End::Done)).count();
    eprintln!(
        "{N} bodies: {there} arrived, {ticks} ticks, {:?} a tick for all of them, slowest {slowest:?}",
        spent / ticks
    );
    // a few may walk against a house
    assert!(there * 10 >= N * 8, "{there} of {N} arrived: {ends:?}");
    let seen = view(&bodies[0]).players.len();
    assert_eq!(seen, N - 1, "the first does not see all the others");

    for b in &mut bodies {
        b.leave();
    }
    all(&mut bodies, &|s| *s == Stage::Out(Out::Left));
}
