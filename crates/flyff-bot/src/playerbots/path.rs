//! Pathfinding for the playerbots: a grid A* over the bot's own collision world (the terrain and the static objects its client sim
//! has loaded). Flyff has no navigation mesh; a player clicks around a fence. A bot asks this module for a way when the straight line is
//! blocked.
//!
//! A step between two neighbouring cells (2 m) is open when the ground there may be walked on (`HATTR_NOWALK` is not), the height changes
//! by at most [`MAX_RISE`] and horizontal rays at knee and chest height hit no static object or ctrl on the way. The cell path is then
//! straightened: from each waypoint, the furthest later one in a clear line is kept.

use flyff_sim::client::ClientSim;
use flyff_sim::collision::client_query::{RAY_CTRL, RAY_STATIC};
use flyff_sim::num::Vec3;
use flyff_sim::types::HATTR_NOWALK;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

/// The side of a grid cell, metres.
const CELL: f32 = 2.0;
/// The most a step of one cell may climb or drop, metres.
const MAX_RISE: f32 = 1.4;
/// The grid reaches this far beyond the box of start and goal, metres.
const MARGIN: f32 = 30.0;
/// The search gives up after this many expanded cells (a goal behind a wall of the whole window).
const MAX_EXPANDED: usize = 12_000;
/// The heights of the probe rays above the ground (knee, chest).
const RAY_HEIGHTS: [f32; 2] = [0.5, 1.3];
/// A body's half width: the rays reach this much beyond the next point.
const BODY: f32 = 0.5;

/// The ground height a walker at `(x, z)` stands on, coming from `from_y` (it may step up onto an object up to [`MAX_RISE`]).
fn ground(sim: &ClientSim, x: f32, z: f32, from_y: f32) -> f32 {
    sim.world().full_height(Vec3::new(x, from_y + MAX_RISE, z))
}

/// Whether a walker can go in a straight line from `a` to `b` (both on the ground); `Some(height at b)` when it can.
fn open(sim: &ClientSim, a: Vec3, b: Vec3) -> Option<f32> {
    let w = sim.world();
    if w.height_attr(b.x, b.z) == HATTR_NOWALK {
        return None;
    }
    let hb = ground(sim, b.x, b.z, a.y);
    if (hb - a.y).abs() > MAX_RISE {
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
    let side = Vec3::new(-dir.z * BODY, 0.0, dir.x * BODY);
    for h in RAY_HEIGHTS {
        for off in [Vec3::ZERO, side, Vec3::new(-side.x, 0.0, -side.z)] {
            let o = Vec3::new(
                a.x + off.x - dir.x * BODY,
                a.y + h,
                a.z + off.z - dir.z * BODY,
            );
            let e = Vec3::new(
                b.x + off.x + dir.x * BODY,
                hb + h,
                b.z + off.z + dir.z * BODY,
            );
            let reach = len + 2.0 * BODY;
            if w.ray_cast(sim.colliders(), o, dir, reach, RAY_STATIC | RAY_CTRL)
                .is_some()
                || w.ray_cast(sim.colliders(), e, back, reach, RAY_STATIC | RAY_CTRL)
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
    let (dx, dz) = (b.x - a.x, b.z - a.z);
    let len = (dx * dx + dz * dz).sqrt();
    let steps = (len / CELL).ceil().max(1.0) as u32;
    let mut at = Vec3::new(a.x, ground(sim, a.x, a.z, a.y), a.z);
    for i in 1..=steps {
        let k = i as f32 / steps as f32;
        let next = Vec3::new(a.x + dx * k, at.y, a.z + dz * k);
        match open(sim, at, next) {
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
pub fn find_path(sim: &ClientSim, from: Vec3, to: Vec3) -> Option<Vec<Vec3>> {
    if line_clear(sim, from, to) {
        return Some(vec![to]);
    }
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
    let start_y = ground(sim, from.x, from.z, from.y);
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
            return None;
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
            let Some(ny) = open(sim, Vec3::new(cx, y, cz), Vec3::new(nx, y, nz)) else {
                continue;
            };
            seen.insert(next, (g2, ny, cell));
            open_set.push(Node {
                f: g2 + h(next),
                cell: next,
            });
        }
    }
    let mut cell = reached?;
    let mut cells = vec![cell];
    while cell != (0, 0) {
        cell = seen.get(&cell)?.2;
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
        while j > i + 1 && !line_clear(sim, pts[i], pts[j]) {
            j -= 1;
        }
        out.push(pts[j]);
        i = j;
    }
    if let Some(last) = out.last_mut() {
        *last = to;
    }
    Some(out)
}
