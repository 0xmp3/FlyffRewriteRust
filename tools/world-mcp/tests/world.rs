//! The world MCP: the protocol without data, and a known point of the v6 data (skipped when the data is not on
//! this machine). `cargo test --profile fasttest -p flyff-world-mcp -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use serde_json::{Value, json};
use std::path::PathBuf;
use world_mcp::{WorldTools, default_profiles, mcp, repo_root};

fn tools() -> WorldTools {
    let repo = repo_root(None);
    let out = repo.join("target").join("world-mcp").join("test-maps");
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
        ["worlds", "point", "area", "ray", "line", "find", "map"]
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
