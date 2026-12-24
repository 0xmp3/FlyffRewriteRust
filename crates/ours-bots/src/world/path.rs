//! Routes around obstacles on the server's collision map (#161).
//!
//! The game has no navigation mesh: a player clicks around a fence. A bot asks [`Maps::route`] and walks the legs one
//! by one ([`Action::Walk`](crate::types::Action::Walk) goes in a straight line).
//!
//! A search (A*) over a grid of 2 m. A step between two cells is open when the ground there may be walked on and is not
//! too steep anywhere on the way, and the server's own look for obstacles, as wide as a body, finds nothing. Right beside
//! steep ground a step is open but unwelcome ([`TIGHT`]). The cell path is then straightened into legs.
//!
//! The server looks at every 0.1 m of a walk (`flyff_sim::collision::ground`): a steep strip that narrow or an edge that is
//! higher than [`KNEE`] from one spot only already stops a walker (#201). The bare land is looked at triangle by triangle;
//! beside objects the walk is followed in small steps.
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
use flyff_sim::collision::geom::{can_slide, transform_coord};
use flyff_sim::collision::{DynamicColliders, QueryCtx};
use flyff_sim::num::{Vec3, cross};
use flyff_sim::types::{HATTR_NOFLY, HATTR_NONE};
use parking_lot::Mutex;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

/// The side of a grid cell, metres.
const CELL: f32 = 2.0;
/// The height above the ground at which the server looks for obstacles in a walker's way (`flyff_sim::collision::ground`,
/// 0.4). At no other height does anything stop it.
const KNEE: f32 = 0.4;
/// How far ahead of its feet the server looks from there, metres: 6.5 frames of a walk.
const AHEAD: f32 = 0.65;
/// The land is too steep for a walker when its normal points further from straight up than this (`process_under_collision`).
const STEEP: f32 = -0.378_64;
/// A shorter piece of steep land than this does not stop a walker, metres: it takes 0.1 m a frame.
const TINY: f32 = 0.05;
/// Beside objects the ground is looked at this often, metres. Where the land below is steep, as often as the server does: between
/// a cliff and the bridge that leads away from it is a slit of 0.2 m, and a walker falls into it.
const APART: f32 = 0.25;
const FRAME: f32 = 0.1;
/// Where the ground is this much higher or lower at the next of those points, metres, it is looked at this often in between.
const JUMP: f32 = 0.2;
const CLOSE: f32 = 0.05;
/// The share of the width that a route keeps free of steep ground too: a walker drifts off its line, as it turns by whole degrees.
const DRIFT: f32 = 0.75;
/// So many metres longer seems a step right beside steep ground: only when there is no better way. (Closed they must not be: the
/// way up to the Feferns leads through a single point between two steep faces.)
const TIGHT: f32 = 20.0;
/// A walker stops up to this far before the end of a leg, metres.
const SHORT: f32 = 0.5;
/// Steep ground this near beside the line is under the walker's feet, metres, when there is more of it than at a mere corner.
const HAIR: f32 = 0.05;
const CORNER: f32 = 0.5;
/// The longest step, metres: from the start to the goal in the next cell, diagonally, each at the far end of its own.
const FAR: f32 = 2.0 * CELL * std::f32::consts::SQRT_2 + 0.01;
/// The side of a tile of [`Objects`], metres.
const TILE: f32 = 8.0;
/// The longest level look, metres, and how much the ground may rise or fall before the next one: one from every point would see
/// nothing more.
const LOOK: f32 = 2.9;
const LEVEL: f32 = 0.1;
/// So many questions to the server's code about objects take a search about as long as the rest of a cell: they count as one more.
const ASKED: u32 = 24;
/// Half the width a route keeps free, metres: a walker is thinner, but it stops up to half a metre beside its point.
const WIDE: f32 = 0.8;
/// The same for a second try, when there is no way with [`WIDE`]: a walker pressed against a wall, a goal beside one.
const SLIM: f32 = 0.3;
/// Who walks without a route keeps this far from portals, metres.
const OFF_PORTALS: f32 = 1.5;
/// The longest leg of a route that is not one straight line, metres.
const MAX_LEG: f32 = 60.0;
/// The search gives up after looking at this many cells.
const MAX_CELLS: usize = 60_000;
/// A place with fewer cells than this around it that a walker can come from is closed.
const OPEN_CELLS: usize = 150;
/// The height from which the server looks down for the ground when it puts somebody somewhere, metres (`world::replace`).
const PUT_FROM: f32 = 100.0;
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
    /// Each world's objects, looked up at the first search there.
    objects: Arc<Mutex<HashMap<u32, Arc<Objects>>>>,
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
            objects: Arc::default(),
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

    /// The point nearest to the middle of `area` that a walker can stand on and come to from outside the area. `None`: there
    /// is none. Without a map: the middle. A spot below a rock or a tree comes last: the server would put a bot on top of it.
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
        let spots = spots
            .into_iter()
            .map(|(i, j)| (mx + i as f32 * APART, mz + j as f32 * APART));
        let good = |&(x, z): &(f32, f32)| map.roomy(x, z) && map.comes_from_outside(x, z, area);
        let mut clear = spots.clone().filter(|&(x, z)| map.is_clear(x, z));
        clear
            .find(good)
            .or_else(|| spots.clone().find(good))
            .map(|(x, z)| at(x, z))
    }

    /// Nothing is above the ground at `p`, so the server puts a bot on it and not on top of something. Without a map: yes.
    pub(super) fn is_clear(&self, p: Place) -> bool {
        self.of(p).is_none_or(|map| map.is_clear(p.x, p.z))
    }

    /// A walker can stand at `p` and come there from around it. Without a map: yes.
    pub(super) fn is_open(&self, p: Place) -> bool {
        self.entry(&spot(p)).is_some()
    }

    fn of(&self, p: Place) -> Option<Map> {
        let world = self.collision.as_ref()?.world(p.world.0)?;
        let portals = self.portals.iter().filter(|a| a.world == p.world);
        let mut objects = self.objects.lock();
        let objects = objects.entry(p.world.0);
        Some(Map {
            world: Arc::clone(world),
            objects: Arc::clone(objects.or_insert_with(|| Arc::new(Objects::new(world)))),
            portals: portals.copied().collect(),
            ctrls: DynamicColliders::new(),
            body: WIDE,
            asked: std::cell::Cell::new(0),
        })
    }
}

/// An area of one point.
fn spot(p: Place) -> Area {
    Area {
        world: p.world,
        x1: p.x,
        z1: p.z,
        x2: p.x,
        z2: p.z,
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

/// A cell of the grid, counted from the one the search started in.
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
    /// [`Step::tight`] of the step to it.
    tight: bool,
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

/// A box around an object, along the axes: its lowest and its highest corner.
type Box3 = (Vec3, Vec3);

/// Where a world's objects are.
#[derive(Debug, Default)]
struct Objects {
    /// By tile of [`TILE`] metres: the boxes around all objects that a step out of the tile may touch.
    tiles: HashMap<Cell, Vec<Box3>>,
}

impl Objects {
    fn new(world: &CollisionWorld) -> Self {
        let mut tiles: HashMap<Cell, Vec<Box3>> = HashMap::new();
        let lands = (0..world.lands_w).flat_map(|x| (0..world.lands_h).map(move |z| (x, z)));
        for chunk in lands.filter_map(|(x, z)| world.chunk(x, z)) {
            for object in &chunk.instances {
                let Some(mesh) = chunk.meshes.get(object.mesh as usize) else {
                    continue;
                };
                // what stops a walker, not what is seen: of most trees only the trunk
                let points = mesh.positions.iter();
                let points = points.map(|p| transform_coord(Vec3::from_array(*p), &object.world));
                let Some((low, high)) = points.fold(None, |b: Option<Box3>, p| {
                    let (l, h) = b.unwrap_or((p, p));
                    Some((
                        Vec3::new(l.x.min(p.x), l.y.min(p.y), l.z.min(p.z)),
                        Vec3::new(h.x.max(p.x), h.y.max(p.y), h.z.max(p.z)),
                    ))
                }) else {
                    continue;
                };
                let room = FAR + WIDE.max(AHEAD);
                let (from, to) = (
                    tile(low.x - room, low.z - room),
                    tile(high.x + room, high.z + room),
                );
                for x in from.0..=to.0 {
                    for z in from.1..=to.1 {
                        tiles.entry((x, z)).or_default().push((low, high));
                    }
                }
            }
        }
        Self { tiles }
    }

    /// Those that a step from `(x, z)` may touch, and some more.
    fn near(&self, x: f32, z: f32) -> &[Box3] {
        self.tiles.get(&tile(x, z)).map_or(&[], Vec::as_slice)
    }
}

fn tile(x: f32, z: f32) -> Cell {
    ((x / TILE).floor() as i32, (z / TILE).floor() as i32)
}

/// Whether one of `boxes` meets the box around these four points.
fn meets(boxes: &[Box3], a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> bool {
    let least = |f: fn(Vec3) -> f32| f(a).min(f(b)).min(f(c)).min(f(d));
    let most = |f: fn(Vec3) -> f32| f(a).max(f(b)).max(f(c)).max(f(d));
    let (x, y, z) = (|p: Vec3| p.x, |p: Vec3| p.y, |p: Vec3| p.z);
    let (low, high) = (
        Vec3::new(least(x), least(y), least(z)),
        Vec3::new(most(x), most(y), most(z)),
    );
    boxes.iter().any(|(l, h)| {
        l.x <= high.x
            && h.x >= low.x
            && l.z <= high.z
            && h.z >= low.z
            && l.y <= high.y
            && h.y >= low.y
    })
}

/// A step that a walker can take.
#[derive(Clone, Copy)]
struct Step {
    /// The height at its end.
    y: f32,
    /// Steep ground so near beside it that a walker may slip.
    tight: bool,
}

/// One world's map.
struct Map {
    world: Arc<CollisionWorld>,
    objects: Arc<Objects>,
    /// Its portals.
    portals: Vec<Area>,
    /// None: the maps know no controls.
    ctrls: DynamicColliders,
    /// Half the width to keep free: [`WIDE`] or [`SLIM`].
    body: f32,
    /// How often it asked the server's code about objects: nearly all of a search's time.
    asked: std::cell::Cell<u32>,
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

    /// Whether the server finds the bare ground when it puts somebody at `(x, z)`. It does so at whole metres: also right beside it.
    fn is_clear(&self, x: f32, z: f32) -> bool {
        let beside = [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
        beside.into_iter().all(|(dx, dz)| {
            let (x, z) = (x + dx, z + dz);
            let put = self.world.full_height(Vec3::new(x, PUT_FROM, z));
            (put - self.land(x, z, put).0).abs() < 0.5
        })
    }

    /// [`Map::walkable`] with some room around: a walker does not keep to its line to the centimetre.
    fn roomy(&self, x: f32, z: f32) -> bool {
        let r = self.body * 0.75;
        [(r, r), (r, -r), (-r, r), (-r, -r)]
            .into_iter()
            .all(|(dx, dz)| self.walkable(x + dx, z + dz))
    }

    /// How much of the line from `a` to `(x, z)` lies on bare land that is too steep, metres. It looks once at each triangle of the
    /// land that the line crosses, however short the piece is.
    fn steep_land(&self, a: Vec3, x: f32, z: f32) -> f32 {
        let (dx, dz) = (x - a.x, z - a.z);
        let len = dx.hypot(dz);
        let m = self.world.mpu as f32;
        // the edges of the triangles lie on four sets of parallel lines: where the line stands between two of each (a whole
        // number is on one), and how fast it goes
        let edges = [
            (a.x / m, dx / m),
            (a.z / m, dz / m),
            ((a.x - a.z) / (2.0 * m), (dx - dz) / (2.0 * m)),
            ((a.x + a.z) / (2.0 * m), (dx + dz) / (2.0 * m)),
        ];
        let mut q = QueryCtx::new(a.y);
        let (mut t, mut sum) = (0.0, 0.0);
        while t < 1.0 {
            // a hair further on: past the edge it stands on
            let past = t + 1e-4;
            let mut end = 1.0_f32;
            for (at, by) in edges {
                if by != 0.0 {
                    let here = at + by * past;
                    let next = if by > 0.0 { here.ceil() } else { here.floor() };
                    end = end.min((next - at) / by);
                }
            }
            let end = end.max(past);
            if (end - t) * len >= TINY {
                let k = (t + end) * 0.5;
                let tri = self.world.land_tri_q(a.x + dx * k, a.z + dz * k, &mut q);
                if tri.is_some_and(|[u, v, w]| can_slide(u, v, w, STEEP).is_some()) {
                    sum += (end - t) * len;
                }
            }
            t = end;
        }
        sum
    }

    /// Whether a walker on the ground at `a` gets to `(x, z)`, about a cell away. `boxes`: [`Objects::near`] of `a`.
    ///
    /// `bare`: only the walker's own line counts, nothing beside it, behind `a` or beyond the end. For the steps from and to
    /// a point right beside a wall.
    fn step(&self, a: Vec3, x: f32, z: f32, bare: bool, boxes: &[Box3]) -> Option<Step> {
        let body = if bare { 0.0 } else { self.body };
        if !self.walkable(x, z) || self.meets_portal(a, x, z, body) {
            return None;
        }
        let (dx, dz) = (x - a.x, z - a.z);
        let len = dx.hypot(dz);
        if len < 1e-3 {
            let y = self.landing(x, z, a.y).0;
            return Some(Step { y, tight: false });
        }
        let dir = Vec3::new(dx / len, 0.0, dz / len);
        let beside = |p: Vec3, side: f32| Vec3::new(p.x - dir.z * side, p.y, p.z + dir.x * side);
        let end = Vec3::new(x, self.land(x, z, a.y).0, z);
        let steep = |side: f32| {
            let to = beside(end, side);
            self.steep_land(beside(a, side), to.x, to.z)
        };
        let steep_here = steep(0.0) > 0.0;
        let room = body.max(AHEAD);
        let (low, high) = (Vec3::new(room, 1.0, room), Vec3::new(room, 1.5, room));
        let near = meets(boxes, a - low, a + high, end - low, end + high);
        let drift = body * DRIFT;
        if !near {
            let tight = !steep_here && drift > 0.0 && steep(drift).max(steep(-drift)) > 0.0;
            // along the very edge of steep ground, not just past a corner of it
            let edge = tight && steep(HAIR).max(steep(-HAIR)) > CORNER;
            return (!steep_here && !edge).then_some(Step { y: end.y, tight });
        }
        let steep = [steep_here, steep(drift) > 0.0, steep(-drift) > 0.0];

        // as the server walks: the ground under one point after the other, and a level look ahead from there
        // (asking the server costs much, and mostly no object is that near)
        let hit = |from: Vec3, way: Vec3| {
            let to = from + way;
            meets(boxes, from, from, to, to)
                && self.ask()
                && self.world.process_collision(&self.ctrls, from, way, 1).0 != 0
        };
        let ground = |p: Vec3| {
            let (top, low) = (p + Vec3::new(0.0, 1.0, 0.0), p - Vec3::new(0.0, 0.5, 0.0));
            if meets(boxes, top, top, low, low) {
                self.ask();
                self.landing(p.x, p.z, p.y)
            } else {
                self.land(p.x, p.z, p.y)
            }
        };
        let apart = if steep == [false; 3] { APART } else { FRAME };
        let (mut y, mut tight) = (a.y, false);
        // how far along the step has been looked at, and from which height
        let (mut seen, mut seen_y) = (0.0, f32::MAX);
        let mut at = 0.0_f32;
        loop {
            let k = at / len;
            let p = Vec3::new(a.x + dx * k, y, a.z + dz * k);
            let (mut h, stays) = ground(p);
            if at > 0.0 {
                if !stays {
                    return None;
                }
                // the ground jumps: up onto something (a foot before it may lie lower) or down from it
                if (h - y).abs() > JUMP {
                    let mut back = at - apart + CLOSE;
                    while back < at {
                        let k = back / len;
                        let p = Vec3::new(a.x + dx * k, y, a.z + dz * k);
                        let (h, stays) = ground(p);
                        if !stays || hit(Vec3::new(p.x, h + KNEE, p.z), dir * AHEAD) {
                            return None;
                        }
                        y = h;
                        back += CLOSE;
                    }
                    h = ground(Vec3::new(p.x, y, p.z)).0;
                }
            }
            y = h;
            for (side, steep) in [drift, -drift].into_iter().zip([steep[1], steep[2]]) {
                let p = beside(p, side);
                tight |= steep && !tight && !ground(Vec3::new(p.x, y, p.z)).1;
            }
            // one look does for as long as the ground is level
            if at >= seen || (y - seen_y).abs() > LEVEL {
                let ahead = (len - at + body).min(LOOK);
                if ahead > 0.0 && hit(Vec3::new(p.x, y + KNEE, p.z), dir * ahead) {
                    return None;
                }
                (seen, seen_y) = (at + ahead - AHEAD, y);
            }
            if at >= len {
                break;
            }
            at = (at + apart).min(len);
        }
        let back = Vec3::new(-dir.x, 0.0, -dir.z);
        let reach = body + len + body;
        // the middle and both sides of the body; both ways, as an object's faces are seen from their front only
        for side in [0.0, body, -body] {
            let from = beside(Vec3::new(a.x, a.y + KNEE, a.z), side) + back * body;
            let to = beside(Vec3::new(x, y + KNEE, z), side) + dir * body;
            if hit(from, dir * reach) || hit(to, back * reach) {
                return None;
            }
        }
        Some(Step { y, tight })
    }

    fn ask(&self) -> bool {
        self.asked.set(self.asked.get().wrapping_add(1));
        true
    }

    /// The bare land under a walker, as [`Map::landing`].
    fn land(&self, x: f32, z: f32, y: f32) -> (f32, bool) {
        let tri = self.world.land_tri_q(x, z, &mut QueryCtx::new(y));
        // (not `land_height`: that is up to half a metre off on a slope)
        let Some([a, b, c]) = tri else {
            return self.landing(x, z, y);
        };
        let n = cross(b - a, c - a);
        let y = a.y - ((x - a.x) * n.x + (z - a.z) * n.z) / n.y;
        (y, can_slide(a, b, c, STEEP).is_none())
    }

    /// Whether the straight line from `a` to `b` is open, checked step by step. `bare`: whether the first and the last step are
    /// [`Map::step`]'s bare ones.
    fn line(&self, a: Vec3, b: Vec3, bare: (bool, bool)) -> bool {
        let (dx, dz) = (b.x - a.x, b.z - a.z);
        let steps = (dx.hypot(dz) / CELL).ceil().max(1.0) as u32;
        let mut at = Vec3::new(a.x, self.landing(a.x, a.z, a.y).0, a.z);
        for i in 1..=steps {
            let boxes = self.objects.near(at.x, at.z);
            let k = i as f32 / steps as f32;
            let (x, z) = (a.x + dx * k, a.z + dz * k);
            if i < steps && !self.roomy(x, z) {
                return false;
            }
            match self.step(at, x, z, bare.0 && i == 1 || bare.1 && i == steps, boxes) {
                Some(Step { y, tight: false }) => at = Vec3::new(x, y, z),
                _ => return false,
            }
        }
        true
    }

    /// Whether a walker can come to `(x, z)` from outside `area`, and from a stretch of ground of at least [`OPEN_CELLS`] cells:
    /// the steps are followed backwards, first to where the area ends soonest. (A hollow in the middle of a ground can be larger
    /// than that stretch, and still have no way in.)
    fn comes_from_outside(&self, x: f32, z: f32, area: &Area) -> bool {
        if !self.walkable(x, z) {
            return false;
        }
        // how far inside the area, metres
        let depth = |x: f32, z: f32| {
            let (dx, dz) = (
                (x - area.x1).min(area.x2 - x),
                (z - area.z1).min(area.z2 - z),
            );
            dx.min(dz).max(0.0)
        };
        let next = |cell: Cell, x: f32, z: f32| {
            // of cells equally deep the one nearest to the start
            let away = cell.0.abs().max(cell.1.abs()) as f32;
            Next {
                guess: depth(x, z) + away * 0.01,
                cell,
            }
        };
        // the ground itself, and what stands on it (a bridge, a platform)
        let land = self.world.land_height(x, z);
        let top = self.world.full_height(Vec3::new(x, land + 50.0, z));
        [land, top].into_iter().any(|floor| {
            // (`land_height` is not the height a walker stands at: up to half a metre off on a slope)
            let (y, stays) = self.landing(x, z, floor);
            if !stays {
                return false;
            }
            let mut seen = HashMap::from([((0, 0), y)]);
            let mut open = BinaryHeap::from([next((0, 0), x, z)]);
            let mut outside = depth(x, z) == 0.0;
            while let Some(Next { cell, .. }) = open.pop() {
                let y = seen.get(&cell).copied().unwrap_or(y);
                let at = |c: Cell| (x + c.0 as f32 * CELL, z + c.1 as f32 * CELL);
                let (tx, tz) = at(cell);
                for (dx, dz) in STEPS {
                    let from = (cell.0 + dx, cell.1 + dz);
                    let (fx, fz) = at(from);
                    if seen.contains_key(&from) || !self.roomy(fx, fz) {
                        continue;
                    }
                    let fy = self.landing(fx, fz, y).0;
                    let boxes = self.objects.near(fx, fz);
                    let bare = self.body == SLIM && cell == (0, 0);
                    let back = self.step(Vec3::new(fx, fy, fz), tx, tz, bare, boxes);
                    // the step ends on this floor, not on another one
                    if back.is_none_or(|b| (b.y - y).abs() > 0.5) {
                        continue;
                    }
                    seen.insert(from, fy);
                    outside |= depth(fx, fz) == 0.0;
                    if outside && seen.len() >= OPEN_CELLS {
                        return true;
                    }
                    open.push(next(from, fx, fz));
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
    /// The middle of cell (0, 0). All grids lie on the same points of the world, those where the corners of the land's triangles are
    /// too: a way through a single such point is found from everywhere.
    middle: (f32, f32),
    goal: Cell,
    reached: HashMap<Cell, Reached>,
    open: BinaryHeap<Next>,
    done: HashSet<Cell>,
}

impl Search {
    /// Whether the straight line is open: what [`Search::go_on`] looks at first, and nothing more. (That goes on to look around
    /// the goal when the line is shut.)
    pub fn is_straight(&self) -> bool {
        self.line(self.a, self.b)
    }

    /// Whether the straight line leads into a portal, or near enough to one that a walker may end up in it.
    pub fn meets_portal(&self) -> bool {
        self.map
            .meets_portal(self.a, self.b.x, self.b.z, OFF_PORTALS)
    }

    /// Looks at up to `cells` more cells, fewer among many objects ([`ASKED`]). 100 take about 2 ms, but the call that finds the
    /// goal also straightens the legs, up to 80 ms on a long way. `None`: no answer yet, go on. After the answer
    /// the search is over: a further call may start it again.
    pub fn go_on(&mut self, cells: usize) -> Option<Result<Vec<Place>, NoRoute>> {
        let Some(mut grid) = self.grid.take() else {
            if self.is_straight() {
                return Some(Ok(vec![self.place(self.b.x, self.b.z)]));
            }
            let goal = spot(self.place(self.b.x, self.b.z));
            if !self.map.comes_from_outside(self.b.x, self.b.z, &goal) {
                return self.no_way(NoRoute::Closed);
            }
            self.grid = Some(self.start());
            return None;
        };
        let mut left = cells;
        while left > 0 {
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
            // reached again on a shorter way after it was put in line: no look, so it does not count
            if !grid.done.insert(cell) {
                continue;
            }
            let before = self.map.asked.get();
            if grid.done.len() > MAX_CELLS {
                return Some(Err(NoRoute::GaveUp));
            }
            self.look_around(&mut grid, cell);
            let asked = self.map.asked.get().wrapping_sub(before);
            left = left.saturating_sub(1 + (asked / ASKED) as usize);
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
            tight: false,
        };
        let middle = ((a.x / CELL).round() * CELL, (a.z / CELL).round() * CELL);
        let (dx, dz) = (b.x - middle.0, b.z - middle.1);
        let goal = match ((dx / CELL).round() as i32, (dz / CELL).round() as i32) {
            // right behind a wall: the goal still needs a cell of its own, and gets the next one
            (0, 0) if dx.abs() > dz.abs() => (dx.signum() as i32, 0),
            (0, 0) => (0, dz.signum() as i32),
            cell => cell,
        };
        Grid {
            middle,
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
        let boxes = self.map.objects.near(cx, cz);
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
            let Some(step) = self.map.step(Vec3::new(cx, y, cz), x, z, bare, boxes) else {
                continue;
            };
            let (y, cost) = (step.y, cost + if step.tight { TIGHT } else { 0.0 });
            if grid.reached.get(&next).is_some_and(|r| r.cost <= cost) {
                continue;
            }
            let before = cell;
            let tight = step.tight;
            let reached = Reached {
                cost,
                y,
                before,
                tight,
            };
            grid.reached.insert(next, reached);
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
        self.look_at_goal(grid, cell, Vec3::new(cx, y, cz), cost);
    }

    /// From two cells away it also tries the straight way to the goal: beside a stone none of the eight steps from the cells around
    /// it may fit.
    fn look_at_goal(&self, grid: &mut Grid, cell: Cell, from: Vec3, cost: f32) {
        let goal = grid.goal;
        let far = (cell.0 - goal.0).abs().max((cell.1 - goal.1).abs());
        let (dx, dz) = (self.b.x - from.x, self.b.z - from.z);
        let cost = cost + dx.hypot(dz);
        let known = grid.reached.get(&goal).is_some_and(|r| r.cost <= cost);
        if far != 2 || known || !self.line(from, self.b) {
            return;
        }
        let goal_there = Reached {
            cost,
            y: self.map.landing(self.b.x, self.b.z, from.y).0,
            before: cell,
            tight: false,
        };
        grid.reached.insert(goal, goal_there);
        grid.open.push(Next {
            guess: cost,
            cell: goal,
        });
    }

    /// The middle of a cell. The first cell is the start itself and the goal's the goal, not a point beside it.
    fn centre(&self, grid: &Grid, c: Cell) -> (f32, f32) {
        if c == grid.goal {
            (self.b.x, self.b.z)
        } else if c == (0, 0) {
            (self.a.x, self.a.z)
        } else {
            let (x, z) = grid.middle;
            (x + c.0 as f32 * CELL, z + c.1 as f32 * CELL)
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
            way.push((Vec3::new(x, r.y, z), r.tight));
            cell = r.before;
        }
        way.reverse();
        let mut legs = Vec::new();
        let mut at = self.a;
        let mut rest = way.as_slice();
        while let Some(&first) = rest.first() {
            let near = rest
                .iter()
                .take_while(|(p, _)| (p.x - at.x).hypot(p.z - at.z) <= MAX_LEG)
                .count();
            // the next cell itself is always one open step away
            let i = (1..near)
                .rev()
                .find(|&i| rest.get(i).is_some_and(|(p, _)| self.line(at, *p)))
                .unwrap_or(0);
            let (to, tight) = rest.get(i).copied().unwrap_or(first);
            rest = rest.get(i + 1..).unwrap_or_default();
            let over = match rest.first() {
                Some((next, _)) if tight => self.past(at, to, *next),
                _ => None,
            };
            at = over.unwrap_or(to);
            legs.push(self.place(at.x, at.z));
        }
        legs
    }

    /// The point [`SHORT`] behind `to`, coming from `at`, if a walker can go on to `next` from there. A walker stops a little before the end
    /// of a leg, and between two steep faces the next leg would then lead over one of them.
    fn past(&self, at: Vec3, to: Vec3, next: Vec3) -> Option<Vec3> {
        let (dx, dz) = (to.x - at.x, to.z - at.z);
        let k = SHORT / dx.hypot(dz).max(SHORT);
        let (x, z) = (to.x + dx * k, to.z + dz * k);
        let boxes = self.map.objects.near(to.x, to.z);
        let over = Vec3::new(x, self.map.step(to, x, z, false, boxes)?.y, z);
        let boxes = self.map.objects.near(x, z);
        self.map.step(over, next.x, next.z, false, boxes)?;
        Some(over)
    }

    fn place(&self, x: f32, z: f32) -> Place {
        Place {
            world: self.world,
            x,
            z,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flyff_common::math::D3dMatrix;
    use flyff_sim::collision::chunk::{Attrs, VERT_COUNT, VERTS_PER_SIDE, vertex_index};
    use flyff_sim::collision::{
        CollisionMesh, Heights, InitialLands, LandChunk, LinkCell, Obb, StaticInstance, WorldDesc,
        link_placement,
    };
    use flyff_sim::num::dot;

    /// The land lies at this height, metres; its corners are 4 m apart.
    pub(crate) const FLAT: f32 = 50.0;
    const M: f32 = 4.0;

    /// A world of 512 x 512 m: `height` at each corner of its triangles, by number, and slabs: the lowest and the highest corner of each.
    pub(crate) fn maps(height: impl Fn(usize, usize) -> f32, slabs: &[Box3]) -> Maps {
        let mut heights = vec![0.0; VERT_COUNT];
        for x in 0..VERTS_PER_SIDE {
            for z in 0..VERTS_PER_SIDE {
                heights[vertex_index(x, z).unwrap()] = height(x, z);
            }
        }
        let mut land = LandChunk::empty(0, 0, 1, 1, M as u8, true);
        land.heights = Heights::from_values(&heights).unwrap();
        land.attrs = Attrs::Uniform(0);
        for &(low, high) in slabs {
            add(&mut land, low, high);
        }
        let desc = WorldDesc {
            mpu: M as u32,
            lands_w: 1,
            lands_h: 1,
            fly_allowed: false,
            housing: false,
        };
        let mut world = CollisionWorld::new(desc, InitialLands::Missing).unwrap();
        world.insert_chunk(Arc::new(land)).unwrap();
        let mut set = CollisionSet::new();
        set.insert("test", &[1], Arc::new(world));
        Maps::new(Some(Arc::new(set)), &GameData::default())
    }

    /// A slab as an object of the land.
    fn add(land: &mut LandChunk, low: Vec3, high: Vec3) {
        let (c, half) = ((low + high) * 0.5, (high - low) * 0.5);
        let mut positions = Vec::new();
        for x in [-half.x, half.x] {
            for y in [-half.y, half.y] {
                positions.extend([-half.z, half.z].map(|z| [x, y, z]));
            }
        }
        // its six sides, seen from outside only
        let mut tris = Vec::new();
        for [a, b, c, d] in [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ] {
            let [u, v, w] = [a, b, c].map(|i: u16| Vec3::from_array(positions[usize::from(i)]));
            let outside = dot(cross(v - u, w - u), u) > 0.0;
            let side = [[a, b, c], [a, c, d]];
            tris.extend(side.map(|[a, b, c]| if outside { [a, b, c] } else { [a, c, b] }));
        }
        let at = |x: f32, y: f32, z: f32| {
            let mut m = [0.0; 16];
            (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
            (m[12], m[13], m[14]) = (x, y, z);
            D3dMatrix(m)
        };
        let world = at(c.x, c.y, c.z);
        let (level, cell_x, cell_z) = link_placement(half * -1.0, half, &world, c, 4, 1).unwrap();
        land.meshes.push(CollisionMesh {
            model_index: 1,
            positions,
            tris,
            aabb_min: [-half.x, -half.y, -half.z],
            aabb_max: [half.x, half.y, half.z],
        });
        land.instances.push(StaticInstance {
            mesh: land.meshes.len() as u32 - 1,
            model_index: 1,
            src_land_x: 0,
            src_land_z: 0,
            src_ordinal: 0,
            pos: c,
            angles: [0.0; 3],
            scale: Vec3::new(1.0, 1.0, 1.0),
            link_level: level,
            flags: 0,
            world,
            inv_world: at(-c.x, -c.y, -c.z),
            obb: Obb {
                center: c,
                extent: [half.x, half.y, half.z],
                axis: [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                    Vec3::new(0.0, 0.0, 1.0),
                ],
            },
        });
        let here = |l: &LinkCell| (l.level, l.cell_z, l.cell_x);
        let mut cell = LinkCell {
            level,
            cell_x: cell_x as u16,
            cell_z: cell_z as u16,
            instances: vec![land.instances.len() as u32 - 1],
        };
        // (in order, each cell once)
        match land.links.binary_search_by_key(&here(&cell), here) {
            Ok(i) => land.links[i].instances.append(&mut cell.instances),
            Err(i) => land.links.insert(i, cell),
        }
    }

    fn at(x: f32, z: f32) -> Place {
        let world = WorldId(1);
        Place { world, x, z }
    }

    /// A step from `a` to `b` on [`FLAT`] ground.
    fn step(maps: &Maps, a: (f32, f32), b: (f32, f32)) -> Option<Step> {
        let map = maps.of(at(a.0, a.1)).unwrap();
        let boxes = map.objects.near(a.0, a.1);
        map.step(Vec3::new(a.0, FLAT, a.1), b.0, b.1, false, boxes)
    }

    /// Where the route crosses the line `z`.
    fn crosses(from: Place, legs: &[Place], z: f32) -> f32 {
        let starts = std::iter::once(&from).chain(legs);
        let (a, b) = starts
            .zip(legs)
            .find(|(a, b)| (a.z <= z) != (b.z <= z))
            .expect("it does not cross");
        a.x + (b.x - a.x) * (z - a.z) / (b.z - a.z)
    }

    #[test]
    fn a_steep_strip_between_the_middle_and_the_end_of_a_step_closes_it() {
        // one corner 12 m up: the four squares around it, 124 to 132 m both ways, are too steep
        let maps = maps(
            |x, z| {
                if (x, z) == (32, 32) {
                    FLAT + 12.0
                } else {
                    FLAT
                }
            },
            &[],
        );
        let (a, b) = ((122.7, 125.9), (124.7, 123.9));
        let map = maps.of(at(a.0, a.1)).unwrap();
        // 0.85 m of it lie on the step, but neither its middle nor its end
        for k in [0.0, 0.5, 1.0] {
            let (x, z) = (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
            assert!(map.landing(x, z, FLAT).1, "steep at {k}");
        }
        assert!(!map.landing(124.3, 124.3, FLAT).1, "no strip");
        assert!(step(&maps, a, b).is_none());
        // half a metre beside it a walker may slip, two metres away it does not
        assert!(step(&maps, (122.3, 125.3), (124.3, 123.3)).unwrap().tight);
        assert!(!step(&maps, (121.0, 124.0), (123.0, 122.0)).unwrap().tight);
    }

    /// A walled yard of 40 x 40 m in the middle of a ground: larger than what counts as open, and yet nobody gets in.
    #[test]
    fn the_entry_of_a_ground_is_not_in_a_closed_yard() {
        let wall = |x1, z1, x2, z2| (Vec3::new(x1, 45.0, z1), Vec3::new(x2, 55.0, z2));
        let yard = [
            wall(179.0, 179.0, 221.0, 180.0),
            wall(179.0, 220.0, 221.0, 221.0),
            wall(179.0, 179.0, 180.0, 221.0),
            wall(220.0, 179.0, 221.0, 221.0),
        ];
        let ground = Area {
            x1: 150.0,
            z1: 150.0,
            x2: 250.0,
            z2: 250.0,
            ..spot(at(0.0, 0.0))
        };
        let inside = |p: Place| (179.0..221.0).contains(&p.x) && (179.0..221.0).contains(&p.z);
        let entry = maps(|_, _| FLAT, &yard).entry(&ground).expect("an entry");
        assert!(!inside(entry), "{entry:?}");
        assert!(
            maps(|_, _| FLAT, &yard)
                .route(at(130.0, 200.0), FLAT, entry)
                .is_ok()
        );
        // with a gate the middle is as good as any, but not under a roof
        let gate = maps(|_, _| FLAT, &yard[..3]);
        assert_eq!(gate.entry(&ground), Some(at(200.0, 200.0)));
        let roof = |half: f32| {
            let (low, high) = (200.0 - half, 200.0 + half);
            (Vec3::new(low, 60.0, low), Vec3::new(high, 61.0, high))
        };
        let small = maps(|_, _| FLAT, &[roof(6.0)]);
        let entry = small.entry(&ground).expect("an entry");
        assert!(small.is_clear(entry) && !small.is_clear(at(200.0, 200.0)));
        // everything is under one: still the middle
        let hall = maps(|_, _| FLAT, &[roof(60.0)]);
        assert_eq!(hall.entry(&ground), Some(at(200.0, 200.0)));
    }

    /// A bot in a fight asks this again and again: a shut line must not cost it the look around the goal.
    #[test]
    fn whether_the_straight_line_is_open_is_asked_alone() {
        let wall = (Vec3::new(90.0, 45.0, 104.0), Vec3::new(110.0, 55.0, 105.0));
        let maps = maps(|_, _| FLAT, &[wall]);
        let search = |x| maps.search(at(x, 100.0), FLAT, at(x, 108.0)).unwrap();
        assert!(search(120.0).is_straight(), "nothing is in the way");
        let (mut whole, alone) = (search(100.0), search(100.0));
        assert!(!alone.is_straight(), "through the wall");
        assert_eq!(whole.go_on(0), None);
        let asked = |s: &Search| s.map.asked.get();
        assert!(
            asked(&alone) > 0 && asked(&alone) * 3 < asked(&whole),
            "{} questions, {} with the look around the goal",
            asked(&alone),
            asked(&whole)
        );
    }

    /// Exactly along the line where steep ground begins: a hair to one side and a walker slides.
    #[test]
    fn the_edge_of_steep_ground_is_no_way() {
        let maps = maps(
            |x, z| {
                if (x, z) == (32, 32) {
                    FLAT + 12.0
                } else {
                    FLAT
                }
            },
            &[],
        );
        assert!(step(&maps, (132.0, 126.0), (132.0, 128.0)).is_none());
        // past its corner is one, if a tight one
        assert!(step(&maps, (123.0, 125.0), (125.0, 123.0)).unwrap().tight);
    }

    #[test]
    fn the_bare_land_is_what_the_server_lands_on() {
        let up = |x: usize, z: usize| FLAT + ((x * 7 + z * 13) % 11) as f32;
        let maps = maps(up, &[]);
        let map = maps.of(at(100.0, 100.0)).unwrap();
        let mut steep = 0;
        for i in 0..2_000 {
            let (x, z) = (
                100.3 + (i % 50) as f32 * 0.37,
                100.1 + (i / 50) as f32 * 0.41,
            );
            let (y, stays) = map.land(x, z, FLAT);
            let (server, server_stays) = map.landing(x, z, FLAT);
            assert!((y - server).abs() < 0.01, "({x}, {z}): {y}, {server}");
            assert_eq!(stays, server_stays, "({x}, {z})");
            steep += u32::from(!stays);
        }
        assert!((100..1_900).contains(&steep), "{steep} of 2000 steep");
    }

    /// Low, and yet it stops a walker: right before its edge the land falls, and from there its top is above the knee.
    #[test]
    fn a_low_ledge_behind_a_dip_closes_a_step() {
        let slab = |top: f32| {
            let (low, high) = (
                Vec3::new(90.0, top - 0.3, 100.15),
                Vec3::new(110.0, top, 108.0),
            );
            [(low, high)]
        };
        let dip = |_, z| if z >= 26 { FLAT - 2.8 } else { FLAT };
        let (a, b) = ((100.0, 99.0), (100.0, 101.0));
        assert!(step(&maps(dip, &slab(FLAT + 0.4)), a, b).is_none());
        // without the dip it is a step up like any other
        let level = step(&maps(|_, _| FLAT, &slab(FLAT + 0.39)), a, b).expect("open");
        assert!((level.y - FLAT - 0.39).abs() < 0.01, "at {}", level.y);
    }

    /// From the top of a cliff onto a bridge: with a slit in between a walker falls.
    #[test]
    fn a_slit_before_a_bridge_closes_a_step() {
        let bridge = |from: f32| {
            let (low, high) = (Vec3::new(90.0, 49.9, from), Vec3::new(110.0, 50.1, 110.0));
            [(low, high)]
        };
        let cliff = |_, z| if z > 25 { FLAT - 20.0 } else { FLAT };
        // (looks 0.25 m apart would step over the slit)
        let (a, b) = ((100.0, 98.97), (100.0, 100.97));
        assert!(step(&maps(cliff, &bridge(100.2)), a, b).is_none());
        assert!(step(&maps(cliff, &bridge(99.9)), a, b).is_some());
    }

    /// A row of steep hills whose feet meet in single points, 8 m apart: a walker gets through there, wherever it comes from.
    #[test]
    fn a_way_through_one_point_is_found_but_a_wide_one_is_better() {
        let hills = |x: usize, z: usize| {
            if z == 32 && x % 2 == 1 {
                FLAT + 12.0
            } else {
                FLAT
            }
        };
        let closed = maps(hills, &[]);
        for (dx, dz) in [(0.0, 0.0), (0.7, 1.3), (-1.4, 0.4)] {
            let from = at(130.0 + dx, 110.0 + dz);
            let legs = closed.route(from, FLAT, at(131.0, 146.0)).expect("a way");
            let x = crosses(from, &legs, 128.0);
            assert!(
                (x / 8.0 - (x / 8.0).round()).abs() < 0.02,
                "at {x}: {legs:?}"
            );
        }
        // without one of the hills
        let gap = maps(|x, z| if x == 37 { FLAT } else { hills(x, z) }, &[]);
        let from = at(130.0, 110.0);
        let legs = gap.route(from, FLAT, at(131.0, 146.0)).expect("a way");
        let x = crosses(from, &legs, 128.0);
        assert!((144.5..=151.5).contains(&x), "at {x}: {legs:?}");
    }

    /// A post stands on each of the eight points of the grid around the goal: a walker comes in between two of them.
    #[test]
    fn a_goal_between_posts_is_reached_from_further_away() {
        let mut posts = Vec::new();
        for x in [128.0, 130.0, 132.0] {
            for z in [128.0, 130.0, 132.0] {
                if (x, z) != (130.0, 130.0) {
                    let half = Vec3::new(0.1, 1.0, 0.1);
                    let c = Vec3::new(x, FLAT + 1.0, z);
                    posts.push((c - half, c + half));
                }
            }
        }
        let maps = maps(|_, _| FLAT, &posts);
        let goal = at(131.0, 131.0);
        let legs = maps.route(at(150.0, 149.4), FLAT, goal);
        assert_eq!(legs.expect("a way").last(), Some(&goal));
    }
}
