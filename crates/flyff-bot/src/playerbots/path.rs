//! Pathfinding for the playerbots: a grid A* over the bot's own collision world (the terrain and the static objects its client sim
//! has loaded). Flyff has no navigation mesh; a player clicks around a fence. A bot asks this module for a way when the straight line is
//! blocked.
//!
//! A step between two neighbouring cells (2 m) is open when the ground there may be walked on (`HATTR_NOWALK` is not), the height changes
//! by at most [`MAX_RISE`] and horizontal rays at knee and chest height hit no static object or ctrl on the way. The cell path is then
//! straightened: from each waypoint, the furthest later one in a clear line is kept.

use flyff_sim::CollisionWorld;
use flyff_sim::client::ClientSim;
use flyff_sim::collision::client_query::{RAY_CTRL, RAY_STATIC};
use flyff_sim::collision::dynamic::DynamicColliders;
use flyff_sim::collision::terrain::QueryCtx;
use flyff_sim::num::Vec3;
use flyff_sim::types::{HATTR_NOMOVE, HATTR_NOWALK};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

/// The side of a grid cell, metres.
const CELL: f32 = 2.0;
/// The most a step of one cell may climb or drop, metres.
const MAX_RISE: f32 = 1.4;
/// The most a step may drop, metres (the mover falls; it does not climb).
const MAX_DROP: f32 = 3.0;
/// The grid reaches this far beyond the box of start and goal, metres.
const MARGIN: f32 = 30.0;
/// The search gives up after this many expanded cells (a goal behind a wall of the whole window).
const MAX_EXPANDED: usize = 12_000;
/// The heights of the probe rays above the ground (knee, chest).
const RAY_HEIGHTS: [f32; 2] = [0.5, 1.3];
/// The height of the mover's own collision probe (`process_ground`: the knee, `pos + 0.4`).
const KNEE: f32 = 0.4;
/// A body's half width: the rays reach this much beyond the next point.
pub const BODY: f32 = 0.5;

/// What the checks collide with: the static world and the ctrls (a bot: its client sim's; the server: its collision and no ctrls,
/// for the town roads of [`super::roads`]).
#[derive(Clone, Copy)]
pub struct Solid<'a> {
    /// Terrain and static objects.
    pub world: &'a CollisionWorld,
    /// The ctrls.
    pub ctrls: &'a DynamicColliders,
}

impl<'a> Solid<'a> {
    /// A bot's client sim.
    pub fn of(sim: &'a ClientSim) -> Solid<'a> {
        Solid {
            world: sim.world(),
            ctrls: sim.colliders(),
        }
    }
}

/// The ground height a walker at `(x, z)` stands on, coming from `from_y` (it may step up onto an object up to [`MAX_RISE`]).
///
/// The higher of `full_height` and the mover's own landing test (`process_under_collision`, as `process_ground` lands): some objects
/// the mover stands on are missing from `full_height` (a bot on an object 1.4 m up in Flaris, where `full_height` gave the land).
fn ground(s: Solid<'_>, x: f32, z: f32, from_y: f32) -> f32 {
    let w = s.world;
    let full = w.full_height(Vec3::new(x, from_y + MAX_RISE, z));
    let mut q = QueryCtx::new(from_y);
    let (under, _) = w.process_under_collision(s.ctrls, Vec3::new(x, from_y + 1.0, z), &mut q);
    full.max(under)
}

/// Whether a walker may stand at `(x, z)` near height `y`: the mover's landing test there gives no slide.
fn standable(s: Solid<'_>, x: f32, z: f32, y: f32) -> bool {
    let mut q = QueryCtx::new(y);
    let (_, slide) = s
        .world
        .process_under_collision(s.ctrls, Vec3::new(x, y + 1.0, z), &mut q);
    slide.y == 0.0
}

/// Whether a walker can go in a straight line from `a` to `b` (both on the ground); `Some(height at b)` when it can.
///
/// `leaving`: `a` is where the walker stands now, maybe pressed against a fence or a wall. Then the rays start at `a` itself, not half a
/// body behind it: else every step out of that spot hits the obstacle at the walker's back, and a bot against the fence finds no way out
/// (the cluster at the Flaris fence, the user's third look, 2026-12-04).
fn open(sim: &ClientSim, a: Vec3, b: Vec3, leaving: bool) -> Option<f32> {
    step_open(Solid::of(sim), a, b, leaving, BODY)
}

/// [`open`] on any [`Solid`], for a body of half width `body` (the town roads check a wider one: a way that keeps off fences).
pub fn step_open(s: Solid<'_>, a: Vec3, b: Vec3, leaving: bool, body: f32) -> Option<f32> {
    let w = s.world;
    // the mover stops on both (`step_attr_ground`)
    if matches!(w.height_attr(b.x, b.z), HATTR_NOWALK | HATTR_NOMOVE) {
        return None;
    }
    let hb = ground(s, b.x, b.z, a.y);
    if hb - a.y > MAX_RISE || a.y - hb > MAX_DROP {
        return None;
    }
    // a steep face of an object: the mover's landing test slides it back off (`process_ground`, `slide.y != 0`)
    if !standable(s, b.x, b.z, hb)
        || !standable(s, (a.x + b.x) * 0.5, (a.z + b.z) * 0.5, (a.y + hb) * 0.5)
    {
        return None;
    }
    let (dx, dz) = (b.x - a.x, b.z - a.z);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 1e-3 {
        return Some(hb);
    }
    let dir = Vec3::new(dx / len, 0.0, dz / len);
    let back = Vec3::new(-dir.x, 0.0, -dir.z);
    // the body's width: the centre line and both edges; both ways, as the meshes are back-face culled (a fence seen from behind)
    let side = Vec3::new(-dir.z * body, 0.0, dir.x * body);
    let offsets = [Vec3::ZERO, side, Vec3::new(-side.x, 0.0, -side.z)];
    let behind = if leaving { 0.0 } else { body };
    for h in RAY_HEIGHTS {
        for off in offsets {
            let o = Vec3::new(
                a.x + off.x - dir.x * behind,
                a.y + h,
                a.z + off.z - dir.z * behind,
            );
            let e = Vec3::new(
                b.x + off.x + dir.x * body,
                hb + h,
                b.z + off.z + dir.z * body,
            );
            let reach = len + body + behind;
            // first the mover's own probe at knee height (`ProcessCollision`): what it reports, the walk stops at
            if h == RAY_HEIGHTS[0] {
                let ko = Vec3::new(o.x, a.y + KNEE, o.z);
                let ke = Vec3::new(e.x, hb + KNEE, e.z);
                let dyn_ = s.ctrls;
                if w.process_collision(dyn_, ko, dir * reach, 0).0 != 0
                    || w.process_collision(dyn_, ke, back * reach, 0).0 != 0
                {
                    return None;
                }
            }
            if w.ray_cast(s.ctrls, o, dir, reach, RAY_STATIC | RAY_CTRL)
                .is_some()
                || w.ray_cast(s.ctrls, e, back, reach, RAY_STATIC | RAY_CTRL)
                    .is_some()
            {
                return None;
            }
        }
    }
    Some(hb)
}

/// Whether the straight line from `a` to `b` is open, checked in steps of one cell (slopes and obstacles on the way).
pub fn line_clear(sim: &ClientSim, a: Vec3, b: Vec3) -> bool {
    line_open(sim, a, b, false)
}

fn line_open(sim: &ClientSim, a: Vec3, b: Vec3, from_stand: bool) -> bool {
    line_open_wide(Solid::of(sim), a, b, from_stand, BODY)
}

/// Whether the straight line from `a` to `b` is open for a body of half width `body` ([`step_open`] cell by cell).
pub fn line_open_wide(s: Solid<'_>, a: Vec3, b: Vec3, from_stand: bool, body: f32) -> bool {
    let (dx, dz) = (b.x - a.x, b.z - a.z);
    let len = (dx * dx + dz * dz).sqrt();
    let steps = (len / CELL).ceil().max(1.0) as u32;
    let mut at = Vec3::new(a.x, ground(s, a.x, a.z, a.y), a.z);
    for i in 1..=steps {
        let k = i as f32 / steps as f32;
        let next = Vec3::new(a.x + dx * k, at.y, a.z + dz * k);
        match step_open(s, at, next, from_stand && i == 1, body) {
            Some(h) => at = Vec3::new(next.x, h, next.z),
            None => return false,
        }
    }
    true
}

/// The searched cells: cell -> (cost so far, ground height, parent).
type Seen = HashMap<(i32, i32), (f32, f32, (i32, i32))>;

#[derive(Clone, Copy, PartialEq)]
struct Node {
    f: f32,
    cell: (i32, i32),
}

impl Eq for Node {}

impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        // the lowest f first
        other
            .f
            .total_cmp(&self.f)
            .then_with(|| self.cell.cmp(&other.cell))
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A way from `from` to `to` as waypoints (the first after `from`, the last at `to`), or `None` when the window holds none.
///
/// The search is strict first. Only when not one step out of the start is open (a walker pressed against a fence or a wall) does it
/// search again with the first step checked from where the walker stands ([`open`]'s `leaving`); everywhere else the strict check found
/// the ways the mover can really walk (a bot on a raised object, `tests/playerbot_path.rs` direction 7).
pub fn find_path(sim: &ClientSim, from: Vec3, to: Vec3) -> Option<Vec<Vec3>> {
    if line_clear(sim, from, to) {
        return Some(vec![to]);
    }
    match search(sim, from, to, false) {
        Search::Trapped => match search(sim, from, to, true) {
            Search::Found(p) => Some(p),
            _ => None,
        },
        Search::Found(p) => Some(p),
        Search::None => None,
    }
}

enum Search {
    Found(Vec<Vec3>),
    /// No step out of the start cell is open.
    Trapped,
    None,
}

fn search(sim: &ClientSim, from: Vec3, to: Vec3, lenient_start: bool) -> Search {
    let cell_of = |p: Vec3| {
        (
            ((p.x - from.x) / CELL).round() as i32,
            ((p.z - from.z) / CELL).round() as i32,
        )
    };
    let centre = |c: (i32, i32)| (from.x + c.0 as f32 * CELL, from.z + c.1 as f32 * CELL);
    let goal = cell_of(to);
    let (lo_x, hi_x) = (
        goal.0.min(0) - (MARGIN / CELL) as i32,
        goal.0.max(0) + (MARGIN / CELL) as i32,
    );
    let (lo_z, hi_z) = (
        goal.1.min(0) - (MARGIN / CELL) as i32,
        goal.1.max(0) + (MARGIN / CELL) as i32,
    );
    let h = |c: (i32, i32)| {
        let (dx, dz) = ((c.0 - goal.0).abs() as f32, (c.1 - goal.1).abs() as f32);
        (dx.max(dz) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dz)) * CELL
    };
    let mut seen: Seen = HashMap::new();
    let mut open_set = BinaryHeap::new();
    let start_y = ground(Solid::of(sim), from.x, from.z, from.y);
    seen.insert((0, 0), (0.0, start_y, (0, 0)));
    open_set.push(Node {
        f: h((0, 0)),
        cell: (0, 0),
    });
    let mut expanded = 0usize;
    let mut reached = None;
    while let Some(Node { cell, .. }) = open_set.pop() {
        if cell == goal {
            reached = Some(cell);
            break;
        }
        expanded += 1;
        if expanded > MAX_EXPANDED {
            return Search::None;
        }
        let Some(&(g, y, _)) = seen.get(&cell) else {
            continue;
        };
        let (cx, cz) = centre(cell);
        for (dx, dz) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ] {
            let next = (cell.0 + dx, cell.1 + dz);
            if next.0 < lo_x || next.0 > hi_x || next.1 < lo_z || next.1 > hi_z {
                continue;
            }
            let step = if dx != 0 && dz != 0 {
                CELL * std::f32::consts::SQRT_2
            } else {
                CELL
            };
            let g2 = g + step;
            if seen.get(&next).is_some_and(|s| s.0 <= g2) {
                continue;
            }
            let (nx, nz) = centre(next);
            // out of the start cell (the lenient search): from where the walker really stands
            let leaving = lenient_start && cell == (0, 0);
            let at = if leaving {
                Vec3::new(from.x, y, from.z)
            } else {
                Vec3::new(cx, y, cz)
            };
            let Some(ny) = open(sim, at, Vec3::new(nx, y, nz), leaving) else {
                continue;
            };
            seen.insert(next, (g2, ny, cell));
            open_set.push(Node {
                f: g2 + h(next),
                cell: next,
            });
        }
    }
    let Some(mut cell) = reached else {
        return if expanded == 1 {
            Search::Trapped
        } else {
            Search::None
        };
    };
    let mut cells = vec![cell];
    while cell != (0, 0) {
        let Some(s) = seen.get(&cell) else {
            return Search::None;
        };
        cell = s.2;
        cells.push(cell);
    }
    cells.reverse();
    let pts: Vec<Vec3> = cells
        .iter()
        .map(|c| {
            let (x, z) = centre(*c);
            Vec3::new(x, seen.get(c).map_or(from.y, |s| s.1), z)
        })
        .collect();
    // straighten: from each kept point, the furthest later point in a clear line
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < pts.len() {
        let mut j = pts.len() - 1;
        while j > i + 1 && !line_open(sim, pts[i], pts[j], lenient_start && i == 0) {
            j -= 1;
        }
        out.push(pts[j]);
        i = j;
    }
    if let Some(last) = out.last_mut() {
        *last = to;
    }
    Search::Found(out)
}
