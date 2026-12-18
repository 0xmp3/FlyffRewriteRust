//! The server's hook (`flyff_server::ours::agent::start`, called from `cli.rs`): it reads `[agent]` from the
//! server's OWN home, serves nothing when off, serves MCP on the configured port when on, and gives up with a
//! warning (no server, no refused start) when the port is taken. Needs a Resource (VS19 or VS22: the tools are listed,
//! no actor joins; a manual-clock test server never ticks for the live host).

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use ours_testkit::{TestServer, TestServerOptions, resource_from_env, resource_vs19_from_env};
use std::io::{Read, Write};
use std::net::TcpStream;

fn tools_list(port: u16) -> String {
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn the_switch_in_the_servers_own_home() {
    let Some(res) = resource_vs19_from_env()
        .or_else(resource_from_env)
        .or_else(|| ours_testkit::skip_or_fail("FLYFF_RESOURCE_VS19 or FLYFF_RESOURCE"))
    else {
        return;
    };
    let server = TestServer::start(TestServerOptions {
        resource: Some(res),
        ..Default::default()
    })
    .unwrap();
    let home = server.home().to_owned();
    let write = |s: &str| std::fs::write(home.join("ours.toml"), s).unwrap();

    // no [agent]: off
    write("[base]\ncheck = \"off\"\n");
    assert!(flyff_server::ours::agent::start(server.handle()).is_none());

    // on, port 0: the hook binds and the system picks a free port at that moment. (Issue #5: the test once picked a
    // free port itself, closed it and wrote it here; under parallel load another process could take it before the
    // hook bound it, and the "taken" warning below fired in the "on" step.)
    write("[agent]\non = true\nport = 0\n");
    let mcp =
        flyff_server::ours::agent::start(server.handle()).expect("switched on, yet no server");
    let port = mcp.addr().port();
    assert_ne!(port, 0);
    let out = tools_list(port);
    assert!(
        out.starts_with("HTTP/1.1 200") && out.contains("actor_spawn"),
        "{out}"
    );
    eprintln!("on: serving on {port}");

    // the configured port taken (held by `mcp` above until its drop below): a warning, no second server, nothing
    // refused. Only a port this test holds is ever written as a number, so nobody else can free or take it.
    write(&format!("[agent]\non = true\nport = {port}\n"));
    assert!(flyff_server::ours::agent::start(server.handle()).is_none());

    // ... and it was the configured port that failed, not the hook: port 0 again serves a second one beside it
    write("[agent]\non = true\nport = 0\n");
    let second = flyff_server::ours::agent::start(server.handle())
        .expect("a free port, yet no second server");
    assert_ne!(second.addr().port(), port);

    // switched off again: none
    drop(second);
    drop(mcp);
    write("[agent]\non = false\n");
    assert!(flyff_server::ours::agent::start(server.handle()).is_none());
}
