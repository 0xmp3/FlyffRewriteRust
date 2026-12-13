//! `GET /api/ours/client`: our switches the web client needs, read from `<home>/ours.toml` once at start (like every
//! `ours.toml` switch, a change is in force at the next start). Public, like upstream's `/api/bootstrap`: it holds no
//! secret, only what the client may show.
//!
//! * `graphics.upgrades`: `"allowed"` (default: each player may turn on our graphics upgrades in Options -> Advanced,
//!   every upgrade starts off) or `"off"` (the client hides them and ignores what a player stored). Phase 4b,
//!   `Documents\Flyff\notes\phase4b-graphics.md`.
//!
//! Hooked in by one line in `runtime.rs` that merges [`router`] into the lobby routes (marked `ours:`).

use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use std::path::Path;

/// The route's path.
pub const PATH: &str = "/api/ours/client";

/// The values `graphics.upgrades` accepts; the first is the default.
pub const GRAPHICS_UPGRADES: &[&str] = &["allowed", "off"];

/// The document the route serves, from `<home>/ours.toml` (a missing file, section or key takes the default; an
/// unknown value takes the default with a warning, the file stays as it is).
pub fn document(home: &Path) -> Value {
    let table = match ours_settings::read_ours(home) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(target: "ours::client", error = %e.0, "ours.toml unreadable, client switches at their defaults");
            toml::Table::new()
        }
    };
    let raw = table
        .get("graphics")
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get("upgrades"));
    let upgrades = match raw {
        None => GRAPHICS_UPGRADES[0],
        Some(v) => match v
            .as_str()
            .and_then(|s| GRAPHICS_UPGRADES.iter().find(|a| **a == s))
        {
            Some(a) => a,
            None => {
                tracing::warn!(target: "ours::client", value = %v, "[graphics] upgrades: unknown value, using \"allowed\"");
                GRAPHICS_UPGRADES[0]
            }
        },
    };
    json!({ "graphics": { "upgrades": upgrades } })
}

/// The route, with the document read now.
pub fn router(home: &Path) -> Router {
    let doc = document(home);
    Router::new().route(PATH, get(move || async move { Json(doc) }))
}
