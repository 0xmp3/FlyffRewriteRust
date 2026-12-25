//! Behaviour: go to another continent when this one has no ground for it, get to a ground there is no way to (#184), and get back
//! after a death.
//!
//! **None, or full.** A bot leaves its continent when that has no ground at all for the levels it hunts by itself
//! (`hunt::takes`, not widened: about the rule by which the host gives it a home, too). Grounds that are only full are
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
//! **Back after a death.** The dead wake in the town of their continent, and those of Rhisis and Darkon 3, which have none, on the
//! next one. The bot goes back to the ground it died on or was on its way to, or else the last one it was on, if that is still one
//! that [`super::hunt`] could give it, has room and has not killed it twice. From another continent the server puts it there at once. On the same one it walks;
//! when it finds no way, the server puts it there, and after its next death at once.
//!
//! **Before players.** The server never takes a bot out of a fight that a real player sees. With one in sight the bot stands
//! still for a while first ([`WATCHED`]); if it is in a fight even then, it gives up and tries later.
//!
//! The home that the host gave the bot does not matter here: it only leaves where no ground suits it, so its home there does not
//! suit it either, and the host gives it another one at its next login.

use super::gear::Who;
use super::hunt::{DEATHS, EDGE_M, WIDER, takes, within};
use super::kit::kit;
use super::supplies::{held, wing_ticks};
use super::{Behaviour, Mind, SECOND};
use crate::types::{Action, Actions, Place, View};
use crate::world::grounds::{Far, Grounds, Want};
use crate::world::shops::{Shops, price};
use flyff_common::defs::itemkind::IK2_BLINKWING;
use flyff_data::GameData;
use flyff_rules::consts::NULL_ID;

/// How often it looks whether it has to go.
const LOOK: u64 = 10 * SECOND;
/// Without any ground for this long, though there are some that would do: it leaves all the same, and does not come back to that
/// continent for so long.
pub const FULL: u64 = 180 * SECOND;
pub const NOT_BACK: u64 = 30 * 60 * SECOND;
/// The least time between two journeys, also after one that failed. (Not for the way back after a death.)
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
    /// Moved by the server back to its ground, after a death.
    pub back: u32,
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
                // the server reads its goal from these fields (a Town Blinkwing has none)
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
    Back,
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
    /// The ground it was last on. (While it is on a journey it has none.)
    on: Option<usize>,
    /// Its deaths so far.
    deaths: u32,
    /// It died on that ground or on its way there, and woke at that place: it wants to go back.
    back: Option<(usize, Place)>,
    /// Grounds that it found no way to from where it woke.
    too_far: Vec<(usize, Place)>,
}

/// A ground for the levels it hunts by itself.
fn want(view: &View, mind: &Mind) -> Want {
    let now = view.tick;
    let (level, habits) = (view.me.level, &mind.habits);
    Want {
        from: view.me.place,
        level,
        likes: level.saturating_add_signed(habits.likes).max(1),
        takes: takes(habits, level, 0),
        bold: habits.bold,
        at: mind.ground,
        skip: {
            let deadly = mind.deadly.iter().filter(|(_, until)| *until > now);
            deadly.map(|(i, _)| *i).collect()
        },
    }
}

impl Travel {
    /// Remembers the ground it is on, and that it died.
    fn note(&mut self, view: &View, mind: &Mind) {
        let here = view.me.place;
        if self.deaths != mind.tally.deaths {
            self.deaths = mind.tally.deaths;
            self.back = mind.ground.or(self.on).map(|i| (i, here));
        }
        let own = mind
            .ground
            .and_then(|i| Some((i, mind.shared.grounds.get(i)?)));
        if let Some((i, _)) = own.filter(|(_, g)| within(&g.area, here, EDGE_M)) {
            self.on = Some(i);
            self.back = None;
        }
    }

    /// The way back after a death, when it cannot walk. Its place there is taken. `None`: it walks, or that ground is nothing for it
    /// any more, and the other rules go on.
    fn way_back(&mut self, view: &View, mind: &Mind) -> Option<Journey> {
        let (ground, woke) = self.back?;
        let shared = &mind.shared;
        let grounds = &shared.grounds;
        let abroad =
            grounds.continent(view.me.place) != grounds.continent(grounds.get(ground)?.entry);
        let known = self
            .too_far
            .iter()
            .any(|(i, from)| *i == ground && from.distance(woke).is_some_and(|d| d <= LANDED_M));
        if !abroad && !known {
            if !mind.lost.contains(&ground) {
                if mind.ground.is_some_and(|i| i != ground) {
                    // `hunt` has found it a better one
                    self.back = None;
                }
                return None;
            }
            self.too_far.push((ground, woke));
        }
        self.back = None;
        // it may hunt on an easier ground because its own are full
        let want = Want {
            takes: takes(&mind.habits, view.me.level, WIDER),
            ..want(view, mind)
        };
        let deadly = mind.killer.is_some_and(|(i, n)| i == ground && n >= DEATHS);
        if deadly || want.skip.contains(&ground) || !grounds.suits(ground, &want) {
            return None;
        }
        // its place there may still be its own
        let own = shared.board.lock().hunting.get(&mind.index).copied();
        mind.reserve(view.tick, |grounds, crowd| {
            let room = grounds.has_room(ground, own, crowd);
            room.then_some((ground, ()))
        })?;
        Some(Journey {
            ground,
            begun: view.tick,
            deaths: mind.tally.deaths,
            full: None,
            doing: self.put(mind, ground, Why::Back),
        })
    }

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
                let pays = |w: &Wing| {
                    let set = kit(
                        who.data,
                        who.index,
                        who.class,
                        who.sex,
                        who.me.level,
                        &shared.finery(),
                    );
                    who.pays_beside_food(w.cost, shared.shops.stock(want.from), &set)
                };
                let doing = match landing.and_then(|n| wings.get(n)) {
                    Some(w) if held(&who, w.item) > 0 => Doing::Use(*w),
                    Some(w) if pays(w) => Doing::Buy(*w),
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
                        Why::Back => &mut counts.back,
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
        // (one within its continent, or back to its ground, is no reason to stay there)
        let stays = matches!(
            j.doing,
            Doing::Put {
                why: Why::Blocked | Why::Back,
                ..
            }
        );
        if !(there && stays) {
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
        // (it is up again a moment before it is in town)
        if view.pending.contains(&Action::Revive) {
            return None;
        }
        self.note(view, mind);
        if self.journey.is_none() {
            self.journey = self.way_back(view, mind);
            if self.journey.is_none() {
                if now < self.look_at {
                    return None;
                }
                self.look_at = now + LOOK;
                self.journey = self.due(view, mind);
            }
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
    use crate::brain::{Habits, Hunter, StuckKind};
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
        /// Where it wakes after a death.
        wakes: Place,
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
                wakes: at(150.0),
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
                        Action::Revive => {
                            self.view.me.dead = false;
                            self.view.me.place = self.wakes;
                        }
                        _ => {}
                    }
                    self.view.ended.push(Ended {
                        action: *action,
                        end,
                    });
                }
            }
        }

        /// It dies, and wakes.
        fn die(&mut self) {
            self.view.me.dead = true;
            while self.view.me.dead {
                self.run(1);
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
        for (moves, level) in [(2, 25), (3, 24)] {
            bot.die();
            bot.run(BETWEEN + 3 * LOOK);
            assert_eq!(bot.put.len(), moves);
            assert_eq!(bot.level_of_ground(), Some(level));
        }
        assert_eq!((bot.counts().back, bot.counts().no_wing), (1, 2));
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

    /// The dead of the second island wake on the first, where there is something for this bot too.
    #[test]
    fn after_a_death_abroad_it_is_back_on_its_ground_at_once() {
        let shared = world(&[(24, 9)], &[(23, 9), (25, 1)]);
        let mut bot = Bot::new(&shared, 1, 25, 10_200.0);
        bot.run(5 * SECOND);
        assert_eq!((bot.put.len(), bot.level_of_ground()), (0, Some(25)));
        bot.die();
        bot.run(2);
        // (less than two minutes after the last one, too)
        assert_eq!(bot.put.len(), 1, "not at once");
        assert!(bot.view.me.place.distance(at(10_200.0)).unwrap() < 10.0);
        let back = Counts {
            back: 1,
            ..Counts::default()
        };
        assert_eq!((bot.level_of_ground(), bot.counts()), (Some(25), &back));
        // and it stays there
        bot.run(1000 * SECOND);
        assert_eq!((bot.put.len(), bot.level_of_ground()), (1, Some(25)));
    }

    /// The server says that it is alive before it says where it is now: for that moment it seems to stand on its ground.
    #[test]
    fn up_again_but_not_in_town_yet_it_does_not_think_that_it_is_back() {
        let shared = world(&[(24, 9)], &[(25, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 10_100.0);
        bot.run(5 * SECOND);
        bot.wakes = bot.view.me.place;
        bot.die();
        bot.view.pending = vec![Action::Revive];
        bot.run(1);
        bot.view.pending.clear();
        bot.view.me.place = at(150.0);
        bot.run(2);
        assert_eq!((bot.level_of_ground(), bot.counts().back), (Some(25), 1));
    }

    /// The way back is not held up by the last journey, and does not hold up the next one.
    #[test]
    fn the_way_back_does_not_wait_for_the_last_journey() {
        let shared = world(&[(20, 9)], &[(25, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 150.0);
        bot.run(5);
        assert_eq!(bot.counts().no_wing, 1);
        bot.run(5 * SECOND);
        bot.die();
        bot.run(2);
        assert_eq!((bot.put.len(), bot.counts().back), (2, 1));
        assert!(bot.put[1].0 < bot.put[0].0 + BETWEEN);
        // the second death makes it leave that ground, soon after it was put back there
        let shared = world(&[(20, 9)], &[(25, 9), (24, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 150.0);
        bot.run(BETWEEN + 5);
        for _ in 0..2 {
            bot.die();
            bot.run(2 * LOOK);
        }
        assert_eq!((bot.counts().back, bot.counts().no_wing), (1, 2));
        assert_eq!(bot.level_of_ground(), Some(24));
    }

    #[test]
    fn without_a_way_back_it_is_put_there_after_one_try_and_the_next_time_at_once() {
        // the other ground is nearer to where it wakes. It could try that one, and it does not
        let shared = world(&[(24, 9), (23, 9), (23, 9), (23, 9), (23, 9), (25, 9)], &[]);
        let mut bot = Bot::new(&shared, 1, 25, 600.0);
        bot.run(5 * SECOND);
        assert_eq!(bot.level_of_ground(), Some(25));
        bot.walled = true;
        bot.wakes = at(40.0);
        bot.die();
        let woke = bot.view.tick;
        bot.run(2);
        assert_eq!(bot.put.len(), 0, "it did not even try to walk");
        // that it found no way to another one says nothing about this one
        bot.brain.mind.lost.push(1);
        bot.run(2);
        assert_eq!(bot.put.len(), 0, "for want of a way to another ground");
        bot.brain.mind.lost.clear();
        while bot.put.is_empty() {
            bot.run(1);
            assert!(
                bot.view.tick < woke + 100 * SECOND,
                "{:?}",
                bot.brain.tally()
            );
        }
        let no_way = |bot: &Bot| bot.brain.tally().stuck.get(&StuckKind::NoWay).copied();
        assert_eq!(no_way(&bot), Some(1));
        bot.walled = false;
        bot.run(2);
        assert_eq!((bot.level_of_ground(), bot.counts().back), (Some(25), 1));
        // it remembers (its first death there is long ago and forgotten, or it would leave that ground)
        bot.brain.mind.killer = None;
        bot.run(5 * SECOND);
        bot.die();
        bot.run(2);
        assert_eq!((bot.put.len(), bot.counts().back), (2, 2));
        assert_eq!((no_way(&bot), bot.level_of_ground()), (Some(1), Some(25)));
        // from another place it tries again
        bot.brain.mind.killer = None;
        bot.run(5 * SECOND);
        bot.wakes = at(4000.0);
        bot.die();
        bot.run(2);
        assert_eq!(bot.put.len(), 2, "it did not try to walk");
        // one that finds its way walks
        let mut bot = Bot::new(&shared, 2, 25, 600.0);
        bot.run(5 * SECOND);
        bot.wakes = at(40.0);
        bot.die();
        bot.run(60 * SECOND);
        assert_eq!(
            (bot.level_of_ground(), bot.counts()),
            (Some(25), &Counts::default())
        );
    }

    #[test]
    fn it_does_not_go_back_to_a_ground_that_is_nothing_for_it_any_more() {
        // a bot of 25 that hunted on the second island. `change`: what happens while it lies there
        let after = |change: fn(&mut Bot)| {
            let shared = world(&[(24, 9), (32, 9)], &[(25, 1)]);
            let mut bot = Bot::new(&shared, 1, 25, 10_100.0);
            bot.run(5 * SECOND);
            assert_eq!(bot.level_of_ground(), Some(25));
            bot.view.me.dead = true;
            bot.run(1);
            change(&mut bot);
            bot.die();
            bot.run(60 * SECOND);
            (bot.counts().back, bot.level_of_ground())
        };
        assert_eq!(after(|_| {}), (1, Some(25)));
        // it killed it twice
        let twice = after(|bot| {
            let (ground, _) = bot.brain.mind.killer.unwrap();
            bot.brain.mind.killer = Some((ground, DEATHS));
        });
        assert_eq!(twice, (0, Some(24)));
        // or did so on another day, and is left out still
        let deadly = after(|bot| {
            let (ground, _) = bot.brain.mind.killer.take().unwrap();
            let until = bot.view.tick + 600 * SECOND;
            bot.brain.mind.deadly.push((ground, until));
        });
        assert_eq!(deadly.0, 0);
        // (at 31 it would still take one of 25 in need)
        assert_eq!(after(|bot| bot.view.me.level = 32), (0, Some(32)));
        // its place was given up, and is taken
        let full = after(|bot| {
            bot.brain.mind.release_ground();
            let shared = Arc::clone(&bot.brain.mind.shared);
            shared.settle(BotIndex(7), bot.view.tick, |_, _| Some(2));
        });
        assert_eq!(full.0, 0);
    }

    /// Its own levels are full there, so it hunts on an easier ground.
    #[test]
    fn it_goes_back_to_an_easier_ground_too() {
        let shared = world(&[(18, 9)], &[(25, 0), (21, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 10_200.0);
        bot.run(5 * SECOND);
        assert_eq!(bot.level_of_ground(), Some(21));
        bot.die();
        bot.run(2);
        assert_eq!((bot.level_of_ground(), bot.counts().back), (Some(21), 1));
    }

    /// It has grown, is on its way to a better ground of the second island, and never got there.
    #[test]
    fn who_dies_on_the_way_goes_on_to_the_new_ground() {
        let shared = world(&[(29, 9)], &[(25, 9), (30, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 10_100.0);
        bot.run(5 * SECOND);
        assert_eq!(bot.level_of_ground(), Some(25));
        bot.view.me.level = 30;
        bot.walled = true;
        while bot.level_of_ground() == Some(25) {
            bot.run(1);
        }
        bot.die();
        bot.run(2);
        assert_eq!((bot.level_of_ground(), bot.counts().back), (Some(30), 1));
    }

    #[test]
    fn a_player_who_looks_on_delays_the_way_back() {
        let shared = world(&[(24, 9)], &[(25, 9)]);
        let mut bot = Bot::new(&shared, 1, 25, 10_100.0);
        bot.run(5 * SECOND);
        bot.view.players = view(0, &[50]).players;
        bot.die();
        bot.run(WATCHED - 5);
        assert_eq!((bot.put.len(), bot.counts().watched), (0, 1));
        // it dies once more meanwhile: that is no reason to forget where it was
        bot.die();
        bot.run(WATCHED - 5);
        assert_eq!((bot.put.len(), bot.counts().watched), (0, 2));
        bot.run(10);
        assert_eq!((bot.put.len(), bot.counts().back), (1, 1));
    }

    /// The first island is Shaduwar, the second has the monsters for masters and heroes.
    #[test]
    fn no_bot_up_to_120_goes_to_the_monsters_above() {
        let all = [Personality::Noob, Personality::Casual, Personality::Pro];
        for (n, how) in (0..).zip(all) {
            for level in 117..=120 {
                let low = [(116, 9), (117, 9), (118, 9), (119, 1), (121, 9), (122, 9)];
                let shared = world(&low, &[(121, 9), (122, 9), (123, 9)]);
                let mut bot = Bot::new(&shared, n, level, 420.0);
                bot.brain.mind.habits = Habits::of(how);
                bot.run(5 * SECOND);
                let first = bot.level_of_ground().unwrap();
                assert!(
                    (level - 3..=119).contains(&first),
                    "{how:?} of {level}: {first}"
                );
                if level == 120 {
                    assert_eq!(first, 119, "{how:?}");
                }
                // everything below is full: it waits, however long
                let low = [(116, 0), (117, 0), (118, 0), (119, 0), (121, 9), (122, 9)];
                let shared = world(&low, &[(121, 9), (122, 9), (123, 9)]);
                let mut bot = Bot::new(&shared, n, level, 420.0);
                bot.brain.mind.habits = Habits::of(how);
                bot.run(2 * FULL);
                assert_eq!(
                    (bot.put.len(), bot.level_of_ground()),
                    (0, None),
                    "{how:?} of {level}"
                );
            }
        }
        // 119 is a Pro's own level at 120, not one it takes in need: so it goes back there after a death too
        let shared = world(&[(118, 9)], &[(119, 9), (121, 9)]);
        let mut bot = Bot::new(&shared, 8, 120, 10_100.0);
        bot.brain.mind.habits = Habits::of(Personality::Pro);
        bot.run(5 * SECOND);
        bot.die();
        bot.run(2);
        assert_eq!((bot.level_of_ground(), bot.counts().back), (Some(119), 1));
        // 117 is still one of a Noob's own levels then, as at 119: it does not leave for a better one
        let shared = world(&[(117, 9)], &[(119, 9)]);
        let mut bot = Bot::new(&shared, 7, 120, 150.0);
        bot.brain.mind.habits = Habits::of(Personality::Noob);
        bot.run(2 * FULL);
        assert_eq!((bot.put.len(), bot.level_of_ground()), (0, Some(117)));
        // a master does
        let shared = world(&[(119, 9)], &[(121, 9)]);
        let mut bot = Bot::new(&shared, 9, 121, 150.0);
        bot.brain.mind.habits = Habits::of(Personality::Pro);
        bot.run(5);
        assert_eq!(bot.level_of_ground(), Some(121));
    }

    #[test]
    fn a_journey_that_fails_gives_the_place_back() {
        let shared = world(&[(20, 9)], &[(25, 1)]);
        let mut bot = Bot::new(&shared, 1, 25, 150.0);
        bot.nailed = true;
        bot.run(2);
        assert_eq!(bots_on(&shared, 1), 1, "its place is not kept");
        while bot.counts().failed == 0 {
            bot.run(1);
        }
        assert_eq!(bots_on(&shared, 1), 0, "not at once");
        bot.run(5 * SECOND);
        assert_eq!((bot.put.len(), bot.counts().failed), (3, 1));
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
        // more grounds than it can try in the time it has here
        let shared = world(&[(25, 9); 40], &[]);
        let mut bot = Bot::new(&shared, 1, 25, 4900.0);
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
