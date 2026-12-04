//! World edit operations (step 3 of `notes/editor-tools.md`): validate, patch the file's lines, check the result by
//! parsing it again, answer a diff; with `save`, write it through the editor layer and drop the loaded profile so
//! the next view reads the edit. The MCP and the HTTP page call these; neither front end holds rules of its own.
//!
//! Today: a respawn's position, count, respawn time, aggressive count and spawn rect (`.rgn`).

use super::WorldTools;
use anyhow::{Context, Result, anyhow, bail};
use flyff_common::defs::define::OT_MOVER;
pub use flyff_formats::world_text::rgn_patch::RespawnEdit;
use flyff_formats::world_text::rgn_patch::{line_text, patch_respawn_line, replace_line};
use flyff_formats::world_text::{RespawnDef, RgnFile, RgnSpans, parse_rgn_with_spans};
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
    json!({
        "pos": r.pos,
        "max_count": r.max_count,
        "respawn_s": r.time_s,
        "aggressive": r.max_attack_num,
        "rect": r.rect,
    })
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-3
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
        bail!("nothing to change: give pos, count, time, aggressive or rect");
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
    if let Some(p) = edit.pos
        && (p[0] < 0.0 || p[2] < 0.0 || p[0] > size[0] as f32 || p[2] > size[1] as f32)
    {
        bail!("position {p:?} leaves the world");
    }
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
    let rep = layer.save(&pd.vfs, &path, &new_bytes)?;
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
            Ok(json!({
                "profile": pd.paths.name,
                "layer": layer.root().display().to_string(),
                "files": files,
            }))
        }
        "revert" => {
            let p = path.context("`path` is required for revert")?;
            let snap = layer.revert(p)?;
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
        a => bail!("unknown action {a:?}: list or revert"),
    }
}
