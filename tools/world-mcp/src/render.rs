//! `map`: a top-down PNG of an area. Heights are shaded (colour by height, light from the north-west), and the
//! world's things are drawn over them. Top of the image = north (+z), right = east (+x).

use crate::query::continent_contains;
use crate::{ProfileData, obb_footprint};
use anyhow::{Result, bail};
use flyff_common::defs::define::OT_MOVER;
use flyff_common::math::Vec3;
use serde_json::{Value, json};

/// What to draw.
#[derive(Clone, Debug)]
pub struct MapRequest {
    /// World (id, define or folder).
    pub world: String,
    /// Centre x, z.
    pub center: [f32; 2],
    /// Side of the square area in metres.
    pub size_m: f32,
    /// Side of the image in pixels.
    pub px: u32,
    /// `top`: shade the top surface (objects included), `terrain`: the terrain only.
    pub heights_top: bool,
    /// Points to mark (magenta crosses, numbered from 1).
    pub marks: Vec<[f32; 2]>,
}

struct Canvas {
    w: u32,
    h: u32,
    px: Vec<[u8; 3]>,
}

impl Canvas {
    fn set(&mut self, x: i32, y: i32, c: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as u32) < self.w && (y as u32) < self.h {
            let i = y as usize * self.w as usize + x as usize;
            if let Some(p) = self.px.get_mut(i) {
                *p = c;
            }
        }
    }

    fn blend(&mut self, x: i32, y: i32, c: [u8; 3], a: f32) {
        if x >= 0 && y >= 0 && (x as u32) < self.w && (y as u32) < self.h {
            let i = y as usize * self.w as usize + x as usize;
            if let Some(p) = self.px.get_mut(i) {
                for k in 0..3 {
                    p[k] = (f32::from(p[k]) * (1.0 - a) + f32::from(c[k]) * a) as u8;
                }
            }
        }
    }

    fn line(&mut self, a: (i32, i32), b: (i32, i32), c: [u8; 3]) {
        let (mut x0, mut y0) = a;
        let (x1, y1) = b;
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        for _ in 0..20_000 {
            self.set(x0, y0, c);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    fn disc(&mut self, cx: i32, cy: i32, r: i32, c: [u8; 3], edge: [u8; 3]) {
        for y in -r - 1..=r + 1 {
            for x in -r - 1..=r + 1 {
                let d = x * x + y * y;
                if d <= r * r {
                    self.set(cx + x, cy + y, c);
                } else if d <= (r + 1) * (r + 1) {
                    self.set(cx + x, cy + y, edge);
                }
            }
        }
    }

    /// Digits in a 3 x 5 font, scaled by 2, with a dark outline.
    fn number(&mut self, x: i32, y: i32, n: usize, c: [u8; 3]) {
        const F: [[u8; 5]; 10] = [
            [7, 5, 5, 5, 7],
            [2, 6, 2, 2, 7],
            [7, 1, 7, 4, 7],
            [7, 1, 7, 1, 7],
            [5, 5, 7, 1, 1],
            [7, 4, 7, 1, 7],
            [7, 4, 7, 5, 7],
            [7, 1, 1, 1, 1],
            [7, 5, 7, 5, 7],
            [7, 5, 7, 1, 7],
        ];
        let s = n.to_string();
        let mut glyphs = Vec::new();
        for (k, ch) in s.chars().enumerate() {
            let Some(d) = ch.to_digit(10) else { continue };
            glyphs.push((k as i32, F[d as usize]));
        }
        for pass in 0..2 {
            for &(k, g) in &glyphs {
                for (row, bits) in g.iter().enumerate() {
                    for col in 0..3 {
                        if bits & (4 >> col) == 0 {
                            continue;
                        }
                        let bx = x + k * 8 + col * 2;
                        let by = y + row as i32 * 2;
                        for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            if pass == 0 {
                                for (ex, ey) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                                    self.set(bx + ox + ex, by + oy + ey, [0, 0, 0]);
                                }
                            } else {
                                self.set(bx + ox, by + oy, c);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Height ramp: low green, mid brown, high light grey.
fn ramp(t: f32) -> [f32; 3] {
    let stops: [(f32, [f32; 3]); 5] = [
        (0.0, [46.0, 92.0, 52.0]),
        (0.3, [96.0, 140.0, 70.0]),
        (0.6, [170.0, 150.0, 100.0]),
        (0.85, [150.0, 120.0, 95.0]),
        (1.0, [235.0, 235.0, 235.0]),
    ];
    let t = t.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        let (a, ca) = w[0];
        let (b, cb) = w[1];
        if t <= b {
            let u = if b > a { (t - a) / (b - a) } else { 0.0 };
            return [
                ca[0] + (cb[0] - ca[0]) * u,
                ca[1] + (cb[1] - ca[1]) * u,
                ca[2] + (cb[2] - ca[2]) * u,
            ];
        }
    }
    stops[4].1
}

/// A grid step of about an eighth of the side: 1, 2, 5 times a power of ten.
fn grid_step(size: f32) -> f32 {
    let raw = size / 8.0;
    let p = 10f32.powf(raw.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if p * m >= raw {
            return p * m;
        }
    }
    p * 10.0
}

/// Renders the map; returns the PNG bytes and a legend with the numbered things.
pub fn map(pd: &ProfileData, req: &MapRequest) -> Result<(Vec<u8>, Value)> {
    if !(1.0..=8000.0).contains(&req.size_m) {
        bail!("size_m must be 1 to 8000");
    }
    let px = req.px.clamp(64, 1024);
    let (key, _) = pd.folder_key(&req.world)?;
    let f = pd.folder(&req.world)?;
    let c = &f.collision;
    let half = req.size_m / 2.0;
    let (x0, z0) = (req.center[0] - half, req.center[1] - half);
    let mpp = req.size_m / px as f32;
    // pixel -> world: column i is x0 + (i + .5) mpp; row j is z_top - (j + .5) mpp
    let wx = |i: f32| x0 + (i + 0.5) * mpp;
    let wz = |j: f32| z0 + req.size_m - (j + 0.5) * mpp;
    let to_px = |x: f32, z: f32| -> (i32, i32) {
        (
            ((x - x0) / mpp - 0.5).round() as i32,
            ((z0 + req.size_m - z) / mpp - 0.5).round() as i32,
        )
    };
    let n = px as usize;
    let mut hts = vec![0.0f32; n * n];
    let use_top = req.heights_top && req.size_m <= 1500.0;
    for j in 0..n {
        for i in 0..n {
            let (x, z) = (wx(i as f32), wz(j as f32));
            let lh = c.land_height(x, z);
            hts[j * n + i] = if use_top {
                c.full_height(Vec3::new(x, lh + 300.0, z))
            } else {
                lh
            };
        }
    }
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for &h in &hts {
        lo = lo.min(h);
        hi = hi.max(h);
    }
    let span = (hi - lo).max(1.0);
    let mut cv = Canvas {
        w: px,
        h: px,
        px: vec![[0, 0, 0]; n * n],
    };
    let light = Vec3::new(-1.0, 1.4, 1.0).normalize();
    for j in 0..n {
        for i in 0..n {
            let h = hts[j * n + i];
            let hl = hts[j * n + i.saturating_sub(1)];
            let hr = hts[j * n + (i + 1).min(n - 1)];
            let hu = hts[j.saturating_sub(1) * n + i];
            let hd = hts[(j + 1).min(n - 1) * n + i];
            // normal in world axes: x right, z up the image
            let nx = -(hr - hl) / (2.0 * mpp);
            let nz = -(hu - hd) / (2.0 * mpp);
            let nrm = Vec3::new(nx, 1.0, nz).normalize();
            let shade = 0.55 + 0.6 * nrm.dot(light).max(0.0);
            let base = ramp((h - lo) / span);
            let (x, z) = (wx(i as f32), wz(j as f32));
            let mut col = [
                (base[0] * shade).min(255.0),
                (base[1] * shade).min(255.0),
                (base[2] * shade).min(255.0),
            ];
            let attr = c.height_attr(x, z);
            if attr != 0 {
                // blocked terrain: red tint, hatched
                let a = if (i + j) % 4 < 2 { 0.55 } else { 0.3 };
                col = [
                    col[0] * (1.0 - a) + 200.0 * a,
                    col[1] * (1.0 - a) + 30.0 * a,
                    col[2] * (1.0 - a) + 30.0 * a,
                ];
            }
            if let Some((wh, wt)) = c.water_at(Vec3::new(x, h, z))
                && wt & 3 != 0
                && wt != 1
                && f32::from(wh) > c.land_height(x, z)
            {
                col = [
                    col[0] * 0.4 + 40.0 * 0.6,
                    col[1] * 0.4 + 110.0 * 0.6,
                    col[2] * 0.4 + 220.0 * 0.6,
                ];
            }
            cv.px[j * n + i] = [col[0] as u8, col[1] as u8, col[2] as u8];
        }
    }
    // grid
    let gs = grid_step(req.size_m);
    let mut g = (x0 / gs).ceil() * gs;
    while g <= x0 + req.size_m {
        let (pxg, _) = to_px(g, z0);
        for j in 0..px as i32 {
            cv.blend(pxg, j, [255, 255, 255], 0.18);
        }
        g += gs;
    }
    let mut g = (z0 / gs).ceil() * gs;
    while g <= z0 + req.size_m {
        let (_, pyg) = to_px(x0, g);
        for i in 0..px as i32 {
            cv.blend(i, pyg, [255, 255, 255], 0.18);
        }
        g += gs;
    }
    let inb = |x: f32, z: f32, m: f32| {
        x >= x0 - m && x <= x0 + req.size_m + m && z >= z0 - m && z <= z0 + req.size_m + m
    };
    let mut legend_npcs = Vec::new();
    let mut legend_spawns = Vec::new();
    let mut objects_drawn = 0usize;
    // numbers only when they stay readable
    let spawn_total = pd.game.worlds.folders.get(&key).map_or(0, |fo| {
        fo.respawns
            .iter()
            .filter(|r| {
                let [a, b, cc, d] = r.rect;
                inb((a + cc) as f32 / 2.0, (b + d) as f32 / 2.0, 0.0)
            })
            .count()
    });
    let npc_total = f
        .dyo
        .records
        .iter()
        .filter(|r| {
            let p = r.base.absolute_position(None);
            inb(p[0], p[2], 0.0)
        })
        .count();
    const MAX_NUMBERED: usize = 60;
    let number_spawns = spawn_total <= MAX_NUMBERED;
    let number_npcs = npc_total <= MAX_NUMBERED;
    // static objects: colliding ones as their box footprint, the rest as a grey dot
    for o in &f.objects {
        if !inb(o.pos[0], o.pos[2], 60.0) {
            continue;
        }
        if mpp > 3.0 {
            continue;
        }
        if let Some(obb) = f.colliding.get(&(o.land.0, o.land.1, o.ordinal)) {
            let fp = obb_footprint(obb);
            let pts: Vec<(i32, i32)> = fp.iter().map(|p| to_px(p[0], p[1])).collect();
            for k in 0..4 {
                cv.line(pts[k], pts[(k + 1) % 4], [20, 20, 20]);
            }
            objects_drawn += 1;
        } else if mpp < 2.0 {
            let (a, b) = to_px(o.pos[0], o.pos[2]);
            cv.set(a, b, [90, 90, 90]);
        }
    }
    // continents
    if let Some(folder) = pd.game.worlds.folders.get(&key) {
        for ct in &folder.continents {
            let v = ct.closed_vertices();
            for w in v.windows(2) {
                cv.line(
                    to_px(w[0][0], w[0][2]),
                    to_px(w[1][0], w[1][2]),
                    [255, 150, 0],
                );
            }
        }
        // regions (places and triggers): violet outlines
        for r in &folder.regions {
            let [a, b, cc, d] = r.rect;
            let (a, b, cc, d) = (a as f32, b as f32, cc as f32, d as f32);
            if !(inb(a, b, 0.0) || inb(cc, d, 0.0) || (a <= x0 && cc >= x0 + req.size_m)) {
                continue;
            }
            let p = [to_px(a, b), to_px(cc, b), to_px(cc, d), to_px(a, d)];
            for k in 0..4 {
                cv.line(p[k], p[(k + 1) % 4], [170, 90, 230]);
            }
        }
        // monster respawns: red rectangles, numbered
        for r in &folder.respawns {
            let [a, b, cc, d] = r.rect;
            let (a, b, cc, d) = (a as f32, b as f32, cc as f32, d as f32);
            let (cx, cz) = ((a + cc) / 2.0, (b + d) / 2.0);
            if !inb(cx, cz, 0.0) {
                continue;
            }
            let p = [to_px(a, b), to_px(cc, b), to_px(cc, d), to_px(a, d)];
            for k in 0..4 {
                cv.line(p[k], p[(k + 1) % 4], [230, 40, 40]);
            }
            let num = legend_spawns.len() + 1;
            let (lx, ly) = to_px(a, d);
            if !number_spawns {
                continue;
            }
            cv.number(lx + 3, ly + 3, num, [255, 120, 120]);
            let mut e = json!({
                "n": num,
                "what": pd.object_name(r.obj_type, r.index),
                "rect": r.rect,
                "max_count": r.max_count,
            });
            if r.obj_type == OT_MOVER
                && let Some(m) = pd.game.movers.get(r.index)
            {
                e["level"] = json!(m.level);
            }
            legend_spawns.push(e);
        }
    }
    // NPCs (yellow) and ctrls (cyan), numbered
    for (i, r) in f.dyo.records.iter().enumerate() {
        let p = r.base.absolute_position(None);
        if !inb(p[0], p[2], 0.0) {
            continue;
        }
        let (a, b) = to_px(p[0], p[2]);
        let is_mover = r.mover().is_some();
        let colr = if is_mover {
            [255, 220, 0]
        } else {
            [0, 220, 230]
        };
        cv.disc(a, b, if mpp > 3.0 { 1 } else { 3 }, colr, [0, 0, 0]);
        if !number_npcs {
            continue;
        }
        let num = legend_npcs.len() + 1;
        cv.number(a + 5, b - 5, num, colr);
        let name = if let Some(m) = r.mover() {
            let key = String::from_utf8_lossy(m.character_key.as_bytes()).into_owned();
            pd.game.npc(&key).map(|n| n.name.clone()).unwrap_or(key)
        } else {
            pd.object_name(r.obj_type, r.base.index)
        };
        legend_npcs.push(json!({"n": num, "name": name, "pos": [p[0].round(), p[1].round(), p[2].round()], "dyo_record": i, "kind": if is_mover {"npc"} else {"ctrl"}}));
    }
    // marks
    let mut marks = Vec::new();
    for (k, m) in req.marks.iter().enumerate() {
        let (a, b) = to_px(m[0], m[1]);
        for d in -7..=7 {
            cv.set(a + d, b + d, [255, 0, 255]);
            cv.set(a + d, b - d, [255, 0, 255]);
            cv.set(a + d + 1, b + d, [255, 0, 255]);
            cv.set(a + d + 1, b - d, [255, 0, 255]);
        }
        cv.number(a + 9, b + 4, k + 1, [255, 80, 255]);
        marks.push(json!({"n": k + 1, "x": m[0], "z": m[1], "terrain": c.land_height(m[0], m[1])}));
    }
    // encode
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, px, px);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header()?;
        let flat: Vec<u8> = cv.px.iter().flat_map(|p| p.iter().copied()).collect();
        w.write_image_data(&flat)?;
    }
    let cont_here: Vec<String> = pd
        .game
        .worlds
        .folders
        .get(&key)
        .map(|fo| {
            fo.continents
                .iter()
                .filter(|ct| continent_contains(ct, req.center[0], req.center[1]))
                .map(|ct| ct.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let legend = json!({
        "profile": pd.paths.name,
        "world": f.name,
        "bounds": {"x": [x0, x0 + req.size_m], "z": [z0, z0 + req.size_m]},
        "pixels": px,
        "metres_per_pixel": mpp,
        "orientation": "top = north (+z), right = east (+x)",
        "heights": {"shaded": if use_top {"top surface (objects included)"} else {"terrain only"}, "min": lo, "max": hi, "colour": "green low, brown mid, light grey high"},
        "grid_m": gs,
        "key": {
            "black outlines": "collision boxes of static objects",
            "grey dots": "static objects without collision (when zoomed in)",
            "red hatch": "blocked terrain attribute (NOWALK / NOFLY / NOMOVE / DIE)",
            "blue": "water",
            "orange line": "continent border",
            "violet rectangles": "regions (places, triggers, revival)",
            "red rectangles, red numbers": "monster respawns (see respawns)",
            "yellow discs": "NPCs; cyan discs: ctrls (doors, chests); numbers see npcs",
            "magenta crosses": "your marks",
        },
        "continent_at_centre": cont_here,
        "static_boxes_drawn": objects_drawn,
        "numbered": {
            "respawns": if number_spawns { json!(spawn_total) } else { json!(format!("{spawn_total} in view, too many to number: zoom in")) },
            "npcs": if number_npcs { json!(npc_total) } else { json!(format!("{npc_total} in view, too many to number: zoom in")) },
        },
        "npcs": legend_npcs,
        "respawns": legend_spawns,
        "marks": marks,
    });
    Ok((buf, legend))
}
