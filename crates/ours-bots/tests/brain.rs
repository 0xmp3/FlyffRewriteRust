//! The brain on the manual clock: a bot that hunts, eats, rests, dies and comes back (#163).
//!
//! The bots run on the test's own thread, the one that also steps the server. Nobody helps them: after the setup (GM
//! lines for a level, gear, a place) the brain alone decides. [`Bot::tick`] checks at every tick what always has to hold:
//! no swing at a monster that somebody else fights, no two bots after one monster, never standing still for long.
//!
//! Some tests show the brain a changed copy of a real view instead ([`shown`]): what it does at a certain HP, or in the
//! first tick after something happened.
//!
//! Not covered: a server on its own clock, many bots on several threads (#164), a full bag, another player's drop,
//! monsters that shoot, doors, other continents, running (from a boss, or from a fight that goes badly), a ground that a
//! real player makes too full, a way to a drop behind a fence.

#![allow(
    clippy::unwrap_used,
    clippy::print_stderr,
    clippy::panic,
    clippy::cast_precision_loss
)]

use crate::common;

use common::{start, start_with};
use flyff_common::defs::define::OT_MOVER;
use flyff_common::{AccountId, CharacterId, ObjId};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as ClientEnvelope;
use flyff_sim::types::OBJMSG_ATK1;
use ours_actor::Actor;
use ours_actor::systems::gm;
use ours_bots::body::{Body, Out, Parts, Stage};
use ours_bots::brain::{Habits, Hunter, Shared, StuckKind, rest};
use ours_bots::roster::{levels, names};
use ours_bots::types::{
    Action, Actions, BotIndex, Brain, Class, End, Ended, Gauge, GroundItem, Identity, Monster,
    Personality, Place, View,
};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::{Maps, NoRoute};
use ours_testkit::{TestServer, TestServerOptions};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

const DB_LIMIT: Duration = Duration::from_secs(30);
const SECOND: u32 = 15;
const MINUTE: u32 = 60 * SECOND;
/// No bot stands still longer than this without a reason (dead, recovering, fighting).
const IDLE: u32 = 12 * SECOND;

fn shared_with(server: &TestServer, maps: impl FnOnce(Maps) -> Maps) -> Arc<Shared> {
    let data = server.handle().data();
    let real = Maps::new(server.handle().derived().collision.clone(), &data);
    let grounds = Grounds::build(&data, &real, SpawnRates::default());
    Arc::new(Shared::new(data, maps(real), grounds))
}

fn shared(server: &TestServer) -> Arc<Shared> {
    shared_with(server, |m| m)
}

/// A bot: a body and a brain, and what the test watches.
struct Bot<'a> {
    server: &'a TestServer,
    shared: Arc<Shared>,
    who: Identity,
    character: (AccountId, CharacterId),
    body: Body,
    brain: Hunter,
    /// Ticks without a step, an action's end or HP gained.
    idle: u32,
    longest_idle: (u32, String),
    before: Option<(Place, i32)>,
    /// Walks after a monster that the body gave up: the bot stood still for 2 seconds.
    lost_follows: u32,
    /// What it asked for in the last tick.
    asked: Vec<Action>,
}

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

fn join(server: &TestServer, who: (AccountId, CharacterId)) -> Body {
    let parts = Parts::of(server, server.handle().derived().bounds.clone());
    let mut body = Body::join(parts, who.0, who.1);
    assert_eq!(settle(server, &mut body), Stage::InWorld);
    body
}

impl<'a> Bot<'a> {
    fn new(server: &'a TestServer, shared: &Arc<Shared>, index: u32, p: Personality) -> Self {
        let letter = |n: u32| char::from(b'a' + u8::try_from(n % 26).unwrap());
        let name = match index {
            0..26 => format!("Brain{}", letter(index)),
            _ => format!("Brain{}{}", letter(index / 26), letter(index)),
        };
        let mut a = Actor::spawn(server, &name).unwrap_or_else(|e| panic!("{e}"));
        a.leave().unwrap_or_else(|e| panic!("{e}"));
        let who = Identity {
            index: BotIndex(index),
            name,
            sex: 0,
            personality: p,
            class: Class::Blade,
        };
        let character = (a.account, a.character);
        Self {
            server,
            shared: Arc::clone(shared),
            brain: Hunter::new(Arc::clone(shared), &who, character.1),
            who,
            character,
            body: join(server, character),
            idle: 0,
            longest_idle: (0, String::new()),
            before: None,
            lost_follows: 0,
            asked: Vec::new(),
        }
    }

    fn view(&self) -> &View {
        self.body.view().expect("not in the world")
    }

    /// Runs a GM line for the bot; the brain is not asked meanwhile.
    fn line(&mut self, line: &str) {
        assert!(self.body.run_line(line), "{line}: not taken");
        for _ in 0..10 {
            self.server.step(1).unwrap();
            assert_eq!(self.body.step(), Stage::InWorld);
            if let Some(e) = self.body.take_line_ends().pop() {
                e.answer.unwrap_or_else(|why| panic!("{line}: {why}"));
                self.server.step(3).unwrap();
                self.body.step();
                self.body.act(&Actions::none());
                return;
            }
        }
        panic!("{line}: no answer");
    }

    /// A Vagrant of `level` in the gear the roster gives such a bot.
    fn raise(&mut self, level: u32) {
        self.line(&format!("/lv vagrant {level}"));
        let data = self.server.handle().data();
        for id in levels::gear(&data, level, 0) {
            self.line(&format!("/ci {id} 1"));
            let new = self.view().me.bag.iter().find(|b| b.item == id && !b.worn);
            let wear = Action::UseItem {
                storage_id: new.expect("the gear").storage_id,
            };
            self.body.act(&Actions::one(wear));
            for _ in 0..20 {
                self.server.step(1).unwrap();
                self.body.step();
                self.body.act(&Actions::none());
            }
            let worn = self.view().me.bag.iter().any(|b| b.item == id && b.worn);
            assert!(worn, "item {id} is not on");
        }
    }

    /// One tick of the bot, after one of the server.
    fn think(&mut self) {
        assert_eq!(self.body.step(), Stage::InWorld);
        let view = self.body.view().unwrap();
        let actions = self.brain.step(view);
        self.asked = actions.as_slice().to_vec();
        // politeness: a first hit only at what nobody else fights. One who lies dead or is far away by now does not
        for a in &self.asked {
            if let Action::Attack { target } | Action::CastSkill { target, .. } = a
                && *target != view.me.id
                && !self
                    .brain
                    .target()
                    .is_some_and(|t| t.id == *target && t.hit)
            {
                let m = view.monsters.iter().find(|m| m.id == *target).unwrap();
                let other = view.players.iter().find(|p| Some(p.id) == m.fighting);
                let there = other.is_some_and(|p| {
                    !p.dead && p.place.distance(m.place).is_some_and(|d| d < 25.0)
                });
                assert!(
                    !there,
                    "{} hits another's monster: {m:?}, {other:?}",
                    self.who.name
                );
            }
        }
        let lost = |e: &&Ended| matches!(e.action, Action::Follow { .. }) && e.end == End::TimedOut;
        self.lost_follows += u32::try_from(view.ended.iter().filter(lost).count()).unwrap();
        // standing about
        let now = (view.me.place, view.me.hp.now);
        let moved = self
            .before
            .is_none_or(|(p, hp)| p.distance(now.0).is_none_or(|d| d > 0.05) || now.1 > hp);
        let busy = view.me.dead || self.brain.doing() == "rest" || !view.ended.is_empty();
        self.idle = if moved || busy { 0 } else { self.idle + 1 };
        if self.idle > self.longest_idle.0 {
            self.longest_idle = (
                self.idle,
                format!(
                    "({:.1}, {:.1}), {}, {:?}, asked {:?}, pending {:?}",
                    now.0.x,
                    now.0.z,
                    self.brain.doing(),
                    self.brain.target(),
                    self.asked,
                    view.pending
                ),
            );
        }
        assert!(
            self.idle <= IDLE,
            "{} stands still at {:?}, {}: {:?}, target {:?}, pending {:?}",
            self.who.name,
            now.0,
            self.brain.doing(),
            self.brain.tally(),
            self.brain.target(),
            view.pending
        );
        self.before = Some(now);
        self.body.act(&actions);
    }

    fn tick(&mut self) {
        self.server.step(1).unwrap();
        self.think();
    }

    /// Ticks until `done`; `None` after `max` ticks. Else how many it took.
    fn until(&mut self, max: u32, mut done: impl FnMut(&Self) -> bool) -> Option<u32> {
        (0..max).find(|_| {
            self.tick();
            done(self)
        })
    }

    /// Leaves the world and comes back with a new one, as the host will do it.
    fn relog(&mut self) {
        // not in the middle of a swing, as the host does it: the server would save it
        let mut since = 0;
        let wait = self.until(MINUTE, |b| {
            let swing = |a: &Action| matches!(a, Action::Attack { .. } | Action::CastSkill { .. });
            let v = b.view();
            let swings = b.asked.iter().chain(&v.pending).any(swing)
                || v.ended.iter().any(|e| swing(&e.action));
            since = if swings { 0 } else { since + 1 };
            since > 2 * SECOND
        });
        assert!(wait.is_some(), "never a moment to leave");
        self.body.leave();
        assert_eq!(settle(self.server, &mut self.body), Stage::Out(Out::Left));
        self.body = join(self.server, self.character);
        self.brain = Hunter::new(Arc::clone(&self.shared), &self.who, self.character.1);
        self.before = None;
        self.idle = 0;
    }

    fn ground_name(&self) -> String {
        let g = self.brain.ground().and_then(|i| self.shared.grounds.get(i));
        g.map_or("no ground".to_owned(), |g| {
            format!("{} ({})", g.name, g.level)
        })
    }

    fn report(&self, what: &str) {
        let (me, t) = (&self.view().me, self.brain.tally());
        eprintln!(
            "{what}: level {} exp {}, {} penya, on {}, {} follows lost; still at most {} ticks at {}\n  kills {} deaths {} meals {} rests {} looted {} left {} points {} grounds {} others' {} fled {}, stuck {:?}",
            me.level,
            me.exp,
            me.gold,
            self.ground_name(),
            self.lost_follows,
            self.longest_idle.0,
            self.longest_idle.1,
            t.kills,
            t.deaths,
            t.meals,
            t.rests,
            t.looted,
            t.loot_left,
            t.points,
            t.grounds,
            t.left_to_others,
            t.fled,
            t.stuck
        );
        for s in &t.stuck_log {
            eprintln!(
                "  {:?} at tick {}: ({:.1}, {:.1}) to ({:.1}, {:.1}) {:?}",
                s.kind, s.tick, s.at.x, s.at.z, s.goal.x, s.goal.z, s.why
            );
        }
    }

    fn stuck(&self, kind: StuckKind) -> u32 {
        self.brain.tally().stuck.get(&kind).copied().unwrap_or(0)
    }
}

fn spot(x: f32, z: f32) -> Place {
    Place {
        world: flyff_common::WorldId(1),
        x,
        z,
    }
}

/// Ten minutes of one bot of each kind, each on a server of its own.
fn ten_minutes(p: Personality, level: u32) {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let mut bot = Bot::new(&server, &shared, 0, p);
    if level > 1 {
        bot.raise(level);
    }
    let before = bot.view().me.clone();
    let t = Instant::now();
    let mut slowest = Duration::ZERO;
    for _ in 0..10 * MINUTE {
        server.step(1).unwrap();
        let t = Instant::now();
        bot.think();
        slowest = slowest.max(t.elapsed());
    }
    bot.report(&format!("{p:?} of level {level}, 10 minutes"));
    eprintln!(
        "  {:?} for all of it, slowest thought {slowest:?}",
        t.elapsed()
    );
    let (me, tally) = (&bot.view().me, bot.brain.tally());
    assert!(
        (me.level, me.exp) > (before.level, before.exp),
        "no EXP: {} {}",
        me.level,
        me.exp
    );
    assert!(tally.kills >= 15, "{} kills", tally.kills);
    assert!(tally.looted >= 5 && me.gold > before.gold, "no loot");
    assert!(tally.points > 0 || me.level == before.level, "no points");
    assert!(
        bot.lost_follows <= 1,
        "it stood beside its monster {} times",
        bot.lost_follows
    );
    let stuck: u32 = tally.stuck.values().sum();
    assert!(stuck * 4 <= tally.kills, "stuck {stuck} times");
}

#[test]
fn a_casual_hunts_for_ten_minutes() {
    ten_minutes(Personality::Casual, 1);
}

#[test]
fn a_noob_hunts_for_ten_minutes() {
    ten_minutes(Personality::Noob, 5);
}

#[test]
fn a_pro_hunts_for_ten_minutes() {
    ten_minutes(Personality::Pro, 10);
}

/// On a busy PC the thread of a bot is late, and the bot misses ticks: it is slower then, but it does not stop.
#[test]
fn a_bot_that_misses_ticks_hunts_all_the_same() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let mut bot = Bot::new(&server, &shared, 0, Personality::Casual);
    for missed in [1, 4] {
        let kills = bot.brain.tally().kills;
        let hunts = (0..5 * MINUTE / missed).any(|_| {
            server.step(missed).unwrap();
            bot.tick();
            bot.brain.tally().kills >= kills + 3
        });
        bot.report(&format!("{missed} ticks missed each time"));
        assert!(hunts, "it does not hunt");
    }
}

/// The view of a bot that stands in the field, for [`shown`].
fn field<'a>(server: &'a TestServer, shared: &Arc<Shared>, p: Personality) -> Bot<'a> {
    let mut bot = Bot::new(server, shared, 0, p);
    let g = shared.grounds.list().iter().find(|g| g.level == 1);
    let at = g.expect("a ground").entry;
    bot.line(&format!("/teleport 1 {} {}", at.x, at.z));
    bot
}

/// What a new brain asks for in `ticks` ticks when it is shown `view`: the action and the tick, counted from 0.
fn shown(bot: &Bot<'_>, brain: &mut Hunter, ticks: u64, view: &View) -> Vec<(u64, Action)> {
    let mut all = Vec::new();
    for t in 0..ticks {
        let mut v = view.clone();
        v.tick += t;
        all.extend(brain.step(&v).as_slice().iter().map(|a| (t, *a)));
    }
    assert!(!bot.view().me.dead);
    all
}

/// A kind of monster of level 1.
fn level_1(shared: &Shared) -> u32 {
    let g = shared.grounds.list().iter().find(|g| g.level == 1);
    g.expect("a ground").monster
}

/// A monster beside the bot.
fn beside(view: &View, id: u32, kind: u32, fighting: Option<ObjId>) -> Monster {
    let p = view.me.place;
    Monster {
        id: ObjId(id),
        kind,
        level: 1,
        place: Place { x: p.x + 1.0, ..p },
        aggressive: false,
        fighting,
    }
}

#[test]
fn it_eats_when_it_is_hurt() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let mut bot = field(&server, &shared, Personality::Casual);
    bot.line("/ci II_CHR_FOO_COO_REMANTIS 8");
    let habits = Habits::of(Personality::Casual);
    let data = server.handle().data();
    let mut view = bot.view().clone();
    // only what the test puts there: the food just given (a new Vagrant may have some of its own)
    let count = view
        .me
        .bag
        .iter()
        .max_by_key(|b| b.storage_id)
        .unwrap()
        .count;
    assert_eq!(count, 8);
    view.me.bag.retain(|b| b.count == 8 && !b.worn);
    let food = view.me.bag[0];
    assert!(rest::heals(data.item(food.item).unwrap()) > 0, "no food");
    let eat = Action::UseItem {
        storage_id: food.storage_id,
    };
    let kind = level_1(&shared);
    view.monsters = vec![beside(&view, 1, kind, Some(view.me.id))];
    view.items.clear();
    let brain = || Hunter::new(Arc::clone(&shared), &bot.who, bot.character.1);
    let at = |share: f32, count: u32, fight: bool| {
        let mut v = view.clone();
        v.me.hp = Gauge {
            now: (share * 1000.0) as i32,
            max: 1000,
        };
        v.me.bag[0].count = count;
        if !fight {
            v.monsters.clear();
        }
        let all = shown(&bot, &mut brain(), 10, &v);
        all.iter().filter(|(_, a)| *a == eat).count()
    };
    // in a fight: below its share, with whatever it has
    assert_eq!(at(habits.eat_below - 0.01, 1, true), 1, "it does not eat");
    assert_eq!(at(habits.eat_below + 0.01, 1, true), 0, "it eats too early");
    // out of one: only from plenty
    assert_eq!(at(habits.rest_below - 0.01, 11, false), 1, "11 are plenty");
    assert_eq!(at(habits.rest_below - 0.01, 10, false), 0, "10 are not");
    assert_eq!(at(habits.rest_below + 0.01, 11, false), 0, "not hurt");

    // and for real: a strong attacker, food, and a bot that is alive afterwards
    bot.raise(8);
    bot.line("/ci II_CHR_FOO_COO_REMANTIS 30");
    let mut lowest = 1.0_f32;
    let ate = bot.until(10 * MINUTE, |b| {
        let hp = b.view().me.hp;
        lowest = lowest.min(hp.now as f32 / hp.max as f32);
        b.brain.tally().meals >= 1
    });
    bot.report("with food");
    assert!(ate.is_some(), "never ate, lowest HP {lowest:.2}");
}

/// Without food it stands still until the HP is back. (Standing, not sitting: the server gives HP every 3 s.)
#[test]
fn it_rests_when_it_has_nothing_to_eat() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let mut bot = Bot::new(&server, &shared, 0, Personality::Casual);
    let habits = Habits::of(Personality::Casual);
    bot.raise(10);
    let share = |b: &Bot<'_>| b.view().me.hp.now as f32 / b.view().me.hp.max as f32;
    // the revival at the lodestar gives back a part of the HP only
    bot.line("/kill Braina");
    assert!(bot.until(MINUTE, |b| b.view().me.dead).is_some());
    assert!(bot.until(MINUTE, |b| !b.view().me.dead).is_some());
    let low = share(&bot);
    eprintln!("{low:.2} of its HP after the revival");
    assert!(low < habits.rest_below, "not hurt: {low}");
    let began = bot.until(10 * SECOND, |b| b.brain.doing() == "rest");
    assert!(began.is_some(), "it does not rest");
    let (from, tick) = (bot.view().me.hp.now, bot.view().tick);
    let at = bot.view().me.place;
    let up = bot.until(2 * MINUTE, |b| b.brain.doing() != "rest");
    let up = up.expect("it rests for ever");
    let (hp, meals) = (bot.view().me.hp, bot.brain.tally().meals);
    eprintln!(
        "{from} to {} of {} HP in {up} ticks, {meals} meals",
        hp.now, hp.max
    );
    let secs = (bot.view().tick - tick) as i32 / 15;
    assert!(hp.now > from, "no HP came back");
    assert!(
        share(&bot) >= habits.rest_until || secs >= 89,
        "up too early"
    );
    assert!(at.distance(bot.view().me.place).unwrap() < 1.0, "it walked");
}

#[test]
fn it_dies_and_returns_to_hunting() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let mut bot = Bot::new(&server, &shared, 0, Personality::Casual);
    assert!(
        bot.until(5 * MINUTE, |b| b.brain.tally().kills >= 2)
            .is_some()
    );
    let (ground, died_at) = (bot.brain.ground(), bot.view().me.place);
    bot.line("/kill Braina");
    assert!(bot.until(SECOND, |b| b.view().me.dead).is_some());
    let lay = bot
        .until(MINUTE, |b| !b.view().me.dead)
        .expect("dead for good");
    eprintln!("it lay there for {lay} ticks");
    assert!((5 * SECOND..=16 * SECOND).contains(&lay), "{lay} ticks");
    let far = bot.view().me.place.distance(died_at).unwrap();
    assert!(far > 20.0, "revived where it died");
    let tally = bot.brain.tally().clone();
    assert_eq!(tally.deaths, 1);
    let back = bot.until(6 * MINUTE, |b| b.brain.tally().kills >= tally.kills + 2);
    bot.report("after its death");
    assert!(back.is_some(), "it does not hunt again");
    assert_eq!(bot.brain.ground(), ground, "one death is no reason to move");
}

/// The maps know nothing: the bot walks straight on, against the houses of the town. It has to get round them, or take
/// another ground.
#[test]
fn a_blocked_path_does_not_stop_it() {
    let Some(server) = start() else { return };
    let shared = shared_with(&server, |_| Maps::default());
    let mut bot = Bot::new(&server, &shared, 0, Personality::Casual);
    // behind the wall that the tests of the routes use too
    bot.line("/teleport 1 6968 3328");
    let begin = bot.view().me.place;
    let hunts = bot.until(10 * MINUTE, |b| b.brain.tally().kills >= 3);
    bot.report("without maps");
    assert!(hunts.is_some(), "it never got away from {begin:?}");
    assert!(bot.stuck(StuckKind::Walk) > 0, "nothing was in its way");
}

/// With the maps: from the town to a far ground, past houses and hills, and nothing stops it. (Straight on, a bot of this
/// level gets stuck a dozen times.)
#[test]
fn it_walks_round_what_the_maps_know() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let mut bot = Bot::new(&server, &shared, 0, Personality::Casual);
    bot.raise(9);
    let from = bot.view().me.clone();
    let hunts = bot.until(5 * MINUTE, |b| b.brain.tally().kills >= 1);
    bot.report("with maps");
    assert!(hunts.is_some());
    let ground = shared.grounds.get(bot.brain.ground().unwrap()).unwrap();
    let legs = shared.maps.route(from.place, from.y, ground.entry).unwrap();
    assert!(legs.len() > 1, "nothing is in the way: {legs:?}");
    assert!(from.place.distance(ground.entry).unwrap() > 200.0);
    assert_eq!(bot.stuck(StuckKind::Walk) + bot.stuck(StuckKind::NoWay), 0);
}

#[test]
fn it_leaves_a_monster_that_a_player_takes() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let mut bot = Bot::new(&server, &shared, 0, Personality::Noob);
    let mut player = Actor::spawn(&server, "Thief").unwrap();
    gm::line(&mut player, "/ud").unwrap();
    // on its way to a monster that it has not hit yet
    let going = |b: &Bot<'_>| {
        let t = b.brain.target().filter(|t| !t.hit)?;
        let v = b.view();
        let m = v.monsters.iter().find(|m| m.id == t.id)?;
        (m.place.distance(v.me.place)? > 12.0).then_some(*m)
    };
    assert!(bot.until(5 * MINUTE, |b| going(b).is_some()).is_some());
    let m = going(&bot).unwrap();
    let line = format!("/teleport 1 {} {}", m.place.x, m.place.z);
    let mut taken = false;
    gm::line(&mut player, &line).unwrap();
    player_hits(&mut player, m.id);
    for _ in 0..3 * SECOND {
        bot.tick();
        let t = bot.brain.target();
        taken |= t.is_none_or(|t| t.id != m.id);
        assert!(
            !bot.asked.contains(&Action::Attack { target: m.id }),
            "it hits the player's monster"
        );
        if taken {
            break;
        }
    }
    bot.report("beside a player");
    assert!(taken, "it still goes for it");
    assert_eq!(bot.brain.tally().left_to_others, 1);
    // and it finds another one
    let kills = bot.brain.tally().kills;
    let on = bot.until(3 * MINUTE, |b| b.brain.tally().kills > kills);
    assert!(on.is_some(), "it does not hunt on");
}

/// One swing of the player at `id`.
fn player_hits(player: &mut Actor<'_>, id: ObjId) {
    let swing = pb::MeleeAttackReq {
        atk_msg: OBJMSG_ATK1,
        target: id.0,
        param2: 0,
        param3: 0,
    };
    player.send(ClientEnvelope::MeleeAttackReq(swing)).unwrap();
}

#[test]
fn bots_on_one_ground_share_it() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let kinds = [
        Personality::Casual,
        Personality::Noob,
        Personality::Casual,
        Personality::Casual,
        Personality::Noob,
        Personality::Pro,
    ];
    let mut bots: Vec<Bot<'_>> = (0..)
        .zip(kinds)
        .map(|(i, p)| Bot::new(&server, &shared, i, p))
        .collect();
    let mut together = 0;
    for _ in 0..4 * MINUTE {
        server.step(1).unwrap();
        for b in &mut bots {
            b.think();
        }
        let mut targets: Vec<ObjId> = bots
            .iter()
            .filter_map(|b| b.brain.target())
            .map(|t| t.id)
            .collect();
        let n = targets.len();
        together += u32::from(n > 1);
        targets.sort_unstable();
        targets.dedup();
        assert_eq!(targets.len(), n, "two bots after one monster");
    }
    for b in &bots {
        b.report("one of six");
        assert!(b.brain.tally().kills >= 3, "{} hunts nothing", b.who.name);
    }
    assert!(together > MINUTE, "never two at once");
    // the room of each ground is kept
    for (i, g) in shared.grounds.list().iter().enumerate() {
        let here = bots.iter().filter(|b| b.brain.ground() == Some(i)).count();
        assert!(here <= g.room as usize, "{here} bots on {}", g.name);
    }
}

/// Level 14 is the end, also after a relog. The rate makes a level short.
#[test]
fn the_level_limit_holds_across_a_relog() {
    let keys = [
        ("features.exp_stop", toml::Value::from(true)),
        ("rates.monster_exp", toml::Value::from(8.0)),
    ];
    let Some(server) = start_with(&keys) else {
        return;
    };
    let shared = shared(&server);
    let mut bot = Bot::new(&server, &shared, 0, Personality::Casual);
    bot.raise(levels::TOP_LEVEL);
    bot.line("/ud");
    assert!(!bot.view().me.exp_stopped);
    let stopped = bot.until(15 * MINUTE, |b| {
        let me = &b.view().me;
        assert_eq!(me.level, levels::TOP_LEVEL);
        me.exp_stopped
    });
    bot.report("at the limit");
    assert!(stopped.is_some(), "never stopped");
    let exp = bot.view().me.exp;
    let need = server.handle().data().exp.character[15].exp1;
    assert!(exp * 2 > need, "stopped at {exp} of {need}");
    let more = |bot: &mut Bot<'_>, what: &str| {
        let kills = bot.brain.tally().kills;
        let hunts = bot.until(5 * MINUTE, |b| {
            assert!(b.view().me.exp_stopped, "{what}: on again");
            b.brain.tally().kills >= kills + 3
        });
        bot.report(what);
        assert!(hunts.is_some(), "{what}: it does not hunt on");
        assert_eq!(
            (bot.view().me.level, bot.view().me.exp),
            (14, exp),
            "{what}"
        );
    };
    more(&mut bot, "after the stop");
    bot.relog();
    assert!(bot.view().me.exp_stopped, "the server forgot it");
    more(&mut bot, "after the relog");
    // switched off by hand: a new brain sees that and stops it again
    bot.line("/ExpUpStop");
    assert!(!bot.view().me.exp_stopped);
    bot.relog();
    assert!(bot.until(5 * SECOND, |b| b.view().me.exp_stopped).is_some());
    assert_eq!(bot.view().me.exp, exp);
}

/// Nobody acts in the very tick something happens, and a pro is quicker than a noob.
#[test]
fn it_takes_a_moment_to_react() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let bot = field(&server, &shared, Personality::Noob);
    let kind = level_1(&shared);
    let mut view = bot.view().clone();
    view.monsters = vec![beside(&view, 1, kind, Some(view.me.id))];
    view.items.clear();
    let mut mean = Vec::new();
    for p in [Personality::Noob, Personality::Casual, Personality::Pro] {
        let (low, high) = Habits::of(p).react;
        let mut waits = Vec::new();
        for i in 0..40 {
            let who = Identity {
                index: BotIndex(100 + i),
                personality: p,
                ..bot.who.clone()
            };
            let mut brain = Hunter::new(Arc::clone(&shared), &who, bot.character.1);
            let first = shown(&bot, &mut brain, 60, &view)
                .into_iter()
                .find(|(_, a)| matches!(a, Action::Follow { .. } | Action::Attack { .. }));
            let (t, _) = first.expect("it does not fight back");
            assert!((low..=high + 1).contains(&t), "{p:?} after {t} ticks");
            waits.push(t);
        }
        assert!(
            waits.iter().any(|w| *w != waits[0]),
            "{p:?}: always the same"
        );
        mean.push(waits.iter().sum::<u64>());
    }
    assert!(mean[0] > mean[1] && mean[1] > mean[2], "{mean:?}");
}

/// The ticks from the kill of one monster to going for the next one in sight, with what the first one dropped in between
/// (`drop`), and the tick in which that was asked for.
fn after_a_kill(bot: &Bot<'_>, i: u32, p: Personality, drop: bool) -> (u64, Option<u64>) {
    let kind = level_1(&bot.shared);
    let who = Identity {
        index: BotIndex(200 + i),
        personality: p,
        ..bot.who.clone()
    };
    let mut brain = Hunter::new(Arc::clone(&bot.shared), &who, bot.character.1);
    let mut view = bot.view().clone();
    // (each bot has monsters of its own: a claim outlives nothing here, but the ids say which is which)
    let (first, second) = (1000 + 2 * i, 1001 + 2 * i);
    let attacker = beside(&view, first, kind, Some(view.me.id));
    view.items.clear();
    view.monsters = vec![attacker, beside(&view, second, kind, None)];
    let follow = shown(bot, &mut brain, 60, &view);
    let Some((_, walk @ Action::Follow { target, .. })) = follow.first().copied() else {
        panic!("it does not fight back: {follow:?}");
    };
    assert_eq!(target, attacker.id);
    let ended = |action| {
        vec![Ended {
            action,
            end: End::Done,
        }]
    };
    view.tick += 60;
    view.ended = ended(walk);
    let swing = Action::Attack { target };
    assert_eq!(shown(bot, &mut brain, 1, &view), [(0, swing)]);
    // it lands and kills
    view.tick += 1;
    view.monsters.remove(0);
    let item = GroundItem {
        id: ObjId(9000 + i),
        item: 2800,
        place: attacker.place,
    };
    if drop {
        view.items = vec![item];
    }
    view.ended = ended(swing);
    let mut looted = None;
    for t in 0..200 {
        let asked = shown(bot, &mut brain, 1, &view);
        view.ended.clear();
        view.tick += 1;
        match asked.first() {
            Some((_, a @ Action::PickUp { .. })) => {
                assert!(looted.is_none(), "twice");
                looted = Some(t);
                view.items.clear();
                view.ended = ended(*a);
            }
            Some((_, Action::Follow { target, .. })) => {
                assert_eq!(*target, ObjId(second));
                return (t, looted);
            }
            Some(other) => panic!("{other:?}"),
            None => {}
        }
    }
    panic!("{p:?}: it does not go on");
}

/// A hunt flows: one short pause after a kill, a different one each time, and the drop is not left for it.
#[test]
fn it_goes_on_soon_after_a_kill() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let bot = field(&server, &shared, Personality::Noob);
    for (n, p) in (0..).zip([Personality::Noob, Personality::Casual, Personality::Pro]) {
        let (low, high) = Habits::of(p).next;
        let plain: Vec<u64> = (0..40)
            .map(|i| after_a_kill(&bot, n * 100 + i, p, false))
            .map(|(t, loot)| {
                assert_eq!(loot, None);
                t
            })
            .collect();
        let mean = plain.iter().sum::<u64>() as f32 / 40.0;
        eprintln!("{p:?}: {mean:.1} ticks from a kill to the next monster: {plain:?}");
        // it chooses in one tick and goes in the next
        assert!(
            plain.iter().all(|t| (low..=high + 2).contains(t)),
            "{p:?}: {plain:?}"
        );
        let different: HashSet<_> = plain.iter().collect();
        assert!(different.len() > 3, "{p:?}: all alike: {plain:?}");
        // it bends down as fast as it reacts, and is up again 2 to 6 ticks later (and then the same two ticks)
        let slowest = Habits::of(p).react.1.max(high) + 1 + 6 + 3;
        for i in 40..80 {
            let (t, loot) = after_a_kill(&bot, n * 100 + i, p, true);
            let loot = loot.unwrap_or_else(|| panic!("{p:?} leaves the drop"));
            assert!(
                t >= loot + 4 && t <= slowest,
                "{p:?}: loot {loot}, next {t}"
            );
        }
    }
}

/// Where a player who followed a monster was moved 7.7 km (found in the load baseline, #159): a portal to world 204 at
/// (8625..8643, 2144..2166), which lands at (1037, 540). A body alone still walks into it; the brain does not.
#[test]
fn a_monster_at_a_portal_does_not_take_it_away() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let regions = &data.worlds.folders["wdmadrigal"].regions;
    let portal = regions
        .iter()
        .find(|r| r.tele_world != 0 && r.rect[0].min(r.rect[2]) == 8625);
    let portal = portal.expect("the portal");
    assert_eq!(portal.tele_world, 204);
    let shared = shared(&server);
    let mut bot = Bot::new(&server, &shared, 0, Personality::Pro);
    bot.line("/lv mercenary 33");
    bot.line("/ud");
    bot.line("/onekill");
    let kind = data.worlds.folders["wdmadrigal"]
        .respawns
        .iter()
        .find(|r| r.obj_type == OT_MOVER && r.index == 92)
        .map(|r| r.index);
    assert_eq!(kind, Some(92), "the monsters that live around it");
    bot.line("/teleport 1 8603 2144");
    // by itself the body goes wherever it is told
    let into = Action::Walk {
        x: 8634.0,
        z: 2155.0,
    };
    bot.body.act(&Actions::one(into));
    for _ in 0..20 * SECOND {
        server.step(1).unwrap();
        assert_eq!(bot.body.step(), Stage::InWorld);
        bot.body.act(&Actions::none());
        if bot.view().me.place.world.0 != 1 {
            break;
        }
    }
    let p = bot.view().me.place;
    eprintln!("walked into it: {p:?}");
    assert_eq!(p.world.0, 204, "no portal");
    assert!((p.x - 1037.0).hypot(p.z - 540.0) < 5.0);

    // back, with a monster in the portal: the brain wants it, and must not get it
    bot.line("/teleport 1 8603 2144");
    let in_it = Place {
        x: 8634.0,
        z: 2155.0,
        ..bot.view().me.place
    };
    let mut view = bot.view().clone();
    view.me.place.x = 8612.0;
    view.me.place.z = 2149.0;
    view.monsters = vec![Monster {
        level: 33,
        place: in_it,
        ..beside(&view, 1, 92, Some(view.me.id))
    }];
    for close in [false, true] {
        let mut v = view.clone();
        if close {
            // it attacks from the edge
            v.monsters[0].place.x = 8627.0;
        }
        v.me.place.x = if close { 8618.0 } else { 8620.0 };
        let mut brain = Hunter::new(Arc::clone(&shared), &bot.who, bot.character.1);
        let all = shown(&bot, &mut brain, 600, &v);
        let after = |a: &Action| matches!(a, Action::Follow { .. } | Action::Attack { .. });
        assert!(!all.iter().any(|(_, a)| after(a)), "it follows it in");
        let leads_in = |a: &Action| matches!(*a, Action::Walk { x, z } if (8624.0..8644.0).contains(&x) && (2143.0..2167.0).contains(&z));
        assert!(!all.iter().any(|(_, a)| leads_in(a)), "it walks in");
        let tally = brain.tally();
        assert!(
            tally.stuck.contains_key(&StuckKind::Fight),
            "never tried: {tally:?}"
        );
    }

    // and for real, five minutes among the monsters around it, with some more every minute
    for tick in 0..5 * MINUTE {
        if tick % MINUTE == 0 {
            bot.line("/teleport 1 8612 2150");
            bot.line("/cn MI_ROCKMUSCLE1 3 0");
        }
        bot.tick();
        let v = bot.view();
        assert_eq!(v.me.place.world.0, 1, "through the portal");
        if v.me.place.distance(spot(8603.0, 2144.0)).unwrap() > 40.0 {
            bot.line("/teleport 1 8603 2144");
        }
    }
    bot.report("at the portal");
    assert!(bot.brain.tally().kills > 0, "nothing to follow");
}

/// The end of an action the brain asked for is not needed for it to go on: a body that answers nothing.
#[test]
fn it_never_waits_for_ever() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let bot = field(&server, &shared, Personality::Casual);
    let kind = level_1(&shared);
    let mut view = bot.view().clone();
    view.items.clear();
    view.monsters = vec![beside(&view, 1, kind, None)];
    let mut brain = Hunter::new(Arc::clone(&shared), &bot.who, bot.character.1);
    let all = shown(&bot, &mut brain, 60 * 15, &view);
    let last_at_it = all
        .iter()
        .filter(|(_, a)| matches!(a, Action::Follow { .. } | Action::Attack { .. }))
        .map(|(t, _)| *t)
        .max()
        .expect("it never tried");
    assert!(last_at_it < 20 * 15, "still at it after {last_at_it} ticks");
    assert_eq!(brain.tally().stuck.get(&StuckKind::Fight), Some(&1));
    assert!(
        all.iter()
            .any(|(t, a)| *t > last_at_it && matches!(a, Action::Walk { .. }))
    );
}

/// Spots that a walker comes into, but that the map takes for closed off: there every goal is without a way. (Found by the
/// review in a run of 40 minutes; about one place in 800 on the low grounds.)
#[test]
fn it_gets_out_of_a_closed_pocket() {
    // no monsters: one beside the pocket would lead the bot out
    let Some(server) = start_with(&[("events.respawn", toml::Value::from(0))]) else {
        return;
    };
    let shared = shared(&server);
    let inside = Action::Walk {
        x: 7030.54,
        z: 3726.70,
    };
    // the brain saw it walk in, or knows nothing of how it came there
    for (i, knows) in [(0, true), (1, false)] {
        let mut bot = Bot::new(&server, &shared, i, Personality::Casual);
        bot.raise(6);
        bot.line("/ud");
        bot.line("/teleport 1 7025 3729");
        bot.body.act(&Actions::one(inside));
        for _ in 0..6 * SECOND {
            server.step(1).unwrap();
            bot.body.step();
            let view = bot.body.view().unwrap();
            if knows {
                let _ = bot.brain.step(view);
            }
            bot.body.act(&Actions::none());
        }
        let (at, y) = (bot.view().me.place, bot.view().me.y);
        assert!(at.distance(spot(7030.54, 3726.70)).unwrap() < 1.0, "{at:?}");
        let closed = shared.grounds.list().iter().filter(|g| g.level <= 14);
        for g in closed.take(3) {
            let way = shared.maps.route(at, y, g.entry);
            assert_eq!(way, Err(NoRoute::Closed), "no pocket any more");
        }
        // Out is where the map knows a way again. How far it goes then is another matter: it may find its prey right there
        let ground = shared.grounds.list()[0].entry;
        let out = bot.until(MINUTE, |b| {
            let me = &b.view().me;
            me.place.distance(at).unwrap() > 5.0
                && shared.maps.route(me.place, me.y, ground) != Err(NoRoute::Closed)
        });
        bot.report(if knows { "saw the way in" } else { "put there" });
        assert!(out.is_some(), "it never got out");
        // one of the first directions leads out, not a drift of many small steps
        let walks = bot.stuck(StuckKind::Pocket);
        assert!((1..=8).contains(&walks), "{walks} walks out of it counted");
        bot.body.leave();
        settle(&server, &mut bot.body);
    }
}

/// A fight that something else ended (here: rest) is over: the next one with the same monster has its own time.
#[test]
fn a_second_fight_with_a_monster_is_a_new_one() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let bot = field(&server, &shared, Personality::Casual);
    let mut view = bot.view().clone();
    view.items.clear();
    view.me.bag.clear();
    view.monsters = vec![beside(&view, 1, level_1(&shared), None)];
    let mut brain = Hunter::new(Arc::clone(&shared), &bot.who, bot.character.1);
    let goes = |all: &[(u64, Action)]| all.iter().any(|(_, a)| matches!(a, Action::Follow { .. }));
    // half of the time it takes to give up, then it is hurt and rests longer than all of it
    assert!(goes(&shown(&bot, &mut brain, 75, &view)));
    view.tick += 75;
    let mut hurt = view.clone();
    hurt.me.hp.now = hurt.me.hp.max / 5;
    shown(&bot, &mut brain, 300, &hurt);
    assert_eq!(brain.doing(), "rest");
    assert!(brain.target().is_none());
    // the same monster again
    view.tick += 300;
    assert!(goes(&shown(&bot, &mut brain, 100, &view)), "left alone");
    assert_eq!(brain.tally().stuck.get(&StuckKind::Fight), None);
}

/// A monster that the bot gave up on and that hits it all the same: it eats from its last food, and fights back.
#[test]
fn a_monster_it_left_is_fought_when_it_hits() {
    let Some(server) = start() else { return };
    let shared = shared(&server);
    let mut bot = field(&server, &shared, Personality::Casual);
    bot.line("/ci II_CHR_FOO_COO_REMANTIS 8");
    let mut view = bot.view().clone();
    view.items.clear();
    view.me.bag.retain(|b| b.count == 8 && !b.worn);
    view.me.bag[0].count = 1;
    let eat = Action::UseItem {
        storage_id: view.me.bag[0].storage_id,
    };
    view.me.hp = Gauge {
        now: 1000,
        max: 1000,
    };
    view.monsters = vec![beside(&view, 1, level_1(&shared), None)];
    let mut brain = Hunter::new(Arc::clone(&shared), &bot.who, bot.character.1);
    // no answer from the body: it gives the monster up
    shown(&bot, &mut brain, 200, &view);
    assert_eq!(brain.tally().stuck.get(&StuckKind::Fight), Some(&1));
    view.tick += 200;
    view.monsters[0].fighting = Some(view.me.id);
    // near by, but it does nothing: still left alone
    let idle = shown(&bot, &mut brain, 30, &view);
    let fights =
        |all: &[(u64, Action)]| all.iter().any(|(_, a)| matches!(a, Action::Follow { .. }));
    assert!(!fights(&idle), "it was left alone");
    view.tick += 30;
    // it hits, once from beside it, once from further away than it goes for one it left
    view.me.hp.now = 300;
    let mut far = view.clone();
    far.monsters[0].place.x += 9.0;
    let all = shown(&bot, &mut brain, 30, &far);
    assert!(all.iter().any(|(_, a)| *a == eat), "it saves its food");
    assert!(!fights(&all));
    view.tick += 30;
    view.me.hp.now = 250;
    assert!(
        fights(&shown(&bot, &mut brain, 40, &view)),
        "it lets itself be hit"
    );
}

/// [`start`] with another seed for the server's random numbers, and with the EXP stop.
fn start_seeded(seed: u64) -> Option<TestServer> {
    let resource = ours_testkit::needs_resource_vs19()?;
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let options = TestServerOptions {
        resource: Some(resource),
        seed,
        ..Default::default()
    };
    let options = options
        .with("paths.npc_scripts_dir", npc)
        .with("features.exp_stop", true);
    Some(TestServer::start(options).unwrap())
}

/// Eight bots of the roster on one server for a long time, by hand: `OURS_SEED`, `OURS_FIRST` (the first bot's index),
/// `OURS_MINUTES`. Prints what stopped them.
#[test]
#[ignore = "takes minutes: run by hand"]
fn long_run() {
    let number = |name: &str, or: u64| std::env::var(name).map_or(or, |v| v.parse().unwrap());
    let first = u32::try_from(number("OURS_FIRST", 30)).unwrap();
    let Some(server) = start_seeded(number("OURS_SEED", 202)) else {
        return;
    };
    let shared = shared(&server);
    let mut bots: Vec<Bot<'_>> = (first..first + 8)
        .map(|i| {
            let index = BotIndex(i);
            let mut bot = Bot::new(&server, &shared, i, names::personality(index));
            let level = levels::start_level(index);
            if level > 1 {
                bot.raise(level);
            }
            bot
        })
        .collect();
    for _ in 0..u32::try_from(number("OURS_MINUTES", 40)).unwrap() * MINUTE {
        server.step(1).unwrap();
        for b in &mut bots {
            b.think();
        }
    }
    for b in &bots {
        b.report(&format!("{} {:?}", b.who.index.0, b.who.personality));
    }
}
