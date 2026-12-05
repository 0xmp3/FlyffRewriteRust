//! The data editor (props, string tables, defines): the line patcher over every editable file of both data sets,
//! the parser agreeing with the game's own string and define loaders, and the whole `data_edit` loop (dry run,
//! the game loader's check, refusal, save into a temporary editor layer, undo) on the v6 and V15 data. Skips a
//! data set that is not on this machine; never touches a real profile home.
//! `cargo test --profile fasttest -p flyff-editor --test data_edit -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::data::parse::{self, Kind};
use flyff_editor::data::text::{Encoding, TextFile};
use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_script::{Defines, Diagnostics, StringTable};
use serde_json::{Value, json};
use std::path::PathBuf;

/// The top-level editable files of a folder.
fn data_files(dir: &PathBuf) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| Kind::of(n).is_some())
        })
        .collect();
    out.sort();
    out
}

fn sub(f: &TextFile, s: (usize, usize)) -> &str {
    &f.text[s.0..s.1]
}

/// Every prop table, string table and define header of both data sets (Resource and the profile's overrides):
/// decoded and encoded back byte for byte; every table row, string and define patched at once (one cell per
/// row, every text, every value) and parsed again: exactly the patched values changed. The string tables and
/// define headers are also read by the game's own loaders (`StringTable::load_text`, `Defines::scan_header`)
/// before and after: the loaders read what the parser found, and after the patch the new texts and values.
#[test]
fn every_data_file_round_trips_and_patches() {
    let repo = repo_root(None);
    let mut files_seen = 0usize;
    for p in default_profiles(&repo) {
        let mut dirs = vec![p.resource.clone()];
        if let Some(o) = &p.overrides {
            dirs.push(o.clone());
        }
        let (mut rows, mut texts, mut defs) = (0usize, 0usize, 0usize);
        for d in &dirs {
            for path in data_files(d) {
                let name = path.display().to_string();
                let bytes = std::fs::read(&path).unwrap();
                let f = match TextFile::decode(&bytes) {
                    Ok(f) => f,
                    Err(e) => panic!("{name}: {e}"),
                };
                files_seen += 1;
                let kind = Kind::of(&name).unwrap();
                let mut edits = Vec::new();
                match kind {
                    Kind::Table => {
                        let tab = parse::table(&f, name.to_ascii_lowercase().ends_with(".csv"));
                        let mut want = Vec::new();
                        for (i, r) in tab.rows.iter().enumerate() {
                            let c = i % r.cells.len();
                            let old = sub(&f, r.cells[c]);
                            let new = if old == "=" { "7" } else { "=" };
                            edits.push((r.cells[c].0, r.cells[c].1, new.to_owned()));
                            let mut cells: Vec<String> =
                                r.cells.iter().map(|&s| sub(&f, s).to_owned()).collect();
                            cells[c] = new.to_owned();
                            want.push(cells);
                        }
                        let nf = f.with_edits(&edits).unwrap();
                        assert_eq!(
                            TextFile::decode(&nf.encode().unwrap()).unwrap().text,
                            nf.text
                        );
                        let after = parse::table(&nf, tab.comma);
                        assert_eq!(after.rows.len(), want.len(), "{name}: row count");
                        for (r, w) in after.rows.iter().zip(&want) {
                            let got: Vec<&str> = r.cells.iter().map(|&s| sub(&nf, s)).collect();
                            assert_eq!(&got, w, "{name}:{}", r.line.number);
                        }
                        rows += tab.rows.len();
                    }
                    Kind::Strings => {
                        let entries = parse::strings(&f);
                        let mut st = StringTable::new();
                        let mut dg = Diagnostics::new();
                        st.load_text(&f.text, &name, &Defines::new(), &mut dg);
                        let mut seen = std::collections::BTreeSet::new();
                        let unicode = matches!(f.enc, Encoding::Utf16Le { .. });
                        for (i, e) in entries.iter().enumerate() {
                            let key = sub(&f, e.key);
                            if !key.starts_with("IDS") || !seen.insert(key.to_owned()) {
                                continue;
                            }
                            // The loader reads what the parser found.
                            assert_eq!(
                                st.get(key),
                                Some(sub(&f, e.value)),
                                "{name}:{} {key}",
                                e.line.number
                            );
                            let new = if unicode {
                                format!("Neu {i} ü")
                            } else {
                                format!("New {i}")
                            };
                            let new = if e.has_sep { new } else { format!("\t{new}") };
                            edits.push((e.value.0, e.value.1, new));
                        }
                        let nf = f.with_edits(&edits).unwrap();
                        let back = TextFile::decode(&nf.encode().unwrap()).unwrap();
                        assert_eq!(back.text, nf.text);
                        let mut st2 = StringTable::new();
                        st2.load_text(&nf.text, &name, &Defines::new(), &mut Diagnostics::new());
                        for (i, e) in entries.iter().enumerate() {
                            let key = sub(&f, e.key);
                            if !key.starts_with("IDS") || st.get(key) != Some(sub(&f, e.value)) {
                                continue;
                            }
                            let want = if unicode {
                                format!("Neu {i} ü")
                            } else {
                                format!("New {i}")
                            };
                            // a duplicate key: the loader keeps the first line's text
                            if entries.iter().position(|x| sub(&f, x.key) == key) == Some(i) {
                                assert_eq!(
                                    st2.get(key),
                                    Some(want.as_str()),
                                    "{name}: {key} after the patch"
                                );
                                texts += 1;
                            }
                        }
                    }
                    Kind::Defines => {
                        let entries = parse::defines(&f);
                        let mut d0 = Defines::new();
                        d0.scan_header(&f.text, &name, &mut Diagnostics::new());
                        let mut want = Vec::new();
                        for e in &entries {
                            let nm = sub(&f, e.name);
                            let Some(v) = d0.get(nm) else { continue };
                            // only the define's first line counts (first wins)
                            if want.iter().any(|(n, _): &(String, i32)| n == nm) {
                                continue;
                            }
                            let new = v.wrapping_add(1);
                            // as written: hex stays hex (the loader reads no negative decimals)
                            let old = sub(&f, e.value);
                            let text = if old.starts_with("0x") || old.starts_with("0X") {
                                format!("0x{:08X}", new.cast_unsigned())
                            } else {
                                new.to_string()
                            };
                            edits.push((e.value.0, e.value.1, text));
                            want.push((nm.to_owned(), new));
                        }
                        let nf = f.with_edits(&edits).unwrap();
                        let mut d1 = Defines::new();
                        d1.scan_header(&nf.text, &name, &mut Diagnostics::new());
                        for (nm, v) in &want {
                            // a name defined as another patched name follows it; plain numbers must match
                            assert_eq!(d1.get(nm), Some(*v), "{name}: {nm}");
                        }
                        defs += want.len();
                    }
                }
            }
        }
        println!(
            "{}: {rows} table rows, {texts} strings, {defs} defines patched and read back",
            p.name
        );
    }
    if files_seen == 0 {
        eprintln!("skipped: no data set on this machine");
    }
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

fn paths(changes: &Value) -> Vec<String> {
    changes["game"]["changes"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| c["path"].as_str().unwrap_or("").to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// A profile on a temporary layer, `None` when its data is not on this machine.
fn temp_profile(i: usize) -> Option<(WorldTools, EditorLayer, tempfile::TempDir)> {
    let repo = repo_root(None);
    let p = default_profiles(&repo).remove(i);
    if !p.resource.join("Masquerade.prj").is_file() {
        eprintln!("skipped {}: no data at {}", p.name, p.resource.display());
        return None;
    }
    let overrides = p.overrides.clone().filter(|o| o.is_dir());
    if i == 0 && overrides.is_none() {
        eprintln!("skipped v6: no overrides (set FLYFF_V6_HOME)");
        return None;
    }
    let home = tempfile::tempdir().unwrap();
    let layer = EditorLayer::new(home.path(), "main").unwrap();
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: p.name.clone(),
            resource: p.resource.clone(),
            overrides,
            layer: Some(layer.clone()),
        }],
        home.path().join("maps"),
    );
    Some((t, layer, home))
}

/// The v6 loop: a monster's HP, its name, a skill bonus in the CSV, a define and a bad value; the game's loader
/// names each effect; save writes the layer, the next read sees it, undo brings the original back.
#[test]
fn data_edit_loop_v6() {
    let Some((t, layer, _home)) = temp_profile(0) else {
        return;
    };
    let rows = call(
        &t,
        "data_rows",
        json!({"file": "propMover.txt", "row": "MI_AIBATT1", "columns": ["szName", "dwAddHp"]}),
    );
    let hp = rows["rows"][0]["cells"]["dwAddHp"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        rows["rows"][0]["texts"]["IDS_PROPMOVER_TXT_000006"],
        "Small Aibatt"
    );

    // HP: a dry run names the field and writes nothing
    let dry = call(
        &t,
        "data_edit",
        json!({"file": "propMover.txt", "row": "MI_AIBATT1", "set": {"dwAddHp": 999}}),
    );
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    assert_eq!(
        paths(&dry),
        vec!["movers.20 (Small Aibatt).add_hp".to_owned()]
    );
    assert!(layer.edited().unwrap().is_empty());

    // a bad value: refused with the loader's own error, nothing written
    let bad = call(
        &t,
        "data_edit",
        json!({"file": "propMover.txt", "row": "MI_AIBATT1", "set": {"dwAddHp": "NO_SUCH_DEFINE"}, "save": true}),
    );
    assert!(bad["refused"].is_string(), "{bad}");
    assert!(
        bad["game"]["new_issues"][0]
            .as_str()
            .unwrap()
            .contains("NO_SUCH_DEFINE")
    );
    assert!(layer.edited().unwrap().is_empty());
    // white space in a cell is refused before anything else
    assert!(
        mcp::call_tool(
            &t,
            "data_edit",
            &json!({"file": "propMover.txt", "row": "MI_AIBATT1", "set": {"dwAddHp": "1 2"}})
        )
        .is_err()
    );

    // save: the layer holds the file, the next read sees 999, only that line changed
    let saved = call(
        &t,
        "data_edit",
        json!({"file": "propMover.txt", "row": "MI_AIBATT1", "set": {"dwAddHp": 999}, "save": true}),
    );
    assert!(saved["saved"].is_object(), "{saved}");
    let back = call(
        &t,
        "data_rows",
        json!({"file": "propMover.txt", "row": "MI_AIBATT1", "columns": ["dwAddHp"]}),
    );
    assert_eq!(back["rows"][0]["cells"]["dwAddHp"], "999");
    let base = std::fs::read(
        t.profile("v6")
            .unwrap()
            .paths
            .overrides
            .clone()
            .unwrap()
            .join("propMover.txt"),
    )
    .unwrap();
    let edited = std::fs::read(layer.data_dir().join("propMover.txt")).unwrap();
    let (b, e) = (
        String::from_utf8_lossy(&base),
        String::from_utf8_lossy(&edited),
    );
    let differing: Vec<(&str, &str)> = b.lines().zip(e.lines()).filter(|(x, y)| x != y).collect();
    assert_eq!(differing.len(), 1, "one line changed");
    assert_eq!(
        differing[0].0.replacen(&format!("\t{hp}\t"), "\t999\t", 1),
        differing[0].1
    );

    // the name, in the UTF-16 string table
    let name = call(
        &t,
        "data_edit",
        json!({"file": "propMover.txt.txt", "row": "IDS_PROPMOVER_TXT_000006", "text": "Tiny Aibatt", "save": true}),
    );
    assert!(
        paths(&name).contains(&"movers.20 (Small Aibatt).name".to_owned()),
        "{name}"
    );
    let r = call(
        &t,
        "data_rows",
        json!({"file": "propMover.txt", "find": "tiny aibatt"}),
    );
    assert_eq!(r["rows"][0]["key"], "MI_AIBATT1");

    // a comma separated table
    let csv = call(
        &t,
        "data_rows",
        json!({"file": "propSkillAdd.csv", "limit": 1}),
    );
    let key = csv["rows"][0]["key"].as_str().unwrap().to_owned();
    let c = call(
        &t,
        "data_edit",
        json!({"file": "propSkillAdd.csv", "row": key, "set": {"c3": 77}}),
    );
    assert!(!paths(&c).is_empty(), "{c}");
    assert!(paths(&c)[0].starts_with("add_skills."), "{c}");

    // a define: a real change, and the same number in hex
    let d = call(
        &t,
        "data_edit",
        json!({"file": "defineObj.h", "row": "MI_AIBATT1", "value": "0x14"}),
    );
    assert_eq!(d["game"]["note"], "the same number written another way");

    // undo twice: the name, then the HP; the layer is empty again
    call(&t, "layer", json!({"action": "undo"}));
    call(&t, "layer", json!({"action": "undo"}));
    let after = call(
        &t,
        "data_rows",
        json!({"file": "propMover.txt", "row": "MI_AIBATT1", "columns": ["dwAddHp"]}),
    );
    assert_eq!(after["rows"][0]["cells"]["dwAddHp"], hp.as_str());
    let n = call(
        &t,
        "data_rows",
        json!({"file": "propMover.txt.txt", "row": "IDS_PROPMOVER_TXT_000006"}),
    );
    assert_eq!(n["rows"][0]["text"], "Small Aibatt");
}

/// V15: an item's price in `propItem.txt` (a byte file) and a skill in `propSkill.txt` (UTF-16).
#[test]
fn data_edit_v15() {
    let Some((t, _layer, _home)) = temp_profile(1) else {
        return;
    };
    let item = call(
        &t,
        "data_edit",
        json!({"profile": "v15", "file": "propItem.txt", "row": "II_WEA_SWO_WOODEN", "set": {"dwCost": 77}}),
    );
    assert_eq!(
        paths(&item),
        vec!["items.21 (Wooden Sword).cost".to_owned()],
        "{item}"
    );
    let sk = call(
        &t,
        "data_rows",
        json!({"profile": "v15", "file": "propSkill.txt", "limit": 1, "columns": ["dwID", "dwSkillReady"]}),
    );
    let key = sk["rows"][0]["key"].as_str().unwrap().to_owned();
    let e = call(
        &t,
        "data_edit",
        json!({"profile": "v15", "file": "propSkill.txt", "row": key, "set": {"dwSkillReady": 1234}}),
    );
    assert_eq!(e["dry_run"], true, "{e}");
    let ps = paths(&e);
    assert!(ps.iter().any(|p| p.starts_with("skills.")), "{e}");
}
