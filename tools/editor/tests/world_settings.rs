//! The world's own settings (`world_settings`, the `.wld`) and its continents (`continent_edit`, the `.wld.cnt`) on
//! the v6 Madrigal data, on a temporary editor layer: the dry run writes nothing, the save changes only the edited
//! lines (and adds the missing ones), the game's loader reads the new values, refusals, undo restores the bytes.
//! `cargo test --profile fasttest -p flyff-editor --test world_settings -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use serde_json::{Value, json};
use std::path::PathBuf;

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

fn v6_on_temp_layer() -> Option<(WorldTools, EditorLayer, PathBuf, PathBuf, tempfile::TempDir)> {
    let repo = repo_root(None);
    let v6 = default_profiles(&repo).remove(0);
    if !v6.resource.join("Masquerade.prj").is_file() {
        eprintln!("skipped: no v6 data at {}", v6.resource.display());
        return None;
    }
    let Some(overrides) = v6.overrides.clone().filter(|o| o.is_dir()) else {
        eprintln!("skipped: no v6 overrides (set FLYFF_V6_HOME)");
        return None;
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
    Some((t, layer, v6.resource, overrides, home))
}

/// The lines of `a` missing from `b` and the other way round.
fn line_diff(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
    let la: Vec<&str> = a.lines().collect();
    let lb: Vec<&str> = b.lines().collect();
    (
        la.iter()
            .filter(|l| !lb.contains(l))
            .map(|s| (*s).to_owned())
            .collect(),
        lb.iter()
            .filter(|l| !la.contains(l))
            .map(|s| (*s).to_owned())
            .collect(),
    )
}

#[test]
fn world_settings_loop() {
    let Some((t, layer, resource, _, _home)) = v6_on_temp_layer() else {
        return;
    };
    let path = "World/WdMadrigal/WdMadrigal.wld";
    let base = std::fs::read_to_string(resource.join(path)).unwrap();
    let view = call(&t, "world_settings", json!({}));
    assert_eq!(view["settings"]["fog"], json!([70.0, 400.0, 0.0]));
    assert!(view["settings"]["fly"].as_bool().unwrap());

    let set = json!({"fogSetting": [40, 250, 0], "ambient": "#a0a0b0", "fly": false, "sky": ["skybox01.dds", "default", "default"]});
    let dry = call(&t, "world_settings", json!({"set": set.clone()}));
    assert_eq!(dry["dry_run"], true, "{dry}");
    assert!(!layer.data_dir().exists(), "a dry run wrote something");
    let paths: Vec<String> = dry["game"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["path"].as_str().unwrap().to_owned())
        .collect();
    for want in [
        "settings.ambient",
        "settings.fog[0]",
        "settings.fly",
        "settings.sky[0]",
    ] {
        assert!(
            paths.iter().any(|p| p.ends_with(want)),
            "{want} not in {paths:?}"
        );
    }

    let saved = call(&t, "world_settings", json!({"set": set, "save": true}));
    assert!(saved["saved"].is_object(), "{saved}");
    let now = std::fs::read_to_string(layer.data_dir().join(path)).unwrap();
    let (gone, added) = line_diff(&base, &now);
    println!("- {gone:?}\n+ {added:?}");
    assert_eq!(
        gone.len(),
        3,
        "only ambient, fly and fogSetting lines change"
    );
    assert_eq!(added.len(), 4, "and a sky line is added");
    assert!(added.contains(&"sky skybox01.dds default default".to_owned()));
    let after = call(&t, "world_settings", json!({}));
    assert_eq!(after["settings"]["fog"], json!([40.0, 250.0, 0.0]));
    assert_eq!(after["settings"]["fly"], false);
    assert_eq!(after["settings"]["ambient"], 0xffa0_a0b0u32);

    // refused before anything is written
    for bad in [
        json!({"size": [10, 10]}),
        json!({"MPU": 8}),
        json!({"fogSetting": [300, 100, 0]}),
        json!({"ambient": "red"}),
        json!({"nosuchkey": 1}),
    ] {
        assert!(
            mcp::call_tool(&t, "world_settings", &json!({"set": bad})).is_err(),
            "{bad} was accepted"
        );
    }
    call(&t, "layer", json!({"action": "undo"}));
    let p = layer.data_dir().join(path);
    assert!(
        !p.exists() || std::fs::read_to_string(&p).unwrap() == base,
        "undo did not restore the .wld"
    );
}

#[test]
fn continent_edit_loop() {
    let Some((t, layer, _, overrides, _home)) = v6_on_temp_layer() else {
        return;
    };
    let path = "World/WdMadrigal/WdMadrigal.wld.cnt";
    let Ok(base) = std::fs::read_to_string(overrides.join(path)) else {
        eprintln!("skipped: no {path} in the v6 overrides");
        return;
    };
    let outline = json!([
        [6159, 3407],
        [6736, 4649],
        [8258, 5022],
        [8017, 3496],
        [6783, 2631]
    ]);
    let saved = call(
        &t,
        "continent_edit",
        json!({"id": 1, "set": {"use_envir": true, "fog": [30, 200], "weather": 1}, "vertices": outline, "save": true}),
    );
    assert!(saved["saved"].is_object(), "{saved}");
    let now = std::fs::read_to_string(layer.data_dir().join(path)).unwrap();
    let (gone, added) = line_diff(&base, &now);
    println!("- {gone:?}\n+ {added:?}");
    // the other continents' blocks are untouched: every line gone is Flaris' own
    let flaris_end = base.find("Continent END").unwrap();
    for g in &gone {
        assert!(
            base[..flaris_end].contains(g.as_str()),
            "a line outside Flaris changed: {g}"
        );
    }
    assert!(added.contains(&"C_fogstartend 30.000000 200.000000".to_owned()));
    assert_eq!(
        now.matches("Continent BEGIN").count(),
        base.matches("Continent BEGIN").count()
    );
    let flaris_now = &now[..now.find("Continent END").unwrap()];
    assert_eq!(flaris_now.matches("VERTEX").count(), 5);

    // refused: a vertex outside the world, too few vertices, the id, an unknown continent
    for bad in [
        json!({"id": 1, "vertices": [[1, 1], [2, 2], [999_999, 3]]}),
        json!({"id": 1, "vertices": [[1, 1], [2, 2]]}),
        json!({"id": 1, "set": {"id": 9}}),
        json!({"id": 99, "set": {"town": true}}),
        json!({"id": 1, "set": {"name": "two words"}}),
    ] {
        assert!(
            mcp::call_tool(&t, "continent_edit", &bad).is_err(),
            "{bad} was accepted"
        );
    }
    call(&t, "layer", json!({"action": "undo"}));
    let p = layer.data_dir().join(path);
    assert!(
        !p.exists() || std::fs::read_to_string(&p).unwrap() == base,
        "undo did not restore the .wld.cnt"
    );
}

/// `continent_add` and `continent_delete` (ATools' continent dialog, new / delete): a new continent on Madrigal (the
/// lowest free id, the game reads it, `point` inside it names it), deleted again to the exact file before; a first
/// continent in a world without a `.wld.cnt` (DuDaDk: the file is made); refusals; undo.
#[test]
fn continent_add_and_delete_loop() {
    let Some((t, layer, _, overrides, _home)) = v6_on_temp_layer() else {
        return;
    };
    let path = "World/WdMadrigal/WdMadrigal.wld.cnt";
    let Ok(base) = std::fs::read_to_string(overrides.join(path)) else {
        eprintln!("skipped: no {path} in the v6 overrides");
        return;
    };
    let square = json!([[5000, 5000], [5400, 5000], [5400, 5400], [5000, 5400]]);
    let args = json!({"set": {"name": "Testland", "town": true}, "vertices": square});
    let dry = call(&t, "continent_add", args.clone());
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    let id = dry["continent"].as_u64().unwrap();
    assert_eq!(
        id, 4,
        "the lowest free id (Madrigal has 1, 2, 3, 241, 242, 243)"
    );
    assert!(
        !layer.data_dir().join(path).exists(),
        "a dry run wrote something"
    );

    let mut save = args;
    save["save"] = json!(true);
    let saved = call(&t, "continent_add", save);
    assert!(saved["saved"].is_object(), "{saved}");
    let ws = call(&t, "world_settings", json!({}));
    let c = ws["continents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("no continent {id}: {ws}"))
        .clone();
    assert_eq!(c["name"], "Testland");
    assert_eq!(c["town"], true);
    assert_eq!(c["vertices"].as_array().unwrap().len(), 4);
    let p = call(&t, "point", json!({"x": 5200, "z": 5200}));
    println!("point: {}", p["continent"]);
    assert!(
        p.to_string().contains("Testland"),
        "point does not see it: {p}"
    );

    // refused: a taken id, ids outside a byte, too few vertices, an unknown id to delete
    for (tool, bad) in [
        ("continent_add", json!({"id": 1, "vertices": square})),
        ("continent_add", json!({"id": 0, "vertices": square})),
        ("continent_add", json!({"id": 256, "vertices": square})),
        ("continent_add", json!({"vertices": [[1, 1], [2, 2]]})),
        (
            "continent_add",
            json!({"set": {"name": "two words"}, "vertices": square}),
        ),
        ("continent_delete", json!({"id": 99})),
    ] {
        assert!(
            mcp::call_tool(&t, tool, &bad).is_err(),
            "{tool} {bad} was accepted"
        );
    }

    let del = call(&t, "continent_delete", json!({"id": id, "save": true}));
    assert_eq!(del["name"], "Testland");
    let now = std::fs::read_to_string(layer.data_dir().join(path)).unwrap();
    assert_eq!(
        now, base,
        "delete did not give back the file before the add"
    );

    // a world without continents: the file is made, and undo takes it away again
    let dk = "World/DuDaDk/DuDaDk.wld.cnt";
    assert!(!overrides.join(dk).exists() && !layer.data_dir().join(dk).exists());
    let first = call(
        &t,
        "continent_add",
        json!({"world": "201", "set": {"name": "Mine"}, "vertices": [[700, 800], [1000, 800], [1000, 1100]], "save": true}),
    );
    assert_eq!(first["new_file"], true, "{first}");
    assert_eq!(first["continent"], 1);
    let made = std::fs::read_to_string(layer.data_dir().join(dk)).unwrap();
    println!("{made}");
    assert!(made.starts_with("WORLD DuDaDk.wld\r\n"));
    let ws = call(&t, "world_settings", json!({"world": "201"}));
    assert_eq!(ws["continents"].as_array().unwrap().len(), 1);
    call(&t, "layer", json!({"action": "undo"}));
    assert!(
        !layer.data_dir().join(dk).exists(),
        "undo left the new file"
    );
    // and the delete and the add before it
    call(&t, "layer", json!({"action": "undo"}));
    call(&t, "layer", json!({"action": "undo"}));
    let p = layer.data_dir().join(path);
    assert!(
        !p.exists() || std::fs::read_to_string(&p).unwrap() == base,
        "undo did not restore the .wld.cnt"
    );
}
