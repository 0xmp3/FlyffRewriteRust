//! The data editor: prop tables (`propItem.txt`, `propMover.txt`, `propSkill.txt` ...), string tables
//! (`*.txt.txt`) and define headers (`*.h`), viewed and edited by line patching (only the edited cell's
//! characters change; `notes/editor-tools.md`, the order's step 2).
//!
//! - [`text`]: the file as decoded text that writes back to the same bytes (UTF-16 or a byte file).
//! - [`parse`]: where the cells, texts and define values sit.
//! - [`check`]: every edit is loaded by the game's own loader before it is shown or saved; the answer names what
//!   the game reads differently, and an edit that adds a loader error is refused.

pub mod check;
pub mod parse;
pub mod text;

pub use check::issues;

use crate::WorldTools;
use crate::world::ProfileData;
use anyhow::{Result, anyhow, bail};
use parse::{Kind, Span, Table};
use serde_json::{Map, Value, json};
use text::TextFile;

/// How many changes of the game data an answer lists.
const DIFF_CAP: usize = 40;

/// The file `file` of the profile as the game reads it (the editor layer, else overrides, else Resource):
/// its path with the file name's real spelling, and its bytes.
fn read_file(pd: &ProfileData, file: &str) -> Result<(String, Vec<u8>)> {
    let file = file.trim().replace('\\', "/");
    let entry = pd
        .vfs
        .resolve(&file)
        .ok_or_else(|| anyhow!("{file} is not a file of profile {}", pd.paths.name))?;
    let real_name = entry
        .real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.clone());
    let path = match file.rfind('/') {
        Some(i) => format!("{}/{real_name}", &file[..i]),
        None => real_name,
    };
    let layer = pd
        .paths
        .layer
        .as_ref()
        .ok_or_else(|| anyhow!("profile {} has no editor layer", pd.paths.name))?;
    let bytes = layer
        .read(&pd.vfs, &path)?
        .ok_or_else(|| anyhow!("{path} does not exist"))?;
    Ok((path, bytes))
}

fn kind_of(path: &str) -> Result<Kind> {
    Kind::of(path).ok_or_else(|| {
        anyhow!("{path}: not a prop table (prop*.txt, prop*.csv), string table (*.txt.txt) or define header (*.h)")
    })
}

/// The editable data files of a profile: the top-level prop tables, string tables and define headers of
/// Resource, overrides and the editor layer, with the layer each is read from.
pub fn data_files(t: &WorldTools, profile: &str) -> Result<Value> {
    let pd = t.profile(profile)?;
    let mut dirs = vec![pd.paths.resource.clone()];
    if let Some(o) = &pd.paths.overrides {
        dirs.push(o.clone());
    }
    if let Some(l) = &pd.paths.layer {
        dirs.push(l.data_dir());
    }
    let mut names = std::collections::BTreeMap::<String, String>::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            if !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let n = e.file_name().to_string_lossy().into_owned();
            if Kind::of(&n).is_some() {
                names.entry(n.to_ascii_lowercase()).or_insert(n);
            }
        }
    }
    let mut out = Vec::new();
    for n in names.values() {
        let Some(entry) = pd.vfs.resolve(n) else {
            continue;
        };
        out.push(json!({
            "file": n,
            "kind": Kind::of(n).map(Kind::name),
            "from": format!("{:?}", entry.layer).to_lowercase(),
            "bytes": entry.size,
        }));
    }
    Ok(json!({"profile": pd.paths.name, "files": out}))
}

fn cell(f: &TextFile, s: Span) -> &str {
    &f.text[s.0..s.1]
}

/// The text of an `IDS_` key, if the profile has it.
fn ids_text(pd: &ProfileData, v: &str) -> Option<String> {
    v.starts_with("IDS")
        .then(|| pd.game.strings.get(v).map(str::to_owned))
        .flatten()
}

/// Which rows a request means: `row` (a key, or a line number) or `find` (a part of the key or of a text).
struct Pick<'a> {
    row: Option<&'a Value>,
    find: Option<String>,
}

impl Pick<'_> {
    fn line(&self) -> Option<usize> {
        self.row
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
    }
    fn key(&self) -> Option<&str> {
        self.row.and_then(Value::as_str)
    }
    fn matches(&self, line: usize, key: &str, texts: &[&str]) -> bool {
        if let Some(l) = self.line() {
            return l == line;
        }
        if let Some(k) = self.key() {
            return key.eq_ignore_ascii_case(k);
        }
        match &self.find {
            Some(f) => {
                key.to_lowercase().contains(f) || texts.iter().any(|t| t.to_lowercase().contains(f))
            }
            None => true,
        }
    }
}

/// Rows of a data file: a table's rows with named cells (the `=` cells left out unless `columns` names them;
/// `IDS_` cells with their text), a string table's texts or a header's defines.
#[allow(clippy::too_many_arguments)]
pub fn data_rows(
    t: &WorldTools,
    profile: &str,
    file: &str,
    row: Option<&Value>,
    find: Option<&str>,
    columns: Option<Vec<String>>,
    offset: usize,
    limit: usize,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let (path, bytes) = read_file(&pd, file)?;
    let kind = kind_of(&path)?;
    let f = TextFile::decode(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
    let pick = Pick {
        row,
        find: find.map(str::to_lowercase),
    };
    let mut rows = Vec::new();
    let mut total = 0usize;
    let mut out = json!({"profile": pd.paths.name, "file": path, "kind": kind.name(), "encoding": f.enc.name()});
    match kind {
        Kind::Table => {
            let tab = parse::table(&f, path.to_ascii_lowercase().ends_with(".csv"));
            let cols: Option<Vec<usize>> = match &columns {
                Some(c) => Some(
                    c.iter()
                        .map(|n| {
                            tab.column(n)
                                .ok_or_else(|| anyhow!("{path} has no column {n:?}"))
                        })
                        .collect::<Result<_>>()?,
                ),
                None => None,
            };
            for r in &tab.rows {
                let key = tab.key(&f, r);
                let texts: Vec<String> = r
                    .cells
                    .iter()
                    .filter_map(|&s| ids_text(&pd, cell(&f, s)))
                    .collect();
                let tref: Vec<&str> = texts.iter().map(String::as_str).collect();
                if !pick.matches(r.line.number, key, &tref) {
                    continue;
                }
                total += 1;
                if total <= offset || rows.len() >= limit {
                    continue;
                }
                let mut cells = Map::new();
                let mut names = Map::new();
                for (i, &s) in r.cells.iter().enumerate() {
                    let v = cell(&f, s);
                    let wanted = match &cols {
                        Some(c) => c.contains(&i),
                        None => v != "=",
                    };
                    if !wanted {
                        continue;
                    }
                    cells.insert(tab.column_name(i), json!(v));
                    if let Some(tx) = ids_text(&pd, v) {
                        names.insert(v.to_owned(), json!(tx));
                    }
                }
                let mut o = json!({"line": r.line.number, "key": key, "cells": cells});
                // the row's numeric id (its define's value): what the client's bundles and models are keyed by
                if let Some(id) = pd.game.defines.get(key) {
                    o["id"] = json!(id);
                }
                if !names.is_empty() {
                    o["texts"] = Value::Object(names);
                }
                if r.cells.len() != tab.width {
                    o["note"] = json!(format!(
                        "{} cells where most rows have {}",
                        r.cells.len(),
                        tab.width
                    ));
                }
                rows.push(o);
            }
            out["columns"] = json!(
                (0..tab.width)
                    .map(|i| tab.column_name(i))
                    .collect::<Vec<_>>()
            );
            out["key_column"] = json!(tab.column_name(tab.key_col));
            if !tab.named() {
                out["header_note"] = json!(match &tab.header {
                    Some(h) => format!(
                        "the header comment names {} columns but the rows have {}: columns are c0..c{}; header: {}",
                        h.len(),
                        tab.width,
                        tab.width.saturating_sub(1),
                        h.join(" ")
                    ),
                    None => "no header comment: columns are c0, c1, ...".to_owned(),
                });
            }
        }
        Kind::Strings => {
            for e in parse::strings(&f) {
                let key = cell(&f, e.key);
                let text = cell(&f, e.value);
                if !pick.matches(e.line.number, key, &[text]) {
                    continue;
                }
                total += 1;
                if total <= offset || rows.len() >= limit {
                    continue;
                }
                rows.push(json!({"line": e.line.number, "key": key, "text": text}));
            }
        }
        Kind::Defines => {
            for e in parse::defines(&f) {
                let name = cell(&f, e.name);
                let value = cell(&f, e.value);
                if !pick.matches(e.line.number, name, &[]) && pick.find.as_deref() != Some(value) {
                    continue;
                }
                total += 1;
                if total <= offset || rows.len() >= limit {
                    continue;
                }
                let mut o = json!({"line": e.line.number, "name": name, "value": value});
                if let Some(v) = pd.game.defines.get(name) {
                    o["read_as"] = json!(v);
                }
                rows.push(o);
            }
        }
    }
    out["matches"] = json!(total);
    out["offset"] = json!(offset);
    out["rows"] = json!(rows);
    if total > offset + rows.len() {
        out["more"] = json!(format!(
            "{} more: call again with offset {}",
            total - offset - rows.len(),
            offset + rows.len()
        ));
    }
    Ok(out)
}

/// The two versions of an edited line for an answer: whole when short, else the changed part with some context.
fn window(old: &str, new: &str) -> Value {
    const MAX: usize = 240;
    const CONTEXT: usize = 40;
    if old.chars().count() <= MAX && new.chars().count() <= MAX {
        return json!({"-": old, "+": new});
    }
    let (o, n): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let pre = o.iter().zip(&n).take_while(|(a, b)| a == b).count();
    let max_suf = o.len().min(n.len()) - pre;
    let suf = o
        .iter()
        .rev()
        .zip(n.iter().rev())
        .take(max_suf)
        .take_while(|(a, b)| a == b)
        .count();
    let cut = |v: &[char]| -> String {
        let from = pre.saturating_sub(CONTEXT);
        let to = (v.len() - suf + CONTEXT).min(v.len());
        let mut s = String::new();
        if from > 0 {
            s.push_str("...");
        }
        s.extend(&v[from..to]);
        if to < v.len() {
            s.push_str("...");
        }
        s
    };
    json!({"-": cut(&o), "+": cut(&n)})
}

/// What `data_edit` changes.
pub enum DataChange {
    /// Table cells: (column, new value).
    Cells(Vec<(String, String)>),
    /// A string table's text.
    Text(String),
    /// A define's value.
    Value(String),
}

/// A value fit for a cell: not empty, no white space outside quotes (no comma in a `.csv`), no comment.
fn check_cell(f: &TextFile, tab: &Table, v: &str) -> Result<()> {
    f.check_value(v)?;
    if v.is_empty() {
        bail!("an empty cell would shift the row: use = for \"no value\"");
    }
    if v.contains("//") {
        bail!("{v:?}: `//` starts a comment");
    }
    if tab.comma {
        if v.contains(',') {
            bail!("{v:?}: a comma separates cells in this file");
        }
    } else {
        let quoted = v.len() >= 2 && v.starts_with('"') && v.ends_with('"');
        if !quoted && v.contains([' ', '\t']) {
            bail!("{v:?}: white space separates cells; put the value in quotes");
        }
        if !v.matches('"').count().is_multiple_of(2) {
            bail!("{v:?}: unbalanced quotes");
        }
    }
    Ok(())
}

/// Changes one row of a table, one text of a string table or one define, by line patching: a dry run unless
/// `save`. Both run the game's loader on the result (`check`); an edit that adds a loader error is refused.
pub fn data_edit(
    t: &WorldTools,
    profile: &str,
    file: &str,
    row: &Value,
    change: &DataChange,
    save: bool,
) -> Result<Value> {
    let pd = t.profile(profile)?;
    let (path, bytes) = read_file(&pd, file)?;
    let kind = kind_of(&path)?;
    let f = TextFile::decode(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
    let pick = Pick {
        row: Some(row),
        find: None,
    };
    let mut warnings: Vec<String> = Vec::new();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut before = Map::new();
    let mut after = Map::new();
    let line;
    let what: String;
    let mut new_num: Option<i64> = None;
    match (kind, change) {
        (Kind::Table, DataChange::Cells(set)) => {
            let tab = parse::table(&f, path.to_ascii_lowercase().ends_with(".csv"));
            let hits: Vec<&parse::Row> = tab
                .rows
                .iter()
                .filter(|r| pick.matches(r.line.number, tab.key(&f, r), &[]))
                .collect();
            let r = *hits.first().ok_or_else(|| {
                anyhow!(
                    "{path} has no row {row}: give its key ({}) or its line number",
                    tab.column_name(tab.key_col)
                )
            })?;
            if hits.len() > 1 {
                warnings.push(format!(
                    "{} rows have the key {row}; this edits the first (line {}); the loader keeps the last row of an id",
                    hits.len(),
                    r.line.number
                ));
            }
            if set.is_empty() {
                bail!("nothing to change: give `set` with column: value pairs");
            }
            for (col, v) in set {
                let i = tab
                    .column(col)
                    .ok_or_else(|| anyhow!("{path} has no column {col:?}"))?;
                let s = *r.cells.get(i).ok_or_else(|| {
                    anyhow!("row {} has only {} cells", r.line.number, r.cells.len())
                })?;
                check_cell(&f, &tab, v).map_err(|e| anyhow!("{col}: {e}"))?;
                if i == tab.key_col {
                    warnings.push(format!(
                        "{col} is the row's id: the row becomes another {}",
                        tab.column_name(tab.key_col)
                    ));
                }
                let name = tab.column_name(i);
                before.insert(name.clone(), json!(cell(&f, s)));
                after.insert(name, json!(v));
                edits.push((s.0, s.1, v.clone()));
            }
            line = r.line;
            what = tab.key(&f, r).to_owned();
        }
        (Kind::Strings, DataChange::Text(text)) => {
            f.check_value(text)?;
            if text.trim() != text {
                bail!("the loader trims a text: leave out leading and trailing white space");
            }
            let entries = parse::strings(&f);
            let hits: Vec<&parse::StringEntry> = entries
                .iter()
                .filter(|e| pick.matches(e.line.number, cell(&f, e.key), &[]))
                .collect();
            let e = *hits
                .first()
                .ok_or_else(|| anyhow!("{path} has no key {row}"))?;
            if hits.len() > 1 {
                warnings.push(format!(
                    "{} lines have the key {row}; the loader keeps the first (line {}), edited here",
                    hits.len(),
                    e.line.number
                ));
            }
            before.insert("text".into(), json!(cell(&f, e.value)));
            after.insert("text".into(), json!(text));
            let new = if e.has_sep || text.is_empty() {
                text.clone()
            } else {
                format!("\t{text}")
            };
            edits.push((e.value.0, e.value.1, new));
            line = e.line;
            what = cell(&f, e.key).to_owned();
        }
        (Kind::Defines, DataChange::Value(v)) => {
            f.check_value(v)?;
            if v.is_empty() || v.contains([' ', '\t']) || v.contains("//") {
                bail!("{v:?}: a define value is one token");
            }
            new_num = v.parse::<i64>().ok().or_else(|| {
                v.strip_prefix("0x")
                    .or_else(|| v.strip_prefix("0X"))
                    .and_then(|h| i64::from_str_radix(h, 16).ok())
            });
            if new_num.is_none() {
                warnings.push(format!(
                    "{v:?} is not a number: the game's define table reads numbers only (decimal or 0x hex)"
                ));
            }
            let entries = parse::defines(&f);
            let e = entries
                .iter()
                .find(|e| pick.matches(e.line.number, cell(&f, e.name), &[]))
                .ok_or_else(|| anyhow!("{path} has no #define {row}"))?;
            let name = cell(&f, e.name).to_owned();
            let used = pd.game.defines.get(&name);
            before.insert("value".into(), json!(cell(&f, e.value)));
            after.insert("value".into(), json!(v));
            if let Some(n) = used {
                before.insert("read_as".into(), json!(n));
            }
            edits.push((e.value.0, e.value.1, v.clone()));
            line = e.line;
            what = name;
        }
        (k, _) => bail!(
            "{path} is a {} file: give {}",
            k.name(),
            match k {
                Kind::Table => "`set` (column: value)",
                Kind::Strings => "`text`",
                Kind::Defines => "`value`",
            }
        ),
    }

    let nf = f.with_edits(&edits)?;
    let new_bytes = nf.encode()?;
    let new_line = nf
        .lines()
        .into_iter()
        .find(|l| l.number == line.number)
        .map(|l| nf.line_text(l).to_owned())
        .unwrap_or_default();
    let old_line = f.line_text(line).to_owned();
    // The patch touches only that line: every other line keeps its text.
    let (ol, nl) = (f.lines(), nf.lines());
    if ol.len() != nl.len()
        || ol
            .iter()
            .zip(&nl)
            .any(|(a, b)| a.number != line.number && f.line_text(*a) != nf.line_text(*b))
    {
        bail!("internal check failed: the patch changed other lines (nothing written)");
    }
    let mut out = json!({
        "profile": pd.paths.name,
        "file": path,
        "kind": kind.name(),
        "row": what,
        "line": line.number,
        "before": before,
        "after": after,
        "diff": window(&old_line, &new_line),
        "warnings": warnings,
    });
    if new_bytes == bytes {
        out["unchanged"] = json!(true);
        return Ok(out);
    }

    // The game's loader on the result.
    let checked = check::load_with(&pd, &[(path.clone(), new_bytes.clone())])?;
    let (changes, more) = check::game_diff(&pd.game, &checked.game, DIFF_CAP)?;
    let mut game = json!({"changes": changes});
    if more > 0 {
        game["more_changes"] = json!(more);
    }
    match (kind, change) {
        (Kind::Strings, DataChange::Text(tx)) => {
            game["string"] = json!({"key": what, "before": pd.game.strings.get(&what), "after": checked.game.strings.get(&what)});
            if checked.game.strings.get(&what) != Some(tx.as_str()) {
                bail!(
                    "internal check failed: the loader reads {what} as {:?}, not the new text (nothing written)",
                    checked.game.strings.get(&what)
                );
            }
        }
        (Kind::Defines, _) => {
            let (a, b) = (pd.game.defines.get(&what), checked.game.defines.get(&what));
            game["define"] = json!({"name": what, "before": a, "after": b});
            if a == b {
                game["note"] = json!(if new_num.is_some() && new_num == a.map(i64::from) {
                    "the same number written another way"
                } else {
                    "the define table reads the same value: the name is defined earlier (first wins) or the value is not a number"
                });
            }
        }
        _ => {}
    }
    if changes.is_empty() && kind == Kind::Table {
        game["note"] = json!(
            "the server's loader reads no difference (a column it ignores, or a client-only file)"
        );
    }
    if !checked.new_issues.is_empty() {
        game["new_issues"] = json!(checked.new_issues);
    }
    if !checked.gone_issues.is_empty() {
        game["fixed_issues"] = json!(checked.gone_issues);
    }
    out["game"] = game;
    let errors: Vec<&String> = checked
        .new_issues
        .iter()
        .filter(|i| check::is_error(i))
        .collect();
    if !errors.is_empty() {
        out["refused"] = json!(
            "the game's loader reports new errors with this edit (game.new_issues): nothing is written"
        );
        return Ok(out);
    }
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
    let rep = layer
        .save_group(
            &pd.vfs,
            &format!("{path} {what}"),
            &[(path.clone(), new_bytes)],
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
