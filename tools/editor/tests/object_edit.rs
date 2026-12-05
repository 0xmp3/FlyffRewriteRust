//! Step 5 of the editor tools, static objects: the `.lnd` object patch over both data sets, and the `object_edit`
//! loop (dry run, save into a temporary editor layer, the reload sees it, revert) on the v6 data. Skips a data set
//! that is not on this machine; never touches a real profile home.
//! `cargo test --profile fasttest -p flyff-editor --test object_edit -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::lnd::{LandOptions, LandView, LayerMode};
use flyff_formats::writer::{
    DYO_ANGLE_AT, DYO_POS_AT, REC_PITCH_AT, REC_ROLL_AT, REC_SCALE_AT, lnd_object_offsets,
    patch_record_placement, patch_record_tilt,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn lnd_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            lnd_files(&p, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("lnd"))
        {
            out.push(p);
        }
    }
}

/// Every static object of every `.lnd` of both data sets: the offsets point at the record, and turning (yaw, pitch,
/// roll), moving and scaling every object of a land at once parses back to exactly that, with the heights, the sfx
/// and every byte outside those fields unchanged.
#[test]
fn every_land_object_patches_back() {
    let repo = repo_root(None);
    let opts = LandOptions {
        layers: LayerMode::Skip,
    };
    let mut total = 0usize;
    for p in default_profiles(&repo) {
        let mut files = Vec::new();
        lnd_files(&p.resource.join("World"), &mut files);
        if files.is_empty() {
            eprintln!("{}: no data at {}, skipped", p.name, p.resource.display());
            continue;
        }
        let mut objects = 0usize;
        for f in &files {
            let name = f.display().to_string();
            let bytes = std::fs::read(f).unwrap();
            let view = LandView::parse(&bytes).unwrap();
            let file = view.to_owned_with(&opts).unwrap();
            let offsets = lnd_object_offsets(&file.objects, view.objects_offset()).unwrap();
            let mut patched = bytes.clone();
            let mut want = file.objects.clone();
            let mut fields = vec![false; bytes.len()];
            for (i, (r, &at)) in file.objects.iter().zip(&offsets).enumerate() {
                let ty = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                assert_eq!(ty, r.obj_type, "{name}: object {i} at {at}");
                let angle = (r.base.angle + 90.0).rem_euclid(360.0);
                let ps = r.base.pos_stored;
                let pos = [ps[0] + 0.5, ps[1] + 1.0, ps[2] - 0.25];
                let scale = r.base.scale.map(|v| v * 1.25);
                patched = patch_record_placement(&patched, at, Some(angle), Some(pos), Some(scale))
                    .unwrap();
                let (pitch, roll) = (r.base.axis[0] + 5.0, r.base.axis[2] - 7.0);
                patched = patch_record_tilt(&patched, at, Some(pitch), Some(roll)).unwrap();
                want[i].base.axis[0] = pitch;
                want[i].base.axis[2] = roll;
                want[i].base.angle = angle;
                want[i].base.pos_stored = pos;
                want[i].base.scale = scale;
                for k in (at + DYO_ANGLE_AT..at + DYO_ANGLE_AT + 4)
                    .chain(at + DYO_POS_AT..at + DYO_POS_AT + 12)
                    .chain(at + REC_SCALE_AT..at + REC_SCALE_AT + 12)
                    .chain(at + REC_PITCH_AT..at + REC_PITCH_AT + 4)
                    .chain(at + REC_ROLL_AT..at + REC_ROLL_AT + 4)
                {
                    fields[k] = true;
                }
            }
            let after = LandView::parse(&patched)
                .unwrap()
                .to_owned_with(&opts)
                .unwrap();
            assert_eq!(
                after.objects, want,
                "{name}: the objects differ from the edit"
            );
            assert_eq!(after.sfx, file.sfx, "{name}: sfx changed");
            assert!(after.heights == file.heights, "{name}: heights changed");
            for (k, (a, b)) in bytes.iter().zip(&patched).enumerate() {
                assert!(
                    a == b || fields[k],
                    "{name}: byte {k} outside the fields changed"
                );
            }
            objects += file.objects.len();
        }
        println!("{}: {} .lnd, {objects} objects", p.name, files.len());
        total += objects;
    }
    if total == 0 {
        eprintln!("no .lnd data on this machine: nothing checked");
    }
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

/// The loop on the Flaris rock MaFlRe01 (land 13-6, ordinal 31, the playerbots' old stuck spot): dry run, save,
/// the reload reads it, revert; refusals (another land, a zero scale, an unknown ordinal).
#[test]
fn object_edit_loop_on_a_temporary_layer() {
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
    let rock = |t: &WorldTools| -> Value {
        let p = call(
            t,
            "point",
            json!({"x": 6855, "z": 3330, "radius": 15, "detail": "full"}),
        );
        p["objects_near"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["model"] == "MaFlRe01")
            .unwrap()
            .clone()
    };
    let r = rock(&t);
    // The collision (the server's own builder over the same files) holds the rock at its spot.
    let top = |t: &WorldTools| {
        call(t, "point", json!({"x": 6855, "z": 3330}))["top_surface_height"]
            .as_f64()
            .unwrap()
    };
    let top0 = top(&t);
    assert!(top0 > 108.0, "the rock's top {top0}");
    assert_eq!(r["land"], json!([13, 6]));
    let ordinal = r["ordinal"].as_u64().unwrap();
    assert!(r.get("pitch").is_none() && r.get("roll").is_none(), "{r}");
    let args = json!({"land": [13, 6], "ordinal": ordinal, "pos": [6862.5, 105.0, 3325.0], "angle": 45, "pitch": 10, "roll": -200, "scale": [1.5, 1.5, 1.5]});
    let dry = call(&t, "object_edit", args.clone());
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["after"]["pitch"], 10.0);
    assert_eq!(dry["after"]["roll"], 160.0, "the roll wraps into -180..180");
    assert!(
        dry["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().starts_with("roll -200")),
        "{dry}"
    );
    assert!(!layer.data_dir().exists(), "a dry run wrote something");

    let mut save = args.clone();
    save["save"] = json!(true);
    let saved = call(&t, "object_edit", save);
    assert_eq!(saved["saved"]["first_edit"], true);
    let file = PathBuf::from(saved["saved"]["file"].as_str().unwrap());
    assert!(file.starts_with(layer.data_dir()));
    let top1 = top(&t);
    println!("top surface at the rock's old spot: {top0} -> {top1}");
    assert!(
        (top1 - 105.0).abs() < 0.1,
        "the collision did not move with the rock: {top1}"
    );
    let r2 = rock(&t);
    assert_eq!(r2["pos"], json!([6862.5, 105.0, 3325.0]));
    assert_eq!(r2["angle"], 45.0);
    assert_eq!(r2["pitch"], 10.0);
    assert_eq!(r2["roll"], 160.0);
    assert_eq!(r2["scale"], json!([1.5, 1.5, 1.5]));

    let list = call(&t, "layer", json!({"action": "list"}));
    let rel = list["files"][0]["path"].as_str().unwrap().to_owned();
    call(&t, "layer", json!({"action": "revert", "path": rel}));
    assert!(!file.exists());
    assert_eq!(rock(&t)["pos"], r["pos"]);

    // the batch (multi-select, paste) carries pitch and roll too: an edit, and an added copy
    let b = call(
        &t,
        "objects_batch",
        json!({"save": true, "ops": [
            {"op": "edit", "land": [13, 6], "ordinal": ordinal, "pitch": -12.5},
            {"op": "add", "model": "MaFlRe01", "x": 6830, "z": 3330, "angle": 30, "pitch": 4, "roll": 6},
        ]}),
    );
    println!("{b}");
    let rb = rock(&t);
    assert_eq!(rb["pitch"], -12.5);
    assert!(rb.get("roll").is_none(), "{rb}");
    assert_eq!(rb["angle"], r["angle"]);
    let near = call(
        &t,
        "point",
        json!({"x": 6830, "z": 3330, "radius": 2, "detail": "full"}),
    );
    let copy = near["objects_near"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["model"] == "MaFlRe01")
        .unwrap()
        .clone();
    assert_eq!(
        (copy["pitch"].clone(), copy["roll"].clone()),
        (json!(4.0), json!(6.0))
    );
    let list = call(&t, "layer", json!({"action": "list"}));
    let rel = list["files"][0]["path"].as_str().unwrap().to_owned();
    call(&t, "layer", json!({"action": "revert", "path": rel}));
    assert!(rock(&t).get("pitch").is_none());

    // another land is a move between the two land files now (round 2): a dry run says so
    let across = call(
        &t,
        "object_edit",
        json!({"land": [13, 6], "ordinal": ordinal, "pos": [7200, 105, 3329]}),
    );
    assert_eq!(across["moved_land"]["to"], json!([14, 6]), "{across}");
    assert_eq!(across["dry_run"], true);

    for bad in [
        json!({"land": [13, 6], "ordinal": ordinal, "scale": [0, 1, 1]}),
        json!({"land": [13, 6], "ordinal": 999_999, "angle": 10}),
        json!({"land": [99, 6], "ordinal": 0, "angle": 10}),
        json!({"land": [13, 6], "ordinal": ordinal}),
    ] {
        assert!(
            mcp::call_tool(&t, "object_edit", &bad).is_err(),
            "accepted {bad}"
        );
    }
}
