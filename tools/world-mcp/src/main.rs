//! `flyff-world-mcp [--repo DIR] [--out DIR]`: the read-only world MCP server on stdio.
//! `flyff-world-mcp call <tool> '<json args>'`: runs one tool and prints its answer (for a check by hand; a map
//! answer prints the legend, the PNG is in the out folder).
//! `flyff-world-mcp --http <port>`: the web viewer on http://127.0.0.1:<port>/ instead of MCP.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::path::PathBuf;
use std::process::ExitCode;
use world_mcp::{WorldTools, default_profiles, mcp, repo_root};

fn run() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Option<PathBuf> {
        let i = args.iter().position(|a| a == flag)?;
        let v = args.get(i + 1).map(PathBuf::from);
        args.drain(i..(i + 2).min(args.len()));
        v
    };
    let repo = repo_root(take("--repo"));
    let out = take("--out").unwrap_or_else(|| repo.join("target").join("world-mcp").join("maps"));
    let http = take("--http");
    let tools = WorldTools::new(default_profiles(&repo), out);
    if let Some(port) = http {
        let port: u16 = port
            .to_str()
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| anyhow::anyhow!("--http needs a port number"))?;
        return world_mcp::http::serve(std::sync::Arc::new(tools), port);
    }
    if args.first().map(String::as_str) == Some("call") {
        let name = args.get(1).cloned().unwrap_or_default();
        let a: serde_json::Value = serde_json::from_str(args.get(2).map_or("{}", String::as_str))?;
        for c in mcp::call_tool(&tools, &name, &a)? {
            match c.get("type").and_then(serde_json::Value::as_str) {
                Some("text") => println!("{}", c["text"].as_str().unwrap_or_default()),
                _ => println!("[image]"),
            }
        }
        return Ok(());
    }
    mcp::serve(&tools)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("flyff-world-mcp: {e:#}");
            ExitCode::FAILURE
        }
    }
}
