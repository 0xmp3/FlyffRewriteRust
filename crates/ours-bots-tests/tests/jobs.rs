//! Tests: the first job change in play (#183), with VS19's data.
//!
//! Most of them show the brain a made-up view and answer for the body ([`Stage`]): no server ticks, only its data. At the end a
//! Vagrant of each first job goes from level 14 to 15 on the server, by itself.
//!
//! Custom, no retail rule: what `/npcjob` does is tested in `ours-actor` (`bot_commands.rs`).
//!
//! Not covered: a full bag on a real server (a refused gift is shown), the second job.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common::{start, start_with};
use crate::skills::{line, me, settle};
use flyff_common::defs::itemkind::{
    IK1_GOLD, IK3_ARROW, IK3_AXE, IK3_BOW, IK3_CHEERSTICK, IK3_KNUCKLEHAMMER, IK3_SHIELD,
    IK3_STAFF, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::job::{JOB_ASSIST, JOB_MERCENARY, JOB_VAGRANT};
use flyff_common::defs::neuz::{PARTS_BULLET, PARTS_RWEAPON, PARTS_SHIELD};
use flyff_common::{CharacterId, ObjId};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use ours_actor::Actor;
use ours_bots::body::{Body, Parts, Stage as BodyStage};
use ours_bots::brain::jobs::{self, MOST};
use ours_bots::brain::{Hunter, Shared};
use ours_bots::roster::{classes, levels::Start};
use ours_bots::types::{
    Action, Actions, BagItem, BotIndex, Brain, Class, End, Ended, GroundItem, Identity, Me,
    Monster, Personality, Stats, View,
};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
use ours_testkit::TestServer;
use std::sync::Arc;

const SECOND: u64 = 15;

fn prop(data: &GameData, item: u32) -> &ItemProp {
    data.item(item).unwrap()
}

fn who(index: u32, class: Class, name: String) -> Identity {
    Identity {
        index: BotIndex(index),
        name,
        sex: 0,
        personality: Personality::Casual,
        class,
    }
}

/// Every class, those with a choice of weapons with both.
fn everybody() -> impl Iterator<Item = (u32, Class)> {
    let all = Class::ALL.into_iter();
    all.flat_map(|c| (0..8).map(move |i| (i, c)))
}

#[test]
fn what_each_class_gets() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let mut mercenaries = Vec::new();
    for (i, class) in everybody() {
        let arms = jobs::arms(&data, BotIndex(i), class);
        let kinds: Vec<u32> = arms.iter().map(|a| a.kind).collect();
        let first = &arms[0];
        let wanted: Vec<u32> = match class {
            Class::Blade => vec![kinds[0]],
            Class::Knight => vec![kinds[0], IK3_SHIELD],
            Class::Ranger => vec![IK3_BOW, IK3_ARROW],
            Class::Jester => vec![IK3_YOYO],
            Class::Psykeeper => vec![IK3_WAND, IK3_SHIELD],
            Class::Elementor => vec![IK3_STAFF],
            Class::Billposter => vec![IK3_KNUCKLEHAMMER, IK3_SHIELD, IK3_CHEERSTICK],
            Class::Ringmaster | Class::FullAssist => vec![IK3_CHEERSTICK],
        };
        assert_eq!(kinds, wanted, "{class:?} {i}");
        if classes::first_job(class) == JOB_MERCENARY {
            mercenaries.push(first.kind);
        }
        assert!(
            arms.len() <= MOST,
            "{class:?}: more than the bag keeps free"
        );
        let woman = Start::of(&data, BotIndex(i), class, 1, 15).gear;
        for a in &arms {
            let p = prop(&data, a.item);
            assert!(p.limit_level1 <= 15, "{class:?}: {}", p.name);
            assert!(woman.iter().any(|g| g.item == a.item), "for men only");
        }
        // not what a Vagrant fights with
        let own = prop(&data, first.item).item_job;
        assert_eq!(own, classes::first_job(class), "{class:?}");
    }
    assert!(mercenaries.contains(&IK3_SWD) && mercenaries.contains(&IK3_AXE));
}

// ---- made-up views ----

/// A brain, what it is shown, and the answers of the body: the test's.
struct Stage {
    brain: Hunter,
    view: View,
    shared: Arc<Shared>,
    who: Identity,
    /// The items it was given.
    given: Vec<u32>,
}

impl Stage {
    /// A Vagrant of level 15 as it grew up: in the gear of level 14, its points spent.
    fn new(server: &TestServer, index: u32, class: Class) -> Self {
        let data = server.handle().data();
        let shared = Shared::new(data, Maps::default(), Grounds::default());
        let shared = Arc::new(shared);
        let mut me = me(&shared.data, &shared.rules, class, index, 14);
        (me.level, me.skill_points) = (15, 0);
        let who = who(index, class, String::new());
        Self {
            brain: Hunter::new(Arc::clone(&shared), &who, CharacterId(1)),
            view: View {
                tick: 100,
                me,
                monsters: Vec::new(),
                npcs: Vec::new(),
                players: Vec::new(),
                items: Vec::new(),
                pending: Vec::new(),
                ended: Vec::new(),
            },
            shared,
            who,
            given: Vec::new(),
        }
    }

    /// It comes back after a logout: with a new brain and nothing pending.
    fn relog(&mut self) {
        self.brain = Hunter::new(Arc::clone(&self.shared), &self.who, CharacterId(1));
        self.view.pending.clear();
        self.view.ended.clear();
    }

    fn data(&self) -> Arc<GameData> {
        Arc::clone(&self.shared.data)
    }

    /// One look of the brain: what it asks for that has to do with its job.
    fn look(&mut self) -> Option<Action> {
        self.view.tick += 1;
        let asked = self.brain.step(&self.view).as_slice().to_vec();
        self.view.ended.clear();
        let of_job = |a: &&Action| {
            matches!(
                a,
                Action::ChangeJob { .. } | Action::Give { .. } | Action::Equip { .. }
            )
        };
        let found = asked.iter().find(of_job).copied();
        self.view.pending.extend(found);
        found
    }

    fn within(&mut self, ticks: u64) -> Option<Action> {
        (0..ticks).find_map(|_| self.look())
    }

    fn next(&mut self) -> Action {
        self.within(2 * SECOND).expect("it asks for nothing")
    }

    fn ends(&mut self, action: Action, end: End) {
        self.view.pending.retain(|a| *a != action);
        self.view.ended.push(Ended { action, end });
    }

    /// Something new in the bag.
    fn carry(&mut self, item: u32, count: u32) {
        let bag = &mut self.view.me.bag;
        bag.push(BagItem {
            storage_id: bag.iter().map(|b| b.storage_id).max().unwrap_or(0) + 1,
            item,
            count,
            worn: false,
            part: None,
            finish: Default::default(),
        });
    }

    /// Fills the bag up to so many free slots.
    fn fill(&mut self, free: usize) {
        self.view.me.bag.retain(|b| b.worn);
        // boots of a Vagrant: no use for them
        let boots = prop(&self.data(), self.view.me.bag[0].item).id;
        for _ in free..42 {
            self.carry(boots, 1);
        }
    }

    /// The server does what was asked for.
    fn does(&mut self, action: Action) {
        let data = self.data();
        match action {
            Action::ChangeJob { job } => {
                let (rules, class) = (&self.shared.rules, self.who.class);
                let new = me(&data, rules, class, self.who.index.0, 15);
                assert_eq!(job, new.job);
                let old = &mut self.view.me;
                (old.job, old.skills) = (job, new.skills);
            }
            Action::Give { item, count } => {
                self.given.push(item);
                self.carry(item, count);
            }
            Action::Equip { storage_id, part } => {
                let bag = &mut self.view.me.bag;
                let new = bag.iter().find(|b| b.storage_id == storage_id).unwrap();
                let p = prop(&data, new.item);
                assert_eq!(p.parts, part);
                for b in bag.iter_mut() {
                    let two = p.handed == 2 && b.part == Some(PARTS_SHIELD);
                    if b.part == Some(part) || two {
                        (b.worn, b.part) = (false, None);
                    }
                }
                let new = bag.iter_mut().find(|b| b.storage_id == storage_id);
                let new = new.unwrap();
                (new.worn, new.part) = (true, Some(part));
            }
            _ => panic!("{action:?}"),
        }
        self.ends(action, End::Done);
    }

    /// Answers whatever it asks for, until it has nothing more to do.
    fn all(&mut self) -> Vec<Action> {
        let mut done = Vec::new();
        while let Some(a) = self.within(2 * SECOND) {
            assert!(done.len() < 20, "no end: {done:?}");
            self.does(a);
            done.push(a);
        }
        done
    }

    /// It is ready to fight: everything of its class is there once, and on.
    fn is_ready(&self) {
        let class = self.who.class;
        for a in jobs::arms(&self.shared.data, self.who.index, class) {
            let mut of = self.view.me.bag.iter().filter(|b| b.item == a.item);
            let one = of.next().unwrap_or_else(|| panic!("{class:?} lacks {a:?}"));
            assert!(of.next().is_none(), "{class:?} has two of {a:?}");
            assert_eq!(one.part, a.part, "{class:?}");
        }
    }
}

#[test]
fn a_vagrant_of_level_15_gets_its_job_and_its_weapon() {
    let Some(server) = start() else { return };
    for (i, class) in everybody() {
        let mut s = Stage::new(&server, i, class);
        s.view.me.level = 14;
        assert_eq!(s.within(3 * SECOND), None, "{class:?}: too early");
        s.view.me.level = 15;
        let done = s.all();
        let job = classes::first_job(class);
        assert_eq!(done[0], Action::ChangeJob { job }, "{class:?}");
        let arms = jobs::arms(&s.shared.data, BotIndex(i), class);
        let items: Vec<u32> = arms.iter().map(|a| a.item).collect();
        assert_eq!(s.given, items, "{class:?}: the weapon first, each once");
        s.is_ready();
        // and it is not in the way of anything else
        assert_eq!(s.within(200 * SECOND), None);
    }
}

/// The world is left at any point between the job and the last piece: it goes on there, and nothing comes twice.
#[test]
fn what_a_logout_cut_short_goes_on() {
    let Some(server) = start() else { return };
    for class in [Class::Billposter, Class::Ranger, Class::Knight] {
        let steps = Stage::new(&server, 0, class).all().len();
        assert!(steps >= 4, "{class:?}: {steps}");
        for cut in 1..steps {
            let mut s = Stage::new(&server, 0, class);
            for _ in 0..cut {
                let a = s.next();
                s.does(a);
            }
            s.relog();
            s.all();
            s.is_ready();
        }
    }
}

#[test]
fn a_change_that_failed_is_tried_again_later() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, 0, Class::Jester);
    for end in [End::Refused, End::TimedOut] {
        let change = s.next();
        assert!(matches!(change, Action::ChangeJob { .. }), "{change:?}");
        // it waits for the answer
        assert_eq!(s.within(SECOND), None);
        assert_eq!(s.brain.doing(), "jobs");
        s.ends(change, end);
        let from = s.view.tick;
        s.look();
        assert_eq!(s.brain.doing(), "hunt", "it hunts meanwhile");
        assert_eq!(s.within(59 * SECOND), None, "{end:?}: too soon");
        let again = s.within(2 * SECOND);
        assert_eq!(again, Some(change), "since {}", s.view.tick - from);
        s.ends(change, End::Refused);
        s.within(59 * SECOND);
    }
    // the same for the weapon
    let change = s.within(3 * SECOND).unwrap();
    s.does(change);
    let give = s.next();
    assert!(matches!(give, Action::Give { .. }), "{give:?}");
    s.ends(give, End::Refused);
    assert_eq!(s.within(59 * SECOND), None);
    assert_eq!(s.brain.doing(), "hunt");
    assert_eq!(s.within(2 * SECOND), Some(give));
    s.does(give);
    s.all();
    s.is_ready();
}

#[test]
fn nobody_changes_in_a_fight_or_dead_or_with_points_on_their_way() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, 0, Class::Psykeeper);
    let foe = s.data().movers.values().find(|m| m.level == 14).unwrap().id;
    s.view.monsters = vec![Monster {
        id: ObjId(77),
        kind: foe,
        level: 14,
        place: s.view.me.place,
        aggressive: false,
        fighting: Some(s.view.me.id),
    }];
    assert_eq!(s.within(5 * SECOND), None, "in a fight");
    assert_eq!(s.brain.doing(), "fight");
    s.view.monsters.clear();
    s.view.me.dead = true;
    assert_eq!(s.within(SECOND), None, "dead");
    s.view.me.dead = false;
    let points = Action::SpendPoints(Stats::default());
    s.view.pending = vec![points];
    assert_eq!(s.within(SECOND), None, "its points would be lost");
    s.ends(points, End::Done);
    let change = s.next();
    assert!(matches!(change, Action::ChangeJob { .. }), "{change:?}");
}

#[test]
fn a_full_bag_waits_and_a_vagrant_keeps_room() {
    let Some(server) = start() else { return };
    // knuckles, shield, stick
    let mut s = Stage::new(&server, 0, Class::Billposter);
    s.fill(MOST - 1);
    assert_eq!(s.within(100 * SECOND), None, "no room for all of it");
    assert_ne!(s.brain.doing(), "jobs", "it does not wait for room");
    s.fill(MOST);
    let job = JOB_ASSIST;
    assert_eq!(s.next(), Action::ChangeJob { job });
    s.does(Action::ChangeJob { job });
    // the bag has filled up in between: nothing is asked for in vain
    s.fill(0);
    assert_eq!(s.within(SECOND), None);
    s.fill(MOST);
    s.all();
    s.is_ready();
}

/// Its own kill has dropped something. Whether it bends down for it.
fn picks_up(s: &mut Stage, item: u32) -> bool {
    let place = s.view.me.place;
    s.relog();
    s.view.monsters = vec![Monster {
        id: ObjId(77),
        kind: 0,
        level: 14,
        place,
        aggressive: false,
        fighting: Some(s.view.me.id),
    }];
    let mut hit = false;
    for _ in 0..20 * SECOND {
        s.view.tick += 1;
        let asked = s.brain.step(&s.view).as_slice().to_vec();
        s.view.ended.clear();
        for a in asked {
            if matches!(a, Action::PickUp { .. }) {
                s.view.items.clear();
                return true;
            }
            if matches!(a, Action::Attack { .. }) && !hit {
                hit = true;
                s.view.monsters.clear();
                s.view.items = vec![GroundItem {
                    id: ObjId(78),
                    item,
                    place,
                }];
            }
            s.ends(a, End::Done);
        }
    }
    assert!(hit, "it never fought");
    s.view.items.clear();
    false
}

#[test]
fn a_vagrant_leaves_the_last_slots_free() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, 0, Class::Blade);
    s.view.me.level = 14;
    let data = s.data();
    let penya = data.items.values().find(|p| p.item_kind1 == IK1_GOLD);
    let penya = penya.unwrap().id;
    let boots = s.view.me.bag[0].item;
    s.fill(MOST + 1);
    assert!(picks_up(&mut s, boots), "there is room");
    s.fill(MOST);
    assert!(!picks_up(&mut s, boots), "it takes the last slots");
    assert!(picks_up(&mut s, penya), "penya needs no slot");
    // with a job they are not kept any more
    s.view.me.job = JOB_MERCENARY;
    assert!(picks_up(&mut s, boots), "with a job too");
}

/// A weapon of its class that it found is as good as a given one; one that it cannot use yet is not.
#[test]
fn what_it_has_already_is_not_given() {
    let Some(server) = start() else { return };
    let class = Class::Jester;
    let mut s = Stage::new(&server, 0, class);
    let data = s.data();
    let yoyo = |high: bool| {
        let all = data.items.values().filter(|p| {
            p.item_kind3 == IK3_YOYO
                && p.item_job == classes::first_job(class)
                && (p.limit_level1 == 15 || high)
        });
        let best = all.max_by_key(|p| (p.ability_min + p.ability_max, p.id));
        best.unwrap()
    };
    assert!(yoyo(true).limit_level1 > 15);
    s.carry(yoyo(true).id, 1);
    s.carry(yoyo(false).id, 1);
    let done = s.all();
    assert!(s.given.is_empty(), "{done:?}");
    let hand = |s: &Stage| {
        let mut bag = s.view.me.bag.iter();
        bag.find(|b| b.part == Some(PARTS_RWEAPON)).unwrap().item
    };
    assert_eq!(hand(&s), yoyo(false).id);
    // only the one that it cannot use
    let mut s = Stage::new(&server, 0, class);
    s.carry(yoyo(true).id, 1);
    s.all();
    assert_eq!(s.given.len(), 1);
    assert_eq!(hand(&s), s.given[0]);
}

/// They come with the job, also a level later if the bow was late. An archer with a better bow has to buy them.
#[test]
fn arrows_are_given_only_with_the_job() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, 0, Class::Ranger);
    s.all();
    s.is_ready();
    let data = s.data();
    let arrow = |b: &BagItem| prop(&data, b.item).item_kind3 == IK3_ARROW;
    let first = s.given.clone();
    s.view.me.bag.retain(|b| !arrow(b));
    s.view.me.level = 16;
    s.all();
    assert_eq!(s.given[2..], first[1..], "its first bow, and no arrows");
    s.is_ready();
    s.view.me.level = 45;
    s.view.me.bag = me(&data, &s.shared.rules, Class::Ranger, 0, 45).bag;
    s.view.me.bag.retain(|b| !arrow(b));
    s.all();
    assert_eq!(s.given.len(), 3, "free arrows for a grown archer");
}

/// The stick is in its hand for a buff. What gave way to it is the business of the skills.
#[test]
fn a_stick_in_hand_is_left_there() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, 0, Class::Billposter);
    s.all();
    s.is_ready();
    let data = s.data();
    let mut bag = s.view.me.bag.iter();
    let stick = bag.find(|b| prop(&data, b.item).item_kind3 == IK3_CHEERSTICK);
    s.does(Action::Equip {
        storage_id: stick.unwrap().storage_id,
        part: PARTS_RWEAPON,
    });
    for _ in 0..3 * SECOND {
        s.look();
        assert_ne!(s.brain.doing(), "jobs");
    }
}

// ---- on the server ----

/// What a bot wears on `part`.
fn on<'a>(data: &'a GameData, me: &Me, part: u32) -> Option<&'a ItemProp> {
    let worn = me.bag.iter().find(|b| b.part == Some(part))?;
    data.item(worn.item)
}

/// A Vagrant of level 14 of `class`, at a ground of its level and in its starting gear: by itself it kills until it is 15, changes,
/// arms itself, spends its points and kills with its new weapon. (Each first job in a test and on a server of its own: they
/// run side by side.)
fn changes_and_kills(index: u32, class: Class) {
    // one kill is a level
    let rate = ("rates.monster_exp", toml::Value::Float(1000.0));
    let Some(server) = start_with(&[rate]) else {
        return;
    };
    let data = server.handle().data();
    let derived = server.handle().derived();
    let maps = Maps::new(derived.collision.clone(), &data);
    let grounds = Grounds::build(&data, &maps, SpawnRates::default());
    let near = grounds.list().iter().filter(|g| g.level.abs_diff(13) <= 2);
    let ground = near.min_by_key(|g| (g.aggressive, g.level.abs_diff(13)));
    let at = ground.expect("a ground").entry;
    let there = format!("/teleport {} {} {}", at.world.0, at.x, at.z);
    let shared = Shared::new(Arc::clone(&data), maps, grounds);
    let shared = Arc::new(shared.with_motions(derived.motions.clone()));
    let name = format!("Changer{index}");
    let mut a = Actor::spawn(&server, &name).unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let parts = Parts::of(&server, derived.bounds.clone()).with_motions(derived.motions.clone());
    let mut body = Body::join(parts, a.account, a.character);
    settle(&server, &mut body);
    line(&server, &mut body, "/lv Vagrant 14");
    for g in &Start::of(&data, BotIndex(index), class, 0, 14).gear {
        line(&server, &mut body, &format!("/ci {} {}", g.item, g.count));
        let mut bag = body.view().unwrap().me.bag.iter();
        let new = bag.find(|b| b.item == g.item && !b.worn).unwrap();
        body.act(&Actions::one(Action::Equip {
            storage_id: new.storage_id,
            part: prop(&data, g.item).parts,
        }));
        for _ in 0..20 {
            server.step(1).unwrap();
            body.step();
        }
        body.act(&Actions::none());
    }
    line(&server, &mut body, &there);
    let mut brain = Hunter::new(Arc::clone(&shared), &who(index, class, name), a.character);

    let job = classes::first_job(class);
    let arms = jobs::arms(&data, BotIndex(index), class);
    let weapon = arms[0].item;
    let (mut ticks, mut died) = (0, false);
    // level and job before it changed, kills until then, and the last hit since with what was in its hand
    let (mut before, mut kills, mut hit) = (None, 0, None);
    let done = loop {
        ticks += 1;
        server.step(1).unwrap();
        assert_eq!(body.step(), BodyStage::InWorld);
        let dead = body.view().unwrap().me.dead;
        if std::mem::replace(&mut died, dead) && !dead {
            line(&server, &mut body, &there);
        }
        let view = body.view().unwrap();
        let me = &view.me;
        let hand = on(&data, me, PARTS_RWEAPON).map(|p| p.id);
        for e in &view.ended {
            let hits = matches!(
                e.action,
                Action::Attack { .. } | Action::Shoot { .. } | Action::WandAttack { .. }
            ) || matches!(e.action, Action::CastSkill { target, .. } if target != me.id);
            if hits && e.end == End::Done {
                hit = hand;
            }
        }
        let was = brain.tally().kills;
        let actions = brain.step(view);
        // (the change is asked for in the tick of the kill)
        if me.job == JOB_VAGRANT {
            before = Some((me.level, brain.tally().kills));
        }
        if brain.tally().kills > was && me.job == job && hit == Some(weapon) {
            kills += 1;
        }
        // (all of its arms: a fight may come before the shield is on)
        let armed = arms.iter().all(|a| {
            let mut same = me.bag.iter().filter(|b| b.item == a.item);
            same.any(|b| b.part == a.part)
        });
        if kills > 0 && (me.stat_points, me.dead) == (0, false) && armed {
            break me.clone();
        }
        assert!(
            ticks < 300 * SECOND,
            "{class:?}: {kills} kills, {me:?}, {:?}",
            brain.tally()
        );
        body.act(&actions);
    };
    eprintln!(
        "{class:?}: {ticks} ticks, level {}, {:?}, {:?}",
        done.level,
        done.stats,
        brain.tally()
    );
    let (level, vagrant) = before.unwrap();
    assert_eq!(level, 15, "{class:?} changed at another level");
    assert!(vagrant > 0, "{class:?} did not hunt before");
    assert!(done.level > 15, "{class:?} does not grow after the change");
    // all of its arms, each once
    for a in arms {
        let all: Vec<&BagItem> = done.bag.iter().filter(|b| b.item == a.item).collect();
        assert_eq!(all.len(), 1, "{class:?}: {a:?}");
        assert!(all[0].part == a.part, "{class:?}: {:?}", all[0]);
    }
    assert_eq!(
        on(&data, &done, PARTS_BULLET).is_some(),
        class == Class::Ranger
    );
    // its points by its class: the most where its build has the most
    let s = done.stats;
    let spent = [s.str, s.sta, s.dex, s.int].map(|v| v - 15);
    let most = |v: [u32; 4]| (0..4).max_by_key(|i| v[*i]).unwrap();
    assert_eq!(spent.iter().sum::<u32>(), 2 * (done.level - 1));
    assert_eq!(most(spent), most(classes::build(class)), "{spent:?}");
    let own = done.skills.iter().filter(|s| s.level > 0);
    let own = own.filter(|s| data.skill(s.skill).unwrap().item_kind2 == job);
    assert!(own.count() > 0, "{class:?} has learned nothing");
}

#[test]
fn a_vagrant_becomes_a_mercenary() {
    changes_and_kills(0, Class::Knight);
}

#[test]
fn a_vagrant_becomes_an_acrobat() {
    changes_and_kills(1, Class::Ranger);
}

#[test]
fn a_vagrant_becomes_a_magician() {
    changes_and_kills(2, Class::Psykeeper);
}

#[test]
fn a_vagrant_becomes_an_assist() {
    changes_and_kills(3, Class::Billposter);
}
