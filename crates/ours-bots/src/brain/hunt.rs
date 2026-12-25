//! Behaviour: pick a ground, walk there, look for a monster (#163). And [`Way`], a walk around obstacles.

use super::{Behaviour, Habits, Mind, SECOND, StuckKind, Target, far, fought_by_other};
use crate::types::{Action, Actions, Area, End, Monster, Place, View};
use crate::world::grounds::Want;
use crate::world::path::{NoRoute, Search};
use flyff_common::ObjId;
use std::ops::RangeInclusive;
use std::time::Instant;

/// On its ground it goes for monsters this near, metres; on the way there only for those close by.
const SEE_M: f32 = 45.0;
const SEE_ON_THE_WAY_M: f32 = 18.0;
/// It leaves alone what stands this near to a boss, metres: the boss would join in.
const BOSS_M: f32 = 25.0;
/// Within this many metres around its ground it is there.
pub(super) const EDGE_M: f32 = 8.0;
/// How often it looks whether its ground is too full, and the share of the bots that then go.
const CROWD_LOOK: u64 = 30 * SECOND;
const MAKE_ROOM: f32 = 0.35;
/// It keeps away from a ground this long when it found no way there, and when it died there this often.
const NO_WAY: u64 = 5 * 60 * SECOND;
const DEADLY: u64 = 10 * 60 * SECOND;
pub(super) const DEATHS: u32 = 2;
/// This many places in a row on its ground that it could not walk to: it picks another ground.
const FAILS: u32 = 4;
/// How far it walks about while there is no ground for it, metres, and when it asks again.
const STROLL_M: f32 = 15.0;
const NO_GROUND: u64 = 10 * SECOND;
/// By how many levels it widens what it takes, step by step, when there is no ground.
pub(super) const WIDER: u32 = 4;
/// The last level of a second job, and the last one of the monsters for bots up to there: Madrigal has none of 120, and those above
/// are for masters and heroes.
const TOP: u32 = 120;
pub(crate) const TOP_MONSTERS: u32 = 119;
/// Up to level [`TOP`] nobody hunts by a higher level than this. The monsters from about 117 on are too strong for a bot alone: five of
/// six Blades of 117 to 119, in their proper sets, killed 2 to 7 there in ten minutes and died 2 to 6 times (#231). By this level, that
/// of a Blade who does well, they kill 10 to 36 and die at most twice (#232).
const HUNTS_AS: u32 = 114;

/// The level by which a bot of `level` chooses its monsters, its ground and its home.
pub fn hunts_as(level: u32) -> u32 {
    // masters and heroes: their own rule goes here (stage 3b)
    if level > TOP {
        level
    } else {
        level.min(HUNTS_AS)
    }
}

/// The monster level it likes best.
pub(crate) fn likes(habits: &Habits, level: u32) -> u32 {
    hunts_as(level).saturating_add_signed(habits.likes).max(1)
}

/// The monster levels a bot of `level` looks for a ground by, here and in [`super::travel`]: those of its habits, `wider` by so many
/// steps, for the level that it [`hunts_as`]. Up to level [`TOP`] they end at [`TOP_MONSTERS`], however full the others are.
/// A bot's home is to go by the same rule.
pub(crate) fn takes(habits: &Habits, level: u32, wider: u32) -> RangeInclusive<u32> {
    let top = if level > TOP { u32::MAX } else { TOP_MONSTERS };
    let own = habits.takes(hunts_as(level));
    // easier ones first
    let low = own.start().saturating_sub(wider).max(1);
    low..=(own.end() + wider / 2).min(top)
}

// ---- a way ----

/// The cells a search looks at in one tick: about 6 ms.
const CELLS: usize = 300;
/// The longest look for a way to a ground, and to something near: it stands still meanwhile. To a place that is closed
/// off a search looks at everything around, for half a minute. Of 660 ways to a ground that a bot may choose, all were found
/// within 16 seconds and 5 took more than 10 (#185): with 10 it stood there twice for nothing.
const THINK_FAR: u64 = 20 * SECOND;
const THINK_NEAR: u64 = 2 * SECOND;
/// A goal up to here is near, metres.
const NEAR_M: f32 = 60.0;
/// This many walks on one way that ended against something: there is no way.
const STUCKS: u32 = 3;
/// How far it steps aside after one, metres at least and at most.
const ASIDE_M: (f32, f32) = (3.0, 9.0);

/// A walk to a place, around what the maps know, and once aside where something else is in the way.
pub(super) struct Way {
    goal: Place,
    /// This near to the goal is there, metres.
    near: f32,
    now: Leg,
    stucks: u32,
    /// It has looked from another spot already.
    again: bool,
    /// Walks out of a closed spot so far, and that spot.
    pockets: usize,
    pocket: Option<Place>,
    /// The bot's look ([`Mind::looks`]) at the last step: after a break it looks for a way anew.
    last: u64,
}

enum Leg {
    /// Ask for a route.
    Ask,
    /// Until this tick at the latest.
    Think(Box<Search>, u64),
    /// The legs still to walk, the next one last.
    Walk(Vec<Place>),
    /// Out of the way of something the maps do not know.
    Aside(Action),
}

/// How a [`Way`] stands.
pub(super) enum WayStep {
    /// On it: what to do now.
    Go(Actions),
    /// At the goal.
    There,
    /// There is none.
    NoWay,
}

impl Way {
    pub fn new(goal: Place, near: f32) -> Self {
        Self {
            goal,
            near,
            now: Leg::Ask,
            stucks: 0,
            again: false,
            pockets: 0,
            pocket: None,
            last: 0,
        }
    }

    fn no_way(&self, view: &View, mind: &mut Mind, why: Option<NoRoute>) -> WayStep {
        mind.stuck(view, StuckKind::NoWay, self.goal, why);
        WayStep::NoWay
    }

    /// One tick on the way.
    pub fn step(&mut self, view: &View, mind: &mut Mind) -> WayStep {
        let now = view.tick;
        // Something else came between, and the bot may stand elsewhere. Counted in looks, not in ticks: a bot whose thread
        // misses a tick now and then would begin its search anew each time, and never walk
        if mind.looks.saturating_sub(self.last) > 1 {
            self.now = Leg::Ask;
        }
        self.last = mind.looks;
        if far(view, self.goal) <= self.near {
            return WayStep::There;
        }
        if let Leg::Ask = self.now {
            let me = &view.me;
            self.now = match mind.shared.maps.search(me.place, me.y, self.goal) {
                Ok(s) => {
                    let near = far(view, self.goal) <= NEAR_M;
                    let long = if near { THINK_NEAR } else { THINK_FAR };
                    Leg::Think(Box::new(s), now + long)
                }
                Err(NoRoute::NoMap) => Leg::Walk(vec![self.goal]),
                Err(why) => return self.no_way(view, mind, Some(why)),
            };
        }
        if let Leg::Think(search, until) = &mut self.now {
            let began = Instant::now();
            let found = search.go_on(CELLS);
            if matches!(found, Some(Ok(_))) {
                mind.shared.spent.legs.add(began);
            }
            match found {
                None if now > *until => return self.elsewhere(view, mind, None),
                None => return WayStep::Go(Actions::none()),
                Some(Ok(mut legs)) => {
                    mind.closed = None;
                    mind.pocket.clear();
                    mind.pocket_tries = 0;
                    legs.reverse();
                    self.now = Leg::Walk(legs);
                }
                // the map is wrong here, or it is pressed into something
                Some(Err(NoRoute::Stuck)) => return self.stuck(view, mind, self.goal),
                Some(Err(NoRoute::GaveUp)) => {
                    return self.elsewhere(view, mind, Some(NoRoute::GaveUp));
                }
                Some(Err(NoRoute::Closed)) => return self.closed(view, mind),
                Some(Err(why)) => return self.no_way(view, mind, Some(why)),
            }
        }
        if let Leg::Aside(walk) = self.now {
            if view.pending.contains(&walk) {
                return WayStep::Go(Actions::none());
            }
            if view.ended.iter().any(|e| e.action == walk) {
                self.now = Leg::Ask;
                return WayStep::Go(Actions::none());
            }
            return WayStep::Go(Actions::one(walk));
        }
        let Leg::Walk(legs) = &mut self.now else {
            return WayStep::Go(Actions::none());
        };
        let walk = |p: Place| Action::Walk { x: p.x, z: p.z };
        if let Some(next) = legs.last().copied()
            && let Some(e) = view.ended.iter().find(|e| e.action == walk(next))
        {
            if e.end == End::Done {
                legs.pop();
            } else {
                return self.stuck(view, mind, next);
            }
        }
        match legs.last() {
            Some(next) if view.pending.contains(&walk(*next)) => WayStep::Go(Actions::none()),
            Some(next) => WayStep::Go(Actions::one(walk(*next))),
            // the last leg ends at the goal
            None => WayStep::There,
        }
    }

    /// The goal is closed off, or the spot the bot stands at is: then the next goal gets the same answer from here, and
    /// every one after it.
    fn closed(&mut self, view: &View, mind: &mut Mind) -> WayStep {
        let me = view.me.place;
        let near = |a: Place, b: Place| a.distance(b).is_some_and(|d| d < SAME_M);
        let before = mind.closed.replace((me, self.goal));
        let own = match self.pocket {
            // out of there, and still no way: then it is the goal
            Some(spot) => spot.distance(me).is_some_and(|d| d < OUT_M * 0.5),
            None => before.is_some_and(|(at, goal)| near(at, me) && !near(goal, self.goal)),
        };
        if !own || self.pockets >= POCKETS {
            return self.no_way(view, mind, Some(NoRoute::Closed));
        }
        mind.stuck(view, StuckKind::Pocket, self.goal, Some(NoRoute::Closed));
        // A walker came in here, so one gets out: first back over the places it came from, unless it was closed there too,
        // then in one direction after the other, further each time round
        if !mind.pocket.iter().any(|p| near(*p, me)) {
            mind.pocket.push(me);
        }
        let known = |p: &Place| {
            mind.pocket
                .iter()
                .any(|q| q.distance(*p).is_some_and(|d| d < 3.0))
        };
        let to = match mind.crumbs.iter().rposition(|p| !known(p)) {
            Some(i) => mind.crumbs.remove(i),
            None => {
                let n = mind.pocket_tries as f32;
                mind.pocket_tries += 1;
                // the golden angle: every new direction lies in the widest gap between those before
                let (sin, cos) = (n * 2.4).sin_cos();
                let far = OUT_M * (1.0 + (n / 8.0).floor().min(3.0));
                Place {
                    x: me.x + cos * far,
                    z: me.z + sin * far,
                    ..me
                }
            }
        };
        self.pockets += 1;
        self.pocket.get_or_insert(me);
        let walk = Action::Walk { x: to.x, z: to.z };
        self.now = Leg::Aside(walk);
        WayStep::Go(Actions::one(walk))
    }

    /// Nothing found in time. Right beside a rock or a steep slope that says little: from a few steps away the way is often
    /// open. So once more from there.
    fn elsewhere(&mut self, view: &View, mind: &mut Mind, why: Option<NoRoute>) -> WayStep {
        if std::mem::replace(&mut self.again, true) {
            return self.no_way(view, mind, why);
        }
        mind.stuck(view, StuckKind::Search, self.goal, why);
        self.aside(view, mind, self.goal)
    }

    /// The walk to `next` ended against something: a few steps to one side, then another look for a way.
    fn stuck(&mut self, view: &View, mind: &mut Mind, next: Place) -> WayStep {
        mind.stuck(view, StuckKind::Walk, next, None);
        self.stucks += 1;
        if self.stucks > STUCKS {
            return self.no_way(view, mind, Some(NoRoute::Stuck));
        }
        self.aside(view, mind, next)
    }

    /// A few steps to one side of the way to `next`: where the way is open or, if need be, where the map says it is not, but never into
    /// a portal. Then it stays where it is, and looks again from there.
    fn aside(&mut self, view: &View, mind: &mut Mind, next: Place) -> WayStep {
        let me = view.me.place;
        let ahead = (next.z - me.z).atan2(next.x - me.x);
        // a little back, the other side each time
        let side = if self.stucks.is_multiple_of(2) {
            -1.0
        } else {
            1.0
        };
        let (low, high) = ASIDE_M;
        let mut to = me;
        for _ in 0..4 {
            let (sin, cos) = (ahead + side * (1.6 + mind.dice.unit() * 0.8)).sin_cos();
            let far = low + mind.dice.unit() * (high - low);
            let spot = Place {
                x: me.x + cos * far,
                z: me.z + sin * far,
                ..me
            };
            if mind.shared.clear(view, spot) {
                to = spot;
                break;
            }
            if !mind.shared.is_portal_between(view, spot) {
                to = spot;
            }
        }
        let walk = Action::Walk { x: to.x, z: to.z };
        self.now = Leg::Aside(walk);
        WayStep::Go(Actions::one(walk))
    }
}

/// Two spots this near to each other are the same one, metres.
const SAME_M: f32 = 1.0;
/// How often it walks out of a closed spot on one way, and how far when it does not know where it came from, metres.
const POCKETS: usize = 3;
const OUT_M: f32 = 6.0;

// ---- the behaviour ----

/// See the module.
#[derive(Default)]
pub struct Hunt {
    /// The level its ground was picked for.
    picked_for: u32,
    look_at: u64,
    /// Grounds to leave out, until when.
    skip: Vec<(usize, u64)>,
    way: Option<Way>,
    /// The ground `way` is about: [`super::travel`] may have changed it.
    at: Option<usize>,
    /// Places on its ground in a row that it could not walk to.
    fails: u32,
}

pub(super) fn within(a: &Area, p: Place, edge: f32) -> bool {
    a.world == p.world
        && (a.x1 - edge..=a.x2 + edge).contains(&p.x)
        && (a.z1 - edge..=a.z2 + edge).contains(&p.z)
}

impl Hunt {
    /// Keeps the ground, or picks one: at first, at a new level, when it is too full or too dangerous.
    fn choose(&mut self, view: &View, mind: &mut Mind) {
        let (now, level) = (view.tick, view.me.level);
        self.skip.retain(|(_, until)| *until > now);
        mind.deadly.retain(|(_, until)| *until > now);
        if let Some((g, _)) = mind.killer.filter(|(_, n)| *n >= DEATHS) {
            mind.killer = None;
            mind.deadly.push((g, now + DEADLY));
            if mind.ground == Some(g) {
                self.leave_ground(mind);
            }
        }
        let look = now >= self.look_at;
        if !look && (mind.ground.is_none() || self.picked_for == level) {
            return;
        }
        self.look_at = now + CROWD_LOOK;
        let go = mind.dice.unit() < MAKE_ROOM;
        let at = mind.ground;
        let again = self.picked_for != level;
        let ground = mind.shared.settle(mind.index, now, |grounds, crowd| {
            if let Some(i) = at
                && !again
                && !(go && !grounds.has_room(i, at, crowd))
            {
                return at;
            }
            let habits = &mind.habits;
            (0..=WIDER).find_map(|wider| {
                grounds.pick(
                    &Want {
                        from: view.me.place,
                        level,
                        likes: likes(habits, level),
                        takes: takes(habits, level, wider),
                        bold: habits.bold,
                        at,
                        skip: self
                            .skip
                            .iter()
                            .chain(&mind.deadly)
                            .map(|(i, _)| *i)
                            .collect(),
                    },
                    crowd,
                )
            })
        });
        if again {
            // those may not suit it any more
            mind.lost.clear();
        }
        self.picked_for = level;
        if ground != at {
            self.way = None;
            self.fails = 0;
            mind.ground = ground;
            mind.tally.grounds += u32::from(ground.is_some());
            let name = ground.and_then(|i| mind.shared.grounds.get(i));
            tracing::debug!(target: "ours::bots", bot = mind.index.0, level, ground = ?name.map(|g| (&g.name, g.entry)), "ground");
        }
        if ground.is_none() {
            // every ground is full or left out: those it found no way to get another chance, those
            // that killed it do not
            self.skip.clear();
            self.look_at = now + NO_GROUND;
            mind.no_ground.get_or_insert(now);
        } else {
            mind.no_ground = None;
        }
    }

    /// It leaves ground `i` and does not come back before `until`.
    fn avoid(&mut self, mind: &mut Mind, i: usize, until: u64) {
        self.skip.push((i, until));
        self.leave_ground(mind);
    }

    fn leave_ground(&mut self, mind: &mut Mind) {
        self.way = None;
        self.fails = 0;
        // its place there is given up when it picks the next one, at once
        mind.ground = None;
        self.look_at = 0;
    }

    /// The nearest monster it may hunt, claimed. `there`: it is on its ground.
    fn prey(&self, view: &View, mind: &Mind, there: bool) -> Option<Target> {
        let (now, level) = (view.tick, view.me.level);
        let own = mind.ground.and_then(|i| mind.shared.grounds.get(i));
        let takes = takes(&mind.habits, level, 0);
        let see = if there { SEE_M } else { SEE_ON_THE_WAY_M };
        let bosses: Vec<Place> = view
            .monsters
            .iter()
            .filter(|m| mind.is_boss(m))
            .map(|m| m.place)
            .collect();
        let fits = |m: &&Monster| {
            let kind = mind.shared.data.mover(m.kind);
            // its ground's own kind also when that is not in its levels: there was no better ground
            (takes.contains(&m.level) || there && own.is_some_and(|g| g.monster == m.kind))
                && far(view, m.place) <= see
                && kind.is_some_and(|k| k.killable != 0 && k.flying == 0)
                && !mind.leaves(m.id, now)
                && m.fighting
                    .is_none_or(|w| w == view.me.id || !fought_by_other(view, m))
                && !bosses
                    .iter()
                    .any(|b| b.distance(m.place).is_some_and(|d| d < BOSS_M))
        };
        let mut all: Vec<(f32, ObjId, Place)> = view
            .monsters
            .iter()
            .filter(fits)
            .map(|m| (far(view, m.place), m.id, m.place))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter()
            .find(|(_, id, _)| mind.shared.claim(*id, mind.index, false, now))
            .map(|(_, id, place)| Target {
                id,
                hit: false,
                place,
                from: now,
            })
    }

    /// Where to walk now: to its ground, about on it, or about here when it has none.
    fn goal(&self, view: &View, mind: &mut Mind, there: bool) -> Way {
        let own = mind.ground.and_then(|i| mind.shared.grounds.get(i));
        let (goal, near) = match own {
            Some(g) if !there => (g.entry, 3.0),
            Some(g) => {
                let (a, u, v) = (g.area, mind.dice.unit(), mind.dice.unit());
                let at = |low: f32, high: f32, u: f32| low + (high - low) * (0.1 + 0.8 * u);
                let to = Place {
                    world: a.world,
                    x: at(a.x1, a.x2, u),
                    z: at(a.z1, a.z2, v),
                };
                (to, 2.0)
            }
            None => {
                let me = view.me.place;
                let (sin, cos) = (mind.dice.unit() * std::f32::consts::TAU).sin_cos();
                let to = Place {
                    x: me.x + cos * STROLL_M,
                    z: me.z + sin * STROLL_M,
                    ..me
                };
                (to, 2.0)
            }
        };
        Way::new(goal, near)
    }
}

impl Behaviour for Hunt {
    fn name(&self) -> &'static str {
        "hunt"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let now = view.tick;
        if now < mind.idle_until {
            return Some(Actions::none());
        }
        if self.at != mind.ground {
            self.way = None;
            self.fails = 0;
            if mind.ground.is_none() {
                self.look_at = 0;
            }
        }
        self.choose(view, mind);
        self.at = mind.ground;
        let own = mind.ground.and_then(|i| mind.shared.grounds.get(i));
        let there = own.is_some_and(|g| within(&g.area, view.me.place, EDGE_M));
        if there {
            mind.lost.clear();
        }
        // the next one after a kill: that pause is over. One that comes in sight later is a new thing to react to
        let in_flow = std::mem::take(&mut mind.in_flow);
        if let Some(mut t) = self.prey(view, mind, there) {
            if !in_flow {
                t.from = now + mind.dice.ticks(mind.habits.react);
            }
            mind.target = Some(t);
            self.way = None;
            return Some(Actions::none());
        }
        let mut way = match self.way.take() {
            Some(way) => way,
            None => self.goal(view, mind, there),
        };
        match way.step(view, mind) {
            WayStep::Go(a) => {
                self.way = Some(way);
                return Some(a);
            }
            WayStep::There => {
                self.fails = 0;
                mind.pause(now);
            }
            WayStep::NoWay => {
                self.fails += 1;
                mind.pause(now);
                if let Some(i) = mind.ground
                    && (!there || self.fails >= FAILS)
                {
                    if !there && !mind.lost.contains(&i) {
                        mind.lost.push(i);
                    }
                    self.avoid(mind, i, now + NO_WAY);
                }
            }
        }
        Some(Actions::none())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{hunter, shared, view};
    use super::*;
    use crate::brain::Shared;
    use crate::types::Personality;
    use flyff_data::GameData;
    use flyff_data::props::mover::MoverProp;
    use std::sync::Arc;

    #[test]
    fn the_levels_it_looks_for_a_ground_by() {
        let all = [Personality::Noob, Personality::Casual, Personality::Pro];
        let of = |level, wider| all.map(|p| takes(&Habits::of(p), level, wider));
        assert_eq!(of(25, 0), [23..=25, 23..=26, 25..=27]);
        assert_eq!(of(25, WIDER), [19..=27, 19..=28, 21..=29]);
        assert_eq!(of(113, 0), [111..=113, 111..=114, 113..=115]);
        // from 115 on as one of 114
        for level in 114..=120 {
            assert_eq!(of(level, 0), [112..=114, 112..=115, 114..=116]);
            assert_eq!(of(level, WIDER), [108..=116, 108..=117, 110..=118]);
            assert_eq!(all.map(|p| likes(&Habits::of(p), level)), [113, 114, 115]);
        }
        assert_eq!(of(121, 0), [119..=121, 119..=122, 121..=123]);
    }

    /// A Pro of 120, right beside it.
    #[test]
    fn it_leaves_what_is_too_strong_for_the_highest_levels_alone() {
        let mut data = GameData::default();
        data.movers
            .insert(
                1,
                MoverProp {
                    id: 1,
                    killable: 1,
                    ..MoverProp::default()
                },
            )
            .unwrap();
        let old = shared();
        let shared = Arc::new(Shared::new(Arc::new(data), old.maps, old.grounds));
        let mut bot = hunter(&shared, 1);
        bot.mind.habits = Habits::of(Personality::Pro);
        let mut v = view(100, &[]);
        v.me.level = 120;
        let mut goes_for = |level| {
            v.monsters = vec![Monster {
                id: ObjId(level),
                kind: 1,
                level,
                place: v.me.place,
                aggressive: false,
                fighting: None,
            }];
            Hunt::default().prey(&v, &bot.mind, true).is_some()
        };
        assert!(goes_for(116));
        assert!(!goes_for(117));
        assert!(!goes_for(121));
    }

    #[test]
    fn a_ground_that_killed_it_stays_left_out_when_nothing_else_is_left() {
        let mut bot = hunter(&Arc::new(shared()), 1);
        let mut hunt = Hunt::default();
        bot.mind.ground = Some(3);
        bot.mind.killer = Some((3, DEATHS));
        hunt.skip.push((4, 10_000));
        // no grounds at all: nothing is found, and what had no way gets another chance
        hunt.choose(&view(100, &[]), &mut bot.mind);
        assert_eq!(bot.mind.ground, None);
        assert_eq!(bot.mind.deadly, [(3, 100 + DEADLY)]);
        assert!(hunt.skip.is_empty());
        hunt.choose(&view(99 + DEADLY, &[]), &mut bot.mind);
        assert_eq!(bot.mind.deadly.len(), 1, "forgotten too early");
        hunt.choose(&view(100 + DEADLY, &[]), &mut bot.mind);
        assert!(bot.mind.deadly.is_empty(), "never forgotten");
    }
}
