//! The store routes of the Play settings page (Phase 4a, `notes/phase4a-admin.md`).
//!
//! * `GET /admin/api/ours/play-settings`: the contents of `<home>/settings.toml` (upstream keys) and `<home>/ours.toml`
//!   (our switches), where they live, and whether a restart is offered (a supervisor: systemd or our launcher).
//! * `PUT /admin/api/ours/play-settings` `{body: {set, unset, ours_set, ours_unset}, reason?}`: changes the files.
//!   Every `set` key is checked with upstream's own loader first (an unknown key or a bad value is refused, nothing is
//!   written). Audited as `admin.config` with `store`.
//!
//! The playerbots' settings (`bots.*`, #210) come with what they take, when they count, and which value is in force
//! ([`bots_document`]). Those of who is online are handed to the running bots at once. `bots.reset` removes all bots: it is
//! refused here.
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
use ours_bots::host::config::{self as bots, Config as Bots, Takes};
use ours_bots::host::status::{self, Fate, Status};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// Our own switches the page may set, with their accepted values (`ours.toml`, `section.key`).
pub const OURS_KEYS: &[(&str, &[&str])] = &[
    ("base.check", &["vs22", "off"]),
    ("graphics.upgrades", crate::ours::client::GRAPHICS_UPGRADES),
    ("view.range", crate::ours::view::RANGE_NAMES),
    ("weather.mode", ours_weather::MODE_NAMES),
];

/// The setting of the playerbots that `dotted` names, if the page may change it.
fn bots_key(dotted: &str) -> Option<&str> {
    let key = dotted.strip_prefix("bots.")?;
    let known = bots::fields().iter().any(|f| f.key == key);
    (known && key != bots::RESET).then_some(key)
}

/// The section `[bots]` of `ours.toml`.
fn bots_section(ours: &toml::Table) -> toml::Table {
    let section = ours.get("bots").and_then(toml::Value::as_table);
    section.cloned().unwrap_or_default()
}

/// The playerbots' part of the page's document.
fn bots_document(home: &Path, ours: &toml::Table) -> Value {
    let to_json = |v: Option<toml::Value>| serde_json::to_value(v).unwrap_or(Value::Null);
    let (saved, wrong) = Bots::of(&bots_section(ours));
    let running = Status::of(home);
    let in_force = running.as_ref().map(|s| s.config());
    let default = Bots::default();
    let fields: Vec<Value> = bots::fields()
        .iter()
        .filter(|f| f.key != bots::RESET)
        .map(|f| {
            let (least, most) = match f.takes {
                Takes::Switch => (None, None),
                Takes::Whole(least, most) => (Some(least), Some(most)),
                Takes::UpTo(most) => (Some(0), Some(most)),
            };
            json!({
                "key": f.key,
                "least": least,
                "most": most,
                "applies": f.applies.key(),
                "default": to_json(default.value(&f.key)),
                "saved": to_json(saved.value(&f.key)),
                "running": to_json(in_force.as_ref().and_then(|c| c.value(&f.key))),
            })
        })
        .collect();
    let fate = |f: &Fate| match f {
        Fate::Unknown => "unknown",
        Fate::Keeps => "keeps",
        Fate::Again => "again",
    };
    json!({
        "fields": fields,
        "wrong": wrong.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "running": running.is_some(),
        "online": running.as_ref().map(|s| s.online()),
        "fates": status::fates(home).iter().map(fate).collect::<Vec<_>>(),
        "reset_waits": status::reset_waits(home, &saved),
    })
}

/// Refuses values of the playerbots' settings that they do not take, also those that do not go together.
fn validate_bots(home: &Path, c: &Change) -> ApiResult<()> {
    let changes = bots_changes(c)?;
    let changed: Vec<&str> = changes.iter().map(|(k, _)| *k).collect();
    if changed.is_empty() {
        return Ok(());
    }
    let before = bots_section(&ours_settings::read_ours(home).map_err(store_error)?);
    let mut after = before.clone();
    for (key, value) in &changes {
        match value {
            Some(v) => after.insert((*key).to_owned(), v.clone()),
            None => after.remove(*key),
        };
    }
    Bots::check(&before, &after, &changed).map_err(|why| ApiError::invalid("value", why))
}

/// The playerbots' settings in a change, removed ones first.
fn bots_changes(c: &Change) -> ApiResult<Vec<(&str, Option<toml::Value>)>> {
    let mut all: Vec<_> = c
        .ours_unset
        .iter()
        .filter_map(|k| Some((bots_key(k)?, None)))
        .collect();
    for (k, v) in &c.ours_set {
        if let Some(key) = bots_key(k) {
            all.push((key, Some(ours_value(k, v)?)));
        }
    }
    Ok(all)
}

/// A JSON value as the TOML value of one of our switches.
fn ours_value(key: &str, v: &Value) -> ApiResult<toml::Value> {
    toml::Value::try_from(v)
        .map_err(|e| ApiError::invalid("value", format!("{key}: not a TOML value ({e})")))
}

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
    let bots_doc = bots_document(home, &ours);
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
        "bots": bots_doc,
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
    validate_bots(&st.ops.reload_source.home, c)?;
    for (k, v) in c.ours_set.iter().filter(|(k, _)| bots_key(k).is_none()) {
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
        if bots_key(k).is_none() && !OURS_KEYS.iter().any(|(name, _)| name == k) {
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
    let mut ours: Vec<(String, Option<toml::Value>)> =
        c.ours_unset.iter().map(|k| (k.clone(), None)).collect();
    for (k, v) in &c.ours_set {
        ours.push((k.clone(), Some(ours_value(k, v)?)));
    }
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
        ours_settings::change_ours(&home, &ours)?;
        Ok::<(), ours_settings::SettingsError>(())
    })();
    if let Err(e) = written {
        trail.failed(&e.0);
        return Err(store_error(e));
    }
    if ours.iter().any(|(k, _)| bots_key(k).is_some())
        && let Some(running) = Status::of(&home)
        && let Ok(ours) = ours_settings::read_ours(&home)
    {
        running.apply(&Bots::of(&bots_section(&ours)).0);
    }
    trail.done(json!({"written": true}));
    tracing::info!(target: "ours::play_settings", by = %who.label(), "play settings saved");
    document(&st).map(Json)
}
