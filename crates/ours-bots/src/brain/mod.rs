//! The brain: decides what a bot does. A list of behaviours, one per file, asked in order of priority (#163).
//!
//! [`Hunter`] is one bot's brain for one login; [`Shared`] is what the brains of one server know together: the grounds,
//! the maps, who hunts where, and which monster is whose.
//!
//! | Order | Behaviour | What it does |
//! | --- | --- | --- |
//! | 1 | [`death`] | lies there for a while, revives at the lodestar |
//! | 2 | [`rest`] | heals itself or eats when hurt, in a fight too; else stands still until the HP is back |
//! | 3 | [`fight`] | fights the monster it chose or the one that hits it, with its best skill; runs from what is too strong |
//! | 4 | [`loot`] | picks up what its own kills dropped |
//! | 5 | [`jobs`] | changes the job at level 15, and gets the first weapon of its class |
//! | 6 | [`points`] | spends stat points |
//! | 7 | [`skills`] | spends skill points, keeps its own buffs up |
//! | 8 | [`gear`] | wears what is better than what it has on; is given what is far behind |
//! | 9 | [`fashion`] | wears a costume (nothing yet) |
//! | 10 | [`supplies`] | goes to town, to sell and to buy |
//! | 11 | [`travel`] | goes to another continent when this one has no ground for it; is put on a ground it finds no way to |
//! | 12 | [`hunt`] | picks a ground, walks there, roams it and chooses the next monster |
//!
//! [`kit`] is no behaviour: it says what a finished set is.
//!
//! So the new ones have their turn only when the bot is alive, rested and out of a fight, with its loot picked up. The
//! job comes before the points, because a job change gives them back. What a skill does **in** a fight is [`fight`]'s.
//!
//! **Nothing waits without a limit.** A wait ends in one of three ways: what was awaited came, the body reports the end
//! of the action (it has a time limit for each), or the behaviour's own limit runs out. Each then goes on to something
//! else: another way round, another monster, another ground. [`Tally`] counts how often that was needed.

pub mod damage;
pub mod death;
pub mod fashion;
pub mod fight;
pub mod gear;
pub mod hunt;
pub mod jobs;
pub mod kit;
pub mod loot;
pub mod points;
pub mod rest;
pub mod skills;
pub mod supplies;
pub mod travel;

use crate::types::{
    Action, Actions, BotIndex, Brain, Class, End, Ended, Finery, Identity, Monster, Personality,
    Place, View,
};
use crate::world::grounds::{Crowd, Grounds};
use crate::world::path::{Maps, NoRoute};
use crate::world::shops::Shops;
use flyff_common::defs::attribute::{RANK_BOSS, RANK_GUARD, RANK_MIDBOSS, RANK_SUPER};
use flyff_common::{CharacterId, ObjId};
use flyff_data::GameData;
use flyff_rules::data::RulesData;
use flyff_sim::anim::motion_table::MotionTable;
use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Ticks in a second.
pub(crate) const SECOND: u64 = 15;

/// A claim that its bot has not renewed for this long is void. A bot renews its own at every tick.
const CLAIM_TICKS: u64 = 10 * SECOND;
/// How often a brain tells the others which real players it sees, and how long that counts.
const PLAYERS_EVERY: u64 = SECOND;
const PLAYERS_LAST: u64 = 30 * SECOND;
/// A bot that lost HP this long ago is still being hit: monsters swing about once in 2 seconds.
const HURT_TICKS: u64 = 4 * SECOND;
/// How it remembers where it came from: places this far apart, metres, and how many. A longer leap is no walk.
const CRUMB_M: f32 = 4.0;
const CRUMBS: usize = 8;
const LEAP_M: f32 = 20.0;
/// The newest stuck events that are kept.
const STUCK_LOG: usize = 64;

/// One thing a bot does (fight, loot, rest ...), as a small state that takes a step per tick.
///
/// Each tick the behaviours are asked in order of priority until one takes the tick; the ones after it are not asked.
/// So a behaviour cannot count on being asked every tick: it reads the time from [`View::tick`], and looks at the view
/// again before it goes on with what it had begun.
pub trait Behaviour: Send {
    /// Its name, for logs and tests.
    fn name(&self) -> &'static str;

    /// `None`: nothing to do, ask the next one. `Some`: this one takes the tick, also with no action in it (it waits
    /// for something, within a time limit of its own). `mind`: what the bot's behaviours know together.
    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions>;
}

// ---- what all brains share ----

/// What the brains of one server know together. One for all bots, behind an [`Arc`].
pub struct Shared {
    /// The loaded game data.
    pub data: Arc<GameData>,
    /// What the server's own rules read of it.
    pub rules: RulesData,
    /// The maps for finding ways.
    pub maps: Maps,
    /// The hunting grounds.
    pub grounds: Grounds,
    /// The shopkeepers. Without any no bot goes to town, and none is given gear.
    pub shops: Shops,
    /// The animations: how long a cast takes and how often it hits ([`Shared::with_motions`]).
    pub motions: Option<Arc<MotionTable>>,
    /// What looks at the map have cost.
    pub spent: Spent,
    finery: Mutex<Finery>,
    board: Mutex<Board>,
}

/// Who does what.
#[derive(Default)]
struct Board {
    /// Which bot goes for which monster.
    claims: HashMap<ObjId, Claim>,
    /// The ground each bot hunts on, or is on its way to.
    hunting: BTreeMap<BotIndex, usize>,
    /// The bots' own characters: every other player is a real one.
    bots: HashSet<CharacterId>,
    /// Where the bots saw real players, and when.
    players: BTreeMap<CharacterId, (Place, u64)>,
}

struct Claim {
    by: BotIndex,
    /// The tick it was last renewed.
    at: u64,
    /// Its bot has hit the monster already.
    hit: bool,
}

impl Shared {
    /// For the brains of a server with this data.
    pub fn new(data: Arc<GameData>, maps: Maps, grounds: Grounds) -> Self {
        Self {
            rules: RulesData::from_game_data(&data),
            data,
            maps,
            grounds,
            shops: Shops::default(),
            motions: None,
            spent: Spent::default(),
            finery: Mutex::default(),
            board: Mutex::default(),
        }
    }

    /// Whether the bots have costumes and upgraded sets, and how many of them. The defaults until the host has said.
    pub fn finery(&self) -> Finery {
        *self.finery.lock()
    }

    /// Changes that for all bots, from their next look on. The host does it before the first bot comes.
    pub fn set_finery(&self, finery: Finery) {
        *self.finery.lock() = finery;
    }

    /// With these shopkeepers.
    pub fn with_shops(self, shops: Shops) -> Self {
        Self { shops, ..self }
    }

    /// With the server's animations (`ServerDerived::motions`). Without them every skill is taken for a single hit.
    pub fn with_motions(mut self, motions: Option<Arc<MotionTable>>) -> Self {
        self.motions = motions;
        self
    }

    /// Bot `by` goes for `monster`. `false`: another bot does already. `hit`: `by` has hit it.
    fn claim(&self, monster: ObjId, by: BotIndex, hit: bool, now: u64) -> bool {
        let mut board = self.board.lock();
        if let Some(c) = board.claims.get(&monster)
            && c.by != by
            && now.saturating_sub(c.at) <= CLAIM_TICKS
        {
            return false;
        }
        board.claims.insert(monster, Claim { by, at: now, hit });
        true
    }

    /// Bot `by` goes for `monster` because it is attacked by it: then it is its own, unless another bot has hit it.
    fn claim_attacker(&self, monster: ObjId, by: BotIndex, now: u64) -> bool {
        let mut board = self.board.lock();
        if board.claims.get(&monster).is_some_and(|c| !c.hit) {
            board.claims.remove(&monster);
        }
        drop(board);
        self.claim(monster, by, false, now)
    }

    fn release(&self, monster: ObjId, by: BotIndex) {
        let mut board = self.board.lock();
        if board.claims.get(&monster).is_some_and(|c| c.by == by) {
            board.claims.remove(&monster);
        }
    }

    /// Picks a ground with `choose` and puts the bot down for it in one go, so that two bots never take its last place.
    fn settle(
        &self,
        by: BotIndex,
        now: u64,
        choose: impl FnOnce(&Grounds, &Crowd) -> Option<usize>,
    ) -> Option<usize> {
        let mut board = self.board.lock();
        let mut crowd = Crowd::default();
        for i in board.hunting.values() {
            crowd.add_bot(*i);
        }
        board
            .players
            .retain(|_, (_, at)| now.saturating_sub(*at) <= PLAYERS_LAST);
        for (place, _) in board.players.values() {
            crowd.add_player(&self.grounds, *place);
        }
        let ground = choose(&self.grounds, &crowd);
        match ground {
            Some(i) => board.hunting.insert(by, i),
            None => board.hunting.remove(&by),
        };
        ground
    }

    /// A real player is in the bot's sight, and so may see the bot.
    fn is_watched(&self, view: &View) -> bool {
        let board = self.board.lock();
        let mut players = view.players.iter();
        players.any(|p| !board.bots.contains(&p.character))
    }

    /// Notes where the real players in `view` are.
    fn note_players(&self, view: &View) {
        let mut board = self.board.lock();
        for p in &view.players {
            if !board.bots.contains(&p.character) {
                board.players.insert(p.character, (p.place, view.tick));
            }
        }
    }

    /// The straight way from the bot to `to` is open. Without a map every way is.
    fn clear(&self, view: &View, to: Place) -> bool {
        let began = Instant::now();
        let open = match self.maps.search(view.me.place, view.me.y, to) {
            Ok(s) => s.is_straight(),
            Err(why) => why == NoRoute::NoMap,
        };
        self.spent.lines.add(began);
        open
    }

    /// The straight way from the bot to `to` leads into a portal.
    fn is_portal_between(&self, view: &View, to: Place) -> bool {
        let search = self.maps.search(view.me.place, view.me.y, to);
        search.is_ok_and(|s| s.meets_portal())
    }
}

/// What the dearest looks at the map have cost all bots together, for measurements.
#[derive(Debug, Default)]
pub struct Spent {
    /// Whether a straight way is open.
    pub lines: Clocked,
    /// The last step of a search for a way, which also straightens its legs.
    pub legs: Clocked,
}

/// How often something was done, and the nanoseconds of all times and of the longest.
#[derive(Debug, Default)]
pub struct Clocked([AtomicU64; 3]);

impl Clocked {
    fn add(&self, began: Instant) {
        let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let [times, all, longest] = &self.0;
        times.fetch_add(1, Ordering::Relaxed);
        all.fetch_add(ns, Ordering::Relaxed);
        longest.fetch_max(ns, Ordering::Relaxed);
    }

    /// Times, all nanoseconds and the longest since the last call.
    pub fn take(&self) -> [u64; 3] {
        self.0.each_ref().map(|n| n.swap(0, Ordering::Relaxed))
    }
}

// ---- how a bot is ----

/// How a personality plays. The levels and shares are those of the old bots, tuned in play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Habits {
    /// Out of a fight it rests when its HP is below this share.
    pub rest_below: f32,
    /// ... until it is back at this share.
    pub rest_until: f32,
    /// In a fight it eats when its HP is below this share.
    pub eat_below: f32,
    /// The most levels above its own that it attacks.
    pub above: u32,
    /// The most levels below its own.
    pub below: u32,
    /// The monster level it likes best, from its own.
    pub likes: i32,
    /// Monsters above its level that attack first do not keep it from a ground.
    pub bold: bool,
    /// It runs from a fight that goes badly.
    pub careful: bool,
    /// Ticks from seeing something to doing something about it, at least and at most.
    pub react: (u64, u64),
    /// Ticks between two things it does, at least and at most.
    pub idle: (u64, u64),
    /// Ticks from a kill to going for the next monster in sight, at least and at most: one pause, in place of `idle` and
    /// `react` one after the other. In a hunt a player has the next one in view already.
    pub next: (u64, u64),
}

impl Habits {
    /// Those of `p`.
    pub fn of(p: Personality) -> Self {
        match p {
            Personality::Noob => Self {
                rest_below: 0.2,
                rest_until: 0.7,
                eat_below: 0.25,
                above: 0,
                below: 2,
                likes: -1,
                bold: false,
                careful: false,
                react: (8, 20),
                idle: (15, 60),
                next: (8, 22),
            },
            Personality::Casual => Self {
                rest_below: 0.35,
                rest_until: 0.9,
                eat_below: 0.4,
                above: 1,
                below: 2,
                likes: 0,
                bold: false,
                careful: true,
                react: (5, 12),
                idle: (8, 35),
                next: (4, 12),
            },
            Personality::Pro => Self {
                rest_below: 0.5,
                rest_until: 0.9,
                eat_below: 0.4,
                above: 2,
                below: 0,
                likes: 1,
                bold: true,
                careful: true,
                react: (3, 7),
                idle: (3, 15),
                next: (2, 6),
            },
        }
    }

    /// The monster levels a bot of `level` hunts.
    pub fn takes(&self, level: u32) -> RangeInclusive<u32> {
        level.saturating_sub(self.below).max(1)..=level + self.above
    }
}

/// A bot's own small random numbers (SplitMix64): the same bot does the same in the same world.
#[derive(Clone, Debug)]
pub(crate) struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = self.0;
        let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// From 0 up to, not including, 1.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// From `low` to `high`, both included.
    pub fn ticks(&mut self, (low, high): (u64, u64)) -> u64 {
        low + self.next() % (high.saturating_sub(low) + 1)
    }
}

// ---- what a bot has in mind ----

/// What stopped a bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StuckKind {
    /// A walk that ended against something. It steps aside and looks for another way.
    Walk,
    /// No way was found in time from where it stands. It looks once more from a few steps away.
    Search,
    /// The map says of several goals in a row that there is no way: it is the bot's own spot that is closed off. It walks
    /// out of there without the map, first back to where it came from.
    Pocket,
    /// No way was found to a place, or too many walks on it failed. It goes somewhere else.
    NoWay,
    /// A monster it could not reach or hit in time. It takes another one.
    Fight,
    /// An item it could not walk to. It leaves it.
    Loot,
}

/// One time a bot was stuck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stuck {
    /// When.
    pub tick: u64,
    /// What stopped it.
    pub kind: StuckKind,
    /// Where it was.
    pub at: Place,
    /// Where it wanted to go.
    pub goal: Place,
    /// [`StuckKind::Search`] and [`StuckKind::NoWay`]: what the search for a way said; `None`: it took too long.
    pub why: Option<NoRoute>,
}

/// What a bot has done since it logged in, for logs and tests.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    /// Monsters killed.
    pub kills: u32,
    /// Times it died.
    pub deaths: u32,
    /// Times it ate.
    pub meals: u32,
    /// Times it stood still to recover.
    pub rests: u32,
    /// Items and penya picked up.
    pub looted: u32,
    /// Drops of its own it did not get: no room, another's, out of reach.
    pub loot_left: u32,
    /// Stat points spent.
    pub points: u32,
    /// Skills cast: attacks, buffs and heals.
    pub casts: u32,
    /// Drinks for MP and FP.
    pub drinks: u32,
    /// Grounds it chose.
    pub grounds: u32,
    /// Monsters it left because somebody else fought them.
    pub left_to_others: u32,
    /// Times it ran from a fight.
    pub fled: u32,
    /// Times each thing stopped it.
    pub stuck: BTreeMap<StuckKind, u32>,
    /// The newest of those times.
    pub stuck_log: Vec<Stuck>,
    /// Its gear and supplies.
    pub town: supplies::Counts,
    /// Its journeys.
    pub travel: travel::Counts,
}

/// The monster a bot goes for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// Which.
    pub id: ObjId,
    /// The bot has hit it.
    pub hit: bool,
    /// Where it was last seen.
    pub place: Place,
    /// It does nothing about it before this tick.
    pub from: u64,
}

/// What the behaviours of one bot know together.
pub struct Mind {
    /// What all bots know.
    pub shared: Arc<Shared>,
    /// Which bot it is.
    pub index: BotIndex,
    /// What it is meant to become.
    pub class: Class,
    /// 0 male, 1 female.
    pub sex: u8,
    /// How it plays.
    pub habits: Habits,
    /// What it has done.
    pub tally: Tally,
    /// The monster it goes for: [`hunt`] chooses it, [`fight`] fights it.
    pub target: Option<Target>,
    /// The ground it hunts on.
    pub ground: Option<usize>,
    /// It is on a trip to town, and goes back at this tick at the latest, whatever it is doing ([`supplies::LONGEST`]).
    trip: Option<u64>,
    /// A Blinkwing that [`travel`] needs: [`supplies`] goes and buys one.
    errand: Option<u32>,
    /// Since when [`hunt`] has found no ground at all for it.
    no_ground: Option<u64>,
    /// Grounds in a row that it found no way to.
    lost: Vec<usize>,
    /// Grounds that killed it: left out until then.
    deadly: Vec<(usize, u64)>,
    /// The ground it last died on or for, and how often in a row. (It may revive on another continent and lose that ground.)
    killer: Option<(usize, u32)>,
    /// Where its own kills fell, and when: what lies there is its own.
    kills: Vec<(Place, u64)>,
    /// Drops it did not get and does not try for again.
    no_loot: Vec<ObjId>,
    /// Monsters to leave alone, until when.
    left: HashMap<ObjId, u64>,
    /// It starts nothing new before this tick.
    idle_until: u64,
    /// It has killed a monster and not looked for the next one since: it goes for that one without another moment.
    in_flow: bool,
    /// How often it has looked at the world. Not the ticks: a busy thread misses some.
    looks: u64,
    /// The last tick in which it lost HP, and its HP then: something hits it.
    hurt_at: Option<u64>,
    hp: i32,
    /// Its cooldowns, and the weapon it has taken off for a buff.
    casts: skills::Casts,
    /// Where it came from: places at least [`CRUMB_M`] apart, the newest last.
    crumbs: Vec<Place>,
    /// Where the map last said that there is no way to a goal, and which goal.
    closed: Option<(Place, Place)>,
    /// Since the last way it found: spots that were closed off, and the directions it tried to get out.
    pocket: Vec<Place>,
    pocket_tries: u32,
    pub(crate) dice: Dice,
}

impl Mind {
    /// Takes in what every tick shows.
    fn look(&mut self, view: &View) {
        self.looks += 1;
        self.casts.hear(view, &self.shared.data);
        let cast = |e: &&Ended| matches!(e.action, Action::CastSkill { .. }) && e.end == End::Done;
        self.tally.casts += view.ended.iter().filter(cast).count() as u32;
        let (hp, here) = (view.me.hp.now, view.me.place);
        if hp < self.hp {
            self.hurt_at = Some(view.tick);
        }
        self.hp = hp;
        let last = self.crumbs.last().map(|p| p.distance(here));
        // put somewhere else: the way back is no way
        if last.is_some_and(|d| d.is_none_or(|d| d > LEAP_M)) {
            self.crumbs.clear();
        }
        if last.flatten().is_none_or(|d| d >= CRUMB_M) {
            if self.crumbs.len() >= CRUMBS {
                self.crumbs.remove(0);
            }
            self.crumbs.push(here);
        }
    }

    /// Something has hit it just now.
    fn is_hurt(&self, now: u64) -> bool {
        self.hurt_at
            .is_some_and(|at| now.saturating_sub(at) <= HURT_TICKS)
    }

    /// Takes a place on the ground that `choose` picks, and returns what came with it. Without one its place stays where it is.
    fn reserve<T>(
        &self,
        now: u64,
        choose: impl FnOnce(&Grounds, &Crowd) -> Option<(usize, T)>,
    ) -> Option<T> {
        let mut found = None;
        self.shared.settle(self.index, now, |grounds, crowd| {
            let Some((ground, with)) = choose(grounds, crowd) else {
                return self.ground;
            };
            found = Some(with);
            Some(ground)
        });
        found
    }

    /// It has a place on no ground any more.
    fn release_ground(&self) {
        self.shared.board.lock().hunting.remove(&self.index);
    }

    /// Going for `target` is over.
    fn drop_target(&mut self) {
        if let Some(t) = self.target.take() {
            self.shared.release(t.id, self.index);
        }
    }

    /// Going for its target is over, and it leaves that monster alone for `ticks`.
    fn leave_target(&mut self, now: u64, ticks: u64) {
        if let Some(t) = self.target {
            self.left.insert(t.id, now + ticks);
        }
        self.drop_target();
    }

    fn leaves(&self, monster: ObjId, now: u64) -> bool {
        self.left.get(&monster).is_some_and(|until| *until > now)
    }

    fn stuck(&mut self, view: &View, kind: StuckKind, goal: Place, why: Option<NoRoute>) {
        let s = Stuck {
            tick: view.tick,
            kind,
            at: view.me.place,
            goal,
            why,
        };
        tracing::debug!(target: "ours::bots", bot = self.index.0, ?kind, at = ?s.at, ?goal, ?why, "stuck");
        *self.tally.stuck.entry(kind).or_default() += 1;
        if self.tally.stuck_log.len() >= STUCK_LOG {
            self.tally.stuck_log.remove(0);
        }
        self.tally.stuck_log.push(s);
    }

    /// A moment before it starts something new.
    fn pause(&mut self, now: u64) {
        self.idle_until = self.idle_until.max(now + self.dice.ticks(self.habits.idle));
    }

    /// The short pause after a kill.
    fn pause_after_kill(&mut self, now: u64) {
        self.idle_until = self.idle_until.max(now + self.dice.ticks(self.habits.next));
        self.in_flow = true;
    }

    /// A monster that is too strong for a bot of `level`: a boss, or far above it.
    fn is_too_strong(&self, m: &Monster, level: u32) -> bool {
        const TOO_STRONG: u32 = 4;
        m.level > level + self.habits.above + TOO_STRONG || self.is_boss(m)
    }

    fn is_boss(&self, m: &Monster) -> bool {
        self.shared
            .data
            .mover(m.kind)
            .is_some_and(|p| matches!(p.class, RANK_BOSS | RANK_MIDBOSS | RANK_SUPER | RANK_GUARD))
    }
}

/// Another player than the bot itself is at this monster: one it trades hits with, alive and still near it.
pub(crate) fn fought_by_other(view: &View, m: &Monster) -> bool {
    /// A player further away than this has left its monster.
    const NEAR_M: f32 = 25.0;
    m.fighting.is_some_and(|who| {
        who != view.me.id
            && view.players.iter().any(|p| {
                p.id == who && !p.dead && p.place.distance(m.place).is_some_and(|d| d < NEAR_M)
            })
    })
}

/// The distance from the bot to `p`; far away when it is in another world.
pub(crate) fn far(view: &View, p: Place) -> f32 {
    view.me.place.distance(p).unwrap_or(f32::MAX)
}

/// The brain of a bot that hunts like a low-level player.
pub struct Hunter {
    mind: Mind,
    character: CharacterId,
    behaviours: Vec<Box<dyn Behaviour>>,
    doing: &'static str,
    players_at: u64,
}

impl Hunter {
    /// The brain for one login of bot `who`, played as `character`.
    pub fn new(shared: Arc<Shared>, who: &Identity, character: CharacterId) -> Self {
        shared.board.lock().bots.insert(character);
        Self {
            mind: Mind {
                shared,
                index: who.index,
                class: who.class,
                sex: who.sex,
                habits: Habits::of(who.personality),
                tally: Tally::default(),
                target: None,
                ground: None,
                trip: None,
                errand: None,
                no_ground: None,
                lost: Vec::new(),
                deadly: Vec::new(),
                killer: None,
                kills: Vec::new(),
                no_loot: Vec::new(),
                left: HashMap::new(),
                idle_until: 0,
                in_flow: false,
                looks: 0,
                hurt_at: None,
                hp: 0,
                casts: skills::Casts::default(),
                crumbs: Vec::new(),
                closed: None,
                pocket: Vec::new(),
                pocket_tries: 0,
                dice: Dice(u64::from(who.index.0) << 32 | 0x4255_4E54),
            },
            character,
            behaviours: vec![
                Box::<death::Death>::default(),
                Box::<rest::Rest>::default(),
                Box::<fight::Fight>::default(),
                Box::<loot::Loot>::default(),
                Box::<jobs::Jobs>::default(),
                Box::new(points::Points::new(who.personality)),
                Box::<skills::Skills>::default(),
                Box::<gear::Gear>::default(),
                Box::<fashion::Fashion>::default(),
                Box::<supplies::Supplies>::default(),
                Box::<travel::Travel>::default(),
                Box::<hunt::Hunt>::default(),
            ],
            doing: "",
            players_at: 0,
        }
    }

    /// What it has done so far.
    pub fn tally(&self) -> &Tally {
        &self.mind.tally
    }

    /// The behaviour that took the last tick.
    pub fn doing(&self) -> &'static str {
        self.doing
    }

    /// The monster it goes for.
    pub fn target(&self) -> Option<Target> {
        self.mind.target
    }

    /// The ground it hunts on ([`Grounds::get`]).
    pub fn ground(&self) -> Option<usize> {
        self.mind.ground
    }
}

impl Brain for Hunter {
    fn step(&mut self, view: &View) -> Actions {
        let now = view.tick;
        if now >= self.players_at {
            self.players_at = now + PLAYERS_EVERY;
            self.mind.shared.note_players(view);
            self.mind.left.retain(|_, until| *until > now);
        }
        if let Some(t) = self.mind.target {
            let (shared, index) = (&self.mind.shared, self.mind.index);
            if !shared.claim(t.id, index, t.hit, now) {
                self.mind.target = None;
            }
        }
        self.mind.look(view);
        let mut actions = Actions::none();
        // it has been in town for too long: nothing but the way back counts
        let late = self.mind.trip.is_some_and(|until| now >= until);
        let back = |b: &dyn Behaviour| matches!(b.name(), "death" | "supplies");
        for b in &mut self.behaviours {
            if late && !back(b.as_ref()) {
                continue;
            }
            if let Some(a) = b.step(view, &mut self.mind) {
                self.doing = b.name();
                actions = a;
                break;
            }
        }
        actions
    }
}

impl Hunter {
    /// It begins on ground `i`, its home, and has its place there from the first tick on. Without this it would go wherever
    /// other bots hunt already. It leaves like any other ground: when it is too full, for example.
    pub fn at_home(mut self, i: usize) -> Self {
        self.mind.ground = Some(i);
        let mut board = self.mind.shared.board.lock();
        board.hunting.insert(self.mind.index, i);
        drop(board);
        self
    }
}

impl Drop for Hunter {
    /// The bot leaves the world: its monster and its place on the ground are free.
    fn drop(&mut self) {
        self.mind.drop_target();
        let mut board = self.mind.shared.board.lock();
        board.hunting.remove(&self.mind.index);
        board.bots.remove(&self.character);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::types::{Gauge, Me, Player, Stats};
    use flyff_common::WorldId;

    pub(super) fn shared() -> Shared {
        Shared::new(
            Arc::new(GameData::default()),
            Maps::default(),
            Grounds::default(),
        )
    }

    #[test]
    fn the_behaviours_are_asked_in_this_order() {
        let h = hunter(&Arc::new(shared()), 1);
        let names: Vec<_> = h.behaviours.iter().map(|b| b.name()).collect();
        let first = ["death", "rest", "fight", "loot", "jobs", "points"];
        let then = ["skills", "gear", "fashion", "supplies", "travel", "hunt"];
        assert_eq!(names, [&first[..], &then].concat());
    }

    #[test]
    fn a_monster_belongs_to_one_bot() {
        let (s, m) = (shared(), ObjId(7));
        let (a, b) = (BotIndex(1), BotIndex(2));
        assert!(s.claim(m, a, false, 100));
        assert!(!s.claim(m, b, false, 100), "taken twice");
        // another bot's release changes nothing
        s.release(m, b);
        assert!(!s.claim(m, b, false, 100), "released by another");
        // renewed, it stays; forgotten, it does not
        assert!(s.claim(m, a, false, 200));
        assert!(!s.claim(m, b, false, 200 + CLAIM_TICKS));
        assert!(s.claim(m, b, false, 201 + CLAIM_TICKS));
        s.release(m, b);
        assert!(s.claim(m, a, false, 201 + CLAIM_TICKS), "not released");
    }

    #[test]
    fn an_attacker_is_taken_over_until_it_was_hit() {
        let (s, m) = (shared(), ObjId(7));
        let (a, b) = (BotIndex(1), BotIndex(2));
        assert!(s.claim(m, a, false, 0));
        assert!(s.claim_attacker(m, b, 0), "it attacks b, and a is far");
        assert!(!s.claim(m, a, false, 0), "still a's");
        assert!(s.claim(m, b, true, 0));
        assert!(!s.claim_attacker(m, a, 0), "b has hit it");
    }

    fn place(x: f32) -> Place {
        Place {
            world: WorldId(1),
            x,
            z: 0.0,
        }
    }

    /// What a bot sees that stands beside `players`.
    pub(crate) fn view(tick: u64, players: &[u32]) -> View {
        let gauge = Gauge { now: 10, max: 10 };
        View {
            tick,
            me: Me {
                id: ObjId(1),
                place: place(0.0),
                y: 0.0,
                dead: false,
                sitting: false,
                hp: gauge,
                mp: gauge,
                fp: gauge,
                level: 1,
                job: 0,
                skills: Vec::new(),
                skill_points: 0,
                buffs: Vec::new(),
                exp: 0,
                exp_stopped: false,
                stats: Stats::default(),
                stat_points: 0,
                gold: 0,
                bag: Vec::new(),
            },
            monsters: Vec::new(),
            npcs: Vec::new(),
            players: players
                .iter()
                .map(|c| Player {
                    id: ObjId(100 + c),
                    character: CharacterId(*c),
                    name: String::new(),
                    level: 1,
                    place: place(5.0),
                    dead: false,
                })
                .collect(),
            items: Vec::new(),
            pending: Vec::new(),
            ended: Vec::new(),
        }
    }

    pub(super) fn hunter(shared: &Arc<Shared>, i: u32) -> Hunter {
        let who = Identity {
            index: BotIndex(i),
            name: String::new(),
            sex: 0,
            personality: Personality::Casual,
            class: Class::Blade,
        };
        Hunter::new(Arc::clone(shared), &who, CharacterId(i))
    }

    #[test]
    fn real_players_are_remembered_for_a_while_and_a_bot_that_leaves_is_not() {
        let s = Arc::new(shared());
        let (mut a, b) = (hunter(&s, 1), hunter(&s, 2));
        // bot 2 and a real player beside bot 1
        a.step(&view(100, &[2, 50]));
        let known = || s.board.lock().players.keys().copied().collect::<Vec<_>>();
        assert_eq!(known(), [CharacterId(50)]);
        let settle = |now| s.settle(BotIndex(1), now, |_, _| Some(3));
        settle(100 + PLAYERS_LAST);
        assert_eq!(known().len(), 1, "forgotten too early");
        settle(101 + PLAYERS_LAST);
        assert!(known().is_empty(), "never forgotten");
        // its place and its monster are free once it is gone
        assert!(s.claim(ObjId(7), BotIndex(1), true, 0));
        a.mind.target = Some(Target {
            id: ObjId(7),
            hit: true,
            place: place(1.0),
            from: 0,
        });
        drop(a);
        let board = s.board.lock();
        assert!(board.hunting.is_empty() && board.claims.is_empty());
        assert_eq!(board.bots, HashSet::from([CharacterId(2)]));
        drop(board);
        drop(b);
    }

    #[test]
    fn a_bot_has_its_place_at_home_from_the_first_tick_on() {
        let s = Arc::new(shared());
        let h = hunter(&s, 1).at_home(3);
        assert_eq!(h.ground(), Some(3));
        // the others count it there
        let there = |by| {
            let mut n = 0;
            s.settle(BotIndex(by), 0, |_, crowd| {
                n = crowd.bots(3);
                None
            });
            n
        };
        assert_eq!(there(2), 1);
        drop(h);
        assert_eq!(there(2), 0);
    }

    /// One who lies dead beside the monster, or who ran away from it, fights it no more.
    #[test]
    fn a_monster_is_anothers_while_that_one_is_alive_and_near() {
        let mut v = view(0, &[50]);
        let monster = |fighting| Monster {
            id: ObjId(7),
            kind: 1,
            level: 1,
            place: place(8.0),
            aggressive: false,
            fighting,
        };
        let other = monster(Some(v.players[0].id));
        assert!(fought_by_other(&v, &other));
        assert!(!fought_by_other(&v, &monster(None)));
        assert!(!fought_by_other(&v, &monster(Some(v.me.id))));
        v.players[0].dead = true;
        assert!(!fought_by_other(&v, &other), "by a dead one");
        v.players[0].dead = false;
        v.players[0].place = place(40.0);
        assert!(!fought_by_other(&v, &other), "from far away");
        v.players.clear();
        assert!(!fought_by_other(&v, &other), "by one out of sight");
    }

    #[test]
    fn the_levels_a_bot_hunts() {
        let takes = |p, level| Habits::of(p).takes(level);
        assert_eq!(takes(Personality::Noob, 1), 1..=1);
        assert_eq!(takes(Personality::Noob, 9), 7..=9);
        assert_eq!(takes(Personality::Casual, 9), 7..=10);
        assert_eq!(takes(Personality::Pro, 9), 9..=11);
    }

    #[test]
    fn pauses_stay_within_their_limits_and_differ() {
        let mut d = Dice(1);
        let seen: HashSet<u64> = (0..500).map(|_| d.ticks((3, 7))).collect();
        assert_eq!(seen, (3..=7).collect());
        assert!((0..500).map(|_| d.unit()).all(|u| (0.0..1.0).contains(&u)));
    }
}
