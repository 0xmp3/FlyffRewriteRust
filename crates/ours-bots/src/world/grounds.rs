//! The hunting [`Ground`]s from the loaded spawn data, and picking one for a level (#161).
//!
//! A ground is one kind of monster's spawn areas, joined where they touch. How many bots it holds ([`Ground::room`])
//! follows from how fast its monsters come back ([`Ground::supply`]).

use super::path::{Maps, portals_of};
use crate::types::{Area, Ground, Place};
use flyff_common::WorldId;
use flyff_common::defs::attribute::{
    RANK_BOSS, RANK_GUARD, RANK_MATERIAL, RANK_MIDBOSS, RANK_SUPER,
};
use flyff_common::defs::define::{OT_MOVER, RA_TOWN};
use flyff_common::defs::world::WI_WORLD_MADRIGAL;
use flyff_common::math::Vec3;
use flyff_data::GameData;
use flyff_data::props::mover::MoverProp;
use flyff_data::worlds::{RespawnDef, WorldFolderData};
use flyff_game::world::Continents;
use flyff_game::world::respawn::{AGGRESSIVE_MIN_LEVEL, effective_mover_count};
use std::ops::RangeInclusive;

/// Areas of one monster nearer to each other than this are one ground, metres.
const JOIN_M: f32 = 24.0;
/// A ground of joined areas is at most this long and wide, metres: a chain of areas would grow over half a continent.
const MAX_SIDE_M: f32 = 160.0;
/// Fewer monsters than this in the data are no hunting ground: a lone quest monster.
const MIN_MONSTERS: i32 = 3;
/// Monster levels above this are not real (the data's -1).
const MAX_LEVEL: u32 = 200;
/// What one bot kills in a minute (measured with the old bots: about one every 10 s).
const KILLS_PER_BOT: f32 = 6.0;
/// The most bots on one ground, however fast its monsters come back: more is no believable field.
const MAX_ROOM: u32 = 15;
/// A real player takes the room of this many bots, so that the bots leave it something to hunt.
pub const PLAYER_WEIGHT: u32 = 2;
/// How far a bot walks for a ground whose level is one nearer to the one it likes, metres.
const LEVEL_IN_METRES: f32 = 200.0;

/// The settings of the server that change its spawns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnRates {
    /// `gameplay.increased_spawn`: how many times more monsters than in the data.
    pub increased_spawn: f32,
    /// `rates.monster_aggressive`: the share of Madrigal's monsters that attack first.
    pub aggressive: f32,
}

impl Default for SpawnRates {
    /// Retail's.
    fn default() -> Self {
        Self {
            increased_spawn: 1.0,
            aggressive: 0.2,
        }
    }
}

/// Every hunting ground of the loaded data. A ground's index names it: the same as long as the server runs.
#[derive(Clone, Debug, Default)]
pub struct Grounds {
    list: Vec<Ground>,
    /// Each ground's continent, 0 for none. Between continents there is no way on foot.
    continents: Vec<u8>,
    borders: Continents,
}

/// What a bot wants of a ground.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    /// Where the bot is.
    pub from: Place,
    /// Its level.
    pub level: u32,
    /// The monster level it likes best.
    pub likes: u32,
    /// The monster levels it takes.
    pub takes: RangeInclusive<u32>,
    /// It also takes monsters above its own level that attack first.
    pub bold: bool,
    /// The ground it hunts on now: the place it takes up there is its own.
    pub at: Option<usize>,
    /// Grounds to leave out, by index: those it found no way to, for example. Else it would get the same one again.
    pub skip: Vec<usize>,
}

/// Who hunts where.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crowd {
    bots: Vec<u32>,
    players: Vec<u32>,
}

impl Crowd {
    /// One more bot that hunts on ground `i`, or is on its way there.
    pub fn add_bot(&mut self, i: usize) {
        add(&mut self.bots, i);
    }

    /// One more real player at `place`: it hunts on every ground there (grounds of different monsters overlap).
    pub fn add_player(&mut self, grounds: &Grounds, place: Place) {
        for (i, g) in grounds.list.iter().enumerate() {
            if contains(&g.area, place) {
                add(&mut self.players, i);
            }
        }
    }

    /// The bots on ground `i`.
    pub fn bots(&self, i: usize) -> u32 {
        self.bots.get(i).copied().unwrap_or(0)
    }

    /// The room taken on ground `i`: its bots, and its real players at [`PLAYER_WEIGHT`] each.
    pub fn taken(&self, i: usize) -> u32 {
        self.bots(i) + self.players.get(i).copied().unwrap_or(0) * PLAYER_WEIGHT
    }
}

fn add(counts: &mut Vec<u32>, i: usize) {
    if counts.len() <= i {
        counts.resize(i + 1, 0);
    }
    if let Some(n) = counts.get_mut(i) {
        *n += 1;
    }
}

impl Grounds {
    /// Builds the grounds of every loaded world. Left out: bosses, guards, flying monsters, monsters that cannot be
    /// killed, collectors' prey, lone quest monsters, spawns in a town or at a portal, and grounds without a spot that a
    /// walker can come to from the ground around it. (Whether there is a way from a town is only known once
    /// [`Maps::route`] was asked: a ground on an island is in the list.)
    pub fn build(data: &GameData, maps: &Maps, rates: SpawnRates) -> Self {
        let borders = Continents::from_registry(&data.worlds);
        let mut list = Vec::new();
        for folder in data.worlds.folders.values() {
            for world in &folder.world_ids {
                for ground in of_world(data, folder, WorldId(*world), rates) {
                    if let Some(entry) = maps.entry(&ground.area) {
                        list.push(Ground { entry, ..ground });
                    }
                }
            }
        }
        list.sort_by(|a, b| {
            let key = |g: &Ground| (g.area.world.0, g.level, g.monster);
            key(a)
                .cmp(&key(b))
                .then(a.area.x1.total_cmp(&b.area.x1))
                .then(a.area.z1.total_cmp(&b.area.z1))
        });
        let continents = list.iter().map(|g| continent(&borders, g.entry)).collect();
        Self {
            list,
            continents,
            borders,
        }
    }

    /// The grounds, by world, then level.
    pub fn list(&self) -> &[Ground] {
        &self.list
    }

    /// Ground `i`.
    pub fn get(&self, i: usize) -> Option<&Ground> {
        self.list.get(i)
    }

    /// The best ground with room for a bot, or `None`: then the bot can take more levels, or wait.
    ///
    /// Only grounds of its world and continent whose monsters it takes. **A ground where bots already hunt goes before an
    /// empty one:** monsters cost the server time only while a player is near, so bots on fewer grounds are cheaper. Not
    /// for free: players in a crowd cost time too, and [`Ground::room`] is never stretched for it. Then the level it
    /// likes best and the shortest way count.
    pub fn pick(&self, want: &Want, crowd: &Crowd) -> Option<usize> {
        let here = continent(&self.borders, want.from);
        self.list
            .iter()
            .zip(&self.continents)
            .enumerate()
            .filter(|(i, (g, c))| {
                !want.skip.contains(i)
                    && g.area.world == want.from.world
                    && **c == here
                    && want.takes.contains(&g.level)
                    && (want.bold || !g.aggressive || g.level <= want.level)
                    && self.has_room(*i, want.at, crowd)
            })
            .map(|(i, (g, _))| {
                let empty = crowd.bots(i) == 0 && want.at != Some(i);
                let off = g.level.abs_diff(want.likes) as f32;
                let way = want.from.distance(g.entry).unwrap_or(f32::MAX);
                (i, empty, off + way / LEVEL_IN_METRES)
            })
            .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(i, ..)| i)
    }

    /// Whether ground `i` has room for a bot that hunts on ground `at` now.
    pub fn has_room(&self, i: usize, at: Option<usize>, crowd: &Crowd) -> bool {
        // the bot's own place is counted in the crowd already
        let others = crowd.taken(i).saturating_sub(u32::from(at == Some(i)));
        self.list.get(i).is_some_and(|g| others < g.room)
    }
}

fn continent(borders: &Continents, p: Place) -> u8 {
    borders.continent_of(p.world, Vec3::new(p.x, 0.0, p.z))
}

/// One world's grounds; their entries are still the middle.
fn of_world(
    data: &GameData,
    folder: &WorldFolderData,
    world: WorldId,
    rates: SpawnRates,
) -> Vec<Ground> {
    let mut off_limits: Vec<Area> = folder
        .regions
        .iter()
        .filter(|r| r.attribute & RA_TOWN != 0)
        .map(|r| area_of(world, r.rect))
        .collect();
    // a monster beside a portal draws the bot into it
    off_limits.extend(portals_of(folder, world));
    let off_limits = |a: &Area| off_limits.iter().any(|t| gap(t, a) == 0.0);
    let joins = |a: &Area, b: &Area| {
        let both = union(a, b);
        gap(a, b) <= JOIN_M
            && both.x2 - both.x1 <= MAX_SIDE_M
            && both.z2 - both.z1 <= MAX_SIDE_M
            && !off_limits(&both)
    };
    // the data's monsters of each ground are counted beside it
    let mut grounds: Vec<(Ground, i32)> = Vec::new();
    for line in &folder.respawns {
        let Some(prey) = data.mover(line.index).filter(|m| is_prey(line, m)) else {
            continue;
        };
        let count = effective_mover_count(line.max_count, prey, rates.increased_spawn);
        let area = area_of(world, line.rect);
        if count <= 0 || off_limits(&area) {
            continue;
        }
        let mut new = Ground {
            monster: prey.id,
            name: prey.name.clone(),
            level: prey.level,
            aggressive: is_aggressive(line, prey, count, world, rates.aggressive),
            area,
            entry: middle(&area),
            supply: supply(count, line.time_s),
            room: 0,
        };
        let mut monsters = line.max_count;
        // a joined ground may touch the next one: again until it touches none
        while let Some(i) = grounds
            .iter()
            .position(|(g, _)| g.monster == new.monster && joins(&g.area, &new.area))
        {
            let (g, n) = grounds.swap_remove(i);
            new.area = union(&g.area, &new.area);
            new.supply += g.supply;
            new.aggressive |= g.aggressive;
            monsters += n;
        }
        grounds.push((new, monsters));
    }
    grounds
        .into_iter()
        .filter(|(_, monsters)| *monsters >= MIN_MONSTERS)
        .map(|(g, _)| Ground {
            room: room(g.supply),
            entry: middle(&g.area),
            ..g
        })
        .filter(|g| g.room > 0)
        .collect()
}

/// A monster to hunt, on a line that spawns monsters.
fn is_prey(line: &RespawnDef, m: &MoverProp) -> bool {
    line.obj_type == OT_MOVER
        && (1..=MAX_LEVEL).contains(&m.level)
        && m.flying == 0
        && m.killable != 0
        && !matches!(
            m.class,
            RANK_BOSS | RANK_MIDBOSS | RANK_SUPER | RANK_GUARD | RANK_MATERIAL
        )
}

/// Whether a line of `count` monsters has some that attack first (upstream's `aggressive_cap`).
fn is_aggressive(line: &RespawnDef, m: &MoverProp, count: i32, world: WorldId, rate: f32) -> bool {
    m.level >= AGGRESSIVE_MIN_LEVEL
        && if world.0 == WI_WORLD_MADRIGAL && !(count == 1 && line.max_attack_num == 1) {
            (count as f32 * rate) as i32 > 0
        } else {
            line.max_attack_num > 0
        }
}

/// The monsters a minute a spawn line gives when it is hunted bare (`time_s`: its time in the data).
///
/// The server looks at a line every `t * roll / 100 + 1` seconds, `roll` being 50 to 149 and `t` 0.7 * `time_s` / 2, and
/// fills it up by turns to all of its monsters and to half of them. (Three of the smallest monsters come back faster, by
/// a list of ids in the server's code: they give more than this says.)
pub fn supply(count: i32, time_s: u32) -> f32 {
    let t = f64::from(time_s as i16 as u16) * 0.7;
    let t = u32::from(t as u16 / 2);
    let pauses: u32 = (50..150).map(|roll| t * roll / 100 + 1).sum();
    let pause = pauses as f32 / 100.0;
    let count = count.max(0);
    let refill = (count + count / 2) as f32 / 2.0;
    refill * 60.0 / pause
}

/// The bots that `supply` monsters a minute feed.
fn room(supply: f32) -> u32 {
    ((supply / KILLS_PER_BOT).round() as u32).min(MAX_ROOM)
}

pub(super) fn area_of(world: WorldId, [a, b, c, d]: [i32; 4]) -> Area {
    Area {
        world,
        x1: a.min(c) as f32,
        z1: b.min(d) as f32,
        x2: a.max(c) as f32,
        z2: b.max(d) as f32,
    }
}

fn middle(a: &Area) -> Place {
    Place {
        world: a.world,
        x: (a.x1 + a.x2) * 0.5,
        z: (a.z1 + a.z2) * 0.5,
    }
}

fn contains(a: &Area, p: Place) -> bool {
    a.world == p.world && (a.x1..=a.x2).contains(&p.x) && (a.z1..=a.z2).contains(&p.z)
}

/// The distance between two areas of one world, 0 when they touch or overlap.
fn gap(a: &Area, b: &Area) -> f32 {
    let dx = (b.x1 - a.x2).max(a.x1 - b.x2).max(0.0);
    let dz = (b.z1 - a.z2).max(a.z1 - b.z2).max(0.0);
    dx.hypot(dz)
}

fn union(a: &Area, b: &Area) -> Area {
    Area {
        world: a.world,
        x1: a.x1.min(b.x1),
        z1: a.z1.min(b.z1),
        x2: a.x2.max(b.x2),
        z2: a.z2.max(b.z2),
    }
}
