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

/// The paint rule on two synthetic layers: the painted texture goes up, the layer above it down by the same factor,
/// a missing texture gets a layer on top with the colour map of layer 0, the touched patch is enabled for it.
#[test]
fn paint_rule() {
    use flyff_editor::world::terrain::{Paint, paint_land};
    use flyff_formats::lnd::LandLayer;
    let layer = |tex: u16, a: u32| LandLayer {
        texture_id: tex,
        patch_enable: vec![1; 256],
        light_map: vec![(a << 24) | 0x0040_5060; 128 * 128],
    };
    let mut layers = vec![layer(10, 255), layer(20, 200)];
    // land at the origin, 512 m; paint texture 10 (the base) at full strength around texel (10, 10)
    let at = 10.0 * 512.0 / 112.0;
    let p = Paint {
        x: at,
        z: at,
        radius: 3.0,
        hardness: 1.0,
        strength: 1.0,
        texture: 10,
        erase: false,
    };
    let (n, added) = paint_land(&mut layers, [0.0, 0.0], 512.0, &p).unwrap();
    assert!(n >= 1 && !added);
    assert_eq!(
        layers[1].light_map[10 * 128 + 10] >> 24,
        0,
        "the layer above was not cleared"
    );
    assert_eq!(
        layers[1].light_map[0] >> 24,
        200,
        "a texel outside the brush changed"
    );
    // a new texture: a layer on top, with the colour of layer 0 and alpha only under the brush
    let p2 = Paint {
        texture: 30,
        strength: 0.5,
        ..p
    };
    let (n2, added2) = paint_land(&mut layers, [0.0, 0.0], 512.0, &p2).unwrap();
    assert!(n2 >= 1 && added2);
    let top = &layers[2];
    assert_eq!(top.texture_id, 30);
    assert_eq!(top.light_map[10 * 128 + 10] & 0x00FF_FFFF, 0x0040_5060);
    assert!((126..=129).contains(&(top.light_map[10 * 128 + 10] >> 24)));
    assert_eq!(top.light_map[0] >> 24, 0);
    assert_eq!(
        top.patch_enable[16 + 1], // patch (1, 1)
        1,
        "the painted patch is not enabled"
    );
    assert_eq!(top.patch_enable[15 * 16 + 15], 0);
    // the eraser takes texture 30 off again and adds nothing for a texture the land does not have
    let e = Paint {
        erase: true,
        strength: 1.0,
        ..p2
    };
    let (n3, added3) = paint_land(&mut layers, [0.0, 0.0], 512.0, &e).unwrap();
    assert!(n3 >= 1 && !added3);
    assert_eq!(layers[2].light_map[10 * 128 + 10] >> 24, 0);
    let none = Paint { texture: 99, ..e };
    assert_eq!(
        paint_land(&mut layers, [0.0, 0.0], 512.0, &none).unwrap(),
        (0, false)
    );
    assert_eq!(layers.len(), 3);
}

#[test]
fn terrain_paint_loop_only_layers_change() {
    use flyff_formats::lnd::{LandOptions, LayerMode};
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
    let args =
        json!({"x": 6656, "z": 3072, "radius": 15, "texture": 1, "strength": 0.8, "save": true});
    let out = call(&t, "terrain_paint", args);
    println!("{}", serde_json::to_string_pretty(&out["lands"]).unwrap());
    assert_eq!(out["saved"]["files"].as_array().unwrap().len(), 4);
    let opts = LandOptions {
        layers: LayerMode::Load,
    };
    for (lx, lz) in [(12usize, 5usize), (13, 5), (12, 6), (13, 6)] {
        let rel = format!("world/wdmadrigal/wdmadrigal{lx:02}-{lz:02}.lnd");
        let rec = layer.record(&rel).unwrap().unwrap();
        let root = if rec.from == "override" {
            overrides.clone()
        } else {
            v6.resource.clone()
        };
        let a = flyff_formats::lnd::parse(&std::fs::read(root.join(&rec.rel)).unwrap(), &opts)
            .unwrap()
            .value;
        let b = flyff_formats::lnd::parse(
            &std::fs::read(layer.data_dir().join(&rec.rel)).unwrap(),
            &opts,
        )
        .unwrap()
        .value;
        assert!(
            a.heights == b.heights
                && a.water == b.water
                && a.objects == b.objects
                && a.sfx == b.sfx,
            "{rel}"
        );
        assert_ne!(a.layers, b.layers, "{rel}: the layers did not change");
    }
    let list = call(&t, "layer", json!({"action": "list"}));
    for f in list["files"].as_array().unwrap() {
        call(
            &t,
            "layer",
            json!({"action": "revert", "path": f["path"].as_str().unwrap()}),
        );
    }
    assert!(
        call(&t, "layer", json!({"action": "list"}))["files"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for bad in [
        json!({"x": 6656, "z": 3072, "radius": 0, "texture": 1}),
        json!({"x": 6656, "z": 3072, "radius": 10, "texture": 1, "strength": 2}),
        json!({"x": 6656, "z": 3072, "radius": 10, "texture": 70000}),
        json!({"x": -5, "z": 3072, "radius": 10, "texture": 1}),
    ] {
        assert!(
            mcp::call_tool(&t, "terrain_paint", &bad).is_err(),
            "accepted {bad}"
        );
    }
}

/// The attribute mode on a land corner (four lands): every vertex inside the square brush gets the attribute in
/// every land holding it, no height part moves by more than the f32 step, no byte outside the height table changes;
/// painting `none` clears it, undo gives the original bytes back. The noise mode: a dry run and its save agree.
#[test]
fn attribute_and_noise_on_a_land_corner() {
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
    let (x, z) = (6656.0, 3072.0);
    let lands = ["12-05", "13-05", "12-06", "13-06"];
    let path = |l: &str| format!("World/WdMadrigal/WdMadrigal{l}.lnd");
    let base: Vec<Vec<u8>> = lands
        .iter()
        .map(|l| {
            std::fs::read(overrides.join(path(l)))
                .or_else(|_| std::fs::read(v6.resource.join(path(l))))
                .unwrap()
        })
        .collect();

    let out = call(
        &t,
        "terrain_edit",
        json!({"x": x, "z": z, "radius": 12, "mode": "attribute", "attribute": "die", "shape": "square", "save": true}),
    );
    assert_eq!(out["saved"]["files"].as_array().unwrap().len(), 4, "{out}");
    assert_eq!(out["attribute"], "die");
    // a 4 m grid, the rim (12 m) outside: -8..8 m on each axis, 5 x 5
    assert_eq!(out["vertices_changed"], 25, "{out}");
    let p = call(&t, "point", json!({"x": x, "z": z}));
    assert_eq!(p["height_attribute"], "DIE", "{p}");
    for (l, b) in lands.iter().zip(&base) {
        let now = std::fs::read(layer.data_dir().join(path(l))).unwrap();
        let (h0, h1) = (heights(b), heights(&now));
        let off = LandView::parse(b).unwrap().heights_offset();
        let mut die = 0;
        for (i, (a, c)) in h0.iter().zip(&h1).enumerate() {
            // the file stores height + 4000 in one f32: about 0.5 mm steps there (the original's format too)
            let (ha, hc) = (a - attribute_of(*a), c - attribute_of(*c));
            assert!(
                (ha - hc).abs() < 0.001,
                "{l}: height {i} moved: {ha} -> {hc}"
            );
            if attribute_of(*c) == 4000.0 {
                die += 1;
            }
        }
        assert!(die > 0, "{l}: no vertex got the attribute");
        let table = off..off + 4 * HEIGHT_DIM * HEIGHT_DIM;
        assert!(
            b.iter()
                .zip(&now)
                .enumerate()
                .all(|(i, (p, q))| p == q || table.contains(&i)),
            "{l}: a byte outside the heights changed"
        );
    }
    // none over it clears the attribute (the data has none at this corner); painting it back cannot give the exact
    // bytes (the f32 step above), undo does: undo twice, the original files
    let back = call(
        &t,
        "terrain_edit",
        json!({"x": x, "z": z, "radius": 12, "mode": "attribute", "attribute": "none", "shape": "square", "save": true}),
    );
    assert!(back["saved"].is_object(), "{back}");
    let p = call(&t, "point", json!({"x": x, "z": z}));
    assert_eq!(p["height_attribute"], "none", "{p}");
    call(&t, "layer", json!({"action": "undo"}));
    call(&t, "layer", json!({"action": "undo"}));
    for (l, b) in lands.iter().zip(&base) {
        let p = layer.data_dir().join(path(l));
        let now = std::fs::read(&p).unwrap_or_else(|_| b.clone());
        assert!(&now == b, "{l}: undo did not restore it");
    }

    // noise: the dry run and the save give the same change
    let args = json!({"x": x + 40.0, "z": z + 40.0, "radius": 16, "mode": "noise", "amount": 3});
    let dry = call(&t, "terrain_edit", args.clone());
    let mut s = args.clone();
    s["save"] = json!(true);
    let saved = call(&t, "terrain_edit", s);
    assert_eq!(dry["change_m"], saved["change_m"]);
    assert_eq!(
        dry["centre_height"]["after"],
        saved["centre_height"]["after"]
    );
    assert!(dry["vertices_changed"].as_u64().unwrap() > 10);
    println!(
        "noise: {} vertices, change {}",
        dry["vertices_changed"], dry["change_m"]
    );
}
