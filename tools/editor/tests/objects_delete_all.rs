//! "Delete all objects" (`objects_delete_all`, ATools' `DeleteAll`) and its writer `lnd_keep_records`:
//! - every `.lnd` of both data sets: keeping every other record of each table parses back to exactly those, with
//!   heights, water and layers unchanged;
//! - the loop on a temporary layer: a box on Flaris (dry run writes nothing, the save empties the box and keeps what
//!   stands outside it, undo restores every file byte for byte) and a whole-world dry run on DuDaDk.
//!
//! `cargo test --profile fasttest -p flyff-editor --test objects_delete_all -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::lnd::{LandOptions, LandView, LayerMode};
use flyff_formats::writer::{LndTable, lnd_keep_records};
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

#[test]
fn every_land_keeps_every_other_record() {
    let repo = repo_root(None);
    let opts = LandOptions {
        layers: LayerMode::Load,
    };
    let mut total = 0usize;
    for p in default_profiles(&repo) {
        let mut files = Vec::new();
        lnd_files(&p.resource.join("World"), &mut files);
        if files.is_empty() {
            eprintln!("{}: no data at {}, skipped", p.name, p.resource.display());
            continue;
        }
        let mut removed = 0usize;
        for f in &files {
            let name = f.display().to_string();
            let bytes = std::fs::read(f).unwrap();
            let file = LandView::parse(&bytes)
                .unwrap()
                .to_owned_with(&opts)
                .unwrap();
            let keep_o: Vec<bool> = (0..file.objects.len()).map(|i| i % 2 == 1).collect();
            let mut out = lnd_keep_records(&bytes, LndTable::Objects, &keep_o).unwrap();
            let sfx = file.sfx.clone().unwrap_or_default();
            let keep_s: Vec<bool> = (0..sfx.len()).map(|i| i % 3 == 0).collect();
            out = lnd_keep_records(&out, LndTable::Sfx, &keep_s).unwrap();
            let after = LandView::parse(&out).unwrap().to_owned_with(&opts).unwrap();
            let pick = |v: &[_], k: &[bool]| -> Vec<_> {
                v.iter()
                    .zip(k)
                    .filter(|(_, k)| **k)
                    .map(|(r, _): (&flyff_formats::objects::ObjRecord, _)| r.clone())
                    .collect()
            };
            assert_eq!(
                after.objects,
                pick(&file.objects, &keep_o),
                "{name}: objects"
            );
            assert_eq!(
                after.sfx.clone().unwrap_or_default(),
                pick(&sfx, &keep_s),
                "{name}: sfx"
            );
            assert_eq!(
                after.sfx.is_some(),
                file.sfx.is_some(),
                "{name}: sfx section"
            );
            assert!(after.heights == file.heights, "{name}: heights");
            assert!(after.water == file.water, "{name}: water");
            assert!(after.layers == file.layers, "{name}: layers");
            // the same list again changes nothing; a wrong length is refused
            let all: Vec<bool> = vec![true; after.objects.len()];
            assert_eq!(
                lnd_keep_records(&out, LndTable::Objects, &all).unwrap(),
                out
            );
            assert!(
                lnd_keep_records(
                    &out,
                    LndTable::Objects,
                    &vec![true; after.objects.len() + 1]
                )
                .is_err()
            );
            removed +=
                keep_o.iter().filter(|k| !**k).count() + keep_s.iter().filter(|k| !**k).count();
        }
        println!(
            "{}: {} .lnd, {removed} records dropped",
            p.name,
            files.len()
        );
        total += files.len();
    }
    if total == 0 {
        eprintln!("no .lnd data on this machine: nothing checked");
    }
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

/// How many static objects and sfx `area` finds in the box (its total).
fn total(t: &WorldTools, b: [f64; 4]) -> u64 {
    call(
        t,
        "area",
        json!({"x0": b[0], "z0": b[1], "x1": b[2], "z1": b[3], "types": ["objects"], "detail": "full"}),
    )["objects"]["total"]
        .as_u64()
        .unwrap()
}

#[test]
fn delete_all_loop_on_a_temporary_layer() {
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

    // a box on Flaris that crosses two lands (12-6 and 13-6)
    let b = [6500.0, 3200.0, 6700.0, 3400.0];
    let ring = [6400.0, 3100.0, 6800.0, 3500.0];
    let in_box = total(&t, b);
    let in_ring = total(&t, ring);
    assert!(
        in_box > 0 && in_ring > in_box,
        "box {in_box}, ring {in_ring}"
    );
    let lands = ["12-06", "13-06"];
    let path = |l: &str| format!("World/WdMadrigal/WdMadrigal{l}.lnd");
    let base: Vec<Vec<u8>> = lands
        .iter()
        .map(|l| std::fs::read(v6.resource.join(path(l))).unwrap())
        .collect();

    let args = json!({"area": b});
    let dry = call(&t, "objects_delete_all", args.clone());
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    let gone = dry["deleted_objects"].as_u64().unwrap() + dry["deleted_sfx"].as_u64().unwrap();
    assert_eq!(gone, in_box, "the dry run counts what area lists");
    assert_eq!(dry["files"].as_array().unwrap().len(), 2, "{dry}");
    assert!(!layer.data_dir().exists(), "a dry run wrote something");

    let mut save = args;
    save["save"] = json!(true);
    let saved = call(&t, "objects_delete_all", save);
    assert_eq!(saved["saved"]["files"], 2);
    assert_eq!(total(&t, b), 0, "the box is empty");
    assert_eq!(
        total(&t, ring),
        in_ring - in_box,
        "what stands outside stays"
    );
    let steps = call(&t, "layer", json!({"action": "list"}));
    println!("{}", steps);

    // one undo step brings everything back, byte for byte
    call(&t, "layer", json!({"action": "undo"}));
    assert_eq!(total(&t, b), in_box);
    for (l, want) in lands.iter().zip(&base) {
        let f = layer.data_dir().join(path(l));
        assert!(!f.exists(), "{l}: still in the layer after undo");
        assert_eq!(&std::fs::read(v6.resource.join(path(l))).unwrap(), want);
    }

    // a whole world, sfx only, and nothing at all are dry runs / refusals
    let w = call(&t, "objects_delete_all", json!({"world": "201"}));
    println!(
        "DuDaDk whole world: {} objects, {} sfx in {} files",
        w["deleted_objects"],
        w["deleted_sfx"],
        w["files"].as_array().unwrap().len()
    );
    assert_eq!(w["dry_run"], true);
    assert!(w["deleted_objects"].as_u64().unwrap() > 1000, "{w}");
    let s = call(
        &t,
        "objects_delete_all",
        json!({"world": "201", "kind": "sfx"}),
    );
    assert_eq!(s["deleted_objects"], 0);
    assert_eq!(s["deleted_sfx"], w["deleted_sfx"]);
    for bad in [
        json!({"kind": "npc"}),
        json!({"area": [1, 2, 3]}),
        json!({"area": [0, 0, "x", 1]}),
    ] {
        assert!(
            mcp::call_tool(&t, "objects_delete_all", &bad).is_err(),
            "accepted {bad}"
        );
    }
}
