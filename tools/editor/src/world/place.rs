//! Placing and deleting static objects (round 2 of the world editor feature plan, `notes/editor-tools.md`): the
//! model catalog (`models`), `object_add` (a new `OT_OBJ` or `OT_SFX` record appended to its land's table) and
//! `object_delete`. The land file is spliced (`flyff_formats::writer::lnd_append_record` /
//! `lnd_remove_record`): the other records, the heights and the layers keep their bytes, and the result is parsed
//! again and must hold exactly the asked change, else nothing is written.
//!
//! A new record is what ATools' `CObjectCreateCommand` writes: the model's index, yaw, the position (y on the
//! ground unless given), the model's own scale (`ModelProp.scale`) unless a scale is given; the other base words as
//! every record of the data has them (pitch and roll 0, `type_dup` = the type, motion `0xFFFFFFFF`, AI 0).

use super::WorldTools;
use super::query::top_height;
use anyhow::{Result, anyhow, bail};
use flyff_common::defs::define::{OT_OBJ, OT_SFX};
use flyff_formats::lnd::{LandFile, LandOptions, LandView, LayerMode};
use flyff_formats::objects::{OLD_MPU, ObjBase, ObjExt, ObjRecord, Placement};
use flyff_formats::writer::{LndTable, lnd_append_record, lnd_remove_record};
use serde_json::{Value, json};

/// The object kinds a land holds, by name: `object` (`OT_OBJ`, the `nObj` table) and `sfx` (`OT_SFX`, `nSfx`).
pub fn kind_of(name: &str) -> Result<(u32, LndTable)> {
    match name.trim().to_ascii_lowercase().as_str() {
        "" | "object" | "obj" => Ok((OT_OBJ, LndTable::Objects)),
        "sfx" | "effect" => Ok((OT_SFX, LndTable::Sfx)),
        k => bail!("kind {k:?}: use object or sfx"),
    }
}

/// `models`: the model catalog of one kind (`mdlObj.inc`): index, name, the folders it is filed under, the default
/// scale and the model file. `query` keeps the entries whose name or folder contains it; `limit` cuts the list.
pub fn models(
    t: &WorldTools,
    profile: &str,
    kind: &str,
    query: Option<&str>,
    limit: usize,
) -> Result<Value> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "npc" => return npc_catalog(t, profile, query, limit),
        "monster" | "mover" => return monster_catalog(t, profile, query, limit),
        "ctrl" => return ctrl_catalog(t, profile, query, limit),
        "item" => return item_catalog(t, profile, query, limit),
        _ => {}
    }
    let (ty, _) = kind_of(kind)?;
    let pd = t.profile(profile)?;
    let q = query
        .map(|q| q.trim().to_ascii_lowercase())
        .filter(|q| !q.is_empty());
    let mut list = Vec::new();
    let mut total = 0usize;
    if let Some(table) = pd.game.models.by_type.get(&ty) {
        for e in table.values() {
            if let Some(q) = &q {
                let hit = e.name.to_ascii_lowercase().contains(q.as_str())
                    || e.folder_path
                        .iter()
                        .any(|f| f.to_ascii_lowercase().contains(q.as_str()));
                if !hit {
                    continue;
                }
            }
            total += 1;
            if list.len() < limit {
                list.push(json!({
                    "index": e.index,
                    "name": e.name,
                    "folder": e.folder_path,
                    "scale": e.scale,
                    "file": pd.game.models.model_file(ty, e.index),
                }));
            }
        }
    }
    let mut out = json!({
        "profile": pd.paths.name,
        "kind": if ty == OT_SFX { "sfx" } else { "object" },
        "total": total,
        "models": list,
    });
    if total > limit {
        out["cut_at"] = json!(limit);
    }
    Ok(out)
}

/// A model of type `ty` named by its index (`"123"`) or its name (case-insensitive).
pub(super) fn find_model(
    pd: &super::ProfileData,
    ty: u32,
    model: &str,
) -> Result<(u32, String, f32)> {
    let m = model.trim();
    let table = pd
        .game
        .models
        .by_type
        .get(&ty)
        .ok_or_else(|| anyhow!("no models of type {ty}"))?;
    let e = match m.parse::<u32>() {
        Ok(i) => table.get(i),
        Err(_) => table.values().find(|e| e.name.eq_ignore_ascii_case(m)),
    }
    .ok_or_else(|| {
        anyhow!(
            "no {} model {m:?}: look it up with models",
            if ty == OT_SFX { "sfx" } else { "object" }
        )
    })?;
    Ok((e.index, e.name.clone(), e.scale))
}

/// What `object_add` places.
#[derive(Clone, Debug)]
pub struct ObjectAdd {
    /// `object` or `sfx`.
    pub kind: String,
    /// The model's index or name.
    pub model: String,
    /// World x, z; y on the ground (the top surface, objects included, when `on_top`) unless given.
    pub pos: [f32; 2],
    pub y: Option<f32>,
    pub on_top: bool,
    /// Yaw in degrees.
    pub angle: f32,
    /// The scale; `None` = the model's own scale.
    pub scale: Option<[f32; 3]>,
}

pub(super) struct LandFileAt {
    pub(super) path: String,
    pub(super) bytes: Vec<u8>,
    pub(super) file: LandFile,
    pub(super) pl: Placement,
}

pub(super) fn load_land(
    pd: &super::ProfileData,
    key: &str,
    land: (u16, u16),
) -> Result<LandFileAt> {
    use flyff_assets::build::collision as coll;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {} has no editor layer", pd.paths.name))?;
    let dims = coll::world_dims(&pd.game, key).map_err(|e| anyhow!("{e}"))?;
    if land.0 >= dims.lands_w || land.1 >= dims.lands_h {
        bail!(
            "land {land:?} is outside the world ({} x {} lands)",
            dims.lands_w,
            dims.lands_h
        );
    }
    let path = coll::lnd_path(key, land.0, land.1);
    let bytes = layer.read(&pd.vfs, &path)?.ok_or_else(|| {
        anyhow!("{path} does not exist (a land without a file has no ground to place on)")
    })?;
    let file = parse_land(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
    Ok(LandFileAt {
        path,
        bytes,
        file,
        pl: Placement {
            land_x: i32::from(land.0),
            land_z: i32::from(land.1),
            mpu: u32::from(dims.mpu),
        },
    })
}

pub(super) fn parse_land(bytes: &[u8]) -> Result<LandFile> {
    let view = LandView::parse(bytes).map_err(|e| anyhow!("{e}"))?;
    view.to_owned_with(&LandOptions {
        layers: LayerMode::Skip,
    })
    .map_err(|e| anyhow!("{e}"))
}

pub(super) fn table_of(f: &LandFile, table: LndTable) -> Vec<ObjRecord> {
    match table {
        LndTable::Objects => f.objects.clone(),
        LndTable::Sfx => f.sfx.clone().unwrap_or_default(),
    }
}

/// The check after a splice: same heights, water and layer count, the other table unchanged, this table `want`.
fn check_splice(
    old: &LandFile,
    new_bytes: &[u8],
    table: LndTable,
    want: &[ObjRecord],
) -> Result<()> {
    let after = parse_land(new_bytes).map_err(|e| {
        anyhow!("internal check failed: the spliced land does not parse: {e} (nothing written)")
    })?;
    let other = match table {
        LndTable::Objects => LndTable::Sfx,
        LndTable::Sfx => LndTable::Objects,
    };
    let other_same = match other {
        LndTable::Objects => after.objects == old.objects,
        // a land without the sfx section may gain an empty one only by an sfx add (then `table` is Sfx)
        LndTable::Sfx => after.sfx == old.sfx,
    };
    let ok = after.heights == old.heights
        && after.water == old.water
        && after.layers == old.layers
        && after.version == old.version
        && other_same
        && table_of(&after, table) == want;
    if !ok {
        bail!(
            "internal check failed: the spliced land does not parse back to the edit (nothing written)"
        );
    }
    Ok(())
}

pub(super) fn record_json(pd: &super::ProfileData, r: &ObjRecord, pl: &Placement) -> Value {
    json!({
        "model": pd.object_name(r.obj_type, r.base.index),
        "index": r.base.index,
        "pos": r.base.absolute_position(Some(pl)),
        "angle": r.base.angle,
        "pitch": r.base.axis[0],
        "roll": r.base.axis[2],
        "scale": r.base.scale,
    })
}

fn finish(
    t: &WorldTools,
    pd: std::sync::Arc<super::ProfileData>,
    mut out: Value,
    label: String,
    path: String,
    new_bytes: Vec<u8>,
    save: bool,
) -> Result<Value> {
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
        .ok_or_else(|| anyhow!("no editor layer"))?;
    let rep = layer
        .save_group(&pd.vfs, &label, &[(path, new_bytes)])?
        .remove(0);
    let pname = pd.paths.name.clone();
    drop(pd);
    t.forget(&pname);
    out["saved"] = json!({
        "file": rep.file.display().to_string(),
        "snapshot": rep.snapshot.map(|p| p.display().to_string()),
        "first_edit": rep.first_edit,
        "base_warning": rep.base_warning,
        "note": "restart the game server to see it in game (collision included)",
    });
    Ok(out)
}

/// Places a new static object or sfx: appended to the table of the land under `pos`, so its `ordinal` is that
/// table's old length. Without `save` it is a dry run.
pub fn object_add(
    t: &WorldTools,
    profile: &str,
    world: &str,
    add: &ObjectAdd,
    save: bool,
) -> Result<Value> {
    let (ty, table) = kind_of(&add.kind)?;
    let pd = t.profile(profile)?;
    let (key, _) = pd.folder_key(world)?;
    let (index, name, model_scale) = find_model(&pd, ty, &add.model)?;
    let [x, z] = add.pos;
    if !x.is_finite() || !z.is_finite() || !add.angle.is_finite() {
        bail!(
            "position {:?} or angle {} is not a number",
            add.pos,
            add.angle
        );
    }
    let folder = pd.folder(world)?;
    let c = &folder.collision;
    let mpu = c.mpu as f32;
    let span = 128.0 * mpu;
    let (w, h) = (c.lands_w as f32 * span, c.lands_h as f32 * span);
    if x < 0.0 || z < 0.0 || x >= w || z >= h {
        bail!("position [{x}, {z}] is outside the world (0..{w} x 0..{h})");
    }
    let land = ((x / span).floor() as u16, (z / span).floor() as u16);
    let y = match add.y {
        Some(y) if !y.is_finite() => bail!("y {y} is not a number"),
        Some(y) => y,
        None if add.on_top => top_height(c, x, z),
        None => c.land_height(x, z),
    };
    let scale = add.scale.unwrap_or([model_scale; 3]);
    if scale.iter().any(|v| !v.is_finite() || *v <= 0.0) {
        bail!("scale {scale:?}: every axis must be above 0");
    }
    let mut warnings = Vec::new();
    if scale.iter().any(|v| *v > 20.0 * model_scale.max(0.01)) {
        warnings.push(format!(
            "scale {scale:?}: more than 20 times the model's size"
        ));
    }
    drop(folder);
    let lf = load_land(&pd, &key, land)?;
    let origin = [f32::from(land.0) * span, f32::from(land.1) * span];
    let rec = ObjRecord {
        obj_type: ty,
        base: ObjBase {
            angle: add.angle.rem_euclid(360.0),
            axis: [0.0; 3],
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
    let (new_bytes, ordinal) =
        lnd_append_record(&lf.bytes, table, &rec).map_err(|e| anyhow!("{}: {e}", lf.path))?;
    let mut want = table_of(&lf.file, table);
    want.push(rec.clone());
    check_splice(&lf.file, &new_bytes, table, &want)?;
    let out = json!({
        "profile": pd.paths.name,
        "world": key,
        "file": lf.path,
        "kind": if ty == OT_SFX { "sfx" } else { "object" },
        "land": [land.0, land.1],
        "ordinal": ordinal,
        "added": record_json(&pd, &rec, &lf.pl),
        "warnings": warnings,
    });
    let label = format!("add {name} (land {}-{} #{ordinal})", land.0, land.1);
    finish(t, pd, out, label, lf.path, new_bytes, save)
}

/// Deletes static object (or sfx, `kind`) `ordinal` of `land`. The records after it move down by one. Without
/// `save` it is a dry run.
pub fn object_delete(
    t: &WorldTools,
    profile: &str,
    world: &str,
    land: (u16, u16),
    ordinal: usize,
    kind: &str,
    save: bool,
) -> Result<Value> {
    let (_, table) = kind_of(kind)?;
    let pd = t.profile(profile)?;
    let (key, _) = pd.folder_key(world)?;
    let lf = load_land(&pd, &key, land)?;
    let mut want = table_of(&lf.file, table);
    if ordinal >= want.len() {
        bail!(
            "no {kind} {ordinal} on land {land:?} (it has {}): take it from point or area",
            want.len()
        );
    }
    let gone = want.remove(ordinal);
    let new_bytes =
        lnd_remove_record(&lf.bytes, table, ordinal).map_err(|e| anyhow!("{}: {e}", lf.path))?;
    check_splice(&lf.file, &new_bytes, table, &want)?;
    let out = json!({
        "profile": pd.paths.name,
        "world": key,
        "file": lf.path,
        "kind": if table == LndTable::Sfx { "sfx" } else { "object" },
        "land": [land.0, land.1],
        "ordinal": ordinal,
        "deleted": record_json(&pd, &gone, &lf.pl),
        "note_ordinals": "the objects after it on this land move down by one ordinal",
    });
    let label = format!(
        "delete {} (land {}-{} #{ordinal})",
        out["deleted"]["model"].as_str().unwrap_or(""),
        land.0,
        land.1
    );
    finish(t, pd, out, label, lf.path, new_bytes, save)
}

fn catalog_out(profile: &str, kind: &str, list: Vec<Value>, limit: usize) -> Value {
    let total = list.len();
    let mut out = json!({
        "profile": profile,
        "kind": kind,
        "total": total,
        "models": list.into_iter().take(limit).collect::<Vec<_>>(),
    });
    if total > limit {
        out["cut_at"] = json!(limit);
    }
    out
}

fn hit(q: Option<&String>, fields: &[&str]) -> bool {
    q.is_none_or(|q| {
        fields
            .iter()
            .any(|f| f.to_ascii_lowercase().contains(q.as_str()))
    })
}

/// `models` kind npc: the `character.inc` NPCs (what `npc_add` takes as `key`), filed under their key's prefix
/// (`MaFl` of `MaFl_Juria`).
fn npc_catalog(t: &WorldTools, profile: &str, query: Option<&str>, limit: usize) -> Result<Value> {
    let pd = t.profile(profile)?;
    let q = query
        .map(|q| q.trim().to_ascii_lowercase())
        .filter(|q| !q.is_empty());
    let list = pd
        .game
        .npcs
        .iter()
        .enumerate()
        .filter(|(_, n)| hit(q.as_ref(), &[&n.key, &n.name]))
        .map(|(i, n)| {
            let prefix = n.key.split('_').next().unwrap_or("").to_owned();
            json!({
                "index": i,
                "key": n.key,
                "name": if n.name.trim().is_empty() { n.key.clone() } else { n.name.clone() },
                "folder": [prefix],
                "scale": 1.0,
                "file": n.dialog_file,
            })
        })
        .collect();
    Ok(catalog_out(&pd.paths.name, "npc", list, limit))
}

/// `models` kind monster: the movers some respawn of the profile spawns, filed by level (`lv 1-9` ...), then
/// the other movers under `other movers`. What `respawn_add` takes as `what`.
fn monster_catalog(
    t: &WorldTools,
    profile: &str,
    query: Option<&str>,
    limit: usize,
) -> Result<Value> {
    use std::collections::BTreeSet;
    let pd = t.profile(profile)?;
    let q = query
        .map(|q| q.trim().to_ascii_lowercase())
        .filter(|q| !q.is_empty());
    let spawned: BTreeSet<u32> = pd
        .game
        .worlds
        .folders
        .values()
        .flat_map(|f| f.respawns.iter())
        .filter(|r| r.obj_type == flyff_common::defs::define::OT_MOVER)
        .map(|r| r.index)
        .collect();
    let list = pd
        .game
        .movers
        .iter()
        .filter(|(_, m)| !m.name.trim().is_empty())
        .filter(|(_, m)| hit(q.as_ref(), &[&m.name]))
        .map(|(i, m)| {
            // a few movers carry a level of -1 (u32::MAX): they go with the others
            let level = i32::try_from(m.level).ok().filter(|l| *l >= 0);
            let folder = if let Some(l) = level.filter(|_| spawned.contains(&i)) {
                let lo = l / 10 * 10;
                format!("lv {}-{}", lo.max(1), lo + 9)
            } else {
                "other movers".to_owned()
            };
            json!({
                "index": i,
                "name": m.name,
                "level": level,
                "folder": [folder],
                "scale": 1.0,
                "file": null,
            })
        })
        .collect();
    Ok(catalog_out(&pd.paths.name, "monster", list, limit))
}

/// `models` kind ctrl: the ctrls of `propCtrl.txt` (what `npc_add` takes as `ctrl`: chests, doors, triggers),
/// filed under their `CK1_*` kind, with the model file of `mdlDyna.inc` (a ctrl without one is left out: the game
/// could not draw it).
fn ctrl_catalog(t: &WorldTools, profile: &str, query: Option<&str>, limit: usize) -> Result<Value> {
    use flyff_common::defs::define::OT_CTRL;
    let pd = t.profile(profile)?;
    let q = query
        .map(|q| q.trim().to_ascii_lowercase())
        .filter(|q| !q.is_empty());
    let list = pd
        .game
        .ctrls
        .iter()
        .filter(|(_, c)| hit(q.as_ref(), &[&c.name]))
        .filter_map(|(i, c)| {
            let file = pd.game.models.model_file(OT_CTRL, i)?;
            let folder = match c.ctrl_kind1 {
                0 => "chests",
                1 => "doors",
                2 => "triggers",
                3 => "housing",
                4 => "guild house",
                _ => "other ctrls",
            };
            Some(json!({
                "index": i,
                "name": if c.name.trim().is_empty() { format!("ctrl {i}") } else { c.name.clone() },
                "folder": [folder],
                "scale": 1.0,
                "file": file,
            }))
        })
        .collect();
    Ok(catalog_out(&pd.paths.name, "ctrl", list, limit))
}

/// `models` kind item: the items of `propItem.txt` (what `respawn_add` places with kind item: an item lying on
/// the ground, respawning), filed under their `IK1_*` kind.
fn item_catalog(t: &WorldTools, profile: &str, query: Option<&str>, limit: usize) -> Result<Value> {
    use flyff_common::defs::define::OT_ITEM;
    let pd = t.profile(profile)?;
    let q = query
        .map(|q| q.trim().to_ascii_lowercase())
        .filter(|q| !q.is_empty());
    let list = pd
        .game
        .items
        .iter()
        .filter(|(_, it)| !it.name.trim().is_empty())
        .filter(|(_, it)| hit(q.as_ref(), &[&it.name]))
        .map(|(i, it)| {
            let folder = match it.item_kind1 {
                0 => "gold",
                1 => "weapons",
                2 => "armour",
                3 => "general",
                4 => "rides",
                5 => "system",
                6 => "charged",
                7 => "housing",
                _ => "other items",
            };
            json!({
                "index": i,
                "name": it.name,
                "folder": [folder],
                "scale": 1.0,
                "file": pd.game.models.model_file(OT_ITEM, i),
            })
        })
        .collect();
    Ok(catalog_out(&pd.paths.name, "item", list, limit))
}

/// Moves static object (or sfx) `ordinal` of `land` to the land under `pos` (`object_edit` calls it when the new
/// position leaves the object's land): the record leaves its old land's table and is appended to the new land's,
/// with the new position (stored relative to the new land), and the asked yaw and scale. Both land files are
/// spliced and checked like `object_delete` and `object_add`, and saved as one undo step. The objects after it on
/// the old land move down one ordinal.
#[allow(clippy::too_many_arguments)] // the record's address, its new placement and the save flag
pub fn object_move_land(
    t: &WorldTools,
    profile: &str,
    world: &str,
    land: (u16, u16),
    ordinal: usize,
    kind: &str,
    pos: [f32; 3],
    edit: super::edit::ObjectEdit,
    save: bool,
) -> Result<Value> {
    let super::edit::ObjectEdit {
        angle,
        pitch,
        roll,
        scale,
        ..
    } = edit;
    let (_, table) = kind_of(kind)?;
    let pd = t.profile(profile)?;
    let (key, _) = pd.folder_key(world)?;
    let old_land = load_land(&pd, &key, land)?;
    let span = 128.0 * old_land.pl.mpu as f32;
    if pos[0] < 0.0 || pos[2] < 0.0 {
        bail!("position {pos:?} is outside the world");
    }
    let to = (
        (pos[0] / span).floor() as u16,
        (pos[2] / span).floor() as u16,
    );
    let new_land = load_land(&pd, &key, to)?;
    let mut old_want = table_of(&old_land.file, table);
    if ordinal >= old_want.len() {
        bail!(
            "no {kind} {ordinal} on land {land:?} (it has {}): take it from point or area",
            old_want.len()
        );
    }
    let mut rec = old_want.remove(ordinal);
    let before = record_json(&pd, &rec, &old_land.pl);
    let origin = [f32::from(to.0) * span, f32::from(to.1) * span];
    rec.base.pos_stored = [
        (pos[0] - origin[0]) / OLD_MPU,
        pos[1],
        (pos[2] - origin[1]) / OLD_MPU,
    ];
    if let Some(a) = angle {
        if !a.is_finite() {
            bail!("angle {a} is not a number");
        }
        rec.base.angle = a.rem_euclid(360.0);
    }
    if let Some(s) = scale {
        if s.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            bail!("scale {s:?}: every axis must be above 0");
        }
        rec.base.scale = s;
    }
    let mut tilt_warnings = Vec::new();
    if let Some(v) = pitch {
        rec.base.axis[0] = super::edit::tilt_value("pitch", v, &mut tilt_warnings)?;
    }
    if let Some(v) = roll {
        rec.base.axis[2] = super::edit::tilt_value("roll", v, &mut tilt_warnings)?;
    }
    let removed = lnd_remove_record(&old_land.bytes, table, ordinal)
        .map_err(|e| anyhow!("{}: {e}", old_land.path))?;
    check_splice(&old_land.file, &removed, table, &old_want)?;
    let (added, new_ordinal) = lnd_append_record(&new_land.bytes, table, &rec)
        .map_err(|e| anyhow!("{}: {e}", new_land.path))?;
    let mut new_want = table_of(&new_land.file, table);
    new_want.push(rec.clone());
    check_splice(&new_land.file, &added, table, &new_want)?;
    let mut out = json!({
        "profile": pd.paths.name,
        "world": key,
        "kind": if table == LndTable::Sfx { "sfx" } else { "object" },
        "moved_land": {"from": [land.0, land.1], "to": [to.0, to.1]},
        "land": [to.0, to.1],
        "ordinal": new_ordinal,
        "model": pd.object_name(rec.obj_type, rec.base.index),
        "before": before,
        "after": record_json(&pd, &rec, &new_land.pl),
        "files": [old_land.path, new_land.path],
        "note_ordinals": "the objects after it on its old land move down by one ordinal",
        "warnings": tilt_warnings,
    });
    if !save {
        out["dry_run"] = json!(true);
        out["note"] = json!(
            "nothing written; call again with save=true to write both land files to the editor layer"
        );
        return Ok(out);
    }
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("no editor layer"))?;
    let label = format!(
        "move {} from land {}-{} to {}-{}",
        out["model"].as_str().unwrap_or(""),
        land.0,
        land.1,
        to.0,
        to.1
    );
    let reps = layer.save_group(
        &pd.vfs,
        &label,
        &[
            (old_land.path.clone(), removed),
            (new_land.path.clone(), added),
        ],
    )?;
    let pname = pd.paths.name.clone();
    drop(pd);
    t.forget(&pname);
    out["saved"] = json!({
        "files": reps.iter().map(|r| r.file.display().to_string()).collect::<Vec<_>>(),
        "note": "restart the game server to see it in game (collision included)",
    });
    Ok(out)
}

/// The AI states of `CAIMonster` (an enum in src:_AIInterface/AIMonster.cpp:30-42, not a data define): the
/// respawn line's `aiState` and a `.dyo` mover's `dwAI2`.
const AI_STATES: [(&str, i32); 10] = [
    ("STATE_INIT", 1),
    ("STATE_IDLE", 2),
    ("STATE_WANDER", 3),
    ("STATE_PURSUE", 4),
    ("STATE_EVADE", 5),
    ("STATE_RUNAWAY", 6),
    ("STATE_RAGE", 7),
    ("STATE_STAND", 8),
    ("STATE_PATROL", 9),
    ("STATE_RAGE_PATROL", 10),
];

/// `names`: the defines of the profile's headers that start with `prefix` (`AII_`, `BELLI_`, `MTI_` ...), by
/// value; `STATE_` gives the AI states of `CAIMonster`.
pub fn names(t: &WorldTools, profile: &str, prefix: &str) -> Result<Value> {
    let prefix = prefix.trim();
    if prefix.len() < 2 {
        bail!("give a prefix of at least 2 characters (AII_, BELLI_, MTI_ ...)");
    }
    let mut list: Vec<(String, i32)> = if prefix.eq_ignore_ascii_case("STATE_") {
        AI_STATES
            .iter()
            .map(|(n, v)| ((*n).to_owned(), *v))
            .collect()
    } else {
        let pd = t.profile(profile)?;
        pd.game
            .defines
            .iter()
            .filter(|(n, _)| n.starts_with(prefix))
            .map(|(n, v)| (n.to_owned(), v))
            .collect()
    };
    list.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    Ok(json!({
        "prefix": prefix,
        "names": list.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>(),
    }))
}
