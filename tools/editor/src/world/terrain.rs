//! The terrain height brush (step 5 of `notes/editor-tools.md`; ATools' `CEditTerrainHeightCommand`, read for its
//! logic in `notes/world-tools-atools.md`, "Editing logic"): a round brush on the world's height vertices.
//!
//! - A height vertex `(gx, gz)` stands at `(gx * mpu, gz * mpu)`. A land holds vertices `0..=128` on each axis, so
//!   a vertex on a land edge lives in two land files (four at a corner); the brush computes each vertex once and
//!   writes the same value into every land that holds it (no cracks).
//! - The stored float is `height + attribute` (`HGT_NOWALK` 1000, `NOFLY` 2000, `NOMOVE` 3000, `DIE` 4000): the
//!   brush changes the height part, clamps it to 0..999 as ATools does, and adds the attribute back.
//! - Mode `attribute` paints the attribute part instead (ATools' mode 4): every vertex inside the brush gets the
//!   chosen attribute in every land that holds it, its height unchanged. Mode `noise` adds a random offset (ATools'
//!   mode 3), seeded by the vertex and the stroke, so a dry run and its save write the same heights.
//! - The brush is round or square (`shape`); a square measures the larger of the two axis distances.
//! - Only height bytes change (`f32` at `heights_offset + 4 * (z * 129 + x)`); each land file is parsed again and
//!   every other byte must be the same.

use super::WorldTools;
use anyhow::{Result, anyhow, bail};
use flyff_formats::lnd::{HEIGHT_DIM, LandView};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The brush modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushMode {
    /// Up by `amount` metres at full weight.
    Raise,
    /// Down by `amount` metres at full weight.
    Lower,
    /// Towards the height `amount` (metres), by the weight.
    Flatten,
    /// Towards the average of the 3 x 3 neighbours, by the weight.
    Smooth,
    /// A random offset of up to `amount` metres up or down, by the weight.
    Noise,
    /// The attribute part (`Brush::attribute`) on every vertex inside the brush; the height stays.
    Attribute,
}

impl BrushMode {
    pub fn parse(s: &str) -> Result<BrushMode> {
        Ok(match s {
            "raise" => BrushMode::Raise,
            "lower" => BrushMode::Lower,
            "flatten" => BrushMode::Flatten,
            "smooth" => BrushMode::Smooth,
            "noise" => BrushMode::Noise,
            "attribute" => BrushMode::Attribute,
            m => bail!("unknown mode {m:?}: raise, lower, flatten, smooth, noise or attribute"),
        })
    }
}

/// The attribute (`HATTR_*`) by name, as its height offset: none 0, nowalk 1000, nofly 2000, nomove 3000, die 4000.
pub fn attribute_offset(name: &str) -> Result<f32> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "none" | "0" => 0.0,
        "nowalk" | "no_walk" | "1" => 1000.0,
        "nofly" | "no_fly" | "2" => 2000.0,
        "nomove" | "no_move" | "3" => 3000.0,
        "die" | "4" => 4000.0,
        a => bail!("unknown attribute {a:?}: none, nowalk, nofly, nomove or die"),
    })
}

/// The attribute's name for answers.
pub fn attribute_name(offset: f32) -> &'static str {
    match offset as u32 {
        1000 => "nowalk",
        2000 => "nofly",
        3000 => "nomove",
        4000 => "die",
        _ => "none",
    }
}

/// One brush stroke.
#[derive(Clone, Copy, Debug)]
pub struct Brush {
    pub x: f32,
    pub z: f32,
    /// Metres.
    pub radius: f32,
    pub mode: BrushMode,
    /// Metres (raise / lower), the target height (flatten); unused by smooth.
    pub amount: f32,
    /// 0..1: the part of the radius at full weight; the weight falls linearly to 0 at the rim.
    pub hardness: f32,
    /// A square brush (the larger axis distance) instead of a round one.
    pub square: bool,
    /// Mode `attribute`: the offset to paint (0, 1000, 2000, 3000, 4000; [`attribute_offset`]).
    pub attribute: f32,
}

/// A deterministic value in -1..1 for vertex `(gx, gz)` of a stroke at `(x, z)` (the noise mode).
fn noise(gx: usize, gz: usize, x: f32, z: f32) -> f32 {
    let mut h = (gx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (gz as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ u64::from(x.to_bits()).rotate_left(17)
        ^ u64::from(z.to_bits()).rotate_left(41);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    (h >> 11) as f32 / (1u64 << 53) as f32 * 2.0 - 1.0
}

/// The largest brush radius (metres).
pub const MAX_RADIUS: f32 = 128.0;
const HEIGHT_MAX: f32 = 999.0;

/// The attribute part of a raw height (0, 1000, 2000, 3000 or 4000).
pub fn attribute_of(raw: f32) -> f32 {
    if raw >= 1000.0 {
        ((raw / 1000.0).floor() * 1000.0).min(4000.0)
    } else {
        0.0
    }
}

/// The weight of a vertex `d` metres from the centre.
pub fn weight(d: f32, radius: f32, hardness: f32) -> f32 {
    let hard = radius * hardness.clamp(0.0, 1.0);
    if d >= radius {
        0.0
    } else if d <= hard {
        1.0
    } else {
        1.0 - (d - hard) / (radius - hard)
    }
}

struct Land {
    path: String,
    bytes: Vec<u8>,
    heights_at: usize,
}

impl Land {
    fn raw(&self, lx: usize, lz: usize) -> f32 {
        let at = self.heights_at + 4 * (lz * HEIGHT_DIM + lx);
        self.bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(f32::from_le_bytes)
            .unwrap_or(0.0)
    }
}

/// Applies `brush` to `world` (a dry run unless `save`): the changed vertices, lands and the centre before / after.
pub fn terrain_edit(
    t: &WorldTools,
    profile: &str,
    world: &str,
    brush: &Brush,
    save: bool,
) -> Result<Value> {
    use flyff_assets::build::collision as coll;
    if !(brush.radius > 0.0 && brush.radius <= MAX_RADIUS) {
        bail!(
            "radius {} m: use more than 0 and at most {MAX_RADIUS}",
            brush.radius
        );
    }
    if !brush.amount.is_finite() || !brush.x.is_finite() || !brush.z.is_finite() {
        bail!("x, z and amount must be numbers");
    }
    match brush.mode {
        BrushMode::Raise | BrushMode::Lower | BrushMode::Noise
            if !(0.0..=100.0).contains(&brush.amount) =>
        {
            bail!(
                "amount {} m: use 0 to 100 for raise, lower and noise",
                brush.amount
            )
        }
        BrushMode::Flatten if !(0.0..=HEIGHT_MAX).contains(&brush.amount) => {
            bail!("flatten height {}: use 0 to {HEIGHT_MAX}", brush.amount)
        }
        BrushMode::Attribute
            if ![0.0, 1000.0, 2000.0, 3000.0, 4000.0].contains(&brush.attribute) =>
        {
            bail!(
                "attribute {}: use 0, 1000, 2000, 3000 or 4000",
                brush.attribute
            )
        }
        _ => {}
    }
    let pd = t.profile(profile)?;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let (key, _) = pd.folder_key(world)?;
    let dims = coll::world_dims(&pd.game, &key).map_err(|e| anyhow!("{e}"))?;
    let mpu = f32::from(dims.mpu);
    let (lw, lh) = (usize::from(dims.lands_w), usize::from(dims.lands_h));
    let (vw, vh) = (lw * 128, lh * 128);
    if brush.x < 0.0 || brush.z < 0.0 || brush.x > vw as f32 * mpu || brush.z > vh as f32 * mpu {
        bail!("({}, {}) is outside the world", brush.x, brush.z);
    }

    // The lands the brush touches (with one vertex of margin for the smooth's neighbours).
    let cell = |v: f32| (v / mpu).floor() as i64;
    let r_cells = (brush.radius / mpu).ceil() as i64 + 1;
    let (cx, cz) = (cell(brush.x), cell(brush.z));
    let gx0 = (cx - r_cells).max(0) as usize;
    let gz0 = (cz - r_cells).max(0) as usize;
    let gx1 = ((cx + r_cells + 1) as usize).min(vw);
    let gz1 = ((cz + r_cells + 1) as usize).min(vh);
    let mut lands: BTreeMap<(usize, usize), Land> = BTreeMap::new();
    for lz in (gz0 / 128).saturating_sub(1)..=(gz1 / 128).min(lh - 1) {
        for lx in (gx0 / 128).saturating_sub(1)..=(gx1 / 128).min(lw - 1) {
            let path = coll::lnd_path(&key, lx as u16, lz as u16);
            let Some(bytes) = layer.read(&pd.vfs, &path)? else {
                continue;
            };
            let view = LandView::parse(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
            let heights_at = view.heights_offset();
            lands.insert(
                (lx, lz),
                Land {
                    path,
                    bytes,
                    heights_at,
                },
            );
        }
    }
    // A global vertex's raw height: from the first land that holds it.
    let holders = |gx: usize, gz: usize| -> Vec<(usize, usize, usize, usize)> {
        let mut out = Vec::new();
        for lx in [gx / 128, (gx / 128).wrapping_sub(1)] {
            for lz in [gz / 128, (gz / 128).wrapping_sub(1)] {
                if lx >= lw || lz >= lh {
                    continue;
                }
                let (ox, oz) = (gx.wrapping_sub(lx * 128), gz.wrapping_sub(lz * 128));
                if ox <= 128 && oz <= 128 && lands.contains_key(&(lx, lz)) {
                    out.push((lx, lz, ox, oz));
                }
            }
        }
        out
    };
    let raw_at = |gx: usize, gz: usize| -> Option<f32> {
        holders(gx, gz)
            .first()
            .and_then(|&(lx, lz, ox, oz)| lands.get(&(lx, lz)).map(|l| l.raw(ox, oz)))
    };
    let real = |raw: f32| raw - attribute_of(raw);

    // New heights (the attribute left out) per global vertex: (before, after). The attribute mode keeps the heights
    // and lists the vertices whose attribute changes in any holding land.
    let mut new: BTreeMap<(usize, usize), (f32, f32)> = BTreeMap::new();
    let mut attr_changes = 0usize;
    for gz in gz0..=gz1.min(vh) {
        for gx in gx0..=gx1.min(vw) {
            let (dx, dz) = (gx as f32 * mpu - brush.x, gz as f32 * mpu - brush.z);
            let d = if brush.square {
                dx.abs().max(dz.abs())
            } else {
                (dx * dx + dz * dz).sqrt()
            };
            let w = weight(d, brush.radius, brush.hardness);
            if w <= 0.0 {
                continue;
            }
            let Some(raw) = raw_at(gx, gz) else { continue };
            let h = real(raw);
            if brush.mode == BrushMode::Attribute {
                let differs = holders(gx, gz).into_iter().any(|(lx, lz, ox, oz)| {
                    lands
                        .get(&(lx, lz))
                        .is_some_and(|l| attribute_of(l.raw(ox, oz)) != brush.attribute)
                });
                if differs {
                    attr_changes += 1;
                    new.insert((gx, gz), (h, h));
                }
                continue;
            }
            let target = match brush.mode {
                BrushMode::Raise => h + brush.amount * w,
                BrushMode::Lower => h - brush.amount * w,
                BrushMode::Flatten => h + (brush.amount - h) * w,
                BrushMode::Smooth => {
                    let (mut sum, mut n) = (0.0, 0.0);
                    for dz in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let (nx, nz) = (gx as i64 + dx, gz as i64 + dz);
                            if nx < 0 || nz < 0 {
                                continue;
                            }
                            if let Some(r) = raw_at(nx as usize, nz as usize) {
                                sum += real(r);
                                n += 1.0;
                            }
                        }
                    }
                    h + (sum / n - h) * w
                }
                BrushMode::Noise => h + brush.amount * w * noise(gx, gz, brush.x, brush.z),
                BrushMode::Attribute => h,
            };
            let v = target.clamp(0.0, HEIGHT_MAX);
            if v != h {
                new.insert((gx, gz), (h, v));
            }
        }
    }

    // Write each changed vertex into every land holding it, then check every touched land. Each land keeps its own
    // attribute of the vertex: the data has edge vertices flagged in one land and not in its neighbour (Madrigal
    // 13-5), and copying one raw value would move the flag across.
    // The stored value of a changed vertex in one land: the new height with that land's attribute, or in the
    // attribute mode the height with the painted attribute.
    let stored = |h: f32, land: &Land, ox: usize, oz: usize| -> f32 {
        if brush.mode == BrushMode::Attribute {
            real(land.raw(ox, oz)) + brush.attribute
        } else {
            h + attribute_of(land.raw(ox, oz))
        }
    };
    let mut patched: BTreeMap<(usize, usize), Vec<u8>> = BTreeMap::new();
    let mut fields: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (&(gx, gz), &(_, h)) in &new {
        for (lx, lz, ox, oz) in holders(gx, gz) {
            let Some(land) = lands.get(&(lx, lz)) else {
                continue;
            };
            let v = stored(h, land, ox, oz);
            let b = patched
                .entry((lx, lz))
                .or_insert_with(|| land.bytes.clone());
            let at = land.heights_at + 4 * (oz * HEIGHT_DIM + ox);
            let dst = b
                .get_mut(at..at + 4)
                .ok_or_else(|| anyhow!("{}: height {ox},{oz} beyond the end", land.path))?;
            dst.copy_from_slice(&v.to_le_bytes());
            fields.entry((lx, lz)).or_default().push(at);
        }
    }
    for (k, b) in &patched {
        let land = &lands[k];
        let ok_view = LandView::parse(b).is_ok_and(|v| v.heights_offset() == land.heights_at);
        let mut allowed = vec![false; b.len()];
        for &at in &fields[k] {
            for f in allowed.iter_mut().skip(at).take(4) {
                *f = true;
            }
        }
        let outside_same = b.len() == land.bytes.len()
            && b.iter()
                .zip(&land.bytes)
                .zip(&allowed)
                .all(|((x, y), a)| x == y || *a);
        if !ok_view || !outside_same {
            bail!(
                "internal check failed: {} does not parse back to the edit (nothing written)",
                land.path
            );
        }
    }
    // Every holder of a changed vertex has the new height, with its own attribute.
    for (&(gx, gz), &(_, h)) in &new {
        for (lx, lz, ox, oz) in holders(gx, gz) {
            let land = &lands[&(lx, lz)];
            let v = stored(h, land, ox, oz);
            let got = patched.get(&(lx, lz)).map(|b| {
                let at = land.heights_at + 4 * (oz * HEIGHT_DIM + ox);
                b.get(at..at + 4)
                    .and_then(|s| s.try_into().ok())
                    .map(f32::from_le_bytes)
            });
            if got != Some(Some(v)) {
                bail!(
                    "internal check failed: land {lx}-{lz} disagrees at vertex {gx},{gz} (nothing written)"
                );
            }
        }
    }

    let centre = (
        cell(brush.x + mpu / 2.0).max(0) as usize,
        cell(brush.z + mpu / 2.0).max(0) as usize,
    );
    let at_centre = raw_at(centre.0, centre.1).map(real);
    let after_centre = new.get(&centre).map(|&(_, v)| v).or(at_centre);
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for &(a, b) in new.values() {
        let d = b - a;
        lo = lo.min(d);
        hi = hi.max(d);
    }
    let mut out = json!({
        "profile": pd.paths.name,
        "world": key,
        "brush": {"x": brush.x, "z": brush.z, "radius": brush.radius, "mode": format!("{:?}", brush.mode).to_lowercase(), "amount": brush.amount, "hardness": brush.hardness, "shape": if brush.square { "square" } else { "round" }},
        "vertices_changed": new.len(),
        "lands": patched.keys().map(|(x, z)| json!([x, z])).collect::<Vec<_>>(),
        "change_m": if new.is_empty() { Value::Null } else { json!({"min": lo, "max": hi}) },
        "centre_height": {"before": at_centre, "after": after_centre},
    });
    if brush.mode == BrushMode::Attribute {
        out["attribute"] = json!(attribute_name(brush.attribute));
        out["vertices_changed"] = json!(attr_changes);
        out["change_m"] = Value::Null;
        out["note_attribute"] = json!(
            "the attribute is per vertex: the server reads it for spawns (no monster on nowalk / nomove), flying (nofly), and death (die); the heights stay"
        );
    }
    if new.is_empty() {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let mut saved = Vec::new();
    let files: Vec<(String, Vec<u8>)> = patched
        .iter()
        .map(|(k, b)| (lands[k].path.clone(), b.clone()))
        .collect();
    let label = if brush.mode == BrushMode::Attribute {
        format!(
            "terrain attribute {} at {:.0}, {:.0}",
            attribute_name(brush.attribute),
            brush.x,
            brush.z
        )
    } else {
        format!("terrain {:?} at {:.0}, {:.0}", brush.mode, brush.x, brush.z).to_lowercase()
    };
    for rep in layer.save_group(&pd.vfs, &label, &files)? {
        saved.push(json!({"file": rep.file.display().to_string(), "first_edit": rep.first_edit, "base_warning": rep.base_warning}));
    }
    let pname = pd.paths.name.clone();
    drop(pd);
    t.forget(&pname);
    out["saved"] = json!({"files": saved, "note": "restart the game server to see it in game (collision included)"});
    Ok(out)
}

/// The largest side of an `attributes` box (metres).
pub const ATTR_BOX_MAX: f32 = 1024.0;
/// At most this many vertices are listed.
const ATTR_CAP: usize = 40_000;

/// The height vertices inside `b` (`[x0, z0, x1, z1]`) that carry an attribute, as the game reads them (the editor
/// layer on top): `[x, z, a]` with `a` the `HATTR_*` number (1 nowalk, 2 nofly, 3 nomove, 4 die).
pub fn ground_attributes(t: &WorldTools, profile: &str, world: &str, b: [f32; 4]) -> Result<Value> {
    let [x0, z0, x1, z1] = [
        b[0].min(b[2]),
        b[1].min(b[3]),
        b[0].max(b[2]),
        b[1].max(b[3]),
    ];
    if !(x1 - x0 <= ATTR_BOX_MAX && z1 - z0 <= ATTR_BOX_MAX) {
        bail!("the box is larger than {ATTR_BOX_MAX} m on a side");
    }
    let pd = t.profile(profile)?;
    let f = pd.folder(world)?;
    let c = &f.collision;
    let mpu = c.mpu.max(1) as f32;
    let (gx0, gz0) = (
        (x0.max(0.0) / mpu).ceil() as i64,
        (z0.max(0.0) / mpu).ceil() as i64,
    );
    let (gx1, gz1) = ((x1 / mpu).floor() as i64, (z1 / mpu).floor() as i64);
    let mut cells = Vec::new();
    let mut counts = [0usize; 5];
    let mut truncated = false;
    for gz in gz0..=gz1 {
        for gx in gx0..=gx1 {
            let (x, z) = (gx as f32 * mpu, gz as f32 * mpu);
            let a = c.height_attr(x, z);
            if (1..=4).contains(&a) {
                counts[a as usize] += 1;
                if cells.len() < ATTR_CAP {
                    cells.push(json!([x, z, a]));
                } else {
                    truncated = true;
                }
            }
        }
    }
    let mut out = json!({
        "profile": pd.paths.name,
        "world": f.name,
        "box": [x0, z0, x1, z1],
        "mpu": mpu,
        "counts": {"nowalk": counts[1], "nofly": counts[2], "nomove": counts[3], "die": counts[4]},
        "vertices": cells,
    });
    if truncated {
        out["truncated"] = json!(format!("only the first {ATTR_CAP} are listed"));
    }
    Ok(out)
}

// ---- texture painting ------------------------------------------------------------------------------------

/// Alpha texels per land side that map onto the land (the 129 vertices map to texel centres 0..112 of the
/// 128 x 128 maps; texels 113..127 are filler: `render/terrain/splatMaterial.ts`).
pub const PAINT_TEXELS: usize = 112;
/// The renderer keeps the enabled layers of a patch in 64 bits.
pub const MAX_LAYERS: usize = 64;

/// One paint stroke: `texture` (a `Terrain.inc` id) painted at `(x, z)`.
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub hardness: f32,
    /// 0..1: how far a texel at full weight goes towards the texture.
    pub strength: f32,
    pub texture: u16,
    /// Erase: the texture's layer goes down by the weight (nothing is added; the layers under it show again).
    pub erase: bool,
}

fn alpha(t: u32) -> u32 {
    t >> 24
}

fn with_alpha(t: u32, a: u32) -> u32 {
    (t & 0x00FF_FFFF) | (a.min(255) << 24)
}

/// Paints `p` into one land's layers (`origin` its world corner, `span` its side in metres): the texture's layer
/// goes up by the weight, every layer above it down by the same factor (the layers composite "over" in file order),
/// a missing layer is added on top with the land's colour map; the touched patches are enabled for the painted
/// layer. Answers the number of texels changed and whether a layer was added.
pub fn paint_land(
    layers: &mut Vec<flyff_formats::lnd::LandLayer>,
    origin: [f32; 2],
    span: f32,
    p: &Paint,
) -> Result<(usize, bool)> {
    use flyff_formats::lnd::LandLayer;
    let texel_m = span / PAINT_TEXELS as f32;
    let mut touched = Vec::new();
    for tz in 0..=PAINT_TEXELS {
        for tx in 0..=PAINT_TEXELS {
            let wx = origin[0] + tx as f32 * texel_m;
            let wz = origin[1] + tz as f32 * texel_m;
            let d = ((wx - p.x).powi(2) + (wz - p.z).powi(2)).sqrt();
            let w = weight(d, p.radius, p.hardness) * p.strength.clamp(0.0, 1.0);
            if w > 0.0 {
                touched.push((tx, tz, w));
            }
        }
    }
    if touched.is_empty() {
        return Ok((0, false));
    }
    let mut added = false;
    let k = match layers.iter().position(|l| l.texture_id == p.texture) {
        Some(k) => k,
        None if p.erase => return Ok((0, false)),
        None => {
            if layers.len() >= MAX_LAYERS {
                bail!(
                    "the land has {} layers already: no room for another texture",
                    layers.len()
                );
            }
            let base = layers
                .first()
                .map(|l| l.light_map.clone())
                .unwrap_or_else(|| vec![0x007F_7F7F; 128 * 128]);
            layers.push(LandLayer {
                texture_id: p.texture,
                patch_enable: vec![0; 256],
                light_map: base.into_iter().map(|t| with_alpha(t, 0)).collect(),
            });
            added = true;
            layers.len() - 1
        }
    };
    let mut changed = 0usize;
    for &(tx, tz, w) in &touched {
        let i = tz * 128 + tx;
        let mut any = false;
        for (j, l) in layers.iter_mut().enumerate().skip(k) {
            let Some(t) = l.light_map.get_mut(i) else {
                continue;
            };
            let a = alpha(*t) as f32;
            let n = if p.erase {
                if j == k { a * (1.0 - w) } else { a }
            } else if j == k {
                a + (255.0 - a) * w
            } else {
                a * (1.0 - w)
            };
            let n = n.round().clamp(0.0, 255.0) as u32;
            if n != alpha(*t) {
                *t = with_alpha(*t, n);
                any = true;
            }
        }
        if any {
            changed += 1;
        }
    }
    // Patch p covers texels p*7 ..= p*7+7: enable the painted layer where it now has alpha.
    if let Some(l) = layers.get_mut(k) {
        for pz in 0..16 {
            for px in 0..16 {
                let on = (pz * 7..=pz * 7 + 7).any(|tz| {
                    (px * 7..=px * 7 + 7).any(|tx| {
                        l.light_map
                            .get(tz * 128 + tx)
                            .is_some_and(|t| alpha(*t) > 0)
                    })
                });
                if on && let Some(e) = l.patch_enable.get_mut(pz * 16 + px) {
                    *e = 1;
                }
            }
        }
    }
    if added && changed == 0 {
        layers.pop();
        added = false;
    }
    Ok((changed, added))
}

/// Paints `p` into `world` (a dry run unless `save`): every land within the radius, each re-written with the
/// round-trip writer; only its layers may change (`surface::rewrite_lands`).
pub fn terrain_paint(
    t: &WorldTools,
    profile: &str,
    world: &str,
    p: &Paint,
    save: bool,
) -> Result<Value> {
    use super::surface::{Lands, Part, rewrite_lands};
    use flyff_formats::lnd::Layers;
    if !(p.radius > 0.0 && p.radius <= MAX_RADIUS) {
        bail!(
            "radius {} m: use more than 0 and at most {MAX_RADIUS}",
            p.radius
        );
    }
    if !(p.strength > 0.0 && p.strength <= 1.0) {
        bail!("strength {}: use more than 0 and at most 1", p.strength);
    }
    let label = format!(
        "{} texture {} at {:.0}, {:.0}",
        if p.erase { "erase" } else { "paint" },
        p.texture,
        p.x,
        p.z
    );
    let mut texels = 0usize;
    let mut out = rewrite_lands(
        t,
        profile,
        world,
        &Lands::Around {
            x: p.x,
            z: p.z,
            radius: p.radius,
        },
        Part::Layers,
        &label,
        save,
        |file, at| {
            let Layers::Loaded(layers) = &mut file.layers else {
                bail!("the layers were not loaded");
            };
            let (changed, added) = paint_land(layers, at.origin, at.span, p)?;
            if changed == 0 {
                return Ok(None);
            }
            texels += changed;
            Ok(Some(
                json!({"texels": changed, "layer_added": added, "layers": layers.len()}),
            ))
        },
    )?;
    out["paint"] = json!({"x": p.x, "z": p.z, "radius": p.radius, "hardness": p.hardness, "strength": p.strength, "texture": p.texture, "erase": p.erase});
    out["texels_changed"] = json!(texels);
    Ok(out)
}
