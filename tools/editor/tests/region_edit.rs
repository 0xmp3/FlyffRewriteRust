//! Step 5 of the editor tools, regions: the `region3` line patcher over both data sets, and the `region_edit` loop
//! (dry run, save into a temporary editor layer, the reload sees it, revert) on the v6 data. Skips a data set that
//! is not on this machine; never touches a real profile home.
//! `cargo test --profile fasttest -p flyff-editor --test region_edit -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::world::edit::{RegionEdit, parse_rgn_bytes};
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::world_text::rgn_patch::{line_text, patch_region_line, replace_line};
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

fn close3(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-3)
}

/// Every region of both data sets: its first line patched in place (position, rect, attribute, teleport world and
/// position, all regions of a file at once) parses back to exactly the edit; respawns, titles and line count stay.
#[test]
fn every_region_patches_back() {
    let repo = repo_root(None);
    let mut total = 0usize;
    for p in default_profiles(&repo) {
        let mut files = Vec::new();
        rgn_files(&p.resource.join("World"), &mut files);
        if files.is_empty() {
            eprintln!("{}: no data at {}, skipped", p.name, p.resource.display());
            continue;
        }
        let mut regions = 0usize;
        let mut older = 0usize;
        for f in &files {
            let name = f.display().to_string();
            let bytes = std::fs::read(f).unwrap();
            let (file, spans) = parse_rgn_bytes(&bytes, &name);
            let mut patched = bytes.clone();
            let mut want = file.regions.clone();
            for (i, (r, s)) in file.regions.iter().zip(&spans.regions).enumerate() {
                if r.version != 3 {
                    // older `region` / `region2` records (v6 WdEvent01): region_edit refuses them
                    older += 1;
                    continue;
                }
                let e = RegionEdit {
                    pos: Some([r.pos[0] + 1.5, r.pos[1] + 2.0, r.pos[2] - 3.25]),
                    rect: Some([r.rect[0] + 1, r.rect[1] + 2, r.rect[2] + 3, r.rect[3] + 4]),
                    attribute: Some(r.attribute ^ 0x400),
                    tele_world: Some(r.tele_world + 1),
                    tele_pos: Some([r.tele_pos[0] + 10.0, 50.0, r.tele_pos[2] + 20.0]),
                    music: Some(r.music + 3),
                    direct_music: Some(!r.direct_music),
                    script: Some(format!("scr{i}")),
                    sound: Some(String::new()),
                    key: Some(format!("k {i}")),
                    target_key: Some(!r.target_key),
                    req_item: Some(500 + i as u32),
                    req_item_count: Some(u32::MAX),
                    req_min_level: Some(15),
                    req_max_level: Some(60),
                    req_quest: Some(-1),
                    req_quest_flag: Some(2),
                    req_job: Some(i as i32 % 16),
                    req_gender: Some(1),
                    req_check_party: Some(true),
                    req_check_guild: Some(i % 2 == 0),
                    req_chao_key: Some(i % 3 == 0),
                };
                let line = line_text(&patched, s.first).unwrap();
                let new = patch_region_line(&line, &e).unwrap();
                patched = replace_line(&patched, s.first, &new).unwrap();
                want[i] = e.apply(r);
            }
            let (after, after_spans) = parse_rgn_bytes(&patched, &name);
            assert_eq!(after.respawns, file.respawns, "{name}: respawns changed");
            assert_eq!(after.regions.len(), want.len());
            for (i, (a, w)) in after.regions.iter().zip(&want).enumerate() {
                assert!(
                    close3(a.pos, w.pos) && close3(a.tele_pos, w.tele_pos),
                    "{name}: region {i}"
                );
                let (mut a, mut w) = (a.clone(), w.clone());
                (a.pos, a.tele_pos, w.pos, w.tele_pos) = ([0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]);
                assert_eq!(a, w, "{name}: region {i} differs from the edit");
            }
            let lines = |b: &[u8]| {
                String::from_utf16_lossy(
                    &b.chunks(2)
                        .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
                        .collect::<Vec<_>>(),
                )
                .lines()
                .count()
            };
            assert_eq!(lines(&bytes), lines(&patched), "{name}: line count changed");
            assert_eq!(after_spans.regions, spans.regions, "{name}: records moved");
            regions += file.regions.len();
        }
        println!(
            "{}: {} .rgn, {regions} regions ({older} older region records skipped)",
            p.name,
            files.len()
        );
        total += regions;
    }
    if total == 0 {
        eprintln!("no .rgn data on this machine: nothing checked");
    }
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

/// The loop on the Flaris trigger region east of the Small Aibatts: dry run, save (only its line changes), the
/// reload reads it, revert; refusals.
#[test]
fn region_edit_loop_on_a_temporary_layer() {
    let repo = repo_root(None);
    let v6 = default_profiles(&repo).remove(0);
    if !v6.resource.join("Masquerade.prj").is_file() {
        eprintln!("skipped: no v6 data at {}", v6.resource.display());
        return;
    }
    let Some(overrides) = v6.overrides.clone().filter(|o| o.is_dir()) else {
        eprintln!("skipped: no v6 overrides (set FLYFF_V6_HOME)");
        return;
    };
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
    let a = call(
        &t,
        "area",
        json!({"x0": 6800, "z0": 3280, "x1": 6880, "z1": 3360, "types": ["regions"]}),
    );
    let r = &a["regions"][0];
    let id = r["id"].as_u64().unwrap();
    let rect: Vec<i64> = serde_json::from_value(r["rect"].clone()).unwrap();
    println!("region {id}: {} rect {rect:?}", r["kind"]);
    let new_rect = [rect[0] - 5, rect[1] - 5, rect[2] + 5, rect[3] + 5];
    let args = json!({"id": id, "rect": new_rect, "attribute": "0x10"});
    let dry = call(&t, "region_edit", args.clone());
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["after"]["rect"], json!(new_rect));
    assert!(!layer.data_dir().exists(), "a dry run wrote something");

    let mut save = args.clone();
    save["save"] = json!(true);
    let saved = call(&t, "region_edit", save);
    assert_eq!(saved["saved"]["first_edit"], true);
    let file = PathBuf::from(saved["saved"]["file"].as_str().unwrap());
    let rec = layer
        .record("World/WdMadrigal/WdMadrigal.rgn")
        .unwrap()
        .unwrap();
    let base_root = if rec.from == "override" {
        overrides.clone()
    } else {
        v6.resource.clone()
    };
    let base = std::fs::read(base_root.join(&rec.rel)).unwrap();
    let n = saved["line"].as_u64().unwrap() as u32;
    let line = saved["diff"]["+"].as_str().unwrap();
    assert!(
        replace_line(&base, n, line).unwrap() == std::fs::read(&file).unwrap(),
        "more than line {n} changed"
    );

    let a2 = call(
        &t,
        "area",
        json!({"x0": 6800, "z0": 3280, "x1": 6880, "z1": 3360, "types": ["regions"]}),
    );
    let r2 = a2["regions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(r2["rect"], json!(new_rect));
    assert_eq!(r2["attribute"], "0x10");

    call(
        &t,
        "layer",
        json!({"action": "revert", "path": "World/WdMadrigal/WdMadrigal.rgn"}),
    );
    assert!(!file.exists());
    for bad in [
        json!({"id": id, "rect": [-5, 0, 10, 10]}),
        json!({"id": id, "pos": [-1, 0, 5]}),
        json!({"id": id, "attribute": "zz"}),
        json!({"id": 999_999, "rect": [0, 0, 10, 10]}),
        json!({"id": id}),
    ] {
        assert!(
            mcp::call_tool(&t, "region_edit", &bad).is_err(),
            "accepted {bad}"
        );
    }
}

/// A region's title through its string-table key: `area` answers `title_key`, `data_edit` on the world's
/// `.txt.txt` sets the text, and the game's loader reads it as the region's title (Flaris' trigger region 24).
#[test]
fn region_title_through_its_key() {
    let repo = repo_root(None);
    let v6 = default_profiles(&repo).remove(0);
    if !v6.resource.join("Masquerade.prj").is_file() {
        eprintln!("skipped: no v6 data at {}", v6.resource.display());
        return;
    }
    let Some(overrides) = v6.overrides.clone().filter(|o| o.is_dir()) else {
        eprintln!("skipped: no v6 overrides (set FLYFF_V6_HOME)");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let layer = EditorLayer::new(home.path(), "main").unwrap();
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource: v6.resource.clone(),
            overrides: Some(overrides),
            layer: Some(layer.clone()),
        }],
        home.path().join("maps"),
    );
    let a = call(
        &t,
        "area",
        json!({"x0": 6800, "z0": 3200, "x1": 7100, "z1": 3500, "types": ["regions"]}),
    );
    let r = a["regions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["title_key"].is_string())
        .expect("a region with a title key near Flaris")
        .clone();
    let key = r["title_key"].as_str().unwrap();
    let out = call(
        &t,
        "data_edit",
        json!({"file": "World/WdMadrigal/WdMadrigal.txt.txt", "row": key, "text": "Flaris Gate", "save": true}),
    );
    assert!(out["saved"].is_object(), "{out}");
    assert!(
        out["game"]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(
                |c| c["path"].as_str().unwrap().ends_with("].title") && c["after"] == "Flaris Gate"
            ),
        "{out}"
    );
    let again = call(
        &t,
        "area",
        json!({"x0": 6800, "z0": 3200, "x1": 7100, "z1": 3500, "types": ["regions"]}),
    );
    let same = again["regions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == r["id"])
        .unwrap();
    assert_eq!(same["title"], "Flaris Gate");
}
