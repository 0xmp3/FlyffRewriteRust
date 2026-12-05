//! World edit operations (step 3 of `notes/editor-tools.md`): validate, patch the file's lines, check the result by
//! parsing it again, answer a diff; with `save`, write it through the editor layer and drop the loaded profile so
//! the next view reads the edit. The MCP and the HTTP page call these; neither front end holds rules of its own.
//!
//! Today: a respawn's position, count, respawn time, aggressive count and spawn rect (`.rgn`); an NPC's or a
//! ctrl's position and yaw (`.dyo`, a binary patch of that record's fields).

use super::WorldTools;
use anyhow::{Context, Result, anyhow, bail};
use flyff_common::defs::define::OT_MOVER;
use flyff_formats::lnd::{LandOptions, LandView, LayerMode};
use flyff_formats::objects::{OLD_MPU, ObjExt, ObjRecord, Placement};
pub use flyff_formats::world_text::rgn_patch::{RegionEdit, RespawnEdit};
use flyff_formats::world_text::rgn_patch::{
    line_text, patch_region_line, patch_respawn_line, replace_line,
};
use flyff_formats::world_text::{RegionDef, RespawnDef, RgnFile, RgnSpans, parse_rgn_with_spans};
use flyff_formats::writer::{
    DYO_ANGLE_AT, DYO_POS_AT, REC_PITCH_AT, REC_ROLL_AT, REC_SCALE_AT, dyo_record_offsets,
    lnd_object_offsets, patch_dyo_placement, patch_record_placement, patch_record_tilt,
};
use flyff_script::{Diagnostics, ScriptCtx, ScriptVariant};
use flyff_vfs::{EncodingHint, decode_text};
use serde_json::{Value, json};

/// The server's cap on a mover respawn's count (after `__INCREASED_SPAWN`; doc 15).
const MOVER_COUNT_CAP: i32 = 80;
/// The original keeps the respawn time in a `short`.
const TIME_SHORT_MAX: u32 = i16::MAX as u32;

/// Parses `.rgn` bytes with their record lines. Respawn records are plain numbers, so no define table is
/// needed; region titles are not resolved (the edit never reads them).
pub fn parse_rgn_bytes(bytes: &[u8], file: &str) -> (RgnFile, RgnSpans) {
    let text = decode_text(bytes, EncodingHint::Auto, false).text;
    let ctx = ScriptCtx::empty(ScriptVariant::Server);
    let mut diags = Diagnostics::default();
    parse_rgn_with_spans(&text, file, &ctx, &mut diags)
}

fn respawn_summary(r: &RespawnDef) -> Value {
    let mut v = json!({
        "index": r.index,
        "pos": r.pos,
        "max_count": r.max_count,
        "respawn_s": r.time_s,
        "aggressive": r.max_attack_num,
        "rect": r.rect,
    });
    if r.version >= 2 {
        v["day"] = json!([r.day.0, r.day.1]);
        v["hour"] = json!([r.hour.0, r.hour.1]);
        v["item"] = json!([r.item.0, r.item.1]);
    }
    if r.version >= 4 {
        v["ai_state"] = json!(r.ai_state);
        v["angle"] = json!(r.angle);
    }
    v
}

fn type_word(t: u32) -> &'static str {
    match t {
        OT_MOVER => "monster",
        flyff_common::defs::define::OT_ITEM => "item",
        flyff_common::defs::define::OT_CTRL => "ctrl",
        _ => "object",
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-3
}

/// The read tools round positions to 0.01 m, so a front end that moves a thing along one axis sends the others
/// rounded: an axis within this of the stored value keeps the stored value (only what was moved changes).
const KEEP_AXIS: f32 = 0.006;

fn keep_unmoved_axes(new: [f32; 3], old: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| {
        if (new[k] - old[k]).abs() < KEEP_AXIS {
            old[k]
        } else {
            new[k]
        }
    })
}

/// `want` equals `got` (positions to the `%.6f` the file holds).
fn same_respawn(want: &RespawnDef, got: &RespawnDef) -> bool {
    let mut w = want.clone();
    if (0..3).all(|k| close(want.pos[k], got.pos[k])) {
        w.pos = got.pos;
    }
    &w == got
}

/// Edits respawn `id` (its place in the `.rgn`, as the read tools list it) of `world`. Without `save` it is a
/// dry run: the answer shows the old and new line and the warnings, nothing is written.
pub fn respawn_edit(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: usize,
    edit: &RespawnEdit,
    save: bool,
) -> Result<Value> {
    if edit.is_empty() {
        bail!(
            "nothing to change: give pos, count, time, aggressive, rect, index, day, hour, item, ai_state or angle"
        );
    }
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
    let size = [
        (folder.settings.size.0 * 128 * folder.settings.mpu) as i32,
        (folder.settings.size.1 * 128 * folder.settings.mpu) as i32,
    ];
    let path = format!("World/{0}/{0}.rgn", folder.name);
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist"))?;
    let (file, spans) = parse_rgn_bytes(&bytes, &path);
    if file.respawns.len() != folder.respawns.len() {
        bail!(
            "{path} has {} respawns on disk but {} were loaded: the file changed outside the editor; call again",
            file.respawns.len(),
            folder.respawns.len()
        );
    }
    let old = file.respawns.get(id).ok_or_else(|| {
        anyhow!(
            "no respawn {id} in {path} (it has {}): take the id from point, area or find",
            file.respawns.len()
        )
    })?;
    let span = spans.respawns[id];
    if span.first != span.last {
        bail!(
            "respawn {id} spans lines {}-{}: only one-line records can be patched",
            span.first,
            span.last
        );
    }

    // Validation: errors refuse the edit, warnings go with the answer.
    let mut edit = *edit;
    let mut warnings = Vec::new();
    if let Some(r) = edit.rect {
        let n = [
            r[0].min(r[2]),
            r[1].min(r[3]),
            r[0].max(r[2]),
            r[1].max(r[3]),
        ];
        if n != r {
            warnings.push(format!(
                "rect {r:?} reordered to {n:?} ([x1, z1, x2, z2], low corner first)"
            ));
        }
        if n[0] < 0 || n[1] < 0 || n[2] > size[0] || n[3] > size[1] {
            bail!(
                "rect {n:?} leaves the world (0, 0 to {}, {})",
                size[0],
                size[1]
            );
        }
        edit.rect = Some(n);
    }
    if let Some(c) = edit.max_count {
        if c < 0 {
            bail!("count {c} is negative");
        }
        if old.obj_type == OT_MOVER && c > MOVER_COUNT_CAP {
            warnings.push(format!(
                "count {c}: the server caps a monster respawn at {MOVER_COUNT_CAP}"
            ));
        }
    }
    if let Some(s) = edit.time_s {
        if s == 0 {
            bail!("respawn time 0: use at least 1 second");
        }
        if s > TIME_SHORT_MAX {
            warnings.push(format!(
                "respawn time {s} s: the original keeps it in a short (at most {TIME_SHORT_MAX})"
            ));
        }
    }
    if let Some(a) = edit.max_attack_num
        && a < 0
    {
        bail!("aggressive count {a} is negative");
    }
    if let Some(i) = edit.index {
        let known = match old.obj_type {
            OT_MOVER => pd.game.movers.get(i).is_some(),
            flyff_common::defs::define::OT_ITEM => pd.game.items.get(i).is_some(),
            flyff_common::defs::define::OT_CTRL => pd.game.ctrls.get(i).is_some(),
            _ => true,
        };
        if !known {
            bail!(
                "index {i} is not a known {} of this profile",
                type_word(old.obj_type)
            );
        }
    }
    for (name, range, max) in [("day", edit.day, 30), ("hour", edit.hour, 24)] {
        if let Some((lo, hi)) = range {
            if lo > hi {
                bail!("{name} range {lo}..{hi}: the first is above the second");
            }
            if lo < 1 || hi > max {
                warnings.push(format!(
                    "{name} range {lo}..{hi}: the data uses 1..{max}; outside it the line may never spawn"
                ));
            }
        }
    }
    if let Some((lo, hi)) = edit.item
        && lo > hi
    {
        bail!("item range {lo}..{hi}: the first is above the second");
    }
    if let Some(s) = edit.ai_state
        && !(1..=10).contains(&s)
    {
        warnings.push(format!("AI state {s}: AIMonster knows 1 to 10"));
    }
    if let Some(a) = edit.angle
        && !a.is_finite()
    {
        bail!("angle {a} is not a number");
    }
    if let Some(p) = edit.pos
        && (p[0] < 0.0 || p[2] < 0.0 || p[0] > size[0] as f32 || p[2] > size[1] as f32)
    {
        bail!("position {p:?} leaves the world");
    }
    edit.pos = edit.pos.map(|p| keep_unmoved_axes(p, old.pos));
    let want = edit.apply(old);
    let [x1, z1, x2, z2] = want.rect;
    let (px, pz) = (want.pos[0], want.pos[2]);
    if px < x1 as f32 || px > x2 as f32 || pz < z1 as f32 || pz > z2 as f32 {
        warnings.push(format!(
            "the respawn's position ({px:.1}, {pz:.1}) lies outside its rect {:?}",
            want.rect
        ));
    }

    // The patch, then a full parse of the result: only this record may differ, and it must say what was asked.
    let old_line = line_text(&bytes, span.first)
        .ok_or_else(|| anyhow!("{path}: line {} is missing", span.first))?;
    let new_line =
        patch_respawn_line(&old_line, &edit).map_err(|e| anyhow!("{path}:{}: {e}", span.first))?;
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
    if !others_same || !same_respawn(&want, &after.respawns[id]) {
        bail!(
            "internal check failed: the patched {path} does not parse back to the edit (nothing written)"
        );
    }

    let mut out = json!({
        "profile": pd.paths.name,
        "world": folder.name,
        "file": path,
        "id": id,
        "what": pd.object_name(old.obj_type, old.index),
        "line": span.first,
        "before": respawn_summary(old),
        "after": respawn_summary(&after.respawns[id]),
        "diff": {"-": old_line, "+": new_line},
        "warnings": warnings,
    });
    if new_line == old_line {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let rep = layer
        .save_group(
            &pd.vfs,
            &format!("respawn #{id} {}", out["what"].as_str().unwrap_or("")),
            &[(path.clone(), new_bytes.clone())],
        )?
        .remove(0);
    let name = pd.paths.name.clone();
    drop(pd);
    t.forget(&name);
    out["saved"] = json!({
        "file": rep.file.display().to_string(),
        "snapshot": rep.snapshot.map(|p| p.display().to_string()),
        "first_edit": rep.first_edit,
        "base_warning": rep.base_warning,
        "note": "restart the game server to see it in game",
    });
    Ok(out)
}

/// The editor layer of a profile: its edited files (`list`), or drop one file from it (`revert`, the game reads
/// the base again; the dropped version goes to the history).
pub fn layer_tool(
    t: &WorldTools,
    profile: &str,
    action: &str,
    path: Option<&str>,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    match action {
        "list" => {
            let files: Vec<Value> = layer
                .edited()?
                .into_iter()
                .map(|(key, rec)| {
                    let warning = layer.base_status(&pd.vfs, &key).ok().flatten();
                    json!({"path": rec.rel, "from": rec.from, "base_warning": warning})
                })
                .collect();
            let (undo, redo) = layer.steps()?;
            Ok(json!({
                "profile": pd.paths.name,
                "layer": layer.root().display().to_string(),
                "files": files,
                "undo": undo,
                "redo": redo,
            }))
        }
        "undo" | "redo" => {
            let done = if action == "undo" {
                layer.undo(&pd.vfs)?
            } else {
                layer.redo(&pd.vfs)?
            };
            let name = pd.paths.name.clone();
            drop(pd);
            t.forget(&name);
            Ok(match done {
                Some(label) => {
                    json!({action: label, "note": "restart the game server to see it in game"})
                }
                None => json!({action: null, "note": format!("nothing to {action}")}),
            })
        }
        "revert" => {
            let p = path.context("`path` is required for revert")?;
            let snap = layer.revert(p)?;
            // the undo steps assume the files as they were: a whole-file revert ends them
            layer.clear_steps()?;
            let name = pd.paths.name.clone();
            drop(pd);
            t.forget(&name);
            Ok(match snap {
                Some(s) => {
                    json!({"reverted": p, "last_version_kept_in": s.display().to_string(), "note": "restart the game server to see it in game"})
                }
                None => json!({"reverted": null, "note": format!("{p} was not in the layer")}),
            })
        }
        a => bail!("unknown action {a:?}: list, revert, undo or redo"),
    }
}

/// What `npc_edit` changes of a `.dyo` record: the world position and / or the yaw in degrees, and for a mover
/// the words the original reads into it (`CObj::Read`, `CMover::Read`; src:_Common/Obj.cpp:476-515,
/// Mover.cpp:2906): the character key, the mover prop (`m_dwIndex`), the start motion (`m_dwMotion`,
/// `InitMotion`), the AI interface and its state (`SetAIInterface(dwAIInterface, dwAI2)`, world server only) and
/// the belligerence (`m_dwBelligerence`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacementEdit {
    pub pos: Option<[f32; 3]>,
    pub angle: Option<f32>,
    pub key: Option<String>,
    pub mover: Option<u32>,
    pub motion: Option<u32>,
    pub ai: Option<u32>,
    pub ai_state: Option<u32>,
    pub belligerence: Option<u32>,
}

impl PlacementEdit {
    fn has_props(&self) -> bool {
        self.key.is_some()
            || self.mover.is_some()
            || self.motion.is_some()
            || self.ai.is_some()
            || self.ai_state.is_some()
            || self.belligerence.is_some()
    }
}

/// Offsets inside a `.dyo` mover record (from its type word): `m_dwIndex`, `dwMotion`, `dwAIInterface`, `dwAI2`,
/// the character key (`char[32]`) and `m_dwBelligerence`.
const REC_INDEX_AT: usize = 48;
const REC_MOTION_AT: usize = 52;
const REC_AI_AT: usize = 56;
const REC_AI2_AT: usize = 60;
const MOVER_KEY_AT: usize = 160;
const MOVER_BELLI_AT: usize = 192;

/// Writes `v` at `at + off` of `buf` and records the range.
fn put_u32(
    buf: &mut [u8],
    at: usize,
    off: usize,
    v: u32,
    fields: &mut Vec<std::ops::Range<usize>>,
) -> Result<()> {
    buf.get_mut(at + off..at + off + 4)
        .ok_or_else(|| anyhow!("the record is cut off"))?
        .copy_from_slice(&v.to_le_bytes());
    fields.push(at + off..at + off + 4);
    Ok(())
}

fn placement_summary(r: &ObjRecord) -> Value {
    let mut v = json!({"pos": r.base.absolute_position(None), "angle": r.base.angle});
    if let Some(m) = r.mover() {
        v["key"] = json!(String::from_utf8_lossy(m.character_key.as_bytes()));
        v["mover"] = json!(r.base.index);
        v["motion"] = json!(r.base.motion);
        v["ai"] = json!(r.base.ai_interface);
        v["ai_state"] = json!(r.base.ai2);
        v["belligerence"] = json!(m.belligerence);
    }
    v
}

/// Moves or turns record `id` (its place in the world's `.dyo`: an NPC or a ctrl, as `point` / `area` / `find`
/// list it) of `world`. Only that record's yaw and position bytes change (`patch_dyo_placement`); the result is
/// parsed again and must differ from the original in exactly those fields of that record, else nothing is
/// written. Without `save` it is a dry run.
pub fn npc_edit(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: usize,
    edit: PlacementEdit,
    save: bool,
) -> Result<Value> {
    if edit.pos.is_none() && edit.angle.is_none() && !edit.has_props() {
        bail!(
            "nothing to change: give pos, angle, key, mover, motion, ai, ai_state or belligerence"
        );
    }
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
    let size = [
        (folder.settings.size.0 * 128 * folder.settings.mpu) as f32,
        (folder.settings.size.1 * 128 * folder.settings.mpu) as f32,
    ];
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
    let offsets = dyo_record_offsets(&file).map_err(|e| anyhow!("{path}: {e}"))?;
    let at = offsets[id];

    let mut warnings = Vec::new();
    if let Some(p) = edit.pos {
        if p.iter().any(|v| !v.is_finite()) {
            bail!("position {p:?} is not a number");
        }
        if p[0] < 0.0 || p[2] < 0.0 || p[0] > size[0] || p[2] > size[1] {
            bail!(
                "position {p:?} leaves the world (0, 0 to {}, {})",
                size[0],
                size[1]
            );
        }
    }
    let angle = match edit.angle {
        Some(a) if !a.is_finite() => bail!("angle {a} is not a number"),
        Some(a) => {
            let n = a.rem_euclid(360.0);
            if (n - a).abs() > 1e-4 {
                warnings.push(format!("angle {a} written as {n} (0 to 360)"));
            }
            Some(n)
        }
        None => None,
    };
    // x 4 and / 4 are exact in f32: a kept axis gives back the stored bytes
    let stored = edit.pos.map(|p| {
        let p = keep_unmoved_axes(p, old.base.absolute_position(None));
        [p[0] / OLD_MPU, p[1], p[2] / OLD_MPU]
    });
    let mut new_bytes =
        patch_dyo_placement(&bytes, at, angle, stored).map_err(|e| anyhow!("{path}: {e}"))?;
    let mut prop_fields: Vec<std::ops::Range<usize>> = Vec::new();
    let mut want_props = old.clone();
    if edit.has_props() {
        if old.obj_type != OT_MOVER {
            bail!(
                "record {id} is not a mover: key, mover, motion, AI and belligerence are mover fields"
            );
        }
        let f = &mut prop_fields;
        if let Some(m) = edit.mover {
            if pd.game.movers.get(m).is_none() {
                bail!("mover {m} is not a known mover of this profile");
            }
            put_u32(&mut new_bytes, at, REC_INDEX_AT, m, f)?;
            want_props.base.index = m;
        }
        if let Some(v) = edit.motion {
            put_u32(&mut new_bytes, at, REC_MOTION_AT, v, f)?;
            want_props.base.motion = v;
        }
        if let Some(v) = edit.ai {
            put_u32(&mut new_bytes, at, REC_AI_AT, v, f)?;
            want_props.base.ai_interface = v;
        }
        if let Some(v) = edit.ai_state {
            put_u32(&mut new_bytes, at, REC_AI2_AT, v, f)?;
            want_props.base.ai2 = v;
        }
        if let Some(v) = edit.belligerence {
            put_u32(&mut new_bytes, at, MOVER_BELLI_AT, v, f)?;
            if let ObjExt::Mover(m) = &mut want_props.ext {
                m.belligerence = v;
            }
        }
        if let Some(k) = &edit.key {
            let k = k.trim();
            if !k.is_ascii() || k.len() > 31 {
                bail!("character key {k:?}: plain ASCII, at most 31 characters");
            }
            if !k.is_empty() && pd.game.npc(k).is_none() {
                warnings.push(format!(
                    "character key {k:?} is not in character.inc: the game places no NPC for it"
                ));
            }
            // the key's own 32 bytes, zero-padded (the record's other bytes stay)
            let mut field = [0u8; 32];
            field[..k.len()].copy_from_slice(k.as_bytes());
            new_bytes
                .get_mut(at + MOVER_KEY_AT..at + MOVER_KEY_AT + 32)
                .ok_or_else(|| anyhow!("{path}: record {id} is cut off"))?
                .copy_from_slice(&field);
            f.push(at + MOVER_KEY_AT..at + MOVER_KEY_AT + 32);
            if let ObjExt::Mover(m) = &mut want_props.ext {
                m.character_key =
                    flyff_formats::raw::RawStr(k.as_bytes().to_vec().into_boxed_slice());
            }
        }
    }

    // The check: the same records, only this one's yaw and position as asked; no byte outside those fields.
    let after = flyff_formats::dyo::parse(&new_bytes)
        .map_err(|e| anyhow!("internal check failed: the patched {path} does not parse: {e}"))?
        .value;
    let mut want = want_props;
    if let Some(a) = angle {
        want.base.angle = a;
    }
    if let Some(s) = stored {
        want.base.pos_stored = s;
    }
    let mut fields = vec![
        at + DYO_ANGLE_AT..at + DYO_ANGLE_AT + 4,
        at + DYO_POS_AT..at + DYO_POS_AT + 12,
    ];
    fields.extend(prop_fields);
    let outside_same = bytes.len() == new_bytes.len()
        && bytes
            .iter()
            .zip(&new_bytes)
            .enumerate()
            .all(|(i, (a, b))| a == b || fields.iter().any(|f| f.contains(&i)));
    let others_same = after.records.len() == file.records.len()
        && after.terminator == file.terminator
        && after
            .records
            .iter()
            .zip(&file.records)
            .enumerate()
            .all(|(i, (a, b))| i == id || a == b);
    if !outside_same || !others_same || after.records[id] != want {
        bail!(
            "internal check failed: the patched {path} does not parse back to the edit (nothing written)"
        );
    }

    let name = if let Some(m) = old.mover() {
        let key = String::from_utf8_lossy(m.character_key.as_bytes()).into_owned();
        pd.game
            .npc(&key)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| pd.object_name(OT_MOVER, old.base.index))
    } else {
        pd.object_name(old.obj_type, old.base.index)
    };
    let mut out = json!({
        "profile": pd.paths.name,
        "world": folder.name,
        "file": path,
        "id": id,
        "what": name,
        "offset": at,
        "before": placement_summary(old),
        "after": placement_summary(&after.records[id]),
        "warnings": warnings,
    });
    if new_bytes == bytes {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let rep = layer
        .save_group(
            &pd.vfs,
            &format!("NPC #{id} {}", out["what"].as_str().unwrap_or("")),
            &[(path.clone(), new_bytes.clone())],
        )?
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

fn region_summary(r: &RegionDef) -> Value {
    let mut o = json!({
        "pos": r.pos,
        "rect": r.rect,
        "attribute": format!("{:#x}", r.attribute),
        "tele_world": r.tele_world,
        "tele_pos": r.tele_pos,
        "music": r.music,
        "direct_music": r.direct_music,
        "script": r.script,
        "sound": r.sound,
        "key": r.key,
        "target_key": r.target_key,
    });
    if let Some(q) = &r.req {
        o["req"] = req_json(q);
    }
    o
}

/// A region's entry requirements for answers: `null` for "none" (`u32::MAX`, -1). For the format's `RegionReq`
/// and the data layer's (the same fields).
macro_rules! req_json_of {
    ($q:expr) => {{
        let q = $q;
        let u = |v: u32| if v == u32::MAX { Value::Null } else { json!(v) };
        let i = |v: i32| if v < 0 { Value::Null } else { json!(v) };
        json!({
            "item": u(q.item),
            "item_count": u(q.item_count),
            "min_level": u(q.min_level),
            "max_level": u(q.max_level),
            "quest": i(q.quest),
            "quest_flag": i(q.quest_flag),
            "job": i(q.job),
            "gender": i(q.gender),
            "check_party": q.check_party,
            "check_guild": q.check_guild,
            "chao_key": q.chao_key,
        })
    }};
}

pub(crate) fn req_json(q: &flyff_formats::world_text::RegionReq) -> Value {
    req_json_of!(q)
}

pub(crate) fn req_json_data(q: &flyff_data::worlds::RegionReq) -> Value {
    req_json_of!(q)
}

/// Edits region `id` (its place among the `.rgn`'s regions, as the read tools list it) of `world`: position,
/// rect, attribute flags, teleport target. Only the record's first line is patched (its title and description
/// blocks stay); the file is parsed again and only that region may differ. Without `save` it is a dry run.
pub fn region_edit(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: usize,
    edit: &RegionEdit,
    save: bool,
) -> Result<Value> {
    if edit.is_empty() {
        bail!(
            "nothing to change: give pos, rect, attribute, tele_world, tele_pos, music, direct_music, script, sound, key, target_key or a req_* field"
        );
    }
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
    let size = [
        (folder.settings.size.0 * 128 * folder.settings.mpu) as i32,
        (folder.settings.size.1 * 128 * folder.settings.mpu) as i32,
    ];
    let path = format!("World/{0}/{0}.rgn", folder.name);
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist"))?;
    let (file, spans) = parse_rgn_bytes(&bytes, &path);
    if file.regions.len() != folder.regions.len() {
        bail!(
            "{path} has {} regions on disk but {} were loaded: the file changed outside the editor; call again",
            file.regions.len(),
            folder.regions.len()
        );
    }
    let old = file.regions.get(id).ok_or_else(|| {
        anyhow!(
            "no region {id} in {path} (it has {}): take the id from point, area or find",
            file.regions.len()
        )
    })?;
    if old.version != 3 {
        bail!(
            "region {id} is a region{} record: only region3 lines can be patched",
            old.version
        );
    }
    let line_no = spans.regions[id].first;

    let mut edit = edit.clone();
    let mut warnings = Vec::new();
    if let Some(r) = edit.rect {
        let n = [
            r[0].min(r[2]),
            r[1].min(r[3]),
            r[0].max(r[2]),
            r[1].max(r[3]),
        ];
        if n != r {
            warnings.push(format!(
                "rect {r:?} reordered to {n:?} ([x1, z1, x2, z2], low corner first)"
            ));
        }
        if n[0] < 0 || n[1] < 0 || n[2] > size[0] || n[3] > size[1] {
            bail!(
                "rect {n:?} leaves the world (0, 0 to {}, {})",
                size[0],
                size[1]
            );
        }
        edit.rect = Some(n);
    }
    if let Some(p) = edit.pos {
        if p[0] < 0.0 || p[2] < 0.0 || p[0] > size[0] as f32 || p[2] > size[1] as f32 {
            bail!("position {p:?} leaves the world");
        }
        edit.pos = Some(keep_unmoved_axes(p, old.pos));
    }
    if let Some(p) = edit.tele_pos {
        edit.tele_pos = Some(keep_unmoved_axes(p, old.tele_pos));
    }
    let want = edit.apply(old);
    if want.tele_world != 0 && want.tele_pos == [0.0; 3] {
        warnings.push("a teleport world without a teleport position (0, 0, 0)".to_owned());
    }

    let old_line =
        line_text(&bytes, line_no).ok_or_else(|| anyhow!("{path}: line {line_no} is missing"))?;
    let new_line =
        patch_region_line(&old_line, &edit).map_err(|e| anyhow!("{path}:{line_no}: {e}"))?;
    let new_bytes = replace_line(&bytes, line_no, &new_line).map_err(|e| anyhow!("{path}: {e}"))?;
    let (after, _) = parse_rgn_bytes(&new_bytes, &path);
    let mut got = after.regions.get(id).cloned();
    if let (Some(g), Some(p)) = (got.as_mut(), edit.pos)
        && (0..3).all(|k| close(g.pos[k], p[k]))
    {
        g.pos = want.pos;
    }
    if let (Some(g), Some(p)) = (got.as_mut(), edit.tele_pos)
        && (0..3).all(|k| close(g.tele_pos[k], p[k]))
    {
        g.tele_pos = want.tele_pos;
    }
    let others_same = after.respawns == file.respawns
        && after.regions.len() == file.regions.len()
        && after
            .regions
            .iter()
            .zip(&file.regions)
            .enumerate()
            .all(|(i, (a, b))| i == id || a == b);
    if !others_same || got.as_ref() != Some(&want) {
        bail!(
            "internal check failed: the patched {path} does not parse back to the edit (nothing written)"
        );
    }

    let mut out = json!({
        "profile": pd.paths.name,
        "world": folder.name,
        "file": path,
        "id": id,
        "kind": super::query::region_kind(old.index),
        "line": line_no,
        "before": region_summary(old),
        "after": region_summary(&after.regions[id]),
        "diff": {"-": old_line, "+": new_line},
        "warnings": warnings,
    });
    if !old.key.is_empty() {
        out["key"] = json!(old.key);
    }
    if new_line == old_line {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let rep = layer
        .save_group(
            &pd.vfs,
            &format!("region #{id} {}", out["kind"].as_str().unwrap_or("")),
            &[(path.clone(), new_bytes.clone())],
        )?
        .remove(0);
    let name = pd.paths.name.clone();
    drop(pd);
    t.forget(&name);
    out["saved"] = json!({
        "file": rep.file.display().to_string(),
        "snapshot": rep.snapshot.map(|p| p.display().to_string()),
        "first_edit": rep.first_edit,
        "base_warning": rep.base_warning,
        "note": "restart the game server to see it in game",
    });
    Ok(out)
}

/// What `object_edit` changes of a static object (`.lnd`): the world position, the yaw, pitch and roll in degrees,
/// the scale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ObjectEdit {
    pub pos: Option<[f32; 3]>,
    pub angle: Option<f32>,
    /// Pitch in degrees as stored (`vAxis.x`; the renderer turns by `-pitch` about x, `ObjBase::yaw_pitch_roll_deg`).
    pub pitch: Option<f32>,
    /// Roll in degrees as stored (`vAxis.z`).
    pub roll: Option<f32>,
    pub scale: Option<[f32; 3]>,
}

/// A pitch or roll as written: wrapped into -180..180 (the data holds small tilts either side of 0); a warning when
/// the value changed by it.
pub(crate) fn tilt_value(name: &str, v: f32, warnings: &mut Vec<String>) -> Result<f32> {
    if !v.is_finite() {
        bail!("{name} {v} is not a number");
    }
    let n = (v + 180.0).rem_euclid(360.0) - 180.0;
    if (n - v).abs() > 1e-4 {
        warnings.push(format!("{name} {v} written as {n} (-180 to 180)"));
    }
    Ok(n)
}

fn object_summary(r: &ObjRecord, pl: &Placement) -> Value {
    json!({
        "pos": r.base.absolute_position(Some(pl)),
        "angle": r.base.angle,
        "pitch": r.base.axis[0],
        "roll": r.base.axis[2],
        "scale": r.base.scale,
    })
}

/// Moves, turns or scales static object `ordinal` of land `(land_x, land_z)` of `world` (the `land` and
/// `ordinal` that `point` / `area` list). Only that record's yaw, position and scale bytes change; the object
/// must stay on its land (moving it to another land would change two files' object tables: not done yet). The
/// land file is parsed again and must differ in exactly the asked fields of that record. Without `save` it is a
/// dry run.
#[allow(clippy::too_many_arguments)] // the record's address is land + ordinal + kind
pub fn object_edit(
    t: &WorldTools,
    profile: &str,
    world: &str,
    land: (u16, u16),
    ordinal: usize,
    kind: &str,
    edit: ObjectEdit,
    save: bool,
) -> Result<Value> {
    use flyff_assets::build::collision as coll;
    use flyff_formats::writer::LndTable;
    let (_, table) = super::place::kind_of(kind)?;
    if edit == ObjectEdit::default() {
        bail!("nothing to change: give pos, angle, pitch, roll or scale");
    }
    let pd = t.profile(profile)?;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let (key, _) = pd.folder_key(world)?;
    let dims = coll::world_dims(&pd.game, &key).map_err(|e| anyhow!("{e}"))?;
    if land.0 >= dims.lands_w || land.1 >= dims.lands_h {
        bail!(
            "land {land:?} is outside the world ({} x {} lands)",
            dims.lands_w,
            dims.lands_h
        );
    }
    let path = coll::lnd_path(&key, land.0, land.1);
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist"))?;
    let opts = LandOptions {
        layers: LayerMode::Skip,
    };
    let view = LandView::parse(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
    let file = view
        .to_owned_with(&opts)
        .map_err(|e| anyhow!("{path}: {e}"))?;
    let records_of = |f: &flyff_formats::lnd::LandFile| match table {
        LndTable::Objects => f.objects.clone(),
        LndTable::Sfx => f.sfx.clone().unwrap_or_default(),
    };
    let records = records_of(&file);
    let old = records.get(ordinal).ok_or_else(|| {
        anyhow!(
            "no {kind} {ordinal} on land {land:?} (it has {}): take it from point or area",
            records.len()
        )
    })?;
    let table_at = match table {
        LndTable::Objects => view.objects_offset(),
        LndTable::Sfx => view.sfx_offset().unwrap_or(0),
    };
    let offsets = lnd_object_offsets(&records, table_at).map_err(|e| anyhow!("{path}: {e}"))?;
    let at = offsets[ordinal];
    let pl = Placement {
        land_x: i32::from(land.0),
        land_z: i32::from(land.1),
        mpu: u32::from(dims.mpu),
    };
    let span = 128.0 * f32::from(dims.mpu);
    let origin = [f32::from(land.0) * span, f32::from(land.1) * span];
    let old_abs = old.base.absolute_position(Some(&pl));

    let mut warnings = Vec::new();
    let stored = match edit.pos {
        None => None,
        Some(p) => {
            if p.iter().any(|v| !v.is_finite()) {
                bail!("position {p:?} is not a number");
            }
            let p = keep_unmoved_axes(p, old_abs);
            let land_of = |x: f32, z: f32| ((x / span).floor(), (z / span).floor());
            if land_of(p[0], p[2]) != land_of(old_abs[0], old_abs[2]) {
                // another land: the record moves from one land file's table to the other's
                return super::place::object_move_land(
                    t, profile, world, land, ordinal, kind, p, edit, save,
                );
            }
            Some([
                (p[0] - origin[0]) / OLD_MPU,
                p[1],
                (p[2] - origin[1]) / OLD_MPU,
            ])
        }
    };
    let angle = match edit.angle {
        Some(a) if !a.is_finite() => bail!("angle {a} is not a number"),
        Some(a) => {
            let n = a.rem_euclid(360.0);
            if (n - a).abs() > 1e-4 {
                warnings.push(format!("angle {a} written as {n} (0 to 360)"));
            }
            Some(n)
        }
        None => None,
    };
    if let Some(s) = edit.scale {
        if s.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            bail!("scale {s:?}: every axis must be above 0");
        }
        if s.iter().any(|v| *v > 20.0) {
            warnings.push(format!("scale {s:?}: more than 20 times its size"));
        }
    }
    let pitch = edit
        .pitch
        .map(|v| tilt_value("pitch", v, &mut warnings))
        .transpose()?;
    let roll = edit
        .roll
        .map(|v| tilt_value("roll", v, &mut warnings))
        .transpose()?;
    let new_bytes = patch_record_placement(&bytes, at, angle, stored, edit.scale)
        .and_then(|b| patch_record_tilt(&b, at, pitch, roll))
        .map_err(|e| anyhow!("{path}: {e}"))?;

    // The check: same objects and sfx, this one as asked; no byte outside its placement fields.
    let after_view = LandView::parse(&new_bytes)
        .map_err(|e| anyhow!("internal check failed: the patched {path} does not parse: {e}"))?;
    let after = after_view
        .to_owned_with(&opts)
        .map_err(|e| anyhow!("internal check failed: {e}"))?;
    let mut want = old.clone();
    if let Some(a) = angle {
        want.base.angle = a;
    }
    if let Some(s) = stored {
        want.base.pos_stored = s;
    }
    if let Some(s) = edit.scale {
        want.base.scale = s;
    }
    if let Some(v) = pitch {
        want.base.axis[0] = v;
    }
    if let Some(v) = roll {
        want.base.axis[2] = v;
    }
    let fields = [
        at + DYO_ANGLE_AT..at + DYO_ANGLE_AT + 4,
        at + REC_PITCH_AT..at + REC_PITCH_AT + 4,
        at + REC_ROLL_AT..at + REC_ROLL_AT + 4,
        at + DYO_POS_AT..at + DYO_POS_AT + 12,
        at + REC_SCALE_AT..at + REC_SCALE_AT + 12,
    ];
    let outside_same = bytes.len() == new_bytes.len()
        && bytes
            .iter()
            .zip(&new_bytes)
            .enumerate()
            .all(|(i, (a, b))| a == b || fields.iter().any(|f| f.contains(&i)));
    let after_records = records_of(&after);
    let other_same = match table {
        LndTable::Objects => after.sfx == file.sfx,
        LndTable::Sfx => after.objects == file.objects,
    };
    let others_same = other_same
        && after.heights == file.heights
        && after_records.len() == records.len()
        && after_records
            .iter()
            .zip(&records)
            .enumerate()
            .all(|(i, (a, b))| i == ordinal || a == b);
    if !outside_same || !others_same || after_records[ordinal] != want {
        bail!(
            "internal check failed: the patched {path} does not parse back to the edit (nothing written)"
        );
    }

    let mut out = json!({
        "profile": pd.paths.name,
        "world": key,
        "file": path,
        "land": [land.0, land.1],
        "ordinal": ordinal,
        "model": pd.object_name(old.obj_type, old.base.index),
        "offset": at,
        "before": object_summary(old, &pl),
        "after": object_summary(&after_records[ordinal], &pl),
        "warnings": warnings,
    });
    if new_bytes == bytes {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let rep = layer
        .save_group(
            &pd.vfs,
            &format!(
                "object {} (land {}-{} #{ordinal})",
                out["model"].as_str().unwrap_or(""),
                land.0,
                land.1
            ),
            &[(path.clone(), new_bytes.clone())],
        )?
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
