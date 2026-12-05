//! `objects_batch` (multi-select, copy / paste, duplicate) on Flaris (Madrigal land 13-6) on a temporary editor
//! layer: edits, deletes, adds and a move to the next land in one batch, every object named by its land and ordinal
//! before the batch; the dry run writes nothing; the save is ONE undo step; the lands hold exactly the expected
//! tables; refusals; undo restores every file byte for byte.
//! `cargo test --profile fasttest -p flyff-editor --test objects_batch -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use serde_json::{Value, json};

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

/// The static objects of land 13-6 around Flaris' centre, as `area detail=full` lists them.
fn objects(t: &WorldTools) -> Vec<Value> {
    let a = call(
        t,
        "area",
        json!({"x0": 6700, "z0": 3100, "x1": 7150, "z1": 3550, "types": ["objects"], "detail": "full"}),
    );
    a["objects"]["nearest_centre_first"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["land"] == json!([13, 6]) && o["type"] == "obj")
        .cloned()
        .collect()
}

/// How many static objects and sfx the box holds (`area`'s total; its list stops at 50).
fn total(t: &WorldTools) -> u64 {
    call(
        t,
        "area",
        json!({"x0": 6700, "z0": 3100, "x1": 7150, "z1": 3550, "types": ["objects"], "detail": "full"}),
    )["objects"]["total"]
        .as_u64()
        .unwrap()
}

fn pos(o: &Value) -> [f64; 3] {
    serde_json::from_value(o["pos"].clone()).unwrap()
}

#[test]
fn batch_on_flaris() {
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
    let lands = ["13-06", "12-06"];
    let path = |l: &str| format!("World/WdMadrigal/WdMadrigal{l}.lnd");
    let base: Vec<Vec<u8>> = lands
        .iter()
        .map(|l| std::fs::read(v6.resource.join(path(l))).unwrap())
        .collect();
    let objs = objects(&t);
    let total_before = total(&t);
    assert!(
        objs.len() >= 6,
        "too few objects near Flaris: {}",
        objs.len()
    );
    let ord = |o: &Value| o["ordinal"].as_u64().unwrap();
    let (e1, e2, d1, d2, mv) = (&objs[0], &objs[1], &objs[2], &objs[3], &objs[4]);
    let p1 = pos(e1);
    let p2 = pos(e2);
    let ops = json!([
        {"op": "edit", "land": [13, 6], "ordinal": ord(e1), "pos": [p1[0] + 3.0, p1[1], p1[2]], "angle": 45},
        {"op": "edit", "land": [13, 6], "ordinal": ord(e2), "scale": [2, 2, 2]},
        {"op": "delete", "land": [13, 6], "ordinal": ord(d1)},
        {"op": "delete", "land": [13, 6], "ordinal": ord(d2)},
        // across the land edge (x 6656): out of 13-6 into 12-6
        {"op": "edit", "land": [13, 6], "ordinal": ord(mv), "pos": [6640.0, 100.0, 3300.0]},
        // a copy of e1 (paste) and one of e2 (duplicate) next to it
        {"op": "add", "model": e1["index"], "x": p1[0] + 10.0, "z": p1[2], "angle": 90},
        {"op": "add", "model": e2["index"], "x": p2[0] + 6.0, "z": p2[2] + 6.0},
    ]);
    let dry = call(&t, "objects_batch", json!({"ops": ops.clone()}));
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    assert!(!layer.data_dir().exists(), "a dry run wrote something");
    assert_eq!(
        (
            dry["edited"].as_u64(),
            dry["deleted"].as_u64(),
            dry["added"].as_u64()
        ),
        (Some(3), Some(2), Some(2))
    );
    assert_eq!(dry["moved_land"], 1);

    let steps_before = call(&t, "layer", json!({"action": "list"}))["undo"]
        .as_array()
        .unwrap()
        .len();
    let saved = call(&t, "objects_batch", json!({"ops": ops, "save": true}));
    assert!(saved["saved"].is_object(), "{saved}");
    let steps = call(&t, "layer", json!({"action": "list"}))["undo"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(steps, steps_before + 1, "the batch is one undo step");
    assert_eq!(saved["files"].as_array().unwrap().len(), 2);

    // the result as the read tools see it
    let after = objects(&t);
    let at = |p: [f64; 3]| {
        after.iter().any(|o| {
            let q = pos(o);
            (q[0] - p[0]).abs() < 0.05 && (q[2] - p[2]).abs() < 0.05
        })
    };
    assert!(at([p1[0] + 3.0, p1[1], p1[2]]), "e1 not moved");
    assert!(at([p1[0] + 10.0, 0.0, p1[2]]), "the copy of e1 is missing");
    assert!(
        at([p2[0] + 6.0, 0.0, p2[2] + 6.0]),
        "the copy of e2 is missing"
    );
    assert!(!at(pos(d1)) || pos(d1) == pos(e1), "d1 still there");
    // the box's total (the list stops at 50): -2 deleted, -1 moved out, +2 added (all inside the box)
    let new_total = total(&t);
    assert_eq!(new_total + 1, total_before, "{total_before} -> {new_total}");
    let moved_in = call(
        &t,
        "area",
        json!({"x0": 6630, "z0": 3290, "x1": 6650, "z1": 3310, "types": ["objects"], "detail": "full"}),
    );
    assert!(
        moved_in["objects"]["nearest_centre_first"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["land"] == json!([12, 6]) && o["index"] == mv["index"]),
        "the moved object is not on land 12-6: {moved_in}"
    );

    // refusals: the same object twice, an unknown op, a position outside the world, a missing ordinal
    for bad in [
        json!([{"op": "delete", "land": [13, 6], "ordinal": 0}, {"op": "delete", "land": [13, 6], "ordinal": 0}]),
        json!([{"op": "spin", "land": [13, 6], "ordinal": 0}]),
        json!([{"op": "add", "model": e1["index"], "x": -5, "z": 10}]),
        json!([{"op": "edit", "land": [13, 6], "ordinal": 999_999, "angle": 3}]),
    ] {
        assert!(
            mcp::call_tool(&t, "objects_batch", &json!({"ops": bad})).is_err(),
            "{bad} was accepted"
        );
    }

    call(&t, "layer", json!({"action": "undo"}));
    for (l, b) in lands.iter().zip(&base) {
        let p = layer.data_dir().join(path(l));
        let now = std::fs::read(&p).unwrap_or_else(|_| b.clone());
        assert!(&now == b, "{l}: undo did not restore it");
    }
}
