//! `map`: a top-down PNG of an area. Heights are shaded (colour by height, light from the north-west), and the
//! world's things are drawn over them. Top of the image = north (+z), right = east (+x).

use super::query::{continent_contains, mover_level, region_kind, top_height, top_object};
use super::{ProfileData, obb_footprint};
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
    /// Points to mark (magenta crosses, lettered from A).
    pub marks: Vec<[f32; 2]>,
    /// Draw the collision boxes of static objects.
    pub boxes: bool,
    /// Objects whose model contains this are drawn in white, thick (case-insensitive).
    pub highlight: Option<String>,
}

/// The letter of mark `k` (0 = A ... 25 = Z, then AA, AB...).
pub fn mark_label(k: usize) -> String {
    let l = |i: usize| char::from(b'A' + (i % 26) as u8);
    if k < 26 {
        l(k).to_string()
    } else {
        format!("{}{}", l(k / 26 - 1), l(k))
    }
}

/// A 3 x 5 font: rows of 3 bits (4 = left column).
fn glyph(ch: char) -> Option<[u8; 5]> {
    Some(match ch.to_ascii_uppercase() {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 1, 1],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        'A' => [2, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [3, 4, 4, 4, 3],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [3, 4, 5, 5, 3],
        'H' => [5, 5, 7, 5, 5],
        'I' => [7, 2, 2, 2, 7],
        'J' => [1, 1, 1, 5, 2],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'N' => [6, 5, 5, 5, 5],
        'O' => [2, 5, 5, 5, 2],
        'P' => [6, 5, 6, 4, 4],
        'Q' => [2, 5, 5, 6, 3],
        'R' => [6, 5, 6, 5, 5],
        'S' => [3, 4, 2, 1, 6],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'X' => [5, 5, 2, 5, 5],
        'Y' => [5, 5, 2, 2, 2],
        'Z' => [7, 1, 2, 4, 7],
        '-' => [0, 0, 7, 0, 0],
        '.' => [0, 0, 0, 0, 2],
        _ => return None,
    })
}

/// Pixel width of `s` in the label font (scale 2: 8 px per character).
fn text_w(s: &str) -> i32 {
    s.chars().count() as i32 * 8 - 2
}

const TEXT_H: i32 = 10;

struct Canvas {
    w: u32,
    h: u32,
    px: Vec<[u8; 3]>,
    /// Rectangles `(x0, y0, x1, y1)` taken by labels, to keep labels from covering each other.
    taken: Vec<(i32, i32, i32, i32)>,
    /// Text placed so far, drawn last (`flush_text`) so no line crosses it.
    texts: Vec<(i32, i32, String, [u8; 3])>,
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

    /// Text in the 3 x 5 font, scaled by 2, with a dark outline; top-left at `(x, y)`. Drawn by `flush_text`.
    fn text(&mut self, x: i32, y: i32, s: &str, c: [u8; 3]) {
        self.texts.push((x, y, s.to_owned(), c));
    }

    /// Draws the placed text over everything.
    fn flush_text(&mut self) {
        for (x, y, s, c) in std::mem::take(&mut self.texts) {
            self.draw_text(x, y, &s, c);
        }
    }

    fn draw_text(&mut self, x: i32, y: i32, s: &str, c: [u8; 3]) {
        let glyphs: Vec<(i32, [u8; 5])> = s
            .chars()
            .enumerate()
            .filter_map(|(k, ch)| glyph(ch).map(|g| (k as i32, g)))
            .collect();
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

    /// A label near `(x, y)`: tries a few spots around it, clamped into the image, and skips the ones another
    /// label already covers. `false` when every spot was taken (the label is left out).
    fn label(&mut self, x: i32, y: i32, s: &str, c: [u8; 3]) -> bool {
        let (w, h) = (text_w(s), TEXT_H);
        let max_x = self.w as i32 - w - 2;
        let max_y = self.h as i32 - h - 2;
        for (dx, dy) in [
            (5, -12),
            (5, 4),
            (-w - 5, -12),
            (-w - 5, 4),
            (-w / 2, -h - 8),
            (-w / 2, 8),
        ] {
            let lx = (x + dx).clamp(2, max_x.max(2));
            let ly = (y + dy).clamp(2, max_y.max(2));
            let r = (lx - 1, ly - 1, lx + w + 1, ly + h + 1);
            if self
                .taken
                .iter()
                .any(|t| r.0 < t.2 && r.2 > t.0 && r.1 < t.3 && r.3 > t.1)
            {
                continue;
            }
            self.taken.push(r);
            self.text(lx, ly, s, c);
            return true;
        }
        false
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

/// A coordinate for a grid label: whole metres, or one decimal under 10 m steps.
fn coord_text(v: f32, step: f32) -> String {
    if step >= 10.0 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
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
    let (x1, z1) = (x0 + req.size_m, z0 + req.size_m);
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
            hts[j * n + i] = if use_top {
                top_height(c, x, z)
            } else {
                c.land_height(x, z)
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
        taken: Vec::new(),
        texts: Vec::new(),
    };
    let light = Vec3::new(-1.0, 1.4, 1.0).normalize();
    let (mut water_px, mut cloud_px) = (0usize, 0usize);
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
            // water wins over the blocked hatch: the sea is NOMOVE under its surface anyway
            let water = c.water_at(Vec3::new(x, h, z)).filter(|&(wh, wt)| {
                wt & 3 != 0 && (wt == 1 || f32::from(wh) > c.land_height(x, z) - 0.01)
            });
            match water {
                Some((_, 1)) => {
                    // the cloud sea around the continents: pale sky blue
                    cloud_px += 1;
                    col = [
                        col[0] * 0.25 + 200.0 * 0.75,
                        col[1] * 0.25 + 222.0 * 0.75,
                        col[2] * 0.25 + 245.0 * 0.75,
                    ];
                }
                Some(_) => {
                    water_px += 1;
                    col = [
                        col[0] * 0.4 + 40.0 * 0.6,
                        col[1] * 0.4 + 110.0 * 0.6,
                        col[2] * 0.4 + 220.0 * 0.6,
                    ];
                }
                None => {
                    if c.height_attr(x, z) != 0 {
                        // blocked terrain: red tint, hatched
                        let a = if (i + j) % 4 < 2 { 0.55 } else { 0.3 };
                        col = [
                            col[0] * (1.0 - a) + 200.0 * a,
                            col[1] * (1.0 - a) + 30.0 * a,
                            col[2] * (1.0 - a) + 30.0 * a,
                        ];
                    }
                }
            }
            cv.px[j * n + i] = [col[0] as u8, col[1] as u8, col[2] as u8];
        }
    }
    // grid, with its coordinates at the top (x) and the left (z) edge
    let gs = grid_step(req.size_m);
    let mut grid_x = Vec::new();
    let mut g = (x0 / gs).ceil() * gs;
    while g <= x1 {
        let (pxg, _) = to_px(g, z0);
        for j in 0..px as i32 {
            cv.blend(pxg, j, [255, 255, 255], 0.18);
        }
        grid_x.push((g, pxg));
        g += gs;
    }
    let mut grid_z = Vec::new();
    let mut g = (z0 / gs).ceil() * gs;
    while g <= z1 {
        let (_, pyg) = to_px(x0, g);
        for i in 0..px as i32 {
            cv.blend(i, pyg, [255, 255, 255], 0.18);
        }
        grid_z.push((g, pyg));
        g += gs;
    }
    let grid_text = [235, 235, 235];
    for &(g, p) in &grid_x {
        let s = coord_text(g, gs);
        let lx = p + 3;
        if lx + text_w(&s) < px as i32 - 2 && lx > 24 {
            cv.taken.push((lx - 1, 1, lx + text_w(&s) + 1, 3 + TEXT_H));
            cv.text(lx, 2, &s, grid_text);
        }
    }
    for &(g, p) in &grid_z {
        let s = coord_text(g, gs);
        let ly = p + 3;
        if ly + TEXT_H < px as i32 - 20 && ly > 16 {
            cv.taken.push((1, ly - 1, 3 + text_w(&s), ly + TEXT_H + 1));
            cv.text(2, ly, &s, grid_text);
        }
    }
    // scale bar, bottom right: one grid step
    let bar_px = (gs / mpp).round() as i32;
    let by = px as i32 - 8;
    let bx1 = px as i32 - 8;
    let bx0 = bx1 - bar_px;
    for d in 0..3 {
        cv.line((bx0, by + d - 1), (bx1, by + d - 1), [255, 255, 255]);
    }
    cv.line((bx0, by - 5), (bx0, by + 2), [255, 255, 255]);
    cv.line((bx1, by - 5), (bx1, by + 2), [255, 255, 255]);
    let bar_s = format!("{}M", coord_text(gs, gs));
    let bl = (bx1 - text_w(&bar_s), by - 6 - TEXT_H);
    cv.taken.push((bl.0 - 1, bl.1 - 1, bx1 + 1, by + 3));
    cv.text(bl.0, bl.1, &bar_s, [255, 255, 255]);

    let rect_in_view = |r: [i32; 4], m: f32| {
        let (a, b, cc, d) = (
            r[0].min(r[2]) as f32,
            r[1].min(r[3]) as f32,
            r[0].max(r[2]) as f32,
            r[1].max(r[3]) as f32,
        );
        cc >= x0 - m && a <= x1 + m && d >= z0 - m && b <= z1 + m
    };
    let inb = |x: f32, z: f32, m: f32| x >= x0 - m && x <= x1 + m && z >= z0 - m && z <= z1 + m;
    let mut legend_npcs = Vec::new();
    let mut legend_spawns = Vec::new();
    let mut legend_regions = Vec::new();
    let mut hidden_labels = 0usize;
    let mut objects_drawn = 0usize;
    let mut highlighted = Vec::new();
    let hl = req.highlight.as_deref().map(str::to_ascii_lowercase);
    // static objects: colliding ones as their box footprint, the rest as a grey dot
    for o in &f.objects {
        if !inb(o.pos[0], o.pos[2], 60.0) {
            continue;
        }
        let is_hl = hl.as_deref().is_some_and(|h| {
            pd.object_name(o.rec.obj_type, o.rec.base.index)
                .to_ascii_lowercase()
                .contains(h)
        });
        if !is_hl && (!req.boxes || mpp > 3.0) {
            continue;
        }
        if let Some(obb) = f.colliding.get(&(o.land.0, o.land.1, o.ordinal)) {
            let fp = obb_footprint(obb);
            let pts: Vec<(i32, i32)> = fp.iter().map(|p| to_px(p[0], p[1])).collect();
            let colr = if is_hl { [255, 255, 255] } else { [20, 20, 20] };
            for k in 0..4 {
                cv.line(pts[k], pts[(k + 1) % 4], colr);
                if is_hl {
                    let (a, b) = (pts[k], pts[(k + 1) % 4]);
                    cv.line((a.0 + 1, a.1), (b.0 + 1, b.1), colr);
                    cv.line((a.0, a.1 + 1), (b.0, b.1 + 1), colr);
                }
            }
            objects_drawn += 1;
        } else if is_hl || mpp < 2.0 {
            let (a, b) = to_px(o.pos[0], o.pos[2]);
            if is_hl {
                cv.disc(a, b, 2, [255, 255, 255], [0, 0, 0]);
            } else {
                cv.set(a, b, [90, 90, 90]);
            }
        }
        if is_hl && inb(o.pos[0], o.pos[2], 0.0) {
            highlighted.push(json!({
                "model": pd.object_name(o.rec.obj_type, o.rec.base.index),
                "pos": [o.pos[0].round(), o.pos[1].round(), o.pos[2].round()],
                "colliding": f.colliding.contains_key(&(o.land.0, o.land.1, o.ordinal)),
            }));
        }
    }
    let folder = pd.game.worlds.folders.get(&key);
    // continents
    if let Some(folder) = folder {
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
    }
    // NPCs (yellow) and ctrls (cyan): the discs first, so labels can avoid each other afterwards
    let mut npc_pts = Vec::new();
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
        npc_pts.push((i, a, b, is_mover, colr, p));
    }
    // marks: crosses and letters, drawn and labelled first so nothing covers them
    let mut marks = Vec::new();
    for (k, m) in req.marks.iter().enumerate() {
        let (a, b) = to_px(m[0], m[1]);
        for d in -7..=7 {
            cv.set(a + d, b + d, [255, 0, 255]);
            cv.set(a + d, b - d, [255, 0, 255]);
            cv.set(a + d + 1, b + d, [255, 0, 255]);
            cv.set(a + d + 1, b - d, [255, 0, 255]);
        }
        let label = mark_label(k);
        cv.label(a + 4, b + 6, &label, [255, 80, 255]);
        let top = top_height(c, m[0], m[1]);
        marks.push(json!({
            "label": label, "x": m[0], "z": m[1],
            "terrain": super::query::r2(c.land_height(m[0], m[1])),
            "top_surface": super::query::r2(top),
            "top_object": top_object(pd, &f, m[0], m[1]),
        }));
    }
    if let Some(folder) = folder {
        // monster respawns: red rectangles, numbered (labels clamped into the view)
        let spawns: Vec<_> = folder
            .respawns
            .iter()
            .filter(|r| rect_in_view(r.rect, 0.0))
            .collect();
        let number_spawns = spawns.len() <= 80;
        for r in &spawns {
            let [a, b, cc, d] = r.rect;
            let (a, b, cc, d) = (a as f32, b as f32, cc as f32, d as f32);
            let p = [to_px(a, b), to_px(cc, b), to_px(cc, d), to_px(a, d)];
            for k in 0..4 {
                cv.line(p[k], p[(k + 1) % 4], [230, 40, 40]);
            }
            if !number_spawns {
                continue;
            }
            let num = legend_spawns.len() + 1;
            let (lx, ly) = to_px(a.min(cc), b.max(d));
            let shown = cv.label(
                lx.max(0) - 2,
                ly.max(0) + 14,
                &num.to_string(),
                [255, 120, 120],
            );
            hidden_labels += usize::from(!shown);
            let mut e = json!({
                "n": num,
                "what": pd.object_name(r.obj_type, r.index),
                "rect": r.rect,
                "max_count": r.max_count,
            });
            if r.obj_type == OT_MOVER
                && let Some(l) = mover_level(pd, r.index)
            {
                e["level"] = json!(l);
            }
            if !shown {
                e["label"] = json!("hidden (crowded)");
            }
            legend_spawns.push(e);
        }
        // regions (places, triggers, revival): violet outlines, lettered R1, R2...
        let regions: Vec<_> = folder
            .regions
            .iter()
            .filter(|r| rect_in_view(r.rect, 0.0))
            .collect();
        let number_regions = regions.len() <= 40;
        for r in &regions {
            let [a, b, cc, d] = r.rect;
            let (a, b, cc, d) = (a as f32, b as f32, cc as f32, d as f32);
            let p = [to_px(a, b), to_px(cc, b), to_px(cc, d), to_px(a, d)];
            for k in 0..4 {
                cv.line(p[k], p[(k + 1) % 4], [170, 90, 230]);
            }
            if !number_regions {
                continue;
            }
            let num = legend_regions.len() + 1;
            let s = format!("R{num}");
            let (lx, ly) = to_px(a.max(cc), b.min(d));
            let shown = cv.label(
                lx.min(px as i32) - text_w(&s) - 4,
                ly.min(px as i32) - 26,
                &s,
                [205, 160, 255],
            );
            hidden_labels += usize::from(!shown);
            let mut e = json!({"n": s, "kind": region_kind(r.index), "rect": r.rect});
            if !r.key.is_empty() {
                e["key"] = json!(r.key);
            }
            if let Some(t) = r.title.as_deref().map(str::trim)
                && !t.is_empty()
            {
                e["title"] = json!(t);
            }
            if r.tele_world != 0 {
                e["teleport_world"] = json!(r.tele_world);
            }
            if !shown {
                e["label"] = json!("hidden (crowded)");
            }
            legend_regions.push(e);
        }
    }
    // NPC labels last: they give way to everything else
    let number_npcs = npc_pts.len() <= 80;
    if number_npcs {
        for &(i, a, b, is_mover, colr, p) in &npc_pts {
            let num = legend_npcs.len() + 1;
            let shown = cv.label(a, b, &num.to_string(), colr);
            hidden_labels += usize::from(!shown);
            let r = &f.dyo.records[i];
            let name = if let Some(m) = r.mover() {
                let key = String::from_utf8_lossy(m.character_key.as_bytes()).into_owned();
                pd.game.npc(&key).map(|n| n.name.clone()).unwrap_or(key)
            } else {
                pd.object_name(r.obj_type, r.base.index)
            };
            let mut e = json!({"n": num, "name": name, "pos": [p[0].round(), p[1].round(), p[2].round()], "dyo_record": i, "kind": if is_mover {"npc"} else {"ctrl"}});
            if !shown {
                e["label"] = json!("hidden (crowded)");
            }
            legend_npcs.push(e);
        }
    }
    cv.flush_text();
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
    let cont_here: Vec<String> = folder
        .map(|fo| {
            fo.continents
                .iter()
                .filter(|ct| continent_contains(ct, req.center[0], req.center[1]))
                .map(|ct| ct.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let total = n * n;
    let mut legend = json!({
        "profile": pd.paths.name,
        "world": f.name,
        "bounds": {"x": [x0, x1], "z": [z0, z1]},
        "pixels": px,
        "metres_per_pixel": mpp,
        "orientation": "top = north (+z), right = east (+x)",
        "heights": {"shaded": if use_top {"top surface (objects included)"} else {"terrain only"}, "min": lo, "max": hi, "colour": "green low, brown mid, light grey high"},
        "grid_m": gs,
        "key": {
            "grid": "white lines every grid_m; x at the top edge, z at the left edge; scale bar bottom right",
            "black outlines": "collision boxes of static objects",
            "white thick outlines": "highlighted models",
            "grey dots": "static objects without collision (when zoomed in)",
            "red hatch": "blocked terrain attribute (NOWALK / NOFLY / NOMOVE / DIE) on land",
            "blue": "water",
            "pale sky blue": "the cloud sea (water texture 1, falling off the world)",
            "orange line": "continent border",
            "violet rectangles, R numbers": "regions (see regions)",
            "red rectangles, red numbers": "monster respawns (see respawns)",
            "yellow discs": "NPCs; cyan discs: ctrls (doors, chests); numbers see npcs",
            "magenta crosses, letters": "your marks (see marks)",
        },
        "share": {
            "water": (water_px as f64 / total as f64 * 100.0).round() / 100.0,
            "cloud_sea": (cloud_px as f64 / total as f64 * 100.0).round() / 100.0,
        },
        "continent_at_centre": cont_here,
        "static_boxes_drawn": objects_drawn,
        "npcs": if number_npcs { json!(legend_npcs) } else { json!(format!("{} in view, too many to number: zoom in", npc_pts.len())) },
        "respawns": legend_spawns,
        "regions": legend_regions,
        "marks": marks,
    });
    if hidden_labels > 0 {
        legend["labels_hidden"] = json!(format!(
            "{hidden_labels} labels left out where they would cover others (marked \"hidden (crowded)\"): zoom in"
        ));
    }
    if req.highlight.is_some() {
        legend["highlighted"] = json!(highlighted);
    }
    Ok((buf, legend))
}
