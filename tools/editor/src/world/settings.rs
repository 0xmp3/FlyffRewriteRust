//! The world's own settings (`<folder>.wld`, ATools' World menu): light, fog, music, PK mode, flying, indoor, the
//! revival place and the sky textures. The `.wld` is a text file of `key values` lines; an edit patches the values of
//! the key's line (or adds the line when the file has none), keeps every other byte, and is checked by the game's
//! own loader like a data edit (`crate::data::check`): the answer names what the game reads differently.
//!
//! The game reads the keys case-sensitively (`lightDir`, `fogSetting`, `MPU`; `flyff_formats::world_text::wld`), so
//! the patcher matches them exactly. `size` and `MPU` are not editable here (they shape the land grid).

use super::WorldTools;
use crate::data::check;
use crate::data::text::TextFile;
use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value, json};

/// The editable keys, in the order of the game's files, and how their values are written.
const KEYS: &[(&str, &str)] = &[
    ("indoor", "0 or 1: an indoor world (no sky, no weather)"),
    ("ambient", "colour 0xAARRGGBB or #rrggbb: the ambient light"),
    ("fly", "0 or 1: flying allowed"),
    (
        "revival",
        "[world id, \"region key\"]: where the dead revive",
    ),
    ("diffuse", "colour 0xAARRGGBB or #rrggbb: the sun's light"),
    (
        "lightDir",
        "[x, y, z]: the sun's direction (0 0 0: the default)",
    ),
    ("fogSetting", "[start, end, density]: fog in metres"),
    ("bgm", "music id (0: none)"),
    ("pkmode", "PK mode flags (a number)"),
    (
        "sky",
        "[day, evening, night] texture names (\"default\" keeps the built-in)",
    ),
    ("cloud", "[day, evening, night] cloud texture names"),
    ("sun", "texture name"),
    ("moon", "texture name"),
];

/// The values of `key` as the line's text (after the key).
fn format_value(key: &str, v: &Value) -> Result<String> {
    let num = |v: &Value| -> Result<f64> {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
            .ok_or_else(|| anyhow!("{key}: {v} is not a number"))
    };
    let arr = |n: usize| -> Result<Vec<Value>> {
        let a = v
            .as_array()
            .ok_or_else(|| anyhow!("{key}: give an array of {n}"))?;
        if a.len() != n {
            bail!("{key}: give an array of {n}");
        }
        Ok(a.clone())
    };
    let name = |v: &Value| -> Result<String> {
        let s = v
            .as_str()
            .ok_or_else(|| anyhow!("{key}: {v} is not a name"))?;
        if s.is_empty() || !s.is_ascii() || s.contains([' ', '\t', '"', ',']) {
            bail!("{key}: {s:?} must be one ASCII word");
        }
        Ok(s.to_owned())
    };
    Ok(match key {
        "indoor" | "fly" => {
            let b = v
                .as_bool()
                .or_else(|| v.as_i64().map(|n| n != 0))
                .ok_or_else(|| anyhow!("{key}: give true / false"))?;
            u8::from(b).to_string()
        }
        "bgm" | "pkmode" => {
            let n = num(v)?;
            if n < 0.0 || n.fract() != 0.0 || n > f64::from(u32::MAX) {
                bail!("{key}: {n} is not a whole number");
            }
            format!("{n}")
        }
        "ambient" | "diffuse" => {
            let s = v
                .as_str()
                .ok_or_else(|| anyhow!("{key}: give 0xAARRGGBB or #rrggbb"))?;
            let n = if let Some(h) = s.strip_prefix('#') {
                if h.len() != 6 {
                    bail!("{key}: #rrggbb has 6 digits");
                }
                0xFF00_0000 | u32::from_str_radix(h, 16).map_err(|_| anyhow!("{key}: {s}"))?
            } else {
                let h = s
                    .strip_prefix("0x")
                    .or_else(|| s.strip_prefix("0X"))
                    .ok_or_else(|| anyhow!("{key}: give 0xAARRGGBB or #rrggbb"))?;
                u32::from_str_radix(h, 16).map_err(|_| anyhow!("{key}: {s}"))?
            };
            format!("0x{n:08x}")
        }
        "lightDir" | "fogSetting" => {
            let a = arr(3)?;
            let mut out = Vec::new();
            for x in &a {
                let n = num(x)?;
                if !n.is_finite() {
                    bail!("{key}: {n} is not a number");
                }
                out.push(format!("{n:.3}"));
            }
            if key == "fogSetting" {
                let (s, e) = (num(&a[0])?, num(&a[1])?);
                if s < 0.0 || e <= s {
                    bail!(
                        "{key}: the fog's end ({e}) must lie past its start ({s}) and the start at 0 or more"
                    );
                }
            }
            out.join(" ")
        }
        "revival" => {
            let a = arr(2)?;
            let w = num(&a[0])?;
            let k = a[1]
                .as_str()
                .ok_or_else(|| anyhow!("revival: the key is a string"))?;
            if k.contains('"') || !k.is_ascii() {
                bail!("revival: {k:?} must be ASCII without quotes");
            }
            format!("{w} \"{k}\"")
        }
        "sky" | "cloud" => {
            let a = arr(3)?;
            a.iter().map(name).collect::<Result<Vec<_>>>()?.join(" ")
        }
        "sun" | "moon" => name(v)?,
        "size" | "MPU" => bail!("{key} shapes the land grid and is not edited here"),
        k => bail!(
            "unknown key {k:?}: {}",
            KEYS.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", ")
        ),
    })
}

/// Shows a world's settings (no `set`), or changes them (`set`: key to value; a dry run unless `save`).
pub fn world_settings(
    t: &WorldTools,
    profile: &str,
    world: &str,
    set: Option<&Map<String, Value>>,
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let (key, _) = pd.folder_key(world)?;
    let folder = pd
        .game
        .worlds
        .folders
        .get(&key)
        .ok_or_else(|| anyhow!("{key} is not a loadable world folder"))?;
    let path = format!("World/{0}/{0}.wld", folder.name);
    let settings = serde_json::to_value(&folder.settings)?;
    let mut out = json!({
        "profile": pd.paths.name,
        "world": folder.name,
        "file": path,
        "settings": settings,
        "continents": serde_json::to_value(&folder.continents)?,
        "keys": KEYS.iter().map(|(k, d)| json!({"key": k, "value": d})).collect::<Vec<_>>(),
    });
    let Some(set) = set.filter(|s| !s.is_empty()) else {
        return Ok(out);
    };
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist"))?;
    let f = TextFile::decode(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
    let lines = f.lines();
    let crlf = f.text.contains("\r\n");
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut appended = String::new();
    let mut diff = Vec::new();
    for (k, v) in set {
        let values = format_value(k, v)?;
        f.check_value(&values)?;
        // the key's line: its first token is exactly the key
        let hit = lines.iter().find(|l| {
            let s = f.line_text(**l);
            s.split_whitespace().next() == Some(k.as_str())
        });
        match hit {
            Some(l) => {
                let s = f.line_text(*l);
                let lead = s.len() - s.trim_start().len();
                let after_key = lead + k.len();
                let rest = &s[after_key..];
                let gap = rest.len() - rest.trim_start().len();
                let trail = rest.len() - rest.trim_end().len();
                let start = l.start + after_key + gap.min(rest.len());
                let end = (l.start + s.len() - trail).max(start);
                let sep = if gap == 0 { " " } else { "" };
                diff.push(json!({"line": l.number, "-": s, "+": format!("{}{}{sep}{values}{}", &s[..after_key], &rest[..gap], &rest[rest.len() - trail..])}));
                edits.push((start, end, format!("{sep}{values}")));
            }
            None => {
                let nl = if crlf { "\r\n" } else { "\n" };
                appended.push_str(&format!("{k} {values}{nl}"));
                diff.push(json!({"line": "new", "+": format!("{k} {values}")}));
            }
        }
    }
    let mut nf = f.with_edits(&edits)?;
    if !appended.is_empty() {
        if !nf.text.is_empty() && !nf.text.ends_with('\n') {
            nf.text.push_str(if crlf { "\r\n" } else { "\n" });
        }
        nf.text.push_str(&appended);
    }
    let new_bytes = nf.encode()?;
    out["diff"] = json!(diff);
    if new_bytes == bytes {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    let checked = check::load_with(&pd, &[(path.clone(), new_bytes.clone())])?;
    let (changes, more) = check::game_diff(&pd.game, &checked.game, 40)?;
    let mut game = json!({"changes": changes});
    if more > 0 {
        game["more_changes"] = json!(more);
    }
    if !checked.new_issues.is_empty() {
        game["new_issues"] = json!(checked.new_issues);
    }
    if changes.is_empty() {
        game["note"] = json!("the game's loader reads no difference");
    }
    out["game"] = game;
    if checked.new_issues.iter().any(|i| check::is_error(i)) {
        out["refused"] =
            json!("the game's loader reports new errors with this edit: nothing is written");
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
            &format!("{path} settings"),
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
        "note": "restart the game server and reload the client to see it",
    });
    Ok(out)
}

/// The keys of a continent block, and how their values are written.
fn format_continent(key: &str, v: &Value) -> Result<(&'static str, String)> {
    let num = |v: &Value| -> Result<f64> {
        v.as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| anyhow!("{key}: {v} is not a number"))
    };
    let flag = |v: &Value| -> Result<String> {
        let b = v
            .as_bool()
            .or_else(|| v.as_i64().map(|n| n != 0))
            .ok_or_else(|| anyhow!("{key}: give true / false"))?;
        Ok(u8::from(b).to_string())
    };
    let floats = |n: usize| -> Result<String> {
        let a = v
            .as_array()
            .filter(|a| a.len() == n)
            .ok_or_else(|| anyhow!("{key}: give an array of {n} numbers"))?;
        Ok(a.iter()
            .map(|x| num(x).map(|f| format!("{f:.6}")))
            .collect::<Result<Vec<_>>>()?
            .join(" "))
    };
    let texture = || -> Result<String> {
        let a = v
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or_else(|| anyhow!("{key}: give [on, \"texture\"]"))?;
        let name = a[1]
            .as_str()
            .filter(|s| !s.is_empty() && s.is_ascii() && !s.contains([' ', '\t', '"']))
            .ok_or_else(|| anyhow!("{key}: the texture is one ASCII word"))?;
        Ok(format!("{} {name}", flag(&a[0])?))
    };
    Ok(match key {
        "town" => ("TOWN", flag(v)?),
        "use_envir" => ("C_useEnvir", flag(v)?),
        "use_real_data" => ("C_useRealData", flag(v)?),
        "name" => {
            let s = v
                .as_str()
                .filter(|s| !s.is_empty() && s.is_ascii() && !s.contains([' ', '\t', '"']))
                .ok_or_else(|| anyhow!("name: one ASCII word (the game reads one token)"))?;
            ("C_name", s.to_owned())
        }
        "weather" => {
            let n = num(v)?;
            if n < 0.0 || n.fract() != 0.0 {
                bail!("weather: a whole number");
            }
            ("C_weather", format!("{n}"))
        }
        "ambient" => ("C_ambient", floats(3)?),
        "diffuse" => ("C_diffuse", floats(3)?),
        "fog" => ("C_fogstartend", floats(2)?),
        "sky" => ("C_sky", texture()?),
        "cloud" => ("C_cloud", texture()?),
        "id" => bail!("id names the continent: not edited"),
        k => bail!(
            "unknown key {k:?}: town, name, use_envir, use_real_data, weather, ambient [r, g, b], diffuse [r, g, b], fog [start, end], sky [on, texture], cloud [on, texture]"
        ),
    })
}

/// The largest continent outline (`MAX_CONTINENT_VERTICES`).
const MAX_CONTINENT_VERTICES: usize = 100;

/// Changes one continent of a world's `.wld.cnt` (its `C_id` is `id`): the keys of `set` (each its line in the
/// block, added before the first `VERTEX` when missing) and / or a new outline (`vertices`: `[x, z]` or
/// `[x, y, z]`, replacing the block's `VERTEX` lines). A dry run unless `save`; checked by the game's loader.
pub fn continent_edit(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: u32,
    set: Option<&Map<String, Value>>,
    vertices: Option<&[Value]>,
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let (key, _) = pd.folder_key(world)?;
    let folder = pd
        .game
        .worlds
        .folders
        .get(&key)
        .ok_or_else(|| anyhow!("{key} is not a loadable world folder"))?;
    let path = format!("World/{0}/{0}.wld.cnt", folder.name);
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist: this world has no continents"))?;
    let f = TextFile::decode(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
    let lines = f.lines();
    let first = |l: &crate::data::text::Line| first_word(&f, l);
    let blocks = cnt_blocks(&f);
    let (b, e, _) = *blocks
        .iter()
        .find(|(_, _, c)| *c == Some(id))
        .ok_or_else(|| {
            anyhow!(
                "{path} has no continent {id} (ids: {:?})",
                blocks.iter().filter_map(|x| x.2).collect::<Vec<_>>()
            )
        })?;
    let nl = newline_of(&f);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut diff = Vec::new();
    let first_vertex = (b..e).find(|&i| first(&lines[i]) == "VERTEX").unwrap_or(e);
    let mut inserted = String::new();
    for (k, v) in set.into_iter().flatten() {
        let (word, values) = format_continent(k, v)?;
        f.check_value(&values)?;
        match (b + 1..e).find(|&i| first(&lines[i]) == word) {
            Some(i) => {
                let l = lines[i];
                let s = f.line_text(l);
                let lead = s.len() - s.trim_start().len();
                let start = l.start + lead + word.len();
                diff.push(json!({"line": l.number, "-": s, "+": format!("{}{word} {values}", &s[..lead])}));
                edits.push((start, l.end, format!(" {values}")));
            }
            None => {
                inserted.push_str(&format!("{word} {values}{nl}"));
                diff.push(json!({"line": "new", "+": format!("{word} {values}")}));
            }
        }
    }
    if !inserted.is_empty() {
        let at = lines[first_vertex].start;
        edits.push((at, at, inserted));
    }
    if let Some(vs) = vertices {
        let text = vertex_text(folder, vs, nl)?;
        let old: Vec<usize> = (b + 1..e)
            .filter(|&i| first(&lines[i]) == "VERTEX")
            .collect();
        // the outline's lines must be one run (they are in every file): replaced as a whole
        if let (Some(&lo), Some(&hi)) = (old.first(), old.last()) {
            if hi - lo + 1 != old.len() {
                bail!("continent {id}'s VERTEX lines are not one run: not edited");
            }
            let end = lines.get(hi + 1).map_or(f.text.len(), |l| l.start);
            diff.push(json!({"vertices": {"before": old.len(), "after": vs.len()}}));
            edits.push((lines[lo].start, end, text));
        } else {
            let at = lines[e].start;
            diff.push(json!({"vertices": {"before": 0, "after": vs.len()}}));
            edits.push((at, at, text));
        }
    }
    if edits.is_empty() {
        bail!("nothing to change: give `set` or `vertices`");
    }
    let nf = f.with_edits(&edits)?;
    let new_bytes = nf.encode()?;
    let out = json!({"profile": pd.paths.name, "world": folder.name, "file": path, "continent": id, "diff": diff});
    if new_bytes == bytes {
        let mut out = out;
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    let label = format!("{path} continent {id}");
    check_and_save(t, pd, &layer, &path, new_bytes, &label, out, save)
}

/// The first word of a line.
fn first_word(f: &TextFile, l: &crate::data::text::Line) -> String {
    f.line_text(*l)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_owned()
}

/// The line end the file uses (`\r\n` in the data, and for a new file).
fn newline_of(f: &TextFile) -> &'static str {
    if f.text.contains("\r\n") || !f.text.contains('\n') {
        "\r\n"
    } else {
        "\n"
    }
}

/// The continent blocks of a `.wld.cnt`: (`Continent BEGIN` line index, `Continent END` line index, its `C_id`).
fn cnt_blocks(f: &TextFile) -> Vec<(usize, usize, Option<u32>)> {
    let lines = f.lines();
    let mut blocks = Vec::new();
    let mut open: Option<usize> = None;
    for (i, l) in lines.iter().enumerate() {
        let s = f.line_text(*l);
        let w: Vec<&str> = s.split_whitespace().collect();
        if w.first() == Some(&"Continent") && w.get(1) == Some(&"BEGIN") {
            open = Some(i);
        } else if w.first() == Some(&"Continent")
            && w.get(1) == Some(&"END")
            && let Some(b) = open.take()
        {
            let cid = lines[b..i]
                .iter()
                .find(|l| first_word(f, l) == "C_id")
                .and_then(|l| f.line_text(*l).split_whitespace().nth(1))
                .and_then(|v| v.parse::<u32>().ok());
            blocks.push((b, i, cid));
        }
    }
    blocks
}

/// The `VERTEX` lines of an outline (`[x, z]` or `[x, y, z]` each, 3 to 100, inside the world).
fn vertex_text(
    folder: &flyff_data::worlds::WorldFolderData,
    vs: &[Value],
    nl: &str,
) -> Result<String> {
    if vs.len() < 3 || vs.len() > MAX_CONTINENT_VERTICES {
        bail!("an outline has 3 to {MAX_CONTINENT_VERTICES} vertices");
    }
    let (w, h) = (
        (folder.settings.size.0 * 128 * folder.settings.mpu) as f64,
        (folder.settings.size.1 * 128 * folder.settings.mpu) as f64,
    );
    let mut text = String::new();
    for v in vs {
        let a: Vec<f64> = v
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        let (x, y, z) = match a.as_slice() {
            [x, z] => (*x, 0.0, *z),
            [x, y, z] => (*x, *y, *z),
            _ => bail!("a vertex is [x, z] or [x, y, z]: {v}"),
        };
        if !(0.0..=w).contains(&x) || !(0.0..=h).contains(&z) {
            bail!("vertex ({x}, {z}) leaves the world");
        }
        text.push_str(&format!("VERTEX {x:.6} {y:.6} {z:.6}{nl}"));
    }
    Ok(text)
}

/// The game's loader over the new `.wld.cnt` (refused on a new error), then the dry run answer or the save.
#[allow(clippy::too_many_arguments)]
fn check_and_save(
    t: &WorldTools,
    pd: std::sync::Arc<super::ProfileData>,
    layer: &crate::layer::EditorLayer,
    path: &str,
    new_bytes: Vec<u8>,
    label: &str,
    mut out: Value,
    save: bool,
) -> Result<Value> {
    let checked = check::load_with(&pd, &[(path.to_owned(), new_bytes.clone())])?;
    let (changes, more) = check::game_diff(&pd.game, &checked.game, 40)?;
    let mut game = json!({"changes": changes});
    if more > 0 {
        game["more_changes"] = json!(more);
    }
    if !checked.new_issues.is_empty() {
        game["new_issues"] = json!(checked.new_issues);
    }
    out["game"] = game;
    if checked.new_issues.iter().any(|i| check::is_error(i)) {
        out["refused"] =
            json!("the game's loader reports new errors with this edit: nothing is written");
        return Ok(out);
    }
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let rep = layer
        .save_group(&pd.vfs, label, &[(path.to_owned(), new_bytes)])?
        .remove(0);
    let name = pd.paths.name.clone();
    drop(pd);
    t.forget(&name);
    out["saved"] = json!({
        "file": rep.file.display().to_string(),
        "first_edit": rep.first_edit,
        "base_warning": rep.base_warning,
        "note": "restart the game server and reload the client to see it",
    });
    Ok(out)
}

/// The world folder and the `.wld.cnt` of `world` as the layer holds it (`None`: the world has none yet).
fn cnt_file(
    pd: &super::ProfileData,
    world: &str,
) -> Result<(
    flyff_data::worlds::WorldFolderData,
    String,
    crate::layer::EditorLayer,
    Option<Vec<u8>>,
)> {
    let (key, _) = pd.folder_key(world)?;
    let folder = pd
        .game
        .worlds
        .folders
        .get(&key)
        .ok_or_else(|| anyhow!("{key} is not a loadable world folder"))?
        .clone();
    let path = format!("World/{0}/{0}.wld.cnt", folder.name);
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {} has no editor layer", pd.paths.name))?;
    let bytes = layer.read(&pd.vfs, &path)?;
    Ok((folder, path, layer, bytes))
}

/// Adds a continent to a world's `.wld.cnt` (ATools' continent dialog, "new"): a block at the end of the file (the
/// file is made when the world has none: `WORLD <folder>.wld`). `id` (the `C_id`, 1 to 255; the game names some in
/// `ContinentDef.h`, `CONT_FLARIS` = 1 ...) defaults to the lowest free one; `set` takes the keys of
/// `continent_edit` (name defaults to `Continent<id>`, town 0, own environment 0, real data 1 as every block of the
/// data has); `vertices` is the outline (3 to 100 points). A dry run unless `save`; checked by the game's loader.
#[allow(clippy::too_many_arguments)]
pub fn continent_add(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: Option<u32>,
    set: Option<&Map<String, Value>>,
    vertices: &[Value],
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let (folder, path, layer, bytes) = cnt_file(&pd, world)?;
    let new_file = bytes.is_none();
    let f = match &bytes {
        Some(b) => TextFile::decode(b).map_err(|e| anyhow!("{path}: {e}"))?,
        None => TextFile::decode(format!("WORLD {}.wld\r\n", folder.name).as_bytes())?,
    };
    let used: Vec<u32> = cnt_blocks(&f).iter().filter_map(|b| b.2).collect();
    let id = match id {
        Some(i) if !(1..=255).contains(&i) => {
            bail!("id {i}: 1 to 255 (the game keeps it in a byte)")
        }
        Some(i) if used.contains(&i) => bail!("continent {i} exists already (ids: {used:?})"),
        Some(i) => i,
        None => (1..=255)
            .find(|i| !used.contains(i))
            .ok_or_else(|| anyhow!("every id 1 to 255 is taken"))?,
    };
    let nl = newline_of(&f);
    // the keys in the order of the data's blocks; the environment keys only when given
    let mut vals: Vec<(&str, String)> = vec![
        ("TOWN", "0".into()),
        ("C_useEnvir", "0".into()),
        ("C_useRealData", "1".into()),
        ("C_name", format!("Continent{id}")),
    ];
    let mut extra = Vec::new();
    for (k, v) in set.into_iter().flatten() {
        let (word, values) = format_continent(k, v)?;
        f.check_value(&values)?;
        match vals.iter_mut().find(|(w, _)| *w == word) {
            Some(slot) => slot.1 = values,
            None => extra.push((word, values)),
        }
    }
    let mut block = String::from("Continent BEGIN");
    block.push_str(nl);
    for (w, v) in vals.iter().chain(&[("C_id", id.to_string())]).chain(&extra) {
        block.push_str(&format!("{w} {v}{nl}"));
    }
    block.push_str(&vertex_text(&folder, vertices, nl)?);
    block.push_str("Continent END");
    block.push_str(nl);
    let mut add = String::new();
    if !f.text.is_empty() && !f.text.ends_with('\n') {
        add.push_str(nl);
    }
    add.push_str(nl);
    add.push_str(&block);
    let end = f.text.len();
    let new_bytes = f.with_edits(&[(end, end, add)])?.encode()?;
    let out = json!({
        "profile": pd.paths.name, "world": folder.name, "file": path, "continent": id,
        "new_file": new_file, "block": block.lines().collect::<Vec<_>>(),
    });
    let label = format!("{path} new continent {id}");
    check_and_save(t, pd, &layer, &path, new_bytes, &label, out, save)
}

/// Deletes continent `id` from a world's `.wld.cnt` (ATools' continent dialog, "delete"): its block and the blank
/// line before it; every other byte stays. A dry run unless `save`; checked by the game's loader.
pub fn continent_delete(
    t: &WorldTools,
    profile: &str,
    world: &str,
    id: u32,
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let (folder, path, layer, bytes) = cnt_file(&pd, world)?;
    let bytes =
        bytes.ok_or_else(|| anyhow!("{path} does not exist: this world has no continents"))?;
    let f = TextFile::decode(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
    let lines = f.lines();
    let blocks = cnt_blocks(&f);
    let (b, e, _) = *blocks
        .iter()
        .find(|(_, _, c)| *c == Some(id))
        .ok_or_else(|| {
            anyhow!(
                "{path} has no continent {id} (ids: {:?})",
                blocks.iter().filter_map(|x| x.2).collect::<Vec<_>>()
            )
        })?;
    let name = (b..e)
        .find(|&i| first_word(&f, &lines[i]) == "C_name")
        .and_then(|i| {
            f.line_text(lines[i])
                .split_whitespace()
                .nth(1)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    // from the blank line before the block (when there is one) to the start of the line after END
    let from = if b > 0 && f.line_text(lines[b - 1]).trim().is_empty() {
        lines[b - 1].start
    } else {
        lines[b].start
    };
    let to = lines.get(e + 1).map_or(f.text.len(), |l| l.start);
    let new_bytes = f.with_edits(&[(from, to, String::new())])?.encode()?;
    let out = json!({
        "profile": pd.paths.name, "world": folder.name, "file": path, "continent": id, "name": name,
        "removed_lines": [lines[b].number, lines[e].number],
    });
    let label = format!("{path} delete continent {id}");
    check_and_save(t, pd, &layer, &path, new_bytes, &label, out, save)
}
