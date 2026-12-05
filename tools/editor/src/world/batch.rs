//! Many static object edits as one step (`objects_batch`; multi-select, copy / paste and duplicate on the page):
//! moves, turns and scales, deletes and new objects, every one addressed by its land and ordinal **as they are before
//! the batch**, so the caller never has to follow the ordinals that shift under deletes.
//!
//! Per land file and table: the edited records that stay on their land are patched in place (their offsets from the
//! original table), the deleted ones and the ones that move to another land are removed from the back, then the new
//! ones and the ones moving in are appended. Every touched land is parsed again and must hold exactly the expected
//! table, its other table, heights, water and layers unchanged. All files are saved as one undo step.

use super::WorldTools;
use super::edit::tilt_value;
use super::place::{LandFileAt, find_model, kind_of, load_land, parse_land, record_json, table_of};
use super::query::top_height;
use anyhow::{Result, anyhow, bail};
use flyff_common::defs::define::OT_SFX;
use flyff_formats::lnd::LandView;
use flyff_formats::objects::{OLD_MPU, ObjBase, ObjExt, ObjRecord};
use flyff_formats::writer::{
    LndTable, lnd_append_record, lnd_object_offsets, lnd_remove_record, patch_record_placement,
    patch_record_tilt,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// At most this many operations per batch.
pub const MAX_OPS: usize = 500;

fn f32s<const N: usize>(v: Option<&Value>, what: &str) -> Result<Option<[f32; N]>> {
    let Some(v) = v else { return Ok(None) };
    let a: Vec<f32> = v
        .as_array()
        .ok_or_else(|| anyhow!("{what}: give an array of {N} numbers"))?
        .iter()
        .map(|x| x.as_f64().map(|f| f as f32))
        .collect::<Option<_>>()
        .ok_or_else(|| anyhow!("{what}: give an array of {N} numbers"))?;
    let arr: [f32; N] = a
        .try_into()
        .map_err(|_| anyhow!("{what}: give an array of {N} numbers"))?;
    if arr.iter().any(|x| !x.is_finite()) {
        bail!("{what}: {arr:?} is not a number");
    }
    Ok(Some(arr))
}

fn land_of(v: &Value) -> Result<(u16, u16)> {
    let a = v
        .get("land")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("`land` [x, z] is required"))?;
    let n = |i: usize| -> Result<u16> {
        a.get(i)
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| anyhow!("`land` [x, z]: whole numbers"))
    };
    Ok((n(0)?, n(1)?))
}

/// One touched land table: its file, the original records, the planned edits.
struct Table {
    lf: LandFileAt,
    table: LndTable,
    original: Vec<ObjRecord>,
    /// ordinal -> the record after an in-place edit.
    edits: BTreeMap<usize, ObjRecord>,
    /// ordinals that leave this table (deleted or moved to another land).
    removed: BTreeSet<usize>,
    /// records appended at the end (new or moved in).
    appended: Vec<ObjRecord>,
}

/// Applies `ops` to `world` (a dry run unless `save`). Each op: `{"op": "edit", "land": [x, z], "ordinal": n,
/// "kind"?, "pos"?: [x, y, z], "angle"?, "pitch"?, "roll"?, "scale"?: [x, y, z]}`, `{"op": "delete", "land",
/// "ordinal", "kind"?}` or `{"op": "add", "kind"?, "model", "x", "z", "y"?, "on_top"?, "angle"?, "pitch"?, "roll"?,
/// "scale"?}`.
pub fn objects_batch(
    t: &WorldTools,
    profile: &str,
    world: &str,
    ops: &[Value],
    save: bool,
) -> Result<Value> {
    if ops.is_empty() {
        bail!("no operations");
    }
    if ops.len() > MAX_OPS {
        bail!("{} operations: at most {MAX_OPS} per batch", ops.len());
    }
    let pd = t.profile(profile)?;
    let (key, _) = pd.folder_key(world)?;
    let folder = pd.folder(world)?;
    let c = &folder.collision;
    let mpu = c.mpu as f32;
    let span = 128.0 * mpu;
    let (ww, wh) = (c.lands_w as f32 * span, c.lands_h as f32 * span);
    let mut tables: BTreeMap<(u16, u16, bool), Table> = BTreeMap::new();
    let open = |tables: &mut BTreeMap<(u16, u16, bool), Table>,
                land: (u16, u16),
                table: LndTable|
     -> Result<()> {
        let k = (land.0, land.1, table == LndTable::Sfx);
        if let std::collections::btree_map::Entry::Vacant(e) = tables.entry(k) {
            let lf = load_land(&pd, &key, land)?;
            let original = table_of(&lf.file, table);
            e.insert(Table {
                lf,
                table,
                original,
                edits: BTreeMap::new(),
                removed: BTreeSet::new(),
                appended: Vec::new(),
            });
        }
        Ok(())
    };
    let land_at = |x: f32, z: f32| -> Result<(u16, u16)> {
        if x < 0.0 || z < 0.0 || x >= ww || z >= wh {
            bail!("position [{x}, {z}] is outside the world (0..{ww} x 0..{wh})");
        }
        Ok(((x / span).floor() as u16, (z / span).floor() as u16))
    };
    let mut touched: BTreeSet<(u16, u16, bool, usize)> = BTreeSet::new();
    let (mut n_edit, mut n_delete, mut n_add, mut n_moved) = (0usize, 0usize, 0usize, 0usize);
    let mut warnings = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let what = op.get("op").and_then(Value::as_str).unwrap_or("");
        let kind = op.get("kind").and_then(Value::as_str).unwrap_or("object");
        let (ty, table) = kind_of(kind).map_err(|e| anyhow!("op {i}: {e}"))?;
        let ctx = |e: anyhow::Error| anyhow!("op {i} ({what}): {e}");
        match what {
            "edit" | "delete" => {
                let land = land_of(op).map_err(ctx)?;
                let ordinal = op
                    .get("ordinal")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| ctx(anyhow!("`ordinal` is required")))?;
                open(&mut tables, land, table).map_err(ctx)?;
                let tk = (land.0, land.1, table == LndTable::Sfx);
                if !touched.insert((land.0, land.1, table == LndTable::Sfx, ordinal)) {
                    bail!("op {i}: {kind} {ordinal} of land {land:?} is named twice in this batch");
                }
                let tb = tables.get_mut(&tk).ok_or_else(|| anyhow!("land table"))?;
                let Some(old) = tb.original.get(ordinal).cloned() else {
                    bail!(
                        "op {i}: no {kind} {ordinal} on land {land:?} (it has {})",
                        tb.original.len()
                    );
                };
                if what == "delete" {
                    tb.removed.insert(ordinal);
                    n_delete += 1;
                    continue;
                }
                let pos = f32s::<3>(op.get("pos"), "pos").map_err(ctx)?;
                let angle = op.get("angle").and_then(Value::as_f64).map(|a| a as f32);
                let pitch = op.get("pitch").and_then(Value::as_f64).map(|a| a as f32);
                let roll = op.get("roll").and_then(Value::as_f64).map(|a| a as f32);
                let scale = f32s::<3>(op.get("scale"), "scale").map_err(ctx)?;
                if pos.is_none()
                    && angle.is_none()
                    && pitch.is_none()
                    && roll.is_none()
                    && scale.is_none()
                {
                    bail!("op {i}: nothing to change: give pos, angle, pitch, roll or scale");
                }
                let mut rec = old.clone();
                if let Some(v) = pitch {
                    rec.base.axis[0] = tilt_value("pitch", v, &mut warnings).map_err(ctx)?;
                }
                if let Some(v) = roll {
                    rec.base.axis[2] = tilt_value("roll", v, &mut warnings).map_err(ctx)?;
                }
                if let Some(a) = angle {
                    if !a.is_finite() {
                        bail!("op {i}: angle {a} is not a number");
                    }
                    rec.base.angle = a.rem_euclid(360.0);
                }
                if let Some(s) = scale {
                    if s.iter().any(|v| *v <= 0.0) {
                        bail!("op {i}: scale {s:?}: every axis must be above 0");
                    }
                    rec.base.scale = s;
                }
                let dest = match pos {
                    Some(p) => land_at(p[0], p[2]).map_err(ctx)?,
                    None => land,
                };
                if let Some(p) = pos {
                    let origin = [f32::from(dest.0) * span, f32::from(dest.1) * span];
                    rec.base.pos_stored = [
                        (p[0] - origin[0]) / OLD_MPU,
                        p[1],
                        (p[2] - origin[1]) / OLD_MPU,
                    ];
                }
                n_edit += 1;
                if dest == land {
                    tb.edits.insert(ordinal, rec);
                } else {
                    tb.removed.insert(ordinal);
                    open(&mut tables, dest, table).map_err(ctx)?;
                    let dk = (dest.0, dest.1, table == LndTable::Sfx);
                    tables
                        .get_mut(&dk)
                        .ok_or_else(|| anyhow!("land table"))?
                        .appended
                        .push(rec);
                    n_moved += 1;
                }
            }
            "add" => {
                let model = match op.get("model") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Number(n)) => n.to_string(),
                    _ => bail!("op {i}: `model` (index or name) is required"),
                };
                let (index, _, model_scale) = find_model(&pd, ty, &model).map_err(ctx)?;
                let x = op.get("x").and_then(Value::as_f64).map(|v| v as f32);
                let z = op.get("z").and_then(Value::as_f64).map(|v| v as f32);
                let (Some(x), Some(z)) = (x, z) else {
                    bail!("op {i}: `x` and `z` are required");
                };
                let land = land_at(x, z).map_err(ctx)?;
                let y = match op.get("y").and_then(Value::as_f64) {
                    Some(y) => y as f32,
                    None if op.get("on_top").and_then(Value::as_bool) == Some(true) => {
                        top_height(c, x, z)
                    }
                    None => c.land_height(x, z),
                };
                let angle = op.get("angle").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let mut axis = [0.0f32; 3];
                if let Some(v) = op.get("pitch").and_then(Value::as_f64) {
                    axis[0] = tilt_value("pitch", v as f32, &mut warnings).map_err(ctx)?;
                }
                if let Some(v) = op.get("roll").and_then(Value::as_f64) {
                    axis[2] = tilt_value("roll", v as f32, &mut warnings).map_err(ctx)?;
                }
                let scale = f32s::<3>(op.get("scale"), "scale")
                    .map_err(ctx)?
                    .unwrap_or([model_scale; 3]);
                if scale.iter().any(|v| *v <= 0.0) || !angle.is_finite() || !y.is_finite() {
                    bail!("op {i}: scale {scale:?}, angle {angle} or y {y} is out of range");
                }
                let origin = [f32::from(land.0) * span, f32::from(land.1) * span];
                let rec = ObjRecord {
                    obj_type: ty,
                    base: ObjBase {
                        angle: angle.rem_euclid(360.0),
                        axis,
                        pos_stored: [(x - origin[0]) / OLD_MPU, y, (z - origin[1]) / OLD_MPU],
                        scale,
                        type_dup: ty,
                        index,
                        motion: u32::MAX,
                        ai_interface: 0,
                        ai2: 0,
                    },
                    ext: ObjExt::None,
                };
                open(&mut tables, land, table).map_err(ctx)?;
                let lk = (land.0, land.1, table == LndTable::Sfx);
                tables
                    .get_mut(&lk)
                    .ok_or_else(|| anyhow!("land table"))?
                    .appended
                    .push(rec);
                n_add += 1;
            }
            w => bail!("op {i}: unknown op {w:?}: edit, delete or add"),
        }
    }
    drop(folder);

    // Write each land file: in-place patches, removals from the back, appends; then the check.
    let mut files: BTreeMap<String, (Vec<u8>, LandFileAt)> = BTreeMap::new();
    for tb in tables.values() {
        // a land file with both tables touched is written once: take the bytes the other table left
        let start = files
            .get(&tb.lf.path)
            .map_or_else(|| tb.lf.bytes.clone(), |(b, _)| b.clone());
        let mut bytes = start;
        let view = LandView::parse(&bytes).map_err(|e| anyhow!("{}: {e}", tb.lf.path))?;
        let table_at = match tb.table {
            LndTable::Objects => view.objects_offset(),
            LndTable::Sfx => view.sfx_offset().unwrap_or(0),
        };
        let current = table_of(&parse_land(&bytes)?, tb.table);
        if current != tb.original {
            bail!(
                "internal check failed: {} changed while planning (nothing written)",
                tb.lf.path
            );
        }
        let offsets = lnd_object_offsets(&tb.original, table_at)
            .map_err(|e| anyhow!("{}: {e}", tb.lf.path))?;
        for (&ord, rec) in &tb.edits {
            let old = &tb.original[ord];
            bytes = patch_record_placement(
                &bytes,
                offsets[ord],
                (rec.base.angle != old.base.angle).then_some(rec.base.angle),
                (rec.base.pos_stored != old.base.pos_stored).then_some(rec.base.pos_stored),
                (rec.base.scale != old.base.scale).then_some(rec.base.scale),
            )
            .and_then(|b| {
                patch_record_tilt(
                    &b,
                    offsets[ord],
                    (rec.base.axis[0] != old.base.axis[0]).then_some(rec.base.axis[0]),
                    (rec.base.axis[2] != old.base.axis[2]).then_some(rec.base.axis[2]),
                )
            })
            .map_err(|e| anyhow!("{}: {e}", tb.lf.path))?;
        }
        for &ord in tb.removed.iter().rev() {
            bytes = lnd_remove_record(&bytes, tb.table, ord)
                .map_err(|e| anyhow!("{}: {e}", tb.lf.path))?;
        }
        for rec in &tb.appended {
            bytes = lnd_append_record(&bytes, tb.table, rec)
                .map_err(|e| anyhow!("{}: {e}", tb.lf.path))?
                .0;
        }
        let want: Vec<ObjRecord> = tb
            .original
            .iter()
            .enumerate()
            .filter(|(i, _)| !tb.removed.contains(i))
            .map(|(i, r)| tb.edits.get(&i).cloned().unwrap_or_else(|| r.clone()))
            .chain(tb.appended.iter().cloned())
            .collect();
        let after = parse_land(&bytes).map_err(|e| {
            anyhow!(
                "internal check failed: {} does not parse: {e} (nothing written)",
                tb.lf.path
            )
        })?;
        let old = &tb.lf.file;
        if after.heights != old.heights
            || after.water != old.water
            || after.layers != old.layers
            || table_of(&after, tb.table) != want
        {
            bail!(
                "internal check failed: {} does not parse back to the batch (nothing written)",
                tb.lf.path
            );
        }
        let path = tb.lf.path.clone();
        let lf = LandFileAt {
            path: tb.lf.path.clone(),
            bytes: tb.lf.bytes.clone(),
            file: tb.lf.file.clone(),
            pl: tb.lf.pl,
        };
        files.insert(path, (bytes, lf));
    }
    // the other table of each land: unchanged unless the batch touched it
    for (path, (bytes, lf)) in &files {
        let after = parse_land(bytes)?;
        for table in [LndTable::Objects, LndTable::Sfx] {
            let k = (
                lf.pl.land_x as u16,
                lf.pl.land_z as u16,
                table == LndTable::Sfx,
            );
            if !tables.contains_key(&k) && table_of(&after, table) != table_of(&lf.file, table) {
                bail!(
                    "internal check failed: {path}: an untouched table changed (nothing written)"
                );
            }
        }
    }

    let added: Vec<Value> = tables
        .values()
        .flat_map(|tb| {
            let kept = tb.original.len() - tb.removed.len();
            tb.appended.iter().enumerate().map(move |(i, r)| {
                json!({
                    "land": [tb.lf.pl.land_x, tb.lf.pl.land_z],
                    "ordinal": kept + i,
                    "kind": if r.obj_type == OT_SFX { "sfx" } else { "object" },
                    "record": r.base.index,
                })
            })
        })
        .collect();
    let added_named: Vec<Value> = tables
        .values()
        .flat_map(|tb| tb.appended.iter().map(|r| record_json(&pd, r, &tb.lf.pl)))
        .collect();
    if n_moved > 0 {
        warnings.push(format!(
            "{n_moved} object(s) moved to another land: they get new ordinals there (see `new_records`)"
        ));
    }
    let mut out = json!({
        "profile": pd.paths.name,
        "world": key,
        "edited": n_edit,
        "deleted": n_delete,
        "added": n_add,
        "moved_land": n_moved,
        "files": files.keys().collect::<Vec<_>>(),
        "new_records": added.iter().zip(&added_named).map(|(a, n)| {
            let mut a = a.clone();
            a["model"] = n["model"].clone();
            a["pos"] = n["pos"].clone();
            a
        }).collect::<Vec<_>>(),
        "warnings": warnings,
        "note_ordinals": "ordinals after a deleted or moved object on its land move down; new and moved-in records are at the end of their land's table",
    });
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let label = format!("objects: {n_edit} edited, {n_delete} deleted, {n_add} added");
    let list: Vec<(String, Vec<u8>)> = files.into_iter().map(|(p, (b, _))| (p, b)).collect();
    let reps = layer.save_group(&pd.vfs, &label, &list)?;
    let pname = pd.paths.name.clone();
    drop(pd);
    t.forget(&pname);
    out["saved"] = json!({
        "files": reps.iter().map(|r| r.file.display().to_string()).collect::<Vec<_>>(),
        "note": "one undo step; restart the game server to see it in game (collision included)",
    });
    Ok(out)
}
