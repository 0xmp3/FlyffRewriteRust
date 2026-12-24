//! Routes around obstacles on the server's collision map (#161).
//!
//! The game has no navigation mesh: a player clicks around a fence. A bot asks [`Maps::route`] and walks the legs one
//! by one ([`Action::Walk`](crate::types::Action::Walk) goes in a straight line).
//!
//! A search (A*) over a grid of 2 m. A step between two cells is open when the ground there may be walked on and is not
//! too steep, and the server's own look for obstacles, as wide as a body, finds nothing on the way. The cell path is
//! then straightened into legs.
//!
//! A long way round takes a while to find. [`Maps::route`] does it in one go; whoever must not stop for it uses
//! [`Maps::search`] and looks at a few cells a tick.
//!
//! Portals count as closed ground: whoever steps into one is somewhere else, mostly in another world.
//!
//! What it does not know: doors and other controls (they are the running world's, not the map's), and two floors above
//! each other in one search: a cell has the height it was first reached at.

use super::grounds::area_of;
use crate::types::{Area, Place};
use flyff_assets::build::collision::CollisionSet;
use flyff_common::WorldId;
use flyff_data::GameData;
use flyff_data::worlds::WorldFolderData;
use flyff_sim::CollisionWorld;
use flyff_sim::collision::{DynamicColliders, QueryCtx};
use flyff_sim::num::Vec3;
use flyff_sim::types::{HATTR_NOFLY, HATTR_NONE};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// The side of a grid cell, metres.
const CELL: f32 = 2.0;
/// The height above the ground at which the server looks for obstacles in a walker's way (`flyff_sim::collision::ground`,
/// 0.4). At no other height does anything stop it.
const KNEE: f32 = 0.4;
/// Half the width a route keeps free, metres: a walker is thinner, but it stops up to half a metre beside its point.
const WIDE: f32 = 0.8;
/// The same for a second try, when there is no way with [`WIDE`]: a walker pressed against a wall, a goal beside one.
const SLIM: f32 = 0.3;
/// The longest leg of a route that is not one straight line, metres.
const MAX_LEG: f32 = 60.0;
/// The search gives up after looking at this many cells.
const MAX_CELLS: usize = 60_000;
/// A place with fewer cells than this around it that a walker can come from is closed.
const OPEN_CELLS: usize = 150;
/// How much the search prefers cells nearer to the goal over the shortest way (1: not at all). On open ground many ways
/// are equally short, and without this it looks at all of them.
const HASTE: f32 = 2.0;

/// Why there is no route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRoute {
    /// The goal is in another world.
    OtherWorld,
    /// This world has no collision map.
    NoMap,
    /// The walker cannot take a single step by this map (pressed into something, or the map is wrong there). Walking
    /// straight on may free it.
    Stuck,
    /// There is no way: the goal, or the start, is closed off. (Now and then a spot right against a wall counts as closed
    /// although a walker could squeeze in from one side.)
    Closed,
    /// None found within the search's limit: too far, or too winding. (The slim second try is then not made: it would
    /// take as long again.)
    GaveUp,
}

/// The collision maps of the running server and its portals. Cheap to clone.
#[derive(Clone, Debug, Default)]
pub struct Maps {
    collision: Option<Arc<CollisionSet>>,
    portals: Arc<Vec<Area>>,
}

impl Maps {
    /// The maps of a server (`ServerHandle::derived().collision`) and the portals of its data. `None`: no maps, and no
    /// routes.
    pub fn new(collision: Option<Arc<CollisionSet>>, data: &GameData) -> Self {
        let mut portals = Vec::new();
        for folder in data.worlds.folders.values() {
            for world in &folder.world_ids {
                portals.extend(portals_of(folder, WorldId(*world)));
            }
        }
        Self {
            collision,
            portals: Arc::new(portals),
        }
    }

    /// The legs of a route from `from` (at height `y`) to `to`: where to walk in a straight line, one after the other,
    /// the last one ending at `to`. A single leg when nothing is in the way.
    pub fn route(&self, from: Place, y: f32, to: Place) -> Result<Vec<Place>, NoRoute> {
        let mut search = self.search(from, y, to)?;
        loop {
            if let Some(found) = search.go_on(MAX_CELLS) {
                return found;
            }
        }
    }

    /// [`Maps::route`] in small portions: [`Search::go_on`] until it has the answer.
    pub fn search(&self, from: Place, y: f32, to: Place) -> Result<Search, NoRoute> {
        if from.world != to.world {
            return Err(NoRoute::OtherWorld);
        }
        let map = self.of(from).ok_or(NoRoute::NoMap)?;
        Ok(Search {
            map,
            world: from.world,
            a: Vec3::new(from.x, y, from.z),
            b: Vec3::new(to.x, y, to.z),
            grid: None,
        })
    }

    /// The point nearest to the middle of `area` that a walker can stand on and come to from outside. `None`: there is
    /// none. Without a map: the middle.
    pub(super) fn entry(&self, area: &Area) -> Option<Place> {
        let (mx, mz) = ((area.x1 + area.x2) * 0.5, (area.z1 + area.z2) * 0.5);
        let at = |x, z| Place {
            world: area.world,
            x,
            z,
        };
        let middle = at(mx, mz);
        let Some(map) = self.of(middle) else {
            return Some(middle);
        };
        const APART: f32 = 4.0;
        let reach = |half: f32| (half / APART) as i32;
        let (nx, nz) = (reach(area.x2 - mx), reach(area.z2 - mz));
        let mut spots: Vec<(i32, i32)> = (-nx..=nx)
            .flat_map(|i| (-nz..=nz).map(move |j| (i, j)))
            .collect();
        spots.sort_by_key(|(i, j)| i * i + j * j);
        spots
            .into_iter()
            .map(|(i, j)| (mx + i as f32 * APART, mz + j as f32 * APART))
            .find(|&(x, z)| map.roomy(x, z) && map.comes_from_outside(x, z))
            .map(|(x, z)| at(x, z))
    }

    /// A walker can stand at `p` and come there from around it. Without a map: yes.
    pub(super) fn is_open(&self, p: Place) -> bool {
        let only = Area {
            world: p.world,
            x1: p.x,
            z1: p.z,
            x2: p.x,
            z2: p.z,
        };
        self.entry(&only).is_some()
    }

    fn of(&self, p: Place) -> Option<Map> {
        let world = self.collision.as_ref()?.world(p.world.0)?;
        let portals = self.portals.iter().filter(|a| a.world == p.world);
        Some(Map {
            world: Arc::clone(world),
            portals: portals.copied().collect(),
            ctrls: DynamicColliders::new(),
            body: WIDE,
        })
    }
}

/// The portals of a folder's world: regions that take a player elsewhere, mostly to another world.
pub(super) fn portals_of(
    folder: &WorldFolderData,
    world: WorldId,
) -> impl Iterator<Item = Area> + '_ {
    let portals = folder.regions.iter().filter(|r| r.tele_world != 0);
    portals.map(move |r| area_of(world, r.rect))
}

/// A cell of the grid, counted from the point the search started at.
type Cell = (i32, i32);

/// The eight steps out of a cell.
const STEPS: [Cell; 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// How a cell was reached: the metres so far, its height, the cell before.
struct Reached {
    cost: f32,
    y: f32,
    before: Cell,
}

/// A cell to look at, best first.
struct Next {
    guess: f32,
    cell: Cell,
}

impl Ord for Next {
    fn cmp(&self, other: &Self) -> Ordering {
        // the heap gives the greatest: the lowest guess is the greatest
        other
            .guess
            .total_cmp(&self.guess)
            .then_with(|| self.cell.cmp(&other.cell))
    }
}

impl PartialOrd for Next {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Next {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Next {}

/// One world's map.
struct Map {
    world: Arc<CollisionWorld>,
    /// Its portals.
    portals: Vec<Area>,
    /// None: the maps know no controls.
    ctrls: DynamicColliders,
    /// Half the width to keep free: [`WIDE`] or [`SLIM`].
    body: f32,
}

impl Map {
    /// The server's landing test near height `y`: the ground's height, and whether a walker stays there (not slid off a
    /// steep face).
    fn landing(&self, x: f32, z: f32, y: f32) -> (f32, bool) {
        let mut q = QueryCtx::new(y);
        let above = Vec3::new(x, y + 1.0, z);
        let (h, slide) = self
            .world
            .process_under_collision(&self.ctrls, above, &mut q);
        (h, slide.y == 0.0)
    }

    /// The ground's attribute lets a walker in, and does not kill it.
    fn walkable(&self, x: f32, z: f32) -> bool {
        matches!(self.world.height_attr(x, z), HATTR_NONE | HATTR_NOFLY)
    }

    /// Whether the line from `a` to `(x, z)` comes nearer to a portal than `room`. The whole line counts, not its ends: a
    /// walker slides past the corner of blocked ground, but the corner of a portal takes it away.
    fn meets_portal(&self, a: Vec3, x: f32, z: f32, room: f32) -> bool {
        self.portals.iter().any(|p| {
            // the part of the line (0 to 1) that lies between the portal's edges, along x and along z
            let within = |from: f32, to: f32, low: f32, high: f32| {
                let (low, high) = (low - room, high + room);
                if from == to {
                    let inside = low <= from && from <= high;
                    return if inside { (0.0, 1.0) } else { (1.0, 0.0) };
                }
                let (s, t) = ((low - from) / (to - from), (high - from) / (to - from));
                (s.min(t).max(0.0), s.max(t).min(1.0))
            };
            let along_x = within(a.x, x, p.x1, p.x2);
            let along_z = within(a.z, z, p.z1, p.z2);
            along_x.0.max(along_z.0) <= along_x.1.min(along_z.1)
        })
    }

    /// [`Map::walkable`] with some room around: a walker does not keep to its line to the centimetre.
    fn roomy(&self, x: f32, z: f32) -> bool {
        let r = self.body * 0.75;
        [(r, r), (r, -r), (-r, r), (-r, -r)]
            .into_iter()
            .all(|(dx, dz)| self.walkable(x + dx, z + dz))
    }

    /// Whether a walker on the ground at `a` gets to `(x, z)`, about a cell away: the height there if so.
    ///
    /// `bare`: only the walker's own line counts, nothing beside it, behind `a` or beyond the end. For the steps from and to
    /// a point right beside a wall.
    fn step(&self, a: Vec3, x: f32, z: f32, bare: bool) -> Option<f32> {
        let body = if bare { 0.0 } else { self.body };
        if !self.walkable(x, z) || self.meets_portal(a, x, z, body) {
            return None;
        }
        let (y, stays) = self.landing(x, z, a.y);
        let (dx, dz) = (x - a.x, z - a.z);
        let len = dx.hypot(dz);
        if len < 1e-3 {
            return Some(y);
        }
        let half = self.landing(a.x + dx * 0.5, a.z + dz * 0.5, (a.y + y) * 0.5);
        if !stays || !half.1 {
            return None;
        }
        let dir = Vec3::new(dx / len, 0.0, dz / len);
        let back = Vec3::new(-dir.x, 0.0, -dir.z);
        let reach = body + len + body;
        // the middle and both sides of the body; both ways, as an object's faces are seen from their front only
        for side in [0.0, body, -body] {
            let (sx, sz) = (-dir.z * side, dir.x * side);
            let start = Vec3::new(a.x + sx - dir.x * body, a.y + KNEE, a.z + sz - dir.z * body);
            let end = Vec3::new(x + sx + dir.x * body, y + KNEE, z + sz + dir.z * body);
            let hit = |from, dir: Vec3| {
                self.world
                    .process_collision(&self.ctrls, from, dir * reach, 1)
                    .0
                    != 0
            };
            if hit(start, dir) || hit(end, back) {
                return None;
            }
        }
        Some(y)
    }

    /// Whether the straight line from `a` to `b` is open, checked step by step. `bare`: whether the first and the last step are
    /// [`Map::step`]'s bare ones.
    fn line(&self, a: Vec3, b: Vec3, bare: (bool, bool)) -> bool {
        let (dx, dz) = (b.x - a.x, b.z - a.z);
        let steps = (dx.hypot(dz) / CELL).ceil().max(1.0) as u32;
        let mut at = Vec3::new(a.x, self.landing(a.x, a.z, a.y).0, a.z);
        for i in 1..=steps {
            let k = i as f32 / steps as f32;
            let (x, z) = (a.x + dx * k, a.z + dz * k);
            if i < steps && !self.roomy(x, z) {
                return false;
            }
            match self.step(at, x, z, bare.0 && i == 1 || bare.1 && i == steps) {
                Some(y) => at = Vec3::new(x, y, z),
                None => return false,
            }
        }
        true
    }

    /// Whether a walker can come to `(x, z)` from a stretch of ground of at least [`OPEN_CELLS`] cells: the steps are
    /// followed backwards.
    fn comes_from_outside(&self, x: f32, z: f32) -> bool {
        if !self.walkable(x, z) {
            return false;
        }
        // the ground itself, and what stands on it (a bridge, a platform)
        let land = self.world.land_height(x, z);
        let top = self.world.full_height(Vec3::new(x, land + 50.0, z));
        [land, top].into_iter().any(|floor| {
            // (`land_height` is not the height a walker stands at: up to half a metre off on a slope)
            let (y, stays) = self.landing(x, z, floor);
            if !stays {
                return false;
            }
            let mut seen = HashSet::from([(0, 0)]);
            let mut open = VecDeque::from([((0, 0), y)]);
            while let Some((cell, y)) = open.pop_front() {
                let at = |c: Cell| (x + c.0 as f32 * CELL, z + c.1 as f32 * CELL);
                let (tx, tz) = at(cell);
                for (dx, dz) in STEPS {
                    let from = (cell.0 + dx, cell.1 + dz);
                    let (fx, fz) = at(from);
                    if seen.contains(&from) || !self.roomy(fx, fz) {
                        continue;
                    }
                    let fy = self.landing(fx, fz, y).0;
                    let bare = self.body == SLIM && cell == (0, 0);
                    let back = self.step(Vec3::new(fx, fy, fz), tx, tz, bare);
                    // the step ends on this floor, not on another one
                    if back.is_none_or(|b| (b - y).abs() > 0.5) {
                        continue;
                    }
                    seen.insert(from);
                    if seen.len() >= OPEN_CELLS {
                        return true;
                    }
                    open.push_back((from, fy));
                }
            }
            false
        })
    }
}

/// A search for a route, in portions.
pub struct Search {
    map: Map,
    world: WorldId,
    a: Vec3,
    b: Vec3,
    /// `None`: the straight line has not been tried yet.
    grid: Option<Grid>,
}

/// The cells of a search so far.
struct Grid {
    goal: Cell,
    reached: HashMap<Cell, Reached>,
    open: BinaryHeap<Next>,
    done: HashSet<Cell>,
}

impl Search {
    /// Looks at up to `cells` more cells. 100 take about 2 ms, but the call that finds the goal also straightens the
    /// legs, up to 25 ms on a long way. `None`: no answer yet, go on. After the answer
    /// the search is over: a further call may start it again.
    pub fn go_on(&mut self, cells: usize) -> Option<Result<Vec<Place>, NoRoute>> {
        let Some(mut grid) = self.grid.take() else {
            if self.line(self.a, self.b) {
                return Some(Ok(vec![self.place(self.b.x, self.b.z)]));
            }
            if !self.map.comes_from_outside(self.b.x, self.b.z) {
                return self.no_way(NoRoute::Closed);
            }
            self.grid = Some(self.start());
            return None;
        };
        for _ in 0..cells {
            let Some(Next { cell, .. }) = grid.open.pop() else {
                return self.no_way(if grid.done.len() > 1 {
                    NoRoute::Closed
                } else {
                    NoRoute::Stuck
                });
            };
            if cell == grid.goal {
                return Some(Ok(self.legs(&grid)));
            }
            if !grid.done.insert(cell) {
                continue;
            }
            if grid.done.len() > MAX_CELLS {
                return Some(Err(NoRoute::GaveUp));
            }
            self.look_around(&mut grid, cell);
        }
        self.grid = Some(grid);
        None
    }

    /// No way for the width tried: the slim one comes next, then the answer stands.
    fn no_way(&mut self, why: NoRoute) -> Option<Result<Vec<Place>, NoRoute>> {
        if self.map.body == SLIM {
            return Some(Err(why));
        }
        self.map.body = SLIM;
        None
    }

    /// Whether the straight line is open. On the second try the walker may start and end right beside a wall.
    fn line(&self, from: Vec3, to: Vec3) -> bool {
        let slim = self.map.body == SLIM;
        let last = (to.x, to.z) == (self.b.x, self.b.z);
        self.map
            .line(from, to, (slim && from == self.a, slim && last))
    }

    fn start(&self) -> Grid {
        let (a, b) = (self.a, self.b);
        let start = Reached {
            cost: 0.0,
            y: self.map.landing(a.x, a.z, a.y).0,
            before: (0, 0),
        };
        let (dx, dz) = (b.x - a.x, b.z - a.z);
        let goal = match ((dx / CELL).round() as i32, (dz / CELL).round() as i32) {
            // right behind a wall: the goal still needs a cell of its own, and gets the next one
            (0, 0) if dx.abs() > dz.abs() => (dx.signum() as i32, 0),
            (0, 0) => (0, dz.signum() as i32),
            cell => cell,
        };
        Grid {
            goal,
            reached: HashMap::from([((0, 0), start)]),
            open: BinaryHeap::from([Next {
                guess: 0.0,
                cell: (0, 0),
            }]),
            done: HashSet::new(),
        }
    }

    /// Tries the eight steps out of `cell`.
    fn look_around(&self, grid: &mut Grid, cell: Cell) {
        let Some(&Reached { cost, y, .. }) = grid.reached.get(&cell) else {
            return;
        };
        let (cx, cz) = self.centre(grid, cell);
        for (dx, dz) in STEPS {
            let next = (cell.0 + dx, cell.1 + dz);
            let cost = cost + (dx as f32).hypot(dz as f32) * CELL;
            let known = grid.reached.get(&next).is_some_and(|r| r.cost <= cost);
            if known || grid.done.contains(&next) {
                continue;
            }
            let (x, z) = self.centre(grid, next);
            if next != grid.goal && !self.map.roomy(x, z) {
                continue;
            }
            let bare = self.map.body == SLIM && (cell == (0, 0) || next == grid.goal);
            let Some(y) = self.map.step(Vec3::new(cx, y, cz), x, z, bare) else {
                continue;
            };
            let before = cell;
            grid.reached.insert(next, Reached { cost, y, before });
            let (ex, ez) = (
                (next.0 - grid.goal.0).abs() as f32,
                (next.1 - grid.goal.1).abs() as f32,
            );
            // the shortest way over the grid when nothing is in it: diagonally, then straight
            let left = (ex.max(ez) + (std::f32::consts::SQRT_2 - 1.0) * ex.min(ez)) * CELL;
            grid.open.push(Next {
                guess: cost + left * HASTE,
                cell: next,
            });
        }
    }

    /// The middle of a cell. The goal's cell is the goal itself, not a point beside it.
    fn centre(&self, grid: &Grid, c: Cell) -> (f32, f32) {
        if c == grid.goal {
            (self.b.x, self.b.z)
        } else {
            (self.a.x + c.0 as f32 * CELL, self.a.z + c.1 as f32 * CELL)
        }
    }

    /// The way back from the goal, straightened: from each point on to the furthest one in a clear line.
    fn legs(&self, grid: &Grid) -> Vec<Place> {
        let mut way = Vec::new();
        let mut cell = grid.goal;
        while cell != (0, 0) {
            let Some(r) = grid.reached.get(&cell) else {
                break;
            };
            let (x, z) = self.centre(grid, cell);
            way.push(Vec3::new(x, r.y, z));
            cell = r.before;
        }
        way.reverse();
        let mut legs = Vec::new();
        let mut at = self.a;
        let mut rest = way.as_slice();
        while let Some(&first) = rest.first() {
            let near = rest
                .iter()
                .take_while(|p| (p.x - at.x).hypot(p.z - at.z) <= MAX_LEG)
                .count();
            // the next cell itself is always one open step away
            let i = (1..near)
                .rev()
                .find(|&i| rest.get(i).is_some_and(|&p| self.line(at, p)))
                .unwrap_or(0);
            at = rest.get(i).copied().unwrap_or(first);
            legs.push(self.place(at.x, at.z));
            rest = rest.get(i + 1..).unwrap_or_default();
        }
        legs
    }

    fn place(&self, x: f32, z: f32) -> Place {
        Place {
            world: self.world,
            x,
            z,
        }
    }
}
