//! Undo / redo of the editor layer: one step per edit (a terrain stroke over four land files is one step), undo
//! back to the original (the files leave the layer), redo, a new edit clears the redo list, a revert clears all.
//! v6 data on a temporary layer. `cargo test --profile fasttest -p flyff-editor --test undo -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use serde_json::{Value, json};

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn undo_redo_steps() {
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
    let height = |t: &WorldTools| {
        call(t, "point", json!({"x": 6656, "z": 3072}))["terrain_height"]
            .as_f64()
            .unwrap()
    };
    let count = |t: &WorldTools| {
        call(t, "point", json!({"x": 6855, "z": 3330}))["respawns"][0]["max_count"]
            .as_i64()
            .unwrap()
    };
    let files = |t: &WorldTools| {
        call(t, "layer", json!({"action": "list"}))["files"]
            .as_array()
            .unwrap()
            .len()
    };
    let (h0, c0) = (height(&t), count(&t));
    let id = call(&t, "point", json!({"x": 6855, "z": 3330}))["respawns"][0]["id"].clone();

    call(
        &t,
        "terrain_edit",
        json!({"x": 6656, "z": 3072, "radius": 20, "mode": "raise", "amount": 5, "save": true}),
    );
    call(
        &t,
        "respawn_edit",
        json!({"id": id, "count": 3, "save": true}),
    );
    assert_eq!(files(&t), 5);
    let list = call(&t, "layer", json!({"action": "list"}));
    println!("undo list: {}", list["undo"]);
    assert_eq!(list["undo"].as_array().unwrap().len(), 2);

    // undo the spawn, then the stroke (all four lands at once)
    call(&t, "layer", json!({"action": "undo"}));
    assert_eq!(count(&t), c0);
    assert!((height(&t) - h0 - 5.0).abs() < 1e-3);
    call(&t, "layer", json!({"action": "undo"}));
    assert_eq!(height(&t), h0);
    assert_eq!(
        files(&t),
        0,
        "the stroke's lands should have left the layer"
    );
    let nothing = call(&t, "layer", json!({"action": "undo"}));
    assert!(nothing["undo"].is_null());

    // redo both
    call(&t, "layer", json!({"action": "redo"}));
    assert!((height(&t) - h0 - 5.0).abs() < 1e-3);
    call(&t, "layer", json!({"action": "redo"}));
    assert_eq!(count(&t), 3);

    // undo one, then a new edit clears the redo list
    call(&t, "layer", json!({"action": "undo"}));
    call(
        &t,
        "respawn_edit",
        json!({"id": id, "count": 7, "save": true}),
    );
    let list = call(&t, "layer", json!({"action": "list"}));
    assert!(list["redo"].as_array().unwrap().is_empty());
    assert_eq!(count(&t), 7);

    // a revert ends the steps
    call(
        &t,
        "layer",
        json!({"action": "revert", "path": "World/WdMadrigal/WdMadrigal.rgn"}),
    );
    let list = call(&t, "layer", json!({"action": "list"}));
    assert!(list["undo"].as_array().unwrap().is_empty());
    assert_eq!(count(&t), c0);
}
