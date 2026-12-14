//! `[view] range` of `<home>/ours.toml`: how far around a player the server spawns movers (the link window of
//! `flyff-game/src/world/grid.rs`, the original's `nView`). Read once at start.
//!
//! * `"game"` (default): the original's window, 2 cells of 32 m on Madrigal around the player's cell (64-96 m).
//! * `"far"`: 3 cells (96-128 m). `"max"`: 4 cells (128-160 m).
//!
//! The window is also who hears local chat, which monsters are awake, the party skill range (`IsNearPC`) and
//! every broadcast's audience, so a wider one changes play a little and costs bandwidth and AI time
//! (`Documents\Flyff\notes\pop-in.md`). Hooked in by one line in `wiring.rs` (`build_world_init`).

use std::path::Path;

/// The values `view.range` accepts and their extra cells; the first is the default.
pub const RANGES: &[(&str, i32)] = &[("game", 0), ("far", 1), ("max", 2)];

/// The names of [`RANGES`] (the Play settings page's choices).
pub const RANGE_NAMES: &[&str] = &["game", "far", "max"];

/// The extra cells of `<home>/ours.toml` `[view] range` (0 for a missing file, section or key; an unknown value
/// takes the default with a warning).
pub fn extra_cells(home: &Path) -> i32 {
    let table = match ours_settings::read_ours(home) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(target: "ours::view", error = %e.0, "ours.toml unreadable, view range at its default");
            return 0;
        }
    };
    let Some(raw) = table
        .get("view")
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get("range"))
    else {
        return 0;
    };
    match raw
        .as_str()
        .and_then(|s| RANGES.iter().find(|(k, _)| *k == s))
    {
        Some(&(name, extra)) => {
            if extra != 0 {
                tracing::info!(target: "ours::view", range = name, extra_cells = extra, "wider view window");
            }
            extra
        }
        None => {
            tracing::warn!(target: "ours::view", value = %raw, "[view] range: unknown value, using \"game\"");
            0
        }
    }
}
