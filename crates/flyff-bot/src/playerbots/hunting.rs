//! The hunting table: where which monsters live, built by the server at start from the original spawn data (`notes/playerbots.md`,
//! "Plan for session 32"). The bot crate is a client and has no server dependency, so the table is plain data: the server fills it
//! (`flyff_server::playerbots::hunting_table`) and hands it to the host.
//!
//! A bot picks a **ground** (the merged spawn areas of one monster) by its level, the distance, and how many bots already hunt there;
//! a ground of a boss (a giant, a mid boss, a super monster) is never a ground, and grounds beside one weigh more. **Regions** are the
//! continents and towns of Madrigal (`WdMadrigal.wld.cnt`): a bot walks only to grounds of its own continent. When its continent has
//! nothing of its level left and another one has, it flies there with that continent's Blinkwing ([`HuntingTable::pick_far`],
//! [`super::travel`]): only continents a shop sells a wing to are reached that way.

use flyff_common::defs::attribute::{RANK_BOSS, RANK_MATERIAL, RANK_MIDBOSS, RANK_SUPER};
use flyff_sim::num::Vec3;
use std::collections::HashMap;
use std::sync::Mutex;

/// `WI_WORLD_MADRIGAL`: the only world with continents.
pub const MADRIGAL: u32 = 1;

/// A monster a bot leaves alone for now: a giant (`RANK_BOSS`), a mid boss or a super monster. Their fights come later.
pub fn is_boss_class(class: u32) -> bool {
    matches!(class, RANK_BOSS | RANK_MIDBOSS | RANK_SUPER)
}

/// A monster that is no prey at all: the collectors' catchers (`RANK_MATERIAL`, 100 000 HP, fought with a collector).
pub fn is_left_alone_class(class: u32) -> bool {
    class == RANK_MATERIAL
}

/// An axis-aligned area of a world, metres: `[x1, z1, x2, z2]` with `x1 <= x2`, `z1 <= z2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area(pub [f32; 4]);

impl Area {
    /// From a spawn rect in any corner order.
    pub fn of_rect(r: [i32; 4]) -> Area {
        let [a, b, c, d] = r.map(|v| v as f32);
        Area([a.min(c), b.min(d), a.max(c), b.max(d)])
    }

    /// The centre (y 0: the walker takes its own height).
    pub fn centre(&self) -> Vec3 {
        let [x1, z1, x2, z2] = self.0;
        Vec3::new((x1 + x2) * 0.5, 0.0, (z1 + z2) * 0.5)
    }

    /// `p` lies inside, widened by `margin` on every side.
    pub fn contains(&self, p: Vec3, margin: f32) -> bool {
        let [x1, z1, x2, z2] = self.0;
        p.x >= x1 - margin && p.x <= x2 + margin && p.z >= z1 - margin && p.z <= z2 + margin
    }

    /// The horizontal distance from `p` to the area (0 inside).
    pub fn dist(&self, p: Vec3) -> f32 {
        let [x1, z1, x2, z2] = self.0;
        let dx = (x1 - p.x).max(p.x - x2).max(0.0);
        let dz = (z1 - p.z).max(p.z - z2).max(0.0);
        (dx * dx + dz * dz).sqrt()
    }

    /// The gap between two areas (0 when they touch or overlap).
    pub fn gap(&self, o: &Area) -> f32 {
        let [a1, b1, a2, b2] = self.0;
        let [c1, d1, c2, d2] = o.0;
        let dx = (c1 - a2).max(a1 - c2).max(0.0);
        let dz = (d1 - b2).max(b1 - d2).max(0.0);
        (dx * dx + dz * dz).sqrt()
    }

    /// Both areas in one.
    pub fn union(&self, o: &Area) -> Area {
        let [a1, b1, a2, b2] = self.0;
        let [c1, d1, c2, d2] = o.0;
        Area([a1.min(c1), b1.min(d1), a2.max(c2), b2.max(d2)])
    }

    /// The point at fractions `(u, v)` of the area (each 0..1).
    pub fn at(&self, u: f32, v: f32) -> Vec3 {
        let [x1, z1, x2, z2] = self.0;
        Vec3::new(x1 + (x2 - x1) * u, 0.0, z1 + (z2 - z1) * v)
    }
}

/// Where one monster lives: its spawn areas in one world, merged where they touch.
#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    /// The world id.
    pub world: u32,
    /// The area.
    pub area: Area,
    /// The monster (`MoverProp` id).
    pub prop: u32,
    /// Its name.
    pub name: String,
    /// Its level.
    pub level: u32,
    /// How many live there (the spawn files' counts, summed).
    pub count: u32,
    /// Some of them attack first (Madrigal: level 7 and up; other worlds: lines with attackers).
    pub aggressive: bool,
    /// The continent (`C_id`) of the area's centre; 0 outside Madrigal or outside every continent.
    pub region: u8,
}

/// A boss's spawn area: kept away from.
#[derive(Clone, Debug, PartialEq)]
pub struct Boss {
    /// The world id.
    pub world: u32,
    /// The spawn area.
    pub area: Area,
    /// The monster.
    pub prop: u32,
    /// Its name.
    pub name: String,
    /// Its level.
    pub level: u32,
    /// `RANK_*`.
    pub class: u32,
}

/// A continent or a town of Madrigal.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// `C_id`.
    pub id: u8,
    /// `C_name`.
    pub name: String,
    /// A town (`TOWN`), else a continent.
    pub town: bool,
    /// The polygon, integer metres as the server tests it.
    pub poly: Vec<(i32, i32)>,
}

impl Region {
    /// The point `p` lies inside (`CContinent::Point_In_Poly`, the integer crossing rule).
    pub fn contains(&self, p: Vec3) -> bool {
        point_in_poly(&self.poly, p.x as i32, p.z as i32)
    }

    /// The mean of the corners: a town's middle, near enough for "go back to town".
    pub fn middle(&self) -> Vec3 {
        let n = self.poly.len().max(1) as f32;
        let (sx, sz) = self.poly.iter().fold((0.0f32, 0.0f32), |(x, z), (a, b)| {
            (x + *a as f32, z + *b as f32)
        });
        Vec3::new(sx / n, 0.0, sz / n)
    }
}

/// `CContinent::Point_In_Poly` (the copy of `flyff_game::world::continent::point_in_poly`; the bot crate has no server dependency).
pub fn point_in_poly(poly: &[(i32, i32)], x: i32, z: i32) -> bool {
    let n = poly.len();
    let Some(mut p1) = poly.first().copied() else {
        return false;
    };
    let mut counter = 0;
    for i in 1..=n {
        let Some(p2) = poly.get(i % n).copied() else {
            break;
        };
        if z > p1.1.min(p2.1) && z <= p1.1.max(p2.1) && x <= p1.0.max(p2.0) && p1.1 != p2.1 {
            let xinters = i64::from(z - p1.1) * i64::from(p2.0 - p1.0) / i64::from(p2.1 - p1.1)
                + i64::from(p1.0);
            if p1.0 == p2.0 || i64::from(x) <= xinters {
                counter += 1;
            }
        }
        p1 = p2;
    }
    counter % 2 != 0
}

/// A Blinkwing with a price (`IK2_BLINKWING`): where it leads.
#[derive(Clone, Debug, PartialEq)]
pub struct Wing {
    /// The item.
    pub item: u32,
    /// The world and spot of a wing with a destination of its own; `None` for the town wing (`IK3_TOWNBLINKWING`: the nearest
    /// revival point).
    pub to: Option<(u32, Vec3)>,
    /// The continent of the destination (0: a town wing, or none).
    pub region: u8,
    /// The level it may be used from (`dwLimitLevel1`; 0: any).
    pub min_level: u32,
    /// Its price.
    pub cost: u32,
}

/// The hunting table of one server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HuntingTable {
    /// Every ground, ordered by world, then level.
    pub grounds: Vec<Ground>,
    /// Every boss spawn area.
    pub bosses: Vec<Boss>,
    /// Madrigal's continents and towns.
    pub regions: Vec<Region>,
    /// The Blinkwings with a price: the town wing and the wings to a continent.
    pub wings: Vec<Wing>,
}

/// Grounds closer than this to a boss's area weigh more (a giant walks about its area and is always hostile).
pub const BOSS_NEAR_M: f32 = 40.0;
/// What a boss near a ground adds to its score: a tie-breaker only. It was 3 levels (session 32), and as nearly every field of Flaris
/// has its giant in it (Pukepuke, Demian, Peakyturtle, Doridoma...), no bot ever went there (the user's world, 2026-12-04). The bots
/// run from a giant that comes close and skip monsters beside one; that is the protection.
pub const BOSS_WEIGHT: f32 = 0.5;

/// What a bot wants of a ground.
#[derive(Clone, Copy, Debug)]
pub struct Want {
    /// The world the bot is in.
    pub world: u32,
    /// Where it stands.
    pub from: Vec3,
    /// Its level.
    pub level: u32,
    /// How far above its level it attacks (`Personality::level_margin`).
    pub margin: u32,
    /// How far below its level a monster may be (`Personality::level_below`).
    pub below: u32,
    /// The monster level it likes best, relative to its own (`Personality::level_ideal`).
    pub ideal: i32,
    /// It fights aggressive monsters above its level as well (a pro); else such grounds are skipped.
    pub bold: bool,
    /// A small number of the bot's own (0..1) that spreads equal choices between bots.
    pub noise: f32,
}

impl HuntingTable {
    /// Nothing known (a server without spawn data, or a test that passes none).
    pub fn is_empty(&self) -> bool {
        self.grounds.is_empty()
    }

    /// The continent `p` of `world` lies on (none outside Madrigal or the polygons).
    pub fn continent_of(&self, world: u32, p: Vec3) -> Option<&Region> {
        (world == MADRIGAL)
            .then(|| self.regions.iter().find(|r| !r.town && r.contains(p)))
            .flatten()
    }

    /// The town `p` of `world` lies in.
    pub fn town_of(&self, world: u32, p: Vec3) -> Option<&Region> {
        (world == MADRIGAL)
            .then(|| self.regions.iter().find(|r| r.town && r.contains(p)))
            .flatten()
    }

    /// The town nearest to `p` on the continent of `p` (the bot's way back for shops and the lodestar, later).
    pub fn nearest_town(&self, world: u32, p: Vec3) -> Option<&Region> {
        let cont = self.continent_of(world, p)?.id;
        self.regions
            .iter()
            .filter(|r| {
                r.town
                    && self
                        .continent_of(world, r.middle())
                        .is_some_and(|c| c.id == cont)
            })
            .min_by(|a, b| flat(p, a.middle()).total_cmp(&flat(p, b.middle())))
    }

    /// The boss areas of `world` within `m` metres of `p`.
    pub fn bosses_near(&self, world: u32, p: Vec3, m: f32) -> impl Iterator<Item = &Boss> {
        self.bosses
            .iter()
            .filter(move |b| b.world == world && b.area.dist(p) <= m)
    }

    /// The town wing (the cheapest), if a shop sells one.
    pub fn town_wing(&self) -> Option<&Wing> {
        self.wings
            .iter()
            .filter(|w| w.to.is_none())
            .min_by_key(|w| w.cost)
    }

    /// The wing to the continent `region` that a bot of `level` may use (the cheapest).
    pub fn wing_to(&self, region: u8, level: u32) -> Option<&Wing> {
        self.wings
            .iter()
            .filter(|w| region != 0 && w.region == region && w.to.is_some() && w.min_level <= level)
            .min_by_key(|w| w.cost)
    }

    /// The best ground of a fitting level among the grounds `region_ok` allows, with its score (see [`Self::pick`]).
    fn fitting(
        &self,
        w: &Want,
        avoid: &[usize],
        crowd: &GroundUse,
        region_ok: impl Fn(u8) -> bool,
    ) -> Option<(usize, f32)> {
        self.grounds
            .iter()
            .enumerate()
            .filter(|(i, g)| {
                g.world == w.world
                    && region_ok(g.region)
                    && !avoid.contains(i)
                    && (w.bold || !g.aggressive || g.level <= w.level)
                    && g.level <= w.level + w.margin
                    && g.level + w.below >= w.level
            })
            .map(|(i, g)| (i, self.score(w, crowd, i, g)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn score(&self, w: &Want, crowd: &GroundUse, i: usize, g: &Ground) -> f32 {
        let lvl = (i64::from(g.level) - (i64::from(w.level) + i64::from(w.ideal))).abs() as f32;
        let d = g.area.dist(w.from) / 200.0;
        let room = (g.count / 4).max(1);
        let crowd = crowd.on(i).saturating_sub(room) as f32 * 2.0;
        let boss = if self
            .bosses_near(g.world, g.area.centre(), BOSS_NEAR_M)
            .next()
            .is_some()
        {
            BOSS_WEIGHT
        } else {
            0.0
        };
        lvl + d + crowd + boss + w.noise * 1.5
    }

    /// The ground a bot of `w` goes to: in its world and on its continent, the monster's level fits (at most `margin` above the
    /// bot's, at most `below` below: the game's EXP falls fast below the own level), not in `avoid`. The best by a score of level
    /// (each level away from the level the bot likes best, `ideal`, costs one), distance (200 m count as a level), crowding (bots beyond a
    /// quarter of the monsters there) and bosses near. When no ground of a fitting level is on the continent, the strongest one
    /// below the level is taken (a bot that has outlevelled its island still hunts; [`Self::pick_far`] says whether to fly on).
    pub fn pick(&self, w: &Want, avoid: &[usize], crowd: &GroundUse) -> Option<usize> {
        let here = self.continent_of(w.world, w.from).map(|r| r.id);
        let own = |r: u8| here.is_none_or(|c| r == c);
        self.fitting(w, avoid, crowd, own)
            .map(|(i, _)| i)
            .or_else(|| {
                // outlevelled: the strongest below, nearest first among equals
                self.grounds
                    .iter()
                    .enumerate()
                    .filter(|(i, g)| {
                        g.world == w.world
                            && own(g.region)
                            && !avoid.contains(i)
                            && (w.bold || !g.aggressive || g.level <= w.level)
                            && g.level <= w.level
                    })
                    .max_by(|(_, a), (_, b)| {
                        a.level
                            .cmp(&b.level)
                            .then(b.area.dist(w.from).total_cmp(&a.area.dist(w.from)))
                    })
                    .map(|(i, _)| i)
            })
    }

    /// A ground on another continent, for a bot whose own continent has none of a fitting level left (it outlevelled Flaris):
    /// the best one on a continent a wing leads to that the bot may use, scored as [`Self::pick`] does from where the wing lands.
    /// `None` while the own continent still has a fitting ground, or outside a continent.
    pub fn pick_far(&self, w: &Want, avoid: &[usize], crowd: &GroundUse) -> Option<usize> {
        let here = self.continent_of(w.world, w.from)?.id;
        if self.fitting(w, avoid, crowd, |r| r == here).is_some() {
            return None;
        }
        self.wings
            .iter()
            .filter(|g| g.region != here && g.region != 0 && g.min_level <= w.level)
            .filter_map(|wing| {
                let (world, at) = wing.to?;
                let from = Want {
                    world,
                    from: at,
                    ..*w
                };
                self.fitting(&from, avoid, crowd, |r| r == wing.region)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

fn flat(a: Vec3, b: Vec3) -> f32 {
    ((a.x - b.x).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

/// How many bots hunt on each ground now (by index into [`HuntingTable::grounds`]).
#[derive(Default)]
pub struct GroundUse {
    on: Mutex<HashMap<usize, u32>>,
}

impl GroundUse {
    /// Bots on ground `i`.
    pub fn on(&self, i: usize) -> u32 {
        self.on
            .lock()
            .map_or(0, |m| m.get(&i).copied().unwrap_or(0))
    }

    /// A bot moves from ground `from` to ground `to`.
    pub fn moved(&self, from: Option<usize>, to: Option<usize>) {
        if from == to {
            return;
        }
        let Ok(mut m) = self.on.lock() else {
            return;
        };
        if let Some(f) = from
            && let Some(n) = m.get_mut(&f)
        {
            *n = n.saturating_sub(1);
        }
        if let Some(t) = to {
            *m.entry(t).or_insert(0) += 1;
        }
    }

    /// Ground index and bots, the busiest first.
    pub fn busiest(&self) -> Vec<(usize, u32)> {
        let mut v: Vec<(usize, u32)> = self
            .on
            .lock()
            .map(|m| {
                m.iter()
                    .filter(|(_, n)| **n > 0)
                    .map(|(i, n)| (*i, *n))
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground(x: f32, level: u32, count: u32) -> Ground {
        Ground {
            world: MADRIGAL,
            area: Area([x, 0.0, x + 40.0, 40.0]),
            prop: level,
            name: format!("m{level}"),
            level,
            count,
            aggressive: false,
            region: 0,
        }
    }

    fn want(level: u32) -> Want {
        Want {
            world: MADRIGAL,
            from: Vec3::new(0.0, 0.0, 20.0),
            level,
            margin: 2,
            below: 5,
            ideal: 0,
            bold: false,
            noise: 0.0,
        }
    }

    #[test]
    fn the_level_decides_then_the_distance() {
        let t = HuntingTable {
            grounds: vec![
                ground(0.0, 1, 8),
                ground(400.0, 8, 8),
                ground(1200.0, 8, 8),
                ground(600.0, 20, 8),
            ],
            ..HuntingTable::default()
        };
        let c = GroundUse::default();
        assert_eq!(t.pick(&want(1), &[], &c), Some(0));
        assert_eq!(
            t.pick(&want(8), &[], &c),
            Some(1),
            "the nearer of two equal grounds"
        );
        assert_eq!(
            t.pick(&want(8), &[1], &c),
            Some(2),
            "an avoided ground is skipped"
        );
        assert_eq!(
            t.pick(&want(30), &[], &c),
            Some(3),
            "outlevelled: the strongest below"
        );
    }

    #[test]
    fn crowds_spread_out() {
        let t = HuntingTable {
            grounds: vec![ground(0.0, 5, 8), ground(300.0, 5, 8)],
            ..HuntingTable::default()
        };
        let c = GroundUse::default();
        assert_eq!(t.pick(&want(5), &[], &c), Some(0));
        for _ in 0..4 {
            c.moved(None, Some(0));
        }
        assert_eq!(
            t.pick(&want(5), &[], &c),
            Some(1),
            "four bots on eight monsters: the next ground"
        );
        c.moved(Some(0), Some(1));
        assert_eq!(c.on(0), 3);
        assert_eq!(c.on(1), 1);
    }

    #[test]
    fn grounds_beside_a_boss_weigh_more() {
        let t = HuntingTable {
            grounds: vec![ground(0.0, 5, 8), ground(60.0, 5, 8)],
            bosses: vec![Boss {
                world: MADRIGAL,
                area: Area([10.0, 10.0, 20.0, 20.0]),
                prop: 99,
                name: "giant".into(),
                level: 30,
                class: RANK_BOSS,
            }],
            ..HuntingTable::default()
        };
        assert_eq!(t.pick(&want(5), &[], &GroundUse::default()), Some(1));
    }

    #[test]
    fn only_the_own_continent() {
        let square = |id: u8, x: i32| Region {
            id,
            name: format!("c{id}"),
            town: false,
            poly: vec![(x, -100), (x + 1000, -100), (x + 1000, 1000), (x, 1000)],
        };
        let mut far = ground(1500.0, 5, 8);
        far.region = 2;
        let mut near = ground(0.0, 12, 8);
        near.region = 1;
        let t = HuntingTable {
            grounds: vec![near, far],
            bosses: vec![],
            regions: vec![square(1, -10), square(2, 1200)],
            wings: vec![],
        };
        assert_eq!(
            t.continent_of(MADRIGAL, Vec3::new(0.0, 0.0, 20.0))
                .map(|r| r.id),
            Some(1)
        );
        // the level-5 ground is on the other continent: the bot stays and takes the strongest it has below its level... none (12 > 5)
        assert_eq!(t.pick(&want(5), &[], &GroundUse::default()), None);
        assert_eq!(t.pick(&want(12), &[], &GroundUse::default()), Some(0));
    }

    #[test]
    fn a_wing_to_the_next_continent() {
        let square = |id: u8, x: i32| Region {
            id,
            name: format!("c{id}"),
            town: false,
            poly: vec![(x, -100), (x + 1000, -100), (x + 1000, 1000), (x, 1000)],
        };
        let mut low = ground(0.0, 5, 8);
        low.region = 1;
        let mut high = ground(1500.0, 20, 8);
        high.region = 2;
        let wing = |min_level| Wing {
            item: 7,
            to: Some((MADRIGAL, Vec3::new(1300.0, 0.0, 20.0))),
            region: 2,
            min_level,
            cost: 800,
        };
        let mut t = HuntingTable {
            grounds: vec![low, high],
            bosses: vec![],
            regions: vec![square(1, -10), square(2, 1200)],
            wings: vec![wing(0)],
        };
        let c = GroundUse::default();
        assert_eq!(
            t.pick_far(&want(5), &[], &c),
            None,
            "its own continent fits"
        );
        assert_eq!(
            t.pick_far(&want(20), &[], &c),
            Some(1),
            "outlevelled: the wing"
        );
        assert_eq!(t.pick(&want(20), &[], &c), Some(0), "pick stays at home");
        t.wings = vec![wing(25)];
        assert_eq!(t.pick_far(&want(20), &[], &c), None, "the wing's level");
        t.wings.clear();
        assert_eq!(t.pick_far(&want(20), &[], &c), None, "no wing: it stays");
    }
}
