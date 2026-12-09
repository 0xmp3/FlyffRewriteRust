//! Town roads (session 51, the user's verdict of 2026-12-10: town bots "keep getting stuck between fences and such", and few are
//! seen moving; "a different approach"). Session 50 walked a town the hunters' way: a straight click, and the grid path of
//! [`super::path`] only when the line was blocked, searched in a 30 m window around the bot. In town that grazed fence ends and
//! house corners, and a goal past the window had no way at all (measured by `tests/playerbot_town_walk.rs`: 7-11 % of the legs
//! between town spots stuck, in all three towns).
//!
//! Now a town has a **road network**, built once with its layout ([`super::layout`]) from the server's collision and kept in the
//! same editable file:
//! - a walk grid of the town ([`GRID_M`]), flooded from the lodestar with the mover's own step test ([`super::path::step_open`]);
//!   every side of a cell that cannot be crossed (a fence, a wall, a house, water) is an edge of the street;
//! - each cell's **clearance**: how far the nearest edge of the street is;
//! - **nodes**: every spot of the layout (stalls, idle spots, bank and shop visits) and junctions placed in the middle of the
//!   streets and plazas (the cells of most clearance first, [`JUNCTION_GAP_M`] apart);
//! - **links** between nodes up to [`LINK_M`] apart whose straight line is open for a wide body ([`WIDE_M`], twice the mover's),
//!   so a walk along a link keeps off the fences.
//!
//! A bot walks a town as a player clicks through it ([`walk`]): to a node it can see, along the links (the shortest way, cutting
//! a corner where the wide line allows), then to its goal. A link that stalls is struck off for that walk; the bot goes back to
//! the last node and takes another way.

use super::layout::Place;
use super::path::{BODY, Solid, line_open_wide, step_open};
use super::town::Town;
use crate::bot::{Bot, BotError, BotErrorKind, WalkMode};
use flyff_sim::num::Vec3;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The walk grid's step (m).
pub const GRID_M: f32 = 1.5;
/// The most the walk grid strays above or below the lodestar (m).
pub const LEVEL_M: f32 = 12.0;
/// The half width of the body a link must let through (m): twice the mover's, so a walk along it keeps a metre off a fence.
pub const WIDE_M: f32 = 1.0;
/// The longest link (m).
pub const LINK_M: f32 = 22.0;
/// Between two junctions (m).
pub const JUNCTION_GAP_M: f32 = 9.0;
/// Between a junction and a spot (m).
const SPOT_GAP_M: f32 = 4.0;
/// The clearances a junction needs, widest first (m): plazas and streets, then lanes.
const CLEARANCE_PASSES: [f32; 3] = [3.0, 1.8, 1.1];
/// How far the clearance is looked for (m).
const CLEAR_MAX_M: f32 = 6.0;
/// Each node tries its nearest this many candidates for links.
const LINK_TRIES: usize = 14;
/// How far a bot looks for the node it starts from or ends at (m).
const NEAR_M: f32 = 28.0;
/// Re-plans of one walk after a link stalled.
const REPLANS: usize = 4;

/// A node of the roads: where it is and the nodes it links to (by index; a link counts both ways, so the file may list it once).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RoadNode {
    /// East.
    pub x: f32,
    /// Up (the ground).
    pub y: f32,
    /// South.
    pub z: f32,
    /// The nodes it links to.
    #[serde(default)]
    pub to: Vec<u16>,
}

impl RoadNode {
    /// As a vector.
    pub fn pos(&self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}

/// The four sides of a grid cell.
const SIDES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn flat(a: Vec3, b: Vec3) -> f32 {
    (a.x - b.x).hypot(a.z - b.z)
}

/// Builds the roads of `town` (its layout's spots already made) on `solid`. Empty when the lodestar stands on no walkable cell.
pub fn generate(town: &Town, solid: Solid<'_>) -> Roads {
    let l = &town.layout;
    let a = town.anchor;
    let radius = super::layout::limits(&town.key).0 + 15.0;
    let n = (radius / GRID_M).ceil() as i32;
    let at = |c: (i32, i32)| (a.x + c.0 as f32 * GRID_M, a.z + c.1 as f32 * GRID_M);
    // the flood: cell -> its height; the blocked sides
    let mut height: BTreeMap<(i32, i32), f32> = BTreeMap::new();
    let mut blocked: Vec<(f32, f32)> = Vec::new();
    // the open steps between cells (the lower cell first)
    let mut steps: BTreeSet<((i32, i32), (i32, i32))> = BTreeSet::new();
    let start = (0, 0);
    height.insert(start, a.y);
    let mut queue = VecDeque::from([start]);
    while let Some(c) = queue.pop_front() {
        let Some(&h) = height.get(&c) else { continue };
        let (x, z) = at(c);
        for (di, dj) in SIDES {
            let nc = (c.0 + di, c.1 + dj);
            let (nx, nz) = at(nc);
            let side = (x + di as f32 * GRID_M * 0.5, z + dj as f32 * GRID_M * 0.5);
            if nc.0.abs() > n || nc.1.abs() > n || (nx - a.x).hypot(nz - a.z) > radius {
                blocked.push(side);
                continue;
            }
            // each side once: from the cell with the lower key, unless the other is not reached yet
            if height.contains_key(&nc) && nc < c {
                continue;
            }
            match step_open(solid, Vec3::new(x, h, z), Vec3::new(nx, h, nz), false, BODY) {
                Some(nh) if (nh - a.y).abs() <= LEVEL_M => {
                    steps.insert((c.min(nc), c.max(nc)));
                    if let std::collections::btree_map::Entry::Vacant(e) = height.entry(nc) {
                        e.insert(nh);
                        queue.push_back(nc);
                    }
                }
                _ => blocked.push(side),
            }
        }
    }
    // the clearance of each cell: the nearest blocked side
    let bucket = |x: f32, z: f32| ((x / 3.0).floor() as i32, (z / 3.0).floor() as i32);
    let mut buckets: BTreeMap<(i32, i32), Vec<(f32, f32)>> = BTreeMap::new();
    for p in &blocked {
        buckets.entry(bucket(p.0, p.1)).or_default().push(*p);
    }
    let reach = (CLEAR_MAX_M / 3.0).ceil() as i32;
    let clearance = |x: f32, z: f32| -> f32 {
        let (bx, bz) = bucket(x, z);
        let mut best = CLEAR_MAX_M;
        for i in -reach..=reach {
            for j in -reach..=reach {
                if let Some(v) = buckets.get(&(bx + i, bz + j)) {
                    for p in v {
                        best = best.min((p.0 - x).hypot(p.1 - z));
                    }
                }
            }
        }
        best
    };
    let mut cells: Vec<(f32, Vec3)> = height
        .iter()
        .map(|(c, h)| {
            let (x, z) = at(*c);
            (clearance(x, z), Vec3::new(x, *h, z))
        })
        .collect();
    // most clearance first; ties by position (the same file at every build)
    cells.sort_by(|p, q| {
        q.0.total_cmp(&p.0)
            .then(p.1.x.total_cmp(&q.1.x))
            .then(p.1.z.total_cmp(&q.1.z))
    });
    // the nodes: the spots, then the junctions
    let mut nodes: Vec<Vec3> = Vec::new();
    for p in l
        .stalls
        .iter()
        .chain(&l.idle)
        .chain(&l.bank)
        .chain(&l.shops)
    {
        if nodes.iter().all(|q| flat(*q, p.pos()) > 0.5) {
            nodes.push(p.pos());
        }
    }
    let spots = nodes.len();
    for min in CLEARANCE_PASSES {
        for (c, p) in &cells {
            if *c < min {
                break;
            }
            let near_spot = nodes[..spots].iter().any(|q| flat(*q, *p) < SPOT_GAP_M);
            let near_junction = nodes[spots..].iter().any(|q| flat(*q, *p) < JUNCTION_GAP_M);
            if !near_spot && !near_junction {
                nodes.push(*p);
            }
        }
    }
    // the links: open for the wide body; a node left without one may take the mover's own width
    let mut links: BTreeSet<(usize, usize)> = BTreeSet::new();
    {
        let tries = |k: usize| -> Vec<usize> {
            let mut v: Vec<usize> = (0..nodes.len())
                .filter(|j| *j != k && flat(nodes[k], nodes[*j]) <= LINK_M)
                .collect();
            v.sort_by(|i, j| flat(nodes[k], nodes[*i]).total_cmp(&flat(nodes[k], nodes[*j])));
            v.truncate(LINK_TRIES);
            v
        };
        let open = |i: usize, j: usize, body: f32| {
            line_open_wide(solid, nodes[i], nodes[j], false, body)
                && line_open_wide(solid, nodes[j], nodes[i], false, body)
        };
        for k in 0..nodes.len() {
            for j in tries(k) {
                let key = (k.min(j), k.max(j));
                if !links.contains(&key) && open(k, j, WIDE_M) {
                    links.insert(key);
                }
            }
        }
        for k in 0..nodes.len() {
            if links.iter().any(|(i, j)| *i == k || *j == k) {
                continue;
            }
            for j in tries(k) {
                if open(k, j, BODY) {
                    links.insert((k.min(j), k.max(j)));
                }
            }
        }
    }
    // the cell of each node: a reached cell beside it that the mover steps to from it
    let cell_of = |p: Vec3| -> Option<(i32, i32)> {
        let (ci, cj) = (
            ((p.x - a.x) / GRID_M).round() as i32,
            ((p.z - a.z) / GRID_M).round() as i32,
        );
        let mut best: Option<(f32, (i32, i32))> = None;
        for di in -1..=1 {
            for dj in -1..=1 {
                let c = (ci + di, cj + dj);
                let Some(&h) = height.get(&c) else { continue };
                let (x, z) = at(c);
                let d = (x - p.x).hypot(z - p.z);
                if d <= 1.2
                    && (h - p.y).abs() <= 1.5
                    && best.is_none_or(|b| d < b.0)
                    && (d < 0.05 || line_open_wide(solid, p, Vec3::new(x, h, z), false, BODY))
                {
                    best = Some((d, c));
                }
            }
        }
        best.map(|b| b.1)
    };
    let mut node_cell: Vec<Option<(i32, i32)>> = nodes.iter().map(|p| cell_of(*p)).collect();
    // pieces cut off from the lodestar's (a lane that winds, a gate): joined along the walk grid's own open steps, the way
    // straightened into new nodes
    let Some(main) = (0..nodes.len())
        .filter(|k| node_cell[*k].is_some())
        .min_by(|i, j| flat(nodes[*i], a).total_cmp(&flat(nodes[*j], a)))
    else {
        return Roads::default();
    };
    let mut tried: BTreeSet<usize> = BTreeSet::new();
    loop {
        let joined = reached(nodes.len(), &links, main);
        let owner: BTreeMap<(i32, i32), usize> = joined
            .iter()
            .filter_map(|k| node_cell[*k].map(|c| (c, *k)))
            .collect();
        let Some(k) = (0..nodes.len())
            .find(|k| !joined.contains(k) && !tried.contains(k) && node_cell[*k].is_some())
        else {
            break;
        };
        tried.insert(k);
        let Some(c0) = node_cell[k] else { continue };
        // breadth first over the open steps to the nearest cell of a joined node
        let mut back: BTreeMap<(i32, i32), (i32, i32)> = BTreeMap::from([(c0, c0)]);
        let mut q = VecDeque::from([c0]);
        let mut end = None;
        while let Some(c) = q.pop_front() {
            if owner.contains_key(&c) {
                end = Some(c);
                break;
            }
            for (di, dj) in SIDES {
                let nc = (c.0 + di, c.1 + dj);
                if !back.contains_key(&nc) && steps.contains(&(c.min(nc), c.max(nc))) {
                    back.insert(nc, c);
                    q.push_back(nc);
                }
            }
        }
        let Some(end) = end else { continue };
        let Some(&to) = owner.get(&end) else { continue };
        let mut cells_way = vec![end];
        let mut c = end;
        while c != c0 {
            let Some(&p) = back.get(&c) else { break };
            c = p;
            cells_way.push(c);
        }
        cells_way.reverse();
        let mut pts: Vec<(Vec3, Option<(i32, i32)>)> = vec![(nodes[k], None)];
        for c in &cells_way {
            let (x, z) = at(*c);
            pts.push((
                Vec3::new(x, height.get(c).copied().unwrap_or(a.y), z),
                Some(*c),
            ));
        }
        pts.push((nodes[to], None));
        // straighten: from each kept point the furthest later one in an open line
        let mut prev = k;
        let mut i = 0;
        let last = pts.len() - 1;
        while i < last {
            let mut j = last;
            while j > i + 1 && !line_open_wide(solid, pts[i].0, pts[j].0, false, BODY) {
                j -= 1;
            }
            let id = if j == last {
                to
            } else {
                nodes.push(pts[j].0);
                node_cell.push(pts[j].1);
                nodes.len() - 1
            };
            links.insert((prev.min(id), prev.max(id)));
            prev = id;
            i = j;
        }
    }
    // what is still cut off is no place to go: its spots are left out of the layout ([`Roads::cut_off`])
    let joined = reached(nodes.len(), &links, main);
    let keep: Vec<usize> = (0..nodes.len()).filter(|k| joined.contains(k)).collect();
    let new_id: BTreeMap<usize, usize> = keep.iter().enumerate().map(|(n, k)| (*k, n)).collect();
    let cut_off: Vec<Vec3> = (0..spots)
        .filter(|k| !joined.contains(k))
        .map(|k| nodes[k])
        .collect();
    let mut out: Vec<RoadNode> = keep
        .iter()
        .map(|k| RoadNode {
            x: nodes[*k].x,
            y: nodes[*k].y,
            z: nodes[*k].z,
            to: Vec::new(),
        })
        .collect();
    for (i, j) in links {
        if let (Some(&ni), Some(&nj)) = (new_id.get(&i), new_id.get(&j))
            && let (Some(n), Ok(j16)) = (out.get_mut(ni), u16::try_from(nj))
        {
            n.to.push(j16);
        }
    }
    Roads {
        nodes: out,
        cut_off,
    }
}

/// What [`generate`] makes.
#[derive(Clone, Debug, Default)]
pub struct Roads {
    /// The roads.
    pub nodes: Vec<RoadNode>,
    /// The layout's spots no walk from the lodestar reaches (in a fenced yard, on a roof the layout took for ground): the
    /// generation leaves them out of the layout.
    pub cut_off: Vec<Vec3>,
}

/// Takes the spots at `cut_off` out of `l` (stalls, idle spots, bank and shop visits); the number taken out.
pub fn drop_spots(l: &mut super::layout::TownLayout, cut_off: &[Vec3]) -> usize {
    let off = |p: &Place| cut_off.iter().any(|q| flat(*q, p.pos()) < 0.5);
    let before = l.stalls.len() + l.idle.len() + l.bank.len() + l.shops.len();
    for v in [&mut l.stalls, &mut l.idle, &mut l.bank, &mut l.shops] {
        v.retain(|p| !off(p));
    }
    before - (l.stalls.len() + l.idle.len() + l.bank.len() + l.shops.len())
}

/// The nodes joined to `from` by `links`.
fn reached(n: usize, links: &BTreeSet<(usize, usize)>, from: usize) -> BTreeSet<usize> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, j) in links {
        if let Some(v) = adj.get_mut(*i) {
            v.push(*j);
        }
        if let Some(v) = adj.get_mut(*j) {
            v.push(*i);
        }
    }
    let mut seen = BTreeSet::from([from]);
    let mut q = VecDeque::from([from]);
    while let Some(k) = q.pop_front() {
        for j in adj.get(k).into_iter().flatten() {
            if seen.insert(*j) {
                q.push_back(*j);
            }
        }
    }
    seen
}

/// The links of `nodes` both ways.
pub fn adjacency(nodes: &[RoadNode]) -> Vec<Vec<usize>> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for j in &n.to {
            let j = usize::from(*j);
            if j < nodes.len() && j != i {
                if let Some(v) = adj.get_mut(i) {
                    v.push(j);
                }
                if let Some(v) = adj.get_mut(j) {
                    v.push(i);
                }
            }
        }
    }
    for v in &mut adj {
        v.sort_unstable();
        v.dedup();
    }
    adj
}

/// The shortest way over the roads: from one of `entries` (a node and the cost to reach it) to one of `exits` (a node and the cost
/// from it to the goal), not over a link in `banned`. The nodes in order.
pub fn route(
    nodes: &[RoadNode],
    entries: &[(usize, f32)],
    exits: &[(usize, f32)],
    banned: &BTreeSet<(usize, usize)>,
) -> Option<Vec<usize>> {
    let adj = adjacency(nodes);
    let mut cost = vec![f32::INFINITY; nodes.len()];
    let mut prev = vec![usize::MAX; nodes.len()];
    let mut done = vec![false; nodes.len()];
    for (k, c) in entries {
        if let Some(slot) = cost.get_mut(*k)
            && *c < *slot
        {
            *slot = *c;
        }
    }
    // a few hundred nodes: the plain O(n^2) Dijkstra
    loop {
        let mut pick: Option<usize> = None;
        for k in 0..nodes.len() {
            if !done[k] && cost[k].is_finite() && pick.is_none_or(|p| cost[k] < cost[p]) {
                pick = Some(k);
            }
        }
        let Some(k) = pick else { break };
        done[k] = true;
        for &j in &adj[k] {
            if banned.contains(&(k, j)) || banned.contains(&(j, k)) {
                continue;
            }
            let c = cost[k] + flat(nodes[k].pos(), nodes[j].pos());
            if c < cost[j] {
                cost[j] = c;
                prev[j] = k;
            }
        }
    }
    let (end, _) = exits
        .iter()
        .filter(|(k, _)| cost.get(*k).is_some_and(|c| c.is_finite()))
        .map(|(k, c)| (*k, cost[*k] + c))
        .min_by(|x, y| x.1.total_cmp(&y.1))?;
    let mut way = vec![end];
    let mut k = end;
    while prev[k] != usize::MAX {
        k = prev[k];
        way.push(k);
    }
    way.reverse();
    Some(way)
}

/// The nodes within [`NEAR_M`] of `p`, nearest first, that the bot's sim sees a clear line to (from `p` when `from_p`, else to it).
fn near_open(
    b: &Bot,
    nodes: &[RoadNode],
    p: Vec3,
    from_p: bool,
    skip: &BTreeSet<usize>,
) -> Vec<(usize, f32)> {
    let mut v: Vec<(usize, f32)> = nodes
        .iter()
        .enumerate()
        .filter(|(k, _)| !skip.contains(k))
        .map(|(k, n)| (k, flat(n.pos(), p)))
        .filter(|(_, d)| *d <= NEAR_M)
        .collect();
    v.sort_by(|x, y| x.1.total_cmp(&y.1));
    v.truncate(8);
    let s = Solid::of(&b.world().sim);
    v.into_iter()
        .filter(|(k, _)| {
            let n = nodes[*k].pos();
            if from_p {
                line_open_wide(s, p, n, true, BODY)
            } else {
                line_open_wide(s, n, p, false, BODY)
            }
        })
        .collect()
}

/// One click walk; `false` when it stalled.
async fn click(b: &mut Bot, p: Vec3, tol: f32, via: bool) -> Result<bool, BotError> {
    let r = if via {
        b.walk_via(p, WalkMode::Click, tol).await
    } else {
        b.walk_to(p, WalkMode::Click, tol).await
    };
    match r {
        Ok(_) => Ok(true),
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Walks to `goal` in `town` over its roads (a town without roads: the hunters' way). `true` when it got there (2 m).
pub async fn walk(b: &mut Bot, town: &Town, goal: Vec3) -> Result<bool, BotError> {
    walk_near(b, town, goal, 0.0).await
}

/// [`walk`], stopping `off` metres short of `goal` (a stall: the visitor stands before the seller, not on it).
pub async fn walk_near(b: &mut Bot, town: &Town, goal: Vec3, off: f32) -> Result<bool, BotError> {
    let nodes = &town.layout.roads;
    let there = |b: &Bot| b.pos().is_some_and(|p| flat(p, goal) <= 2.0 + off);
    let tol = 1.0 + off;
    let Some(here) = b.pos() else {
        return Ok(false);
    };
    // near and in a wide clear line: straight there
    if flat(here, goal) <= LINK_M
        && line_open_wide(Solid::of(&b.world().sim), here, goal, true, WIDE_M)
        && click(b, goal, tol, false).await?
    {
        return Ok(true);
    }
    if !nodes.is_empty() {
        let mut banned: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut bad_ends: BTreeSet<usize> = BTreeSet::new();
        let mut bad_starts: BTreeSet<usize> = BTreeSet::new();
        'plan: for _ in 0..REPLANS {
            let Some(here) = b.pos() else { break };
            let mut entries = near_open(b, nodes, here, true, &bad_starts);
            if entries.is_empty() {
                // nothing in sight: the grid path to the nearest node
                let nearest =
                    (0..nodes.len())
                        .filter(|k| !bad_starts.contains(k))
                        .min_by(|i, j| {
                            flat(nodes[*i].pos(), here).total_cmp(&flat(nodes[*j].pos(), here))
                        });
                let Some(k) = nearest else { break };
                tracing::debug!(target: "roads", "{}: no node in sight at {here:?}, approach node {k}", b.me().name);
                super::brain::approach(b, nodes[k].pos()).await?;
                if !click(b, nodes[k].pos(), 1.2, true).await? {
                    bad_starts.insert(k);
                    continue;
                }
                entries = vec![(k, 0.0)];
            }
            let exits = near_open(b, nodes, goal, false, &bad_ends);
            let exits = if exits.is_empty() {
                // the goal's land maybe not loaded yet: the nearest nodes; the last stretch is checked as it is walked
                let mut v: Vec<(usize, f32)> = (0..nodes.len())
                    .filter(|k| !bad_ends.contains(k))
                    .map(|k| (k, flat(nodes[k].pos(), goal)))
                    .filter(|(_, d)| *d <= NEAR_M)
                    .collect();
                v.sort_by(|x, y| x.1.total_cmp(&y.1));
                v.truncate(3);
                v
            } else {
                exits
            };
            let Some(way) = route(nodes, &entries, &exits, &banned) else {
                tracing::debug!(target: "roads", "{}: no route from {here:?} to {goal:?} (entries {entries:?}, exits {exits:?})", b.me().name);
                break;
            };
            let mut last: Option<usize> = None;
            let mut i = 0;
            while i < way.len() {
                let k = way[i];
                // cut the corner: the node after this one in a wide clear line, not far
                if let (Some(&next), Some(pos)) = (way.get(i + 1), b.pos())
                    && flat(pos, nodes[next].pos()) <= LINK_M
                    && line_open_wide(
                        Solid::of(&b.world().sim),
                        pos,
                        nodes[next].pos(),
                        true,
                        WIDE_M,
                    )
                {
                    i += 1;
                    continue;
                }
                if !click(b, nodes[k].pos(), 1.2, true).await? {
                    tracing::debug!(target: "roads", "{}: stalled at {:?} on the way {last:?} -> {k} {:?}", b.me().name, b.pos(), nodes[k].pos());
                    match last {
                        Some(p) => {
                            banned.insert((p, k));
                            let _ = click(b, nodes[p].pos(), 1.2, true).await?;
                        }
                        None => {
                            bad_starts.insert(k);
                        }
                    }
                    continue 'plan;
                }
                last = Some(k);
                i += 1;
            }
            if click(b, goal, tol, false).await? || there(b) {
                return Ok(true);
            }
            tracing::debug!(target: "roads", "{}: last stretch {last:?} -> {goal:?} stalled at {:?}", b.me().name, b.pos());
            if let Some(k) = last {
                bad_ends.insert(k);
            }
        }
    }
    // no road gets there: the hunters' way
    tracing::debug!(target: "roads", "{}: the hunters' way to {goal:?} from {:?}", b.me().name, b.pos());
    super::brain::approach(b, goal).await?;
    let _ = click(b, goal, tol, false).await?;
    Ok(there(b))
}

/// A spot of the roads near `p` (within `within`), drawn by `seed`: somewhere to stroll to.
pub fn node_near(town: &Town, p: Vec3, within: f32, seed: u64) -> Option<Place> {
    let v: Vec<&RoadNode> = town
        .layout
        .roads
        .iter()
        .filter(|n| flat(n.pos(), p) <= within)
        .collect();
    if v.is_empty() {
        return None;
    }
    let n = v[(seed % v.len() as u64) as usize]; // BOUNDS: below the length
    Some(Place {
        x: n.x,
        y: n.y,
        z: n.z,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(x: f32, z: f32, to: &[u16]) -> RoadNode {
        RoadNode {
            x,
            y: 0.0,
            z,
            to: to.to_vec(),
        }
    }

    #[test]
    fn routes_go_the_short_way_and_around_a_struck_link() {
        // a square 0-1-2-3 with a diagonal 0-2 listed once
        let nodes = vec![
            node(0.0, 0.0, &[1, 2]),
            node(10.0, 0.0, &[2]),
            node(10.0, 10.0, &[3]),
            node(0.0, 10.0, &[0]),
        ];
        let none = BTreeSet::new();
        assert_eq!(
            route(&nodes, &[(0, 0.0)], &[(2, 0.0)], &none),
            Some(vec![0, 2])
        );
        // the diagonal struck off: round one side
        let banned = BTreeSet::from([(2, 0)]);
        let way = route(&nodes, &[(0, 0.0)], &[(2, 0.0)], &banned).unwrap();
        assert_eq!(way.len(), 3);
        // the exit with the cheaper last stretch wins
        assert_eq!(
            route(&nodes, &[(0, 0.0)], &[(1, 50.0), (3, 1.0)], &none),
            Some(vec![0, 3])
        );
        // cut off
        let cut = vec![node(0.0, 0.0, &[]), node(5.0, 0.0, &[])];
        assert_eq!(route(&cut, &[(0, 0.0)], &[(1, 0.0)], &none), None);
    }
}
