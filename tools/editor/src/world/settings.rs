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
    let first = |l: &crate::data::text::Line| -> String {
        f.line_text(*l)
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_owned()
    };
    // The blocks: (begin line index, end line index, id).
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
                .find(|l| first(l) == "C_id")
                .and_then(|l| f.line_text(*l).split_whitespace().nth(1))
                .and_then(|v| v.parse::<u32>().ok());
            blocks.push((b, i, cid));
        }
    }
    let (b, e, _) = *blocks
        .iter()
        .find(|(_, _, c)| *c == Some(id))
        .ok_or_else(|| {
            anyhow!(
                "{path} has no continent {id} (ids: {:?})",
                blocks.iter().filter_map(|x| x.2).collect::<Vec<_>>()
            )
        })?;
    let nl = if f.text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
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
    let mut out = json!({"profile": pd.paths.name, "world": folder.name, "file": path, "continent": id, "diff": diff});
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
            &format!("{path} continent {id}"),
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
