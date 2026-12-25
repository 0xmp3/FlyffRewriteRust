//! Tests: the first and the second job change in play (#183, #221), with VS19's data.
//!
//! Most of them show the brain a made-up view and answer for the body ([`Stage`]): no server ticks, only its data. At the end a
//! Vagrant of each first job goes from level 14 to 15 on the server, by itself, and a Blade and a Knight past level 60.
//!
//! Custom, no retail rule: what `/npcjob` does is tested in `ours-actor` (`bot_commands.rs`).
//!
//! Not covered: a full bag on a real server (a refused gift is shown), the second job of the other classes on a server.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common::{start, start_with};
use crate::skills::{line, me, settle};
use crate::supplies::{Kit, Town};
use flyff_common::defs::attribute::{HD_ONE, HD_TWO};
use flyff_common::defs::itemkind::{
    IK1_GOLD, IK3_ARROW, IK3_AXE, IK3_BOW, IK3_CHEERSTICK, IK3_KNUCKLEHAMMER, IK3_SHIELD,
    IK3_STAFF, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::job::{JOB_ASSIST, JOB_MERCENARY, JOB_VAGRANT};
use flyff_common::defs::neuz::{PARTS_BULLET, PARTS_LWEAPON, PARTS_RWEAPON, PARTS_SHIELD};
use flyff_common::{CharacterId, ObjId};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_rules::equip_rules::{Worn, displaced_parts};
use ours_actor::Actor;
use ours_bots::body::act::goes_to;
use ours_bots::body::{Body, Parts, Stage as BodyStage};
use ours_bots::brain::gear::{Slot, Who, score};
use ours_bots::brain::jobs::{self, MOST};
use ours_bots::brain::{Hunter, Shared};
use ours_bots::roster::{classes, levels::Start};
use ours_bots::types::{
    Action, Actions, BagItem, BotIndex, Brain, Class, End, Ended, Finery, GroundItem, Identity, Me,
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
        shared.set_finery(Finery {
            costumes: false,
            ..Finery::default()
        });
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

    /// A bot of level 60 with its first job, in the gear of level 59, its points spent.
    fn grown(server: &TestServer, index: u32, class: Class) -> Self {
        let mut s = Self::new(server, index, class);
        s.view.me = me(&s.shared.data, &s.shared.rules, class, index, 59);
        (s.view.me.level, s.view.me.skill_points) = (60, 0);
        assert_eq!(s.view.me.job, classes::first_job(class));
        s
    }

    fn as_who(&self) -> Who<'_> {
        Who {
            data: &self.shared.data,
            rules: &self.shared.rules,
            me: &self.view.me,
            sex: 0,
            class: self.who.class,
            index: self.who.index,
        }
    }

    /// What its second job brings.
    fn new_weapon(&self) -> Option<u32> {
        jobs::new_weapon(&self.as_who())
    }

    /// What it has on `part`.
    fn on(&self, part: u32) -> Option<u32> {
        let mut bag = self.view.me.bag.iter();
        bag.find(|b| b.part == Some(part)).map(|b| b.item)
    }

    /// It has the best weapon of the shops for its first job below level 50 now, which is worse than any that the second job
    /// brings, maybe a shield, and nothing else for its hands. (No Mercenary can hold a weapon for both hands.)
    fn holds(&mut self, shield: bool) -> u32 {
        let data = self.data();
        let kind = classes::weapon(self.who.class, self.who.index);
        let job = classes::first_job(self.who.class);
        let all = data.items.values().filter(|p| {
            p.item_kind3 == kind
                && p.handed == HD_ONE
                && p.item_job == job
                && p.shop_able == 1
                && p.limit_level1 < 50
        });
        let best = all.max_by_key(|p| (score(p), p.id)).unwrap().id;
        let hands = [PARTS_RWEAPON, PARTS_LWEAPON, PARTS_SHIELD].map(Some);
        self.view.me.bag.retain(|b| !hands.contains(&b.part));
        self.carry(best, 1);
        let new = self.view.me.bag.last_mut().unwrap();
        (new.worn, new.part) = (true, Some(PARTS_RWEAPON));
        if shield {
            let knight = me(&data, &self.shared.rules, Class::Knight, 0, 59).bag;
            let mut its = knight.iter().filter(|b| b.part == Some(PARTS_SHIELD));
            self.carry(its.next().unwrap().item, 1);
            let new = self.view.me.bag.last_mut().unwrap();
            (new.worn, new.part) = (true, Some(PARTS_SHIELD));
        }
        best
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
                Action::ChangeJob { .. }
                    | Action::Give { .. }
                    | Action::Equip { .. }
                    | Action::TakeOff { .. }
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
            Action::ChangeJob { job } if self.view.me.level >= 60 => {
                assert_eq!(job, classes::second_job(self.who.class));
                assert_eq!(self.view.me.job, classes::first_job(self.who.class));
                self.view.me.job = job;
            }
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
                let me = &self.view.me;
                let new = me.bag.iter().find(|b| b.storage_id == storage_id);
                let p = prop(&data, new.unwrap().item);
                // as the server does it
                assert_eq!(goes_to(&data, me, p.id), Some(part), "{}", p.name);
                let mut worn = Worn::empty();
                for b in me.bag.iter().filter(|b| b.worn) {
                    worn.parts[b.part.unwrap() as usize] = data.item(b.item);
                }
                let gone = displaced_parts(p, part, &worn);
                for b in &mut self.view.me.bag {
                    if b.part.is_some_and(|p| gone.contains(&p)) {
                        (b.worn, b.part) = (false, None);
                    }
                    if b.storage_id == storage_id {
                        (b.worn, b.part) = (true, Some(part));
                    }
                }
                self.has_room();
            }
            Action::TakeOff { storage_id } => {
                let bag = &mut self.view.me.bag;
                let old = bag.iter_mut().find(|b| b.storage_id == storage_id);
                let old = old.unwrap();
                let part = old.part.take();
                old.worn = false;
                // the left hand's weapon moves over
                for b in bag.iter_mut() {
                    if part == Some(PARTS_RWEAPON) && b.part == Some(PARTS_LWEAPON) {
                        b.part = part;
                    }
                }
                self.has_room();
            }
            _ => panic!("{action:?}"),
        }
        self.ends(action, End::Done);
    }

    fn has_room(&self) {
        let full = self.view.me.bag.iter().filter(|b| !b.worn).count();
        assert!(full <= 42, "{full} in a bag of 42");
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

// ---- the second job ----

/// Both sorts of Mercenaries.
fn mercenaries(class: Class) -> [u32; 2] {
    [IK3_SWD, IK3_AXE].map(|kind| {
        let mut all = 0..100;
        all.find(|i| classes::weapon(class, BotIndex(*i)) == kind)
            .unwrap()
    })
}

#[test]
fn at_60_it_gets_its_second_job_and_goes_on_with_its_weapon() {
    let Some(server) = start() else { return };
    for (i, class) in everybody() {
        if matches!(class, Class::Blade | Class::Knight) {
            continue;
        }
        let mut s = Stage::grown(&server, i, class);
        s.view.me.level = 59;
        assert_eq!(s.within(3 * SECOND), None, "{class:?}: too early");
        s.view.me.level = 60;
        // it needs nothing new, so no room for it
        assert_eq!(s.new_weapon(), None);
        s.fill(0);
        let bag = s.view.me.bag.clone();
        let job = classes::second_job(class);
        assert_eq!(s.all(), [Action::ChangeJob { job }], "{class:?}");
        assert_eq!(s.view.me.bag, bag);
        assert_eq!(s.within(200 * SECOND), None);
    }
}

#[test]
fn a_blade_gets_two_weapons_and_a_knight_one_for_both_hands() {
    let Some(server) = start() else { return };
    for (class, handed) in [(Class::Blade, HD_ONE), (Class::Knight, HD_TWO)] {
        for (index, kind) in mercenaries(class).into_iter().zip([IK3_SWD, IK3_AXE]) {
            // also with a shield, which gives way
            for before in [false, true] {
                let mut s = Stage::grown(&server, index, class);
                let old = s.holds(before);
                let new = s.new_weapon().unwrap();
                let data = s.data();
                let p = prop(&data, new);
                assert_eq!((p.item_kind3, p.handed), (kind, handed), "{}", p.name);
                assert!(p.limit_level1 <= 60 && score(p) > 0, "{}", p.name);
                s.fill(MOST);
                let done = s.all();
                let job = classes::second_job(class);
                assert_eq!(done[0], Action::ChangeJob { job });
                let left = (class == Class::Blade).then_some(new);
                let hands = [PARTS_RWEAPON, PARTS_LWEAPON, PARTS_SHIELD].map(|p| s.on(p));
                assert_eq!(hands, [Some(new), left, None], "{class:?}: {done:?}");
                let count = if left.is_some() { 2 } else { 1 };
                assert_eq!(s.given, vec![new; count], "{class:?} with {old}");
                assert_eq!(s.within(200 * SECOND), None);
            }
        }
    }
}

/// Also between its two weapons, one of them in the bag.
#[test]
fn a_second_job_that_a_logout_cut_short_goes_on() {
    let Some(server) = start() else { return };
    for class in [Class::Blade, Class::Knight] {
        for before in [false, true] {
            let stage = || {
                let mut s = Stage::grown(&server, 0, class);
                s.holds(before);
                s
            };
            let steps = stage().all().len();
            assert!(steps >= 3, "{class:?}: {steps}");
            for cut in 1..steps {
                let mut s = stage();
                for _ in 0..cut {
                    let a = s.next();
                    s.does(a);
                }
                s.relog();
                s.all();
                let new = s.new_weapon();
                assert_eq!(s.on(PARTS_RWEAPON), new, "{class:?} after {cut}");
                let left = new.filter(|_| class == Class::Blade);
                assert_eq!(s.on(PARTS_LWEAPON), left, "{class:?} after {cut}");
                assert_eq!(s.given.len(), 1 + usize::from(left.is_some()));
            }
        }
    }
}

#[test]
fn a_second_job_waits_for_room_and_a_no_is_no_loop() {
    let Some(server) = start() else { return };
    let mut s = Stage::grown(&server, 0, Class::Knight);
    s.holds(true);
    s.fill(MOST - 1);
    assert_eq!(s.within(100 * SECOND), None, "no room for its weapon");
    assert_ne!(s.brain.doing(), "jobs", "it does not wait for room");
    s.fill(MOST);
    // a no to anything: it hunts, and asks again after a minute
    while let Some(a) = s.within(2 * SECOND) {
        s.ends(a, End::Refused);
        s.look();
        assert_eq!(s.brain.doing(), "hunt", "{a:?}");
        // (`gear` tries to put it on meanwhile)
        let soon = s.within(3);
        assert_eq!(soon, None, "{a:?}");
        s.relog();
        assert_eq!(s.next(), a, "after a new login");
        s.does(a);
    }
    assert_eq!(s.on(PARTS_RWEAPON), s.new_weapon());
}

/// Weapons as good as the new ones, bought before: it is given only what is missing.
#[test]
fn good_weapons_are_kept_for_the_second_job() {
    let Some(server) = start() else { return };
    for has in [1, 2] {
        let mut s = Stage::grown(&server, 0, Class::Blade);
        s.holds(false);
        let new = s.new_weapon().unwrap();
        for _ in 0..has {
            s.carry(new, 1);
        }
        s.all();
        assert_eq!(s.given.len(), 2 - has);
        assert_eq!(
            [PARTS_RWEAPON, PARTS_LWEAPON].map(|p| s.on(p)),
            [Some(new); 2]
        );
    }
    // and from 70 on its weapons come with its set
    let mut s = Stage::grown(&server, 0, Class::Blade);
    s.view.me.job = classes::second_job(Class::Blade);
    s.view.me.level = 70;
    for _ in 0..5 * SECOND {
        let asked = s.look();
        assert!(!matches!(asked, Some(Action::Give { .. })), "{asked:?}");
        assert_ne!(s.brain.doing(), "jobs");
    }
}

/// The bag fills up at any point of the change. Nothing comes off then, and it is free for everything else, a trip to town too,
/// where the weapons it needs are not sold. With room again it goes on.
#[test]
fn a_bag_that_fills_up_in_between_holds_nobody() {
    let Some(server) = start() else { return };
    for class in [Class::Blade, Class::Knight] {
        for shield in [false, true] {
            let stage = || {
                let mut s = Stage::grown(&server, 0, class);
                s.holds(shield);
                s
            };
            let steps = stage().all().len();
            for cut in 1..steps {
                let mut s = stage();
                for _ in 0..cut {
                    let a = s.next();
                    s.does(a);
                }
                let new = s.new_weapon().unwrap();
                let boots = s.view.me.bag[0].item;
                let mut held = 0;
                for _ in 0..300 * SECOND {
                    while s.as_who().free_slots() > 0 {
                        s.carry(boots, 1);
                    }
                    // (`does` looks whether there was room for it)
                    if let Some(a) = s.look() {
                        s.does(a);
                    }
                    held += u32::from(matches!(s.brain.doing(), "jobs" | "gear"));
                    let junk = s.as_who().junk(&[]);
                    assert!(junk.iter().all(|b| b.item != new), "{class:?}: sold");
                }
                assert!(
                    held < 20 * SECOND as u32,
                    "{class:?} after {cut} steps: held for {held} ticks"
                );
                s.view.me.bag.retain(|b| b.worn || b.item != boots);
                for _ in 0..100 * SECOND {
                    if let Some(a) = s.look() {
                        s.does(a);
                    }
                }
                let left = (class == Class::Blade).then_some(new);
                let hands = [PARTS_RWEAPON, PARTS_LWEAPON, PARTS_SHIELD].map(|p| s.on(p));
                assert_eq!(hands, [Some(new), left, None], "{class:?} after {cut}");
                assert_eq!(s.given.len(), 1 + usize::from(left.is_some()));
            }
        }
    }
}

/// Other changes of its gear come first. And once its new weapons are on, better ones are the business of `gear`, which takes
/// its time.
#[test]
fn the_second_job_keeps_out_of_the_way_of_gear() {
    let Some(server) = start() else { return };
    let mut s = Stage::grown(&server, 0, Class::Blade);
    s.holds(false);
    let boots = s.view.me.bag.iter().find(|b| b.worn).unwrap();
    let off = Action::TakeOff {
        storage_id: boots.storage_id,
    };
    let costume = Action::GiveFinished {
        item: boots.item,
        count: 1,
        finish: Default::default(),
        card: 0,
    };
    for other in [off, costume] {
        s.view.pending = vec![other];
        assert_eq!(s.within(3 * SECOND), None, "beside {other:?}");
        s.view.pending.clear();
    }
    s.all();
    assert_eq!(s.given.len(), 2);
    s.view.me.level = 69;
    let data = s.data();
    let all: Vec<u32> = data.items.values().map(|p| p.id).collect();
    let better = s.as_who().better(Slot::Weapon, &all, |_| true);
    let better = better.expect("a better weapon of level 69").id;
    s.carry(better, 1);
    for _ in 0..SECOND / 2 {
        assert_eq!(s.look(), None);
        assert_ne!(s.brain.doing(), "jobs");
    }
    // (up to four seconds)
    let change = s.within(5 * SECOND);
    let of_gear = matches!(change, Some(Action::TakeOff { .. } | Action::Equip { .. }));
    assert!(of_gear, "{change:?}");
    assert_ne!(s.brain.doing(), "jobs");
}

/// Its bag is full, so it goes to town first. It changes when that is over, not as soon as there is room: what is not on yet
/// would be sold.
#[test]
fn a_second_job_waits_for_the_end_of_a_trip() {
    let Some(server) = start() else { return };
    let kit = Kit::new(&server);
    let mut bot = kit.bot(Class::Blade, 60, 59);
    bot.me.job = classes::first_job(Class::Blade);
    while bot.who().free_slots() > 0 {
        bot.add(kit.id("II_WEA_SWO_WOODEN"), 1);
    }
    let mut t = Town::new(&kit, bot, Grounds::default());
    t.run(120 * SECOND);
    let at = |f: fn(&Action) -> bool| {
        let all = t.log.iter().enumerate();
        all.filter(|(_, (_, a))| f(a))
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    };
    let change = at(|a| matches!(a, Action::ChangeJob { .. }));
    let sold = at(|a| matches!(a, Action::Sell { .. }));
    assert_eq!(change.len(), 1, "{:?}", t.log);
    assert!(sold.len() > MOST, "{} sold", sold.len());
    assert!(sold.last() < change.first(), "{:?}", t.log);
    assert_eq!(t.view.me.job, classes::second_job(Class::Blade));
    for part in [PARTS_RWEAPON, PARTS_LWEAPON] {
        assert!(on(&kit.data, &t.view.me, part).is_some());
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

/// A Mercenary of level 59 in its gear, hunting. It gets EXP until it is 60, and no more helps. By itself it changes and arms
/// itself and lands a hit with its new weapon; then EXP takes it past 60. (It is healed all the time: how it fights is
/// tested elsewhere.)
fn grows_past_60(class: Class) {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let derived = server.handle().derived();
    let maps = Maps::new(derived.collision.clone(), &data);
    let grounds = Grounds::build(&data, &maps, SpawnRates::default());
    let mut near = grounds.list().iter().filter(|g| g.level.abs_diff(58) <= 1);
    let at = near.next().expect("a ground").entry;
    let shared = Shared::new(Arc::clone(&data), maps, grounds);
    let shared = Arc::new(shared.with_motions(derived.motions.clone()));
    let mut a = Actor::spawn(&server, "Grower").unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let parts = Parts::of(&server, derived.bounds.clone()).with_motions(derived.motions.clone());
    let mut body = Body::join(parts, a.account, a.character);
    settle(&server, &mut body);
    let (first, second) = (classes::first_job(class), classes::second_job(class));
    let name = classes::job_name(first);
    line(&server, &mut body, &format!("/lv {name} 59"));
    for g in &Start::of(&data, BotIndex(0), class, 0, 59).gear {
        line(&server, &mut body, &format!("/ci {} {}", g.item, g.count));
        let me = &body.view().unwrap().me;
        let new = me.bag.iter().find(|b| b.item == g.item && !b.worn).unwrap();
        let part = goes_to(&data, me, g.item).unwrap();
        let storage_id = new.storage_id;
        body.act(&Actions::one(Action::Equip { storage_id, part }));
        for _ in 0..20 {
            server.step(1).unwrap();
            body.step();
        }
        body.act(&Actions::none());
    }
    let there = format!("/teleport {} {} {}", at.world.0, at.x, at.z);
    line(&server, &mut body, &there);
    let mut brain = Hunter::new(shared, &who(0, class, "Grower".to_owned()), a.character);
    let weapon = {
        let me = &body.view().unwrap().me;
        let rules = flyff_rules::data::RulesData::from_game_data(&data);
        jobs::new_weapon(&Who {
            data: &data,
            rules: &rules,
            me,
            sex: 0,
            class,
            index: BotIndex(0),
        })
        .unwrap()
    };
    let left = (class == Class::Blade).then_some(weapon);
    let armed = |me: &Me| {
        let hand = |part| on(&data, me, part).map(|p| p.id);
        hand(PARTS_RWEAPON) == Some(weapon)
            && hand(PARTS_LWEAPON) == left
            && hand(PARTS_SHIELD).is_none()
    };
    // its stats when it changed, and hits with the new weapon
    let (mut before, mut hits) = (None, 0);
    for tick in 0..300 * SECOND {
        // more EXP than any level needs; after the change that is all levels at once, and from 70 on it
        // has a set: so only once it has hit with its new weapon
        let me = &body.view().unwrap().me;
        let exp = me.job == first || hits > 0;
        if exp && tick % 30 == 15 {
            body.run_line("/giveexp 1000000000000");
        } else if tick % 30 == 0 {
            body.run_line("/heal");
        }
        server.step(1).unwrap();
        assert_eq!(body.step(), BodyStage::InWorld);
        let _ = body.take_line_ends();
        let view = body.view().unwrap();
        let me = &view.me;
        if me.job == first {
            assert!(me.level <= 60, "a first job of level {}", me.level);
            before = Some((me.level, me.stats));
        } else {
            assert_eq!(me.job, second);
        }
        for e in &view.ended {
            let hit = matches!(e.action, Action::Attack { .. })
                || matches!(e.action, Action::CastSkill { target, .. } if target != me.id);
            hits += u32::from(hit && e.end == End::Done && armed(me));
        }
        if hits > 0 && me.level > 60 && me.job == second {
            let (level, stats) = before.expect("it had its first job");
            assert_eq!(level, 60, "{class:?} changed at another level");
            let now = [me.stats.str, me.stats.sta, me.stats.dex, me.stats.int];
            let then = [stats.str, stats.sta, stats.dex, stats.int];
            assert!(
                now.iter().zip(then).all(|(n, t)| *n >= t),
                "{then:?} {now:?}"
            );
            let given = me.bag.iter().filter(|b| b.item == weapon).count();
            assert_eq!(given, 1 + usize::from(left.is_some()));
            eprintln!("{class:?}: {tick} ticks, level {}", me.level);
            return;
        }
        let actions = brain.step(view);
        body.act(&actions);
    }
    panic!(
        "{class:?}: {hits} hits, {:?}, {:?}",
        body.view().unwrap().me,
        brain.tally()
    );
}

#[test]
fn a_mercenary_becomes_a_blade_and_grows_past_60() {
    grows_past_60(Class::Blade);
}

#[test]
fn a_mercenary_becomes_a_knight_and_grows_past_60() {
    grows_past_60(Class::Knight);
}
