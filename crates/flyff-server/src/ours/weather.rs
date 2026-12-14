//! The weather source's routes (`ours-weather`; `Documents\Flyff\notes\weather.md`).
//!
//! * `GET /api/ours/weather` (public, like `/api/ours/client`): `{mode, weather, minutes_left, version}`. The web client
//!   asks at login, every ~20 s and when upstream's `Environment` message arrives (`web/src/ours/graphics/weather/
//!   source.ts`); upstream's messages carry only rain / snow on or off, this carries the exact weather (overcast, storm).
//! * `PUT /admin/api/ours/weather` `{body: {weather, minutes?}, reason?}`: forces a weather (default 15 minutes) in
//!   `"ours"` mode; the game thread announces it at its next minute job (at most a minute later), this route shows it at
//!   once. Refused in `"game"` mode (upstream's weather has no such state).
//!
//! Hooked in by one `mount` line in `admin/api/mod.rs` and the public router merged next to `client` in `runtime.rs`
//! (each marked `ours:`).

use crate::admin::api::{ApiState, Routes};
use crate::admin::auth::Who;
use crate::admin::error::{ApiError, ApiResult};
use crate::admin::guard::{AuditTrail, MutationJson};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use ours_weather::{Mode, Preset, Shared};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// The public route's path.
pub const PATH: &str = "/api/ours/weather";

/// The document both routes answer with.
pub fn document(w: &Shared) -> Value {
    let s = w.snapshot();
    json!({
        "mode": s.mode.name(),
        "weather": s.preset.name(),
        "minutes_left": s.minutes_left,
        "version": s.version,
    })
}

/// The public route (the weather read at every request).
pub fn router(home: &Path) -> Router {
    let w: Arc<Shared> = ours_weather::for_home(home);
    Router::new().route(PATH, get(move || async move { Json(document(&w)) }))
}

/// Mounts the admin route.
pub fn mount(r: Routes<ApiState>) -> Routes<ApiState> {
    r.put("/admin/api/ours/weather", put)
}

/// The body of the `PUT`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Force {
    /// `clear`, `overcast`, `rain`, `storm` or `snow`.
    pub weather: String,
    /// How long, minutes (default 15).
    #[serde(default)]
    pub minutes: Option<u32>,
}

async fn put(
    State(st): State<ApiState>,
    Who(who): Who,
    MutationJson(m): MutationJson<Force>,
) -> ApiResult<Json<Value>> {
    let reason = st.policy().reason_optional(m.reason.as_ref())?;
    let f = m.body;
    let preset = Preset::parse(&f.weather)
        .ok_or_else(|| ApiError::invalid("weather", "one of clear, overcast, rain, storm, snow"))?;
    let w = ours_weather::for_home(&st.ops.reload_source.home);
    if w.mode() != Mode::Ours {
        return Err(ApiError::invalid(
            "weather",
            "only with [weather] mode = \"ours\" in ours.toml",
        ));
    }
    let minutes = f.minutes.unwrap_or(15).clamp(1, 24 * 60);
    let trail = AuditTrail::begin(
        &st.ops.audit,
        &who,
        flyff_db::audit::ev::ADMIN_CONFIG,
        reason,
        json!({ "store": "weather", "weather": preset.name(), "minutes": minutes }),
    )?;
    w.force(preset, minutes);
    trail.done(json!({ "forced": true }));
    tracing::info!(target: "ours::weather", by = %who.label(), weather = preset.name(), minutes, "weather forced from the admin API");
    Ok(Json(document(&w)))
}
