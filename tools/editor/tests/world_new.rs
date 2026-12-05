//! `world_new` (the user's "can it actually do this", 2026-12-06): a new 2 x 3 world in a temporary editor layer, on
//! both data sets. The dry run writes nothing; the save adds World.inc's line, the .wld and 6 lands as one undo step;
//! the game's own loader lists the world as loadable with its size; `point` stands on the flat ground; refusals; undo
//! takes every file away again.
//! `cargo test --profile fasttest -p flyff-editor --test world_new -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use serde_json::{Value, json};

fn call(t: &WorldTools, name: &str, a: &Value) -> anyhow::Result<Value> {
    let c = mcp::call_tool(t, name, a)?;
    Ok(serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap())
}

#[test]
fn a_new_world_loads_and_undo_removes_it() {
    let repo = repo_root(None);
    for p in default_profiles(&repo) {
        if !p.resource.join("Masquerade.prj").is_file()
            || (p.name == "v6" && p.overrides.as_ref().is_none_or(|o| !o.is_dir()))
        {
            eprintln!("{}: skipped (no data)", p.name);
            continue;
        }
        let home = tempfile::tempdir().unwrap();
        let layer = EditorLayer::new(home.path(), "main").unwrap();
        let t = WorldTools::new(
            vec![ProfilePaths {
                name: p.name.clone(),
                resource: p.resource.clone(),
                overrides: p.overrides.clone().filter(|o| o.is_dir()),
                layer: Some(layer.clone()),
            }],
            home.path().join("maps"),
        );
        let args = json!({"profile": p.name, "folder": "WdSandbox", "width": 2, "length": 3,
            "height": 120, "template": "WdMadrigal"});
        let dry = call(&t, "world_new", &args).unwrap();
        println!("{}: {}", p.name, dry);
        assert_eq!(dry["dry_run"], true);
        assert_eq!(dry["files"].as_array().unwrap().len(), 1 + 6 + 1);
        assert!(!layer.data_dir().exists(), "a dry run wrote something");
        let id = dry["id"].as_u64().unwrap();

        let mut save = args.clone();
        save["save"] = json!(true);
        let out = call(&t, "world_new", &save).unwrap();
        assert_eq!(out["saved"]["loaded_by_the_game_loader"], true, "{out}");
        let worlds = call(&t, "worlds", &json!({"profile": p.name})).unwrap();
        let w = worlds["worlds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["folder"] == "WdSandbox")
            .cloned()
            .unwrap_or_else(|| panic!("not listed: {worlds}"));
        println!("  listed: {w}");
        let size = out["size_m"].clone();
        assert_eq!(w["size_m"], size);
        let (cx, cz) = (
            size[0].as_f64().unwrap() / 2.0 + 3.0,
            size[1].as_f64().unwrap() / 2.0 + 5.0,
        );
        let pt = call(
            &t,
            "point",
            &json!({"profile": p.name, "world": id, "x": cx, "z": cz}),
        )
        .unwrap();
        println!("  point: {pt}");
        let h = pt["terrain_height"].as_f64().unwrap();
        assert!((h - 120.0).abs() < 0.01, "ground at {h}, not 120: {pt}");

        // refusals: the folder and the id exist now; a bad name; too big
        let err = |a: Value| format!("{:#}", mcp::call_tool(&t, "world_new", &a).unwrap_err());
        assert!(err(json!({"profile": p.name, "folder": "WdSandbox"})).contains("exists"));
        assert!(err(json!({"profile": p.name, "folder": "WdOther", "id": id})).contains("taken"));
        assert!(err(json!({"profile": p.name, "folder": "Wd Bad"})).contains("letters"));
        assert!(
            err(json!({"profile": p.name, "folder": "WdBig", "width": 17})).contains("1 to 16")
        );

        call(&t, "layer", &json!({"profile": p.name, "action": "undo"})).unwrap();
        let left: Vec<_> = walk(&layer.data_dir());
        assert!(left.is_empty(), "undo left {left:?}");
        let worlds = call(&t, "worlds", &json!({"profile": p.name})).unwrap();
        assert!(
            !worlds["worlds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["folder"] == "WdSandbox"),
            "still listed after undo"
        );
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}
