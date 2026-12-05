//! The world MCP: the protocol without data, and a known point of the v6 data (skipped when the data is not on
//! this machine). `cargo test --profile fasttest -p flyff-editor -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::{WorldTools, default_profiles, mcp, repo_root};
use serde_json::{Value, json};
use std::path::PathBuf;

fn tools() -> WorldTools {
    let repo = repo_root(None);
    let out = repo.join("target").join("editor").join("test-maps");
    WorldTools::new(default_profiles(&repo), out)
}

fn v6_present() -> bool {
    let repo = repo_root(None);
    let p = default_profiles(&repo);
    let ok = p[0].resource.join("Masquerade.prj").is_file();
    if !ok {
        eprintln!("skipped: no v6 data at {}", p[0].resource.display());
    }
    ok
}

#[test]
fn protocol_answers_initialize_and_lists_the_tools() {
    let t = tools();
    let init = mcp::handle(
        &t,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
    )
    .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "flyff-world");
    assert!(
        mcp::handle(
            &t,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .is_none()
    );
    let list = mcp::handle(
        &t,
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .unwrap();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "worlds",
            "point",
            "area",
            "ray",
            "line",
            "find",
            "map",
            "respawn_edit",
            "region_edit",
            "object_edit",
            "models",
            "names",
            "object_add",
            "object_delete",
            "objects_batch",
            "objects_delete_all",
            "terrain_edit",
            "attributes",
            "terrain_paint",
            "terrain_colour",
            "water_edit",
            "land_layers",
            "land_layer_delete",
            "npc_edit",
            "ctrl_edit",
            "npc_add",
            "npc_delete",
            "respawn_add",
            "respawn_delete",
            "data_files",
            "data_rows",
            "data_edit",
            "world_settings",
            "continent_edit",
            "continent_add",
            "continent_delete",
            "layer"
        ]
    );
    let bad = mcp::handle(
        &t,
        &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "point", "arguments": {"profile": "nope", "x": 1, "z": 1}}}),
    )
    .unwrap();
    assert_eq!(bad["result"]["isError"], true);
}

fn call(t: &WorldTools, name: &str, args: Value) -> Value {
    let c = mcp::call_tool(t, name, &args).unwrap();
    let text = c.iter().find(|c| c["type"] == "text").unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();
    serde_json::from_str(&text).unwrap()
}

/// The raised spot in Flaris where playerbots got stuck at y 110 (session 35): flat town ground at 105 and, on
/// it, the rock `MaFlRe01` whose steep face is at about 110.3 there; inside the Small Aibatt respawn square.
#[test]
fn flaris_raised_spot_is_the_rock_maflre01() {
    if !v6_present() {
        return;
    }
    let t = tools();
    let p = call(
        &t,
        "point",
        json!({"profile": "v6", "world": 1, "x": 6855, "z": 3330, "y": 110}),
    );
    println!("{}", serde_json::to_string_pretty(&p).unwrap());
    assert_eq!(p["world"]["folder"], "WdMadrigal");
    assert_eq!(p["continents"][0]["name"], "Flaris");
    assert_eq!(p["terrain_height"], 105.0);
    let top = p["top_surface_height"].as_f64().unwrap();
    assert!((110.0..111.0).contains(&top), "top surface {top}");
    let first = &p["surfaces_top_down"][0];
    assert_eq!(first["kind"], "static object");
    assert_eq!(first["object"]["model"], "MaFlRe01");
    assert!(first["slope_deg"].as_f64().unwrap() > 45.0, "a steep face");
    assert!(
        p["respawns"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["what"] == "Small Aibatt")
    );
    // a mover standing at y 110 is below the rock's surface there: the sim puts it on the ground
    assert_eq!(p["from_y"]["full_height"], 105.0);

    // a ray sideways at knee height from the east runs into the same rock
    let r = call(
        &t,
        "ray",
        json!({"profile": "v6", "from": [6870, 106, 3330], "to": [6840, 106, 3330]}),
    );
    assert_eq!(r["hit"]["object"]["model"], "MaFlRe01");

    // the map is a PNG and is saved
    let c = mcp::call_tool(
        &t,
        "map",
        &json!({"profile": "v6", "x": 6855, "z": 3330, "size": 120, "pixels": 256, "marks": [[6855, 3330]]}),
    )
    .unwrap();
    assert_eq!(c[0]["type"], "image");
    let legend: Value = serde_json::from_str(c[1]["text"].as_str().unwrap()).unwrap();
    let file = PathBuf::from(legend["file"].as_str().unwrap());
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(&bytes[..4], b"\x89PNG");
}

/// The fixes of the live test (2026-12-05): the top surface never below the terrain, no level -1, a short `area`,
/// `find` ranking and towns, the map's letters.
#[test]
fn live_test_findings_are_fixed() {
    if !v6_present() {
        return;
    }
    let t = tools();
    // 1. a buried object no longer makes the top surface lower than the terrain (was 104.79 under 105)
    let p = call(&t, "point", json!({"x": 6850, "z": 3330}));
    let (terrain, top) = (
        p["terrain_height"].as_f64().unwrap(),
        p["top_surface_height"].as_f64().unwrap(),
    );
    assert!(top >= terrain, "top {top} below terrain {terrain}");
    let l = call(
        &t,
        "line",
        json!({"x0": 6820, "z0": 3330, "x1": 6880, "z1": 3330, "step": 2}),
    );
    for r in l["rows"].as_array().unwrap() {
        assert!(r[4].as_f64().unwrap() >= r[3].as_f64().unwrap(), "row {r}");
    }
    assert!(
        l["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r[6] == "MaFlRe01"),
        "the rock names its rows"
    );
    // 2. no respawn level 4294967295
    let a = call(
        &t,
        "area",
        json!({"x0": 6900, "z0": 3200, "x1": 7000, "z1": 3300, "types": ["respawns"]}),
    );
    let text = a.to_string();
    assert!(!text.contains("4294967295"), "{text}");
    assert!(a.get("objects").is_none(), "types limits the sections");
    // 3. a 100 m town box sums up its objects
    let a = call(
        &t,
        "area",
        json!({"x0": 6920, "z0": 3280, "x1": 7020, "z1": 3380}),
    );
    let len = a.to_string().len();
    println!(
        "area summary: {len} characters, {} objects",
        a["objects"]["total"]
    );
    assert!(len < 15_000, "area answer {len} characters");
    assert!(a["objects"]["by_model"].as_array().unwrap().len() > 3);
    let a = call(
        &t,
        "area",
        json!({"x0": 6920, "z0": 3280, "x1": 7020, "z1": 3380, "detail": "full", "colliding_only": true, "limit": 5, "types": ["objects"]}),
    );
    let list = a["objects"]["nearest_centre_first"].as_array().unwrap();
    assert_eq!(list.len(), 5);
    assert!(list.iter().all(|o| !o["collision_box"].is_null()));
    let d: Vec<f64> = list.iter().map(|o| o["dist"].as_f64().unwrap()).collect();
    assert!(d.windows(2).all(|w| w[0] <= w[1]), "nearest first: {d:?}");
    // find: name hits first, the matched field, the town by its players' name
    let f = call(&t, "find", json!({"text": "Juria"}));
    let npcs = f["npcs_and_ctrls"].as_array().unwrap();
    assert!(
        npcs[0]["matched"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "name")
    );
    assert!(
        npcs.iter().any(|n| n["matched"] == json!(["mover"])),
        "the body-model matches stay, marked"
    );
    let f = call(&t, "find", json!({"text": "Flarine", "near": [6968, 3328]}));
    assert_eq!(f["towns"][0]["town"], "flaris", "{f}");
    assert!(
        f["places"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["continent"]["name"] == "Flaris")
    );
    // the map: letters for marks, numbered regions, the cloud sea is not hatched land
    let c = mcp::call_tool(
        &t,
        "map",
        &json!({"x": 6000, "z": 2000, "size": 3000, "pixels": 256}),
    )
    .unwrap();
    let legend: Value = serde_json::from_str(c[1]["text"].as_str().unwrap()).unwrap();
    assert!(
        legend["share"]["cloud_sea"].as_f64().unwrap() > 0.05,
        "{}",
        legend["share"]
    );
    let c = mcp::call_tool(&t, "map", &json!({"x": 6855, "z": 3330, "size": 120, "pixels": 256, "marks": [[6855, 3330], [6840, 3320]], "highlight": "MaFlRe01"})).unwrap();
    let legend: Value = serde_json::from_str(c[1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(legend["marks"][1]["label"], "B");
    assert_eq!(legend["marks"][0]["top_object"], "MaFlRe01");
    assert!(!legend["highlighted"].as_array().unwrap().is_empty());
}
