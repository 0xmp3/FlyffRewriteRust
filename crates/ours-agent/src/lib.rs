//! `ours-agent`: the live MCP harness (`Documents\Flyff\notes\harness-basics-plan.md`, step 4).
//!
//! The actors of `ours-actor` inside the RUNNING server, driven as MCP tools: an MCP client (Claude Code, the
//! `tools/mcp/call.py` helper) spawns actors (real players with no client), sends their verbs and gets back how each
//! settled and what changed (the server's own state as a diff), or why it failed with what is near.
//!
//! - [`Agent`]: the tool layer. One thread per actor ([`actors`]); a tool call queues on that actor's thread, so
//!   calls to different actors run side by side and a slow call never blocks the server or an HTTP worker.
//! - [`http`]: MCP over streamable HTTP (JSON answers, stateless: no session id) on `127.0.0.1:<port>/mcp`,
//!   std threads only (rule X1: no async stack outside `flyff-server`). Host and Origin are checked against
//!   loopback (DNS rebinding).
//! - Started from `flyff-server` by one `ours:` call when `<home>/ours.toml` has `[agent] on = true` ([`Config`]);
//!   off by default. Anyone who can reach the port drives actors and GM lines: loopback only, never exposed.

pub mod actors;
pub mod agent;
pub mod http;

pub use agent::{Agent, ToolResult};
pub use http::AgentServer;

use std::path::Path;

/// The settings file (one section per `ours-` crate).
pub const SETTINGS_FILE: &str = "ours.toml";
/// Log target.
pub const TARGET: &str = "ours::agent";
/// The port when none is set (server 8080, web 5173).
pub const DEFAULT_PORT: u16 = 8090;

/// `[agent]` of `<home>/ours.toml`:
///
/// ```toml
/// [agent]
/// on = true      # default false: no MCP server
/// port = 8090    # default 8090; 127.0.0.1 only; 0 = any free port (the log line names it)
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Serve the MCP harness.
    pub on: bool,
    /// The port on 127.0.0.1; 0 = any free port, picked by the system when the server binds (tests: no window in
    /// which another process can take a port chosen earlier). Tools such as `tools/mcp/call.py` assume a fixed
    /// port: with 0 they need the port from the log line (`--port`).
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            on: false,
            port: DEFAULT_PORT,
        }
    }
}

impl Config {
    /// Reads `[agent]` from `<home>/ours.toml`; a missing file or section is the default (off). A broken value is
    /// a warning and the default, never a refused start.
    pub fn read(home: &Path) -> (Self, Option<String>) {
        let path = home.join(SETTINGS_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => return (Self::default(), None),
        };
        let table: toml::Table = match text.parse() {
            Ok(t) => t,
            Err(e) => {
                return (
                    Self::default(),
                    Some(format!("{}: {e}; agent off", path.display())),
                );
            }
        };
        let Some(sec) = table.get("agent") else {
            return (Self::default(), None);
        };
        if !sec.is_table() {
            return (
                Self::default(),
                Some(format!(
                    "[agent] in {} is not a section ({sec}); agent off",
                    path.display()
                )),
            );
        }
        let mut c = Self::default();
        let mut warn = None;
        match sec.get("on") {
            None => {}
            Some(toml::Value::Boolean(b)) => c.on = *b,
            Some(v) => warn = Some(format!("[agent] on = {v}: not true / false; agent off")),
        }
        match sec.get("port") {
            None => {}
            Some(toml::Value::Integer(p)) if (0..=65535).contains(p) => {
                c.port = u16::try_from(*p).unwrap_or(DEFAULT_PORT);
            }
            Some(v) => {
                warn = Some(format!(
                    "[agent] port = {v}: not a port; using {DEFAULT_PORT}"
                ));
            }
        }
        if warn.is_some() && sec.get("on").is_some_and(|v| !v.is_bool()) {
            c.on = false;
        }
        (c, warn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_is_off_unless_switched_on() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(Config::read(dir.path()), (Config::default(), None));
        let w = |s: &str| {
            std::fs::write(dir.path().join(SETTINGS_FILE), s).unwrap_or_else(|e| panic!("{e}"))
        };
        w("[base]\ncheck = \"vs19\"\n");
        assert!(!Config::read(dir.path()).0.on);
        w("[agent]\non = true\nport = 8123\n");
        assert_eq!(
            Config::read(dir.path()).0,
            Config {
                on: true,
                port: 8123
            }
        );
        w("[agent]\non = true\nport = 0\n");
        assert_eq!(
            Config::read(dir.path()),
            (Config { on: true, port: 0 }, None)
        );
        w("[agent]\non = true\nport = 65536\n");
        let (c, warn) = Config::read(dir.path());
        assert!(c.on && c.port == DEFAULT_PORT && warn.is_some());
        w("agent = 5\n");
        let (c, warn) = Config::read(dir.path());
        assert!(!c.on && warn.is_some());
        w("[agent]\non = \"yes\"\n");
        let (c, warn) = Config::read(dir.path());
        assert!(!c.on && warn.is_some());
    }
}
