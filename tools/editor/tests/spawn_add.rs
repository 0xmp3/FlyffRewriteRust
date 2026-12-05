//! Round 2 of the world editor feature plan, new and deleted respawns and NPCs: `respawn_add` / `respawn_delete`
//! (`.rgn` line insert and removal) and `npc_add` / `npc_delete` (`.dyo` record splice). Every world of both data
//! sets goes through the dry runs (each runs its full parse-back check); then the loop on a temporary editor layer
//! (save, the views list it, delete, undo). Skips a data set that is not on this machine.
//! `cargo test --profile fasttest -p flyff-editor --test spawn_add -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use serde_json::{Value, json};

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap_or_else(|e| panic!("{name} {a}: {e:#}"));
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

fn tools_on_temp_layer(p: &ProfilePaths, home: &std::path::Path) -> (WorldTools, EditorLayer) {
    let layer = EditorLayer::new(home, "main").unwrap();
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: p.name.clone(),
            resource: p.resource.clone(),
            overrides: p.overrides.clone().filter(|o| o.is_dir()),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    (t, layer)
}

/// Every world folder of both data sets: a dry-run add of a respawn and of an NPC copy, and dry-run deletes of
/// the first and last respawn and record. Each tool parses its result again and refuses a mismatch.
#[test]
fn every_world_adds_and_deletes_in_dry_runs() {
    let repo = repo_root(None);
    let mut worlds = 0usize;
    for p in default_profiles(&repo) {
        if !p.resource.join("World").is_dir() {
            eprintln!("{}: no data at {}, skipped", p.name, p.resource.display());
            continue;
        }
        let home = tempfile::tempdir().unwrap();
        let (t, layer) = tools_on_temp_layer(&p, home.path());
        let list = call(&t, "worlds", json!({"profile": p.name}));
        let mut checked = (0, 0);
        for w in list["worlds"].as_array().unwrap() {
            let folder = w["folder"].as_str().unwrap();
            let size = &w["size_m"];
            let (cx, cz) = (
                size[0].as_f64().unwrap() / 2.0,
                size[1].as_f64().unwrap() / 2.0,
            );
            let base = json!({"profile": p.name, "world": folder});
            let with = |extra: Value| {
                let mut v = base.clone();
                for (k, x) in extra.as_object().unwrap() {
                    v[k] = x.clone();
                }
                v
            };
            let n_resp = w["respawns"].as_u64().unwrap() as usize;
            let mon = 20; // MI_AIBATT1 in both data sets
            let r = call(
                &t,
                "respawn_add",
                with(json!({"what": mon, "x": cx, "z": cz, "y": 100.0})),
            );
            assert_eq!(r["dry_run"], true, "{folder}: {r}");
            assert_eq!(r["id"], n_resp, "{folder}: the new respawn is not last");
            for id in [0, n_resp.saturating_sub(1)] {
                if id < n_resp {
                    call(&t, "respawn_delete", with(json!({"id": id})));
                }
            }
            // the .dyo: a world without NPCs has nothing to copy
            // the record count, from the refusal of an id past the end ("... (it has N)")
            let total = match mcp::call_tool(&t, "npc_delete", &with(json!({"id": 1_000_000}))) {
                Ok(_) => panic!("{folder}: id 1000000 was accepted"),
                Err(e) => {
                    let m = format!("{e:#}");
                    m.split("(it has ")
                        .nth(1)
                        .and_then(|r| r.split(')').next())
                        .and_then(|n| n.parse::<usize>().ok())
                        .unwrap_or(0)
                }
            };
            if total > 0 {
                let n = call(
                    &t,
                    "npc_add",
                    with(json!({"copy": 0, "x": cx, "z": cz, "y": 100.0, "angle": 90})),
                );
                assert_eq!(n["id"], total, "{folder}: {n}");
                call(&t, "npc_delete", with(json!({"id": 0})));
                call(&t, "npc_delete", with(json!({"id": total - 1})));
                checked.1 += 1;
            }
            checked.0 += 1;
        }
        assert!(layer.edited().unwrap().is_empty(), "a dry run wrote");
        println!(
            "{}: {} worlds (.rgn), {} with NPCs (.dyo)",
            p.name, checked.0, checked.1
        );
        worlds += checked.0;
    }
    if worlds == 0 {
        eprintln!("no world data on this machine: nothing checked");
    }
}

/// The loop near Flaris town centre on the v6 data: a new Aibatt spawn and a second Juria, saved, listed by the
/// read tools, deleted, undone; refusals.
#[test]
fn add_and_delete_loop_on_a_temporary_layer() {
    let repo = repo_root(None);
    let v6 = default_profiles(&repo).remove(0);
    if !v6.resource.join("Masquerade.prj").is_file() {
        eprintln!("skipped: no v6 data at {}", v6.resource.display());
        return;
    }
    if v6.overrides.as_ref().is_none_or(|o| !o.is_dir()) {
        eprintln!("skipped: no v6 overrides (set FLYFF_V6_HOME)");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let (t, _layer) = tools_on_temp_layer(&v6, home.path());
    let (x, z) = (6900.0, 3400.0);
    let near = |t: &WorldTools| -> Value {
        call(
            t,
            "area",
            json!({"x0": x - 30.0, "z0": z - 30.0, "x1": x + 30.0, "z1": z + 30.0, "types": ["respawns", "npcs"]}),
        )
    };
    let before = near(&t);
    let n_resp = |v: &Value| v["respawns"].as_array().map_or(0, Vec::len);
    let n_npc = |v: &Value| v["npcs_and_ctrls"].as_array().map_or(0, Vec::len);

    // a monster spawn by name
    let add = call(
        &t,
        "respawn_add",
        json!({"what": "Aibatt", "x": x, "z": z, "count": 7, "time": 45, "half": 10, "save": true}),
    );
    assert!(add.get("saved").is_some(), "{add}");
    assert_eq!(
        add["added"]["rect"],
        json!([6890, 3390, 6910, 3410]),
        "{add}"
    );
    let id = add["id"].as_u64().unwrap();
    let now = near(&t);
    assert_eq!(n_resp(&now), n_resp(&before) + 1);
    let listed = now["respawns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(listed["what"], "Aibatt");
    assert_eq!(listed["max_count"], 7);
    // it is editable at once
    let moved = call(
        &t,
        "respawn_edit",
        json!({"id": id, "count": 9, "save": true}),
    );
    assert_eq!(moved["after"]["max_count"], 9, "{moved}");
    call(&t, "respawn_delete", json!({"id": id, "save": true}));
    assert_eq!(n_resp(&near(&t)), n_resp(&before));
    call(&t, "layer", json!({"action": "undo"}));
    assert_eq!(n_resp(&near(&t)), n_resp(&before) + 1, "undo of the delete");

    // a second Juria (a copy of her placement), then delete it
    let npc = call(
        &t,
        "npc_add",
        json!({"key": "MaFl_Juria", "x": x, "z": z, "angle": 180, "save": true}),
    );
    assert!(npc.get("saved").is_some(), "{npc}");
    let nid = npc["id"].as_u64().unwrap();
    let after = near(&t);
    assert_eq!(n_npc(&after), n_npc(&before) + 1, "{after}");
    let juria = after["npcs_and_ctrls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == nid)
        .unwrap()
        .clone();
    println!("new NPC: {juria}");
    assert_eq!(juria["angle"], 180.0);
    call(&t, "npc_delete", json!({"id": nid, "save": true}));
    assert_eq!(n_npc(&near(&t)), n_npc(&before));

    // refusals
    let err = |name: &str, a: Value| format!("{:#}", mcp::call_tool(&t, name, &a).unwrap_err());
    assert!(
        err(
            "respawn_add",
            json!({"what": "NoSuchMonster", "x": x, "z": z})
        )
        .contains("no monster")
    );
    assert!(err("respawn_add", json!({"what": 20, "x": -1, "z": z})).contains("outside"));
    assert!(
        err(
            "respawn_add",
            json!({"what": 20, "x": x, "z": z, "time": 0})
        )
        .contains("time 0")
    );
    assert!(err("npc_add", json!({"key": "NoSuch_Key", "x": x, "z": z})).contains("no character"));
    assert!(err("npc_add", json!({"x": x, "z": z})).contains("give `copy`"));
    assert!(err("npc_delete", json!({"id": 999999})).contains("no record"));
}

/// Round 3, the Mover tab's words: `npc_edit` changes Juria's belligerence, AI words, motion and mover in one
/// save; the read tools show them; a key not in character.inc warns; a ctrl refuses mover fields.
#[test]
fn mover_fields_edit_and_read_back() {
    let repo = repo_root(None);
    let v6 = default_profiles(&repo).remove(0);
    if !v6.resource.join("Masquerade.prj").is_file()
        || v6.overrides.as_ref().is_none_or(|o| !o.is_dir())
    {
        eprintln!("skipped: no v6 data or overrides");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let (t, _layer) = tools_on_temp_layer(&v6, home.path());
    let f = call(&t, "find", json!({"text": "Juria"}));
    let j = f["npcs_and_ctrls"][0].clone();
    let id = j["id"].as_u64().unwrap();
    let out = call(
        &t,
        "npc_edit",
        json!({"id": id, "belligerence": 3, "ai": 2, "ai_state": 2, "motion": 4, "save": true}),
    );
    assert_eq!(out["after"]["belligerence"], 3, "{out}");
    assert_eq!(out["after"]["key"], "MaFl_Juria");
    let area = call(
        &t,
        "area",
        json!({"x0": 6950, "z0": 3200, "x1": 6970, "z1": 3225, "types": ["npcs"]}),
    );
    let m = area["npcs_and_ctrls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .unwrap()["mover"]
        .clone();
    assert_eq!(
        m,
        json!({"key": "MaFl_Juria", "index": j["index"], "motion": 4, "ai": 2, "ai_state": 2, "belligerence": 3})
    );
    let unknown = call(&t, "npc_edit", json!({"id": id, "key": "No_Such_Key"}));
    assert!(
        unknown["warnings"][0]
            .as_str()
            .unwrap()
            .contains("not in character.inc"),
        "{unknown}"
    );
    // a ctrl (a record without a mover tail) refuses mover fields
    let all = call(
        &t,
        "area",
        json!({"x0": 6000, "z0": 2500, "x1": 8000, "z1": 4500, "types": ["npcs"], "limit": 500}),
    );
    if let Some(c) = all["npcs_and_ctrls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["type"] == "ctrl")
    {
        let e =
            mcp::call_tool(&t, "npc_edit", &json!({"id": c["id"], "belligerence": 1})).unwrap_err();
        assert!(format!("{e:#}").contains("not a mover"), "{e:#}");
    }
}

/// Ctrls and items as new placements: the `ctrl` and `item` catalogs; on each data set a new ctrl (`npc_add ctrl`)
/// saved in the element variant of the file's ctrls (v6: 16 jobs; V15: full), empty, then filled with
/// `ctrl_edit`; an item spawn (`respawn_add kind item`) by name; undo of every step gives the base bytes back.
#[test]
fn new_ctrls_and_item_spawns() {
    use flyff_formats::objects::{CTRL_VERSION_FULL, CTRL_VERSION_JOBS16, ObjExt};
    let repo = repo_root(None);
    for p in default_profiles(&repo) {
        if !p.resource.join("World").is_dir() {
            eprintln!("{}: no data, skipped", p.name);
            continue;
        }
        let home = tempfile::tempdir().unwrap();
        let (t, layer) = tools_on_temp_layer(&p, home.path());
        let base = json!({"profile": p.name, "world": "WdMadrigal"});
        let with = |extra: Value| {
            let mut v = base.clone();
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            v
        };
        let ctrls = call(&t, "models", with(json!({"kind": "ctrl", "limit": 1000})));
        let items = call(
            &t,
            "models",
            with(json!({"kind": "item", "query": "Remantis"})),
        );
        println!(
            "{}: {} ctrls with a model, {} items match Remantis",
            p.name, ctrls["total"], items["total"]
        );
        let list = ctrls["models"].as_array().unwrap();
        let chest = list
            .iter()
            .find(|c| c["folder"][0] == "chests")
            .unwrap_or(&list[0])
            .clone();
        assert!(items["total"].as_u64().unwrap() > 0, "{items}");
        let dyo_path = "World/WdMadrigal/WdMadrigal.dyo";
        let rgn_path = "World/WdMadrigal/WdMadrigal.rgn";
        let vfs_read = |path: &str| -> Vec<u8> {
            for dir in [p.overrides.clone(), Some(p.resource.clone())]
                .into_iter()
                .flatten()
            {
                if let Ok(b) = std::fs::read(dir.join(path)) {
                    return b;
                }
            }
            panic!("{path} not found");
        };
        let dyo0 = vfs_read(dyo_path);
        let rgn0 = vfs_read(rgn_path);
        let base_ctrl_version = flyff_formats::dyo::parse(&dyo0)
            .unwrap()
            .value
            .records
            .iter()
            .find_map(|r| r.ctrl().map(|(v, _)| v));

        let (x, z) = (6900.0, 3400.0);
        let add = call(
            &t,
            "npc_add",
            with(json!({"ctrl": chest["index"], "x": x, "z": z, "angle": 90, "save": true})),
        );
        assert!(add.get("saved").is_some(), "{add}");
        let id = add["id"].as_u64().unwrap();
        println!("  new ctrl: {add}");
        // the record's variant and an empty element
        let layer_dyo = std::fs::read(layer.data_dir().join(dyo_path)).unwrap();
        let rec = flyff_formats::dyo::parse(&layer_dyo).unwrap().value.records[id as usize].clone();
        let ObjExt::Ctrl { version, elem } = &rec.ext else {
            panic!("not a ctrl: {rec:?}")
        };
        let want = match base_ctrl_version {
            Some(CTRL_VERSION_JOBS16) => CTRL_VERSION_JOBS16,
            _ => CTRL_VERSION_FULL,
        };
        assert_eq!(*version, want, "{}: the file's variant", p.name);
        assert_eq!(**elem, flyff_formats::objects::CtrlElemDef::default());
        assert_eq!(rec.base.index, chest["index"].as_u64().unwrap() as u32);
        // fill it: three hits, drops 1 to 2 of an item
        let item = items["models"][0]["index"].clone();
        let ed = call(
            &t,
            "ctrl_edit",
            with(
                json!({"id": id, "set": {"set_endu": 3, "min_item_num": 1, "max_item_num": 2,
                "inside_item_kind": [item, 0, 0, 0], "inside_item_per": [3_000_000_000u32, 0, 0, 0]}, "save": true}),
            ),
        );
        assert!(ed.get("saved").is_some(), "{ed}");
        let shown = call(&t, "ctrl_edit", with(json!({"id": id})));
        assert_eq!(shown["ctrl"]["set_endu"], 3, "{shown}");

        // an item lying on the ground, by name
        let it = call(
            &t,
            "respawn_add",
            with(
                json!({"kind": "item", "what": items["models"][0]["name"], "x": x, "z": z, "count": 2, "time": 60, "half": 5, "save": true}),
            ),
        );
        assert!(it.get("saved").is_some(), "{it}");
        println!("  item spawn: {}", it["line"]);

        // refusals
        let err = |a: Value| format!("{:#}", mcp::call_tool(&t, "npc_add", &a).unwrap_err());
        assert!(err(with(json!({"ctrl": "NoSuchCtrl", "x": x, "z": z}))).contains("no ctrl"));

        // three undo steps give the original files back
        for _ in 0..3 {
            call(&t, "layer", json!({"profile": p.name, "action": "undo"}));
        }
        let now = |path: &str| {
            std::fs::read(layer.data_dir().join(path)).unwrap_or_else(|_| vfs_read(path))
        };
        assert_eq!(now(dyo_path), dyo0, "{}: .dyo after undo", p.name);
        assert_eq!(now(rgn_path), rgn0, "{}: .rgn after undo", p.name);
    }
}
