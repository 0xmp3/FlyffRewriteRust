//! New and deleted respawns (`.rgn`) and NPCs / ctrls (`.dyo`), round 2 of the world editor feature plan
//! (`notes/editor-tools.md`).
//!
//! - `respawn_add` writes one new respawn line after the file's last respawn, in the file's own layout: the
//!   version and the tail fields (day, hour, item ranges, AI state ...) of a mover respawn of the same file, with
//!   the asked monster (or item), place, count, time, aggressive count and rect. `respawn_delete` removes a
//!   record's lines.
//! - `npc_add` appends a record to the `.dyo` (before its terminator): a copy of an NPC or ctrl of this world
//!   (`copy`), or of the first placement of a character key in any world, or, for a key never placed, a new mover
//!   record as every NPC of the data has it (scale 1, `type_dup` 5, motion 0, belligerence 1); or a new ctrl of a
//!   `propCtrl` id (`ctrl`) with an empty element, as ATools' `CCtrl` starts (`memset` 0; the Control tab /
//!   `ctrl_edit` fills it), in the element variant of the ctrls already in the file (else of the profile's
//!   data, else the full one ATools writes); `npc_delete` removes one.
//!
//! Each result is parsed again: the other records must be unchanged and the new one as asked, else nothing is
//! written.

use super::edit::parse_rgn_bytes;
use super::{ProfileData, WorldTools};
use anyhow::{Result, anyhow, bail};
use flyff_common::defs::define::{OT_CTRL, OT_ITEM, OT_MOVER};
use flyff_formats::dyo::DyoFile;
use flyff_formats::objects::{OLD_MPU, ObjBase, ObjExt, ObjRecord};
use flyff_formats::raw::RawStr;
use flyff_formats::world_text::RespawnDef;
use flyff_formats::world_text::rgn_patch::{format_respawn, insert_line_after, remove_line};
use flyff_formats::writer::{dyo_append_record, dyo_remove_record};
use serde_json::{Value, json};
use std::sync::Arc;

/// The server's cap on a monster respawn's count.
const MOVER_COUNT_CAP: i32 = 80;

struct WorldFile {
    folder_name: String,
    path: String,
    bytes: Vec<u8>,
    size: [f32; 2],
}

fn world_file(pd: &ProfileData, world: &str, ext: &str) -> Result<WorldFile> {
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {} has no editor layer", pd.paths.name))?;
    let (key, _) = pd.folder_key(world)?;
    let folder = pd
        .game
        .worlds
        .folders
        .get(&key)
        .ok_or_else(|| anyhow!("{key} is not a loadable world folder"))?;
    let size = [
        (folder.settings.size.0 * 128 * folder.settings.mpu) as f32,
        (folder.settings.size.1 * 128 * folder.settings.mpu) as f32,
    ];
    let path = format!("World/{0}/{0}.{ext}", folder.name);
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist"))?;
    Ok(WorldFile {
        folder_name: folder.name.clone(),
        path,
        bytes,
        size,
    })
}

fn finish(
    t: &WorldTools,
    pd: Arc<ProfileData>,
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
        "note": "restart the game server to see it in game",
    });
    Ok(out)
}

// ---- respawns ------------------------------------------------------------------------------------------------

/// What `respawn_add` writes.
#[derive(Clone, Debug)]
pub struct RespawnAdd {
    /// `mover` (a monster, the default) or `item`.
    pub kind: String,
    /// The monster's (item's) index or name.
    pub what: String,
    /// The spawn point `[x, y, z]`; y on the ground when `None`.
    pub pos: [f32; 2],
    pub y: Option<f32>,
    pub count: i32,
    pub time_s: u32,
    pub aggressive: i32,
    /// `[x1, z1, x2, z2]`; a square of `half` metres around the point when `None`.
    pub rect: Option<[i32; 4]>,
    pub half: i32,
}

/// A monster or item by index or name (a name used by this world's respawns first, then the first of that name).
fn find_spawnable(pd: &ProfileData, ty: u32, what: &str, used: &[RespawnDef]) -> Result<u32> {
    let w = what.trim();
    if let Ok(i) = w.parse::<u32>() {
        let known = if ty == OT_ITEM {
            pd.game.items.get(i).is_some()
        } else {
            pd.game.movers.get(i).is_some()
        };
        if !known {
            bail!(
                "no {} with index {i}",
                if ty == OT_ITEM { "item" } else { "monster" }
            );
        }
        return Ok(i);
    }
    let named: Vec<u32> = if ty == OT_ITEM {
        pd.game
            .items
            .iter()
            .filter(|(_, p)| p.name.eq_ignore_ascii_case(w))
            .map(|(i, _)| i)
            .collect()
    } else {
        pd.game
            .movers
            .iter()
            .filter(|(_, p)| p.name.eq_ignore_ascii_case(w))
            .map(|(i, _)| i)
            .collect()
    };
    if let Some(i) = named
        .iter()
        .find(|i| used.iter().any(|r| r.obj_type == ty && r.index == **i))
    {
        return Ok(*i);
    }
    named.first().copied().ok_or_else(|| {
        anyhow!(
            "no {} named {w:?}: give its index or its name as the game shows it",
            if ty == OT_ITEM { "item" } else { "monster" }
        )
    })
}

/// Writes a new respawn after the last one of the world's `.rgn`. Without `save` it is a dry run.
pub fn respawn_add(
    t: &WorldTools,
    profile: &str,
    world: &str,
    add: &RespawnAdd,
    save: bool,
) -> Result<Value> {
    let ty = match add.kind.trim().to_ascii_lowercase().as_str() {
        "" | "mover" | "monster" => OT_MOVER,
        "item" => OT_ITEM,
        k => bail!("kind {k:?}: use mover or item"),
    };
    let pd = t.profile(profile)?;
    let wf = world_file(&pd, world, "rgn")?;
    let (file, spans) = parse_rgn_bytes(&wf.bytes, &wf.path);
    let index = find_spawnable(&pd, ty, &add.what, &file.respawns)?;
    let [x, z] = add.pos;
    if !x.is_finite() || !z.is_finite() || x < 0.0 || z < 0.0 || x > wf.size[0] || z > wf.size[1] {
        bail!(
            "position [{x}, {z}] is outside the world (0..{} x 0..{})",
            wf.size[0],
            wf.size[1]
        );
    }
    if add.count < 0 || add.aggressive < 0 {
        bail!("count and aggressive count must be 0 or more");
    }
    if add.time_s == 0 {
        bail!("respawn time 0: use at least 1 second");
    }
    let y = match add.y {
        Some(y) => y,
        None => pd.folder(world)?.collision.land_height(x, z),
    };
    let rect = match add.rect {
        Some(r) => [
            r[0].min(r[2]),
            r[1].min(r[3]),
            r[0].max(r[2]),
            r[1].max(r[3]),
        ],
        None => {
            let h = add.half.max(1);
            let (cx, cz) = (x.round() as i32, z.round() as i32);
            [cx - h, cz - h, cx + h, cz + h]
        }
    };
    let (w, h) = (wf.size[0] as i32, wf.size[1] as i32);
    let rect = [
        rect[0].max(0),
        rect[1].max(0),
        rect[2].min(w),
        rect[3].min(h),
    ];
    let mut warnings = Vec::new();
    if ty == OT_MOVER && add.count > MOVER_COUNT_CAP {
        warnings.push(format!(
            "count {}: the server caps a monster respawn at {MOVER_COUNT_CAP}",
            add.count
        ));
    }
    // The template: a respawn of this kind in this file (its version and tail), else any, else a v3 default.
    let template = file
        .respawns
        .iter()
        .find(|r| r.obj_type == ty && r.ctrl.is_none())
        .or_else(|| file.respawns.iter().find(|r| r.ctrl.is_none()))
        .cloned();
    let mut r = match template {
        Some(r) => r,
        None => {
            let (_, parsed_one) = {
                let line = "respawn3 5 1 0 0 0 1 60 0 0 0 1 1 1 30 1 24 1 1 0 ";
                let (f, _) = parse_rgn_bytes(line.as_bytes(), "template");
                ((), f.respawns.into_iter().next())
            };
            parsed_one
                .ok_or_else(|| anyhow!("internal: the default respawn line does not parse"))?
        }
    };
    r.obj_type = ty;
    r.index = index;
    r.pos = [x, y, z];
    r.max_count = add.count;
    r.time_s = add.time_s;
    r.max_attack_num = add.aggressive;
    r.rect = rect;
    r.ctrl = None;
    r.ctrl_kind = 0;
    let line = format_respawn(&r);
    // after the last respawn line, else after the last region, else at the end
    let after_line = spans
        .respawns
        .iter()
        .chain(&spans.regions)
        .map(|s| s.last)
        .max();
    let new_bytes = match after_line {
        Some(n) => insert_line_after(&wf.bytes, n, &line),
        None => {
            let n = u32::try_from(decode_lines(&wf.bytes)).unwrap_or(1).max(1);
            insert_line_after(&wf.bytes, n, &line)
        }
    }
    .map_err(|e| anyhow!("{}: {e}", wf.path))?;
    let (after, _) = parse_rgn_bytes(&new_bytes, &wf.path);
    let new_id = file
        .respawns
        .len()
        .min(after.respawns.len().saturating_sub(1));
    // the new record goes after every respawn, so it is the last; the others keep their ids
    let ok = after.regions == file.regions
        && after.respawns.len() == file.respawns.len() + 1
        && after.respawns[..file.respawns.len()] == file.respawns[..]
        && {
            let got = &after.respawns[new_id];
            got.obj_type == ty
                && got.index == index
                && got.max_count == add.count
                && got.time_s == add.time_s
                && got.max_attack_num == add.aggressive
                && got.rect == rect
                && (0..3).all(|k| (got.pos[k] - r.pos[k]).abs() < 1e-3)
        };
    if !ok {
        bail!(
            "internal check failed: the {} with the new line does not parse back to it (nothing written)",
            wf.path
        );
    }
    let what = pd.object_name(ty, index);
    let out = json!({
        "profile": pd.paths.name,
        "world": wf.folder_name,
        "file": wf.path,
        "id": new_id,
        "what": what,
        "line": line,
        "added": respawn_short(&pd, &after.respawns[new_id]),
        "warnings": warnings,
    });
    let label = format!("add respawn {what} #{new_id}");
    finish(t, pd, out, label, wf.path, new_bytes, save)
}

fn respawn_short(pd: &ProfileData, r: &RespawnDef) -> Value {
    json!({
        "what": pd.object_name(r.obj_type, r.index),
        "index": r.index,
        "pos": r.pos,
        "max_count": r.max_count,
        "respawn_s": r.time_s,
        "aggressive": r.max_attack_num,
        "rect": r.rect,
    })
}

/// Lines in a text file's bytes (for an `.rgn` without records).
fn decode_lines(bytes: &[u8]) -> usize {
    flyff_vfs::decode_text(bytes, flyff_vfs::EncodingHint::Auto, false)
        .text
        .lines()
        .count()
}

/// Deletes respawn `id` of the world's `.rgn` (its lines); the later respawns' ids move down by one.
pub fn respawn_delete(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: usize,
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let wf = world_file(&pd, world, "rgn")?;
    let (file, spans) = parse_rgn_bytes(&wf.bytes, &wf.path);
    let old = file.respawns.get(id).ok_or_else(|| {
        anyhow!(
            "no respawn {id} in {} (it has {}): take the id from point, area or find",
            wf.path,
            file.respawns.len()
        )
    })?;
    let span = spans.respawns[id];
    let mut new_bytes = wf.bytes.clone();
    for n in (span.first..=span.last).rev() {
        new_bytes = remove_line(&new_bytes, n).map_err(|e| anyhow!("{}: {e}", wf.path))?;
    }
    let (after, _) = parse_rgn_bytes(&new_bytes, &wf.path);
    let mut want = file.respawns.clone();
    want.remove(id);
    if after.regions != file.regions || after.respawns != want {
        bail!(
            "internal check failed: {} without the record does not parse back to the others (nothing written)",
            wf.path
        );
    }
    let what = pd.object_name(old.obj_type, old.index);
    let out = json!({
        "profile": pd.paths.name,
        "world": wf.folder_name,
        "file": wf.path,
        "id": id,
        "deleted": respawn_short(&pd, old),
        "note_ids": "the respawns after it move down by one id",
    });
    let label = format!("delete respawn {what} #{id}");
    finish(t, pd, out, label, wf.path, new_bytes, save)
}

// ---- NPCs and ctrls -----------------------------------------------------------------------------------------

/// What `npc_add` places.
#[derive(Clone, Debug, Default)]
pub struct NpcAdd {
    /// Copy this record of the world's `.dyo` (an NPC or a ctrl).
    pub copy: Option<usize>,
    /// Or an NPC by its `character.inc` key (`MaFl_Juria`).
    pub key: Option<String>,
    /// The mover index for a key that was never placed and has no figure.
    pub mover: Option<u32>,
    /// Or a new ctrl: a `propCtrl` id or name (`models` kind ctrl).
    pub ctrl: Option<String>,
    pub pos: [f32; 2],
    pub y: Option<f32>,
    pub angle: f32,
}

fn parse_dyo(bytes: &[u8], path: &str) -> Result<DyoFile> {
    Ok(flyff_formats::dyo::parse(bytes)
        .map_err(|e| anyhow!("{path}: {e}"))?
        .value)
}

fn key_of(r: &ObjRecord) -> Option<String> {
    r.mover()
        .map(|m| String::from_utf8_lossy(m.character_key.as_bytes()).into_owned())
}

/// The first ctrl record of any world folder of the profile (the template of a new ctrl's base words and variant).
fn ctrl_anywhere(pd: &ProfileData) -> Option<ObjRecord> {
    for f in pd.game.worlds.folders.values() {
        let path = format!("World/{0}/{0}.dyo", f.name);
        let Ok(b) = pd.vfs.read(&path) else { continue };
        let Ok(d) = flyff_formats::dyo::parse(&b) else {
            continue;
        };
        if let Some(r) = d.value.records.into_iter().find(|r| r.obj_type == OT_CTRL) {
            return Some(r);
        }
    }
    None
}

/// A ctrl of `propCtrl` by its id (`"12"`) or its name (case-insensitive).
fn find_ctrl(pd: &ProfileData, what: &str) -> Result<(u32, String)> {
    let w = what.trim();
    let hit = match w.parse::<u32>() {
        Ok(i) => pd.game.ctrls.get(i).map(|c| (i, c.name.clone())),
        Err(_) => pd
            .game
            .ctrls
            .iter()
            .find(|(_, c)| c.name.eq_ignore_ascii_case(w))
            .map(|(i, c)| (i, c.name.clone())),
    };
    hit.ok_or_else(|| anyhow!("no ctrl {w:?} in propCtrl: look it up with models kind ctrl"))
}

/// The first placement of character `key` in any world folder of the profile.
fn placed_anywhere(pd: &ProfileData, key: &str) -> Option<ObjRecord> {
    for f in pd.game.worlds.folders.values() {
        let path = format!("World/{0}/{0}.dyo", f.name);
        let Ok(b) = pd.vfs.read(&path) else { continue };
        let Ok(d) = flyff_formats::dyo::parse(&b) else {
            continue;
        };
        if let Some(r) = d
            .value
            .records
            .into_iter()
            .find(|r| key_of(r).is_some_and(|k| k.eq_ignore_ascii_case(key)))
        {
            return Some(r);
        }
    }
    None
}

fn display_name(pd: &ProfileData, r: &ObjRecord) -> String {
    match key_of(r) {
        Some(k) => pd
            .game
            .npc(&k)
            .map(|n| n.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(k),
        None => pd.object_name(r.obj_type, r.base.index),
    }
}

/// Places a new NPC or ctrl in the world's `.dyo` (its id is the old record count). Without `save` a dry run.
pub fn npc_add(
    t: &WorldTools,
    profile: &str,
    world: &str,
    add: &NpcAdd,
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let wf = world_file(&pd, world, "dyo")?;
    let file = parse_dyo(&wf.bytes, &wf.path)?;
    let [x, z] = add.pos;
    if !x.is_finite() || !z.is_finite() || x < 0.0 || z < 0.0 || x > wf.size[0] || z > wf.size[1] {
        bail!(
            "position [{x}, {z}] is outside the world (0..{} x 0..{})",
            wf.size[0],
            wf.size[1]
        );
    }
    let (mut rec, source) = if let Some(id) = add.copy {
        let r = file.records.get(id).cloned().ok_or_else(|| {
            anyhow!(
                "no record {id} in {} (it has {})",
                wf.path,
                file.records.len()
            )
        })?;
        (r, format!("a copy of #{id}"))
    } else if let Some(c) = add.ctrl.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        let (index, name) = find_ctrl(&pd, c)?;
        if pd.game.models.model_file(OT_CTRL, index).is_none() {
            bail!("ctrl {name} ({index}) has no model in mdlDyna.inc: the game could not draw it");
        }
        let template = file
            .records
            .iter()
            .find(|r| r.obj_type == OT_CTRL)
            .cloned()
            .or_else(|| ctrl_anywhere(&pd));
        let (base, version, from) = match template {
            Some(t) => {
                let version = t
                    .ctrl()
                    .map_or(flyff_formats::objects::CTRL_VERSION_FULL, |(v, _)| v);
                // the oldest variant's first word is the element's `set`: an empty element would read as it
                let version = if version == flyff_formats::objects::CTRL_VERSION_JOBS16 {
                    version
                } else {
                    flyff_formats::objects::CTRL_VERSION_FULL
                };
                (t.base, version, "the base words of a ctrl of the data")
            }
            None => (
                ObjBase {
                    angle: 0.0,
                    axis: [0.0; 3],
                    pos_stored: [0.0; 3],
                    scale: [1.0; 3],
                    type_dup: OT_CTRL,
                    index,
                    motion: 0,
                    ai_interface: 0,
                    ai2: 0,
                },
                flyff_formats::objects::CTRL_VERSION_FULL,
                "ATools' defaults (no ctrl in the data)",
            ),
        };
        let rec = ObjRecord {
            obj_type: OT_CTRL,
            base: ObjBase {
                axis: [0.0; 3],
                scale: [1.0; 3],
                index,
                ..base
            },
            ext: ObjExt::Ctrl {
                version,
                elem: Box::default(),
            },
        };
        (
            rec,
            format!("a new {name} ({from}; an empty element: set it in the Control tab)"),
        )
    } else if let Some(key) = add.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        let npc = pd.game.npc(key);
        let here = file
            .records
            .iter()
            .find(|r| key_of(r).is_some_and(|k| k.eq_ignore_ascii_case(key)))
            .cloned();
        match here.or_else(|| placed_anywhere(&pd, key)) {
            Some(r) => (r, format!("a copy of a placed {key}")),
            None => {
                let npc = npc.ok_or_else(|| {
                    anyhow!("no character {key:?} in character.inc: look the key up with find")
                })?;
                let mover = add
                    .mover
                    .or_else(|| npc.figure.as_ref().map(|f| f.mover))
                    .ok_or_else(|| {
                        anyhow!("{key} was never placed and has no figure: give its mover index (`mover`)")
                    })?;
                let raw = |s: &str| RawStr(s.as_bytes().to_vec().into_boxed_slice());
                let rec = ObjRecord {
                    obj_type: OT_MOVER,
                    base: ObjBase {
                        angle: 0.0,
                        axis: [0.0; 3],
                        pos_stored: [0.0; 3],
                        scale: [1.0; 3],
                        type_dup: OT_MOVER,
                        index: mover,
                        motion: 0,
                        ai_interface: 0,
                        ai2: 0,
                    },
                    ext: ObjExt::Mover(flyff_formats::objects::MoverExt {
                        name: raw(&npc.key),
                        dialog: raw(npc.dialog_file.as_deref().unwrap_or("")),
                        character_key: raw(&npc.key),
                        belligerence: 1,
                        extra_flag: 0,
                    }),
                };
                (rec, format!("a new record for {key}"))
            }
        }
    } else {
        bail!(
            "give `copy` (a record id of this world), `key` (a character.inc key) or `ctrl` (a propCtrl id or name)"
        );
    };
    if let Some(m) = add.mover {
        rec.base.index = m;
    }
    let y = match add.y {
        Some(y) => y,
        None => pd.folder(world)?.collision.land_height(x, z),
    };
    rec.base.angle = add.angle.rem_euclid(360.0);
    rec.base.pos_stored = [x / OLD_MPU, y, z / OLD_MPU];
    let (new_bytes, id) =
        dyo_append_record(&wf.bytes, &file, &rec).map_err(|e| anyhow!("{}: {e}", wf.path))?;
    let after = parse_dyo(&new_bytes, &wf.path)
        .map_err(|e| anyhow!("internal check failed: {e} (nothing written)"))?;
    let ok = after.terminator == file.terminator
        && after.records.len() == file.records.len() + 1
        && after.records[..file.records.len()] == file.records[..]
        && after.records[id] == rec;
    if !ok {
        bail!(
            "internal check failed: the {} with the new record does not parse back to it (nothing written)",
            wf.path
        );
    }
    let what = display_name(&pd, &rec);
    let out = json!({
        "profile": pd.paths.name,
        "world": wf.folder_name,
        "file": wf.path,
        "id": id,
        "what": what,
        "from": source,
        "pos": rec.base.absolute_position(None),
        "angle": rec.base.angle,
    });
    let label = if rec.obj_type == OT_CTRL {
        format!("add ctrl {what} #{id}")
    } else {
        format!("add NPC {what} #{id}")
    };
    finish(t, pd, out, label, wf.path, new_bytes, save)
}

/// Deletes record `id` (an NPC or ctrl) of the world's `.dyo`; the later ids move down by one.
pub fn npc_delete(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: usize,
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let wf = world_file(&pd, world, "dyo")?;
    let file = parse_dyo(&wf.bytes, &wf.path)?;
    let old = file.records.get(id).cloned().ok_or_else(|| {
        anyhow!(
            "no record {id} in {} (it has {}): take the id from point, area or find",
            wf.path,
            file.records.len()
        )
    })?;
    let new_bytes =
        dyo_remove_record(&wf.bytes, &file, id).map_err(|e| anyhow!("{}: {e}", wf.path))?;
    let after = parse_dyo(&new_bytes, &wf.path)?;
    let mut want = file.records.clone();
    want.remove(id);
    if after.records != want || after.terminator != file.terminator {
        bail!(
            "internal check failed: {} without the record does not parse back to the others (nothing written)",
            wf.path
        );
    }
    let what = display_name(&pd, &old);
    let out = json!({
        "profile": pd.paths.name,
        "world": wf.folder_name,
        "file": wf.path,
        "id": id,
        "deleted": {"what": what, "pos": old.base.absolute_position(None), "angle": old.base.angle},
        "note_ids": "the records after it move down by one id",
    });
    let label = format!("delete NPC {what} #{id}");
    finish(t, pd, out, label, wf.path, new_bytes, save)
}
