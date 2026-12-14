//! The weather source's routes (`ours-weather`; `Documents\Flyff\notes\weather.md`).
//!
//! * `GET /api/ours/weather` (public, like `/api/ours/client`): `{mode, weather, minutes_left, version}`. The web client
//!   asks at login, every ~20 s and when upstream's `Environment` message arrives (`web/src/ours/graphics/weather/
//!   source.ts`); upstream's messages carry only rain / snow on or off, this carries the exact weather (overcast, storm).
//! * `PUT /admin/api/ours/weather` `{body: {weather}, reason?}`: forces a weather in `"ours"` mode (each for its own
//!   minutes). Sent to the game thread as upstream's recorded `SetWeather` admin command with our kind (16+), which forces
//!   and announces it in the same tick. Refused in `"game"` mode.
//!
//! Hooked in by one `mount` line in `admin/api/mod.rs` and the public router merged next to `client` in `runtime.rs`
//! (each marked `ours:`).

use crate::admin::api::actions::GameLink;
use crate::admin::api::{ApiState, Routes};
use crate::admin::auth::Who;
use crate::admin::error::{ApiError, ApiResult};
use crate::admin::guard::{AuditTrail, MutationJson};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use flyff_common::WorldId;
use flyff_game::admin::actions::world::SetWeather;
use flyff_game::input::{AdminCmd, AdminOutput};
use ours_weather::{Mode, Preset, Shared};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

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

/// The public route: the weather of this home, looked up at every request (the server start makes it fresh).
pub fn router(home: &Path) -> Router {
    let home: PathBuf = home.to_path_buf();
    Router::new().route(
        PATH,
        get(move || {
            let home = home.clone();
            async move { Json(document(&ours_weather::for_home(&home))) }
        }),
    )
}

/// Mounts the admin route.
pub fn mount(r: Routes<ApiState>) -> Routes<ApiState> {
    r.put("/admin/api/ours/weather", put)
}

/// The body of the `PUT`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Force {
    /// `clear`, `overcast`, `rain`, `storm` or `snow` (each lasts its own minutes: `Preset::forced_minutes`).
    pub weather: String,
}

/// `PUT /admin/api/ours/weather`: sent to the game thread as upstream's `SetWeather` with our kind (recorded admin input),
/// audited like upstream's weather route (`admin.config{key: "weather"}`).
async fn put(
    State(st): State<ApiState>,
    Who(who): Who,
    MutationJson(m): MutationJson<Force>,
) -> ApiResult<Json<Value>> {
    let reason = st.policy().reason_optional(m.reason.as_ref())?;
    let preset = Preset::parse(&m.body.weather)
        .ok_or_else(|| ApiError::invalid("weather", "one of clear, overcast, rain, storm, snow"))?;
    let w = ours_weather::for_home(&st.ops.reload_source.home);
    if w.mode() != Mode::Ours {
        return Err(ApiError::invalid(
            "weather",
            "only with [weather] mode = \"ours\" in ours.toml",
        ));
    }
    let kind = flyff_game::world::ours_weather::admin_kind(preset);
    let trail = AuditTrail::begin(
        &st.ops.audit,
        &who,
        "admin.config",
        reason,
        json!({ "key": "weather", "world": 1, "after": kind, "ours": preset.name() }),
    )?;
    let cmd = AdminCmd::SetWeather(SetWeather {
        world: WorldId(1),
        kind,
    });
    match st.ops.as_ref().command(cmd, who.actor()).await {
        Ok(AdminOutput::Done { affected: 1 }) => {
            trail.done(json!({}));
            tracing::info!(target: "ours::weather", by = %who.label(), weather = preset.name(), "weather forced from the admin API");
            Ok(Json(document(&w)))
        }
        Ok(other) => {
            trail.failed("not applied");
            Err(ApiError::internal(&format!(
                "the game answered the weather with {other:?}"
            )))
        }
        Err(e) => {
            trail.failed(&e.to_string());
            Err(ApiError::from(e))
        }
    }
}
