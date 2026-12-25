//! Tests: skills and buffs of the first jobs (#180), with VS19's data.
//!
//! Most of them show the brain a made-up view and answer for the body ([`Stage`]): no server ticks, only its data. The
//! names of skills stand here only; the brain finds them in the data. One test at the end runs a bot of each first job on
//! the server.
//!
//! The expected skills are V15's, by their defines. The pace, half of it for a Billposter's buffs, and which buffs a bot keeps
//! up are decisions of the project, not of retail.
//!
//! **Second jobs** (stage 3a) have a part of their own at the end, up to level 120, with weapons of the shops and posters that the test
//! hands out: which gear a bot has at those levels is another piece.
//!
//! Not covered: buffs and heals for others (stage 4), master and hero skills (stage 3b), a ground where a skill hits a neighbour, which
//! element is good against which monster, a bag too full for the swap on a real server (a refused swap is shown).

#![allow(
    clippy::unwrap_used,
    clippy::print_stderr,
    clippy::panic,
    clippy::cast_possible_wrap
)]

use crate::common::start;
use flyff_common::defs::attribute::{DST_FP, DST_MP, HD_ONE, HD_TWO, RANK_NORMAL};
use flyff_common::defs::itemkind::{
    IK3_ARROW, IK3_AXE, IK3_BOW, IK3_CHEERSTICK, IK3_KNUCKLEHAMMER, IK3_SHIELD, IK3_STAFF, IK3_SWD,
    IK3_WAND,
};
use flyff_common::defs::job::{JOB_ACROBAT, JOB_VAGRANT};
use flyff_common::defs::neuz::{PARTS_BULLET, PARTS_LWEAPON, PARTS_RWEAPON, PARTS_SHIELD};
use flyff_common::{CharacterId, ObjId, WorldId};
use flyff_data::GameData;
use flyff_data::mover_ex::DropType;
use flyff_data::props::item::ItemProp;
use flyff_data::props::mover::MoverProp;
use flyff_proto::pb::server_msg::Msg;
use flyff_rules::consts::job::JTYPE_PRO;
use flyff_rules::data::RulesData;
use flyff_rules::jobs::{SkillSource, init_level_skill_layout, sp_init_for};
use flyff_rules::skill_points::{sp_cost, validate_skill_plan};
use flyff_sim::anim::motion_table::MotionTable;
use ours_actor::Actor;
use ours_actor::systems::gm;
use ours_bots::body::act::{goes_to, reach};
use ours_bots::body::cast_of;
use ours_bots::body::{Body, Parts, Stage as BodyStage};
use ours_bots::brain::damage::{self, Fighter};
use ours_bots::brain::gear::Who;
use ours_bots::brain::kit;
use ours_bots::brain::skills::{self, Use};
use ours_bots::brain::{Hunter, Shared, StuckKind, Tally};
use ours_bots::roster::classes::{self, Beside, SECOND_JOB_LEVEL};
use ours_bots::roster::levels::Start;
use ours_bots::types::{
    Action, Actions, BagItem, BotIndex, Brain, Buff, BuffKind, Class, End, Ended, Finery, Gauge,
    Ground, Identity, Me, Monster, Personality, Place, Skill, Stats, View,
};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
use ours_bots::world::shops::price;
use ours_testkit::TestServer;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SECOND: u64 = 15;
/// The last level whose starting gear is that of a first job.
const LAST_FIRST: u32 = SECOND_JOB_LEVEL - 1;

fn id(data: &GameData, define: &str) -> u32 {
    data.defines.get(define).unwrap().cast_unsigned()
}

fn n(v: u32) -> i32 {
    i32::try_from(v).unwrap()
}

/// A bot of `class` as it starts at `level`: its gear on, its points not spent. Up to level 60 with its first job.
pub(crate) fn me(data: &GameData, rules: &RulesData, class: Class, index: u32, level: u32) -> Me {
    // (at 60 a start may have the second job and its weapons already)
    let mut start = Start::of(data, BotIndex(index), class, 0, level.min(LAST_FIRST));
    start.job = classes::job_at(class, level);
    let source = SkillSource {
        skills: &data.skills,
        job_skills: &data.job_skills,
    };
    let table = init_level_skill_layout(rules, &source, n(start.job), n(level), false);
    // the build of its class
    let share = if start.job == JOB_VAGRANT {
        [100, 0, 0, 0]
    } else {
        classes::build(class)
    };
    let [str, sta, dex, int] = share.map(|s| 15 + s * 2 * (level - 1) / 100);
    let full = Gauge {
        now: 1000,
        max: 1000,
    };
    Me {
        id: ObjId(1),
        place: place(0.0),
        y: 0.0,
        dead: false,
        sitting: false,
        hp: full,
        mp: full,
        fp: full,
        level,
        job: start.job,
        skills: table
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| Skill {
                skill: s.skill_id,
                level: s.level,
            })
            .collect(),
        skill_points: sp_init_for(n(level), n(start.job)).cast_unsigned(),
        buffs: Vec::new(),
        exp: 0,
        // (the last level's limit has nothing more to ask for)
        exp_stopped: level >= 14,
        stats: Stats { str, sta, dex, int },
        stat_points: 0,
        gold: 0,
        bag: (1..)
            .zip(&start.gear)
            .map(|(storage_id, g)| BagItem {
                storage_id,
                item: g.item,
                count: g.count,
                worn: g.worn,
                part: g.worn.then(|| data.item(g.item).unwrap().parts),
                finish: Default::default(),
            })
            .collect(),
    }
}

fn place(x: f32) -> Place {
    Place {
        world: WorldId(1),
        x,
        z: 0.0,
    }
}

fn level(me: &Me, skill: u32) -> u32 {
    me.skills.iter().find(|s| s.skill == skill).unwrap().level
}

/// Spends the points as the bot would, each step checked by the server's own rule.
fn spend(
    data: &GameData,
    rules: &RulesData,
    motions: Option<&MotionTable>,
    me: &mut Me,
    class: Class,
    index: u32,
) {
    for (skill, to) in skills::plan(data, rules, motions, me, class, BotIndex(index)) {
        let cur = skills::table(&me.skills, &[]);
        let plan = skills::table(&me.skills, &[(skill, to)]);
        let sp = n(me.skill_points);
        let cost =
            validate_skill_plan(&cur, &plan, n(me.level), n(me.job), sp, &data.skills, rules);
        let name = &data.skill(skill).unwrap().name;
        let cost = cost.unwrap_or_else(|e| panic!("{class:?} {}: {name} to {to}: {e:?}", me.level));
        assert!(to > level(me, skill), "{name} goes down");
        me.skill_points -= cost.cast_unsigned();
        me.skills
            .iter_mut()
            .find(|s| s.skill == skill)
            .unwrap()
            .level = to;
    }
}

fn learned(data: &GameData, me: &Me) -> String {
    let all = me.skills.iter().filter(|s| s.level > 0);
    let named = all.map(|s| format!("{} {}", data.skill(s.skill).unwrap().name, s.level));
    named.collect::<Vec<_>>().join(", ")
}

/// The buffs of an Assist by the level that unlocks them.
const CHEERS: [(&str, u32); 10] = [
    ("SI_ASS_HEAL_PATIENCE", 18),
    ("SI_ASS_CHEER_MENTALSIGN", 18),
    ("SI_ASS_CHEER_HEAPUP", 20),
    ("SI_ASS_CHEER_QUICKSTEP", 20),
    ("SI_ASS_CHEER_HASTE", 25),
    ("SI_ASS_CHEER_BEEFUP", 25),
    ("SI_ASS_CHEER_CATSREFLEX", 28),
    ("SI_ASS_CHEER_ACCURACY", 30),
    ("SI_ASS_HEAL_PREVENTION", 30),
    ("SI_ASS_CHEER_CANNONBALL", 35),
];

#[test]
fn every_class_spends_its_points_by_the_pace() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let motions = server.handle().derived().motions.clone();
    for class in Class::ALL {
        for index in [0, 1] {
            for lv in [15, 30, 45, 60] {
                let mut me = me(&data, &rules, class, index, lv);
                spend(&data, &rules, motions.as_deref(), &mut me, class, index);
                if index == 0 {
                    let left = me.skill_points;
                    eprintln!("{class:?} {lv}: {left} left: {}", learned(&data, &me));
                }
                // ahead of the pace only as far as another skill needs it
                for s in me.skills.iter().filter(|s| s.level > 0) {
                    let p = data.skill(s.skill).unwrap();
                    let pace = 1 + (lv - p.req_dis_lv) / 4;
                    let need = me.skills.iter().flat_map(|o| {
                        let o = data.skill(o.skill).unwrap();
                        [
                            (o.re_skill1, o.re_skill_level1),
                            (o.re_skill2, o.re_skill_level2),
                        ]
                    });
                    let need = need.filter(|(id, _)| *id == s.skill).map(|(_, l)| l).max();
                    let most = pace.max(need.unwrap_or(0)).min(p.expert_max);
                    assert!(s.level <= most, "{class:?} {lv}: {} {}", p.name, s.level);
                }
                // nothing of value is left closed for want of points: a level costs 2 at most
                let assist = matches!(
                    class,
                    Class::Billposter | Class::Ringmaster | Class::FullAssist
                );
                if assist {
                    for (cheer, from) in CHEERS {
                        let has = level(&me, id(&data, cheer)) > 0;
                        assert_eq!(has, from <= lv, "{class:?} {lv}: {cheer}");
                    }
                    let stone = level(&me, id(&data, "SI_ASS_CHEER_STONEHAND")) > 0;
                    let fist = level(&me, id(&data, "SI_ASS_KNU_TAMPINGHOLE")) > 0;
                    let fights = class == Class::Billposter;
                    assert_eq!((stone, fist), (fights && lv >= 25, fights && lv >= 20));
                }
                // who fights from afar, or with both hands, has no use for a Vagrant's skills
                let one_hand = matches!(class, Class::Blade | Class::Knight | Class::Billposter);
                let vagrant = level(&me, id(&data, "SI_VAG_ONE_CLEANHIT")) > 0;
                assert_eq!(vagrant, one_hand, "{class:?} {lv}");
                for (of, weapon) in [
                    ("SI_ACR_SUP_BOWMASTER", Class::Ranger),
                    ("SI_ACR_SUP_YOYOMASTER", Class::Jester),
                ] {
                    if matches!(class, Class::Ranger | Class::Jester) {
                        let has = level(&me, id(&data, of)) > 0;
                        assert_eq!(has, class == weapon && lv >= 20, "{class:?} {lv}: {of}");
                    }
                }
            }
        }
    }
    // a mage has something against every monster: attacks of each of the five elements
    let mut mage = me(&data, &rules, Class::Elementor, 0, 60);
    spend(
        &data,
        &rules,
        motions.as_deref(),
        &mut mage,
        Class::Elementor,
        0,
    );
    let known = mage.skills.iter().filter(|s| s.level >= 8);
    let elements: HashSet<u32> = known
        .map(|s| data.skill(s.skill).unwrap().item_type)
        .collect();
    assert!((1..=5).all(|e| elements.contains(&e)), "{elements:?}");
    // the buffs of level 18 need Heal at 3, and a Billposter's grow at half the pace
    let grown = |class, lv, skill: &str| {
        let mut me = me(&data, &rules, class, 0, lv);
        spend(&data, &rules, motions.as_deref(), &mut me, class, 0);
        level(&me, id(&data, skill))
    };
    assert_eq!(grown(Class::Ringmaster, 18, "SI_ASS_HEAL_HEALING"), 3);
    assert_eq!(grown(Class::Ringmaster, 18, "SI_ASS_HEAL_PATIENCE"), 1);
    assert_eq!(grown(Class::Ringmaster, 45, "SI_ASS_CHEER_HEAPUP"), 7);
    assert_eq!(grown(Class::Billposter, 45, "SI_ASS_CHEER_HEAPUP"), 4);
    assert_eq!(grown(Class::Billposter, 45, "SI_ASS_KNU_TAMPINGHOLE"), 7);
}

#[test]
fn what_a_skill_is_for() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let of = |class, skill: &str| {
        let me = me(&data, &rules, class, 0, 60);
        let arms = skills::Arms::of(&data, &me, class, BotIndex(0));
        let p = data.skill(id(&data, skill)).unwrap();
        skills::use_of(&data, p, &arms)
    };
    for (class, skill, want) in [
        (Class::Ranger, "SI_ACR_BOW_AIMEDSHOT", Some(Use::Strike)),
        (Class::Ranger, "SI_ACR_YOYO_ABSOLUTEBLOCK", Some(Use::Buff)),
        (Class::Ranger, "SI_ACR_YOYO_CROSSLINE", None),
        (Class::Jester, "SI_ACR_BOW_AIMEDSHOT", None),
        (Class::Ringmaster, "SI_ASS_HEAL_HEALING", Some(Use::Heal)),
        // for others
        (Class::Ringmaster, "SI_ASS_HEAL_RESURRECTION", None),
        (Class::Ringmaster, "SI_ASS_CHEER_CIRCLEHEALING", None),
        // for those who punch
        (Class::Ringmaster, "SI_ASS_CHEER_STONEHAND", None),
        (Class::Billposter, "SI_ASS_CHEER_STONEHAND", Some(Use::Buff)),
        // they hit whatever is around
        (Class::Ranger, "SI_ACR_BOW_ARROWRAIN", None),
        (Class::Billposter, "SI_ASS_KNU_BURSTCRACK", None),
        // no damage
        (Class::Jester, "SI_ACR_YOYO_PULLING", None),
        (Class::Blade, "SI_MER_ONE_SNEAKER", None),
        (Class::Elementor, "SI_MAG_EARTH_LOOTING", None),
        // the body cannot do them
        (Class::Jester, "SI_ACR_YOYO_SNITCH", None),
        (Class::Elementor, "SI_MAG_MAG_BLINKPOOL", None),
        // over in a moment
        (Class::Jester, "SI_ACR_SUP_FASTWALKER", None),
        (Class::Jester, "SI_ACR_SUP_DARKILLUSION", None),
        (Class::Jester, "SI_ACR_YOYO_COUNTER", None),
        // it needs a shield, or an element on the weapon
        (Class::Knight, "SI_MER_SHIELD_PROTECTION", Some(Use::Buff)),
        (Class::Blade, "SI_MER_SHIELD_PROTECTION", None),
        (Class::Blade, "SI_MER_SUP_IMPOWERWEAPON", None),
    ] {
        assert_eq!(of(class, skill), want, "{class:?} {skill}");
    }
}

/// Level by level, with the points the server gives for each: levels never go down, and at the end it has what a bot has that
/// starts there.
#[test]
fn a_bot_that_grew_up_has_the_skills_of_one_that_started_high() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let motions = server.handle().derived().motions.clone();
    for class in Class::ALL {
        let mut old = me(&data, &rules, class, 0, 15);
        spend(&data, &rules, motions.as_deref(), &mut old, class, 0);
        for lv in 16..=60 {
            let points = |l| sp_init_for(n(l), n(old.job));
            old.skill_points += (points(lv) - points(lv - 1)).cast_unsigned();
            old.level = lv;
            old.bag = me(&data, &rules, class, 0, lv).bag;
            spend(&data, &rules, motions.as_deref(), &mut old, class, 0);
        }
        let mut new = me(&data, &rules, class, 0, 60);
        spend(&data, &rules, motions.as_deref(), &mut new, class, 0);
        for (a, b) in old.skills.iter().zip(&new.skills) {
            let name = &data.skill(a.skill).unwrap().name;
            let (a, b) = (a.level, b.level);
            assert_eq!(a, b, "{class:?}: {name}, started high on the right");
        }
    }
}

#[test]
fn a_vagrant_learns_to_fight() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let motions = server.handle().derived().motions.clone();
    let names = [
        "SI_VAG_ONE_CLEANHIT",
        "SI_VAG_ONE_BRANDISH",
        "SI_VAG_ONE_OVERCUTTER",
    ];
    // (Flurry hits three times, so it beats Over Cut)
    for (lv, want) in [
        (2, [0, 0, 0]),
        (3, [1, 0, 0]),
        (5, [3, 1, 0]),
        (14, [3, 3, 0]),
    ] {
        let mut me = me(&data, &rules, Class::Ringmaster, 0, lv);
        assert_eq!(me.job, JOB_VAGRANT);
        spend(
            &data,
            &rules,
            motions.as_deref(),
            &mut me,
            Class::Ringmaster,
            0,
        );
        let has = names.map(|s| level(&me, id(&data, s)));
        assert_eq!(has, want, "level {lv}");
        // the event buffs stand in the same table, and the server would take the points for them
        let all: u32 = me.skills.iter().map(|s| s.level).sum();
        assert_eq!(all, has.iter().sum::<u32>(), "{}", learned(&data, &me));
        // bare hands do for none of them
        me.bag.clear();
        assert!(
            skills::plan(
                &data,
                &rules,
                motions.as_deref(),
                &me,
                Class::Ringmaster,
                BotIndex(0)
            )
            .is_empty()
        );
    }
}

// ---- made-up views ----

/// A brain, what it is shown, and the answers of the body: the test's.
struct Stage {
    brain: Hunter,
    view: View,
    shared: Arc<Shared>,
}

const FOE: ObjId = ObjId(77);

impl Stage {
    /// A bot of `class` at `level` that has spent its points.
    fn new(server: &TestServer, maps: Maps, class: Class, index: u32, level: u32) -> Self {
        Self::with(server, maps, class, index, level, true)
    }

    /// `animated`: the brain knows the animations.
    fn with(
        server: &TestServer,
        maps: Maps,
        class: Class,
        index: u32,
        level: u32,
        animated: bool,
    ) -> Self {
        let data = server.handle().data();
        let motions = server.handle().derived().motions.clone();
        let motions = motions.filter(|_| animated);
        let shared = Shared::new(data, maps, Grounds::default()).with_motions(motions);
        shared.set_finery(Finery {
            costumes: false,
            ..Finery::default()
        });
        let shared = Arc::new(shared);
        let (data, rules) = (&shared.data, &shared.rules);
        let mut me = me(data, rules, class, index, level);
        spend(
            data,
            rules,
            shared.motions.as_deref(),
            &mut me,
            class,
            index,
        );
        me.skill_points = 0;
        let who = Identity {
            index: BotIndex(index),
            name: String::new(),
            sex: 0,
            personality: Personality::Casual,
            class,
        };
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
        }
    }

    fn data(&self) -> &GameData {
        &self.shared.data
    }

    fn id(&self, define: &str) -> u32 {
        id(self.data(), define)
    }

    /// All its buffs are on, for good.
    fn buffed(mut self) -> Self {
        let on = |s: &Skill| Buff {
            kind: BuffKind::Skill,
            id: s.skill,
            level: s.level,
            until: None,
        };
        self.view.me.buffs = self.view.me.skills.iter().map(on).collect();
        self
    }

    /// A monster of its level that attacks it, so far away.
    fn foe(&mut self, metres: f32) {
        let data = self.data();
        let mine = self.view.me.level;
        let fits = |m: &&MoverProp| {
            m.killable != 0 && m.flying == 0 && m.level <= mine && m.class == RANK_NORMAL
        };
        let foe = data
            .movers
            .values()
            .filter(fits)
            .max_by_key(|m| (m.level, std::cmp::Reverse(m.id)))
            .expect("a monster");
        let (kind, level) = (foe.id, foe.level);
        self.view.monsters = vec![Monster {
            id: FOE,
            kind,
            level,
            place: Place {
                x: self.view.me.place.x + metres,
                ..self.view.me.place
            },
            aggressive: false,
            fighting: Some(self.view.me.id),
        }];
    }

    /// One look of the brain.
    fn look(&mut self) -> Vec<Action> {
        self.view.tick += 1;
        let asked = self.brain.step(&self.view).as_slice().to_vec();
        self.view.ended.clear();
        self.view.pending.extend(&asked);
        asked
    }

    /// Looks until it asks for something, `ticks` times at most. Going for a walk between fights is nothing here.
    fn within(&mut self, ticks: u64) -> Option<Action> {
        let walks = |a: &Action| matches!(a, Action::Walk { .. });
        (0..ticks).find_map(|_| self.look().into_iter().find(|a| !walks(a)))
    }

    fn next(&mut self) -> Action {
        self.within(10 * SECOND).expect("it asks for nothing")
    }

    /// Puts nine of the drink `name` into its bag.
    fn carries(&mut self, storage_id: u32, name: &str) {
        let item = self.id(name);
        self.view.me.bag.push(BagItem {
            storage_id,
            item,
            count: 9,
            worn: false,
            part: None,
            finish: Default::default(),
        });
    }

    /// What it drinks within three seconds.
    fn drinks(&mut self) -> Option<u32> {
        let drink = |a| match a {
            Action::UseItem { storage_id } => Some(storage_id),
            _ => None,
        };
        (0..3 * SECOND).find_map(|_| self.look().into_iter().find_map(drink))
    }

    /// The body's answer to `action`.
    fn ends(&mut self, action: Action, end: End) {
        self.view.pending.retain(|a| *a != action);
        self.view.ended.push(Ended { action, end });
    }

    /// Answers a cast on itself: the buff works for `ticks`.
    fn casts(&mut self, action: Action, ticks: u64) -> u32 {
        let Action::CastSkill { skill, target } = action else {
            panic!("no cast: {action:?}");
        };
        assert_eq!(target, self.view.me.id);
        self.view.me.buffs.retain(|b| b.id != skill);
        self.view.me.buffs.push(Buff {
            kind: BuffKind::Skill,
            id: skill,
            level: 1,
            until: Some(self.view.tick + ticks),
        });
        self.ends(action, End::Done);
        skill
    }

    /// Answers an `Equip`: what is in its way goes into the bag, and a shield beside a weapon for two hands too.
    fn wears(&mut self, action: Action) -> u32 {
        let Action::Equip { storage_id, part } = action else {
            panic!("no equip: {action:?}");
        };
        let data = Arc::clone(&self.shared.data);
        let of = |b: &BagItem| data.item(b.item).unwrap();
        let bag = &mut self.view.me.bag;
        let two = of(bag.iter().find(|b| b.storage_id == storage_id).unwrap()).handed == 2;
        for b in bag.iter_mut() {
            if b.part == Some(part) || two && b.part == Some(PARTS_SHIELD) {
                (b.worn, b.part) = (false, None);
            }
        }
        let new = bag.iter_mut().find(|b| b.storage_id == storage_id).unwrap();
        (new.worn, new.part) = (true, Some(part));
        let kind = of(new).item_kind3;
        self.ends(action, End::Done);
        kind
    }

    fn hand(&self) -> Option<u32> {
        let on = |part| {
            let worn = self.view.me.bag.iter().find(|b| b.part == Some(part))?;
            Some(self.data().item(worn.item).unwrap().item_kind3)
        };
        on(PARTS_RWEAPON)
    }

    fn shield(&self) -> bool {
        let mut bag = self.view.me.bag.iter();
        bag.any(|b| b.part == Some(PARTS_SHIELD))
    }
}

/// What it does to a monster 12 metres away that it has not reached: how near it goes, and the first hit.
fn first_hit(s: &mut Stage) -> (f32, Action) {
    let follow = s.next();
    let Action::Follow { target, range } = follow else {
        panic!("it does not go after it: {follow:?}");
    };
    assert_eq!(target, FOE);
    s.ends(follow, End::Done);
    (range, s.next())
}

#[test]
fn each_class_fights_with_its_best_skill_from_its_distance() {
    let Some(server) = start() else { return };
    for (class, lv, skill, range) in [
        // three hits
        (Class::Blade, 5, "SI_VAG_ONE_BRANDISH", 2.0),
        (Class::Blade, 14, "SI_VAG_ONE_BRANDISH", 2.0),
        (Class::Blade, 60, "SI_MER_ONE_KEENWHEEL", 2.0),
        (Class::Knight, 45, "SI_MER_ONE_KEENWHEEL", 2.0),
        // four, though each can fail
        (Class::Ranger, 20, "SI_ACR_BOW_JUNKBOW", 15.0),
        (Class::Ranger, 60, "SI_ACR_BOW_JUNKBOW", 15.0),
        (Class::Jester, 45, "SI_ACR_SUP_SLOWSTEP", 6.0),
        (Class::Jester, 60, "SI_ACR_YOYO_DEADLYSWING", 6.0),
        (Class::Psykeeper, 16, "SI_MAG_MAG_MENTALSTRIKE", 10.0),
        (Class::Elementor, 16, "SI_MAG_MAG_MENTALSTRIKE", 10.0),
        (Class::Billposter, 45, "SI_VAG_ONE_BRANDISH", 2.0),
    ] {
        let mut s = Stage::new(&server, Maps::default(), class, 0, lv).buffed();
        s.foe(12.0);
        let (near, hit) = first_hit(&mut s);
        let cast = Action::CastSkill {
            skill: s.id(skill),
            target: FOE,
        };
        assert_eq!((near, hit), (range, cast), "{class:?} {lv}");
        // without MP and FP it goes on with its weapon, and a mage with a staff walks up for that
        s.ends(cast, End::Done);
        (s.view.me.mp.now, s.view.me.fp.now) = (0, 0);
        let mut plain = s.next();
        if let Action::Follow { range, .. } = plain {
            assert!(range < near, "{class:?}: {range}");
            s.ends(plain, End::Done);
            plain = s.next();
        }
        let want = match s.hand() {
            Some(IK3_BOW) => Action::Shoot { target: FOE },
            Some(IK3_WAND) => Action::WandAttack { target: FOE },
            _ => Action::Attack { target: FOE },
        };
        assert_eq!(plain, want, "{class:?} {lv}");
    }
    // the best of a magician's have equals: any of them, from afar
    for (class, index) in [
        (Class::Psykeeper, 0),
        (Class::Elementor, 1),
        (Class::Elementor, 2),
    ] {
        let mut s = Stage::new(&server, Maps::default(), class, index, 45).buffed();
        assert!(matches!(s.hand(), Some(IK3_WAND | IK3_STAFF)));
        s.foe(12.0);
        let (near, hit) = first_hit(&mut s);
        assert_eq!(near, 15.0);
        let Action::CastSkill { skill, .. } = hit else {
            panic!("{class:?}: {hit:?}");
        };
        let p = s.data().skill(skill).unwrap();
        assert!(p.req_dis_lv >= 25, "{class:?} casts {}", p.name);
    }
    // a stick has no attack skill
    let mut s = Stage::new(&server, Maps::default(), Class::Ringmaster, 0, 45).buffed();
    s.foe(12.0);
    assert_eq!(first_hit(&mut s), (0.0, Action::Attack { target: FOE }));
}

#[test]
fn a_refused_skill_waits_longer_each_time() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, Maps::default(), Class::Ranger, 0, 45).buffed();
    s.foe(12.0);
    let (_, best) = first_hit(&mut s);
    let mut since = s.view.tick;
    let mut waits = Vec::new();
    s.ends(best, End::Refused);
    for _ in 0..4000 {
        let Some(a) = s.within(5 * SECOND) else {
            panic!("it stands still");
        };
        if a == best {
            waits.push(s.view.tick - since);
            since = s.view.tick;
            if waits.len() == 3 {
                break;
            }
            s.ends(a, End::Refused);
        } else {
            s.ends(a, End::Done);
        }
    }
    // it fights on meanwhile
    assert!(waits[0] >= 3 * SECOND && waits[0] < 5 * SECOND, "{waits:?}");
    assert!(
        waits[1] >= 6 * SECOND && waits[2] >= 12 * SECOND,
        "{waits:?}"
    );
    // taken: at once again
    s.ends(best, End::Done);
    assert_eq!(s.next(), best);
}

/// Anything it asked for would take the place of the cast, and be lost.
#[test]
fn it_asks_for_nothing_during_a_cast() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, Maps::default(), Class::Elementor, 0, 45).buffed();
    s.foe(12.0);
    let (_, cast) = first_hit(&mut s);
    assert!(matches!(cast, Action::CastSkill { .. }));
    // hurt, thirsty, with another monster at it, and the first one dead
    s.view.me.hp.now = 700;
    s.view.me.mp.now = 100;
    assert_eq!(s.within(SECOND), None);
    s.view.monsters.clear();
    assert_eq!(s.within(SECOND), None);
    s.ends(cast, End::Done);
    s.look();
    assert_eq!(s.brain.tally().kills, 1, "the kill was not noticed");
    assert_eq!(s.brain.tally().casts, 1);
}

#[test]
fn it_shoots_only_where_the_way_is_open() {
    let Some(server) = start() else { return };
    let collision = server.handle().derived().collision.clone();
    let maps = Maps::new(collision.clone(), &server.handle().data());
    let land = collision.unwrap();
    // a wall by the lodestar: somewhere a straight line of 12 metres to the east is closed, though there is a way round, and
    // the same to the west is open
    let spot = |x, z| Place {
        world: WorldId(1),
        x,
        z,
    };
    let mut found = None;
    'all: for i in 0..40u8 {
        for j in 0..40u8 {
            let from = spot(6900.0 + f32::from(i) * 4.0, 3260.0 + f32::from(j) * 4.0);
            let y = land.world(1).unwrap().land_height(from.x, from.z);
            let legs = |x: f32| {
                maps.route(from, y, spot(from.x + x, from.z))
                    .map(|l| l.len())
            };
            if legs(12.0).is_ok_and(|n| n > 1) && legs(-12.0) == Ok(1) {
                found = Some((from, y));
                break 'all;
            }
        }
    }
    let (from, y) = found.expect("no wall");
    for class in [Class::Ranger, Class::Psykeeper, Class::Jester] {
        let mut s = Stage::new(&server, maps.clone(), class, 0, 45).buffed();
        (s.view.me.place, s.view.me.y) = (from, y);
        s.foe(12.0);
        for _ in 0..10 * SECOND {
            for a in s.look() {
                let hits = matches!(
                    a,
                    Action::Shoot { .. }
                        | Action::WandAttack { .. }
                        | Action::Attack { .. }
                        | Action::CastSkill { .. }
                );
                assert!(!hits, "{class:?} through the wall: {a:?}");
                if matches!(a, Action::Follow { .. }) {
                    s.ends(a, End::Done);
                }
            }
        }
        let walks = |a: &Action| matches!(a, Action::Walk { .. });
        let on_it = s.view.pending.iter().any(walks);
        let gave_up = s.brain.tally().stuck.contains_key(&StuckKind::Fight);
        assert!(on_it || gave_up, "{class:?} just stands there");
        // it shoots at one on the open side, until that one runs behind the wall
        let mut s = Stage::new(&server, maps.clone(), class, 0, 45).buffed();
        (s.view.me.place, s.view.me.y) = (from, y);
        s.foe(-12.0);
        let (_, hit) = first_hit(&mut s);
        assert!(matches!(hit, Action::CastSkill { .. }));
        s.view.monsters[0].place.x = from.x + 12.0;
        s.ends(hit, End::Done);
        let next = s.look();
        let on_foot = |a: &Action| matches!(a, Action::Walk { .. });
        assert!(
            next.iter().all(on_foot),
            "{class:?} through the wall: {next:?}"
        );
    }
}

#[test]
fn it_keeps_its_buffs_up() {
    let Some(server) = start() else { return };
    for (class, lv, want) in [
        (Class::Ringmaster, 45, CHEERS.map(|(c, _)| c).to_vec()),
        (
            Class::Knight,
            45,
            vec![
                "SI_MER_SHIELD_PROTECTION",
                "SI_MER_SHIELD_PANBARRIER",
                "SI_MER_SUP_BLAZINGSWORD",
                "SI_MER_SUP_SWORDMASTER",
            ],
        ),
        (Class::Ranger, 45, vec!["SI_ACR_SUP_BOWMASTER"]),
        (
            Class::Ranger,
            59,
            vec!["SI_ACR_SUP_BOWMASTER", "SI_ACR_YOYO_ABSOLUTEBLOCK"],
        ),
        (
            Class::Jester,
            59,
            vec!["SI_ACR_SUP_YOYOMASTER", "SI_ACR_YOYO_ABSOLUTEBLOCK"],
        ),
        (Class::Elementor, 45, vec![]),
    ] {
        // (a Knight with a sword)
        let index = (0..).find(|i| {
            let axe = IK3_AXE;
            classes::weapon(class, BotIndex(*i)) != axe
        });
        let mut s = Stage::new(&server, Maps::default(), class, index.unwrap(), lv);
        let mut want: Vec<u32> = want.iter().map(|d| s.id(d)).collect();
        let mut on = Vec::new();
        for _ in 0..want.len() {
            let a = s.next();
            // one after the other
            assert_eq!(s.within(SECOND), None);
            on.push(s.casts(a, 600 * SECOND));
        }
        let first = on.first().copied();
        on.sort_unstable();
        want.sort_unstable();
        assert_eq!(on, want, "{class:?}");
        let cast = |a: Option<Action>| matches!(a, Some(Action::CastSkill { .. }));
        // (longer than it waits with the same buff in any case)
        for _ in 0..30 * SECOND {
            let again = s.look().into_iter().any(|a| cast(Some(a)));
            assert!(!again, "{class:?}: cast again");
        }
        // one runs out: that one again, but not during a fight
        let Some(first) = first else { continue };
        s.view.tick += 60 * SECOND;
        s.view.pending.clear();
        s.view.me.buffs.retain(|b| b.id != first);
        s.foe(1.0);
        for _ in 0..3 * SECOND {
            for a in s.look() {
                let own = matches!(a, Action::CastSkill { target, .. } if target != FOE);
                assert!(!own, "{class:?} buffs in a fight");
                s.ends(a, End::Done);
            }
        }
        s.view.monsters.clear();
        s.view.pending.clear();
        let again = (0..10 * SECOND).find_map(|_| {
            let asked = s.look();
            asked.into_iter().find(|a| cast(Some(*a)))
        });
        assert_eq!(
            again,
            Some(Action::CastSkill {
                skill: first,
                target: s.view.me.id
            }),
            "{class:?}"
        );
    }
}

/// The stick comes out once for all buffs, and the knuckles and the shield go back on, whatever is refused on the way.
#[test]
fn the_knuckles_always_go_back_on() {
    let Some(server) = start() else { return };
    let new = || Stage::new(&server, Maps::default(), Class::Billposter, 0, 45);
    let (fist, stick) = (Some(IK3_KNUCKLEHAMMER), Some(IK3_CHEERSTICK));
    let mut s = new();
    assert_eq!((s.hand(), s.shield()), (fist, true));
    // Stone Hand needs no stick, so it comes first; then the stick
    let mut on = Vec::new();
    let mut swaps = 0;
    let mut refused = 0;
    while on.len() < CHEERS.len() + 1 || s.hand() != fist || !s.shield() {
        let a = s.next();
        match a {
            Action::CastSkill { .. } => on.push(s.casts(a, 600 * SECOND)),
            Action::Equip { .. } if s.hand() == stick && refused < 3 => {
                refused += 1;
                s.ends(a, End::Refused);
            }
            Action::Equip { .. } => {
                swaps += 1;
                s.wears(a);
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((swaps, refused), (3, 3), "stick, knuckles, shield");
    let mut want: Vec<u32> = CHEERS.iter().map(|(c, _)| s.id(c)).collect();
    want.push(s.id("SI_ASS_CHEER_STONEHAND"));
    on.sort_unstable();
    want.sort_unstable();
    assert_eq!(on, want);

    // attacked with the stick in hand: the knuckles first, and it fights with them
    let mut s = new();
    while s.hand() == fist {
        let a = s.next();
        if matches!(a, Action::Equip { .. }) {
            s.wears(a);
        } else {
            s.casts(a, 600 * SECOND);
        }
    }
    assert!(!s.shield());
    s.foe(1.0);
    let a = s.next();
    assert_eq!(s.wears(a), IK3_KNUCKLEHAMMER);
    let a = s.next();
    // (it asks for the shield a second later)
    assert!(matches!(a, Action::Follow { .. }), "{a:?}");

    // refused in the fight: it fights with the stick rather than not at all, and tries on
    let mut s = new();
    while s.hand() == fist {
        let a = s.next();
        if matches!(a, Action::Equip { .. }) {
            s.wears(a);
        } else {
            s.casts(a, 600 * SECOND);
        }
    }
    s.foe(1.0);
    let (mut tries, mut hits) = (0, 0);
    for _ in 0..200 {
        let a = s.next();
        match a {
            Action::Equip { .. } => {
                tries += 1;
                s.ends(a, End::Refused);
            }
            _ => {
                hits += u32::from(matches!(a, Action::Attack { .. }));
                // a swing takes a while
                s.view.tick += SECOND;
                s.ends(a, End::Done);
            }
        }
    }
    assert!(tries > 10 && hits > 10, "{tries} tries, {hits} hits");

    // a new login with the stick in hand remembers nothing, and puts them on too
    let mut s = new().buffed();
    let id = |s: &Stage, kind| {
        let mut bag = s.view.me.bag.iter();
        let of = |b: &&BagItem| s.data().item(b.item).unwrap().item_kind3 == kind;
        bag.find(of).unwrap().storage_id
    };
    let out = Action::Equip {
        storage_id: id(&s, IK3_CHEERSTICK),
        part: PARTS_RWEAPON,
    };
    s.wears(out);
    s.view.ended.clear();
    let a = s.next();
    assert_eq!(s.wears(a), IK3_KNUCKLEHAMMER);
    let shield = (0..5 * SECOND).find_map(|_| {
        let asked = s.look();
        asked
            .into_iter()
            .find(|a| matches!(a, Action::Equip { .. }))
    });
    s.wears(shield.expect("the shield stays in the bag"));
    assert_eq!((s.hand(), s.shield()), (fist, true));
}

#[test]
fn an_assist_heals_itself() {
    let Some(server) = start() else { return };
    let heal = |s: &Stage| Action::CastSkill {
        skill: s.id("SI_ASS_HEAL_HEALING"),
        target: s.view.me.id,
    };
    // in a fight, with the stick it fights with
    let mut s = Stage::new(&server, Maps::default(), Class::Ringmaster, 0, 45).buffed();
    s.foe(1.0);
    first_hit(&mut s);
    s.view.me.hp.now = 300;
    s.view.pending.clear();
    s.ends(Action::Attack { target: FOE }, End::Done);
    assert_eq!(s.next(), heal(&s));
    // out of one: until it is well again
    let mut s = Stage::new(&server, Maps::default(), Class::FullAssist, 0, 45).buffed();
    s.view.me.hp.now = 300;
    for hp in [500, 700, 950] {
        assert_eq!(s.next(), heal(&s), "at {}", s.view.me.hp.now);
        s.view.me.hp.now = hp;
        s.ends(heal(&s), End::Done);
    }
    assert_ne!(s.within(SECOND), Some(heal(&s)));
    // a Billposter takes its stick out for it, and away again
    let mut s = Stage::new(&server, Maps::default(), Class::Billposter, 0, 45).buffed();
    s.view.me.hp.now = 300;
    let a = s.next();
    assert_eq!(s.wears(a), IK3_CHEERSTICK);
    assert_eq!(s.next(), heal(&s));
    s.view.me.hp.now = 950;
    s.ends(heal(&s), End::Done);
    let a = s.next();
    assert_eq!(s.wears(a), IK3_KNUCKLEHAMMER);
    // but not in a fight
    let mut s = Stage::new(&server, Maps::default(), Class::Billposter, 0, 45).buffed();
    s.foe(1.0);
    first_hit(&mut s);
    s.view.me.hp.now = 300;
    s.view.pending.clear();
    s.ends(Action::Attack { target: FOE }, End::Done);
    for _ in 0..5 * SECOND {
        for a in s.look() {
            assert!(!matches!(a, Action::Equip { .. }), "{a:?}");
            s.ends(a, End::Done);
        }
    }
    // nobody else has one
    let mut s = Stage::new(&server, Maps::default(), Class::Blade, 0, 45).buffed();
    s.view.me.hp.now = 300;
    assert_eq!(s.within(10 * SECOND), None);
}

#[test]
fn it_drinks_when_its_mp_or_fp_run_low() {
    let Some(server) = start() else { return };
    let drinks = |s: &mut Stage| {
        s.carries(901, "II_GEN_REF_REF_FIRST");
        s.carries(902, "II_GEN_REF_REF_TENTH");
        s.carries(903, "II_GEN_POT_DRI_VITAL100");
    };
    let drink = |s: &mut Stage| s.drinks();
    let low = Gauge { now: 30, max: 100 };
    // a mage for its spells, in a fight and between two
    for fights in [false, true] {
        let mut s = Stage::new(&server, Maps::default(), Class::Elementor, 0, 45).buffed();
        drinks(&mut s);
        if fights {
            s.foe(12.0);
        }
        // what its skills do not cost it does not miss
        s.view.me.fp.now = 0;
        assert_eq!(drink(&mut s), None);
        s.view.pending.clear();
        // the smallest that fills it up, else the biggest
        s.view.me.mp = low;
        let sip = drink(&mut s);
        assert_eq!(sip, Some(902));
        assert_eq!((s.brain.tally().drinks, s.brain.tally().meals), (1, 0));
        let done = Action::UseItem { storage_id: 902 };
        s.ends(done, End::Done);
        s.look();
        assert_eq!(s.brain.tally().meals, 0, "a drink is no meal");
    }
    // a Mercenary's skills are hardly better than its sword: no drinks for them, but for a buff that has run out
    let mut s = Stage::new(&server, Maps::default(), Class::Blade, 0, 45).buffed();
    drinks(&mut s);
    s.view.me.fp = low;
    s.foe(12.0);
    assert_eq!(drink(&mut s), None, "in a fight");
    s.view.monsters.clear();
    s.view.pending.clear();
    assert_eq!(drink(&mut s), None, "between fights");
    s.view.me.buffs.clear();
    assert_eq!(drink(&mut s), Some(903), "for a buff");
}

/// From a drink's `ability_min` on the server gives only 30 % of it (`potion_restore`), and the pools of grown bots are far bigger than
/// that. So they wait. A small pool never comes that far with less than 40 % in it.
#[test]
fn it_waits_until_it_gets_the_whole_drink() {
    let Some(server) = start() else { return };
    // the best drinks of the shops, and one that only monsters drop
    let (mp, fp) = ("II_GEN_REF_REF_FIFTH", "II_GEN_POT_DRI_VITAL500");
    let dropped = "II_GEN_REF_REF_TENTH";
    // what a mage of 45, or a Knight of 70 (its own skills cost FP), drinks in a fight and between two
    let drinks = |class, bag: &[&str], now, max| {
        let of = |fights| {
            let mut s = if class == Class::Knight {
                Stage::second(&server, class, 0, 70).buffed()
            } else {
                Stage::new(&server, Maps::default(), class, 0, 45).buffed()
            };
            for (storage_id, name) in (901..).zip(bag) {
                s.carries(storage_id, name);
            }
            if fights {
                s.foe(12.0);
            }
            let me = &mut s.view.me;
            let gauge = if class == Class::Knight {
                &mut me.fp
            } else {
                &mut me.mp
            };
            *gauge = Gauge { now, max };
            s.drinks()
        };
        let (rests, fights) = (of(false), of(true));
        assert_eq!(rests, fights, "{class:?}: {now} of {max}");
        rests
    };
    for (class, drink, limit) in [(Class::Elementor, mp, 750), (Class::Knight, fp, 680)] {
        let of = |now, max| drinks(class, &[drink], now, max).is_some();
        // a big pool: 40 % are 2000
        assert!(!of(1999, 5000), "{class:?}: far too early");
        assert!(
            !of(limit, 5000),
            "{class:?}: at the limit it still gets 30 %"
        );
        assert!(of(limit - 1, 5000), "{class:?}: now it gets all");
        // a small one: at 40 % as ever
        assert!(!of(400, 1000), "{class:?}");
        assert!(of(399, 1000), "{class:?}");
    }
    // each drink by its own limit: that one gives all below 1800
    let both = |now| drinks(Class::Elementor, &[mp, dropped], now, 5000);
    assert_eq!(both(1800), None);
    assert_eq!(both(1799), Some(902));
    let small = "II_GEN_REF_REF_FIRST";
    let first = |now| drinks(Class::Elementor, &[small, mp], now, 5000);
    assert_eq!(first(749), Some(902), "the small one would give 7 of 25");
}

/// Who waits for a drink can pay for each skill until then, also for a buff between two fights: none costs as much as the limit of the
/// smallest drink.
#[test]
fn no_skill_costs_more_than_what_it_waits_for() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    for (dst, name) in [(DST_MP, "MP"), (DST_FP, "FP")] {
        let drinks = data.items.values().filter(|p| skills::gives(p, dst) > 0);
        let least = drinks.map(|p| p.ability_min).min().unwrap();
        let mut dearest = (0, String::new());
        for class in Class::ALL {
            let mut me = second(&data, &rules, class, 0, 120);
            spend(&data, &rules, None, &mut me, class, 0);
            for s in me.skills.iter().filter(|s| s.level > 0) {
                let p = data.skill(s.skill).unwrap();
                // at its highest level, whatever the bot has
                let add = data.add_skill(p.sub_define, p.expert_max).unwrap();
                let cost = if dst == DST_MP {
                    add.req_mp
                } else {
                    add.req_fp
                };
                dearest = dearest.max((cost, p.name.clone()));
            }
        }
        eprintln!(
            "{name}: the smallest drink gives all below {least}, the dearest skill is {dearest:?}"
        );
        assert!(dearest.0 > 0 && dearest.0 < least.cast_signed(), "{name}");
    }
    // a Ringmaster of 90 with nothing but a buff to pay for
    let mut s = Stage::second(&server, Class::Ringmaster, 0, 90).buffed();
    let heal = s.id("SI_ASS_HEAL_HEALING");
    s.view.me.skills.retain(|o| o.skill != heal);
    let buff = s.id("SI_ASS_CHEER_HASTE");
    s.view.me.buffs.retain(|b| b.id != buff);
    s.carries(901, "II_GEN_REF_REF_FIFTH");
    s.view.me.mp = Gauge { now: 5, max: 5000 };
    assert_eq!(s.drinks(), Some(901), "for a buff");
    // and with enough for it it casts, and drinks no more
    s.view.pending.clear();
    s.view.me.mp.now = 700;
    let cast = Action::CastSkill {
        skill: buff,
        target: s.view.me.id,
    };
    assert_eq!(s.next(), cast);
}

/// The estimate for each hit is the server's own formula. What it was measured against on a test server (24 casts each on a
/// monster that lives long): Junk Arrow at level 12 did 1613 in 33 ticks, Aimed Shot at 7 did 1220 in 28, for a Ranger of 60.
#[test]
fn a_hit_is_judged_by_the_servers_rules() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let motions = server.handle().derived().motions.clone().unwrap();
    // how often an animation hits, and how long it is
    for (skill, hits, ticks) in [
        ("SI_VAG_ONE_CLEANHIT", 1, 18),
        ("SI_VAG_ONE_BRANDISH", 3, 21),
        ("SI_MER_ONE_SPLMASH", 2, 27),
        ("SI_MER_ONE_KEENWHEEL", 3, 22),
        ("SI_ACR_BOW_JUNKBOW", 4, 32),
        ("SI_ACR_BOW_AIMEDSHOT", 1, 27),
        ("SI_MAG_MAG_MENTALSTRIKE", 1, 22),
    ] {
        let p = data.skill(id(&data, skill)).unwrap();
        let ms = data.add_skill(p.sub_define, 1).unwrap().casting_time;
        assert_eq!(
            cast_of(&data, &motions, p.id, ms),
            Some((ticks, hits)),
            "{skill}"
        );
    }
    let average = |str, dex, skill: &str, chance: Option<u32>| {
        let who = Fighter {
            level: 60,
            job: JOB_ACROBAT,
            stats: Stats {
                str,
                sta: 15,
                dex,
                int: 15,
            },
            weapon: None,
            left: None,
        };
        let foe = MoverProp::default();
        let p = data.skill(id(&data, skill)).unwrap();
        let mut add = data.add_skill(p.sub_define, 10).unwrap().clone();
        add.probability = chance.unwrap_or(add.probability);
        damage::average(&rules, &who, &foe, Some((p, &add)))
    };
    // Aimed Shot does four times as much by its chance, Junk Arrow nothing without its chance
    let aimed = |chance| average(15, 100, "SI_ACR_BOW_AIMEDSHOT", Some(chance));
    let junk = |chance| average(15, 100, "SI_ACR_BOW_JUNKBOW", Some(chance));
    let near = |a: f32, b: f32| (a / b - 1.0).abs() < 0.12;
    assert!(
        near(aimed(100), 4.0 * aimed(0)),
        "{} {}",
        aimed(100),
        aimed(0)
    );
    assert!(
        near(aimed(50), 2.5 * aimed(0)),
        "{} {}",
        aimed(50),
        aimed(0)
    );
    assert!(
        near(junk(50), 0.5 * junk(100)),
        "{} {}",
        junk(50),
        junk(100)
    );
    // the same numbers in the data, but one gains more from strength
    let gains = |skill| average(100, 15, skill, None) / average(20, 15, skill, None);
    let (deadly, cross) = (
        gains("SI_ACR_YOYO_DEADLYSWING"),
        gains("SI_ACR_YOYO_CROSSLINE"),
    );
    assert!(deadly > cross * 1.1, "{deadly} {cross}");
}

/// A skill or a plain hit: by the damage of each in the same time. How fast it hits it measures, as with a Haste.
#[test]
fn a_skill_is_cast_when_it_is_worth_its_time() {
    let Some(server) = start() else { return };
    for (ticks, casts) in [(4, false), (15, true)] {
        let mut s = Stage::new(&server, Maps::default(), Class::Blade, 0, 45).buffed();
        s.view.me.fp.now = 0;
        s.foe(1.0);
        let (_, mut hit) = first_hit(&mut s);
        for _ in 0..30 {
            assert!(matches!(hit, Action::Attack { .. }), "{hit:?}");
            s.view.tick += ticks - 1;
            s.ends(hit, End::Done);
            hit = s.next();
        }
        s.view.me.fp.now = 1000;
        s.ends(hit, End::Done);
        let next = s.next();
        // (a skill reaches further, so it is there already)
        let cast = matches!(next, Action::CastSkill { .. });
        assert_eq!(cast, casts, "a hit every {ticks} ticks: {next:?}");
    }
}

/// A server whose animations are not known: every skill is a single hit then, and it still fights with skills.
#[test]
fn it_fights_without_the_animations_too() {
    let Some(server) = start() else { return };
    for (class, lv) in [(Class::Ranger, 45), (Class::Elementor, 45)] {
        let mut s = Stage::with(&server, Maps::default(), class, 0, lv, false).buffed();
        s.foe(12.0);
        let (near, hit) = first_hit(&mut s);
        assert!(
            near >= 10.0 && matches!(hit, Action::CastSkill { .. }),
            "{class:?}: {hit:?}"
        );
    }
}

/// It has nothing to drink for when a buff cannot be cast anyway.
#[test]
fn it_does_not_drink_for_a_buff_it_cannot_cast() {
    let Some(server) = start() else { return };
    for (stacks, drinks) in [(40, true), (41, false)] {
        let mut s = Stage::new(&server, Maps::default(), Class::Billposter, 0, 45).buffed();
        // a buff that needs the stick has run out
        let gone = s.id("SI_ASS_CHEER_HASTE");
        s.view.me.buffs.retain(|b| b.id != gone);
        // without a heal, which is a reason to drink too
        let heal = s.id("SI_ASS_HEAL_HEALING");
        s.view.me.skills.retain(|o| o.skill != heal);
        s.view.me.mp = Gauge { now: 10, max: 100 };
        let item = s.id("II_GEN_REF_REF_FIRST");
        let there = s.view.me.bag.iter().filter(|b| !b.worn).count();
        for i in 0..stacks - u32::try_from(there).unwrap() {
            s.view.me.bag.push(BagItem {
                storage_id: 500 + i,
                item,
                count: 1,
                worn: false,
                part: None,
                finish: Default::default(),
            });
        }
        let mut drank = false;
        for _ in 0..5 * SECOND {
            drank |= s.look().iter().any(|a| matches!(a, Action::UseItem { .. }));
        }
        assert_eq!(drank, drinks, "{stacks} stacks");
    }
}

/// A monster that nothing hurts: no FP and no drinks for skills that do nothing.
#[test]
fn a_skill_that_does_nothing_is_not_worth_it() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, Maps::default(), Class::Blade, 0, 14).buffed();
    s.foe(1.0);
    let mut data = GameData::clone(&s.shared.data);
    let mut foe = data.mover(s.view.monsters[0].kind).unwrap().clone();
    // (the armour counts for skills, stamina for plain hits)
    (foe.natural_armor, foe.sta) = (1_000_000, 100_000);
    let _ = data.movers.insert(foe.id, foe);
    let motions = s.shared.motions.clone();
    let shared = Shared::new(Arc::new(data), Maps::default(), Grounds::default());
    s.shared = Arc::new(shared.with_motions(motions));
    let who = Identity {
        index: BotIndex(0),
        name: String::new(),
        sex: 0,
        personality: Personality::Casual,
        class: Class::Blade,
    };
    s.brain = Hunter::new(Arc::clone(&s.shared), &who, CharacterId(1));
    let item = s.id("II_GEN_POT_DRI_VITAL100");
    s.view.me.bag.push(BagItem {
        storage_id: 903,
        item,
        count: 9,
        worn: false,
        part: None,
        finish: Default::default(),
    });
    s.view.me.fp = Gauge { now: 30, max: 100 };
    let (_, hit) = first_hit(&mut s);
    assert_eq!(hit, Action::Attack { target: FOE });
    assert_eq!(s.brain.tally().drinks, 0);
}

/// The stick needs room for what it takes the place of, and the knuckles need a free slot to go back on.
#[test]
fn the_stick_stays_in_a_full_bag() {
    let Some(server) = start() else { return };
    for (stacks, takes) in [(40, true), (41, false), (42, false)] {
        for hurt in [false, true] {
            let mut s = Stage::new(&server, Maps::default(), Class::Billposter, 0, 45);
            if hurt {
                s = s.buffed();
                s.view.me.hp.now = 300;
            }
            let there = s.view.me.bag.iter().filter(|b| !b.worn).count();
            let item = s.id("II_GEN_REF_REF_FIRST");
            for storage_id in 0..stacks - u32::try_from(there).unwrap() {
                s.view.me.bag.push(BagItem {
                    storage_id: 500 + storage_id,
                    item,
                    count: 1,
                    worn: false,
                    part: None,
                    finish: Default::default(),
                });
            }
            let mut took = false;
            for _ in 0..10 * SECOND {
                for a in s.look() {
                    took |= matches!(a, Action::Equip { .. });
                    if matches!(a, Action::CastSkill { .. }) {
                        s.casts(a, 600 * SECOND);
                    }
                }
            }
            assert_eq!(took, takes, "{stacks} stacks, hurt: {hurt}");
        }
    }
}

/// New points are spent soon, a few skills at a time, and what the server does not take is tried again.
#[test]
fn it_spends_its_points() {
    let Some(server) = start() else { return };
    let mut s = Stage::new(&server, Maps::default(), Class::Elementor, 0, 30).buffed();
    let done = s.view.me.skills.clone();
    let fresh = me(&s.shared.data, &s.shared.rules, Class::Elementor, 0, 30);
    s.view.me.skills = fresh.skills;
    s.view.me.skill_points = fresh.skill_points;
    let mut asked = 0;
    let mut refused = false;
    for _ in 0..60 * SECOND {
        for a in s.look() {
            let Action::RaiseSkill { skill, level } = a else {
                continue;
            };
            asked += 1;
            if !std::mem::replace(&mut refused, true) {
                s.view.pending.clear();
                s.ends(a, End::Refused);
                break;
            }
            let p = s.data().skill(skill).unwrap();
            let cost = sp_cost(p, &s.shared.rules);
            let me = &mut s.view.me;
            let of = me.skills.iter_mut().find(|s| s.skill == skill).unwrap();
            me.skill_points -= cost * (level - of.level);
            of.level = level;
            s.ends(a, End::Done);
        }
    }
    assert_eq!(s.view.me.skills, done, "{asked} asked for");
}

/// In a hunt the next monster follows at once. After a rest it is a new thing to react to.
#[test]
fn after_a_rest_it_takes_a_moment_again() {
    let Some(server) = start() else { return };
    for index in 0..5 {
        let mut s = Stage::new(&server, Maps::default(), Class::Blade, index, 45).buffed();
        s.foe(12.0);
        let (_, hit) = first_hit(&mut s);
        s.view.monsters.clear();
        s.view.me.hp.now = 200;
        s.ends(hit, End::Done);
        for _ in 0..5 * SECOND {
            s.look();
        }
        assert_eq!((s.brain.tally().kills, s.brain.doing()), (1, "rest"));
        s.view.me.hp.now = 1000;
        s.foe(12.0);
        s.view.monsters[0].fighting = None;
        let since = s.view.tick;
        assert!(matches!(s.next(), Action::Follow { .. }));
        // (a casual one reacts after 5 ticks at least)
        assert!(s.view.tick - since > 5, "{} ticks", s.view.tick - since);
    }
}

/// Without arrows an archer has nothing to fight with; and nobody tells it that its hits do no harm.
#[test]
fn it_gives_up_a_fight_it_cannot_win() {
    let Some(server) = start() else { return };
    let gave_up = |s: &Stage| s.brain.tally().stuck.contains_key(&StuckKind::Fight);
    let mut s = Stage::new(&server, Maps::default(), Class::Ranger, 0, 45).buffed();
    s.view.me.bag.retain(|b| b.part != Some(PARTS_BULLET));
    s.foe(12.0);
    assert_eq!(s.within(5 * SECOND), None);
    assert!(gave_up(&s));

    let mut s = Stage::new(&server, Maps::default(), Class::Ranger, 0, 45).buffed();
    s.foe(12.0);
    let from = s.view.tick;
    while !gave_up(&s) {
        assert!(s.view.tick < from + 320 * SECOND, "it shoots for ever");
        for a in s.look() {
            s.ends(a, End::Done);
        }
        s.view.tick += SECOND;
    }
    assert!(s.view.tick > from + 290 * SECOND, "it gives up too soon");
}

// ---- on the server ----

pub(crate) fn settle(server: &TestServer, body: &mut Body) {
    let t = Instant::now();
    while body.stage() != BodyStage::InWorld {
        server.step(1).unwrap();
        body.step();
        assert!(t.elapsed() < Duration::from_secs(30), "{:?}", body.stage());
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub(crate) fn line(server: &TestServer, body: &mut Body, line: &str) {
    assert!(body.run_line(line), "{line}: not taken");
    for _ in 0..10 {
        server.step(1).unwrap();
        body.step();
        if let Some(e) = body.take_line_ends().pop() {
            e.answer.unwrap_or_else(|why| panic!("{line}: {why}"));
            server.step(3).unwrap();
            body.step();
            body.act(&Actions::none());
            return;
        }
    }
    panic!("{line}: no answer");
}

/// A bot on the server, ready to hunt.
struct Ready {
    shared: Arc<Shared>,
    body: Body,
    brain: Hunter,
    /// The GM line that puts it on its ground.
    there: String,
}

/// A bot of `class` at a ground of about the level `near`, in its starting gear and with drinks. It has learned its skills by
/// itself, and `buff` is on.
fn hunter(server: &TestServer, index: u32, class: Class, near: u32, buff: Option<&str>) -> Ready {
    let data = server.handle().data();
    let derived = server.handle().derived();
    let maps = Maps::new(derived.collision.clone(), &data);
    let grounds = Grounds::build(&data, &maps, SpawnRates::default());
    // where the monsters leave it alone, if there is such a place
    let ground = grounds
        .list()
        .iter()
        .filter(|g| g.level.abs_diff(near) <= 4);
    let ground = ground.min_by_key(|g| (g.aggressive, g.level.abs_diff(near)));
    let (at, lv) = ground.map(|g| (g.entry, g.level + 1)).expect("a ground");
    let shared = Shared::new(Arc::clone(&data), maps, grounds);
    let shared = Arc::new(shared.with_motions(derived.motions.clone()));
    let name = format!("Skiller{index}");
    let mut a = Actor::spawn(server, &name).unwrap_or_else(|e| panic!("{e}"));
    a.leave().unwrap_or_else(|e| panic!("{e}"));
    let parts = Parts::of(server, derived.bounds.clone());
    let parts = parts.with_motions(derived.motions.clone());
    let mut body = Body::join(parts, a.account, a.character);
    settle(server, &mut body);
    let start = Start::of(&data, BotIndex(index), class, 0, lv);
    line(
        server,
        &mut body,
        &format!("/lv {} {lv}", classes::job_name(start.job)),
    );
    for g in &start.gear {
        line(server, &mut body, &format!("/ci {} {}", g.item, g.count));
        if !g.worn {
            continue;
        }
        let mut bag = body.view().unwrap().me.bag.iter();
        let new = bag.find(|b| b.item == g.item && !b.worn).unwrap();
        let wear = Action::Equip {
            storage_id: new.storage_id,
            part: data.item(g.item).unwrap().parts,
        };
        body.act(&Actions::one(wear));
        for _ in 0..20 {
            server.step(1).unwrap();
            body.step();
        }
        let on = body.view().unwrap().ended.clone();
        assert!(
            on.iter().any(|e| e.action == wear && e.end == End::Done),
            "{on:?}"
        );
        body.act(&Actions::none());
    }
    let there = format!("/teleport {} {} {}", at.world.0, at.x, at.z);
    let who = Identity {
        index: BotIndex(index),
        name,
        sex: 0,
        personality: Personality::Casual,
        class,
    };
    let mut brain = Hunter::new(Arc::clone(&shared), &who, a.character);
    // it spends its points in town and buffs itself, and takes drinks along: buying them is another piece
    for item in ["II_GEN_REF_REF_SEVENTH", "II_GEN_POT_DRI_VITAL700"] {
        line(server, &mut body, &format!("/ci {item} 100"));
    }
    for _ in 0..60 * SECOND {
        server.step(1).unwrap();
        body.step();
        let view = body.view().unwrap();
        let on = |b| view.me.buffs.iter().any(|o| o.id == id(&data, b));
        if (view.me.stat_points, view.me.skill_points) == (0, 0) && buff.is_none_or(on) {
            break;
        }
        let actions = brain.step(view);
        body.act(&actions);
    }
    line(server, &mut body, &there);
    Ready {
        shared,
        body,
        brain,
        there,
    }
}

/// A bot of `class` at about level 30, in its starting gear and with its points unspent: by itself it learns its skills, casts its
/// buffs and kills with skills. (Each class in a test and on a server of its own: they run side by side.)
fn kills_with_a_skill(index: u32, class: Class, near: u32, buff: Option<&str>, afar: bool) {
    let Some(server) = start() else { return };
    let mut bot = hunter(&server, index, class, near, buff);
    let data = Arc::clone(&bot.shared.data);
    let Ready {
        body, brain, there, ..
    } = &mut bot;
    // the monster it hit last, and whether one of the hits was a skill; and the kills with one
    let mut at: Option<(ObjId, bool)> = None;
    let (mut kills, mut furthest) = (0, 0.0_f32);
    let mut refused = 0;
    let (mut ticks, mut died) = (0, false);
    let mut buffed = false;
    let mut plain = 0;
    while kills == 0 && ticks < 90 * SECOND {
        ticks += 1;
        server.step(1).unwrap();
        assert_eq!(body.step(), BodyStage::InWorld);
        // its ground is a long way from the lodestar
        let dead = body.view().unwrap().me.dead;
        if std::mem::replace(&mut died, dead) && !dead {
            line(&server, body, there);
        }
        let view = body.view().unwrap();
        buffed |= buff.is_none_or(|b| view.me.buffs.iter().any(|o| o.id == id(&data, b)));
        for e in &view.ended {
            let (target, skill) = match e.action {
                Action::CastSkill { target, .. } if target != view.me.id => (target, true),
                Action::Attack { target }
                | Action::Shoot { target }
                | Action::WandAttack { target } => (target, false),
                _ => continue,
            };
            if e.end != End::Done {
                refused += u32::from(skill);
                continue;
            }
            plain += u32::from(!skill);
            let before = at.is_some_and(|(id, cast)| id == target && cast);
            at = Some((target, skill || before));
        }
        let before = brain.tally().kills;
        let actions = brain.step(view);
        if brain.tally().kills > before && at.is_some_and(|(_, skill)| skill) {
            kills += 1;
        }
        for a in actions.as_slice() {
            if let Action::CastSkill { target, .. } = a
                && let Some(m) = view.monsters.iter().find(|m| m.id == *target)
            {
                furthest = furthest.max(view.me.place.distance(m.place).unwrap());
                assert!(reach(&data, &view.me, a).is_some());
            }
        }
        body.act(&actions);
    }
    let me = body.view().unwrap().me.clone();
    eprintln!(
        "{class:?}: {kills} kills with a skill in {ticks} ticks, {plain} plain hits, {refused} casts refused, from {furthest:.1} m, {} buffs, {:?}\n  {}",
        me.buffs.len(),
        brain.tally(),
        learned(&data, &me)
    );
    assert!(kills > 0, "{class:?} does not kill with its skills");
    assert!(buffed, "{class:?} has not buffed itself");
    assert_eq!(furthest > 8.0, afar, "{class:?} casts from {furthest} m");
    let hand = me
        .bag
        .iter()
        .find(|b| b.part == Some(PARTS_RWEAPON))
        .unwrap();
    // (a Vagrant takes what it is given)
    if me.job != JOB_VAGRANT {
        assert_eq!(
            data.item(hand.item).unwrap().item_kind3,
            classes::weapon(class, BotIndex(index)),
            "{class:?} fights with another weapon"
        );
    }
}

#[test]
fn a_mercenary_kills_with_a_skill() {
    kills_with_a_skill(0, Class::Blade, 30, None, false);
}

#[test]
fn an_acrobat_kills_with_a_skill() {
    kills_with_a_skill(1, Class::Ranger, 30, Some("SI_ACR_SUP_BOWMASTER"), true);
}

#[test]
fn a_magician_kills_with_a_skill() {
    kills_with_a_skill(2, Class::Elementor, 30, None, true);
}

/// It buffs itself with its stick, and fights with its knuckles.
#[test]
fn an_assist_kills_with_a_skill() {
    kills_with_a_skill(3, Class::Billposter, 30, Some("SI_ASS_CHEER_HASTE"), false);
}

#[test]
fn a_vagrant_kills_with_a_skill() {
    kills_with_a_skill(4, Class::Blade, 13, None, false);
}

/// What a cast does by the bot's estimate, against the damage the server tells a player near by. (Not against the monster's HP:
/// one with much HP heals so fast that a shot a tick after another one hardly shows.)
#[test]
fn the_estimate_is_the_damage_really_done() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let derived = server.handle().derived();
    let mut near = Actor::spawn(&server, "Measurer").unwrap();
    // on a ground of small monsters: in town one that is hit walks home at once, and takes no damage on its way
    let maps = Maps::new(derived.collision.clone(), &data);
    let grounds = Grounds::build(&data, &maps, SpawnRates::default());
    let field = grounds
        .list()
        .iter()
        .find(|g| g.level == 1 && !g.aggressive);
    let at = field.expect("a ground").entry;
    let there = format!("/teleport {} {} {}", at.world.0, at.x, at.z);
    gm::line(&mut near, &there).unwrap();
    for (index, class, raise) in [
        (
            0,
            Class::Blade,
            &[("SI_VAG_ONE_CLEANHIT", 3), ("SI_VAG_ONE_BRANDISH", 5)][..],
        ),
        (
            1,
            Class::Elementor,
            &[
                ("SI_MAG_MAG_MENTALSTRIKE", 5),
                ("SI_MAG_WATER_ICEMISSILE", 5),
                // three shots at this level, each of a third
                ("SI_MAG_WATER_WATERBALL", 9),
            ],
        ),
    ] {
        let lv = 60;
        let mut a = Actor::spawn(&server, &format!("Measure{}", ["one", "two"][index])).unwrap();
        a.leave().unwrap();
        let parts = Parts::of(&server, derived.bounds.clone());
        let parts = parts.with_motions(derived.motions.clone());
        let mut body = Body::join(parts, a.account, a.character);
        settle(&server, &mut body);
        let bot = BotIndex(0);
        let job = classes::job_name(classes::first_job(class));
        line(&server, &mut body, &format!("/lv {job} {lv}"));
        line(&server, &mut body, &there);
        line(&server, &mut body, "/ud");
        let start = Start::of(&data, bot, class, 0, LAST_FIRST);
        let weapon = start.gear.iter().map(|g| data.item(g.item).unwrap());
        let weapon = weapon.max_by_key(|p| p.item_kind3 == classes::weapon(class, bot));
        let weapon = weapon.unwrap();
        line(&server, &mut body, &format!("/ci {} 1", weapon.id));
        let bag = &body.view().unwrap().me.bag;
        let new = bag.iter().find(|b| b.item == weapon.id).unwrap();
        let mut first = Actions::one(Action::Equip {
            storage_id: new.storage_id,
            part: weapon.parts,
        });
        for (skill, level) in raise {
            let skill = id(&data, skill);
            assert!(first.push(Action::RaiseSkill {
                skill,
                level: *level
            }));
        }
        body.act(&first);
        for _ in 0..60 {
            server.step(1).unwrap();
            body.step();
            body.act(&Actions::none());
        }
        // one with so much HP that it outlives all of it
        let giant = data.movers.values().filter(|m| {
            m.killable != 0 && m.flying == 0 && m.level.abs_diff(lv) <= 4 && m.add_hp > 3000
        });
        let foe = giant.max_by_key(|m| m.add_hp).expect("no giant");
        line(&server, &mut body, &format!("/cn {} 1 0", foe.id));
        let all = &body.view().unwrap().monsters;
        let target = all.iter().find(|m| m.kind == foe.id).expect("no giant").id;
        let mut read = near.log.len();
        let me = body.view().unwrap().me.clone();
        // a tick, and the damage the bot did to the monster in it
        let mut tick = |body: &mut Body| {
            server.step(1).unwrap();
            body.step();
            near.drain().unwrap();
            let told = near
                .log
                .iter()
                .skip(std::mem::replace(&mut read, near.log.len()));
            let done = told.filter(|e| e.obj_id == target.0).map(|e| match &e.msg {
                Msg::Damage(d) if d.attacker == me.id.0 => i64::from(d.damage),
                _ => 0,
            });
            done.sum::<i64>()
        };
        let who = Fighter {
            level: me.level,
            job: me.job,
            stats: me.stats,
            weapon: Some(weapon),
            left: None,
        };
        for (skill, level) in raise {
            let p = data.skill(id(&data, skill)).unwrap();
            assert_eq!(self::level(&me, p.id), *level, "{skill}");
            let add = data.add_skill(p.sub_define, *level).unwrap();
            let motions = derived.motions.as_deref();
            let (guess, _) = skills::cast_does(&data, &rules, motions, &who, foe, p, add);
            let cast = Action::CastSkill {
                skill: p.id,
                target,
            };
            let reach = reach(&data, &me, &cast).unwrap();
            let go = Action::Follow {
                target,
                range: reach,
            };
            let (mut done, mut casts) = (0, 0);
            let mut next = go;
            for _ in 0..60 * SECOND {
                body.act(&Actions::one(next));
                done += tick(&mut body);
                let ended = body.view().unwrap().ended.clone();
                let Some(e) = ended.iter().find(|e| e.action == next) else {
                    continue;
                };
                casts += u32::from(e.action == cast && e.end == End::Done);
                if casts == 5 {
                    break;
                }
                next = if e.end == End::Done { cast } else { go };
            }
            // the last shots are still on their way
            for _ in 0..30 {
                body.act(&Actions::none());
                done += tick(&mut body);
            }
            assert_eq!(casts, 5, "{skill}");
            let real = done as f32 / casts as f32;
            eprintln!("{skill} {level}: {real:.0} a cast, by the estimate {guess:.0}");
            assert!((guess / real - 1.0).abs() < 0.05, "{skill}: {real} {guess}");
        }
        body.leave();
        while !matches!(body.step(), BodyStage::Out(_)) {
            server.step(1).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// By hand: 8 minutes of game time with and without attack skills. (Without: the brain is shown none of them.)
/// `cargo nextest run --cargo-profile fasttest -p ours-bots-tests --run-ignored only -E 'test(/^skills::with_and/)' --no-capture`
fn with_and_without(class: Class) {
    for skills_on in [true, false] {
        let Some(server) = start() else { return };
        let mut bot = hunter(&server, 0, class, 30, None);
        let data = Arc::clone(&bot.shared.data);
        for _ in 0..8 * 60 * SECOND {
            server.step(1).unwrap();
            bot.body.step();
            let mut view = bot.body.view().unwrap().clone();
            if !skills_on {
                view.me.skill_points = 0;
                let hits = |s: &Skill| data.skill(s.skill).is_some_and(|p| p.evildoing < 0);
                view.me.skills.retain(|s| !hits(s));
            }
            let actions = bot.brain.step(&view);
            bot.body.act(&actions);
        }
        let t = bot.brain.tally();
        eprintln!(
            "COMPARE {class:?} skills {skills_on}: {} kills, {} casts, {} drinks, {} meals, {} rests, {} deaths",
            t.kills, t.casts, t.drinks, t.meals, t.rests, t.deaths
        );
    }
}

#[test]
#[ignore = "a comparison, by hand"]
fn with_and_without_skills_blade() {
    with_and_without(Class::Blade);
}

#[test]
#[ignore = "a comparison, by hand"]
fn with_and_without_skills_elementor() {
    with_and_without(Class::Elementor);
}

#[test]
#[ignore = "a comparison, by hand"]
fn with_and_without_skills_billposter() {
    with_and_without(Class::Billposter);
}

// ---- second jobs, made-up views ----

/// The number of a Blade or a Knight with a sword, and of one with an axe.
fn sword_and_axe() -> [u32; 2] {
    [IK3_SWD, IK3_AXE].map(|kind| {
        let mut all = 0..;
        let fits = |i: &u32| classes::weapon(Class::Knight, BotIndex(*i)) == kind;
        all.find(fits).unwrap()
    })
}

/// The best of a shop for this level and one of these jobs.
fn sold(data: &GameData, kind: u32, handed: Option<u32>, jobs: &[u32], level: u32) -> u32 {
    let fits = |p: &&ItemProp| {
        p.item_kind3 == kind
            && handed.is_none_or(|h| p.handed == h)
            && jobs.contains(&p.item_job)
            && p.limit_level1 <= level
            && p.shop_able == 1
    };
    let all = data.items.values().filter(fits);
    all.max_by_key(|p| (p.ability_max, p.id)).expect("sold").id
}

/// The weapons of the shops for bot `index` of `class` after its second job change: which item, and where it is worn (`None`: in
/// the bag).
fn weapons(data: &GameData, class: Class, index: u32, level: u32) -> Vec<(u32, Option<u32>)> {
    let arms = classes::second_arms(class, BotIndex(index));
    let jobs = [
        classes::first_job(class),
        classes::second_job(class),
        JOB_VAGRANT,
    ];
    let handed = if arms.two_handed { HD_TWO } else { HD_ONE };
    let main = sold(data, arms.main, Some(handed), &jobs, level);
    let mut all = vec![(main, Some(PARTS_RWEAPON))];
    match arms.beside {
        Beside::Nothing => {}
        Beside::Weapon => all.push((main, Some(PARTS_LWEAPON))),
        Beside::Shield => {
            let shield = sold(data, IK3_SHIELD, None, &jobs, level);
            all.push((shield, Some(PARTS_SHIELD)));
        }
    }
    if class == Class::Ranger {
        let arrows = sold(data, IK3_ARROW, None, &jobs, level);
        all.push((arrows, Some(PARTS_BULLET)));
    }
    if let Some(kind) = arms.spare {
        all.push((sold(data, kind, None, &jobs, level), None));
    }
    all
}

/// It has the second job of its class now, with the skills it had; its new points are what the server gives for the change
/// (`/npcjob`).
fn change(data: &GameData, rules: &RulesData, me: &mut Me, class: Class) {
    let job = classes::second_job(class);
    let source = SkillSource {
        skills: &data.skills,
        job_skills: &data.job_skills,
    };
    let table = init_level_skill_layout(rules, &source, n(job), n(me.level), false);
    let old = std::mem::take(&mut me.skills);
    let had = |id| old.iter().find(|s| s.skill == id).map_or(0, |s| s.level);
    let all = table.iter().filter(|s| !s.is_empty());
    me.skills = all
        .map(|s| Skill {
            skill: s.skill_id,
            level: had(s.skill_id),
        })
        .collect();
    let points = |job| sp_init_for(n(me.level), n(job));
    me.skill_points += (points(job) - points(me.job)).cast_unsigned();
    me.job = job;
}

/// What such a bot has: from [`kit::SET_LEVEL`] on its finished set, else it would ask for that. Below only its weapons.
fn outfit(data: &GameData, class: Class, index: u32, level: u32) -> Vec<BagItem> {
    let set = kit::kit(data, BotIndex(index), class, 0, level, &Finery::default());
    let set = set.iter().map(|p| (p.item, p.count, p.finish, p.part));
    let bare = weapons(data, class, index, level);
    let bare = bare.into_iter().map(|(item, part)| {
        let count = if part == Some(PARTS_BULLET) { 1000 } else { 1 };
        (item, count, Default::default(), part)
    });
    let all: Vec<_> = if level < kit::SET_LEVEL {
        bare.collect()
    } else {
        set.collect()
    };
    (1..)
        .zip(all)
        .map(|(storage_id, (item, count, finish, part))| BagItem {
            storage_id,
            item,
            count,
            worn: part.is_some(),
            part,
            finish,
        })
        .collect()
}

/// A bot with its second job and what it wears then, its points not spent.
fn second(data: &GameData, rules: &RulesData, class: Class, index: u32, level: u32) -> Me {
    let mut me = me(data, rules, class, index, level);
    change(data, rules, &mut me, class);
    me.bag = outfit(data, class, index, level);
    me
}

impl Stage {
    /// A bot with its second job that has spent its points.
    fn second(server: &TestServer, class: Class, index: u32, level: u32) -> Self {
        let mut s = Self::new(server, Maps::default(), class, index, 45);
        let motions = s.shared.motions.clone();
        let (data, rules) = (&s.shared.data, &s.shared.rules);
        let mut me = second(data, rules, class, index, level);
        spend(data, rules, motions.as_deref(), &mut me, class, index);
        me.skill_points = 0;
        s.view.me = me;
        s
    }

    fn holds(&mut self, item: u32, part: u32) {
        let bag = &mut self.view.me.bag;
        bag.retain(|b| b.part != Some(part));
        bag.push(BagItem {
            storage_id: 700 + part,
            item,
            count: 99,
            worn: true,
            part: Some(part),
            finish: Default::default(),
        });
    }

    /// The attack skills it casts at the monster in front of it, `n` hits in a row, plain ones left out. Each is taken.
    fn casts_at_foe(&mut self, n: usize) -> Vec<u32> {
        let (_, mut hit) = first_hit(self);
        let mut all = Vec::new();
        for _ in 0..n {
            match hit {
                Action::CastSkill { skill, target } if target == FOE => all.push(skill),
                Action::CastSkill { .. } => panic!("no attack: {hit:?}"),
                _ => {}
            }
            self.view.tick += 25;
            self.ends(hit, End::Done);
            hit = self.next();
            while let Action::Follow { .. } = hit {
                self.ends(hit, End::Done);
                hit = self.next();
            }
        }
        all
    }
}

#[test]
fn second_jobs_spend_their_points() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let motions = server.handle().derived().motions.clone();
    let tier = |p: &ItemProp| p.item_kind1;
    for class in Class::ALL {
        for index in sword_and_axe() {
            let arms = skills::Arms::meant(class, BotIndex(index));
            for lv in [60, 65, 75, 90, 105, 120] {
                // (each step is checked by the server's rule)
                let mut me = second(&data, &rules, class, index, lv);
                spend(&data, &rules, motions.as_deref(), &mut me, class, index);
                eprintln!(
                    "{class:?} {index} {lv}: {} left: {}",
                    me.skill_points,
                    learned(&data, &me)
                );
                for s in &me.skills {
                    let p = data.skill(s.skill).unwrap();
                    let what = format!("{class:?} {index} {lv}: {} {}", p.name, s.level);
                    if s.level > 0 {
                        assert!(tier(p) <= JTYPE_PRO, "{what} is a master's");
                    }
                    // all of its second job that it has a use for, at the pace: a skill level for four of the bot
                    let open = tier(p) == JTYPE_PRO && p.req_dis_lv <= lv;
                    let of_use = skills::use_of(&data, p, &arms);
                    if open && of_use == Some(Use::Buff) {
                        let pace = (1 + (lv - p.req_dis_lv) / 4).min(p.expert_max);
                        assert!(s.level >= pace, "{what}, not {pace}");
                    }
                }
            }
        }
    }
    let [sword, axe] = sword_and_axe();
    let spent = |me: &Me| {
        let index = BotIndex(sword);
        skills::plan(&data, &rules, motions.as_deref(), me, Class::Blade, index)
    };
    let at = |class, index, lv, skill: &str| {
        let mut me = second(&data, &rules, class, index, lv);
        spend(&data, &rules, motions.as_deref(), &mut me, class, index);
        level(&me, id(&data, skill))
    };
    for (class, index, skill, want) in [
        (
            Class::Blade,
            sword,
            "SI_BLD_DOUBLESW_SILENTSTRIKE",
            [1, 8, 10],
        ),
        (
            Class::Blade,
            axe,
            "SI_BLD_DOUBLEAX_SPRINGATTACK",
            [1, 8, 10],
        ),
        (Class::Blade, sword, "SI_BLD_DOUBLEAX_SPRINGATTACK", [0; 3]),
        (Class::Blade, sword, "SI_BLD_DOUBLE_CROSSSTRIKE", [0, 4, 10]),
        (Class::Knight, sword, "SI_KNT_TWOSW_CHARGE", [1, 8, 10]),
        (Class::Knight, axe, "SI_KNT_TWOAX_PAINDEALER", [1, 8, 10]),
        (Class::Knight, sword, "SI_KNT_SUP_RAGE", [0, 7, 10]),
        (Class::Billposter, sword, "SI_BIL_PST_ASMODEUS", [1, 8, 10]),
        (Class::Ringmaster, sword, "SI_RIN_SUP_PROTECT", [1, 8, 10]),
    ] {
        let has = [60, 90, 120].map(|lv| at(class, index, lv, skill));
        assert_eq!(has, want, "{class:?} {skill}");
    }
    // by the estimate, which does not know what that one does with MP
    let asal = at(Class::Billposter, 0, 120, "SI_BIL_PST_ASALRAALAIKUM");
    assert_eq!(asal, 0);
    // a master's skill in the table is left alone, and is in nobody's way
    let mut master = second(&data, &rules, Class::Blade, sword, 120);
    let plain = spent(&master);
    for skill in ["SI_BLD_MASTER_ONEHANDMASTER", "SI_BLD_HERO_DEFFENCE"] {
        let skill = id(&data, skill);
        master.skills.insert(0, Skill { skill, level: 0 });
    }
    assert_eq!(spent(&master), plain);
    // at 65 a Ringmaster is far from done with its buffs, at 120 it has them all as high as they go
    for class in [Class::Ringmaster, Class::FullAssist] {
        let own = [
            "SI_RIN_SUP_PROTECT",
            "SI_RIN_SUP_HOLYGUARD",
            "SI_RIN_SUP_SPIRITUREFORTUNE",
        ];
        for skill in CHEERS.map(|(c, _)| c).into_iter().chain(own) {
            let max = data.skill(id(&data, skill)).unwrap().expert_max;
            let (young, old) = (at(class, 0, 65, skill), at(class, 0, 120, skill));
            assert!(
                young > 0 && young * 3 <= max * 2,
                "{class:?} {skill}: {young}"
            );
            assert_eq!(old, max, "{class:?} {skill}");
        }
    }
}

/// Level by level to 120, through the change of the job with the points the server gives for it. It may hold what it had as a first
/// job all the time: its points go by what it is meant to have.
#[test]
fn who_grew_up_to_120_has_the_skills_of_one_that_started_there() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let motions = server.handle().derived().motions.clone();
    let motions = motions.as_deref();
    for class in Class::ALL {
        for index in sword_and_axe() {
            let mut old = me(&data, &rules, class, index, 15);
            for lv in 15..=120 {
                if lv > 15 {
                    let points = |l| sp_init_for(n(l), n(old.job));
                    old.skill_points += (points(lv) - points(lv - 1)).cast_unsigned();
                }
                old.level = lv;
                if lv < 60 {
                    old.bag = me(&data, &rules, class, index, lv).bag;
                }
                spend(&data, &rules, motions, &mut old, class, index);
                if lv == 60 {
                    change(&data, &rules, &mut old, class);
                    spend(&data, &rules, motions, &mut old, class, index);
                }
                if ![60, 61, 75, 90, 105, 120].contains(&lv) {
                    continue;
                }
                let mut new = second(&data, &rules, class, index, lv);
                spend(&data, &rules, motions, &mut new, class, index);
                assert_eq!(old.skill_points, new.skill_points, "{class:?} {lv}");
                for (a, b) in old.skills.iter().zip(&new.skills) {
                    let name = &data.skill(a.skill).unwrap().name;
                    assert_eq!(a, b, "{class:?} {lv}: {name}, started high on the right");
                }
            }
        }
    }
}

#[test]
fn what_a_skill_of_a_second_job_is_for() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let [sword, axe] = sword_and_axe();
    use Class::{Billposter, Blade, Elementor, Jester, Knight, Psykeeper, Ranger, Ringmaster};
    let (hit, buff) = (Some(Use::Strike), Some(Use::Buff));
    for (class, index, skill, want) in [
        (Blade, sword, "SI_BLD_DOUBLESW_SILENTSTRIKE", hit),
        (Blade, axe, "SI_BLD_DOUBLESW_SILENTSTRIKE", None),
        (Blade, axe, "SI_BLD_DOUBLEAX_SPRINGATTACK", hit),
        (Blade, sword, "SI_BLD_DOUBLE_CROSSSTRIKE", hit),
        // (two weapons for one hand are that too)
        (Blade, sword, "SI_VAG_ONE_BRANDISH", hit),
        (Knight, sword, "SI_KNT_TWOSW_CHARGE", hit),
        (Knight, sword, "SI_VAG_ONE_BRANDISH", None),
        (Knight, sword, "SI_MER_SHIELD_PROTECTION", None),
        (Knight, sword, "SI_KNT_SUP_RAGE", buff),
        (Ranger, sword, "SI_RAG_BOW_TRIPLESHOT", hit),
        (Ranger, sword, "SI_RAG_SUP_FASTATTACK", buff),
        (Jester, sword, "SI_JST_YOYO_CRITICALSWING", buff),
        (Psykeeper, sword, "SI_PSY_PSY_SPRITBOMB", hit),
        (Elementor, sword, "SI_ELE_FIRE_FIREBIRD", hit),
        (Billposter, sword, "SI_BIL_PST_ASMODEUS", buff),
        (Billposter, sword, "SI_BIL_PST_ASALRAALAIKUM", hit),
        (Ringmaster, sword, "SI_RIN_SUP_SPIRITUREFORTUNE", buff),
        // around the target or the bot, or all in a line
        (Blade, sword, "SI_BLD_DOUBLESW_BLADEDANCE", None),
        (Blade, sword, "SI_BLD_DOUBLE_SONICBLADE", None),
        (Knight, sword, "SI_KNT_TWOSW_EARTHDIVIDER", None),
        (Knight, sword, "SI_KNT_TWO_POWERSWING", None),
        (Ranger, sword, "SI_RAG_BOW_PIRCINGARROW", None),
        (Psykeeper, sword, "SI_PSY_PSY_MAXIMUMCRISIS", None),
        // a wall
        (Psykeeper, sword, "SI_PSY_PSY_PSYCHICWALL", None),
        // paid with penya
        (Jester, sword, "SI_JST_YOYO_HITOFPENYA", None),
        // from behind, and only for somebody unseen
        (Jester, sword, "SI_JST_YOYO_BACKSTAB", None),
        (Jester, sword, "SI_JST_YOYO_VATALSTAB", None),
        // it lasts shorter than its cooldown, and nothing else can be cast under it
        (Blade, sword, "SI_BLD_SUP_BERSERK", None),
        (Knight, sword, "SI_KNT_SUP_GUARD", None),
        // for others
        (Ringmaster, sword, "SI_RIN_HEAL_HEALRAIN", None),
    ] {
        let arms = skills::Arms::meant(class, BotIndex(index));
        let p = data.skill(id(&data, skill)).unwrap();
        assert_eq!(skills::use_of(&data, p, &arms), want, "{class:?} {skill}");
    }
}

/// By turns: the skill of its first job that does the most, and the best of its second one.
#[test]
fn blades_and_knights_cast_the_skills_of_their_second_job() {
    let Some(server) = start() else { return };
    let [sword, axe] = sword_and_axe();
    for (class, index, lv, own) in [
        (Class::Blade, sword, 120, "SI_BLD_DOUBLE_CROSSSTRIKE"),
        (Class::Knight, sword, 90, "SI_KNT_TWOSW_CHARGE"),
        (Class::Knight, axe, 90, "SI_KNT_TWOAX_PAINDEALER"),
    ] {
        let mut s = Stage::second(&server, class, index, lv).buffed();
        s.foe(12.0);
        let (own, first) = (s.id(own), s.id("SI_MER_ONE_KEENWHEEL"));
        assert_eq!(
            s.casts_at_foe(4),
            [first, own, first, own],
            "{class:?} {lv}"
        );
    }
    // where plain hits with two weapons are clearly better than its own skill, it leaves that one
    let mut s = Stage::second(&server, Class::Blade, sword, 90).buffed();
    s.foe(12.0);
    assert_eq!(s.casts_at_foe(4), [s.id("SI_MER_ONE_KEENWHEEL"); 4]);
    // (below the level of the finished sets, which it would ask for) with what it had as a Mercenary it goes on with what goes with that
    for class in [Class::Blade, Class::Knight] {
        let mut s = Stage::second(&server, class, sword, 69).buffed();
        s.view.me.bag = me(s.data(), &s.shared.rules, class, sword, 59).bag;
        // (without room for the weapons of its second job, which `brain::jobs` would ask for)
        let boots = *s.view.me.bag.last().unwrap();
        let full = (0..42).map(|i| BagItem {
            storage_id: 800 + i,
            worn: false,
            part: None,
            ..boots
        });
        s.view.me.bag.extend(full);
        assert_eq!(s.shield(), class == Class::Knight);
        let arms = skills::Arms::of(s.data(), &s.view.me, class, BotIndex(sword));
        let flurry = s.data().skill(s.id("SI_VAG_ONE_BRANDISH")).unwrap();
        let use_of = skills::use_of(s.data(), flurry, &arms);
        assert_eq!(use_of, Some(Use::Strike), "{class:?}");
        s.foe(12.0);
        let casts = s.casts_at_foe(6);
        assert!(!casts.is_empty(), "{class:?} casts nothing");
        for skill in casts {
            let p = s.data().skill(skill).unwrap();
            assert!(
                p.handed == u32::MAX || p.handed == HD_ONE,
                "{class:?}: {}",
                p.name
            );
        }
        // and a Knight's shield is good for its buffs as long as it has it
        let gone = s.id("SI_MER_SHIELD_PROTECTION");
        s.view.me.buffs.retain(|b| b.id != gone);
        s.view.monsters.clear();
        s.view.pending.clear();
        let casts = |a: &Action| matches!(a, Action::CastSkill { skill, .. } if *skill == gone);
        let again = (0..5 * SECOND).any(|_| s.look().iter().any(casts));
        assert_eq!(again, class == Class::Knight, "{class:?}");
    }
}

/// A bot may run out of posters: without one it leaves these skills alone, and does not drink for them.
#[test]
fn a_skill_with_posters_is_cast_only_with_posters() {
    let Some(server) = start() else { return };
    for (class, poster, skill) in [
        (
            Class::Ringmaster,
            "II_WEA_SEC_RIN_CHARM",
            "SI_RIN_SUP_SPIRITUREFORTUNE",
        ),
        (
            Class::Billposter,
            "II_WEA_SEC_BIL_CHARM",
            "SI_BIL_PST_ASMODEUS",
        ),
    ] {
        for posters in [false, true] {
            let mut s = Stage::second(&server, class, 0, 90).buffed();
            let skill = s.id(skill);
            s.view.me.buffs.retain(|b| b.id != skill);
            if posters {
                let poster = s.id(poster);
                s.holds(poster, PARTS_BULLET);
            }
            let cast = Action::CastSkill {
                skill,
                target: s.view.me.id,
            };
            let asked = s.within(30 * SECOND);
            assert_eq!(asked, posters.then_some(cast), "{class:?}");
            // with too little MP for it, and nothing else to drink for
            let heal = s.id("SI_ASS_HEAL_HEALING");
            s.view.me.skills.retain(|o| o.skill != heal);
            s.view.pending.clear();
            s.view.me.mp = Gauge { now: 10, max: 1000 };
            let item = s.id("II_GEN_REF_REF_FIRST");
            s.view.me.bag.push(BagItem {
                storage_id: 901,
                item,
                count: 9,
                worn: false,
                part: None,
                finish: Default::default(),
            });
            let drinks = |a: &Action| matches!(a, Action::UseItem { .. });
            let drank = (0..5 * SECOND).any(|_| s.look().iter().any(drinks));
            assert_eq!(drank, posters, "{class:?}");
        }
    }
    // the stick comes out as soon as there is MP for the buffs that it is for, whatever the poster's would cost
    let mut s = Stage::second(&server, Class::Billposter, 0, 90).buffed();
    let missing = CHEERS.map(|(c, _)| s.id(c));
    let asmodeus = s.id("SI_BIL_PST_ASMODEUS");
    let gone = |id| missing.contains(&id) || id == asmodeus;
    s.view.me.buffs.retain(|b| !gone(b.id));
    let costs = missing.map(|skill| {
        let p = s.data().skill(skill).unwrap();
        let level = level(&s.view.me, skill);
        s.data().add_skill(p.sub_define, level).unwrap().req_mp
    });
    let now = costs.iter().sum();
    s.view.me.mp = Gauge { now, max: 10 * now };
    assert!(matches!(s.next(), Action::Equip { .. }));
    // An attack with one. (No bot learns that skill by itself: its estimate does not know that it does more the more MP there
    // is, and that it takes all of it.)
    for posters in [false, true] {
        let mut s = Stage::second(&server, Class::Billposter, 0, 120).buffed();
        let skill = s.id("SI_BIL_PST_ASALRAALAIKUM");
        s.view.me.skills.retain(|o| {
            let p = s.shared.data.skill(o.skill).unwrap();
            o.skill == skill || p.evildoing > 0
        });
        let has = s.view.me.skills.iter_mut().find(|o| o.skill == skill);
        has.unwrap().level = 10;
        if posters {
            let poster = s.id("II_WEA_SEC_BIL_CHARM");
            s.holds(poster, PARTS_BULLET);
        }
        s.foe(1.0);
        assert_eq!(s.casts_at_foe(8).contains(&skill), posters);
    }
}

#[test]
fn second_jobs_keep_their_own_buffs_up() {
    let Some(server) = start() else { return };
    let cheers = CHEERS.map(|(c, _)| c).to_vec();
    let with = |all: &[&'static str]| [cheers.clone(), all.to_vec()].concat();
    let bow = ["SI_ACR_SUP_BOWMASTER", "SI_ACR_YOYO_ABSOLUTEBLOCK"];
    let yoyo = ["SI_ACR_SUP_YOYOMASTER", "SI_ACR_YOYO_ABSOLUTEBLOCK"];
    for (class, lv, poster, want) in [
        (
            Class::Ringmaster,
            75,
            Some("II_WEA_SEC_RIN_CHARM"),
            with(&[
                "SI_RIN_SUP_PROTECT",
                "SI_RIN_SUP_HOLYGUARD",
                "SI_RIN_SUP_SPIRITUREFORTUNE",
            ]),
        ),
        (
            Class::Ringmaster,
            120,
            None,
            with(&["SI_RIN_SUP_PROTECT", "SI_RIN_SUP_HOLYGUARD"]),
        ),
        (
            Class::Ranger,
            75,
            None,
            [&bow[..], &["SI_RAG_SUP_FASTATTACK", "SI_RAG_SUP_NATURE"]].concat(),
        ),
        // one of the three enchantments, as each ends the others
        (
            Class::Jester,
            60,
            None,
            [&yoyo[..], &["SI_JST_SUP_BLEEDING"]].concat(),
        ),
        (
            Class::Jester,
            75,
            None,
            [
                &yoyo[..],
                &["SI_JST_SUP_ABSORB", "SI_JST_YOYO_CRITICALSWING"],
            ]
            .concat(),
        ),
        (Class::Psykeeper, 75, None, vec!["SI_PSY_NLG_CRUCIOSPELL"]),
        // of each element
        (
            Class::Elementor,
            75,
            None,
            vec![
                "SI_ELE_FIRE_FIREMASTER",
                "SI_ELE_WATER_WATERMASTER",
                "SI_ELE_ELECTRICITY_LIGHTINGMASTER",
                "SI_ELE_WIND_WINDMASTER",
                "SI_ELE_EARTH_EARTHMASTER",
            ],
        ),
    ] {
        let mut s = Stage::second(&server, class, 0, lv);
        if let Some(poster) = poster {
            let poster = s.id(poster);
            s.holds(poster, PARTS_BULLET);
        }
        let mut want: Vec<u32> = want.iter().map(|d| s.id(d)).collect();
        let mut on = Vec::new();
        while let Some(a) = s.within(25 * SECOND) {
            on.push(s.casts(a, 600 * SECOND));
            assert!(on.len() <= want.len(), "{class:?} {lv}: one too many");
        }
        // one runs out
        let last = on.last().copied().unwrap();
        s.view.me.buffs.retain(|b| b.id != last);
        let again = s.next();
        assert_eq!(s.casts(again, 600 * SECOND), last, "{class:?} {lv}");
        on.sort_unstable();
        want.sort_unstable();
        assert_eq!(on, want, "{class:?} {lv}");
    }
}

/// Every second swing hits with both hands, the left one for three quarters. A skill hits with the right one.
#[test]
fn a_second_weapon_counts() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let [sword, _] = sword_and_axe();
    let held = weapons(&data, Class::Blade, sword, 90);
    let weapon = data.item(held[0].0);
    let does = |left, skill| {
        let who = Fighter {
            level: 90,
            job: classes::second_job(Class::Blade),
            stats: Stats {
                str: 120,
                sta: 50,
                dex: 50,
                int: 15,
            },
            weapon,
            left,
        };
        damage::average(&rules, &who, &MoverProp::default(), skill)
    };
    let more = does(weapon, None) / does(None, None);
    assert!((more - 1.375).abs() < 0.02, "{more}");
    let p = data.skill(id(&data, "SI_BLD_DOUBLE_CROSSSTRIKE")).unwrap();
    let skill = Some((p, data.add_skill(p.sub_define, 5).unwrap()));
    assert_eq!(does(weapon, skill), does(None, skill));
}

// ---- second jobs, on the server ----

/// A bot with its second job on the server: undying, with its weapons in its hands and its points spent as [`skills::plan`] has it.
struct Second {
    body: Body,
    class: Class,
    index: u32,
    character: CharacterId,
}

impl Second {
    fn new(server: &TestServer, name: &str, class: Class, index: u32, level: u32) -> Self {
        let data = server.handle().data();
        let derived = server.handle().derived();
        let mut a = Actor::spawn(server, name).unwrap();
        a.leave().unwrap();
        let parts = Parts::of(server, derived.bounds.clone());
        let parts = parts.with_motions(derived.motions.clone());
        let mut body = Body::join(parts, a.account, a.character);
        settle(server, &mut body);
        let job = classes::job_name(classes::second_job(class));
        line(server, &mut body, &format!("/lv {job} {level}"));
        line(server, &mut body, "/ud");
        let mut s = Self {
            body,
            class,
            index,
            character: a.character,
        };
        // the sword of a new character would stay in the right hand
        let on = s.me().bag.iter().filter(|b| b.worn);
        let on: Vec<u32> = on.map(|b| b.storage_id).collect();
        for storage_id in on {
            assert_eq!(s.does(server, Action::TakeOff { storage_id }), End::Done);
        }
        for (item, part) in weapons(&data, class, index, level) {
            s.gets(server, item, 1, part);
        }
        s.learn(server);
        s
    }

    fn me(&self) -> &Me {
        &self.body.view().unwrap().me
    }

    fn tick(&mut self, server: &TestServer, actions: &Actions) -> Vec<Ended> {
        self.body.act(actions);
        server.step(1).unwrap();
        self.body.step();
        self.body.view().unwrap().ended.clone()
    }

    /// Does `action`, for a minute at most.
    fn does(&mut self, server: &TestServer, action: Action) -> End {
        let mut next = Actions::one(action);
        for _ in 0..60 * SECOND {
            let ended = self.tick(server, &std::mem::replace(&mut next, Actions::none()));
            if let Some(e) = ended.iter().find(|e| e.action == action) {
                return e.end;
            }
        }
        panic!("{action:?} does not end");
    }

    /// Is given an item, and puts it on `part`.
    fn gets(&mut self, server: &TestServer, item: u32, count: u32, part: Option<u32>) {
        line(server, &mut self.body, &format!("/ci {item} {count}"));
        let Some(part) = part else { return };
        assert_eq!(
            goes_to(&server.handle().data(), self.me(), item),
            Some(part)
        );
        let mut bag = self.me().bag.iter();
        let storage_id = bag.find(|b| b.item == item && !b.worn).unwrap().storage_id;
        let end = self.does(server, Action::Equip { storage_id, part });
        assert_eq!(end, End::Done, "{item} on {part}");
    }

    /// Spends its points: the server has to take the whole plan.
    fn learn(&mut self, server: &TestServer) {
        let data = server.handle().data();
        let rules = RulesData::from_game_data(&data);
        let motions = server.handle().derived().motions.clone();
        let index = BotIndex(self.index);
        let motions = motions.as_deref();
        let plan = skills::plan(&data, &rules, motions, self.me(), self.class, index);
        for (skill, level) in plan {
            let end = self.does(server, Action::RaiseSkill { skill, level });
            let name = &data.skill(skill).unwrap().name;
            assert_eq!(end, End::Done, "{:?}: {name} to {level}", self.class);
        }
    }

    /// Hunts by itself on a ground of about the level `near`, until `done` with what it has done so far or for `seconds`.
    fn hunts(
        &mut self,
        server: &TestServer,
        near: u32,
        seconds: u64,
        done: impl Fn(&Hunt) -> bool,
    ) -> Hunt {
        let data = server.handle().data();
        let derived = server.handle().derived();
        let maps = Maps::new(derived.collision.clone(), &data);
        let grounds = Grounds::build(&data, &maps, SpawnRates::default());
        let mut list = grounds.list().iter().filter(|g| g.level == near);
        let at = list.next().expect("a ground").entry;
        let shared = Shared::new(Arc::clone(&data), maps, grounds);
        let shared = Arc::new(shared.with_motions(derived.motions.clone()));
        let who = Identity {
            index: BotIndex(self.index),
            name: String::new(),
            sex: 0,
            personality: Personality::Casual,
            class: self.class,
        };
        let mut brain = Hunter::new(shared, &who, self.character);
        let there = format!("/teleport {} {} {}", at.world.0, at.x, at.z);
        line(server, &mut self.body, &there);
        let mut hunt = Hunt::default();
        let mut last = None;
        let mut actions = Actions::none();
        for tick in 0..seconds * SECOND {
            // (what it eats and drinks is another piece)
            if tick % 30 == 0 {
                self.body.run_line("/heal");
                let _ = self.body.take_line_ends();
            }
            for e in self.tick(server, &actions) {
                let (skill, target) = match e.action {
                    Action::CastSkill { skill, target } => (Some(skill), target),
                    Action::Attack { target } => (None, target),
                    _ => continue,
                };
                let cast = skill.map(|s| data.skill(s).unwrap());
                match (cast, e.end) {
                    (Some(p), End::Done) => hunt.casts.push(p.id),
                    (Some(p), _) => hunt.refused.push(p.id),
                    _ => {}
                }
                if e.end == End::Done && target != self.me().id {
                    last = Some(cast.is_some_and(|p| p.item_kind1 == JTYPE_PRO));
                }
            }
            let before = brain.tally().kills;
            actions = brain.step(self.body.view().unwrap());
            if brain.tally().kills > before {
                hunt.kills.push(tick);
                hunt.own_kills += u32::from(last == Some(true));
            }
            if done(&hunt) {
                break;
            }
        }
        hunt
    }
}

/// What a bot has done in a hunt.
#[derive(Debug, Default)]
struct Hunt {
    /// The ticks of its kills, and how many of them ended with a skill of its second job.
    kills: Vec<u64>,
    own_kills: u32,
    casts: Vec<u32>,
    refused: Vec<u32>,
}

/// It fights by itself, with the skills of its second job too: a monster dies by one.
fn kills_with_its_second_job(class: Class, near: u32) {
    let Some(server) = start() else { return };
    let [sword, _] = sword_and_axe();
    let mut bot = Second::new(&server, "Grownup", class, sword, near + 1);
    let hunt = bot.hunts(&server, near, 300, |h| h.own_kills > 0);
    eprintln!("{class:?}: {hunt:?}");
    assert!(hunt.own_kills > 0, "{class:?}: {hunt:?}");
}

#[test]
fn a_blade_kills_with_a_skill_for_two_weapons() {
    kills_with_its_second_job(Class::Blade, 110);
}

#[test]
fn a_knight_kills_with_a_skill_for_both_hands() {
    kills_with_its_second_job(Class::Knight, 70);
}

/// In the old line the server dropped everything a bot asked for after this buff, and nobody knew why.
#[test]
fn a_billposter_fights_on_after_asmodeus() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let asmodeus = id(&data, "SI_BIL_PST_ASMODEUS");
    let mut bot = Second::new(&server, "Poster", Class::Billposter, 0, 66);
    bot.gets(
        &server,
        id(&data, "II_WEA_SEC_BIL_CHARM"),
        99,
        Some(PARTS_BULLET),
    );
    let buffed = |h: &Hunt| h.casts.iter().filter(|s| **s == asmodeus).count();
    let hunt = bot.hunts(&server, 65, 400, |h| buffed(h) >= 2 && h.kills.len() >= 6);
    eprintln!("{hunt:?}");
    assert!(buffed(&hunt) >= 2 && hunt.kills.len() >= 6, "{hunt:?}");
}

/// By hand: what mages from 60 on spend on drinks and earn. First by the data: the two skills that come by turns against a monster of
/// their level, and what the monsters on the grounds up to three levels below it drop (penya and the items of the table, sold; the gear
/// they drop by kind is not in it). Then a hunt on the server, eight minutes from the first drink on, with its set and the best drinks of the shops.
/// `cargo nextest run --workspace --cargo-profile fasttest --run-ignored only -E 'test(/^skills::what_a_mage/)' --no-capture`
#[test]
#[ignore = "a measurement, by hand"]
fn what_a_mage_spends_and_earns() {
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let motions = server.handle().derived().motions.clone();
    // what a shop pays for one, if a bot like `me` sells it at all
    let sold = |me: &Me, class, item: u32| {
        let mut me = me.clone();
        me.bag.retain(|b| b.worn);
        me.bag.push(BagItem {
            storage_id: 900,
            item,
            count: 1,
            worn: false,
            part: None,
            finish: Default::default(),
        });
        let who = Who {
            data: &data,
            rules: &rules,
            me: &me,
            sex: 0,
            class,
            index: BotIndex(0),
        };
        let sells = who.sells(&[], &[]).iter().any(|b| b.storage_id == 900);
        let price = data.item(item).and_then(price).filter(|_| sells);
        price.map_or(0, |p| (p / 4).max(1))
    };
    let derived = server.handle().derived();
    let maps = Maps::new(derived.collision.clone(), &data);
    let grounds = Grounds::build(&data, &maps, SpawnRates::default());
    for class in [Class::Psykeeper, Class::Elementor] {
        for level in [60, 75, 90, 105, 120] {
            let mut s = Stage::second(&server, class, 0, level).buffed();
            s.foe(12.0);
            let foe = data.mover(s.view.monsters[0].kind).unwrap();
            let mut casts = s.casts_at_foe(6);
            casts.sort_unstable();
            casts.dedup();
            let me = &s.view.me;
            let hand = me.bag.iter().find(|b| b.part == Some(PARTS_RWEAPON));
            let who = Fighter {
                level,
                job: me.job,
                stats: me.stats,
                weapon: hand.and_then(|b| data.item(b.item)),
                left: None,
            };
            let all: Vec<String> = casts
                .iter()
                .map(|id| {
                    let p = data.skill(*id).unwrap();
                    let add = data.add_skill(p.sub_define, self::level(me, *id)).unwrap();
                    let motions = motions.as_deref();
                    let (damage, ticks) =
                        skills::cast_does(&data, &rules, motions, &who, foe, p, add);
                    format!(
                        "{} {} MP {ticks} ticks {damage:.0} damage",
                        p.name, add.req_mp
                    )
                })
                .collect();
            let near = grounds.list().iter();
            let near = near.filter(|g| (level - 3..=level).contains(&g.level));
            let foes: HashSet<u32> = near.map(|g| g.monster).collect();
            let (mut hp, mut penya, mut loot, mut rare) = (0.0, 0.0, 0.0, 0.0);
            for foe in foes.iter().filter_map(|m| data.mover(*m)) {
                hp += f64::from(foe.add_hp);
                for d in &foe.ex.drops.items {
                    if d.dtype == DropType::Seed {
                        penya += f64::from(d.number + d.number2) / 2.0;
                    } else {
                        let most = if d.number == u32::MAX {
                            1
                        } else {
                            d.number.max(1)
                        };
                        let chance = (f64::from(d.probability) / 3e9).min(1.0);
                        let pays = sold(me, class, d.item);
                        *(if pays < 10_000 { &mut loot } else { &mut rare }) +=
                            chance * f64::from(most + 1) / 2.0 * f64::from(pays);
                    }
                }
            }
            let n = foes.len() as f64;
            eprintln!(
                "DATA {class:?} {level}: {}; {n} kinds of monsters, on average {:.0} HP, {:.0} penya, loot {:.0} (and {:.0} for what is worth over 10,000 and drops hardly ever)",
                all.join(", "),
                hp / n,
                penya / n,
                loot / n,
                rare / n
            );
        }
    }
    let (class, level) = (Class::Psykeeper, 90);
    let mut bot = Second::new(&server, "Thirsty", class, 0, level);
    let set = kit::kit(&data, BotIndex(0), class, 0, level, &Finery::default());
    for p in &set {
        assert_eq!(bot.does(&server, p.gift()), End::Done, "{p:?}");
        let new = |b: &&BagItem| p.is(b) && !b.worn;
        let storage_id = bot.me().bag.iter().find(new).unwrap().storage_id;
        if let Some(part) = p.part {
            let end = bot.does(&server, Action::Equip { storage_id, part });
            assert_eq!(end, End::Done, "{p:?}");
        }
    }
    let drink = id(&data, "II_GEN_REF_REF_FIFTH");
    for _ in 0..9 {
        line(&server, &mut bot.body, &format!("/ci {drink} 99"));
    }
    let near = grounds.list().iter().filter(|g| g.level < level);
    let ground = near.max_by_key(|g| (g.level, g.room)).unwrap().clone();
    let shared = Shared::new(Arc::clone(&data), maps, grounds);
    let shared = Arc::new(shared.with_motions(derived.motions.clone()));
    let who = Identity {
        index: BotIndex(0),
        name: String::new(),
        sex: 0,
        personality: Personality::Casual,
        class,
    };
    let mut brain = Hunter::new(shared, &who, bot.character);
    let at = ground.entry;
    let there = format!("/teleport {} {} {}", at.world.0, at.x, at.z);
    line(&server, &mut bot.body, &there);
    // from the first drink on: MP spent on casts, given by drinks, come back by themselves
    let (mut spent, mut drunk, mut back) = (0, 0, 0);
    let (mut casts, mut lowest) = (0, i32::MAX);
    let mut from: Option<(u64, Me, Tally)> = None;
    let mut actions = Actions::none();
    for tick in 0..20 * 60 * SECOND {
        let before = bot.me().mp.now;
        let ended = bot.tick(&server, &actions);
        let sips = |a: &Action| matches!(a, Action::UseItem { .. });
        if from.is_some() {
            let mut paid = 0;
            for e in ended.iter().filter(|e| e.end == End::Done) {
                if let Action::CastSkill { skill, .. } = e.action {
                    let p = data.skill(skill).unwrap();
                    let add = data.add_skill(p.sub_define, self::level(bot.me(), skill));
                    paid += add.unwrap().req_mp.max(0);
                    casts += 1;
                }
            }
            spent += paid;
            let more = bot.me().mp.now - before;
            if more > 0 {
                let sip = ended.iter().any(|e| sips(&e.action))
                    || bot.body.view().unwrap().pending.iter().any(sips);
                *(if sip { &mut drunk } else { &mut back }) += more;
            }
            lowest = lowest.min(bot.me().mp.now);
        }
        actions = brain.step(bot.body.view().unwrap());
        if from.is_none() && brain.tally().drinks > 0 {
            from = Some((tick, bot.me().clone(), brain.tally().clone()));
        }
        if from.as_ref().is_some_and(|f| tick >= f.0 + 8 * 60 * SECOND) {
            break;
        }
    }
    let (begun, then, t) = from.expect("it never drank");
    let (now, me) = (brain.tally(), bot.me());
    let had = |of: &Me, item| {
        let same = of.bag.iter().filter(|b| b.item == item);
        same.map(|b| b.count).sum::<u32>()
    };
    let items: HashSet<u32> = me.bag.iter().map(|b| b.item).collect();
    let loot: u32 = items
        .into_iter()
        .filter(|i| *i != drink)
        .map(|i| had(me, i).saturating_sub(had(&then, i)) * sold(me, class, i))
        .sum();
    let a_minute = |n: f64| n / 8.0;
    let drinks = now.drinks - t.drinks;
    eprintln!(
        "HUNT {class:?} {level} on {} of {}, {} MP, first drink after {} s with {} MP, never below {lowest} MP",
        ground.name,
        ground.level,
        me.mp.max,
        begun / SECOND,
        then.mp.now
    );
    eprintln!(
        "HUNT a minute: {:.1} casts, {:.1} kills, {:.0} MP spent, {:.0} drunk, {:.0} back by themselves, {:.1} drinks for {:.0} penya; {:.0} penya found, loot worth {:.0}",
        a_minute(f64::from(casts)),
        a_minute(f64::from(now.kills - t.kills)),
        a_minute(f64::from(spent)),
        a_minute(f64::from(drunk)),
        a_minute(f64::from(back)),
        a_minute(f64::from(drinks)),
        a_minute(f64::from(drinks)) * f64::from(data.item(drink).and_then(price).unwrap()),
        a_minute(f64::from(me.gold) - f64::from(then.gold)),
        a_minute(f64::from(loot)),
    );
}

/// Swings with two weapons and with one for both hands: the damage and the time are as the bot thinks before it has measured
/// them.
#[test]
fn a_swing_of_a_second_job_is_judged_right() {
    const SWINGS: u32 = 32;
    let Some(server) = start() else { return };
    let data = server.handle().data();
    let rules = RulesData::from_game_data(&data);
    let [sword, _] = sword_and_axe();
    let mut near = Actor::spawn(&server, "Measurer").unwrap();
    for (name, class, ticks) in [("Dual", Class::Blade, 10.0), ("Both", Class::Knight, 15.0)] {
        let lv = 60;
        let mut bot = Second::new(&server, name, class, sword, lv);
        // on a field of small monsters, one that outlives all of it
        let maps = Maps::new(server.handle().derived().collision.clone(), &data);
        let grounds = Grounds::build(&data, &maps, SpawnRates::default());
        let small = |g: &&Ground| g.level == 1 && !g.aggressive;
        let at = grounds.list().iter().find(small).unwrap().entry;
        let there = format!("/teleport {} {} {}", at.world.0, at.x, at.z);
        gm::line(&mut near, &there).unwrap();
        line(&server, &mut bot.body, &there);
        let giant = data.movers.values().filter(|m| {
            m.killable != 0 && m.flying == 0 && m.level.abs_diff(lv) <= 4 && m.add_hp > 3000
        });
        let foe = giant.max_by_key(|m| m.add_hp).unwrap();
        line(&server, &mut bot.body, &format!("/cn {} 1 0", foe.id));
        let all = &bot.body.view().unwrap().monsters;
        let target = all.iter().find(|m| m.kind == foe.id).unwrap().id;
        let me = bot.me().clone();
        let on = |part| {
            let worn = me.bag.iter().find(|b| b.part == Some(part))?;
            data.item(worn.item)
        };
        let who = Fighter {
            level: me.level,
            job: me.job,
            stats: me.stats,
            weapon: on(PARTS_RWEAPON),
            left: on(PARTS_LWEAPON),
        };
        let guess = damage::average(&rules, &who, foe, None);
        let hit = Action::Attack { target };
        assert_eq!(
            bot.does(&server, Action::Follow { target, range: 0.0 }),
            End::Done
        );
        let (mut first, mut last, mut hits, mut damage) = (0, 0, 0, 0);
        let mut read = near.log.len();
        for tick in 0..60 * SECOND {
            let ended = bot.tick(&server, &Actions::one(hit));
            near.drain().unwrap();
            for e in near
                .log
                .iter()
                .skip(std::mem::replace(&mut read, near.log.len()))
            {
                match &e.msg {
                    Msg::Damage(d) if e.obj_id == target.0 && d.attacker == me.id.0 => {
                        damage += i64::from(d.damage);
                    }
                    _ => {}
                }
            }
            if ended.iter().any(|e| e.action == hit && e.end == End::Done) {
                hits += 1;
                last = tick;
                if hits == 1 {
                    first = tick;
                }
                // whole combos of four
                if hits == SWINGS {
                    break;
                }
            }
        }
        assert_eq!(hits, SWINGS, "{class:?}");
        let real = damage as f32 / hits as f32;
        let took = (last - first) as f32 / (hits - 1) as f32;
        eprintln!("{class:?}: {real:.0} a swing in {took:.1} ticks, by the estimate {guess:.0}");
        // (over 160 swings a Blade does 5 % less and a Knight 9 % more; these are few, with blocks and critical hits)
        assert!(
            (guess / real - 1.0).abs() < 0.2,
            "{class:?}: {real} {guess}"
        );
        assert!((took / ticks - 1.0).abs() < 0.1, "{class:?}: {took} ticks");
    }
}
