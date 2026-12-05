//! Round 4 of the world editor feature plan (`notes/editor-tools.md`): the colour brush, the water brush (water and
//! the cloud sea) and a land's texture layers (list, delete). ATools' logic, read for it in
//! `notes/world-tools-atools.md`:
//!
//! - **Colour** (`CEditTerrainColorCommand`): the land's colour map is the RGB of its layers' 128 x 128 light maps
//!   (the same RGB in every layer; the renderer reads layer 0's: `pack/lnd.rs`). It multiplies the textures x2, so
//!   127 grey is neutral. The brush works on the same 112-texel grid as the texture paint and writes every layer.
//! - **Water** (`CEditWaterCommand`): per 8 x 8-cell patch, 16 x 16 per land, `{height, tex}`: tex 0 none, 1 cloud
//!   (the cloud sea, drawn at y 40 and 80 with terrain texture 10), `2 | set << 2` water at `height` (set 0 river,
//!   1 Harmonin in the data). None and cloud keep the stored height byte.
//! - **Layers** (`CLandLayer`): in file order, later ones composite over earlier ones; a patch draws only the layers
//!   it enables, and a patch that enables none is a hole in the ground.
//!
//! Every edit re-writes the land with the byte-exact writer and parses it back: the result must equal the edit and
//! every other part of the land must be as it was, else nothing is written.

use super::WorldTools;
use super::terrain::{MAX_RADIUS, PAINT_TEXELS, weight};
use anyhow::{Result, anyhow, bail};
use flyff_formats::lnd::{LandFile, LandLayer, LandOptions, LayerMode, Layers, WaterPatch};
use serde_json::{Value, json};

/// Which part of a land an edit may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Layers,
    Water,
}

/// One land handed to an edit: its index, world corner and side in metres.
pub struct LandAt {
    pub origin: [f32; 2],
    pub span: f32,
}

/// The lands of `world` an edit visits: every land within `radius` of `(x, z)`, or the given ones.
pub(crate) enum Lands {
    Around { x: f32, z: f32, radius: f32 },
    These(Vec<(u16, u16)>),
}

/// Re-writes the lands `which` of `world` with `edit` (a dry run unless `save`). `edit` changes the land's `part`
/// and answers a JSON detail when it changed something (`None`: the land stays). Answers the shared result object
/// (profile, world, lands, and dry run / saved).
#[allow(clippy::too_many_arguments)] // where (profile, world, lands), what may change, the undo label, save, the edit
pub(crate) fn rewrite_lands(
    t: &WorldTools,
    profile: &str,
    world: &str,
    which: &Lands,
    part: Part,
    label: &str,
    save: bool,
    mut edit: impl FnMut(&mut LandFile, &LandAt) -> Result<Option<Value>>,
) -> Result<Value> {
    use flyff_assets::build::collision as coll;
    use flyff_formats::writer::write_lnd;
    let pd = t.profile(profile)?;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let (key, _) = pd.folder_key(world)?;
    let dims = coll::world_dims(&pd.game, &key).map_err(|e| anyhow!("{e}"))?;
    let span = 128.0 * f32::from(dims.mpu);
    let list: Vec<(u16, u16)> = match which {
        Lands::Around { x, z, radius } => {
            if *x < 0.0
                || *z < 0.0
                || *x > f32::from(dims.lands_w) * span
                || *z > f32::from(dims.lands_h) * span
            {
                bail!("({x}, {z}) is outside the world");
            }
            let lx0 = ((x - radius) / span).floor().max(0.0) as u16;
            let lz0 = ((z - radius) / span).floor().max(0.0) as u16;
            let lx1 = (((x + radius) / span).floor() as u16).min(dims.lands_w - 1);
            let lz1 = (((z + radius) / span).floor() as u16).min(dims.lands_h - 1);
            (lz0..=lz1)
                .flat_map(|lz| (lx0..=lx1).map(move |lx| (lx, lz)))
                .collect()
        }
        Lands::These(l) => {
            for &(lx, lz) in l {
                if lx >= dims.lands_w || lz >= dims.lands_h {
                    bail!(
                        "land ({lx}, {lz}) is outside the world ({} x {} lands)",
                        dims.lands_w,
                        dims.lands_h
                    );
                }
            }
            l.clone()
        }
    };
    let opts = LandOptions {
        layers: LayerMode::Load,
    };
    let mut out_lands = Vec::new();
    let mut writes = Vec::new();
    for (lx, lz) in list {
        let path = coll::lnd_path(&key, lx, lz);
        let Some(bytes) = layer.read(&pd.vfs, &path)? else {
            if matches!(which, Lands::These(_)) {
                bail!("{path} does not exist");
            }
            continue;
        };
        let orig = flyff_formats::lnd::parse(&bytes, &opts)
            .map_err(|e| anyhow!("{path}: {e}"))?
            .value;
        if write_lnd(&orig).map_err(|e| anyhow!("{path}: {e}"))? != bytes {
            bail!(
                "{path} does not write back byte for byte: editing it would change more than asked"
            );
        }
        let mut file = orig.clone();
        let at = LandAt {
            origin: [f32::from(lx) * span, f32::from(lz) * span],
            span,
        };
        let Some(mut detail) = edit(&mut file, &at).map_err(|e| anyhow!("{path}: {e}"))? else {
            continue;
        };
        let new_bytes = write_lnd(&file).map_err(|e| anyhow!("{path}: {e}"))?;
        let back = flyff_formats::lnd::parse(&new_bytes, &opts)
            .map_err(|e| anyhow!("internal check failed: the edited {path} does not parse: {e}"))?
            .value;
        // The check: the land parses back to the edit, and only `part` differs from the original.
        let mut expect = orig.clone();
        match part {
            Part::Layers => expect.layers = file.layers.clone(),
            Part::Water => expect.water = file.water.clone(),
        }
        if back != file || back != expect {
            bail!(
                "internal check failed: {path} does not parse back to the edit (nothing written)"
            );
        }
        detail["land"] = json!([lx, lz]);
        out_lands.push(detail);
        writes.push((path, new_bytes));
    }
    let mut out = json!({
        "profile": pd.paths.name,
        "world": key,
        "lands": out_lands,
    });
    if writes.is_empty() {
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
    for rep in layer.save_group(&pd.vfs, label, &writes)? {
        saved.push(json!({"file": rep.file.display().to_string(), "first_edit": rep.first_edit}));
    }
    let pname = pd.paths.name.clone();
    drop(pd);
    t.forget(&pname);
    out["saved"] =
        json!({"files": saved, "note": "the game client shows it after a game server restart"});
    Ok(out)
}

/// The texels `0..=112` of a land within the brush, with their weights.
fn brush_texels(
    at: &LandAt,
    x: f32,
    z: f32,
    radius: f32,
    hardness: f32,
    strength: f32,
) -> Vec<(usize, f32)> {
    let texel_m = at.span / PAINT_TEXELS as f32;
    let mut out = Vec::new();
    for tz in 0..=PAINT_TEXELS {
        for tx in 0..=PAINT_TEXELS {
            let wx = at.origin[0] + tx as f32 * texel_m;
            let wz = at.origin[1] + tz as f32 * texel_m;
            let d = ((wx - x).powi(2) + (wz - z).powi(2)).sqrt();
            let w = weight(d, radius, hardness) * strength.clamp(0.0, 1.0);
            if w > 0.0 {
                out.push((tz * 128 + tx, w));
            }
        }
    }
    out
}

fn check_brush(radius: f32, strength: f32) -> Result<()> {
    if !(radius > 0.0 && radius <= MAX_RADIUS) {
        bail!("radius {radius} m: use more than 0 and at most {MAX_RADIUS}");
    }
    if !(strength > 0.0 && strength <= 1.0) {
        bail!("strength {strength}: use more than 0 and at most 1");
    }
    Ok(())
}

// ---- colour -------------------------------------------------------------------------------------------------

/// One colour stroke: the land colour at `(x, z)` goes towards `rgb` by the weight.
#[derive(Clone, Copy, Debug)]
pub struct Colour {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub hardness: f32,
    pub strength: f32,
    pub rgb: [u8; 3],
}

/// The neutral land colour (x2 in the shader: the textures as they are).
pub const NEUTRAL: [u8; 3] = [127, 127, 127];

/// Parses `#rrggbb` (or `rrggbb`).
pub fn parse_rgb(s: &str) -> Result<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        bail!("colour {s:?}: use #rrggbb");
    }
    let c = |i: usize| {
        h.get(i..i + 2)
            .and_then(|p| u8::from_str_radix(p, 16).ok())
            .ok_or_else(|| anyhow!("colour {s:?}: use #rrggbb"))
    };
    Ok([c(0)?, c(2)?, c(4)?])
}

/// Paints `c` into one land's light maps (every layer: their RGB stays the same in all). Answers the texels changed.
pub fn colour_land(layers: &mut [LandLayer], at: &LandAt, c: &Colour) -> usize {
    let mut changed = 0;
    for (i, w) in brush_texels(at, c.x, c.z, c.radius, c.hardness, c.strength) {
        let mut any = false;
        for l in layers.iter_mut() {
            let Some(t) = l.light_map.get_mut(i) else {
                continue;
            };
            let old = *t;
            let ch = |shift: u32, target: u8| -> u32 {
                let v = ((old >> shift) & 0xff) as f32;
                (v + (f32::from(target) - v) * w).round().clamp(0.0, 255.0) as u32
            };
            let new = (old & 0xff00_0000)
                | ch(16, c.rgb[0]) << 16
                | ch(8, c.rgb[1]) << 8
                | ch(0, c.rgb[2]);
            if new != old {
                *t = new;
                any = true;
            }
        }
        if any {
            changed += 1;
        }
    }
    changed
}

/// The colour brush over `world` (a dry run unless `save`).
pub fn terrain_colour(
    t: &WorldTools,
    profile: &str,
    world: &str,
    c: &Colour,
    save: bool,
) -> Result<Value> {
    check_brush(c.radius, c.strength)?;
    let hex = format!("#{:02x}{:02x}{:02x}", c.rgb[0], c.rgb[1], c.rgb[2]);
    let mut texels = 0usize;
    let mut out = rewrite_lands(
        t,
        profile,
        world,
        &Lands::Around {
            x: c.x,
            z: c.z,
            radius: c.radius,
        },
        Part::Layers,
        &format!("colour {hex} at {:.0}, {:.0}", c.x, c.z),
        save,
        |file, at| {
            let Layers::Loaded(layers) = &mut file.layers else {
                bail!("the layers were not loaded");
            };
            if layers.is_empty() {
                return Ok(None);
            }
            let n = colour_land(layers, at, c);
            texels += n;
            Ok((n > 0).then(|| json!({"texels": n})))
        },
    )?;
    out["colour"] = json!({"x": c.x, "z": c.z, "radius": c.radius, "hardness": c.hardness, "strength": c.strength, "rgb": hex});
    out["texels_changed"] = json!(texels);
    Ok(out)
}

// ---- water --------------------------------------------------------------------------------------------------

/// What a water stroke makes of its patches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterKind {
    None,
    Cloud,
    Water,
}

impl WaterKind {
    pub fn parse(s: &str) -> Result<WaterKind> {
        Ok(match s {
            "none" => WaterKind::None,
            "cloud" => WaterKind::Cloud,
            "water" => WaterKind::Water,
            k => bail!("unknown water kind {k:?}: none, cloud or water"),
        })
    }
}

/// One water stroke: every patch whose centre is within `radius` of `(x, z)`, and the patch under the point.
#[derive(Clone, Copy, Debug)]
pub struct WaterStroke {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub kind: WaterKind,
    /// The water surface's world y (0..255), for `Water`.
    pub height: u8,
    /// The animation set (0 river, 1 Harmonin), for `Water`.
    pub set: u8,
}

/// The new `{height, tex}` of a patch.
pub fn water_value(old: WaterPatch, w: &WaterStroke) -> WaterPatch {
    match w.kind {
        WaterKind::None => WaterPatch {
            height: old.height,
            tex: 0,
        },
        WaterKind::Cloud => WaterPatch {
            height: old.height,
            tex: 1,
        },
        WaterKind::Water => WaterPatch {
            height: w.height,
            tex: 2 | (w.set << 2),
        },
    }
}

fn kind_name(p: WaterPatch) -> &'static str {
    match p.tex {
        0 => "none",
        1 => "cloud",
        t if t & 3 == 2 => "water",
        _ => "other",
    }
}

/// Applies `w` to one land's patches. Answers the patches changed.
pub fn water_land(water: &mut [WaterPatch], at: &LandAt, w: &WaterStroke) -> usize {
    let p_m = at.span / 16.0;
    let mut changed = 0;
    for pz in 0..16 {
        for px in 0..16 {
            let x0 = at.origin[0] + px as f32 * p_m;
            let z0 = at.origin[1] + pz as f32 * p_m;
            let cx = x0 + p_m / 2.0;
            let cz = z0 + p_m / 2.0;
            let inside = w.x >= x0 && w.x < x0 + p_m && w.z >= z0 && w.z < z0 + p_m;
            let near = ((cx - w.x).powi(2) + (cz - w.z).powi(2)).sqrt() <= w.radius;
            if !(inside || near) {
                continue;
            }
            let Some(p) = water.get_mut(pz * 16 + px) else {
                continue;
            };
            let new = water_value(*p, w);
            if new != *p {
                *p = new;
                changed += 1;
            }
        }
    }
    changed
}

/// The water brush over `world` (a dry run unless `save`).
pub fn water_edit(
    t: &WorldTools,
    profile: &str,
    world: &str,
    w: &WaterStroke,
    save: bool,
) -> Result<Value> {
    if !(w.radius >= 0.0 && w.radius <= MAX_RADIUS) {
        bail!(
            "radius {} m: use 0 to {MAX_RADIUS} (0: the one patch under the point)",
            w.radius
        );
    }
    if w.set > 63 {
        bail!("set {}: 0 to 63 (the data has 0 river, 1 Harmonin)", w.set);
    }
    let what = match w.kind {
        WaterKind::None => "no water".to_owned(),
        WaterKind::Cloud => "cloud sea".to_owned(),
        WaterKind::Water => format!("water y {} set {}", w.height, w.set),
    };
    let mut patches = 0usize;
    let mut out = rewrite_lands(
        t,
        profile,
        world,
        &Lands::Around {
            x: w.x,
            z: w.z,
            radius: w.radius,
        },
        Part::Water,
        &format!("{what} at {:.0}, {:.0}", w.x, w.z),
        save,
        |file, at| {
            let before: Vec<WaterPatch> = file.water.clone();
            let n = water_land(&mut file.water, at, w);
            patches += n;
            if n == 0 {
                return Ok(None);
            }
            let was: std::collections::BTreeMap<&str, usize> = before
                .iter()
                .zip(&file.water)
                .filter(|(a, b)| a != b)
                .fold(Default::default(), |mut m, (a, _)| {
                    *m.entry(kind_name(*a)).or_default() += 1;
                    m
                });
            Ok(Some(json!({"patches": n, "were": was})))
        },
    )?;
    out["water"] = json!({"x": w.x, "z": w.z, "radius": w.radius, "kind": what});
    out["patches_changed"] = json!(patches);
    Ok(out)
}

// ---- layers -------------------------------------------------------------------------------------------------

fn alpha(t: u32) -> u32 {
    t >> 24
}

fn patch_of(tx: usize, tz: usize) -> usize {
    (tz / 7).min(15) * 16 + (tx / 7).min(15)
}

fn enabled(l: &LandLayer, patch: usize) -> bool {
    l.patch_enable.get(patch).is_some_and(|e| *e != 0)
}

/// What each layer of a land holds: patches enabled, texels it covers, texels where it is the one on top (as the
/// renderer draws: the first enabled layer of a patch draws in full, later ones by their alpha).
pub fn layer_stats(layers: &[LandLayer]) -> Vec<Value> {
    let n = layers.len();
    let mut covers = vec![0usize; n];
    let mut top = vec![0usize; n];
    let mut alpha_sum = vec![0u64; n];
    for tz in 0..=PAINT_TEXELS {
        for tx in 0..=PAINT_TEXELS {
            let p = patch_of(tx, tz);
            let i = tz * 128 + tx;
            let first = layers.iter().position(|l| enabled(l, p));
            let mut shown = None;
            for (k, l) in layers.iter().enumerate() {
                if !enabled(l, p) {
                    continue;
                }
                let a = if Some(k) == first {
                    255
                } else {
                    l.light_map.get(i).map_or(0, |t| alpha(*t))
                };
                if a > 0 {
                    covers[k] += 1;
                    alpha_sum[k] += u64::from(a);
                    shown = Some(k);
                }
            }
            if let Some(k) = shown {
                top[k] += 1;
            }
        }
    }
    let total = (PAINT_TEXELS + 1) * (PAINT_TEXELS + 1);
    layers
        .iter()
        .enumerate()
        .map(|(k, l)| {
            json!({
                "index": k,
                "texture": l.texture_id,
                "patches": l.patch_enable.iter().filter(|e| **e != 0).count(),
                "covers": covers[k],
                "on_top": top[k],
                "on_top_pct": (top[k] as f64 * 1000.0 / total as f64).round() / 10.0,
                "mean_alpha": if covers[k] == 0 { 0 } else { alpha_sum[k] / covers[k] as u64 },
            })
        })
        .collect()
}

/// The layers of land `(lx, lz)` of `world`.
pub fn land_layers(t: &WorldTools, profile: &str, world: &str, land: (u16, u16)) -> Result<Value> {
    let mut found = None;
    // a read through the shared walk (nothing changes, nothing is written)
    rewrite_lands(
        t,
        profile,
        world,
        &Lands::These(vec![land]),
        Part::Layers,
        "",
        false,
        |file, _| {
            let Layers::Loaded(layers) = &file.layers else {
                bail!("the layers were not loaded");
            };
            found = Some(layer_stats(layers));
            Ok(None)
        },
    )?;
    let layers = found.ok_or_else(|| anyhow!("land ({}, {}) has no file", land.0, land.1))?;
    Ok(json!({
        "world": world,
        "land": [land.0, land.1],
        "note": "file order: later layers draw over earlier ones; texels 0..112 per side (113 x 113 = 12769)",
        "layers": layers,
    }))
}

/// Deletes layer `index` of land `(lx, lz)` (a dry run unless `save`). Refused when it is the land's only layer or
/// when a patch would be left with no enabled layer (a hole in the ground).
pub fn land_layer_delete(
    t: &WorldTools,
    profile: &str,
    world: &str,
    land: (u16, u16),
    index: usize,
    save: bool,
) -> Result<Value> {
    rewrite_lands(
        t,
        profile,
        world,
        &Lands::These(vec![land]),
        Part::Layers,
        &format!("delete layer {index} of land {}-{}", land.0, land.1),
        save,
        |file, _| {
            let Layers::Loaded(layers) = &mut file.layers else {
                bail!("the layers were not loaded");
            };
            if index >= layers.len() {
                bail!(
                    "the land has {} layers (0 to {})",
                    layers.len(),
                    layers.len().saturating_sub(1)
                );
            }
            if layers.len() == 1 {
                bail!("layer {index} is the land's only layer: the ground would be a hole");
            }
            let before = layer_stats(layers);
            let gone = layers.remove(index);
            let holes = (0..256)
                .filter(|&p| !layers.iter().any(|l| enabled(l, p)))
                .count();
            if holes > 0 {
                bail!(
                    "deleting layer {index} (texture {}) leaves {holes} patches with no enabled layer: they would be holes in the ground",
                    gone.texture_id
                );
            }
            Ok(Some(json!({
                "deleted": before.get(index).cloned().unwrap_or(Value::Null),
                "layers_left": layers.len(),
                "note": if index == 0 { "the new bottom layer draws in full in every patch it enables" } else { "the layers under it show where it was" },
            })))
        },
    )
}
