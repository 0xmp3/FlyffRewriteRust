//! Step 5 of the editor tools, the terrain height brush: the weight and attribute rules, and the `terrain_edit`
//! loop on a land corner (four land files) on a temporary editor layer: dry run, save, the reload reads the new
//! height, every land holding a shared vertex agrees, the attributes stay, only height bytes change, revert.
//! `cargo test --profile fasttest -p flyff-editor --test terrain_edit -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::world::terrain::{attribute_of, weight};
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::lnd::{HEIGHT_DIM, LandView};
use serde_json::{Value, json};
use std::path::PathBuf;

#[test]
fn brush_rules() {
    assert_eq!(weight(0.0, 10.0, 0.5), 1.0);
    assert_eq!(weight(5.0, 10.0, 0.5), 1.0);
    assert!((weight(7.5, 10.0, 0.5) - 0.5).abs() < 1e-6);
    assert_eq!(weight(10.0, 10.0, 0.5), 0.0);
    assert_eq!(weight(3.0, 10.0, 0.0), 0.7);
    assert_eq!(attribute_of(105.0), 0.0);
    assert_eq!(attribute_of(1105.5), 1000.0);
    assert_eq!(attribute_of(3999.0), 3000.0);
    assert_eq!(attribute_of(4100.0), 4000.0);
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

fn heights(bytes: &[u8]) -> Vec<f32> {
    let v = LandView::parse(bytes).unwrap();
    v.heights().collect()
}

#[test]
fn terrain_edit_loop_on_a_land_corner() {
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
    // The corner of lands 12-5, 13-5, 12-6 and 13-6 of Madrigal (512 m lands).
    let (x, z) = (6656.0, 3072.0);
    let h0 = call(&t, "point", json!({"x": x, "z": z}))["terrain_height"]
        .as_f64()
        .unwrap();
    let args = json!({"x": x, "z": z, "radius": 20, "mode": "raise", "amount": 5, "hardness": 0.5});
    let dry = call(&t, "terrain_edit", args.clone());
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["lands"].as_array().unwrap().len(), 4);
    assert!(!layer.data_dir().exists(), "a dry run wrote something");

    let mut save = args.clone();
    save["save"] = json!(true);
    let saved = call(&t, "terrain_edit", save);
    let files = saved["saved"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 4);
    let h1 = call(&t, "point", json!({"x": x, "z": z}))["terrain_height"]
        .as_f64()
        .unwrap();
    println!("corner height {h0} -> {h1}");
    assert!((h1 - h0 - 5.0).abs() < 1e-3, "{h0} -> {h1}");

    // Each land: only height bytes changed, attributes kept; the shared corner vertex equal in all four.
    let mut corner = Vec::new();
    for (lx, lz) in [(12usize, 5usize), (13, 5), (12, 6), (13, 6)] {
        let rel = format!("world/wdmadrigal/wdmadrigal{lx:02}-{lz:02}.lnd");
        let rec = layer.record(&rel).unwrap().unwrap();
        let base_root = if rec.from == "override" {
            overrides.clone()
        } else {
            v6.resource.clone()
        };
        let base = std::fs::read(base_root.join(&rec.rel)).unwrap();
        let edited = std::fs::read(layer.data_dir().join(&rec.rel)).unwrap();
        assert_eq!(base.len(), edited.len());
        let at = LandView::parse(&base).unwrap().heights_offset();
        let hb = heights(&base);
        let he = heights(&edited);
        for (k, (a, b)) in base.iter().zip(&edited).enumerate() {
            assert!(
                a == b || (at..at + HEIGHT_DIM * HEIGHT_DIM * 4).contains(&k),
                "{rel}: byte {k} outside the heights changed"
            );
        }
        for (a, b) in hb.iter().zip(&he) {
            assert_eq!(
                attribute_of(*a),
                attribute_of(*b),
                "{rel}: an attribute changed"
            );
        }
        let ox = 6656 / 4 - lx * 128;
        let oz = 3072 / 4 - lz * 128;
        let c = he[oz * HEIGHT_DIM + ox];
        corner.push(c - attribute_of(c));
    }
    println!("the corner vertex in the four lands: {corner:?}");
    assert!(corner.windows(2).all(|w| w[0] == w[1]), "{corner:?}");

    // Revert all four.
    let list = call(&t, "layer", json!({"action": "list"}));
    for f in list["files"].as_array().unwrap() {
        call(
            &t,
            "layer",
            json!({"action": "revert", "path": f["path"].as_str().unwrap()}),
        );
    }
    let h2 = call(&t, "point", json!({"x": x, "z": z}))["terrain_height"]
        .as_f64()
        .unwrap();
    assert_eq!(h2, h0);
    let files: Vec<PathBuf> = std::fs::read_dir(layer.data_dir())
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    println!("layer after revert: {files:?}");

    for bad in [
        json!({"x": x, "z": z, "radius": 0, "mode": "raise", "amount": 1}),
        json!({"x": x, "z": z, "radius": 500, "mode": "raise", "amount": 1}),
        json!({"x": x, "z": z, "radius": 10, "mode": "raise", "amount": 200}),
        json!({"x": x, "z": z, "radius": 10, "mode": "dig", "amount": 1}),
        json!({"x": -50, "z": z, "radius": 10, "mode": "raise", "amount": 1}),
    ] {
        assert!(
            mcp::call_tool(&t, "terrain_edit", &bad).is_err(),
            "accepted {bad}"
        );
    }
}
