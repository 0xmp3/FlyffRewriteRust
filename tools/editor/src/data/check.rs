//! The check of every data edit: the profile is loaded again by the game's own loader (`flyff_data::load_all`,
//! as the server does at start) with the patched file on top of the editor layer, and the result is compared
//! with the loaded profile. The answer names what the game reads differently and which loader warnings or
//! errors the edit added; an edit that adds an error is not saved.

use crate::world::ProfileData;
use anyhow::{Context, Result, anyhow};
use flyff_data::{DataOptions, GameData};
use flyff_script::Diagnostics;
use flyff_vfs::{Vfs, VfsConfig};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The loader's warnings and errors, as displayed (`Warning[...] file:line: message`).
pub fn issues(d: &Diagnostics) -> Vec<String> {
    d.items()
        .iter()
        .filter(|x| x.severity >= flyff_script::Severity::Warning)
        .map(ToString::to_string)
        .collect()
}

/// Whether an issue line is an error (or fatal).
pub fn is_error(issue: &str) -> bool {
    issue.starts_with("Error") || issue.starts_with("Fatal")
}

/// The result of loading a profile with one file replaced.
pub struct Checked {
    /// The game data as the server would load it.
    pub game: GameData,
    /// The loader's issues that the edit added (not in the profile's own load).
    pub new_issues: Vec<String>,
    /// The loader's issues of the profile that the edit removed.
    pub gone_issues: Vec<String>,
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &dest)?;
        } else {
            std::fs::copy(e.path(), &dest)?;
        }
    }
    Ok(())
}

/// A temporary folder, removed when dropped.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Multiset difference `a - b` of issue lines.
fn minus(a: &[String], b: &[String]) -> Vec<String> {
    let mut left: BTreeMap<&str, usize> = BTreeMap::new();
    for x in b {
        *left.entry(x).or_default() += 1;
    }
    let mut out = Vec::new();
    for x in a {
        match left.get_mut(x.as_str()) {
            Some(n) if *n > 0 => *n -= 1,
            _ => out.push(x.clone()),
        }
    }
    out
}

/// Loads profile `pd` again with `files` (paths and bytes) placed above its editor layer.
pub fn load_with(pd: &ProfileData, files: &[(String, Vec<u8>)]) -> Result<Checked> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = TempDir(
        std::env::temp_dir().join(format!("flyff-editor-check-{}-{stamp}", std::process::id())),
    );
    if let Some(l) = &pd.paths.layer {
        let d = l.data_dir();
        if d.is_dir() {
            copy_dir(&d, &tmp.0).context("copy the editor layer for the check")?;
        }
    }
    for (p, bytes) in files {
        let dest = tmp.0.join(p);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, bytes)?;
    }
    let mut cfg = VfsConfig::new(&pd.paths.resource);
    if let Some(o) = &pd.paths.overrides
        && o.is_dir()
    {
        cfg = cfg.with_overrides(o);
    }
    cfg = cfg.with_editor(&tmp.0);
    let vfs = Vfs::open_lenient(&cfg).context("open the check's file system")?;
    let opts = DataOptions {
        load_client_data: false,
        ..DataOptions::default()
    };
    let out = flyff_data::load_all(&vfs, &opts)
        .map_err(|e| anyhow!("the game's loader fails with the edit: {e}"))?;
    let after = issues(&out.diags);
    Ok(Checked {
        game: out.game,
        new_issues: minus(&after, &pd.load_issues),
        gone_issues: minus(&pd.load_issues, &after),
    })
}

/// A short form of a JSON value for answers.
fn short(v: &Value) -> Value {
    match v {
        Value::Array(a) if a.len() > 8 => json!(format!("[{} items]", a.len())),
        Value::Object(o) if o.len() > 8 => json!(format!("{{{} fields}}", o.len())),
        Value::String(s) if s.chars().count() > 120 => {
            json!(format!("{}...", s.chars().take(120).collect::<String>()))
        }
        _ => v.clone(),
    }
}

/// The label of a map entry: its `name` when it has one (`movers.23 (Aibatt)`).
fn label(key: &str, v: &Value) -> String {
    match v.get("name").and_then(Value::as_str) {
        Some(n) if !n.is_empty() => format!("{key} ({n})"),
        _ => key.to_owned(),
    }
}

fn walk(path: &str, a: &Value, b: &Value, out: &mut Vec<Value>, more: &mut usize, cap: usize) {
    if a == b {
        return;
    }
    fn push(out: &mut Vec<Value>, more: &mut usize, cap: usize, p: &str, x: &Value, y: &Value) {
        if out.len() < cap {
            out.push(json!({"path": p, "before": short(x), "after": short(y)}));
        } else {
            *more += 1;
        }
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, va) in x {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{}", label(k, va))
                };
                match y.get(k) {
                    Some(vb) => walk(&p, va, vb, out, more, cap),
                    None => push(out, more, cap, &p, va, &Value::Null),
                }
            }
            for (k, vb) in y {
                if !x.contains_key(k) {
                    let p = if path.is_empty() {
                        k.clone()
                    } else {
                        format!("{path}.{}", label(k, vb))
                    };
                    push(out, more, cap, &p, &Value::Null, vb);
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (va, vb)) in x.iter().zip(y).enumerate() {
                walk(&format!("{path}[{i}]"), va, vb, out, more, cap);
            }
        }
        _ => push(out, more, cap, path, a, b),
    }
}

/// What the game reads differently in `after` than in `before`: changed values by path (at most `cap`), and
/// how many more there are.
pub fn game_diff(before: &GameData, after: &GameData, cap: usize) -> Result<(Vec<Value>, usize)> {
    // Through a string: `to_value` refuses the 128-bit numbers the data holds; parsed back they are floats.
    let mut a: Value = serde_json::from_str(&serde_json::to_string(before)?)?;
    let mut b: Value = serde_json::from_str(&serde_json::to_string(after)?)?;
    for v in [&mut a, &mut b] {
        if let Some(o) = v.as_object_mut() {
            o.remove("meta");
        }
    }
    let mut out = Vec::new();
    let mut more = 0;
    walk("", &a, &b, &mut out, &mut more, cap);
    Ok((out, more))
}
