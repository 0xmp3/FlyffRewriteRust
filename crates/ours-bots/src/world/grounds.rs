//! The hunting [`Ground`]s from the loaded spawn data, and picking one for a level (#161).
//!
//! A ground is one kind of monster's spawn areas, joined where they touch. How many bots it holds ([`Ground::room`])
//! follows from how fast its monsters come back ([`Ground::supply`]). Different monsters that live on one spot share the room
//! there: [`share_room`].

use super::path::{Maps, portals_of};
use crate::types::{Area, BotIndex, Ground, Place};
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
/// The most bots on one spot, however many monsters it has and however fast they come back: more is no believable field.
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

/// A ground on another continent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Far {
    /// Which.
    pub ground: usize,
    /// The landing on its continent, by index; `None`: there is none.
    pub landing: Option<usize>,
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
        share_room(&mut list);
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
        let here = self.continent(want.from);
        self.best(want, crowd, want.from, |c| c == here)
            .map(|(i, _)| i)
    }

    /// The best ground on the continents that `on` allows, for a bot that comes from `from`, and how good it is: less is
    /// better.
    fn best(
        &self,
        want: &Want,
        crowd: &Crowd,
        from: Place,
        on: impl Fn(u8) -> bool,
    ) -> Option<(usize, (bool, f32))> {
        self.list
            .iter()
            .zip(&self.continents)
            .enumerate()
            .filter(|(i, (_, c))| {
                !want.skip.contains(i)
                    && on(**c)
                    && self.suits(*i, want)
                    && self.has_room(*i, want.at, crowd)
            })
            .map(|(i, (g, _))| {
                let empty = crowd.bots(i) == 0 && want.at != Some(i);
                let off = g.level.abs_diff(want.likes) as f32;
                let way = from.distance(g.entry).unwrap_or(f32::MAX);
                (i, (empty, off + way / LEVEL_IN_METRES))
            })
            .min_by(|(_, a), (_, b)| better(a, b))
    }

    /// Ground `i` is in the bot's world, and the bot takes its monsters.
    pub fn suits(&self, i: usize, want: &Want) -> bool {
        self.get(i).is_some_and(|g| {
            g.area.world == want.from.world
                && want.takes.contains(&g.level)
                && (want.bold || !g.aggressive || g.level <= want.level)
        })
    }

    /// The continent of `p`; 0: none.
    pub fn continent(&self, p: Place) -> u8 {
        continent(&self.borders, p)
    }

    /// The bot's continent has a ground that suits it, with room or without.
    pub fn any(&self, want: &Want) -> bool {
        let here = self.continent(want.from);
        let mut all = self.continents.iter().enumerate();
        all.any(|(i, c)| *c == here && self.suits(i, want))
    }

    /// The best ground with room on another continent. First come those that one of the `landings` is on: there the way
    /// counts from the landing. `closed`: not on that continent.
    pub fn pick_far(
        &self,
        want: &Want,
        landings: &[Place],
        closed: Option<u8>,
        crowd: &Crowd,
    ) -> Option<Far> {
        let here = self.continent(want.from);
        let open = |c: u8| c != here && c != 0 && Some(c) != closed;
        let reached: Vec<u8> = landings.iter().map(|p| self.continent(*p)).collect();
        let by_landing = landings.iter().zip(&reached).enumerate();
        by_landing
            .filter(|(_, (_, c))| open(**c))
            .filter_map(|(n, (from, c))| Some((n, self.best(want, crowd, *from, |x| x == *c)?)))
            .min_by(|(_, (_, a)), (_, (_, b))| better(a, b))
            .map(|(n, (ground, _))| Far {
                ground,
                landing: Some(n),
            })
            .or_else(|| {
                let on = |c: u8| open(c) && !reached.contains(&c);
                let (ground, _) = self.best(want, crowd, want.from, on)?;
                Some(Far {
                    ground,
                    landing: None,
                })
            })
    }

    /// Where the server puts `bot` on ground `i`: near its entry, not all bots on one spot, on whole metres.
    pub fn arrival(&self, maps: &Maps, i: usize, bot: BotIndex) -> Place {
        /// So many spots, and how many of them it tries.
        const SPOTS: u32 = 12;
        const TRIES: u32 = 3;
        let Some(g) = self.get(i) else {
            return Place {
                world: WorldId(WI_WORLD_MADRIGAL),
                x: 0.0,
                z: 0.0,
            };
        };
        let spot = |k: u32| {
            // a sunflower: 2 to 7 m from the entry, all about as far apart
            let n = ((bot.0 + k * 5) % SPOTS) as f32;
            let (sin, cos) = (n * 2.4).sin_cos();
            let far = 2.0 * (n + 1.0).sqrt();
            Place {
                x: (g.entry.x + cos * far).round(),
                z: (g.entry.z + sin * far).round(),
                ..g.entry
            }
        };
        let open = |p: &Place| contains(&g.area, *p) && maps.is_clear(*p) && maps.is_open(*p);
        (0..TRIES).map(spot).find(open).unwrap_or(g.entry)
    }

    /// Whether ground `i` has room for a bot that hunts on ground `at` now.
    pub fn has_room(&self, i: usize, at: Option<usize>, crowd: &Crowd) -> bool {
        // the bot's own place is counted in the crowd already
        let others = crowd.taken(i).saturating_sub(u32::from(at == Some(i)));
        self.list.get(i).is_some_and(|g| others < g.room)
    }
}

/// [`Grounds::best`]'s order: where bots are already goes first.
fn better(a: &(bool, f32), b: &(bool, f32)) -> std::cmp::Ordering {
    a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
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

/// Two grounds are one spot when what they have in common is at least half of the larger one. (Grounds that only touch, and a small one
/// in the corner of a wide field, are two places to hunt.)
fn same_spot(a: &Area, b: &Area) -> bool {
    let size = |a: &Area| (a.x2 - a.x1) * (a.z2 - a.z1);
    let dx = a.x2.min(b.x2) - a.x1.max(b.x1);
    let dz = a.z2.min(b.z2) - a.z1.max(b.z1);
    a.world == b.world && dx > 0.0 && dz > 0.0 && dx * dz * 2.0 >= size(a).max(size(b))
}

/// Grounds of different monsters on one spot hold [`MAX_ROOM`] bots together, not each: the camps of Darkon 3 have four kinds of
/// monsters each. One bot after the other gets its place where there are the most monsters for each; every ground keeps one.
fn share_room(grounds: &mut [Ground]) {
    let mut left: Vec<usize> = (0..grounds.len()).collect();
    while let Some(first) = left.pop() {
        let mut spot = vec![first];
        let mut next = 0;
        while let Some(at) = spot.get(next).and_then(|i| grounds.get(*i)).map(|g| g.area) {
            next += 1;
            left.retain(|i| {
                let here = grounds.get(*i).is_some_and(|g| same_spot(&g.area, &at));
                if here {
                    spot.push(*i);
                }
                !here
            });
        }
        // in the order of the list, whatever order they were found in
        spot.sort_unstable();
        let own = |i: &usize| grounds.get(*i).map_or(0, |g| g.room);
        if spot.iter().map(own).sum::<u32>() <= MAX_ROOM {
            continue;
        }
        let mut shares: Vec<(usize, u32)> = spot.iter().map(|i| (*i, 1)).collect();
        while shares.iter().map(|(_, n)| n).sum::<u32>() < MAX_ROOM {
            let each = |(i, n): (usize, u32)| {
                let g = grounds.get(i).filter(|g| n < g.room);
                g.map_or(0.0, |g| g.supply / n as f32)
            };
            // (of equals the last)
            let best = shares
                .iter_mut()
                .max_by(|a, b| each(**a).total_cmp(&each(**b)));
            let Some((_, n)) = best else {
                break;
            };
            *n += 1;
        }
        for (i, n) in shares {
            if let Some(g) = grounds.get_mut(i) {
                g.room = n;
            }
        }
    }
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flyff_data::worlds::ContinentDef;

    /// These grounds in Madrigal, with a continent 1 up to x = 5000 and a continent 2 from there on.
    pub fn islands(list: Vec<Ground>) -> Grounds {
        let island = |id: u32, x1: f32, x2: f32| ContinentDef {
            id,
            use_real_data: true,
            vertices: vec![
                [x1, 0.0, 0.0],
                [x2, 0.0, 0.0],
                [x2, 0.0, 1000.0],
                [x1, 0.0, 1000.0],
            ],
            ..ContinentDef::default()
        };
        let borders = Continents::from_defs(&[island(1, 0.0, 5000.0), island(2, 5000.0, 20_000.0)]);
        let continents = list.iter().map(|g| continent(&borders, g.entry)).collect();
        Grounds {
            list,
            continents,
            borders,
        }
    }

    fn ground(level: u32, x: f32) -> Ground {
        let entry = Place {
            world: WorldId(WI_WORLD_MADRIGAL),
            x,
            z: 500.0,
        };
        Ground {
            monster: 1,
            name: String::new(),
            level,
            aggressive: false,
            area: Area {
                world: entry.world,
                x1: x - 10.0,
                z1: 490.0,
                x2: x + 10.0,
                z2: 510.0,
            },
            entry,
            supply: 6.0,
            room: 1,
        }
    }

    #[test]
    fn a_landing_goes_before_a_better_ground_without_one() {
        let grounds = islands(vec![
            ground(9, 100.0),
            ground(24, 9000.0),
            ground(25, 6000.0),
        ]);
        let from = grounds.list[0].entry;
        let want = Want {
            from,
            level: 25,
            likes: 25,
            takes: 23..=26,
            bold: false,
            at: None,
            skip: Vec::new(),
        };
        let nobody = Crowd::default();
        assert!(!grounds.any(&want));
        assert_eq!(grounds.pick(&want, &nobody), None);
        let far = |landings: &[Place], closed, crowd: &Crowd| {
            let far = grounds.pick_far(&want, landings, closed, crowd);
            far.map(|f| (f.ground, f.landing))
        };
        assert_eq!(far(&[], None, &nobody), Some((2, None)));
        // the way counts from where it lands: 3 km are worth more than a level
        let landings = [from, grounds.list[1].entry];
        assert_eq!(far(&landings, None, &nobody), Some((1, Some(1))));
        let mut crowd = Crowd::default();
        crowd.add_bot(1);
        assert_eq!(far(&landings, None, &crowd), Some((2, Some(1))), "full");
        crowd.add_bot(2);
        assert_eq!(far(&landings, None, &crowd), None, "all are full");
        assert_eq!(far(&landings, Some(2), &nobody), None, "closed");
    }

    /// A ground from `x1` to `x2`, 100 m deep, with this supply and the room for it.
    fn field(x1: f32, x2: f32, supply: f32) -> Ground {
        let g = ground(95, 0.0);
        Ground {
            area: Area {
                x1,
                x2,
                z1: 0.0,
                z2: 100.0,
                ..g.area
            },
            supply,
            room: room(supply),
            ..g
        }
    }

    fn shared(mut list: Vec<Ground>) -> Vec<u32> {
        share_room(&mut list);
        list.iter().map(|g| g.room).collect()
    }

    #[test]
    fn monsters_on_one_spot_share_its_room() {
        // as the Chimeradons of Darkon 3: for each its own supply would do for 10, 10, 6 and 6 bots
        let camp = || {
            vec![
                field(0.0, 113.0, 58.3),
                field(5.0, 105.0, 58.3),
                field(10.0, 100.0, 36.1),
                // (with the first one it has less than half in common, with the others more)
                field(25.0, 80.0, 36.1),
            ]
        };
        assert_eq!(
            camp().iter().map(|g| g.room).collect::<Vec<_>>(),
            [10, 10, 6, 6]
        );
        let rooms = shared(camp());
        assert_eq!(rooms.iter().sum::<u32>(), 15, "{rooms:?}");
        assert!(rooms[..2].iter().all(|r| (4..=5).contains(r)), "{rooms:?}");
        assert!(rooms[2..].iter().all(|r| (2..=3).contains(r)), "{rooms:?}");
        // where they are found in the list does not matter
        let mut other_way = camp();
        other_way.reverse();
        assert_eq!(shared(other_way).iter().sum::<u32>(), 15);
        // one with hardly any monsters keeps a place, and never gets more than its own room
        assert_eq!(
            shared(vec![field(0.0, 100.0, 90.0), field(0.0, 100.0, 8.9)]),
            [14, 1]
        );
        // together they are few enough: nothing changes
        assert_eq!(
            shared(vec![field(0.0, 100.0, 40.0), field(0.0, 100.0, 40.0)]),
            [7, 7]
        );
    }

    #[test]
    fn grounds_that_only_touch_keep_their_room() {
        let two = |b: Ground| shared(vec![field(0.0, 100.0, 90.0), b]);
        // half of the ground in common, and a little less
        assert_eq!(two(field(50.0, 150.0, 90.0)).iter().sum::<u32>(), 15);
        assert_eq!(two(field(51.0, 151.0, 90.0)), [15, 15]);
        // a small one inside
        assert_eq!(two(field(10.0, 50.0, 90.0)), [15, 15]);
        // the same place in another world
        let mut elsewhere = field(0.0, 100.0, 90.0);
        elsewhere.area.world = WorldId(2);
        assert_eq!(two(elsewhere), [15, 15]);
    }

    #[test]
    fn bots_that_arrive_together_stand_apart() {
        let grounds = islands(vec![ground(9, 100.0)]);
        let g = &grounds.list[0];
        let spot = |bot| grounds.arrival(&Maps::default(), 0, BotIndex(bot));
        let all: Vec<Place> = (0..12).map(spot).collect();
        for (n, p) in all.iter().enumerate() {
            assert!(contains(&g.area, *p) && p.distance(g.entry) <= Some(8.0));
            assert_eq!((p.x.fract(), p.z.fract()), (0.0, 0.0));
            let apart = |q: &Place| p.distance(*q) >= Some(2.0);
            assert!(all[..n].iter().all(apart), "{n}: {all:?}");
        }
        assert_eq!(spot(12), spot(0));
    }

    /// A roof hangs over the ground right beside the entry: the server would put a bot on top of it.
    #[test]
    fn no_bot_arrives_below_a_roof() {
        use crate::world::path::tests::{FLAT, maps};
        let (low, high) = (Vec3::new(203.0, 60.0, 180.0), Vec3::new(220.0, 61.0, 220.0));
        let maps = maps(|_, _| FLAT, &[(low, high)]);
        let place = |x: f32, z: f32| Place {
            world: WorldId(WI_WORLD_MADRIGAL),
            x,
            z,
        };
        assert!(maps.is_clear(place(200.0, 200.0)) && !maps.is_clear(place(206.0, 200.0)));
        let g = Ground {
            area: Area {
                x1: 180.0,
                z1: 180.0,
                x2: 220.0,
                z2: 220.0,
                world: WorldId(WI_WORLD_MADRIGAL),
            },
            entry: place(200.0, 200.0),
            ..ground(9, 200.0)
        };
        let grounds = islands(vec![g]);
        for bot in 0..12 {
            let p = grounds.arrival(&maps, 0, BotIndex(bot));
            assert!(maps.is_clear(p), "bot {bot} at {p:?}");
        }
    }
}
