//! `--http <port>`: the web viewer (step 3's first part, `notes/world-tools.md`). A small blocking HTTP server on
//! 127.0.0.1 that serves one page (`viewer.html`) and runs the same tools as the MCP: `POST /api/<tool>` with the
//! tool's JSON arguments answers `{"text": [...], "image": "<base64 png>"}`. The edit tools (`respawn_edit`,
//! `layer`) answer here too, with the same dry run and validation as over MCP: the 3D editor page
//! (`web/editor.html`, through Vite's `/editor-api/` proxy) uses them; this 2D page stays read only.

use crate::WorldTools;
use crate::mcp::call_tool;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const PAGE: &str = include_str!("viewer.html");
const MAX_BODY: usize = 64 * 1024;

/// Serves the viewer on `127.0.0.1:port` until the process ends.
pub fn serve(t: Arc<WorldTools>, port: u16) -> Result<()> {
    let l =
        TcpListener::bind(("127.0.0.1", port)).with_context(|| format!("bind 127.0.0.1:{port}"))?;
    eprintln!("flyff-editor: http://127.0.0.1:{port}/");
    for s in l.incoming() {
        let Ok(s) = s else { continue };
        let t = Arc::clone(&t);
        std::thread::spawn(move || {
            if let Err(e) = handle(&t, s) {
                eprintln!("flyff-editor http: {e:#}");
            }
        });
    }
    Ok(())
}

fn respond(s: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) -> Result<()> {
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    s.write_all(body)?;
    s.flush()?;
    Ok(())
}

fn handle(t: &WorldTools, mut s: TcpStream) -> Result<()> {
    let mut r = BufReader::new(s.try_clone()?);
    let mut first = String::new();
    r.read_line(&mut first)?;
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    if len > MAX_BODY {
        return respond(&mut s, "413 Payload Too Large", "text/plain", b"too large");
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    match (method, path) {
        ("GET", "/" | "/index.html") => respond(
            &mut s,
            "200 OK",
            "text/html; charset=utf-8",
            PAGE.as_bytes(),
        ),
        ("POST", p) if p.starts_with("/api/") => {
            let tool = &p[5..];
            let args: Value = if body.is_empty() {
                json!({})
            } else {
                serde_json::from_slice(&body).unwrap_or(json!({}))
            };
            let out = match call_tool(t, tool, &args) {
                Ok(content) => {
                    let mut texts = Vec::new();
                    let mut image = Value::Null;
                    for c in content {
                        match c["type"].as_str() {
                            Some("image") => image = c["data"].clone(),
                            _ => texts.push(
                                serde_json::from_str::<Value>(c["text"].as_str().unwrap_or("null"))
                                    .unwrap_or_else(|_| c["text"].clone()),
                            ),
                        }
                    }
                    json!({"text": texts, "image": image})
                }
                Err(e) => json!({"error": format!("{e:#}")}),
            };
            respond(
                &mut s,
                "200 OK",
                "application/json",
                out.to_string().as_bytes(),
            )
        }
        _ => respond(&mut s, "404 Not Found", "text/plain", b"not found"),
    }
}
