//! Ours: starts the live MCP harness (`ours-agent`) when `<home>/ours.toml` has `[agent] on = true` (off by
//! default). Called once from `cli.rs` after the server started (marked `ours:`); the returned server lives until the
//! game ends and then takes its actors out of the world.

use crate::runtime::ServerHandle;
use ours_actor::LiveHost;
use ours_agent::{Agent, AgentServer, Config, TARGET};
use std::sync::Arc;

/// The MCP harness for this server, or `None` (switched off, or the port is taken: a warning, never a refused start).
pub fn start(server: &ServerHandle) -> Option<AgentServer> {
    let (cfg, warning) = Config::read(server.home());
    if let Some(w) = warning {
        tracing::warn!(target: TARGET, "{w}");
    }
    if !cfg.on {
        tracing::debug!(target: TARGET, "MCP harness off ([agent] on = false in ours.toml)");
        return None;
    }
    let host = LiveHost::new(
        server.game_sender(),
        server.persist(),
        server.data(),
        server.telemetry(),
    );
    match AgentServer::serve(Agent::new(Arc::new(host)), cfg.port) {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::warn!(target: TARGET, port = cfg.port, "MCP harness not started: {e}");
            None
        }
    }
}
