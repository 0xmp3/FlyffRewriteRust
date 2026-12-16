//! The live harness's tool layer, headless (harness step 4): the MCP tools called as JSON against a test server,
//! then the same over real HTTP on 127.0.0.1. Two actors by name: spawn one next to the other, a party by names,
//! observe, the errors that say what exists, leave. VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and
//! `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use ours_actor::Host;
use ours_agent::{Agent, AgentServer};
use ours_testkit::{TestServer, TestServerOptions, resource_vs19_from_env};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;

fn start() -> Option<Arc<TestServer>> {
    let Some(res) = resource_vs19_from_env() else {
        eprintln!("skipped: set FLYFF_RESOURCE_VS19 (and FLYFF_RESOURCE) to run this test");
        return None;
    };
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let o = TestServerOptions {
        resource: Some(res),
        ..Default::default()
    }
    .with("paths.npc_scripts_dir", npc);
    Some(Arc::new(TestServer::start(o).unwrap()))
}

/// Calls a tool; panics on an error answer.
fn ok(agent: &Agent, tool: &str, args: Value) -> Value {
    let r = agent.call(tool, &args);
    eprintln!("{tool} {args} -> {} ms", r.value["ms"]);
    assert!(!r.is_error, "{tool} {args}: {:#}", r.value);
    r.value
}

/// Calls a tool that must fail; the error text.
fn err(agent: &Agent, tool: &str, args: Value) -> String {
    let r = agent.call(tool, &args);
    assert!(r.is_error, "{tool} {args} did not fail: {:#}", r.value);
    let e = r.value["error"].as_str().unwrap_or_default().to_owned();
    eprintln!("{tool} {args} refused: {e}");
    e
}

#[test]
fn tools_two_actors_a_party_by_name() {
    let Some(server) = start() else { return };
    let host: Arc<dyn Host + Send + Sync> = server.clone();
    let agent = Agent::new(host);

    // the list: MCP-safe names, the actor argument first in every verb tool
    let tools = agent.tools();
    eprintln!("{} tools", tools.len());
    for t in &tools {
        let n = t["name"].as_str().unwrap();
        assert!(
            !n.is_empty()
                && n.len() <= 64
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "tool name {n}"
        );
    }
    let invite = tools.iter().find(|t| t["name"] == "party_invite").unwrap();
    assert_eq!(
        invite["inputSchema"]["required"],
        json!(["actor", "character"])
    );
    // every verb is a tool (world.observe as `observe`), plus actor_spawn / list / leave
    assert_eq!(
        tools.len(),
        ours_actor::Registry::with_all().verbs().count() + 3
    );
    // a verb without arguments still requires its actor
    let leave = tools.iter().find(|t| t["name"] == "party_leave").unwrap();
    assert_eq!(leave["inputSchema"]["required"], json!(["actor"]));

    // two actors; the second stands next to the first (in the field: the preset)
    let a = ok(
        &agent,
        "actor_spawn",
        json!({"name": "ToolLead", "preset": "field"}),
    );
    let b = ok(
        &agent,
        "actor_spawn",
        json!({"name": "ToolMate", "near": "ToolLead"}),
    );
    assert_eq!(b["steps"][0]["result"], "arrived", "{b:#}");
    assert_ne!(a["obj_id"], b["obj_id"]);

    // what exists, said when something does not
    assert!(
        err(
            &agent,
            "party_invite",
            json!({"actor": "Zed", "character": "ToolMate"})
        )
        .contains("actors: ToolLead, ToolMate")
    );
    assert!(
        err(&agent, "party_invite", json!({"actor": "ToolLead"}))
            .contains("argument character is missing")
    );
    assert!(err(&agent, "party_fly", json!({"actor": "ToolLead"})).contains("tools: actor_spawn"));
    assert!(err(&agent, "actor_spawn", json!({"name": "ToolMate"})).contains("already an actor"));

    // the party by names: invite, accept without naming the leader
    let r = ok(
        &agent,
        "party_invite",
        json!({"actor": "ToolLead", "character": "ToolMate"}),
    );
    assert_eq!(r["result"], "sent (unconfirmed)");
    let r = ok(&agent, "party_accept", json!({"actor": "ToolMate"}));
    eprintln!("accept: {}", r["diff"]);
    assert_eq!(r["result"], "joined");
    assert_eq!(r["diff"]["values"][0][0], "party", "{r:#}");
    // that invite is used: a second accept without a leader finds no open invite
    assert!(
        err(&agent, "party_accept", json!({"actor": "ToolMate"}))
            .contains("no party invite received"),
    );

    // observe: in a party, the other actor near
    let o = ok(&agent, "observe", json!({"actor": "ToolLead", "near": 5}));
    let o = &o["data"];
    assert_ne!(o["party_id"], 0, "{o:#}");
    assert!(
        o["near"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["name"] == "ToolMate" && n["character_id"] == b["character_id"]),
        "observe lists ToolMate with its character id: {o:#}"
    );

    // leave: gone from the list and from the world
    ok(&agent, "actor_leave", json!({"actor": "ToolMate"}));
    let l = ok(&agent, "actor_list", json!({}));
    assert_eq!(l["actors"].as_array().unwrap().len(), 1, "{l:#}");
    assert!(
        err(
            &agent,
            "travel_player",
            json!({"actor": "ToolLead", "player": "ToolMate"})
        )
        .contains("no online player named")
    );

    // an actor whose session the SERVER ends (a GM /out) ends its own thread on its next idle drain (100 ms)
    ok(
        &agent,
        "actor_spawn",
        json!({"name": "ToolOut", "near": "ToolLead"}),
    );
    ok(
        &agent,
        "gm_line",
        json!({"actor": "ToolLead", "line": "/out ToolOut"}),
    );
    let gone = (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let l = ok(&agent, "actor_list", json!({}));
        l["actors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["actor"] == "ToolOut" && x["in_world"] == false)
    });
    assert!(gone, "ToolOut's thread did not end after the kick");
    assert!(err(&agent, "observe", json!({"actor": "ToolOut"})).contains("has left"));
}

/// A minimal HTTP/1.1 client: one request, the status and the body.
fn post(addr: SocketAddr, host: &str, body: &Value) -> (u16, String) {
    request(addr, "POST", host, &body.to_string())
}

fn request(addr: SocketAddr, method: &str, host: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    let req = format!(
        "{method} /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let status = out[9..12].parse().unwrap();
    let body = out
        .split_once("\r\n\r\n")
        .map(|x| x.1.to_owned())
        .unwrap_or_default();
    (status, body)
}

#[test]
fn mcp_over_http() {
    let Some(server) = start() else { return };
    let host: Arc<dyn Host + Send + Sync> = server.clone();
    let mcp = AgentServer::serve(Agent::new(host), 0).unwrap();
    let addr = mcp.addr();
    let h = format!("127.0.0.1:{}", addr.port());

    let (st, body) = post(
        addr,
        &h,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}}),
    );
    eprintln!("initialize: {st} {body}");
    assert_eq!(st, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
    assert!(v["result"]["capabilities"]["tools"].is_object());

    // a notification: accepted, no body
    let (st, body) = post(
        addr,
        &h,
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    );
    assert_eq!((st, body.as_str()), (202, ""));

    let (st, body) = post(
        addr,
        &h,
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    );
    let v: Value = serde_json::from_str(&body).unwrap();
    let n = v["result"]["tools"].as_array().unwrap().len();
    eprintln!("tools/list: {st}, {n} tools");
    assert!(n > 40, "{n}");

    let call = |id: u32, name: &str, args: Value| {
        let (st, body) = post(
            addr,
            &h,
            &json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}}),
        );
        assert_eq!(st, 200, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        let r = &v["result"];
        let text: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
        (r["isError"].as_bool().unwrap(), text)
    };
    let t0 = std::time::Instant::now();
    let (e, spawned) = call(3, "actor_spawn", json!({"name": "HttpOne"}));
    assert!(!e, "{spawned:#}");
    let (e, o) = call(4, "observe", json!({"actor": "HttpOne"}));
    eprintln!(
        "spawn + observe over HTTP: {:?}; level {}",
        t0.elapsed(),
        o["data"]["level"]
    );
    assert!(!e && o["data"]["level"] == 1, "{o:#}");
    let (e, f) = call(
        5,
        "gm_line",
        json!({"actor": "HttpOne", "line": "/nosuchcommand"}),
    );
    eprintln!("a refused GM line: {f}");
    assert!(
        e && f["error"].as_str().unwrap().contains("nosuchcommand"),
        "{f:#}"
    );

    // an unknown method is a JSON-RPC error
    let (_, body) = post(
        addr,
        &h,
        &json!({"jsonrpc": "2.0", "id": 6, "method": "resources/list"}),
    );
    assert!(body.contains("-32601"), "{body}");

    // DNS rebinding: a foreign Host or Origin is refused; GET (no stream) is 405; another path 404
    let (st, _) = post(
        addr,
        &format!("evil.example:{}", addr.port()),
        &json!({"jsonrpc": "2.0", "id": 7, "method": "ping"}),
    );
    assert_eq!(st, 403);
    let mut s = TcpStream::connect(addr).unwrap();
    let ping = json!({"jsonrpc": "2.0", "id": 8, "method": "ping"}).to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {h}\r\nOrigin: http://evil.example\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ping}",
        ping.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 403"), "{out}");
    assert_eq!(request(addr, "GET", &h, "").0, 405);

    // raw requests: framing this server cannot follow is refused (and closed), loopback origins pass
    let raw = |head: &str, body: &str| {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(format!("{head}\r\n\r\n{body}").as_bytes())
            .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    };
    let out = raw(
        &format!("POST /mcp HTTP/1.1\r\nHost: {h}\r\nTransfer-Encoding: chunked"),
        "0\r\n\r\n",
    );
    assert!(out.starts_with("HTTP/1.1 501"), "chunked: {out}");
    let out = raw(
        &format!("POST /mcp HTTP/1.1\r\nHost: {h}\r\nContent-Length: 2000000"),
        "",
    );
    assert!(out.starts_with("HTTP/1.1 413"), "too large: {out}");
    for origin in ["http://[::1]", "http://localhost:5173", "http://127.0.0.1"] {
        let out = raw(
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {h}\r\nOrigin: {origin}\r\nContent-Length: {}\r\nConnection: close",
                ping.len()
            ),
            &ping,
        );
        assert!(out.starts_with("HTTP/1.1 200"), "{origin}: {out}");
    }
    // HTTP/1.0 without keep-alive: answered, then closed (read_to_string returns)
    let out = raw(
        &format!(
            "POST /mcp HTTP/1.0\r\nHost: {h}\r\nContent-Length: {}",
            ping.len()
        ),
        &ping,
    );
    assert!(out.starts_with("HTTP/1.1 200"), "1.0: {out}");

    // a second agent: HttpOne is online and reachable now ...
    let host: Arc<dyn Host + Send + Sync> = server.clone();
    let check = Agent::new(host);
    ok(&check, "actor_spawn", json!({"name": "HttpCheck"}));
    ok(
        &check,
        "travel_player",
        json!({"actor": "HttpCheck", "player": "HttpOne"}),
    );
    // ... and gone once the MCP server is dropped (its actors leave with it)
    drop(mcp);
    let e = err(
        &check,
        "travel_player",
        json!({"actor": "HttpCheck", "player": "HttpOne"}),
    );
    assert!(e.contains("no online player named"), "{e}");
}
