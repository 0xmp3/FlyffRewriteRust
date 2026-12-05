//! The Control tab (`ctrl_edit`): every ctrl placed in a `.dyo` of both data sets takes an edit in its own on-disk
//! layout (a dry run each; the tool writes the record again and parses the file back, only that record may
//! change); what a layout cannot store is refused; a save on a temporary layer reads back and undo restores the
//! file byte for byte.
//! `cargo test --profile fasttest -p flyff-editor --test ctrl_edit -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::objects::{CTRL_VERSION_FULL, CTRL_VERSION_JOBS16, ObjExt};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

fn call(t: &WorldTools, name: &str, a: &Value) -> anyhow::Result<Value> {
    let c = mcp::call_tool(t, name, a)?;
    Ok(serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap())
}

/// Every `.dyo` the profile reads (overrides above Resource): folder name to bytes.
fn dyo_files(p: &ProfilePaths) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for dir in [Some(p.resource.clone()), p.overrides.clone()]
        .into_iter()
        .flatten()
    {
        let Ok(rd) = std::fs::read_dir(dir.join("World")) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let f = e.path().join(format!("{name}.dyo"));
            if let Ok(b) = std::fs::read(&f) {
                out.insert(name, b);
            }
        }
    }
    out
}

fn on_temp_layer(p: &ProfilePaths, home: &Path) -> (WorldTools, EditorLayer) {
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

#[test]
fn every_ctrl_takes_an_edit_in_its_layout() {
    let repo = repo_root(None);
    let mut seen = 0usize;
    for p in default_profiles(&repo) {
        if !p.resource.join("Masquerade.prj").is_file()
            || (p.name == "v6" && p.overrides.as_ref().is_none_or(|o| !o.is_dir()))
        {
            eprintln!("{}: skipped (no data)", p.name);
            continue;
        }
        let home = tempfile::tempdir().unwrap();
        let (t, layer) = on_temp_layer(&p, home.path());
        let mut by_variant: BTreeMap<&str, usize> = BTreeMap::new();
        for (folder, bytes) in dyo_files(&p) {
            let Ok(file) = flyff_formats::dyo::parse(&bytes) else {
                continue;
            };
            for (id, r) in file.value.records.iter().enumerate() {
                let ObjExt::Ctrl { version, elem } = &r.ext else {
                    continue;
                };
                let v = match *version {
                    CTRL_VERSION_FULL => "full",
                    CTRL_VERSION_JOBS16 => "jobs16",
                    _ => "oldest",
                };
                *by_variant.entry(v).or_default() += 1;
                let args = json!({"profile": p.name, "world": folder, "id": id,
                    "set": {"set_endu": elem.set_endu + 1, "ctrl_key": format!("k{id}"), "inside_item_per": [1, 2, 3, 4]}});
                let out = call(&t, "ctrl_edit", &args)
                    .unwrap_or_else(|e| panic!("{} {folder} #{id} ({v}): {e}", p.name));
                assert_eq!(out["dry_run"], true, "{folder} #{id}: {out}");
                assert_eq!(out["after"]["set_endu"], elem.set_endu + 1);
                // what the layout cannot store is refused
                let refused = match v {
                    "jobs16" => Some(
                        json!({"set_job": (0..32).map(|j| u32::from(j == 20)).collect::<Vec<_>>()}),
                    ),
                    "oldest" => Some(json!({"tele_world_id": 7})),
                    _ => None,
                };
                if let Some(set) = refused {
                    let a = json!({"profile": p.name, "world": folder, "id": id, "set": set});
                    assert!(
                        mcp::call_tool(&t, "ctrl_edit", &a).is_err(),
                        "{folder} #{id} ({v}) took {a}"
                    );
                }
                seen += 1;
            }
        }
        println!("{}: ctrls by layout {by_variant:?}", p.name);
        assert!(!layer.data_dir().exists(), "a dry run wrote something");
    }
    if seen == 0 {
        eprintln!("skipped: no data set on this machine");
    }
}

#[test]
fn ctrl_edit_save_and_undo_v6() {
    let repo = repo_root(None);
    let p = default_profiles(&repo).remove(0);
    if !p.resource.join("Masquerade.prj").is_file()
        || p.overrides.as_ref().is_none_or(|o| !o.is_dir())
    {
        eprintln!("skipped: no v6 data");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let (t, layer) = on_temp_layer(&p, home.path());
    let path = "World/DuDaDk/DuDaDk.dyo";
    let base = std::fs::read(p.overrides.clone().unwrap().join(path))
        .or_else(|_| std::fs::read(p.resource.join(path)))
        .unwrap();
    let view = call(&t, "ctrl_edit", &json!({"world": "DuDaDk", "id": 3})).unwrap();
    assert_eq!(view["what"], "FlDungeon Gate");
    assert_eq!(view["names"]["set_item"], "Roach Zone Card");
    // not a ctrl: refused
    assert!(mcp::call_tool(&t, "ctrl_edit", &json!({"world": "DuDaDk", "id": 1})).is_err());
    let saved = call(
        &t,
        "ctrl_edit",
        &json!({"world": "DuDaDk", "id": 3, "set": {"set": "0x2", "set_level": 200}, "save": true}),
    )
    .unwrap();
    assert!(saved["saved"].is_object(), "{saved}");
    let again = call(&t, "ctrl_edit", &json!({"world": "DuDaDk", "id": 3})).unwrap();
    assert_eq!(again["ctrl"]["set"], 2);
    assert_eq!(again["ctrl"]["set_level"], 200);
    assert_eq!(again["ctrl"]["set_bits"], json!(["UA_LEVEL"]));
    let now = std::fs::read(layer.data_dir().join(path)).unwrap();
    assert_eq!(now.len(), base.len());
    let differing = now.iter().zip(&base).filter(|(a, b)| a != b).count();
    assert!(
        differing <= 8,
        "{differing} bytes changed for two u32 fields"
    );
    call(&t, "layer", &json!({"action": "undo"})).unwrap();
    let p2 = layer.data_dir().join(path);
    assert!(
        !p2.exists() || std::fs::read(&p2).unwrap() == base,
        "undo did not restore the .dyo"
    );
}

/// Every `.rgn` file the profile reads: folder name to bytes.
fn rgn_files(p: &ProfilePaths) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for dir in [Some(p.resource.clone()), p.overrides.clone()]
        .into_iter()
        .flatten()
    {
        let Ok(rd) = std::fs::read_dir(dir.join("World")) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Ok(b) = std::fs::read(e.path().join(format!("{name}.rgn"))) {
                out.insert(name, b);
            }
        }
    }
    out
}

/// The `.rgn` ctrl respawns (`ctrl_edit respawn`): every one of both data sets takes an edit of its payload (a dry
/// run; the tool patches the line's tokens and parses the file back), and what its line cannot hold is refused; a
/// save on DuDaDk changes only the edited tokens, reads back, and undo restores the file byte for byte.
#[test]
fn every_ctrl_respawn_takes_an_edit() {
    let repo = repo_root(None);
    for p in default_profiles(&repo) {
        if !p.resource.join("Masquerade.prj").is_file()
            || (p.name == "v6" && p.overrides.as_ref().is_none_or(|o| !o.is_dir()))
        {
            eprintln!("{}: skipped (no data)", p.name);
            continue;
        }
        let home = tempfile::tempdir().unwrap();
        let (t, layer) = on_temp_layer(&p, home.path());
        let mut seen = 0usize;
        let mut first: Option<(String, usize, u8, u8)> = None;
        for (folder, bytes) in rgn_files(&p) {
            let (file, _) = flyff_editor::world::edit::parse_rgn_bytes(&bytes, &folder);
            for (id, r) in file.respawns.iter().enumerate() {
                if r.obj_type != 2 {
                    continue;
                }
                let Some(elem) = r.ctrl.as_deref() else {
                    continue;
                };
                let base = json!({"profile": p.name, "world": folder, "respawn": id});
                let with = |set: Value| {
                    let mut a = base.clone();
                    a["set"] = set;
                    a
                };
                let out = call(
                    &t,
                    "ctrl_edit",
                    &with(json!({"set_endu": elem.set_endu + 1, "mon_res_num": [9, 8, 7], "set": elem.set | 2})),
                )
                .unwrap_or_else(|e| panic!("{} {folder} respawn {id}: {e}", p.name));
                assert_eq!(out["dry_run"], true, "{folder} {id}: {out}");
                assert_eq!(out["after"]["mon_res_num"], json!([9, 8, 7]));
                // the keys never; 32 jobs only in respawn7; the teleport only under marker 2
                assert!(call(&t, "ctrl_edit", &with(json!({"ctrl_key": "k"}))).is_err());
                if r.version <= 6 {
                    let jobs: Vec<u32> = (0..32).map(|j| u32::from(j == 20)).collect();
                    assert!(call(&t, "ctrl_edit", &with(json!({"set_job": jobs}))).is_err());
                }
                if r.ctrl_kind == 1 {
                    assert!(call(&t, "ctrl_edit", &with(json!({"tele_world_id": 7}))).is_err());
                }
                first.get_or_insert((folder.clone(), id, r.version, r.ctrl_kind));
                seen += 1;
            }
        }
        println!("{}: {seen} ctrl respawns, first {first:?}", p.name);
        assert!(seen > 0, "{}: no ctrl respawn found", p.name);
        assert!(!layer.data_dir().exists(), "a dry run wrote something");

        // save, read back, undo
        let (folder, id, _, _) = first.unwrap();
        let path = format!("World/{folder}/{folder}.rgn");
        let base_bytes = rgn_files(&p).remove(&folder).unwrap();
        let saved = call(
            &t,
            "ctrl_edit",
            &json!({"profile": p.name, "world": folder, "respawn": id, "set": {"set_endu": 77, "min_item_num": 2}, "save": true}),
        )
        .unwrap();
        assert!(saved["saved"].is_object(), "{saved}");
        println!("  {}", saved["diff"]);
        let again = call(
            &t,
            "ctrl_edit",
            &json!({"profile": p.name, "world": folder, "respawn": id}),
        )
        .unwrap();
        assert_eq!(again["ctrl"]["set_endu"], 77);
        assert_eq!(again["ctrl"]["min_item_num"], 2);
        let (minus, plus) = (
            saved["diff"]["-"].as_str().unwrap(),
            saved["diff"]["+"].as_str().unwrap(),
        );
        let toks = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let changed = toks(minus)
            .iter()
            .zip(toks(plus))
            .filter(|(a, b)| *a != b)
            .count();
        assert!(changed <= 2, "{changed} tokens changed for two fields");
        // the spacing between the other tokens is kept
        assert_eq!(
            minus.len() - minus.split_whitespace().map(str::len).sum::<usize>(),
            plus.len() - plus.split_whitespace().map(str::len).sum::<usize>()
        );
        call(&t, "layer", &json!({"profile": p.name, "action": "undo"})).unwrap();
        let p2 = layer.data_dir().join(&path);
        assert!(
            !p2.exists() || std::fs::read(&p2).unwrap() == base_bytes,
            "undo did not restore the .rgn"
        );
        // a monster respawn is refused
        let (file, _) = flyff_editor::world::edit::parse_rgn_bytes(&base_bytes, &folder);
        let monster = file.respawns.iter().position(|r| r.obj_type == 5);
        if let Some(m) = monster {
            assert!(
                call(
                    &t,
                    "ctrl_edit",
                    &json!({"profile": p.name, "world": folder, "respawn": m})
                )
                .is_err()
            );
        }
    }
}
