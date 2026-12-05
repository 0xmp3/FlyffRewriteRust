//! Round 2 of the world editor feature plan, placing and deleting: the `.lnd` table splice over both data sets
//! (append to and remove from each table of every land), and the `object_add` / `object_delete` loop on a
//! temporary editor layer (dry run, save, the views see it, undo). Skips a data set that is not on this machine;
//! never touches a real profile home.
//! `cargo test --profile fasttest -p flyff-editor --test object_place -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::lnd::{LandOptions, LandView, LayerMode};
use flyff_formats::objects::{ObjBase, ObjExt, ObjRecord};
use flyff_formats::writer::{LndTable, lnd_append_record, lnd_remove_record};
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

fn new_rec(ty: u32) -> ObjRecord {
    ObjRecord {
        obj_type: ty,
        base: ObjBase {
            angle: 45.0,
            axis: [0.0; 3],
            pos_stored: [10.0, 50.0, 20.0],
            scale: [1.0; 3],
            type_dup: ty,
            index: 7,
            motion: u32::MAX,
            ai_interface: 0,
            ai2: 0,
        },
        ext: ObjExt::None,
    }
}

/// Every `.lnd` of both data sets: appending a record to each table and removing each table's first and last
/// record parse back to exactly that, with the heights, water, layers and the other table unchanged; append then
/// remove gives the original bytes.
#[test]
fn every_land_splices_back() {
    let repo = repo_root(None);
    let opts = LandOptions {
        layers: LayerMode::Load,
    };
    let mut lands = 0usize;
    for p in default_profiles(&repo) {
        let mut files = Vec::new();
        lnd_files(&p.resource.join("World"), &mut files);
        if files.is_empty() {
            eprintln!("{}: no data at {}, skipped", p.name, p.resource.display());
            continue;
        }
        for f in &files {
            let name = f.display().to_string();
            let bytes = std::fs::read(f).unwrap();
            let file = LandView::parse(&bytes)
                .unwrap()
                .to_owned_with(&opts)
                .unwrap();
            for (table, ty) in [(LndTable::Objects, 0u32), (LndTable::Sfx, 3u32)] {
                let rec = new_rec(ty);
                let (added, ord) = lnd_append_record(&bytes, table, &rec).unwrap();
                let after = LandView::parse(&added)
                    .unwrap()
                    .to_owned_with(&opts)
                    .unwrap();
                let (mut want_o, mut want_s) = (file.objects.clone(), file.sfx.clone());
                match table {
                    LndTable::Objects => want_o.push(rec.clone()),
                    LndTable::Sfx => want_s.get_or_insert_with(Vec::new).push(rec.clone()),
                }
                assert_eq!(after.objects, want_o, "{name}: objects after append");
                assert_eq!(after.sfx, want_s, "{name}: sfx after append");
                assert!(
                    after.heights == file.heights && after.layers == file.layers,
                    "{name}"
                );
                assert!(after.water == file.water, "{name}: water");
                let back = lnd_remove_record(&added, table, ord).unwrap();
                if table == LndTable::Objects || file.sfx.is_some() {
                    assert!(back == bytes, "{name}: append + remove is not the original");
                }
                let n = match table {
                    LndTable::Objects => file.objects.len(),
                    LndTable::Sfx => file.sfx.as_ref().map_or(0, Vec::len),
                };
                for i in [0, n.saturating_sub(1)].into_iter().filter(|&i| i < n) {
                    let cut = lnd_remove_record(&bytes, table, i).unwrap();
                    let a = LandView::parse(&cut).unwrap().to_owned_with(&opts).unwrap();
                    let (mut wo, mut ws) = (file.objects.clone(), file.sfx.clone());
                    match table {
                        LndTable::Objects => {
                            wo.remove(i);
                        }
                        LndTable::Sfx => {
                            ws.as_mut().unwrap().remove(i);
                        }
                    }
                    assert_eq!(a.objects, wo, "{name}: objects after removing {i}");
                    assert_eq!(a.sfx, ws, "{name}: sfx after removing {i}");
                    assert!(
                        a.heights == file.heights && a.layers == file.layers,
                        "{name}"
                    );
                }
            }
            lands += 1;
        }
        println!("{}: {} lands spliced", p.name, files.len());
    }
    if lands == 0 {
        eprintln!("no .lnd data on this machine: nothing checked");
    }
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

fn call_err(t: &WorldTools, name: &str, a: Value) -> String {
    format!("{:#}", mcp::call_tool(t, name, &a).unwrap_err())
}

/// The loop near Flaris town centre (land 13-6): the catalog finds a tree, a dry run writes nothing, a save puts
/// it into the layer and `area` lists it on the ground at the asked place, `object_delete` takes it out again,
/// undo brings it back; sfx get a table of their own; refusals (outside the world, an unknown model, a bad
/// ordinal).
#[test]
fn object_add_and_delete_loop_on_a_temporary_layer() {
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

    // the catalog
    let all = call(&t, "models", json!({"limit": 5}));
    assert!(all["total"].as_u64().unwrap() > 500, "{all}");
    let trees = call(&t, "models", json!({"query": "Tree", "limit": 3}));
    let tree = trees["models"][0].clone();
    let tree_name = tree["name"].as_str().unwrap().to_owned();
    println!("catalog: {} object models; placing {tree}", all["total"]);
    let sfx = call(&t, "models", json!({"kind": "sfx", "limit": 3}));
    println!("sfx models: {}", sfx["total"]);

    let (x, z) = (6900.0f32, 3400.0f32);
    let around = |t: &WorldTools| -> Vec<Value> {
        let a = call(
            t,
            "area",
            json!({"x0": x - 2.0, "z0": z - 2.0, "x1": x + 2.0, "z1": z + 2.0, "types": ["objects"], "detail": "full"}),
        );
        a["objects"]["nearest_centre_first"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let before = around(&t);

    let dry = call(
        &t,
        "object_add",
        json!({"model": tree_name, "x": x, "z": z, "angle": 30}),
    );
    assert_eq!(dry["dry_run"], true, "{dry}");
    assert_eq!(dry["land"], json!([13, 6]), "{dry}");
    assert!(layer.edited().unwrap().is_empty(), "a dry run wrote");
    let ground = call(&t, "point", json!({"x": x, "z": z}))["terrain_height"]
        .as_f64()
        .unwrap();
    let y = dry["added"]["pos"][1].as_f64().unwrap();
    assert!(
        (y - ground).abs() < 0.02,
        "y {y} is not the ground {ground}"
    );

    let saved = call(
        &t,
        "object_add",
        json!({"model": tree["index"], "x": x, "z": z, "angle": 30, "save": true}),
    );
    assert!(saved.get("saved").is_some(), "{saved}");
    let ordinal = saved["ordinal"].as_u64().unwrap();
    let now = around(&t);
    assert_eq!(now.len(), before.len() + 1, "{now:?}");
    let placed = now
        .iter()
        .find(|o| o["ordinal"] == ordinal && o["land"] == json!([13, 6]))
        .unwrap();
    assert_eq!(placed["model"], tree_name);
    assert_eq!(placed["angle"], 30.0);

    // delete it again, then undo the delete
    let del = call(
        &t,
        "object_delete",
        json!({"land": [13, 6], "ordinal": ordinal, "save": true}),
    );
    assert_eq!(del["deleted"]["model"], tree_name, "{del}");
    assert_eq!(around(&t).len(), before.len());
    call(&t, "layer", json!({"action": "undo"}));
    assert_eq!(
        around(&t).len(),
        before.len() + 1,
        "undo did not bring it back"
    );
    call(&t, "layer", json!({"action": "undo"}));
    assert_eq!(
        around(&t).len(),
        before.len(),
        "undo did not take the add back"
    );

    // an sfx goes into the sfx table and is listed with table: sfx
    if let Some(s) = sfx["models"].get(0) {
        let added = call(
            &t,
            "object_add",
            json!({"kind": "sfx", "model": s["index"], "x": x, "z": z, "save": true}),
        );
        assert_eq!(added["kind"], "sfx", "{added}");
        let listed = around(&t);
        assert!(listed.iter().any(|o| o["table"] == "sfx"), "{listed:?}");
        let moved = call(
            &t,
            "object_edit",
            json!({"kind": "sfx", "land": [13, 6], "ordinal": added["ordinal"], "angle": 90, "save": true}),
        );
        assert_eq!(moved["after"]["angle"], 90.0, "{moved}");
    }

    // moving an object across a land edge (13-6 ends at x 7168): one undo step for both land files
    let edge = call(
        &t,
        "object_add",
        json!({"model": tree["index"], "x": 7160, "z": z, "save": true}),
    );
    assert_eq!(edge["land"], json!([13, 6]), "{edge}");
    let across = call(
        &t,
        "object_edit",
        json!({"land": [13, 6], "ordinal": edge["ordinal"], "pos": [7180, edge["added"]["pos"][1], z], "angle": 45, "save": true}),
    );
    assert_eq!(across["moved_land"]["to"], json!([14, 6]), "{across}");
    let on_new = call(
        &t,
        "area",
        json!({"x0": 7178, "z0": z - 2.0, "x1": 7182, "z1": z + 2.0, "types": ["objects"], "detail": "full"}),
    );
    let moved = on_new["objects"]["nearest_centre_first"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["land"] == json!([14, 6]) && o["ordinal"] == across["ordinal"])
        .unwrap_or_else(|| panic!("not on land 14-6: {on_new}"))
        .clone();
    assert_eq!(moved["model"], tree_name);
    assert_eq!(moved["angle"], 45.0);
    let n_files = layer.edited().unwrap().len();
    call(&t, "layer", json!({"action": "undo"}));
    let back = call(
        &t,
        "area",
        json!({"x0": 7158, "z0": z - 2.0, "x1": 7162, "z1": z + 2.0, "types": ["objects"], "detail": "full"}),
    );
    assert!(
        back["objects"]["nearest_centre_first"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["land"] == json!([13, 6]) && o["ordinal"] == edge["ordinal"]),
        "one undo did not bring it back to 13-6: {back}"
    );
    assert!(n_files >= 2, "the move wrote {n_files} files");

    // refusals
    assert!(
        call_err(
            &t,
            "object_add",
            json!({"model": tree_name, "x": -5, "z": z})
        )
        .contains("outside")
    );
    assert!(
        call_err(
            &t,
            "object_add",
            json!({"model": "NoSuchModel", "x": x, "z": z})
        )
        .contains("no object model")
    );
    assert!(
        call_err(
            &t,
            "object_delete",
            json!({"land": [13, 6], "ordinal": 99999})
        )
        .contains("no object")
    );
}
