//! The store routes of the Play settings page (Phase 4a, `Documents\Flyff\notes\phase4a-admin.md`).
//!
//! * `GET /admin/api/ours/play-settings`: the contents of `<home>/settings.toml` (upstream keys) and `<home>/ours.toml`
//!   (our switches), where they live, and whether a restart is offered (a supervisor: systemd or our launcher).
//! * `PUT /admin/api/ours/play-settings` `{body: {set, unset, ours_set, ours_unset}, reason?}`: changes the files.
//!   Every `set` key is checked with upstream's own loader first (an unknown key or a bad value is refused, nothing is
//!   written). Audited as `admin.config` with `store`.
//!
//! The page reads values and sources from upstream's `GET /admin/api/config`, applies live keys at once through
//! upstream's `PUT /admin/api/config/{key}`, and restarts through upstream's `POST /admin/api/shutdown {restart}`.
//! These routes only keep the files.

use crate::admin::api::{ApiState, Routes};
use crate::admin::auth::Who;
use crate::admin::error::{ApiError, ApiResult};
use crate::admin::guard::{AuditTrail, MutationJson};
use crate::config::keys::{self, Kind};
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Our own switches the page may set, with their accepted values (`ours.toml`, `section.key`).
pub const OURS_KEYS: &[(&str, &[&str])] = &[
    ("base.check", &["vs22", "off"]),
    ("graphics.upgrades", crate::ours::client::GRAPHICS_UPGRADES),
    ("view.range", crate::ours::view::RANGE_NAMES),
    ("weather.mode", ours_weather::MODE_NAMES),
];

/// Mounts the routes.
pub fn mount(r: Routes<ApiState>) -> Routes<ApiState> {
    r.get("/admin/api/ours/play-settings", get)
        .put("/admin/api/ours/play-settings", put)
}

/// The body of the `PUT`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Change {
    /// Upstream keys to set in `settings.toml`.
    pub set: BTreeMap<String, Value>,
    /// Upstream keys to remove from `settings.toml`.
    pub unset: Vec<String>,
    /// Our switches to set in `ours.toml` (`section.key`).
    pub ours_set: BTreeMap<String, Value>,
    /// Our switches to remove from `ours.toml`.
    pub ours_unset: Vec<String>,
}

fn store_error(e: ours_settings::SettingsError) -> ApiError {
    ApiError::invalid("store", e.0)
}

/// The sections the page shows.
pub const PAGE_SECTIONS: &[&str] = &["rates", "features"];

/// What each key of [`PAGE_SECTIONS`] would be **without the page**: upstream's loader on `flyff.toml` and the
/// environment, without any programmatic override of these sections. The start-time overrides still hold the values
/// `settings.toml` had at the start (upstream keeps them for its reloads), so filtering by the file as it is now
/// would show a cleared key's old value; in a real server only the page puts these sections there. (Upstream's
/// `GET /admin/api/config` reports `default: null` for many of these keys, so the page cannot use that.)
fn base_values(st: &ApiState) -> serde_json::Map<String, Value> {
    let src = &st.ops.reload_source;
    let overrides: Vec<(String, toml::Value)> = src
        .overrides
        .iter()
        .filter(|(k, _)| !PAGE_SECTIONS.contains(&keys::section_of(k)))
        .cloned()
        .collect();
    let Ok(loaded) = crate::config::load(&src.home, &src.cli, &src.env, &overrides) else {
        return serde_json::Map::new();
    };
    keys::all_keys()
        .iter()
        .filter(|k| PAGE_SECTIONS.contains(&keys::section_of(k.key)))
        .filter_map(|k| {
            let v = loaded.config.value_of(k.key)?;
            Some((
                k.key.to_owned(),
                serde_json::to_value(v).unwrap_or(Value::Null),
            ))
        })
        .collect()
}

/// The page's document (the `GET`, and the answer of the `PUT`).
pub fn document(st: &ApiState) -> ApiResult<Value> {
    let home = &st.ops.reload_source.home;
    let settings = ours_settings::read_settings(home).map_err(store_error)?;
    let base = base_values(st);
    let ours = ours_settings::read_ours(home).map_err(store_error)?;
    let to_json = |v: &toml::Value| serde_json::to_value(v).unwrap_or(Value::Null);
    let settings: serde_json::Map<String, Value> = settings
        .iter()
        .map(|(k, v)| (k.clone(), to_json(v)))
        .collect();
    let ours_keys: Vec<Value> = OURS_KEYS
        .iter()
        .map(|(k, values)| json!({"key": k, "values": values}))
        .collect();
    Ok(json!({
        "settings_file": home.join(ours_settings::SETTINGS_FILE).display().to_string(),
        "ours_file": home.join(ours_settings::OURS_FILE).display().to_string(),
        "settings": settings,
        "base": base,
        "ours": to_json(&toml::Value::Table(ours)),
        "ours_keys": ours_keys,
        "restart_available": st.admin.supervisor.is_some(),
        "supervisor": st.admin.supervisor,
    }))
}

/// `GET /admin/api/ours/play-settings`.
async fn get(State(st): State<ApiState>) -> ApiResult<Json<Value>> {
    document(&st).map(Json)
}

/// A JSON value as the TOML value of `key` (a whole number for a float key becomes a float).
fn toml_of(key: &str, v: &Value) -> ApiResult<toml::Value> {
    let tv = toml::Value::try_from(v)
        .map_err(|e| ApiError::invalid("value", format!("{key}: not a TOML value ({e})")))?;
    let is_float = keys::key_info(key).is_some_and(|k| k.kind == Kind::Float);
    Ok(match tv {
        toml::Value::Integer(i) if is_float => toml::Value::Float(i as f64),
        other => other,
    })
}

/// Checks a change before anything is written: known keys, and upstream's loader accepts the new values.
pub fn validate(st: &ApiState, c: &Change) -> ApiResult<ours_settings::Settings> {
    let mut set = ours_settings::Settings::new();
    for (k, v) in &c.set {
        if keys::key_info(k).is_none() {
            return Err(ApiError::invalid("key", format!("no such key: {k}")));
        }
        set.insert(k.clone(), toml_of(k, v)?);
    }
    for k in &c.unset {
        if keys::key_info(k).is_none() {
            return Err(ApiError::invalid("key", format!("no such key: {k}")));
        }
    }
    for (k, v) in &c.ours_set {
        let Some((_, values)) = OURS_KEYS.iter().find(|(name, _)| name == k) else {
            return Err(ApiError::invalid("key", format!("no such switch: {k}")));
        };
        if !v.as_str().is_some_and(|s| values.contains(&s)) {
            return Err(ApiError::invalid(
                "value",
                format!("{k}: one of {}", values.join(", ")),
            ));
        }
    }
    for k in &c.ours_unset {
        if !OURS_KEYS.iter().any(|(name, _)| name == k) {
            return Err(ApiError::invalid("key", format!("no such switch: {k}")));
        }
    }
    if !set.is_empty() {
        let src = &st.ops.reload_source;
        let mut overrides = src.overrides.clone();
        overrides.extend(set.iter().map(|(k, v)| (k.clone(), v.clone())));
        if let Err(errors) = crate::config::load(&src.home, &src.cli, &src.env, &overrides) {
            let msgs: Vec<String> = errors
                .iter()
                .filter(|e| set.contains_key(&e.key))
                .map(|e| format!("{}: {}", e.key, e.message))
                .collect();
            if !msgs.is_empty() {
                return Err(ApiError::invalid("value", msgs.join("; ")));
            }
        }
    }
    Ok(set)
}

/// `PUT /admin/api/ours/play-settings`.
async fn put(
    State(st): State<ApiState>,
    Who(who): Who,
    MutationJson(m): MutationJson<Change>,
) -> ApiResult<Json<Value>> {
    let reason = st.policy().reason_optional(m.reason.as_ref())?;
    let c = m.body;
    let st2 = st.clone();
    let (set, c) = tokio::task::spawn_blocking(move || validate(&st2, &c).map(|s| (s, c)))
        .await
        .map_err(|e| ApiError::invalid("store", e.to_string()))??;
    let home = st.ops.reload_source.home.clone();
    let trail = AuditTrail::begin(
        &st.ops.audit,
        &who,
        flyff_db::audit::ev::ADMIN_CONFIG,
        reason,
        json!({
            "store": "play-settings",
            "set": c.set,
            "unset": c.unset,
            "ours_set": c.ours_set,
            "ours_unset": c.ours_unset,
        }),
    )?;
    let written = (|| {
        let mut settings = ours_settings::read_settings(&home)?;
        ours_settings::apply(&mut settings, &set, &c.unset);
        ours_settings::write_settings(&home, &settings)?;
        if !c.ours_set.is_empty() || !c.ours_unset.is_empty() {
            let mut ours = ours_settings::read_ours(&home)?;
            for k in &c.ours_unset {
                ours_settings::set_ours(&mut ours, k, None)?;
            }
            for (k, v) in &c.ours_set {
                let tv = toml::Value::String(v.as_str().unwrap_or_default().to_owned());
                ours_settings::set_ours(&mut ours, k, Some(tv))?;
            }
            ours_settings::write_ours(&home, &ours)?;
        }
        Ok::<(), ours_settings::SettingsError>(())
    })();
    if let Err(e) = written {
        trail.failed(&e.0);
        return Err(store_error(e));
    }
    trail.done(json!({"written": true}));
    tracing::info!(target: "ours::play_settings", by = %who.label(), "play settings saved");
    document(&st).map(Json)
}
