//! Step 3 of the editor tools: the `.rgn` respawn line patcher over both data sets, and the whole edit loop
//! (dry run, save into a temporary editor layer, the reload sees it, revert) on the v6 data. Skips a data set
//! that is not on this machine. Never touches a real profile home: the layer is a temporary folder (the loop
//! reads the v6 overrides of `FLYFF_V6_HOME`, the main folder's `.dev-v6`).
//! `cargo test --profile fasttest -p flyff-editor --test rgn_edit -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::world::edit::{RespawnEdit, parse_rgn_bytes};
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::world_text::rgn_patch::{
    format_respawn, line_text, patch_respawn_line, replace_line,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn rgn_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rgn_files(&p, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("rgn"))
        {
            out.push(p);
        }
    }
}

/// Every respawn record of both data sets: one line each; written whole by `format_respawn` it parses back
/// equal; patched in place (count, time, rect, position, all records of a file at once) the file parses back to
/// exactly the edited records, and the regions do not move.
#[test]
fn every_respawn_writes_and_patches_back() {
    let repo = repo_root(None);
    let mut total = 0usize;
    for p in default_profiles(&repo) {
        let mut files = Vec::new();
        rgn_files(&p.resource.join("World"), &mut files);
        if files.is_empty() {
            eprintln!("{}: no data at {}, skipped", p.name, p.resource.display());
            continue;
        }
        let (mut records, mut identical) = (0usize, 0usize);
        for f in &files {
            let name = f.display().to_string();
            let bytes = std::fs::read(f).unwrap();
            let (file, spans) = parse_rgn_bytes(&bytes, &name);
            let mut patched = bytes.clone();
            let mut want = Vec::new();
            for (i, (r, s)) in file.respawns.iter().zip(&spans.respawns).enumerate() {
                assert_eq!(s.first, s.last, "{name}: respawn {i} spans several lines");
                // Whole-line writer: parse the line alone.
                let line = format_respawn(r);
                let (alone, _) = parse_rgn_bytes(line.as_bytes(), &name);
                assert_eq!(alone.respawns.len(), 1, "{name} {i}: {line}");
                assert_eq!(&alone.respawns[0], r, "{name} {i}: {line}");
                let orig = line_text(&bytes, s.first).unwrap();
                if orig == line {
                    identical += 1;
                }
                // Token patch: every editable field changed.
                let e = RespawnEdit {
                    pos: Some([r.pos[0] + 1.5, r.pos[1], r.pos[2] - 2.25]),
                    max_count: Some(r.max_count + 3),
                    time_s: Some(r.time_s + 7),
                    max_attack_num: Some(r.max_attack_num + 1),
                    rect: Some([r.rect[0] - 4, r.rect[1] - 4, r.rect[2] + 4, r.rect[3] + 4]),
                    index: Some(r.index + 1),
                    day: (r.version >= 2).then_some((2, 9)),
                    hour: (r.version >= 2).then_some((3, 21)),
                    item: (r.version >= 2).then_some((1, 4)),
                    ai_state: (r.version >= 4).then_some(r.ai_state ^ 1),
                    angle: (r.version >= 4).then_some(r.angle + 33.5),
                };
                let new_line = patch_respawn_line(&orig, &e).unwrap();
                assert_eq!(
                    new_line.split_whitespace().count(),
                    orig.split_whitespace().count()
                );
                patched = replace_line(&patched, s.first, &new_line).unwrap();
                want.push(e.apply(r));
            }
            let (after, after_spans) = parse_rgn_bytes(&patched, &name);
            assert_eq!(after.regions, file.regions, "{name}: regions moved");
            assert_eq!(after_spans, spans, "{name}: lines moved");
            assert_eq!(after.respawns.len(), want.len(), "{name}");
            for (i, (a, w)) in after.respawns.iter().zip(&want).enumerate() {
                let mut w = w.clone();
                for k in 0..3 {
                    assert!((a.pos[k] - w.pos[k]).abs() < 1e-3, "{name} {i}: pos");
                    w.pos[k] = a.pos[k];
                }
                assert_eq!(a, &w, "{name}: respawn {i}");
            }
            records += file.respawns.len();
        }
        println!(
            "{}: {} files, {records} respawns, {identical} rewritten byte for byte by format_respawn",
            p.name,
            files.len()
        );
        assert!(records > 0);
        total += records;
    }
    if total == 0 {
        eprintln!("skipped: no data set on this machine");
    }
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

/// The loop: find a respawn, dry run (nothing written), save (layer file, snapshot, the next read sees it, the
/// rest of the file unchanged), a second save snapshots the first, revert brings the original back.
#[test]
fn respawn_edit_loop_on_a_temporary_layer() {
    let repo = repo_root(None);
    let v6 = default_profiles(&repo).remove(0);
    if !v6.resource.join("Masquerade.prj").is_file() {
        eprintln!("skipped: no v6 data at {}", v6.resource.display());
        return;
    }
    // The v6 data needs the converter's overrides (FLYFF_V6_HOME: the main folder's .dev-v6); read only here.
    let Some(overrides) = v6.overrides.clone().filter(|o| o.is_dir()) else {
        eprintln!("skipped: no v6 overrides (set FLYFF_V6_HOME)");
        return;
    };
    let home_overrides = overrides.clone();
    let home = tempfile::tempdir().unwrap();
    let layer = EditorLayer::new(home.path(), "main").unwrap();
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource: v6.resource.clone(),
            overrides: Some(overrides.clone()),
            layer: Some(layer.clone()),
        }],
        home.path().join("maps"),
    );
    // The Small Aibatts west of Flaris (the respawn under the live-test point 6855, 3330).
    let p = call(&t, "point", json!({"x": 6855, "z": 3330}));
    let r = &p["respawns"][0];
    let id = r["id"].as_u64().unwrap();
    let count = r["max_count"].as_i64().unwrap();
    let rect: Vec<i64> = serde_json::from_value(r["rect"].clone()).unwrap();
    println!("respawn {id}: {} count {count} rect {rect:?}", r["what"]);

    let new_rect = [rect[0] - 10, rect[1] - 10, rect[2] + 10, rect[3] + 10];
    let args = json!({"id": id, "count": count + 5, "time": 30, "rect": new_rect});
    let dry = call(&t, "respawn_edit", args.clone());
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["after"]["max_count"], count + 5);
    assert_ne!(dry["diff"]["-"], dry["diff"]["+"]);
    assert!(!layer.data_dir().exists(), "a dry run wrote something");

    let mut save = args.clone();
    save["save"] = json!(true);
    let saved = call(&t, "respawn_edit", save);
    assert_eq!(saved["saved"]["first_edit"], true);
    let file = PathBuf::from(saved["saved"]["file"].as_str().unwrap());
    assert!(file.starts_with(layer.data_dir()));
    let rec = layer
        .record("World/WdMadrigal/WdMadrigal.rgn")
        .unwrap()
        .unwrap();
    let base_root = if rec.from == "override" {
        home_overrides.clone()
    } else {
        v6.resource.clone()
    };
    let base = std::fs::read(base_root.join(&rec.rel)).unwrap();
    let edited = std::fs::read(&file).unwrap();
    // Only that one line differs.
    let n = saved["line"].as_u64().unwrap() as u32;
    let line = saved["diff"]["+"].as_str().unwrap();
    assert!(
        replace_line(&base, n, line).unwrap() == edited,
        "more than line {n} changed"
    );
    assert!(saved["saved"]["snapshot"].as_str().is_some());

    // The reloaded profile (VFS with the layer) reads the edit.
    let p2 = call(&t, "point", json!({"x": 6855, "z": 3330}));
    let r2 = p2["respawns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(r2["max_count"], count + 5);
    assert_eq!(r2["respawn_s"], 30);
    assert_eq!(r2["rect"], json!(new_rect));

    // A second edit on top, then revert.
    let again = call(
        &t,
        "respawn_edit",
        json!({"id": id, "count": 1, "save": true}),
    );
    assert_eq!(again["saved"]["first_edit"], false);
    assert_eq!(again["before"]["max_count"], count + 5);
    let list = call(&t, "layer", json!({"action": "list"}));
    assert_eq!(list["files"].as_array().unwrap().len(), 1);
    let rev = call(
        &t,
        "layer",
        json!({"action": "revert", "path": "World/WdMadrigal/WdMadrigal.rgn"}),
    );
    assert!(rev["last_version_kept_in"].as_str().is_some());
    assert!(!file.exists());
    let p3 = call(&t, "point", json!({"x": 6855, "z": 3330}));
    assert_eq!(p3["respawns"][0]["max_count"], count);

    // Refusals.
    for bad in [
        json!({"id": id, "count": -1}),
        json!({"id": id, "time": 0}),
        json!({"id": id, "rect": [-5, 0, 10, 10]}),
        json!({"id": 999_999, "count": 1}),
        json!({"id": id}),
    ] {
        assert!(
            mcp::call_tool(&t, "respawn_edit", &bad).is_err(),
            "accepted {bad}"
        );
    }
}
