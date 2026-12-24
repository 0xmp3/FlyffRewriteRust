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
//! Skills, shots and combos are checked by what another player is told of them, and the length of a cast by asking the
//! server itself in every tick whether the bot is free again.
//!
//! Not covered: walls in the way of a shot or a skill (the body does not know them), skills on other players, arrows that
//! run out (the server takes none for a shot, which retail does), a purchase that the bag has no room for, a shop for Red Chips, a full bag, another player's drop and another player's monster (the texts that refuse them), another
//! world, monsters that shoot, fly or knock a player away, a real player steering by keys, a failed save, a body that
//! is not stepped for so long that messages are lost.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::start;
use flyff_common::defs::attribute::{HD_ONE, HD_TWO};
use flyff_common::defs::itemkind::{
    IK3_AXE, IK3_BCHARM, IK3_CHEERSTICK, IK3_CLOTH, IK3_EARRING, IK3_GLOVE, IK3_HAT, IK3_HELMET,
    IK3_KNUCKLEHAMMER, IK3_NECKLACE, IK3_RING, IK3_SHIELD, IK3_SHOES, IK3_SOCKETCARD,
    IK3_SOCKETCARD2, IK3_SUIT, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::job::{
    JOB_ACROBAT, JOB_ASSIST, JOB_BILLPOSTER, JOB_BLADE, JOB_KNIGHT, JOB_MAGICIAN, JOB_MERCENARY,
    JOB_VAGRANT,
};
use flyff_common::defs::neuz::{
    PARTS_BOOTS, PARTS_BULLET, PARTS_CAP, PARTS_CLOTH, PARTS_EARRING1, PARTS_EARRING2, PARTS_GLOVE,
    PARTS_HAT, PARTS_LWEAPON, PARTS_NECKLACE1, PARTS_RING1, PARTS_RING2, PARTS_RWEAPON,
    PARTS_SHIELD, PARTS_UPPER_BODY,
};
use flyff_common::defs::obj::MI_AIBATT1;
use flyff_common::rt::reply_pair;
use flyff_common::{AccountId, CharacterId, ObjId};
use flyff_data::props::item::ItemProp;
use flyff_game::GameInput;
use flyff_game::admin::events::EntityDetail;
use flyff_game::admin::map::EntityKind;
use flyff_game::admin::watch::{CharacterDetail, ContainerSnapshot};
use flyff_game::admin::{AdminConnId, AdminQuery, AdminQueryResult, AdminViewOp, ContainerLoc};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use flyff_sim::types::{OBJMSG_ATK1, OBJMSG_SITDOWN};
use ours_actor::Actor;
use ours_actor::systems::combat;
use ours_actor::systems::{gm, items};
use ours_bots::body::act::{goes_to, reach};
use ours_bots::body::{Body, Out, Parts, Stage};
use ours_bots::types::{
    Action, Actions, BagItem, BuffKind, End, Ended, Finish, Me, Monster, Npc, Place, Stats, View,
};
use ours_testkit::TestServer;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Real time a join or a leave may take: the database works on the wall clock.
const DB_LIMIT: Duration = Duration::from_secs(30);

fn parts(server: &TestServer) -> Parts {
    let bounds = server.handle().derived().bounds.clone();
    assert!(bounds.is_some(), "the test server has no model bounds");
    let motions = server.handle().derived().motions.clone();
    assert!(motions.is_some(), "the test server has no motion table");
    Parts::of(server, bounds).with_motions(motions)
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

/// Upgrade, element, its level and cards.
fn numbers(f: Finish) -> [u32; 4] {
    [f.upgrade, f.element, f.element_level, f.cards].map(u32::from)
}

/// The same of the server's own item.
fn finish_of(i: &pb::ItemElem) -> [u32; 4] {
    let cards = i.piercing.iter().flat_map(|p| &p.card_item_ids);
    let n = |v: i32| u32::try_from(v).unwrap();
    [
        n(i.ability_option),
        i.item_resist,
        n(i.resist_ability_option),
        u32::try_from(cards.filter(|c| **c != 0).count()).unwrap(),
    ]
}

/// The view of the bot itself against the server's own sheet.
fn same_as_server(server: &TestServer, body: &mut Body, c: CharacterId) {
    // the maxima come with its own position, which a bot that stands still asks for now and then
    for _ in 0..7 {
        tick(server, body);
    }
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
    let mut seen: Vec<_> = me
        .bag
        .iter()
        .map(|b| (b.worn, b.item, b.count, numbers(b.finish)))
        .collect();
    let mut real: Vec<_> = [(false, &bag), (true, &worn)]
        .into_iter()
        .flat_map(|(w, c)| {
            c.items.iter().map(move |i| {
                let count = u32::try_from(i.num).unwrap();
                (w, i.item_id, count, finish_of(i))
            })
        })
        .collect();
    seen.sort_unstable();
    real.sort_unstable();
    assert_eq!(seen, real, "the bag");
    let parts = |all: Vec<Option<u32>>| {
        let mut all: Vec<u32> = all.into_iter().flatten().collect();
        all.sort_unstable();
        all
    };
    assert_eq!(
        parts(me.bag.iter().map(|b| b.part).collect()),
        parts(worn.items.iter().map(|i| Some(i.obj_id)).collect()),
        "the parts"
    );
    assert_eq!((me.job, me.skill_points), (d.job, d.skill_points));
    let mut skills: Vec<_> = me.skills.iter().map(|s| (s.skill, s.level)).collect();
    let mut known: Vec<_> = d.skills.iter().map(|s| (s.skill, s.level)).collect();
    skills.sort_unstable();
    known.sort_unstable();
    assert_eq!(skills, known, "the skills");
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

/// Puts `item` on `part`.
fn wear(server: &TestServer, body: &mut Body, item: BagItem, part: u32) {
    let equip = Action::Equip {
        storage_id: item.storage_id,
        part,
    };
    assert_eq!(run(server, body, equip), End::Done, "{item:?}");
    let on = view(body).me.bag.iter().find(|b| b.part == Some(part));
    assert_eq!(on.map(|b| b.storage_id), Some(item.storage_id));
}

/// A weapon of a kind that a character of `level` can wear, by its number for a GM line.
fn weapon(server: &TestServer, kind3: u32, level: u32) -> String {
    let data = server.handle().data();
    let mut all = data
        .items
        .iter()
        .filter(|(_, p)| p.item_kind3 == kind3 && p.limit_level1 <= level);
    all.next().expect("no such weapon").0.to_string()
}

/// A monster with much HP beside the bot.
fn giant(server: &TestServer, body: &mut Body) -> ObjId {
    let known: Vec<ObjId> = view(body).monsters.iter().map(|m| m.id).collect();
    line(server, body, "/cn MI_BURUDENG4 1 0").unwrap();
    let mut new = view(body)
        .monsters
        .iter()
        .filter(|m| !known.contains(&m.id));
    new.next().expect("no giant").id
}

/// Up to `target`, then `actions` one after the other, each [`End::Done`]. A lucky hit knocks a monster into the air and
/// metres away: then all of it once more, from the first one on.
fn beside(server: &TestServer, body: &mut Body, target: ObjId, range: f32, actions: &[Action]) {
    let far = |body: &Body| {
        let m = monster(body, target).expect("it is dead");
        m.place.distance(view(body).me.place).unwrap()
    };
    'again: for _ in 0..20 {
        // what it did before is over, a combo too
        for _ in 0..30 {
            tick(server, body);
        }
        go_to(server, body, target, range);
        let near = far(body);
        for a in actions {
            let end = run(server, body, *a);
            if end == End::Refused && far(body) > near + 1.0 {
                continue 'again;
            }
            assert_eq!(end, End::Done, "{a:?}");
        }
        return;
    }
    panic!("knocked away 20 times");
}

/// What `who` was told of the attacks of `of` since the last call.
fn attacks(who: &mut Actor<'_>, mark: &mut usize, of: ObjId) -> Vec<u32> {
    who.drain().unwrap();
    let from = std::mem::replace(mark, who.log.len());
    let all = who.log[from..].iter().filter(|e| e.obj_id == of.0);
    let swings = all.filter_map(|e| match &e.msg {
        Msg::MeleeAttackNtf(m) => Some(m.atk_msg - OBJMSG_ATK1 + 1),
        _ => None,
    });
    swings.collect()
}

#[test]
fn it_sits_down_and_a_hit_makes_it_stand() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodysit");
    let mut body = joined(&server, who);
    to_the_field(&server, &mut body);
    line(&server, &mut body, "/lv vagrant 14").unwrap();
    let p = view(&body).me.place;
    let walk = |x| Action::Walk { x: p.x + x, z: p.z };
    // it ends the walk that was on
    body.act(&Actions::one(walk(40.0)));
    for _ in 0..5 {
        tick(&server, &mut body);
    }
    assert_eq!(run(&server, &mut body, Action::SitDown), End::Done);
    let seat = view(&body).me.place;
    assert!(view(&body).me.sitting);
    assert_eq!(run(&server, &mut body, walk(5.0)), End::Refused);
    for _ in 0..30 {
        tick(&server, &mut body);
    }
    assert!(
        view(&body).me.place.distance(seat).unwrap() < 0.5,
        "it went on"
    );
    // up, and at once down again: the server refuses that to one that is still on its way up
    assert_eq!(run(&server, &mut body, Action::StandUp), End::Done);
    assert!(!view(&body).me.sitting);
    assert_eq!(run(&server, &mut body, Action::SitDown), End::Done);
    // the same after a hit: to the server it stands
    line(&server, &mut body, "/cn MI_MUSHPANG1 3 1").unwrap();
    until(&server, &mut body, 600, "hit", |v| !v.me.sitting);
    assert!(view(&body).me.hp.now < view(&body).me.hp.max);
    line(&server, &mut body, "/ud").unwrap();
    let mut end = End::Refused;
    for _ in 0..20 {
        // not in the moment of the next hit
        end = run(&server, &mut body, Action::SitDown);
        if end == End::Done {
            break;
        }
    }
    assert_eq!(end, End::Done);
}

#[test]
fn it_fights_with_every_kind_of_weapon() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodyarms");
    let mut witness = Actor::spawn(&server, "Bodysees").unwrap();
    let mut body = joined(&server, who);
    line(&server, &mut body, "/ud").unwrap();
    to_the_field(&server, &mut body);
    let me = view(&body).me.id;
    let at = view(&body).me.place;
    gm::line(&mut witness, &format!("/teleport 1 {} {}", at.x, at.z)).unwrap();
    let mut mark = 0;
    let target = giant(&server, &mut body);
    let range = |body: &Body, a: &Action| reach(&server.handle().data(), &view(body).me, a);
    let (swing, shoot, zap) = (
        Action::Attack { target },
        Action::Shoot { target },
        Action::WandAttack { target },
    );

    // a sword: the whole combo, and anew after a pause
    line(&server, &mut body, "/lv mercenary 15").unwrap();
    assert_eq!(range(&body, &swing), Some(0.0));
    for weapon in [shoot, zap] {
        assert_eq!(range(&body, &weapon), None);
        assert_eq!(run(&server, &mut body, weapon), End::Refused);
    }
    // (only the last ones count: a try that was cut short comes before them)
    let mut last = |body: &mut Body, range, n: usize| {
        beside(&server, body, target, range, &vec![swing; n]);
        let all = attacks(&mut witness, &mut mark, me);
        // 0: all that it did since
        let from = if n == 0 { 0 } else { all.len() - n };
        all[from..].to_vec()
    };
    assert_eq!(last(&mut body, 0.0, 6), [1, 2, 3, 4, 1, 2]);
    // anew after a pause, also where it stands
    let mut anew = Vec::new();
    for _ in 0..10 {
        last(&mut body, 0.0, 1);
        for _ in 0..30 {
            tick(&server, &mut body);
        }
        if run(&server, &mut body, swing) == End::Done {
            anew = last(&mut body, 0.0, 0);
            break;
        }
    }
    assert_eq!(anew, [1]);

    // a yoyo: from further away, with two swings
    line(&server, &mut body, "/lv acrobat 60").unwrap();
    let yoyo = given(&server, &mut body, &weapon(&server, IK3_YOYO, 60), 1);
    // the server puts it into the right hand, whatever part is named
    let wrong = Action::Equip {
        storage_id: yoyo.storage_id,
        part: PARTS_BULLET,
    };
    assert_eq!(run(&server, &mut body, wrong), End::Refused);
    wear(&server, &mut body, yoyo, PARTS_RWEAPON);
    let far = range(&body, &swing).expect("no reach");
    assert!(far > 2.0, "a yoyo reaches {far} m");
    assert_eq!(last(&mut body, far, 4), [1, 2, 1, 2]);

    // a bow: not without arrows
    let bow = given(&server, &mut body, "II_WEA_BOW_BOW15", 1);
    wear(&server, &mut body, bow, PARTS_RWEAPON);
    assert_eq!(run(&server, &mut body, shoot), End::Refused, "no arrows");
    let arrows = given(&server, &mut body, "II_WEA_SEC_ACR_ARROW", 100);
    wear(&server, &mut body, arrows, PARTS_BULLET);
    assert_eq!(run(&server, &mut body, swing), End::Refused, "with a bow");
    let far = range(&body, &shoot).expect("no reach");
    beside(&server, &mut body, target, far, &[shoot; 3]);

    // a wand: no MP
    line(&server, &mut body, "/lv magician 60").unwrap();
    let wand = given(&server, &mut body, &weapon(&server, IK3_WAND, 60), 1);
    wear(&server, &mut body, wand, PARTS_RWEAPON);
    assert_eq!(range(&body, &zap), Some(15.0));
    let full = view(&body).me.mp;
    assert_eq!(full.now, full.max);
    for _ in 0..3 {
        beside(&server, &mut body, target, 15.0, &[zap]);
        assert_eq!(view(&body).me.mp, full, "it paid for a bolt");
    }
    // the bolts and arrows did arrive
    for _ in 0..40 {
        tick(&server, &mut body);
    }
    let hit = object(&server, target);
    assert!(hit.hp < hit.hp_max, "nothing hit");
    let fighting = monster(&body, target).map(|m| m.fighting);
    assert_eq!(fighting, Some(Some(me)));
}

/// How long the server keeps a player busy with `skill`: asked in every tick whether it may sit down.
fn busy(server: &TestServer, a: &mut Actor<'_>, skill: u32) -> u64 {
    let slot = combat::skill_slots(a).iter().position(|s| *s == skill);
    let me = a.obj_id;
    let mut mark = a.log.len();
    a.send(pb::client_envelope::Msg::UseSkillReq(pb::UseSkillReq {
        slot: u32::try_from(slot.expect("not known")).unwrap(),
        target: me,
        ..Default::default()
    }))
    .unwrap();
    let now = || {
        let t = server.handle().telemetry();
        t.tick.load(std::sync::atomic::Ordering::Relaxed)
    };
    let mut began = None;
    for _ in 0..200 {
        a.wait_ticks(1).unwrap();
        let from = std::mem::replace(&mut mark, a.log.len());
        let told: Vec<_> = a.log[from..].to_vec();
        for e in told {
            match e.msg {
                Msg::UseSkillNtf(_) if e.obj_id == me => began = Some(now()),
                Msg::MotionNtf(m) if e.obj_id == me && m.obj_msg == OBJMSG_SITDOWN => {
                    let free = now();
                    a.send(pb::client_envelope::Msg::MotionReq(pb::MotionReq {
                        obj_msg: OBJMSG_SITDOWN + 1,
                    }))
                    .unwrap();
                    a.wait_ticks(40).unwrap();
                    return free - began.expect("it never began");
                }
                _ => {}
            }
        }
        if began.is_some() {
            a.send(pb::client_envelope::Msg::MotionReq(pb::MotionReq {
                obj_msg: OBJMSG_SITDOWN,
            }))
            .unwrap();
        }
    }
    panic!("skill {skill}: busy for good");
}

/// `Done` comes when the server lets the bot do the next thing: not sooner, and at most three ticks later.
#[test]
fn a_cast_is_done_when_the_bot_is_free_again() {
    let Some(server) = start() else { return };
    let mut a = Actor::spawn(&server, "Bodyclock").unwrap();
    let who = character(&server, "Bodycasts");
    let mut body = joined(&server, who);
    let data = server.handle().data();
    for (job, id) in [("mercenary", JOB_MERCENARY), ("assist", JOB_ASSIST)] {
        gm::line(&mut a, &format!("/lv {job} 60")).unwrap();
        gm::line(&mut a, "/skilllevelAll").unwrap();
        line(&server, &mut body, &format!("/lv {job} 60")).unwrap();
        line(&server, &mut body, "/skilllevelAll").unwrap();
        assert_eq!(view(&body).me.job, id);
        let target = view(&body).me.id;
        // those it can cast on itself with what a Vagrant wears
        let skills: Vec<u32> = view(&body).me.skills.iter().map(|s| s.skill).collect();
        let mut cast = 0;
        for skill in skills {
            let own = data.skill(skill).is_some_and(|p| p.evildoing > 0);
            if !own || cast == 3 {
                continue;
            }
            // the server begins it in the next tick
            let began = view(&body).tick + 1;
            let end = run(&server, &mut body, Action::CastSkill { skill, target });
            if end == End::Refused {
                continue; // it needs a weapon
            }
            assert_eq!(end, End::Done);
            cast += 1;
            let took = view(&body).tick - began;
            // nothing in the way of the next thing
            let sit = run(&server, &mut body, Action::SitDown);
            assert_eq!(sit, End::Done, "skill {skill}: it was still busy");
            assert_eq!(run(&server, &mut body, Action::StandUp), End::Done);
            let buffs = &view(&body).me.buffs;
            assert!(
                buffs
                    .iter()
                    .any(|b| b.kind == BuffKind::Skill && b.id == skill)
            );
            let real = busy(&server, &mut a, skill);
            eprintln!("skill {skill}: free after {real} ticks, done after {took}");
            assert!(took <= real + 3, "skill {skill}: {took} for {real} ticks");
        }
        assert!(cast > 0, "{job} cast nothing");
    }
}

#[test]
fn it_learns_a_skill_and_kills_with_it() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodyskill");
    let mut body = joined(&server, who);
    line(&server, &mut body, "/ud").unwrap();
    to_the_field(&server, &mut body);
    line(&server, &mut body, "/lv mercenary 60").unwrap();
    let data = server.handle().data();
    // the first that a sword can do, and that needs no other
    let me = view(&body).me.clone();
    let id = |define: &str| data.defines.get(define).unwrap().cast_unsigned();
    let skill = id("SI_VAG_ONE_CLEANHIT");
    let needs = id("SI_VAG_ONE_BRANDISH");
    let raise = |skill, level| Action::RaiseSkill { skill, level };
    let level = |b: &Body, skill| {
        let all = &view(b).me.skills;
        all.iter().find(|s| s.skill == skill).unwrap().level
    };
    assert_eq!(level(&body, skill), 0);
    let target = giant(&server, &mut body);
    let cast = Action::CastSkill { skill, target };
    go_to(&server, &mut body, target, 0.0);
    assert_eq!(run(&server, &mut body, cast), End::Refused, "not learned");
    // two at once, the second needs the first; and one level too many
    let mut two = Actions::one(raise(skill, 5));
    assert!(two.push(raise(needs, 1)));
    assert!(two.push(raise(skill, 99)));
    body.act(&two);
    until(&server, &mut body, 20, "learned", |v| v.pending.is_empty());
    assert_eq!((level(&body, skill), level(&body, needs)), (5, 1));
    assert!(view(&body).me.skill_points < me.skill_points);
    same_as_server(&server, &mut body, who.1);

    // in the middle of its swings, and swings right after it: a swing asked for during the skill would be lost
    let swing = Action::Attack { target };
    for _ in 0..3 {
        let fp = view(&body).me.fp.now;
        beside(&server, &mut body, target, 0.0, &[swing, cast]);
        assert!(view(&body).me.fp.now < fp, "it cost nothing");
        beside(&server, &mut body, target, 0.0, &[cast, swing]);
    }
    // out of reach
    let p = view(&body).me.place;
    let away = Action::Walk {
        x: p.x + 15.0,
        z: p.z,
    };
    assert_eq!(run(&server, &mut body, away), End::Done);
    assert_eq!(run(&server, &mut body, cast), End::Refused);
    // and a small one dies of it
    line(&server, &mut body, "/cn MI_AIBATT1 1 0").unwrap();
    let mut near = view(&body).monsters.clone();
    near.retain(|m| m.kind == MI_AIBATT1);
    let here = view(&body).me.place;
    let far = |m: &Monster| m.place.distance(here).unwrap();
    near.sort_by(|a, b| far(a).total_cmp(&far(b)));
    let target = near.first().expect("no Aibatt").id;
    let cast = Action::CastSkill { skill, target };
    for _ in 0..10 {
        if monster(&body, target).is_none() {
            return;
        }
        if run(&server, &mut body, cast) == End::Refused && monster(&body, target).is_some() {
            go_to(&server, &mut body, target, 0.0);
        }
    }
    panic!("it lives");
}

/// Beside a shopkeeper who sells `what`, and what that is.
fn at_a_shop(server: &TestServer, body: &mut Body) -> (Npc, u32) {
    let data = server.handle().data();
    let mut all = Vec::new();
    for n in objects_of_flaris(server) {
        let Some(def) = data.npc(&n.0) else { continue };
        if def.vendor.vendor_type != 0 {
            continue;
        }
        // stacks that are filled for little
        for e in def.vendor.tabs.iter().flat_map(|t| &t.stock) {
            let p = data.item(e.item);
            if let Some(p) = p.filter(|p| (10..=9999).contains(&p.pack_max)) {
                all.push((p.cost, e.item, n.clone()));
            }
        }
    }
    all.sort_by_key(|(cost, item, _)| (*cost, *item));
    let (_, item, (key, x, z)) = all.swap_remove(0);
    let to = Action::Teleport(Place {
        world: flyff_common::WorldId(1),
        x: x + 2.0,
        z: z + 2.0,
    });
    assert_eq!(run(server, body, to), End::Done);
    let npc = view(body).npcs.iter().find(|v| *v.key == *key).cloned();
    (npc.expect("the shopkeeper is not in sight"), item)
}

/// The keys and places of the shopkeepers of Flaris.
fn objects_of_flaris(server: &TestServer) -> Vec<(String, f32, f32)> {
    let data = server.handle().data();
    let keys = data
        .npcs
        .by_key
        .iter()
        .filter(|(k, n)| k.to_ascii_lowercase().starts_with("mafl_") && n.is_vendor());
    let mut out = Vec::new();
    for (key, n) in keys {
        let found = ask(server, vec![AdminQuery::Find(key.clone())]).remove(0);
        let AdminQueryResult::Find(hits) = found else {
            continue;
        };
        let here = hits
            .iter()
            .find(|h| h.world == 1 && h.kind == EntityKind::Npc);
        out.extend(here.map(|h| (n.key.clone(), h.x, h.z)));
    }
    out
}

#[test]
fn it_buys_and_sells() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodyshop");
    let mut body = joined(&server, who);
    let (keeper, item) = at_a_shop(&server, &mut body);
    let npc = keeper.id;
    let pack = server.handle().data().item(item).unwrap().pack_max;
    let held = |b: &Body| -> u32 {
        let bag = &view(b).me.bag;
        bag.iter().filter(|i| i.item == item).map(|i| i.count).sum()
    };
    line(&server, &mut body, "/gg 50000000").unwrap();
    let rich = view(&body).me.gold;
    // more than two stacks: three purchases, half a second apart
    let count = pack * 2 + 3;
    let buy = |count| Action::Buy { npc, item, count };
    let from = view(&body).tick;
    let before = held(&body);
    assert_eq!(run(&server, &mut body, buy(count)), End::Done);
    let took = view(&body).tick - from;
    assert!((16..45).contains(&took), "{took} ticks");
    assert_eq!(held(&body), before + count);
    assert!(view(&body).me.gold < rich);
    same_as_server(&server, &mut body, who.1);

    // sold again, with a purchase right behind it; the window is closed then, else the server lets it eat nothing
    let stack = *view(&body)
        .me
        .bag
        .iter()
        .find(|b| b.item == item && b.count > 5)
        .unwrap();
    let sell = Action::Sell {
        npc,
        storage_id: stack.storage_id,
        count: 5,
    };
    let (had, gold) = (held(&body), view(&body).me.gold);
    assert_eq!(run(&server, &mut body, sell), End::Done);
    assert_eq!(held(&body), had - 5);
    assert!(view(&body).me.gold > gold);
    let food = given(&server, &mut body, "II_CHR_FOO_COO_REMANTIS", 2);
    line(&server, &mut body, "/lv vagrant 10").unwrap();
    let eat = Action::UseItem {
        storage_id: food.storage_id,
    };
    let gone = (0..20).any(|_| run(&server, &mut body, eat) == End::Done);
    assert!(gone, "the window is still open");

    // not what is worn, not what is not sold here
    let worn = *view(&body).me.bag.iter().find(|b| b.worn).unwrap();
    for action in [
        Action::Sell {
            npc,
            storage_id: worn.storage_id,
            count: 1,
        },
        Action::Buy {
            npc,
            item: worn.item,
            count: 1,
        },
        buy(0),
    ] {
        assert_eq!(run(&server, &mut body, action), End::Refused, "{action:?}");
    }
    // the penya reaches for a few only: those stay
    let cost = rich - gold;
    let few = cost * 5 / count;
    let spare = view(&body).me.gold - few;
    line(&server, &mut body, &format!("/gg -{spare}")).ok();
    if view(&body).me.gold < cost {
        let had = held(&body);
        assert_eq!(run(&server, &mut body, buy(pack)), End::Refused);
        let got = held(&body) - had;
        assert!(got > 0 && got < pack, "{got} of {pack}");
        same_as_server(&server, &mut body, who.1);
    } else {
        panic!("still {} penya", view(&body).me.gold);
    }
    // it walks off in between
    let mut both = Actions::one(buy(1));
    assert!(both.push(Action::Teleport(Place {
        x: view(&body).me.place.x + 60.0,
        ..view(&body).me.place
    })));
    body.act(&both);
    until(&server, &mut body, 60, "ended", |v| v.pending.is_empty());
    let ends = &view(&body).ended;
    let bought = ends.iter().find(|e| e.action == buy(1));
    assert_eq!(bought.map(|e| e.end), Some(End::Refused));
}

#[test]
fn the_server_gives_items_a_job_and_a_place() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodygift");
    let mut body = joined(&server, who);
    let change = Action::ChangeJob { job: JOB_ACROBAT };
    // too low, then not a first job
    assert_eq!(run(&server, &mut body, change), End::Refused);
    line(&server, &mut body, "/lv vagrant 15").unwrap();
    let before = view(&body).me.clone();
    assert_eq!(before.job, JOB_VAGRANT);
    assert_eq!(run(&server, &mut body, change), End::Done);
    let me = view(&body).me.clone();
    assert_eq!(me.job, JOB_ACROBAT);
    assert!(me.skills.len() > before.skills.len() && me.skill_points > before.skill_points);
    assert_eq!((me.stats.str, me.stat_points), (15, 28));
    same_as_server(&server, &mut body, who.1);
    assert_eq!(run(&server, &mut body, change), End::Done, "it is one");
    let other = Action::ChangeJob { job: JOB_MAGICIAN };
    assert_eq!(run(&server, &mut body, other), End::Refused);

    // more arrows than a stack holds
    let data = server.handle().data();
    let arrow = data.defines.get("II_WEA_SEC_ACR_ARROW").unwrap();
    let item = arrow.cast_unsigned();
    let pack = data.item(item).unwrap().pack_max;
    let give = |count| Action::Give { item, count };
    assert_eq!(run(&server, &mut body, give(pack + 7)), End::Done);
    let held = |b: &Body| {
        let bag = view(b).me.bag.iter().filter(|i| i.item == item);
        bag.map(|i| i.count).sum::<u32>()
    };
    assert_eq!(held(&body), pack + 7);
    let nothing = Action::Give {
        item: 9_999_999,
        count: 1,
    };
    assert_eq!(run(&server, &mut body, nothing), End::Refused);
    // no room: some of it came
    assert_eq!(run(&server, &mut body, give(pack * 300)), End::Refused);
    let full = held(&body);
    assert!(full > pack * 10 && full < pack * 300, "{full} arrows");
    same_as_server(&server, &mut body, who.1);

    // to another world and back; it takes the place of a walk
    let home = view(&body).me.place;
    let walk = Action::Walk {
        x: home.x + 30.0,
        z: home.z,
    };
    body.act(&Actions::one(walk));
    tick(&server, &mut body);
    let far = Place {
        x: home.x + 100.4,
        z: home.z + 0.3,
        ..home
    };
    body.act(&Actions::one(Action::Teleport(far)));
    let mut ends = Vec::new();
    for _ in 0..20 {
        tick(&server, &mut body);
        ends.extend(view(&body).ended.iter().map(|e| e.end));
        body.act(&Actions::none());
    }
    assert_eq!(ends, [End::Replaced, End::Done]);
    // where it was put, and not walking on from there
    let me = view(&body).me.clone();
    assert!(me.place.distance(far).unwrap() < 1.5, "{:?}", me.place);
    assert!(off(me.place, &object(&server, me.id)) < 0.1);
    body.step();
    let nowhere = Place {
        world: flyff_common::WorldId(60_000),
        ..home
    };
    let end = run(&server, &mut body, Action::Teleport(nowhere));
    assert_eq!(end, End::Refused);
}

/// `Actor::spawn` makes men.
const MAN: u32 = 0;

/// The first item of the data that `is` it.
fn first_item(server: &TestServer, what: &str, is: impl Fn(&ItemProp) -> bool) -> u32 {
    let data = server.handle().data();
    let mut all: Vec<_> = data.items.values().filter(|p| is(p)).collect();
    all.sort_by_key(|p| p.id);
    all.first().unwrap_or_else(|| panic!("no {what}")).id
}

/// Has the server give a finished item and returns it.
fn finished(server: &TestServer, body: &mut Body, item: u32, finish: Finish, card: u32) -> BagItem {
    let known: Vec<u32> = view(body).me.bag.iter().map(|b| b.storage_id).collect();
    let give = Action::GiveFinished {
        item,
        count: 1,
        finish,
        card,
    };
    assert_eq!(run(server, body, give), End::Done, "{give:?}");
    let mut new = view(body).me.bag.clone();
    new.retain(|b| !known.contains(&b.storage_id));
    let [new] = new[..] else {
        panic!("{} new items", new.len())
    };
    assert_eq!((new.item, new.count, new.worn), (item, 1, false));
    assert_eq!(new.finish, finish);
    new
}

#[test]
fn the_server_gives_finished_items_all_or_nothing() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodykit");
    let mut body = joined(&server, who);
    line(&server, &mut body, "/lv mercenary 60").unwrap();
    let data = server.handle().data();
    let first = |what: &str, is: &dyn Fn(&ItemProp) -> bool| first_item(&server, what, is);
    let sword = first("sword", &|p| {
        p.item_kind3 == IK3_SWD && p.item_job == JOB_MERCENARY && p.limit_level1 == 15
    });
    let suit = first("suit", &|p| {
        p.item_kind3 == IK3_SUIT && p.item_job == JOB_MERCENARY && p.limit_level1 == 15
    });
    let ring = first("ring", &|p| {
        p.item_kind3 == IK3_RING && data.accessory.items.iter().any(|a| a.item == p.id)
    });
    let hat = first("hat", &|p| {
        p.parts == PARTS_HAT && p.charged == 1 && p.item_sex == MAN
    });
    let (card, suit_card) = (
        first("weapon card", &|p| p.item_kind3 == IK3_SOCKETCARD2),
        first("suit card", &|p| p.item_kind3 == IK3_SOCKETCARD),
    );
    let finish = |upgrade, element, level, cards| {
        let plain = Finish::plus(upgrade);
        plain.with_element(element, level).with_cards(cards)
    };
    let plain = Finish::default();
    let blade = finished(&server, &mut body, sword, finish(10, 1, 10, 3), card);
    finished(&server, &mut body, suit, finish(4, 0, 0, 4), suit_card);
    finished(&server, &mut body, ring, finish(20, 0, 0, 0), 0);
    let costume = finished(&server, &mut body, hat, plain, 0);
    same_as_server(&server, &mut body, who.1);

    // no: another's card, too high, an element on a ring, sockets on a ring, more than a stack, no such item
    let arrow = data.defines.get("II_WEA_SEC_ACR_ARROW").unwrap();
    let arrow = arrow.cast_unsigned();
    let pack = data.item(arrow).unwrap().pack_max;
    let give = |item, count, finish, card| Action::GiveFinished {
        item,
        count,
        finish,
        card,
    };
    let before = view(&body).me.bag.clone();
    for no in [
        give(sword, 1, finish(0, 0, 0, 1), suit_card),
        give(sword, 1, finish(11, 0, 0, 0), 0),
        give(suit, 1, finish(0, 0, 0, 5), suit_card),
        give(ring, 1, finish(0, 1, 1, 0), 0),
        give(ring, 1, finish(0, 0, 0, 1), card),
        give(sword, 2, plain, 0),
        give(arrow, pack + 1, plain, 0),
        give(9_999_999, 1, plain, 0),
    ] {
        assert_eq!(run(&server, &mut body, no), End::Refused, "{no:?}");
        assert_eq!(view(&body).me.bag, before, "{no:?}");
    }

    // put on and changed by the server: still told right
    let wear_it = Action::Equip {
        storage_id: costume.storage_id,
        part: PARTS_HAT,
    };
    assert_eq!(run(&server, &mut body, wear_it), End::Done);
    let (id, upgraded) = (blade.storage_id, finish(5, 3, 2, 3));
    line(&server, &mut body, &format!("/ritem {id} 3 2 5")).unwrap();
    let held = |body: &Body, item| {
        let bag = &view(body).me.bag;
        let b = bag.iter().find(|b| b.item == item).copied();
        b.unwrap_or_else(|| panic!("{item} is gone"))
    };
    assert_eq!(held(&body, sword).finish, upgraded);
    same_as_server(&server, &mut body, who.1);

    // Nothing of it has an end, the worn costume neither, also not after some time
    for _ in 0..60 {
        tick(&server, &mut body);
    }
    let (_, bag, worn) = sheet(&server, who.1);
    let all: Vec<&pb::ItemElem> = bag.items.iter().chain(&worn.items).collect();
    assert!(all.iter().all(|i| i.keep_time_at == 0 && i.flag & 1 == 0));
    let of = |item| all.iter().find(|i| i.item_id == item).unwrap();
    assert!(of(hat).charged && !of(sword).charged && !of(ring).charged);

    // and all of it is there at the next login
    body.step();
    body.leave();
    assert_eq!(settle(&server, &mut body), Stage::Out(Out::Left));
    let mut body = joined(&server, who);
    assert_eq!(held(&body, sword).finish, upgraded);
    assert_eq!(held(&body, suit).finish, finish(4, 0, 0, 4));
    assert_eq!(held(&body, hat).part, Some(PARTS_HAT));
    same_as_server(&server, &mut body, who.1);

    // a full bag, with room for seven arrows on a stack that is there
    let arrows = |count| give(arrow, count, plain, 0);
    assert_eq!(run(&server, &mut body, arrows(pack - 7)), End::Done);
    let mut swords = 0;
    while run(&server, &mut body, give(sword, 1, plain, 0)) == End::Done {
        swords += 1;
        assert!(swords < 200, "the bag is never full");
    }
    assert!(swords > 10, "{swords} swords");
    // eight are too many, and then not even the seven come
    let bag = view(&body).me.bag.clone();
    assert_eq!(run(&server, &mut body, arrows(8)), End::Refused);
    assert_eq!(view(&body).me.bag, bag);
    assert_eq!(run(&server, &mut body, arrows(7)), End::Done);
    same_as_server(&server, &mut body, who.1);
}

/// Puts a new `item` on, on the part the body says the server will choose: that has to be `part`.
fn dress(server: &TestServer, body: &mut Body, item: u32, part: u32) -> u32 {
    let new = finished(server, body, item, Finish::default(), 0);
    let to = goes_to(&server.handle().data(), &view(body).me, item);
    assert_eq!(to, Some(part), "item {item}");
    let storage_id = new.storage_id;
    let end = run(server, body, Action::Equip { storage_id, part });
    assert_eq!(end, End::Done, "item {item} on {part}");
    storage_id
}

/// What is on `part`: its storage id.
fn on(body: &Body, part: u32) -> Option<u32> {
    let bag = &view(body).me.bag;
    let worn = bag.iter().find(|b| b.part == Some(part));
    worn.map(|b| b.storage_id)
}

/// All that a grown bot wears, with what the server makes room for and what it does not.
#[test]
fn it_puts_on_weapons_for_both_hands_jewellery_and_costumes() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodydress");
    let mut body = joined(&server, who);
    let weapon = |job: u32, kind: u32, handed: u32| {
        first_item(&server, "weapon", |p| {
            (p.item_job, p.item_kind3, p.handed) == (job, kind, handed) && p.limit_level1 <= 60
        })
    };
    let shield = first_item(&server, "shield", |p| {
        p.item_kind3 == IK3_SHIELD && p.limit_level1 == 15
    });
    let off = |body: &mut Body, id| {
        let end = run(&server, body, Action::TakeOff { storage_id: id });
        assert_eq!(end, End::Done);
        assert!(
            !view(body)
                .me
                .bag
                .iter()
                .any(|b| b.storage_id == id && b.worn)
        );
    };

    // a Blade: a weapon in each hand
    line(&server, &mut body, "/lv blade 60").unwrap();
    assert_eq!(view(&body).me.job, JOB_BLADE);
    if let Some(id) = on(&body, PARTS_RWEAPON) {
        off(&mut body, id);
    }
    let axe = weapon(JOB_MERCENARY, IK3_AXE, HD_ONE);
    let one = dress(&server, &mut body, axe, PARTS_RWEAPON);
    let two = dress(&server, &mut body, axe, PARTS_LWEAPON);
    let hands = |body: &Body| (on(body, PARTS_RWEAPON), on(body, PARTS_LWEAPON));
    assert_eq!(hands(&body), (Some(one), Some(two)));
    // new ones for both: the server replaces the left one, so the right one has to come off first
    let three = dress(&server, &mut body, axe, PARTS_LWEAPON);
    assert_eq!(hands(&body), (Some(one), Some(three)));
    off(&mut body, one);
    assert_eq!(hands(&body), (Some(three), None), "it moves over");
    let four = dress(&server, &mut body, axe, PARTS_LWEAPON);
    assert_eq!(hands(&body), (Some(three), Some(four)));
    same_as_server(&server, &mut body, who.1);
    // a shield takes the place of the left one
    let guard = dress(&server, &mut body, shield, PARTS_SHIELD);
    assert_eq!(hands(&body), (Some(three), None));

    // a Knight: one for both hands over weapon and shield
    line(&server, &mut body, "/lv knight 60").unwrap();
    assert_eq!(view(&body).me.job, JOB_KNIGHT);
    assert_eq!(on(&body, PARTS_SHIELD), Some(guard));
    let big = dress(
        &server,
        &mut body,
        weapon(JOB_KNIGHT, IK3_SWD, HD_TWO),
        PARTS_RWEAPON,
    );
    assert_eq!(hands(&body), (Some(big), None));
    assert_eq!(on(&body, PARTS_SHIELD), None);
    same_as_server(&server, &mut body, who.1);

    // a Billposter: knuckles, shield and the cards for its posters; then its stick, for both hands
    line(&server, &mut body, "/lv billposter 60").unwrap();
    assert_eq!(view(&body).me.job, JOB_BILLPOSTER);
    let knuckles = weapon(JOB_ASSIST, IK3_KNUCKLEHAMMER, HD_ONE);
    dress(&server, &mut body, knuckles, PARTS_RWEAPON);
    dress(&server, &mut body, shield, PARTS_SHIELD);
    let posters = first_item(&server, "poster", |p| p.item_kind3 == IK3_BCHARM);
    let posters = dress(&server, &mut body, posters, PARTS_BULLET);
    let stick = weapon(JOB_ASSIST, IK3_CHEERSTICK, HD_TWO);
    dress(&server, &mut body, stick, PARTS_RWEAPON);
    assert_eq!(on(&body, PARTS_SHIELD), None);
    assert_eq!(on(&body, PARTS_BULLET), Some(posters));

    // two rings and two earrings: the second one on the free part, a third on the first
    for (kind, first, second) in [
        (IK3_RING, PARTS_RING1, PARTS_RING2),
        (IK3_EARRING, PARTS_EARRING1, PARTS_EARRING2),
    ] {
        let item = first_item(&server, "jewel", |p| {
            p.item_kind3 == kind && p.limit_level1 <= 60
        });
        let one = dress(&server, &mut body, item, first);
        let two = dress(&server, &mut body, item, second);
        assert_eq!(
            (on(&body, first), on(&body, second)),
            (Some(one), Some(two))
        );
        let three = dress(&server, &mut body, item, first);
        assert_eq!(
            (on(&body, first), on(&body, second)),
            (Some(three), Some(two))
        );
        // the second one is replaced after it was taken off
        off(&mut body, two);
        assert_eq!((on(&body, first), on(&body, second)), (Some(three), None));
        let four = dress(&server, &mut body, item, second);
        assert_eq!(
            (on(&body, first), on(&body, second)),
            (Some(three), Some(four))
        );
    }
    let necklace = first_item(&server, "necklace", |p| {
        p.item_kind3 == IK3_NECKLACE && p.limit_level1 <= 60
    });
    for _ in 0..2 {
        let id = dress(&server, &mut body, necklace, PARTS_NECKLACE1);
        assert_eq!(on(&body, PARTS_NECKLACE1), Some(id));
    }

    // a costume over the armour, which stays on
    let armour = [(IK3_SUIT, PARTS_UPPER_BODY), (IK3_HELMET, PARTS_CAP)].map(|(kind, part)| {
        let item = first_item(&server, "armour", |p| {
            let fits = p.item_job == JOB_ASSIST && p.limit_level1 <= 60;
            fits && p.item_kind3 == kind && p.item_sex == MAN
        });
        (part, dress(&server, &mut body, item, part))
    });
    for (kind, part) in [
        (IK3_HAT, PARTS_HAT),
        (IK3_CLOTH, PARTS_CLOTH),
        (IK3_GLOVE, PARTS_GLOVE),
        (IK3_SHOES, PARTS_BOOTS),
    ] {
        let item = first_item(&server, "costume", |p| {
            p.item_kind3 == kind && p.parts == part && p.charged == 1 && p.item_sex == MAN
        });
        dress(&server, &mut body, item, part);
    }
    for (part, id) in armour {
        assert_eq!(on(&body, part), Some(id), "the armour on {part} came off");
    }
    same_as_server(&server, &mut body, who.1);

    // taken off already, not there, and without a free slot
    let take_off = |storage_id| Action::TakeOff { storage_id };
    assert_eq!(run(&server, &mut body, take_off(guard)), End::Done);
    assert_eq!(run(&server, &mut body, take_off(9_999)), End::Refused);
    let give = Action::GiveFinished {
        item: axe,
        count: 1,
        finish: Finish::default(),
        card: 0,
    };
    while run(&server, &mut body, give) == End::Done {}
    let ring = on(&body, PARTS_RING1).unwrap();
    assert_eq!(run(&server, &mut body, take_off(ring)), End::Refused);
    assert_eq!(on(&body, PARTS_RING1), Some(ring));
}

/// Players are told of a bot's buff as of a player's: the one near by at the cast, one who comes later at first sight.
#[test]
fn players_are_told_of_its_buffs() {
    let Some(server) = start() else { return };
    let who = character(&server, "Bodybuffs");
    let mut near = Actor::spawn(&server, "Bodynear").unwrap();
    let mut body = joined(&server, who);
    line(&server, &mut body, "/lv mercenary 60").unwrap();
    line(&server, &mut body, "/skilllevelAll").unwrap();
    let data = server.handle().data();
    let skill = data.defines.get("SI_MER_SUP_BLAZINGSWORD").unwrap();
    let skill = skill.cast_unsigned();
    let target = view(&body).me.id;
    near.drain().unwrap();
    let mark = near.log.len();
    let cast = Action::CastSkill { skill, target };
    assert_eq!(run(&server, &mut body, cast), End::Done);
    near.drain().unwrap();
    let kind = u32::from(flyff_game::buff::BuffKind::Skill.as_u8());
    assert!(
        near.log[mark..]
            .iter()
            .any(|e| matches!(&e.msg, Msg::SetSkillState(s)
            if s.target == target.0 && s.buff_type == kind && s.buff_id == skill)),
        "the player near by was not told"
    );
    let mut late = Actor::spawn(&server, "Bodylate").unwrap();
    late.wait_ticks(5).unwrap();
    let sight = late.log.iter().find_map(|e| match &e.msg {
        Msg::SpawnPlayer(s) if e.obj_id == target.0 => Some(s.buffs.clone()),
        _ => None,
    });
    let sight = sight.expect("the bot never came into view");
    assert!(
        sight
            .iter()
            .any(|b| b.r#type == kind && b.id == skill && b.remain_ms > 0),
        "{sight:?}"
    );
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The lobby is told nothing about a bot, neither of a refused join nor of a leave: it logged an error for each leave. An
/// actor that leaves after it has no login either and is not a bot: its error shows that the router got that far.
#[test]
fn the_lobby_hears_nothing_of_a_bot() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    // the router runs on a thread of the server's; nextest gives each test a process of its own
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let Some(server) = start() else {
        return;
    };
    let bot = character(&server, "Quietbot");
    let mut body = joined(&server, bot);
    let mut twice = Body::join(parts(&server), bot.0, bot.1);
    assert!(matches!(
        settle(&server, &mut twice),
        Stage::Out(Out::Refused(_))
    ));
    body.leave();
    assert_eq!(settle(&server, &mut body), Stage::Out(Out::Left));
    let last = character(&server, "Lastactor");

    let text = || String::from_utf8(log.0.lock().clone()).unwrap();
    let errors = |of: AccountId| {
        let account = format!("account={} ", of.0);
        text()
            .lines()
            .filter(|l| l.contains("without a registry entry") && l.contains(&account))
            .count()
    };
    let t = Instant::now();
    while errors(last.0) == 0 {
        assert!(t.elapsed() < DB_LIMIT, "the actor's leave was not logged");
        std::thread::sleep(Duration::from_millis(5));
    }
    // one: the actor that made the bot's character left as an actor
    assert_eq!(errors(bot.0), 1, "the bot's leave reached the lobby");
    assert!(
        !text().contains("JoinFailed for an unknown session"),
        "the bot's refused join reached the lobby"
    );
}
