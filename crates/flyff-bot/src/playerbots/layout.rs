//! Town layout (step 2 of `notes/playerbots-town.md`): where in a town the shop bots put their stalls and where the idlers stand.
//! Generated once from the world's ground and NPCs, written to `<home>/data/playerbots-towns.json`, and read back from there at
//! every start, so the user can move, add or delete spots by hand (the user, 2026-12-07: "generated into an editable file").
//!
//! A spot must be:
//! - **open**: nothing above it up to 60 m (no roof, tree, awning or sign), on walkable ground (`HATTR_NONE`);
//! - **level with the town**: within [`LEVEL_M`] of the lodestar's height, flat within [`FLAT_M`] a metre around;
//! - **reachable**: joined to the lodestar by open ground (a walk over the grid, steps of at most [`STEP_M`] up or down), so no
//!   spot lies behind a wall, in a closed yard or on a roof;
//! - **out of the way**: [`LODESTAR_CLEAR_M`] from the lodestar, [`NPC_CLEAR_M`] from every NPC.
//!
//! Stalls fill the **busiest quarter** first (spots within [`STREET_M`] of an NPC, by the number of NPCs within [`DENSITY_M`]:
//! in Flaris Juria, the station and the shopkeepers), at least [`STALL_GAP_M`] apart; the plaza around the lodestar
//! ([`PLAZA_M`]) holds a sixth of them (the user's test of 2026-12-09: all 48 of Flaris stood on the plaza,
//! "theyre all sort of in one place"). Idle spots lie near the NPCs and the lodestar, [`IDLE_GAP_M`] apart and off the stalls.

use super::town::Town;
use flyff_sim::num::Vec3;
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

/// The grid's step.
pub const GRID_M: f32 = 1.5;
/// The most a spot may lie above or below the lodestar.
pub const LEVEL_M: f32 = 5.0;
/// The most the ground may rise or fall a metre around a spot.
pub const FLAT_M: f32 = 0.4;
/// The most the ground may rise or fall between two neighbouring cells of the walk.
pub const STEP_M: f32 = 0.6;
/// Kept free around the lodestar (where players are revived and arrive by Blinkwing).
pub const LODESTAR_CLEAR_M: f32 = 7.0;
/// Kept free around every NPC.
pub const NPC_CLEAR_M: f32 = 4.0;
/// Idle spots stand in groups of this many ([`generate`]).
const GROUP: usize = 3;
/// The spots of a group lie within this of its first (m).
const GROUP_M: f32 = 6.0;
/// Between two stalls.
pub const STALL_GAP_M: f32 = 5.0;
/// A spot this close to an NPC is on a shop street.
pub const STREET_M: f32 = 20.0;
/// The plaza around the lodestar.
pub const PLAZA_M: f32 = 22.0;
/// The NPCs within this of a spot make its quarter busy.
pub const DENSITY_M: f32 = 35.0;
/// Between two idle spots.
pub const IDLE_GAP_M: f32 = 3.0;
/// Between an idle spot and a stall.
pub const IDLE_STALL_GAP_M: f32 = 2.5;

/// How far from the lodestar a town's spots lie, and how many of each (Claude's numbers, 2026-12-09; the user: "30 at least in
/// Flaris, maybe more. 10-20 idlers").
pub fn limits(key: &str) -> (f32, usize, usize) {
    match key {
        "flaris" => (140.0, 48, 40),
        _ => (120.0, 20, 20),
    }
}

/// A spot.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    /// East.
    pub x: f32,
    /// Up (the ground).
    pub y: f32,
    /// South.
    pub z: f32,
}

impl Place {
    /// As a vector.
    pub fn pos(&self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }

    pub fn dist(&self, x: f32, z: f32) -> f32 {
        (self.x - x).hypot(self.z - z)
    }
}

/// One town's spots.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TownLayout {
    /// The town's revival key.
    pub key: String,
    /// Where the stalls stand, nearest to the lodestar first.
    pub stalls: Vec<Place>,
    /// Where the idlers stand.
    pub idle: Vec<Place>,
    /// Where a player stands at a banker (the idlers' bank visit, [`super::idle`]; session 50, version 3).
    #[serde(default)]
    pub bank: Vec<Place>,
    /// Where a player stands at a shopkeeper (the idlers' shopping round).
    #[serde(default)]
    pub shops: Vec<Place>,
    /// The town's roads ([`super::roads`]; session 51): made from the server's collision when missing, so the spots above stay
    /// as the user left them.
    #[serde(default)]
    pub roads: Vec<super::roads::RoadNode>,
}

/// An NPC a town bot visits: a banker or a shopkeeper (from `character.inc`'s menus and shop tabs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Post {
    /// East.
    pub x: f32,
    /// South.
    pub z: f32,
    /// A banker (`MMI_BANKING`), else a shopkeeper.
    pub bank: bool,
}

/// What the generator asks of the world.
pub trait Ground {
    /// The height of the first thing below `(x, y, z)`: an object's top, else the land (`GetFullHeight`).
    fn height_below(&self, x: f32, y: f32, z: f32) -> f32;
    /// The land at `(x, z)` may be walked (`HATTR_NONE`).
    fn walkable(&self, x: f32, z: f32) -> bool;
    /// The height of the land itself at `(x, z)`, objects left out.
    fn land_height(&self, x: f32, z: f32) -> f32;
}

/// How close to its NPC a visit spot lies at most.
pub const POST_M: f32 = 7.0;

/// Builds `town`'s layout on `ground`, with the NPCs at `npcs` (x, z) kept clear and a visit spot before each of `posts`.
pub fn generate(
    town: &Town,
    ground: &dyn Ground,
    npcs: &[(f32, f32)],
    posts: &[Post],
) -> TownLayout {
    let (radius, stalls_max, idle_max) = limits(&town.key);
    let a = town.anchor;
    let n = (radius / GRID_M).ceil() as i32;
    let side = (2 * n + 1) as usize;
    let at = |i: i32, j: i32| (a.x + i as f32 * GRID_M, a.z + j as f32 * GRID_M);
    // the standing height of each cell, `None` where it is no spot
    let stand = |x: f32, z: f32| -> Option<f32> {
        if !ground.walkable(x, z) {
            return None;
        }
        let h = ground.height_below(x, a.y + 3.0, z);
        if (h - a.y).abs() > LEVEL_M {
            return None;
        }
        // open sky: from far above the first thing hit is this ground
        if (ground.height_below(x, a.y + 60.0, z) - h).abs() > 0.3 {
            return None;
        }
        for (dx, dz) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            if (ground.height_below(x + dx, a.y + 3.0, z + dz) - h).abs() > FLAT_M {
                return None;
            }
        }
        Some(h)
    };
    let mut cells: Vec<Option<f32>> = vec![None; side * side];
    let idx = |i: i32, j: i32| ((j + n) as usize) * side + (i + n) as usize;
    for j in -n..=n {
        for i in -n..=n {
            let (x, z) = at(i, j);
            if (x - a.x).hypot(z - a.z) <= radius {
                cells[idx(i, j)] = stand(x, z);
            }
        }
    }
    // the walk from the open cell nearest the lodestar
    let start = (-n..=n)
        .flat_map(|j| (-n..=n).map(move |i| (i, j)))
        .filter(|(i, j)| cells[idx(*i, *j)].is_some())
        .min_by_key(|(i, j)| i * i + j * j);
    let mut reached: BTreeSet<(i32, i32)> = BTreeSet::new();
    if let Some(s) = start {
        let mut queue = VecDeque::from([s]);
        reached.insert(s);
        while let Some((i, j)) = queue.pop_front() {
            let Some(h) = cells[idx(i, j)] else { continue };
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (ni, nj) = (i + di, j + dj);
                if ni.abs() > n || nj.abs() > n || reached.contains(&(ni, nj)) {
                    continue;
                }
                if let Some(nh) = cells[idx(ni, nj)]
                    && (nh - h).abs() <= STEP_M
                {
                    reached.insert((ni, nj));
                    queue.push_back((ni, nj));
                }
            }
        }
    }
    let near_npc = |x: f32, z: f32| {
        npcs.iter()
            .map(|(nx, nz)| (nx - x).hypot(nz - z))
            .fold(f32::MAX, f32::min)
    };
    let mut free: Vec<Place> = reached
        .iter()
        .filter_map(|(i, j)| {
            let (x, z) = at(*i, *j);
            let y = cells[idx(*i, *j)]?;
            ((x - a.x).hypot(z - a.z) >= LODESTAR_CLEAR_M && near_npc(x, z) >= NPC_CLEAR_M)
                .then_some(Place { x, y, z })
        })
        .collect();
    // nearest to the lodestar first (ties by position, so the file is the same at every build)
    let key = |p: &Place| {
        (
            (p.dist(a.x, a.z) * 100.0) as i64,
            (p.x * 10.0) as i64,
            (p.z * 10.0) as i64,
        )
    };
    free.sort_by_key(key);
    let plaza_max = stalls_max / 6;
    let in_plaza = |p: &Place| p.dist(a.x, a.z) < PLAZA_M;
    // the busiest quarter first: the spots on a shop street by how many NPCs stand within DENSITY_M (Flaris: Juria, Dior and
    // the shopkeepers 110 m south of the lodestar), then the rest; each tier nearest to the lodestar first
    let density = |p: &Place| {
        npcs.iter()
            .filter(|(x, z)| p.dist(*x, *z) <= DENSITY_M)
            .count()
    };
    let mut order: Vec<(usize, Place)> = free
        .iter()
        .map(|p| {
            let d = if near_npc(p.x, p.z) <= STREET_M {
                density(p)
            } else {
                0
            };
            (d, *p)
        })
        .collect();
    order.sort_by_key(|(d, p)| (std::cmp::Reverse(*d), key(p)));
    let mut stalls: Vec<Place> = Vec::new();
    // the plaza's share first (the user: "i dont mind some being here"), then the quarters
    for (_, p) in order.iter().filter(|(_, p)| in_plaza(p)) {
        if stalls.len() >= plaza_max {
            break;
        }
        if stalls.iter().all(|s| s.dist(p.x, p.z) >= STALL_GAP_M) {
            stalls.push(*p);
        }
    }
    for (_, p) in &order {
        if stalls.len() >= stalls_max {
            break;
        }
        if in_plaza(p) && stalls.iter().filter(|s| in_plaza(s)).count() >= plaza_max {
            continue;
        }
        if stalls.iter().all(|s| s.dist(p.x, p.z) >= STALL_GAP_M) {
            stalls.push(*p);
        }
    }
    // the file's order is the order the shop bots take them: the quarters' first (densest first), the plaza's share every sixth,
    // so that a dozen shops already line the shop street and not the plaza only (the user's test of 2026-12-09: the bank's part
    // of Flaris "still looks bare")
    let (plaza, quarter): (Vec<Place>, Vec<Place>) = stalls.into_iter().partition(|p| in_plaza(p));
    let mut stalls: Vec<Place> = Vec::with_capacity(plaza.len() + quarter.len());
    let (mut pi, mut qi) = (plaza.into_iter(), quarter.into_iter());
    loop {
        let next = if stalls.len() % 6 == 5 {
            pi.next().or_else(|| qi.next())
        } else {
            qi.next().or_else(|| pi.next())
        };
        match next {
            Some(p) => stalls.push(p),
            None => break,
        }
    }
    // idle spots: in small groups (two or three a few metres apart: bots that stand together chat, the user's test of
    // 2026-12-09) spread over the whole town, each group's first spot the one farthest from the groups so far; near an NPC
    // (3-10 m past its clearance) first, then anywhere (the user: the bank's part of Flaris "still looks bare")
    let fits = |idle: &[Place], p: &Place| {
        idle.iter().all(|s| s.dist(p.x, p.z) >= IDLE_GAP_M)
            && stalls.iter().all(|s| s.dist(p.x, p.z) >= IDLE_STALL_GAP_M)
    };
    // on the land itself, not on a bridge, a deck or a roof (a spot 4 m up on the bridge north of Flaris, the test of
    // 2026-12-09: the farthest-first pick reaches the town's edges)
    let on_land: Vec<Place> = free
        .iter()
        .filter(|p| (ground.land_height(p.x, p.z) - p.y).abs() <= 0.5)
        .copied()
        .collect();
    let near_npc_band: Vec<Place> = on_land
        .iter()
        .filter(|p| near_npc(p.x, p.z) <= NPC_CLEAR_M + 6.0)
        .copied()
        .collect();
    let mut idle: Vec<Place> = Vec::new();
    for pool in [&near_npc_band, &on_land] {
        while idle.len() < idle_max {
            // the farthest from every spot so far (the first: nearest the lodestar)
            let seed = pool
                .iter()
                .filter(|p| fits(&idle, p))
                .max_by_key(|p| {
                    let gap = idle
                        .iter()
                        .map(|s| s.dist(p.x, p.z))
                        .fold(f32::MAX, f32::min);
                    let gap = if idle.is_empty() {
                        -p.dist(a.x, a.z)
                    } else {
                        gap
                    };
                    ((gap * 100.0) as i64, std::cmp::Reverse(key(p)))
                })
                .copied();
            let Some(seed) = seed else { break };
            idle.push(seed);
            // its group: the nearest fitting spots within GROUP_M
            for _ in 1..GROUP {
                if idle.len() >= idle_max {
                    break;
                }
                let mate = on_land
                    .iter()
                    .filter(|p| p.dist(seed.x, seed.z) <= GROUP_M && fits(&idle, p))
                    .min_by_key(|p| ((p.dist(seed.x, seed.z) * 100.0) as i64, key(p)))
                    .copied();
                match mate {
                    Some(m) => idle.push(m),
                    None => break,
                }
            }
        }
    }
    // a visit spot before each banker and shopkeeper the walk reaches: the free spot nearest to it, off the stalls
    let mut bank = Vec::new();
    let mut shops = Vec::new();
    for post in posts {
        let spot = free
            .iter()
            .filter(|p| p.dist(post.x, post.z) <= POST_M)
            .filter(|p| stalls.iter().all(|s| s.dist(p.x, p.z) >= IDLE_STALL_GAP_M))
            .min_by(|x, y| {
                x.dist(post.x, post.z)
                    .total_cmp(&y.dist(post.x, post.z))
                    .then(key(x).cmp(&key(y)))
            });
        if let Some(p) = spot {
            if post.bank {
                bank.push(*p);
            } else {
                shops.push(*p);
            }
        }
    }
    TownLayout {
        key: town.key.clone(),
        stalls,
        idle,
        bank,
        shops,
        roads: Vec::new(),
    }
}

/// The file's name, in `<home>/data`.
pub const FILE: &str = "playerbots-towns.json";

/// The file's version: 2 since the stalls line the shop streets, 3 with the bank and shop visit spots, 4 with the stalls in the
/// quarters first and the idle spots in groups over the whole town, on the land (session 50); a file of an
/// older version is set aside as
/// `.v<n>` and generated anew.
const VERSION: u32 = 4;

#[derive(serde::Serialize, serde::Deserialize)]
struct File {
    version: u32,
    /// What the file is (for the user who opens it).
    #[serde(default)]
    about: String,
    towns: Vec<TownLayout>,
}

/// The file in `home`.
pub fn path_in(home: &Path) -> PathBuf {
    home.join("data").join(FILE)
}

/// The layouts of `towns`: read from `path`; a town missing there (or no file, or an unreadable one, which is set aside as
/// `.bad`) is generated by `make`; then `fill` may add what a layout lacks (the roads, which need its spots) and says whether
/// it did; the file is written when anything changed. Returns the layouts by town and a warning, if any.
pub fn load_or_make(
    path: &Path,
    towns: &[Town],
    make: &dyn Fn(&Town) -> TownLayout,
    fill: &dyn Fn(&Town, &mut TownLayout) -> bool,
) -> (Vec<TownLayout>, Option<String>) {
    let mut warning = None;
    let mut file = match std::fs::read_to_string(path) {
        Ok(t) => match serde_json::from_str::<File>(&t) {
            Ok(f) if f.version == VERSION => Some(f),
            Ok(f) if f.version < VERSION => {
                let old = path.with_extension(format!("json.v{}", f.version));
                let _ = std::fs::rename(path, &old);
                warning = Some(format!(
                    "{}: the town spots of an older layout, set aside as {} and generated anew",
                    path.display(),
                    old.display()
                ));
                None
            }
            _ => {
                let bad = path.with_extension("json.bad");
                let _ = std::fs::rename(path, &bad);
                warning = Some(format!(
                    "{} unreadable: set aside as {}, the town spots generated anew",
                    path.display(),
                    bad.display()
                ));
                None
            }
        },
        Err(_) => None,
    }
    .unwrap_or(File {
        version: VERSION,
        about: String::new(),
        towns: Vec::new(),
    });
    let mut changed = false;
    let mut out = Vec::with_capacity(towns.len());
    for t in towns {
        let k = match file.towns.iter().position(|l| l.key == t.key) {
            Some(k) => k,
            None => {
                file.towns.push(make(t));
                changed = true;
                file.towns.len() - 1
            }
        };
        if let Some(l) = file.towns.get_mut(k) {
            // the layout's spots, as the roads see them
            let mut with = t.clone();
            with.layout = l.clone();
            if fill(&with, l) {
                changed = true;
            }
            out.push(l.clone());
        }
    }
    if changed {
        file.about = "The playerbots' town spots (notes/playerbots-town.md, step 2): stalls of the shop bots and spots of the \
                      idlers, per town. Generated once; edit freely (x, y = ground height, z), delete a town to have it \
                      generated again at the next start."
            .to_owned();
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let text = serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?;
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, text + "\n")?;
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() {
            warning = Some(format!(
                "{}: the town spots were not saved: {e}",
                path.display()
            ));
        }
    }
    (out, warning)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat town at height 100 with a 4 m high house (a roof) east of the lodestar and a walled yard north of it.
    struct Flat;

    impl Ground for Flat {
        fn height_below(&self, x: f32, y: f32, z: f32) -> f32 {
            // the house: x 20..30, z -5..5, roof at 104
            if (20.0..30.0).contains(&x) && (-5.0..5.0).contains(&z) && y > 104.0 {
                return 104.0;
            }
            // the yard's wall: a ring at 30 m north, 3 m high, 1 m thick
            let d = x.hypot(z + 40.0);
            if (9.5..10.5).contains(&d) && y > 103.0 {
                return 103.0;
            }
            100.0
        }

        fn land_height(&self, _x: f32, _z: f32) -> f32 {
            100.0
        }

        fn walkable(&self, x: f32, _z: f32) -> bool {
            // water far west
            x > -60.0
        }
    }

    fn town() -> Town {
        Town::of("saintmorning", 1, Vec3::new(0.0, 100.0, 0.0))
    }

    #[test]
    fn spots_are_open_reachable_and_spaced() {
        let npcs = [(10.0, 10.0), (-15.0, 0.0)];
        let l = generate(&town(), &Flat, &npcs, &[]);
        let (_, stalls_max, idle_max) = limits("saintmorning");
        assert_eq!((l.stalls.len(), l.idle.len()), (stalls_max, idle_max));
        for p in l.stalls.iter().chain(&l.idle) {
            assert!(p.dist(0.0, 0.0) >= LODESTAR_CLEAR_M);
            for (x, z) in npcs {
                assert!(p.dist(x, z) >= NPC_CLEAR_M, "{p:?}");
            }
            // not under the roof, not in the yard
            assert!(
                !((20.0..30.0).contains(&p.x) && (-5.0..5.0).contains(&p.z)),
                "{p:?}"
            );
            assert!(p.x.hypot(p.z + 40.0) > 10.5, "in the yard: {p:?}");
            assert_eq!(p.y, 100.0);
        }
        for (k, a) in l.stalls.iter().enumerate() {
            for b in &l.stalls[k + 1..] {
                assert!(a.dist(b.x, b.z) >= STALL_GAP_M);
            }
        }
        // stalls line the shop streets, at most a sixth of them on the plaza; idle spots start near an NPC
        for p in &l.stalls {
            assert!(
                npcs.iter().any(|(x, z)| p.dist(*x, *z) <= STREET_M),
                "{p:?} off the streets"
            );
        }
        assert!(
            l.stalls
                .iter()
                .filter(|p| p.dist(0.0, 0.0) < PLAZA_M)
                .count()
                <= stalls_max / 6
        );
        // spread: not all within a few metres of each other
        let far = l
            .stalls
            .iter()
            .map(|p| p.dist(0.0, 0.0))
            .fold(0.0f32, f32::max);
        assert!(far > 25.0, "{far}");
        let first = l.idle[0];
        assert!(
            npcs.iter()
                .any(|(x, z)| first.dist(*x, *z) <= NPC_CLEAR_M + 6.0)
        );
        // a banker gets its visit spot within reach
        let posts = [Post {
            x: 10.0,
            z: 10.0,
            bank: true,
        }];
        let with = generate(&town(), &Flat, &npcs, &posts);
        assert_eq!(with.bank.len(), 1);
        assert!(
            with.bank[0].dist(10.0, 10.0) <= POST_M && with.bank[0].dist(10.0, 10.0) >= NPC_CLEAR_M
        );
        // the same at every build
        assert_eq!(l, generate(&town(), &Flat, &npcs, &[]));
    }

    #[test]
    fn the_file_is_read_back_and_kept() {
        let dir = std::env::temp_dir().join(format!("flyff-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("data").join(FILE);
        let made = std::cell::Cell::new(0);
        let make = |t: &Town| {
            made.set(made.get() + 1);
            generate(t, &Flat, &[], &[])
        };
        let fill = |_: &Town, _: &mut TownLayout| false;
        let (a, w) = load_or_make(&path, &[town()], &make, &fill);
        assert_eq!((made.get(), w), (1, None));
        // the user moves a stall: the next start keeps it
        let text = std::fs::read_to_string(&path).unwrap();
        let mut f: File = serde_json::from_str(&text).unwrap();
        f.towns[0].stalls[0].x = 1234.0;
        std::fs::write(&path, serde_json::to_string(&f).unwrap()).unwrap();
        let (b, _) = load_or_make(&path, &[town()], &make, &fill);
        assert_eq!(made.get(), 1);
        assert_eq!(b[0].stalls[0].x, 1234.0);
        assert_eq!(a[0].idle, b[0].idle);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
