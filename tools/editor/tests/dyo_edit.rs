//! Step 5 of the editor tools, NPCs: the `.dyo` placement patch over both data sets, and the `npc_edit` loop
//! (dry run, save into a temporary editor layer, the reload sees it, revert) on the v6 data. Skips a data set that is
//! not on this machine. Never touches a real profile home: the layer is a temporary folder (the loop reads the v6
//! overrides of `FLYFF_V6_HOME`, the main folder's `.dev-v6`).
//! `cargo test --profile fasttest -p flyff-editor --test dyo_edit -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::objects::OLD_MPU;
use flyff_formats::writer::{DYO_ANGLE_AT, DYO_POS_AT, dyo_record_offsets, patch_dyo_placement};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn dyo_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            dyo_files(&p, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("dyo"))
        {
            out.push(p);
        }
    }
}

/// Every record of every `.dyo` of both data sets: the offsets point at the record (its type word and its base
/// read back from there), and moving and turning every record at once parses back to exactly those placements,
/// with no byte outside the yaw and position fields changed.
#[test]
fn every_dyo_record_patches_back() {
    let repo = repo_root(None);
    let mut total = 0usize;
    for p in default_profiles(&repo) {
        let mut files = Vec::new();
        dyo_files(&p.resource.join("World"), &mut files);
        if files.is_empty() {
            eprintln!("{}: no data at {}, skipped", p.name, p.resource.display());
            continue;
        }
        let mut records = 0usize;
        for f in &files {
            let name = f.display().to_string();
            let bytes = std::fs::read(f).unwrap();
            let file = flyff_formats::dyo::parse(&bytes).unwrap().value;
            let offsets = dyo_record_offsets(&file).unwrap();
            let mut patched = bytes.clone();
            let mut want = file.clone();
            let mut fields = vec![false; bytes.len()];
            for (i, (r, &at)) in file.records.iter().zip(&offsets).enumerate() {
                let ty = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                assert_eq!(ty, r.obj_type, "{name}: record {i} at {at}");
                let angle = (r.base.angle + 37.5).rem_euclid(360.0);
                let pos = r.base.absolute_position(None);
                let moved = [pos[0] + 12.0, pos[1] + 1.5, pos[2] - 8.0];
                let stored = [moved[0] / OLD_MPU, moved[1], moved[2] / OLD_MPU];
                patched = patch_dyo_placement(&patched, at, Some(angle), Some(stored)).unwrap();
                want.records[i].base.angle = angle;
                want.records[i].base.pos_stored = stored;
                for k in (at + DYO_ANGLE_AT..at + DYO_ANGLE_AT + 4)
                    .chain(at + DYO_POS_AT..at + DYO_POS_AT + 12)
                {
                    fields[k] = true;
                }
            }
            let after = flyff_formats::dyo::parse(&patched).unwrap().value;
            assert_eq!(
                after, want,
                "{name}: the patched file differs from the edit"
            );
            for (k, (a, b)) in bytes.iter().zip(&patched).enumerate() {
                assert!(
                    a == b || fields[k],
                    "{name}: byte {k} outside the fields changed"
                );
            }
            records += file.records.len();
        }
        println!("{}: {} .dyo, {records} records", p.name, files.len());
        total += records;
    }
    if total == 0 {
        eprintln!("no .dyo data on this machine: nothing checked");
    }
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

/// The loop: find Juria, dry run (nothing written), save (layer file, snapshot, the next read sees it, only her
/// yaw and position bytes differ from the base), revert brings the original back; refusals.
#[test]
fn npc_edit_loop_on_a_temporary_layer() {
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
    let found = call(&t, "find", json!({"text": "Juria"}));
    let juria = &found["npcs_and_ctrls"][0];
    assert_eq!(juria["name"], "Juria");
    let id = juria["id"].as_u64().unwrap();
    let pos: Vec<f64> = serde_json::from_value(juria["pos"].clone()).unwrap();
    println!("Juria: record {id} at {pos:?}, angle {}", juria["angle"]);

    let to = [pos[0] + 6.0, pos[1], pos[2] - 4.0];
    let args = json!({"id": id, "pos": to, "angle": 90});
    let dry = call(&t, "npc_edit", args.clone());
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["after"]["angle"], 90.0);
    assert!(!layer.data_dir().exists(), "a dry run wrote something");

    let mut save = args.clone();
    save["save"] = json!(true);
    let saved = call(&t, "npc_edit", save);
    assert_eq!(saved["saved"]["first_edit"], true);
    let file = PathBuf::from(saved["saved"]["file"].as_str().unwrap());
    assert!(file.starts_with(layer.data_dir()));
    let rec = layer
        .record("World/WdMadrigal/WdMadrigal.dyo")
        .unwrap()
        .unwrap();
    let base_root = if rec.from == "override" {
        overrides.clone()
    } else {
        v6.resource.clone()
    };
    let base = std::fs::read(base_root.join(&rec.rel)).unwrap();
    let edited = std::fs::read(&file).unwrap();
    let at = saved["offset"].as_u64().unwrap() as usize;
    let changed: Vec<usize> = base
        .iter()
        .zip(&edited)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(k, _)| k)
        .collect();
    assert_eq!(base.len(), edited.len());
    assert!(!changed.is_empty());
    assert!(
        changed
            .iter()
            .all(|&k| (at + DYO_ANGLE_AT..at + DYO_POS_AT + 12).contains(&k)),
        "bytes outside Juria's yaw and position changed: {changed:?}"
    );

    // The reloaded profile (VFS with the layer) reads the edit.
    let again = call(&t, "find", json!({"text": "Juria"}));
    let j2 = again["npcs_and_ctrls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .unwrap();
    let p2: Vec<f64> = serde_json::from_value(j2["pos"].clone()).unwrap();
    assert!(
        (p2[0] - to[0]).abs() < 0.01 && (p2[2] - to[2]).abs() < 0.01,
        "{p2:?}"
    );
    assert_eq!(j2["angle"], 90.0);

    let rev = call(
        &t,
        "layer",
        json!({"action": "revert", "path": "World/WdMadrigal/WdMadrigal.dyo"}),
    );
    assert!(rev["last_version_kept_in"].as_str().is_some());
    assert!(!file.exists());
    let back = call(&t, "find", json!({"text": "Juria"}));
    assert_eq!(back["npcs_and_ctrls"][0]["pos"], juria["pos"]);

    // Refusals.
    for bad in [
        json!({"id": id, "pos": [-5, 100, 10]}),
        json!({"id": id, "pos": [6000, 100, 999_999]}),
        json!({"id": 999_999, "angle": 10}),
        json!({"id": id}),
    ] {
        assert!(
            mcp::call_tool(&t, "npc_edit", &bad).is_err(),
            "accepted {bad}"
        );
    }
}
