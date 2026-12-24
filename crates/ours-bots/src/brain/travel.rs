//! Behaviour: go to another continent when this one has no ground for it, and get to a ground there is no way to (#184).
//!
//! **None, or full.** A bot leaves its continent when that has no ground at all for the levels it hunts by itself
//! ([`super::Habits::takes`], not widened: the rule by which the host gives it a home, too). Grounds that are only full are
//! [`super::hunt`]'s matter: it takes easier ones, or asks again. Only when that has found nothing for [`FULL`] the bot leaves
//! all the same, and then it stays away from there for [`NOT_BACK`]. It never leaves without a ground with room to go to.
//!
//! **The journey.** Its place on the far ground is taken first. Then:
//!
//! 1. A Blinkwing that a shop sells leads to that continent, and the bot can pay it beside its food: [`super::supplies`] buys
//!    one on a trip to town ([`Mind::errand`]), which ends there. The bot uses it at once, and walks on from where it lands.
//! 2. No shop sells one, or it is too dear: the server puts the bot on the ground.
//!
//! **No way.** The server also puts it on a ground of its own continent when it found no way to [`LOST`] of them in a row, or to
//! the only ones there are.
//!
//! **Before players.** The server never takes a bot out of a fight that a real player sees. With one in sight the bot stands
//! still for a while first ([`WATCHED`]); if it is in a fight even then, it gives up and tries later.
//!
//! The home that the host gave the bot does not matter here: it only leaves where no ground suits it, so its home there does not
//! suit it either, and the host gives it another one at its next login.

use super::gear::Who;
use super::hunt::DEATHS;
use super::supplies::{held, wing_ticks};
use super::{Behaviour, Mind, SECOND};
use crate::types::{Action, Actions, Place, View};
use crate::world::grounds::{Far, Grounds, Want};
use crate::world::shops::{Shops, price};
use flyff_common::defs::itemkind::{IK2_BLINKWING, IK3_TOWNBLINKWING};
use flyff_data::GameData;
use flyff_rules::consts::NULL_ID;

/// How often it looks whether it has to go.
const LOOK: u64 = 10 * SECOND;
/// Without any ground for this long, though there are some that would do: it leaves all the same, and does not come back to that
/// continent for so long.
pub const FULL: u64 = 180 * SECOND;
pub const NOT_BACK: u64 = 30 * 60 * SECOND;
/// The least time between two journeys, also after one that failed.
pub const BETWEEN: u64 = 120 * SECOND;
/// So many grounds in a row that it found no way to.
pub const LOST: usize = 3;
/// It waits this long for a real player to go before the server puts it anywhere.
pub const WATCHED: u64 = 20 * SECOND;
/// A journey takes at most this long.
const LONGEST: u64 = 180 * SECOND;
/// This near to where a Blinkwing leads it has landed, and this near to where it was to be put it is there, metres.
const LANDED_M: f32 = 60.0;
const THERE_M: f32 = 5.0;
/// From one try of a teleport to the next, and how many there are.
const TRY_AGAIN: u64 = SECOND;
const TRIES: u32 = 3;

/// How a bot got to grounds that were too far to walk to, since it logged in, for logs and tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// By a Blinkwing.
    pub wings: u32,
    /// Moved by the server, as no shop sells a Blinkwing there, or it did not get or could not use it.
    pub no_wing: u32,
    /// Moved by the server, as it could not pay the Blinkwing beside its food.
    pub no_penya: u32,
    /// Moved by the server, as it found no way.
    pub no_way: u32,
    /// Times it waited with that because a real player was there.
    pub watched: u32,
    /// Journeys that came to nothing.
    pub failed: u32,
}

/// A Blinkwing to a fixed place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wing {
    /// Which (`ItemProp` id).
    pub item: u32,
    /// Where it leads.
    pub to: Place,
    /// What it costs.
    pub cost: u32,
}

/// The Blinkwings to a fixed place in the world of `at` that the shops there sell and a bot of `level` may use.
pub fn wings(data: &GameData, shops: &Shops, at: Place, level: u32) -> Vec<Wing> {
    let stock = shops.stock(at).iter().filter_map(|i| data.item(*i));
    stock
        .filter(|p| {
            p.item_kind2 == IK2_BLINKWING
                && p.item_kind3 != IK3_TOWNBLINKWING
                // the server reads its goal from these fields
                && p.weapon_type == at.world.0
                && (p.limit_level1 == NULL_ID || p.limit_level1 <= level)
        })
        .filter_map(|p| {
            let [x, _, z, _] = p.item_atk_order;
            Some(Wing {
                item: p.id,
                to: Place {
                    x: x as f32,
                    z: z as f32,
                    ..at
                },
                cost: price(p)?,
            })
        })
        .collect()
}

/// Why the server moves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Unsold,
    Poor,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    /// [`super::supplies`] buys this Blinkwing.
    Buy(Wing),
    /// It has one in its bag, and uses it.
    Use(Wing),
    /// It uses it, until then at the latest.
    Fly(Wing, u64),
    /// The server puts it at `to`.
    Put {
        why: Why,
        to: Place,
        asked: Option<u64>,
        tries: u32,
        /// A real player sees it since then.
        seen: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug)]
struct Journey {
    ground: usize,
    begun: u64,
    /// How often it had died before.
    deaths: u32,
    /// The continent it leaves because it is full.
    full: Option<u8>,
    doing: Doing,
}

enum Step {
    Go(Actions),
    There,
    Failed,
}

/// See the module.
#[derive(Default)]
pub struct Travel {
    journey: Option<Journey>,
    look_at: u64,
    /// No journey to another continent before this.
    not_before: u64,
    /// A continent that was full, and until when it does not go back there.
    not_back: Option<(u8, u64)>,
}

/// A ground for the levels it hunts by itself.
fn want(view: &View, mind: &Mind) -> Want {
    let now = view.tick;
    let (level, habits) = (view.me.level, &mind.habits);
    Want {
        from: view.me.place,
        level,
        likes: level.saturating_add_signed(habits.likes).max(1),
        takes: habits.takes(level),
        bold: habits.bold,
        at: mind.ground,
        skip: {
            let deadly = mind.deadly.iter().filter(|(_, until)| *until > now);
            deadly.map(|(i, _)| *i).collect()
        },
    }
}

impl Travel {
    /// Whether it has to go now, and where. Its place there is taken.
    fn due(&mut self, view: &View, mind: &mut Mind) -> Option<Journey> {
        let now = view.tick;
        if mind.killer.is_some_and(|(_, n)| n >= DEATHS) {
            // `hunt` leaves that ground out first
            return None;
        }
        let shared = std::sync::Arc::clone(&mind.shared);
        let grounds = &shared.grounds;
        let want = want(view, mind);
        let here = grounds.continent(view.me.place);
        // (after a death it may stand on another continent than its ground)
        let own = mind.ground.and_then(|i| Some((i, grounds.get(i)?)));
        if own.is_some_and(|(i, g)| grounds.suits(i, &want) && grounds.continent(g.entry) == here) {
            return None;
        }
        let deaths = mind.tally.deaths;
        let journey = |ground, full, doing| Journey {
            ground,
            begun: now,
            deaths,
            full,
            doing,
        };
        let some_here = grounds.any(&want);
        let waited = mind
            .no_ground
            .is_some_and(|since| now.saturating_sub(since) >= FULL);
        if (!some_here || waited) && now >= self.not_before {
            let wings = wings(&shared.data, &shared.shops, view.me.place, view.me.level);
            let landings: Vec<Place> = wings.iter().map(|w| w.to).collect();
            let closed = self.not_back.filter(|(_, until)| now < *until);
            let closed = closed.map(|(c, _)| c);
            let far = mind.reserve(now, |grounds, crowd| {
                let far = grounds.pick_far(&want, &landings, closed, crowd);
                far.map(|f| (f.ground, f))
            });
            if let Some(Far { ground, landing }) = far {
                let full = some_here.then_some(here);
                let who = Who::of(&shared, mind, view);
                let doing = match landing.and_then(|n| wings.get(n)) {
                    Some(w) if held(&who, w.item) > 0 => Doing::Use(*w),
                    Some(w) if who.pays_beside_food(w.cost, shared.shops.stock(want.from)) => {
                        Doing::Buy(*w)
                    }
                    Some(_) => self.put(mind, ground, Why::Poor),
                    None => self.put(mind, ground, Why::Unsold),
                };
                return Some(journey(ground, full, doing));
            }
        }
        // no way to those that are here
        mind.lost.retain(|i| {
            grounds
                .get(*i)
                .is_some_and(|g| grounds.continent(g.entry) == here)
        });
        let lost = mind.lost.len();
        if lost >= LOST || lost > 0 && mind.no_ground.is_some() {
            let tried = mind.lost.clone();
            let ground = mind.reserve(now, |grounds: &Grounds, crowd| {
                let open = tried.iter().filter(|i| grounds.has_room(**i, None, crowd));
                let off = |i: &&usize| grounds.get(**i).map(|g| g.level.abs_diff(want.likes));
                open.min_by_key(off).map(|i| (*i, *i))
            })?;
            let doing = self.put(mind, ground, Why::Blocked);
            return Some(journey(ground, None, doing));
        }
        None
    }

    fn put(&self, mind: &Mind, ground: usize, why: Why) -> Doing {
        let shared = &mind.shared;
        let to = shared.grounds.arrival(&shared.maps, ground, mind.index);
        Doing::Put {
            why,
            to,
            asked: None,
            tries: 0,
            seen: None,
        }
    }

    fn go_on(&self, j: &mut Journey, view: &View, mind: &mut Mind) -> Step {
        let now = view.tick;
        let wait = Step::Go(Actions::none());
        // it stands at a lodestar now, perhaps on yet another continent
        if j.deaths != mind.tally.deaths || now.saturating_sub(j.begun) > LONGEST {
            return Step::Failed;
        }
        match j.doing {
            Doing::Buy(wing) => {
                // `supplies` is asked before this one: whenever this has its turn, the trip has not begun or is over
                let begun = mind.errand.replace(wing.item).is_some();
                if begun {
                    mind.errand = None;
                    let has = view.me.bag.iter().any(|b| b.item == wing.item);
                    j.doing = if has {
                        Doing::Use(wing)
                    } else {
                        self.put(mind, j.ground, Why::Unsold)
                    };
                }
                wait
            }
            Doing::Use(wing) => {
                let mut bag = view.me.bag.iter();
                let stack = bag.find(|b| b.item == wing.item);
                let Some((b, p)) = stack.zip(mind.shared.data.item(wing.item)) else {
                    j.doing = self.put(mind, j.ground, Why::Unsold);
                    return wait;
                };
                j.doing = Doing::Fly(wing, now + wing_ticks(p));
                Step::Go(Actions::one(Action::UseItem {
                    storage_id: b.storage_id,
                }))
            }
            Doing::Fly(wing, until) => {
                let landed = view.me.place.distance(wing.to);
                if landed.is_some_and(|d| d <= LANDED_M) {
                    mind.tally.travel.wings += 1;
                    return Step::There;
                }
                if now > until {
                    j.doing = self.put(mind, j.ground, Why::Unsold);
                }
                wait
            }
            Doing::Put {
                why,
                to,
                ref mut asked,
                ref mut tries,
                ref mut seen,
            } => {
                let counts = &mut mind.tally.travel;
                if *tries > 0 && view.me.place.distance(to).is_some_and(|d| d <= THERE_M) {
                    *match why {
                        Why::Unsold => &mut counts.no_wing,
                        Why::Poor => &mut counts.no_penya,
                        Why::Blocked => &mut counts.no_way,
                    } += 1;
                    return Step::There;
                }
                let action = Action::Teleport(to);
                if view.pending.contains(&action) || asked.is_some_and(|t| now < t + TRY_AGAIN) {
                    return wait;
                }
                if mind.shared.is_watched(view) {
                    if seen.is_none() {
                        mind.tally.travel.watched += 1;
                    }
                    if now < *seen.get_or_insert(now) + WATCHED {
                        return wait;
                    }
                    if in_a_fight(view, mind) {
                        return Step::Failed;
                    }
                } else {
                    *seen = None;
                }
                if *tries >= TRIES {
                    return Step::Failed;
                }
                (*asked, *tries) = (Some(now), *tries + 1);
                Step::Go(Actions::one(action))
            }
        }
    }

    /// The journey is over.
    fn end(&mut self, j: &Journey, there: bool, now: u64, mind: &mut Mind) {
        let to_there = mind.shared.grounds.get(j.ground);
        tracing::debug!(target: "ours::bots", bot = mind.index.0, there, ?j.doing, to = ?to_there.map(|g| (&g.name, g.level)), counts = ?mind.tally.travel, "journey");
        mind.errand = None;
        mind.lost.clear();
        mind.no_ground = None;
        // (one within its continent is no reason to stay on it)
        let within = matches!(
            j.doing,
            Doing::Put {
                why: Why::Blocked,
                ..
            }
        );
        if !(there && within) {
            self.not_before = now + BETWEEN;
        }
        if there {
            mind.ground = Some(j.ground);
            mind.tally.grounds += 1;
            if let Some(continent) = j.full {
                self.not_back = Some((continent, now + NOT_BACK));
            }
        } else {
            mind.ground = None;
            mind.release_ground();
            mind.tally.travel.failed += 1;
        }
        mind.pause(now);
    }
}

fn in_a_fight(view: &View, mind: &Mind) -> bool {
    let me = Some(view.me.id);
    mind.target.is_some()
        || mind.is_hurt(view.tick)
        || view.monsters.iter().any(|m| m.fighting == me)
}

impl Behaviour for Travel {
    fn name(&self) -> &'static str {
        "travel"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let now = view.tick;
        if self.journey.is_none() {
            if now < self.look_at {
                return None;
            }
            self.look_at = now + LOOK;
            self.journey = self.due(view, mind);
            if self.journey.is_some() {
                mind.ground = None;
                mind.drop_target();
            }
        }
        let mut journey = self.journey.take()?;
        let there = match self.go_on(&mut journey, view, mind) {
            Step::Go(actions) => {
                self.journey = Some(journey);
                return Some(actions);
            }
            Step::There => true,
            Step::Failed => false,
        };
        self.end(&journey, there, now, mind);
        Some(Actions::none())
    }
}

#[cfg(test)]
mod tests {
    use super::super::Shared;
    use super::super::tests::{hunter, view};
    use super::*;
    use crate::brain::{Habits, Hunter};
    use crate::roster::classes::job_at;
    use crate::types::{Area, BotIndex, Brain, Class, End, Ended, Ground, Monster, Personality};
    use crate::world::grounds::tests::islands;
    use crate::world::path::Maps;
    use flyff_common::{ObjId, WorldId};
    use std::sync::Arc;

    /// Two islands, 1 and 2, ten kilometres apart, each with grounds (level, how many bots it holds) 100 m from the next.
    /// No shop is there, so nobody sells a Blinkwing.
    fn world(one: &[(u32, u32)], two: &[(u32, u32)]) -> Arc<Shared> {
        let on = |island: f32, all: &[(u32, u32)]| {
            let ground = |(n, (level, room)): (usize, &(u32, u32))| {
                let x = island * 10_000.0 + 100.0 * (n as f32 + 1.0);
                let at = |x| Place {
                    world: WorldId(1),
                    x,
                    z: 500.0,
                };
                Ground {
                    monster: 1,
                    name: format!("{level}"),
                    level: *level,
                    aggressive: false,
                    area: Area {
                        world: WorldId(1),
                        x1: x - 20.0,
                        z1: 480.0,
                        x2: x + 20.0,
                        z2: 520.0,
                    },
                    entry: at(x),
                    supply: 60.0,
                    room: *room,
                }
            };
            all.iter().enumerate().map(ground).collect::<Vec<_>>()
        };
        let grounds = islands([on(0.0, one), on(1.0, two)].concat());
        Arc::new(Shared::new(Arc::default(), Maps::default(), grounds))
    }

    /// A bot in the middle of a world, whose body does at once what it is told.
    struct Bot {
        brain: Hunter,
        view: View,
        /// Walks end against something.
        walled: bool,
        /// Teleports do not come about.
        nailed: bool,
        /// The teleports, and when.
        put: Vec<(u64, Place)>,
    }

    fn at(x: f32) -> Place {
        Place {
            world: WorldId(1),
            x,
            z: 500.0,
        }
    }

    impl Bot {
        fn new(shared: &Arc<Shared>, i: u32, level: u32, x: f32) -> Self {
            let mut v = view(100, &[]);
            v.me.place = at(x);
            v.me.level = level;
            v.me.job = job_at(Class::Blade, level);
            Self {
                brain: hunter(shared, i),
                view: v,
                walled: false,
                nailed: false,
                put: Vec::new(),
            }
        }

        fn run(&mut self, ticks: u64) {
            for _ in 0..ticks {
                self.view.tick += 1;
                let actions = self.brain.step(&self.view);
                self.view.ended.clear();
                for action in actions.as_slice() {
                    let mut end = End::Done;
                    match *action {
                        Action::Teleport(to) => {
                            self.put.push((self.view.tick, to));
                            if self.nailed {
                                end = End::TimedOut;
                            } else {
                                self.view.me.place = to;
                            }
                        }
                        // nobody walks over the sea between the islands
                        Action::Walk { x, .. }
                            if self.walled || (x > 5000.0) != (self.view.me.place.x > 5000.0) =>
                        {
                            end = End::TimedOut;
                        }
                        Action::Walk { x, z } => {
                            self.view.me.place = Place { x, z, ..at(0.0) };
                        }
                        Action::Revive => self.view.me.dead = false,
                        _ => {}
                    }
                    self.view.ended.push(Ended {
                        action: *action,
                        end,
                    });
                }
            }
        }

        fn counts(&self) -> &Counts {
            &self.brain.tally().travel
        }

        fn level_of_ground(&self) -> Option<u32> {
            let grounds = &self.brain.mind.shared.grounds;
            self.brain
                .ground()
                .and_then(|i| grounds.get(i))
                .map(|g| g.level)
        }
    }

    fn bots_on(shared: &Shared, ground: usize) -> u32 {
        let board = shared.board.lock();
        board.hunting.values().filter(|i| **i == ground).count() as u32
    }

    #[test]
    fn it_leaves_when_nothing_of_its_level_is_there() {
        // a casual of 25 takes 23 to 26. The ground of 22 would do for it in need, but it is not of its levels
        let shared = world(&[(20, 9), (22, 9)], &[(40, 9), (25, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 150.0);
        bot.run(5);
        assert_eq!(bot.put.len(), 1);
        assert_eq!(bot.level_of_ground(), Some(25));
        assert!(bot.view.me.place.distance(at(10_200.0)).unwrap() < 10.0);
        let moved = Counts {
            no_wing: 1,
            ..Counts::default()
        };
        assert_eq!(*bot.counts(), moved);
        // and it stays
        bot.run(1000 * SECOND);
        assert_eq!((bot.put.len(), bot.level_of_ground()), (1, Some(25)));
    }

    #[test]
    fn it_stays_where_something_of_its_level_is_or_nothing_better_elsewhere() {
        let stays = |one: &[(u32, u32)], two: &[(u32, u32)], level| {
            let mut bot = Bot::new(&world(one, two), 1, level, 150.0);
            bot.run(1000 * SECOND);
            assert_eq!((bot.put.len(), bot.counts()), (0, &Counts::default()));
            bot.level_of_ground()
        };
        assert_eq!(stays(&[(23, 9)], &[(25, 9)], 25), Some(23));
        // no continent has any of its levels: it takes easier ones here, as it always did
        assert_eq!(stays(&[(20, 9)], &[(21, 9)], 25), Some(20));
        // the other one has, but no room
        assert_eq!(stays(&[(20, 9)], &[(25, 0)], 25), Some(20));
        assert_eq!(stays(&[], &[(25, 0)], 25), None);
    }

    #[test]
    fn a_full_ground_is_waited_for_and_then_it_does_not_come_back() {
        let shared = world(&[(25, 1)], &[(25, 1)]);
        let mut first = Bot::new(&shared, 1, 25, 150.0);
        first.run(5);
        assert_eq!(first.level_of_ground(), Some(25));
        let mut bot = Bot::new(&shared, 2, 25, 150.0);
        bot.run(FULL - SECOND);
        assert_eq!((bot.put.len(), bot.level_of_ground()), (0, None));
        bot.run(2 * LOOK);
        assert_eq!(bot.counts().no_wing, 1);
        assert!(bot.view.me.place.x > 10_000.0);
        // the ground here fills up too, and the one there is free by now: it does not go back at once
        drop(first);
        bot.brain.mind.ground = None;
        bot.brain.mind.release_ground();
        shared.settle(BotIndex(3), bot.view.tick, |_, _| Some(1));
        bot.run(NOT_BACK - 5 * LOOK);
        assert_eq!(bot.put.len(), 1, "back again");
        bot.run(8 * LOOK);
        assert_eq!(bot.put.len(), 2, "never back");
    }

    /// Death there brings it back to the first island each time. After two it takes another ground.
    #[test]
    fn a_ground_that_killed_it_twice_is_left_out_abroad_too() {
        let shared = world(&[(20, 9)], &[(25, 9), (24, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 150.0);
        bot.run(5);
        assert_eq!(bot.level_of_ground(), Some(25));
        for moves in [2, 3] {
            bot.view.me.dead = true;
            bot.run(20 * SECOND);
            bot.view.me.place = at(150.0);
            bot.run(BETWEEN + 3 * LOOK);
            assert_eq!(bot.put.len(), moves);
        }
        assert_eq!(bot.level_of_ground(), Some(24));
    }

    /// Every level from 15 to 60, on continents that end and begin as those of the data do: it goes on, never back.
    #[test]
    fn growing_up_leads_only_forward() {
        let all =
            |levels: std::ops::RangeInclusive<u32>| levels.map(|l| (l, 9)).collect::<Vec<_>>();
        for index in 0..3 {
            let shared = world(&all(1..=20), &all(19..=60));
            let mut bot = Bot::new(&shared, index, 15, 150.0);
            bot.brain.mind.habits = Habits::of(match index {
                0 => Personality::Noob,
                1 => Personality::Casual,
                _ => Personality::Pro,
            });
            for level in 15..=60 {
                bot.view.me.level = level;
                bot.run(400 * SECOND);
            }
            assert_eq!(bot.put.len(), 1, "bot {index}: {:?}", bot.put);
        }
    }

    #[test]
    fn it_dies_there_and_is_moved_again_but_not_at_once() {
        let shared = world(&[(20, 9)], &[(25, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 150.0);
        bot.run(5);
        let moved = bot.put[0].0;
        // dead, and up again on the first island
        bot.view.me.dead = true;
        bot.run(20 * SECOND);
        assert!(!bot.view.me.dead);
        bot.view.me.place = at(150.0);
        bot.run(BETWEEN + 2 * LOOK);
        assert_eq!(bot.put.len(), 2);
        assert!(bot.put[1].0 >= moved + BETWEEN, "{:?}", bot.put);
        // it is no matter of ways
        assert_eq!((bot.counts().no_wing, bot.counts().no_way), (2, 0));
    }

    #[test]
    fn a_journey_that_fails_gives_the_place_back() {
        let shared = world(&[(20, 9)], &[(25, 1)]);
        let mut bot = Bot::new(&shared, 1, 25, 150.0);
        bot.nailed = true;
        bot.run(2);
        assert_eq!(bots_on(&shared, 1), 1, "its place is not kept");
        bot.run(10 * SECOND);
        assert_eq!((bot.put.len(), bot.counts().failed), (3, 1));
        assert_eq!(bots_on(&shared, 1), 0);
        // it hunts here meanwhile, and tries again later
        assert_eq!(bot.level_of_ground(), Some(20));
        bot.run(BETWEEN - 12 * SECOND);
        assert_eq!(bot.put.len(), 3, "too early");
        bot.run(3 * LOOK);
        assert_eq!(bot.put.len(), 6);

        // it dies on the way
        let mut bot = Bot::new(&shared, 2, 25, 150.0);
        bot.nailed = true;
        bot.run(2);
        assert_eq!(bots_on(&shared, 1), 1);
        bot.view.me.dead = true;
        bot.run(20 * SECOND);
        assert_eq!((bots_on(&shared, 1), bot.counts().failed), (0, 1));
        // or leaves the world
        let mut bot = Bot::new(&shared, 3, 25, 150.0);
        bot.nailed = true;
        bot.run(2);
        assert_eq!(bots_on(&shared, 1), 1);
        drop(bot);
        assert_eq!(bots_on(&shared, 1), 0);
    }

    #[test]
    fn without_a_way_it_is_put_on_a_ground_after_some_tries() {
        let shared = world(&[(25, 9), (24, 9), (26, 9), (23, 9)], &[]);
        let mut bot = Bot::new(&shared, 1, 25, 900.0);
        bot.walled = true;
        // (nobody is put anywhere before it has tried)
        while bot.brain.mind.lost.len() < LOST {
            bot.run(1);
            assert_eq!(bot.put.len(), 0);
            assert!(bot.view.tick < 1000 * SECOND, "{:?}", bot.brain.tally());
        }
        bot.run(LOOK + 5);
        assert_eq!((bot.put.len(), bot.counts().no_way), (1, 1));
        assert!(bot.level_of_ground().is_some());
        // a single ground: there is nothing else to try
        let shared = world(&[(25, 9)], &[]);
        let mut bot = Bot::new(&shared, 1, 25, 900.0);
        bot.walled = true;
        bot.run(120 * SECOND);
        assert_eq!(bot.counts().no_way, 1, "{:?}", bot.brain.tally());
        // one that gets there by itself is not
        let mut bot = Bot::new(&shared, 1, 25, 900.0);
        bot.run(120 * SECOND);
        assert_eq!(*bot.counts(), Counts::default());
    }

    #[test]
    fn nobody_sees_it_vanish_from_a_fight() {
        let watched = |players: &[u32], fight: bool, ticks| {
            let shared = world(&[(20, 9)], &[(25, 9)]);
            // number 9 is a bot too
            let other = hunter(&shared, 9);
            let mut bot = Bot::new(&shared, 1, 25, 150.0);
            bot.view.players = view(0, players).players;
            for p in &mut bot.view.players {
                p.place = at(155.0);
            }
            if fight {
                // (of no kind that is known: it does not fight back)
                bot.view.monsters.push(Monster {
                    id: ObjId(7),
                    kind: 1,
                    level: 25,
                    place: at(400.0),
                    aggressive: false,
                    fighting: Some(bot.view.me.id),
                });
            }
            bot.run(ticks);
            drop(other);
            (bot.put.len(), bot.counts().watched, bot.counts().failed)
        };
        assert_eq!(watched(&[9], true, 5), (1, 0, 0), "only a bot is there");
        assert_eq!(watched(&[50], false, WATCHED - 5), (0, 1, 0));
        assert_eq!(watched(&[50], false, WATCHED + 5), (1, 1, 0));
        assert_eq!(watched(&[50], true, WATCHED + 5), (0, 1, 1));
        assert_eq!(watched(&[50], true, 1000 * SECOND).0, 0);
    }
}
