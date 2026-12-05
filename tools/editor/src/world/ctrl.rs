//! The Control tab (ATools' object properties for an `OT_CTRL` of the `.dyo`: chests, doors, traps, triggers):
//! the ctrl element (`CCtrlElem`, 432 bytes; `flyff_formats::objects::CtrlElemDef`) of one `.dyo` record, shown and
//! edited field by field. Our server reads every field (`crates/flyff-game/src/world/ctrl/`).
//!
//! The record is written again with `flyff_formats::writer::write_record` in the on-disk variant it was read in
//! (full, 16 jobs, or the oldest one whose first word is `set`) and put over its old bytes; the file is parsed again
//! and only that record may differ, holding the edit. A field the variant cannot store (jobs 16 to 31 in the 16-job
//! variant, offsets 396 to 431 in the oldest one) is refused, as is a `set` that would read as a variant marker.

use super::WorldTools;
use anyhow::{Result, anyhow, bail};
use flyff_common::defs::define::{OT_CTRL, OT_ITEM, OT_MOVER};
use flyff_formats::FormatKind;
use flyff_formats::objects::{
    CTRL_VERSION_FULL, CTRL_VERSION_JOBS16, CtrlElemDef, ObjExt, ObjRecord,
};
use flyff_formats::raw::RawStr;
use flyff_formats::writer::{ByteWriter, dyo_record_offsets, write_record};
use serde_json::{Map, Value, json};

/// The `set` bits (`UA_*`, src:_Common/CommonCtrl.h): which conditions open the ctrl and what it does.
pub const SET_BITS: [(u32, &str); 8] = [
    (1, "UA_ITEM: needs a key item (set_item, set_item_count)"),
    (2, "UA_LEVEL: needs a level (set_level)"),
    (
        4,
        "UA_QUEST: needs a quest state (set_quest_num, set_flag_num)",
    ),
    (8, "UA_CLASS: needs a job (set_job)"),
    (16, "UA_GENDER: needs a sex (set_gender)"),
    (32, "UA_TELEPORT: teleports (tele_world_id, tele_x / y / z)"),
    (
        64,
        "UA_QUEST_END: advances quests (set_quest_num1 / 2, set_flag_num1 / 2)",
    ),
    (128, "UA_PLAYER_ID: an exp box of one player"),
];

/// The fields, their meaning, and the first byte of each in the 432-byte image.
const FIELDS: &[(&str, &str, usize)] = &[
    ("set", "UA_* bits: the open conditions and actions", 0),
    ("set_item", "the key item's id (UA_ITEM)", 4),
    ("set_level", "the level needed (UA_LEVEL)", 8),
    ("set_quest_num", "the quest needed (UA_QUEST)", 12),
    ("set_flag_num", "its state", 16),
    ("set_gender", "the sex needed (UA_GENDER)", 20),
    ("set_job", "32 flags, one per job (UA_CLASS)", 24),
    (
        "set_endu",
        "endurance: the hits to open it (0 = opens at once)",
        152,
    ),
    ("min_item_num", "items dropped: at least", 156),
    ("max_item_num", "items dropped: at most", 160),
    ("inside_item_kind", "4 item ids it can drop", 164),
    ("inside_item_per", "4 drop chances", 180),
    ("mon_res_kind", "3 monster ids it releases", 196),
    ("mon_res_num", "3 counts", 208),
    ("mon_act_attack", "3 counts of them that attack first", 220),
    (
        "trap_oper_type",
        "trap trigger: 0 random, 1 when its endurance is gone",
        232,
    ),
    ("trap_random_per", "trap chance (random trigger)", 236),
    ("trap_delay", "trap delay", 240),
    ("trap_kind", "3 trap skills", 244),
    ("trap_level", "3 trap levels", 256),
    (
        "link_ctrl_key",
        "the key of the ctrl it opens (at most 63 characters)",
        268,
    ),
    ("ctrl_key", "this ctrl's own key", 332),
    (
        "set_quest_num1",
        "first quest it advances (UA_QUEST_END)",
        396,
    ),
    ("set_flag_num1", "its new state", 400),
    ("set_quest_num2", "second quest it advances", 404),
    ("set_flag_num2", "its new state", 408),
    (
        "set_item_count",
        "how many key items it takes (UA_ITEM)",
        412,
    ),
    ("tele_world_id", "teleport world (UA_TELEPORT)", 416),
    ("tele_x", "teleport x", 420),
    ("tele_y", "teleport y", 424),
    ("tele_z", "teleport z", 428),
];

/// The on-disk variant's name (what each cannot store is checked in `ctrl_edit`).
fn variant(version: u32) -> &'static str {
    match version {
        CTRL_VERSION_FULL => "full (0x80000000)",
        // offsets 88..152 (jobs 16 to 31) are not on disk
        CTRL_VERSION_JOBS16 => "16 jobs (0x90000000)",
        // offsets 396..432 are not on disk
        _ => "oldest (the first word is `set`)",
    }
}

fn s_of(r: &RawStr) -> String {
    String::from_utf8_lossy(r.as_bytes()).into_owned()
}

/// The element as JSON, by field name.
pub fn elem_json(e: &CtrlElemDef) -> Value {
    let set_bits: Vec<&str> = SET_BITS
        .iter()
        .filter(|(b, _)| e.set & b != 0)
        .map(|(_, n)| n.split(':').next().unwrap_or(""))
        .collect();
    json!({
        "set": e.set, "set_bits": set_bits,
        "set_item": e.set_item, "set_level": e.set_level, "set_quest_num": e.set_quest_num,
        "set_flag_num": e.set_flag_num, "set_gender": e.set_gender,
        "set_job": e.set_job, "set_endu": e.set_endu,
        "min_item_num": e.min_item_num, "max_item_num": e.max_item_num,
        "inside_item_kind": e.inside_item_kind, "inside_item_per": e.inside_item_per,
        "mon_res_kind": e.mon_res_kind, "mon_res_num": e.mon_res_num, "mon_act_attack": e.mon_act_attack,
        "trap_oper_type": e.trap_oper_type, "trap_random_per": e.trap_random_per, "trap_delay": e.trap_delay,
        "trap_kind": e.trap_kind, "trap_level": e.trap_level,
        "link_ctrl_key": s_of(&e.link_ctrl_key), "ctrl_key": s_of(&e.ctrl_key),
        "set_quest_num1": e.set_quest_num1, "set_flag_num1": e.set_flag_num1,
        "set_quest_num2": e.set_quest_num2, "set_flag_num2": e.set_flag_num2,
        "set_item_count": e.set_item_count,
        "tele_world_id": e.tele_world_id, "tele_x": e.tele_x, "tele_y": e.tele_y, "tele_z": e.tele_z,
    })
}

fn u32_of(k: &str, v: &Value) -> Result<u32> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .or_else(|| n.as_i64().filter(|n| *n == -1).map(|_| u32::MAX))
            .ok_or_else(|| anyhow!("{k}: {n} is not a 32-bit number")),
        Value::Bool(b) => Ok(u32::from(*b)),
        Value::String(s) => {
            let t = s.trim();
            let r = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                Some(h) => u32::from_str_radix(h, 16),
                None => t.parse::<u32>(),
            };
            r.map_err(|_| anyhow!("{k}: {s:?} is not a number"))
        }
        _ => bail!("{k}: a number"),
    }
}

fn arr<const N: usize>(k: &str, v: &Value) -> Result<[u32; N]> {
    let a = v
        .as_array()
        .filter(|a| a.len() == N)
        .ok_or_else(|| anyhow!("{k}: an array of {N} numbers"))?;
    let mut out = [0u32; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = u32_of(k, x)?;
    }
    Ok(out)
}

fn key_str(k: &str, v: &Value) -> Result<RawStr> {
    let s = v.as_str().ok_or_else(|| anyhow!("{k}: a string"))?;
    if !s.is_ascii() || s.len() > 63 || s.contains('\0') {
        bail!("{k}: {s:?} must be ASCII, at most 63 characters");
    }
    Ok(RawStr(s.as_bytes().to_vec().into_boxed_slice()))
}

/// Applies `set` (field name to value) to `e`; answers the changed field names.
fn apply(e: &mut CtrlElemDef, set: &Map<String, Value>) -> Result<Vec<String>> {
    let mut changed = Vec::new();
    for (k, v) in set {
        match k.as_str() {
            "set" => e.set = u32_of(k, v)?,
            "set_item" => e.set_item = u32_of(k, v)?,
            "set_level" => e.set_level = u32_of(k, v)?,
            "set_quest_num" => e.set_quest_num = u32_of(k, v)?,
            "set_flag_num" => e.set_flag_num = u32_of(k, v)?,
            "set_gender" => e.set_gender = u32_of(k, v)?,
            "set_job" => e.set_job = arr::<32>(k, v)?,
            "set_endu" => e.set_endu = u32_of(k, v)?,
            "min_item_num" => e.min_item_num = u32_of(k, v)?,
            "max_item_num" => e.max_item_num = u32_of(k, v)?,
            "inside_item_kind" => e.inside_item_kind = arr::<4>(k, v)?,
            "inside_item_per" => e.inside_item_per = arr::<4>(k, v)?,
            "mon_res_kind" => e.mon_res_kind = arr::<3>(k, v)?,
            "mon_res_num" => e.mon_res_num = arr::<3>(k, v)?,
            "mon_act_attack" => e.mon_act_attack = arr::<3>(k, v)?,
            "trap_oper_type" => e.trap_oper_type = u32_of(k, v)?,
            "trap_random_per" => e.trap_random_per = u32_of(k, v)?,
            "trap_delay" => e.trap_delay = u32_of(k, v)?,
            "trap_kind" => e.trap_kind = arr::<3>(k, v)?,
            "trap_level" => e.trap_level = arr::<3>(k, v)?,
            "link_ctrl_key" => e.link_ctrl_key = key_str(k, v)?,
            "ctrl_key" => e.ctrl_key = key_str(k, v)?,
            "set_quest_num1" => e.set_quest_num1 = u32_of(k, v)?,
            "set_flag_num1" => e.set_flag_num1 = u32_of(k, v)?,
            "set_quest_num2" => e.set_quest_num2 = u32_of(k, v)?,
            "set_flag_num2" => e.set_flag_num2 = u32_of(k, v)?,
            "set_item_count" => e.set_item_count = u32_of(k, v)?,
            "tele_world_id" => e.tele_world_id = u32_of(k, v)?,
            "tele_x" => e.tele_x = u32_of(k, v)?,
            "tele_y" => e.tele_y = u32_of(k, v)?,
            "tele_z" => e.tele_z = u32_of(k, v)?,
            other => bail!(
                "unknown field {other:?}: {}",
                FIELDS.iter().map(|f| f.0).collect::<Vec<_>>().join(", ")
            ),
        }
        changed.push(k.clone());
    }
    Ok(changed)
}

/// Shows (no `set`) or changes (`set`) the ctrl element of `.dyo` record `id` of `world`; a dry run unless `save`.
pub fn ctrl_edit(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: usize,
    set: Option<&Map<String, Value>>,
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let (key, _) = pd.folder_key(world)?;
    let folder = pd
        .game
        .worlds
        .folders
        .get(&key)
        .ok_or_else(|| anyhow!("{key} is not a loadable world folder"))?;
    let path = format!("World/{0}/{0}.dyo", folder.name);
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist"))?;
    let file = flyff_formats::dyo::parse(&bytes)
        .map_err(|e| anyhow!("{path}: {e}"))?
        .value;
    let old = file.records.get(id).ok_or_else(|| {
        anyhow!(
            "no record {id} in {path} (it has {}): take the id from point, area or find",
            file.records.len()
        )
    })?;
    let ObjExt::Ctrl { version, elem } = &old.ext else {
        bail!(
            "record {id} is not a ctrl (type {}): the Control tab is for chests, doors, traps and triggers",
            old.obj_type
        );
    };
    if old.obj_type != OT_CTRL {
        bail!("record {id} is not a ctrl");
    }
    let vname = variant(*version);
    let mut out = json!({
        "profile": pd.paths.name,
        "world": folder.name,
        "file": path,
        "id": id,
        "what": pd.object_name(old.obj_type, old.base.index),
        "variant": vname,
        "ctrl": elem_json(elem),
        "fields": FIELDS.iter().map(|(n, d, _)| json!({"field": n, "means": d})).collect::<Vec<_>>(),
        "set_bits": SET_BITS.iter().map(|(b, d)| json!({"bit": b, "means": d})).collect::<Vec<_>>(),
    });
    // the names of the item and monster ids, for reading
    let item = |id: u32| {
        if id == 0 {
            Value::Null
        } else {
            json!(pd.object_name(OT_ITEM, id))
        }
    };
    let mover = |id: u32| {
        if id == 0 {
            Value::Null
        } else {
            json!(pd.object_name(OT_MOVER, id))
        }
    };
    out["names"] = json!({
        "set_item": item(elem.set_item),
        "inside_item_kind": elem.inside_item_kind.iter().map(|&i| item(i)).collect::<Vec<_>>(),
        "mon_res_kind": elem.mon_res_kind.iter().map(|&m| mover(m)).collect::<Vec<_>>(),
    });
    let Some(set) = set.filter(|s| !s.is_empty()) else {
        return Ok(out);
    };
    let mut new_elem = (**elem).clone();
    let changed = apply(&mut new_elem, set)?;
    // what the on-disk variant cannot hold
    if *version == CTRL_VERSION_JOBS16 && new_elem.set_job[16..] != elem.set_job[16..] {
        bail!("set_job: jobs 16 to 31 cannot be stored in this record's {vname} layout");
    }
    let tail = |e: &CtrlElemDef| {
        [
            e.set_quest_num1,
            e.set_flag_num1,
            e.set_quest_num2,
            e.set_flag_num2,
            e.set_item_count,
            e.tele_world_id,
            e.tele_x,
            e.tele_y,
            e.tele_z,
        ]
    };
    if *version != CTRL_VERSION_FULL
        && *version != CTRL_VERSION_JOBS16
        && tail(&new_elem) != tail(elem)
    {
        bail!(
            "set_quest_num1 / 2, set_flag_num1 / 2, set_item_count and the teleport cannot be stored in this record's {vname} layout"
        );
    }
    let mut new_version = *version;
    if *version != CTRL_VERSION_FULL && *version != CTRL_VERSION_JOBS16 {
        if new_elem.set == CTRL_VERSION_FULL || new_elem.set == CTRL_VERSION_JOBS16 {
            bail!(
                "set {:#x}: in this record's oldest layout it would read as a layout marker",
                new_elem.set
            );
        }
        new_version = new_elem.set;
    }
    let mut rec: ObjRecord = old.clone();
    rec.ext = ObjExt::Ctrl {
        version: new_version,
        elem: Box::new(new_elem.clone()),
    };
    let offsets = dyo_record_offsets(&file).map_err(|e| anyhow!("{path}: {e}"))?;
    let at = offsets[id];
    let end = offsets.get(id + 1).copied().unwrap_or(bytes.len() - 4);
    let mut w = ByteWriter::new();
    write_record(&mut w, &rec, FormatKind::Dyo).map_err(|e| anyhow!("{path}: {e}"))?;
    let rec_bytes = w.into_bytes();
    if rec_bytes.len() != end - at {
        bail!("internal check failed: the record's size changed (nothing written)");
    }
    let mut new_bytes = bytes.clone();
    new_bytes[at..end].copy_from_slice(&rec_bytes);
    let after = flyff_formats::dyo::parse(&new_bytes)
        .map_err(|e| {
            anyhow!("internal check failed: {path} does not parse: {e} (nothing written)")
        })?
        .value;
    let others_same = after.records.len() == file.records.len()
        && after.terminator == file.terminator
        && after
            .records
            .iter()
            .zip(&file.records)
            .enumerate()
            .all(|(i, (a, b))| i == id || a == b);
    let got_ok = matches!(&after.records[id].ext, ObjExt::Ctrl { elem, .. } if **elem == new_elem)
        && after.records[id].base == old.base;
    if !others_same || !got_ok || bytes[..at] != new_bytes[..at] || bytes[end..] != new_bytes[end..]
    {
        bail!(
            "internal check failed: the patched {path} does not parse back to the edit (nothing written)"
        );
    }
    out["changed"] = json!(changed);
    out["after"] = elem_json(&new_elem);
    if new_bytes == bytes {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    let mut warnings = Vec::new();
    if new_elem.min_item_num > new_elem.max_item_num {
        warnings.push("min_item_num is above max_item_num".to_owned());
    }
    if new_elem.set & 32 != 0 && new_elem.tele_world_id == 0 {
        warnings.push("UA_TELEPORT without a teleport world".to_owned());
    }
    out["warnings"] = json!(warnings);
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let rep = layer
        .save_group(
            &pd.vfs,
            &format!("ctrl #{id} {}", out["what"].as_str().unwrap_or("")),
            &[(path.clone(), new_bytes)],
        )?
        .remove(0);
    let name = pd.paths.name.clone();
    drop(pd);
    t.forget(&name);
    out["saved"] = json!({
        "file": rep.file.display().to_string(),
        "first_edit": rep.first_edit,
        "base_warning": rep.base_warning,
        "note": "restart the game server to see it in game",
    });
    Ok(out)
}

/// The Control tab of a ctrl spawned by an `.rgn` respawn line (its element is on the line, after the marker):
/// shows (no `set`) or changes (`set`) the element of respawn `id`; a dry run unless `save`. Only the tokens of the
/// changed fields are rewritten (`patch_respawn_ctrl_line`), the file is parsed back and only this respawn may
/// differ. What the line cannot hold is refused: the two keys (the text format has none), jobs 16 to 31 before
/// `respawn7`, and the key item count, the quests it advances and the teleport under marker 1.
pub fn ctrl_edit_respawn(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: usize,
    set: Option<&Map<String, Value>>,
    save: bool,
) -> Result<Value> {
    use super::edit::parse_rgn_bytes;
    use flyff_formats::world_text::rgn_patch::{line_text, patch_respawn_ctrl_line, replace_line};
    let pd = t.profile(profile)?;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let (key, _) = pd.folder_key(world)?;
    let folder = pd
        .game
        .worlds
        .folders
        .get(&key)
        .ok_or_else(|| anyhow!("{key} is not a loadable world folder"))?;
    let path = format!("World/{0}/{0}.rgn", folder.name);
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist"))?;
    let (file, spans) = parse_rgn_bytes(&bytes, &path);
    let old = file.respawns.get(id).ok_or_else(|| {
        anyhow!(
            "no respawn {id} in {path} (it has {}): take the id from point, area or find",
            file.respawns.len()
        )
    })?;
    if old.obj_type != OT_CTRL {
        bail!(
            "respawn {id} spawns a {} (type {}): the Control tab is for ctrl respawns",
            if old.obj_type == OT_MOVER {
                "monster"
            } else {
                "item"
            },
            old.obj_type
        );
    }
    let elem = old.ctrl.as_deref().ok_or_else(|| {
        anyhow!("respawn {id} has no control element on its line (marker 0): nothing to edit")
    })?;
    let extended = old.ctrl_kind == 2;
    let layout = format!(
        "respawn{} line, marker {} ({} jobs{})",
        old.version,
        old.ctrl_kind,
        if old.version <= 6 { 16 } else { 32 },
        if extended { ", extended" } else { "" }
    );
    let mut out = json!({
        "profile": pd.paths.name,
        "world": folder.name,
        "file": path,
        "respawn": id,
        "what": pd.object_name(old.obj_type, old.index),
        "variant": layout,
        "ctrl": elem_json(elem),
        "fields": FIELDS.iter().map(|(n, d, _)| json!({"field": n, "means": d})).collect::<Vec<_>>(),
        "set_bits": SET_BITS.iter().map(|(b, d)| json!({"bit": b, "means": d})).collect::<Vec<_>>(),
        "not_stored": not_stored(old.version, extended),
    });
    let item = |id: u32| {
        if id == 0 {
            Value::Null
        } else {
            json!(pd.object_name(OT_ITEM, id))
        }
    };
    let mover = |id: u32| {
        if id == 0 {
            Value::Null
        } else {
            json!(pd.object_name(OT_MOVER, id))
        }
    };
    out["names"] = json!({
        "set_item": item(elem.set_item),
        "inside_item_kind": elem.inside_item_kind.iter().map(|&i| item(i)).collect::<Vec<_>>(),
        "mon_res_kind": elem.mon_res_kind.iter().map(|&m| mover(m)).collect::<Vec<_>>(),
    });
    let Some(set) = set.filter(|s| !s.is_empty()) else {
        return Ok(out);
    };
    let mut new_elem = elem.clone();
    let changed = apply(&mut new_elem, set)?;
    if new_elem.ctrl_key != elem.ctrl_key || new_elem.link_ctrl_key != elem.link_ctrl_key {
        bail!(
            "ctrl_key and link_ctrl_key: an .rgn line has no place for them (only a .dyo ctrl has keys)"
        );
    }
    if old.version <= 6 && new_elem.set_job[16..] != elem.set_job[16..] {
        bail!("set_job: jobs 16 to 31 cannot be stored in this {layout}");
    }
    let ext = |e: &CtrlElemDef| {
        [
            e.set_item_count,
            e.set_quest_num1,
            e.set_flag_num1,
            e.set_quest_num2,
            e.set_flag_num2,
            e.tele_world_id,
            e.tele_x,
            e.tele_y,
            e.tele_z,
        ]
    };
    if !extended && ext(&new_elem) != ext(elem) {
        bail!(
            "set_item_count, set_quest_num1 / 2, set_flag_num1 / 2 and the teleport cannot be stored in this {layout}"
        );
    }
    let span = spans.respawns[id];
    if span.first != span.last {
        bail!(
            "respawn {id} spans lines {}-{}: only one-line records can be patched",
            span.first,
            span.last
        );
    }
    let old_line = line_text(&bytes, span.first)
        .ok_or_else(|| anyhow!("{path}: line {} is missing", span.first))?;
    let new_line = patch_respawn_ctrl_line(&old_line, old.version, extended, elem, &new_elem)
        .map_err(|e| anyhow!("{path}:{}: {e}", span.first))?;
    let new_bytes =
        replace_line(&bytes, span.first, &new_line).map_err(|e| anyhow!("{path}: {e}"))?;
    let (after, _) = parse_rgn_bytes(&new_bytes, &path);
    let others_same = after.regions == file.regions
        && after.respawns.len() == file.respawns.len()
        && after
            .respawns
            .iter()
            .zip(&file.respawns)
            .enumerate()
            .all(|(i, (a, b))| i == id || a == b);
    let got = &after.respawns[id];
    let mut want = old.clone();
    want.ctrl = Some(Box::new(new_elem.clone()));
    if !others_same || *got != want {
        bail!(
            "internal check failed: the patched {path} does not parse back to the edit (nothing written)"
        );
    }
    out["changed"] = json!(changed);
    out["after"] = elem_json(&new_elem);
    out["diff"] = json!({"-": old_line, "+": new_line});
    if new_bytes == bytes {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    let mut warnings = Vec::new();
    if new_elem.min_item_num > new_elem.max_item_num {
        warnings.push("min_item_num is above max_item_num".to_owned());
    }
    if new_elem.set & 32 != 0 && new_elem.tele_world_id == 0 {
        warnings.push("UA_TELEPORT without a teleport world".to_owned());
    }
    out["warnings"] = json!(warnings);
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let rep = layer
        .save_group(
            &pd.vfs,
            &format!("ctrl respawn #{id} {}", out["what"].as_str().unwrap_or("")),
            &[(path.clone(), new_bytes)],
        )?
        .remove(0);
    let name = pd.paths.name.clone();
    drop(pd);
    t.forget(&name);
    out["saved"] = json!({
        "file": rep.file.display().to_string(),
        "first_edit": rep.first_edit,
        "base_warning": rep.base_warning,
        "note": "restart the game server to see it in game",
    });
    Ok(out)
}

/// The fields an `.rgn` line of this layout cannot hold (the page greys them out).
fn not_stored(version: u8, extended: bool) -> Vec<&'static str> {
    let mut v = vec!["ctrl_key", "link_ctrl_key"];
    if !extended {
        v.extend([
            "set_item_count",
            "set_quest_num1",
            "set_flag_num1",
            "set_quest_num2",
            "set_flag_num2",
            "tele_world_id",
            "tele_x",
            "tele_y",
            "tele_z",
        ]);
    }
    if version <= 6 {
        v.push("set_job 16 to 31");
    }
    v
}
