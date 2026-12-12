//! The play settings page (a fork addition, session 40; `Documents/Flyff/notes/play-settings.md`): the settings a person changes
//! between play sessions (bots, rates, the v6 converter's switches) in one file of the home, `settings.toml`, which the loader
//! reads after `flyff.toml` ([`crate::config::load::SETTINGS_FILE`]). The page reads the effective values and their sources from
//! `GET /admin/api/config`; these routes own the file.
//!
//! - `GET /admin/api/play-settings`: the file's values (flattened, `converter.*` included), its path, whether the launcher can
//!   restart the server.
//! - `PUT /admin/api/play-settings` `{body: {set: {key: value}, unset: [key]}}`: checks the new file with the real loader (a bad
//!   value is refused before anything is written), writes it, and applies the live keys (`[rates]`, `[events]`) at once through
//!   the same runtime change as `PUT /admin/api/config/{key}` (removed again for an unset key).
//! - `POST /admin/api/play-settings/restart`: only under a launcher that restarts (`FLYFF_LAUNCHER_RESTART=1`): leaves
//!   `restart.request` in the home and shuts the server down; the launcher converts and starts it again.

use crate::admin::api::{ApiState, Routes};
use crate::admin::auth::Who;
use crate::admin::error::{ApiError, ApiResult};
use crate::admin::guard::{AuditTrail, MutationJson};
use crate::admin::ops::ShutdownReq;
use crate::config::keys::{self, Kind};
use crate::config::load::{CliOverrides, SETTINGS_FILE, load_from_strs};
use axum::Json;
use axum::extract::State;
use flyff_game::input::AdminCmd;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// The marker the launcher looks for after the server stopped: start it again.
pub const RESTART_MARKER: &str = "restart.request";

/// The environment variable a restarting launcher sets for the server.
pub const LAUNCHER_RESTART_ENV: &str = "FLYFF_LAUNCHER_RESTART";

/// The converter's own keys (`[converter]` of the file; `profiles/v6/convert.mjs` reads them): name, kind, what it does.
pub const CONVERTER_KEYS: [(&str, Kind, &str); 2] = [
    (
        "converter.equip_price",
        Kind::Float,
        "v6: the price factor of weapons and armour in the converted data (0.5 = half the 2006 price; 1 = the 2006 prices). At the next start (the launcher converts).",
    ),
    (
        "converter.text_fixes",
        Kind::Bool,
        "v6: the typo and grammar fixes of the 2006 text (profiles/v6/text-fixes.tsv). At the next start (the launcher converts).",
    ),
];

/// Mounts the routes.
pub fn mount(r: Routes<ApiState>) -> Routes<ApiState> {
    r.get("/admin/api/play-settings", get)
        .put("/admin/api/play-settings", put)
        .post("/admin/api/play-settings/restart", restart)
}

fn settings_path(st: &ApiState) -> std::path::PathBuf {
    st.ops.reload_source.home.join(SETTINGS_FILE)
}

/// The file as a table (an absent file is an empty one).
fn read_table(path: &Path) -> ApiResult<toml::Table> {
    match std::fs::read_to_string(path) {
        Ok(text) => text.parse::<toml::Table>().map_err(|e| {
            ApiError::bad_request(format!("{} is not valid TOML: {e}", path.display()))
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(ApiError::internal(&format!(
            "cannot read {}: {e}",
            path.display()
        ))),
    }
}

/// Every leaf as `dotted key -> value`.
fn flatten(t: &toml::Table, prefix: &str, out: &mut BTreeMap<String, Value>) {
    for (k, v) in t {
        let dotted = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            toml::Value::Table(inner) => flatten(inner, &dotted, out),
            other => {
                out.insert(dotted, serde_json::to_value(other).unwrap_or(Value::Null));
            }
        }
    }
}

/// `GET /admin/api/play-settings`.
async fn get(State(st): State<ApiState>, Who(_who): Who) -> ApiResult<Json<Value>> {
    let path = settings_path(&st);
    let mut values = BTreeMap::new();
    flatten(&read_table(&path)?, "", &mut values);
    Ok(Json(json!({
        "file": path.display().to_string(),
        "settings": values,
        "restart": launcher_restarts(),
        "converter": CONVERTER_KEYS.iter().map(|(k, kind, doc)| json!({
            "key": k,
            "kind": kind_name(*kind),
            "doc": doc,
        })).collect::<Vec<_>>(),
    })))
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Bool => "bool",
        Kind::Int => "int",
        Kind::Float => "float",
        _ => "str",
    }
}

fn launcher_restarts() -> bool {
    std::env::var(LAUNCHER_RESTART_ENV).is_ok_and(|v| v == "1")
}

#[derive(Debug, Default, Deserialize)]
struct Change {
    #[serde(default)]
    set: BTreeMap<String, Value>,
    #[serde(default)]
    unset: Vec<String>,
}

/// A JSON value as the TOML value of a key of `kind`.
fn to_toml(key: &str, kind: Kind, v: &Value) -> ApiResult<toml::Value> {
    let bad = || ApiError::invalid(key, format!("{key}: {v} is not a {}", kind_name(kind)));
    Ok(match kind {
        Kind::Bool => toml::Value::Boolean(v.as_bool().ok_or_else(bad)?),
        Kind::Int => toml::Value::Integer(v.as_i64().ok_or_else(bad)?),
        Kind::Float => toml::Value::Float(v.as_f64().ok_or_else(bad)?),
        Kind::Str => toml::Value::String(v.as_str().ok_or_else(bad)?.to_owned()),
        _ => toml::Value::try_from(v).map_err(|_| bad())?,
    })
}

/// The kind of a key the file may hold: a server key, or one of [`CONVERTER_KEYS`].
fn kind_of(key: &str) -> ApiResult<Kind> {
    if let Some((_, k, _)) = CONVERTER_KEYS.iter().find(|(k, _, _)| *k == key) {
        return Ok(*k);
    }
    keys::key_info(key)
        .map(|i| i.kind)
        .ok_or_else(|| ApiError::invalid(key, format!("{key} is not a setting")))
}

fn set_dotted(t: &mut toml::Table, key: &str, v: toml::Value) {
    let mut parts = key.split('.').peekable();
    let mut cur = t;
    while let Some(p) = parts.next() {
        if parts.peek().is_none() {
            cur.insert(p.to_owned(), v);
            return;
        }
        let next = cur
            .entry(p.to_owned())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if !next.is_table() {
            *next = toml::Value::Table(toml::Table::new());
        }
        let Some(inner) = next.as_table_mut() else {
            return;
        };
        cur = inner;
    }
}

fn unset_dotted(t: &mut toml::Table, key: &str) {
    match key.split_once('.') {
        None => {
            t.remove(key);
        }
        Some((head, rest)) => {
            let empty = match t.get_mut(head).and_then(toml::Value::as_table_mut) {
                Some(inner) => {
                    unset_dotted(inner, rest);
                    inner.is_empty()
                }
                None => false,
            };
            if empty {
                t.remove(head);
            }
        }
    }
}

/// Applies `change` to `table` and checks the result: the converter's values by their own rules, the rest with the real loader
/// over `flyff.toml` (no environment: the file must be valid on its own).
pub fn apply_change(
    table: &mut toml::Table,
    set: &BTreeMap<String, Value>,
    unset: &[String],
    flyff_toml: Option<&str>,
) -> ApiResult<()> {
    for key in unset {
        kind_of(key)?;
        unset_dotted(table, key);
    }
    for (key, v) in set {
        let kind = kind_of(key)?;
        let t = to_toml(key, kind, v)?;
        if key == "converter.equip_price" && !t.as_float().is_some_and(|f| f > 0.0 && f <= 10.0) {
            return Err(ApiError::invalid(
                key,
                "the price factor is above 0 and at most 10",
            ));
        }
        set_dotted(table, key, t);
    }
    let text = toml::to_string(table).map_err(|e| ApiError::internal(&e.to_string()))?;
    if let Err(errors) = load_from_strs(flyff_toml, Some(&text), &CliOverrides::default(), &[], &[])
    {
        let msg = errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(ApiError::invalid("settings", msg));
    }
    Ok(())
}

/// Writes through a temporary file, so a crash leaves the old file or the new one.
fn write_table(path: &Path, t: &toml::Table) -> std::io::Result<()> {
    let text = toml::to_string(t).map_err(std::io::Error::other)?;
    let head = "# Play settings: written by the admin console's \"Play settings\" page (read after flyff.toml; the environment, e.g.\n# a profile's config.env, still wins). Editing by hand works too; restart the server after.\n\n";
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, format!("{head}{text}"))?;
    std::fs::rename(&tmp, path)
}

/// `PUT /admin/api/play-settings`.
async fn put(
    State(st): State<ApiState>,
    Who(who): Who,
    MutationJson(m): MutationJson<Change>,
) -> ApiResult<Json<Value>> {
    let reason = st.policy().reason_optional(m.reason.as_ref())?;
    let change = m.body;
    let path = settings_path(&st);
    let mut table = read_table(&path)?;
    let mut before = BTreeMap::new();
    flatten(&table, "", &mut before);
    let flyff_toml = std::fs::read_to_string(st.ops.reload_source.home.join("flyff.toml")).ok();
    apply_change(
        &mut table,
        &change.set,
        &change.unset,
        flyff_toml.as_deref(),
    )?;
    let trail = AuditTrail::begin(
        &st.ops.audit,
        &who,
        flyff_db::audit::ev::ADMIN_CONFIG,
        reason,
        json!({ "file": SETTINGS_FILE, "set": change.set, "unset": change.unset }),
    )?;
    if let Err(e) = write_table(&path, &table) {
        trail.failed(&e.to_string());
        return Err(ApiError::internal(&format!(
            "cannot write {}: {e}",
            path.display()
        )));
    }
    // the live keys take effect now (the same runtime change as the config page's)
    let mut live = Vec::new();
    for (key, v) in &change.set {
        if keys::key_info(key).is_some_and(|i| i.runtime) {
            st.ops
                .game(
                    AdminCmd::SetRuntime {
                        key: key.clone(),
                        value: v.clone(),
                    },
                    who.actor(),
                )
                .await?;
            live.push(key.clone());
        }
    }
    for key in &change.unset {
        if keys::key_info(key).is_some_and(|i| i.runtime) {
            st.ops
                .game(AdminCmd::UnsetRuntime { key: key.clone() }, who.actor())
                .await?;
            live.push(key.clone());
        }
    }
    let mut after = BTreeMap::new();
    flatten(&table, "", &mut after);
    trail.done(json!({ "before": before, "after": after, "live": live }));
    Ok(Json(json!({ "settings": after, "live": live })))
}

/// `POST /admin/api/play-settings/restart`.
async fn restart(State(st): State<ApiState>, Who(who): Who) -> ApiResult<Json<Value>> {
    if !launcher_restarts() {
        return Err(ApiError::invalid(
            "restart",
            "this server was not started by a launcher that restarts it: stop it and start the launcher again",
        ));
    }
    let marker = st.ops.reload_source.home.join(RESTART_MARKER);
    std::fs::write(&marker, b"play settings\n")
        .map_err(|e| ApiError::internal(&format!("cannot write {}: {e}", marker.display())))?;
    let req = ShutdownReq {
        countdown_s: Some(0),
        message: Some("restart for the play settings".to_owned()),
        cancel: false,
    };
    st.ops
        .shutdown(&req, who.actor())
        .map_err(|e| ApiError::invalid("restart", e))?;
    Ok(Json(json!({ "restarting": true })))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// The v6 systems group (the v6 preset of 2026-12-12): every `gameplay.v6_*` key of the configuration is a setting
    /// the loader accepts **and has its row on the Play settings page** (the page's preset turns on the rows it lists;
    /// `v6_skill_exp` was missing there once).
    #[test]
    fn the_v6_systems_are_settings() {
        let keys: Vec<&str> = keys::all_keys()
            .iter()
            .map(|k| k.key)
            .filter(|k| k.starts_with("gameplay.v6_"))
            .collect();
        assert!(keys.len() >= 10, "{keys:?}");
        let page = include_str!("../../../../../../web/src/admin/views/server/PlaySettings.tsx");
        for k in &keys {
            assert!(
                page.contains(&format!("key: '{k}'")),
                "{k} has no row on the Play settings page"
            );
        }
        let set: BTreeMap<String, Value> = keys
            .iter()
            .map(|k| ((*k).to_owned(), json!(true)))
            .collect();
        let mut t = toml::Table::new();
        apply_change(&mut t, &set, &[], None).unwrap();
        let mut flat = BTreeMap::new();
        flatten(&t, "", &mut flat);
        assert_eq!(flat.len(), keys.len());
        assert!(flat.values().all(|v| *v == json!(true)));
    }

    /// The page's playerbot switches of session 49: the window's feature and the friends' presence (a choice).
    #[test]
    fn the_playerbot_switches_are_settings() {
        let mut t = toml::Table::new();
        let set: BTreeMap<String, Value> = [
            ("features.bot_window".to_owned(), json!(false)),
            ("bots.friend_presence".to_owned(), json!("always")),
        ]
        .into();
        apply_change(&mut t, &set, &[], None).unwrap();
        let mut flat = BTreeMap::new();
        flatten(&t, "", &mut flat);
        assert_eq!(flat.get("features.bot_window"), Some(&json!(false)));
        assert_eq!(flat.get("bots.friend_presence"), Some(&json!("always")));
        let bad: BTreeMap<String, Value> =
            [("bots.friend_presence".to_owned(), json!("sometimes"))].into();
        assert!(apply_change(&mut toml::Table::new(), &bad, &[], None).is_err());
    }

    #[test]
    fn a_change_is_checked_with_the_loader_before_it_is_written() {
        let mut t = toml::Table::new();
        let set: BTreeMap<String, Value> = [
            ("bots.count".to_owned(), json!(100)),
            ("rates.monster_exp".to_owned(), json!(10.0)),
            ("converter.equip_price".to_owned(), json!(0.5)),
            ("converter.text_fixes".to_owned(), json!(true)),
        ]
        .into();
        apply_change(&mut t, &set, &[], None).unwrap();
        let mut flat = BTreeMap::new();
        flatten(&t, "", &mut flat);
        assert_eq!(flat.get("bots.count"), Some(&json!(100)));
        assert_eq!(flat.get("converter.equip_price"), Some(&json!(0.5)));
        // out of range, wrong type, unknown key: refused, the table untouched
        let before = t.clone();
        for (k, v) in [
            ("bots.count", json!(999_999)),
            ("bots.count", json!("many")),
            ("bots.cuont", json!(1)),
            ("converter.equip_price", json!(0.0)),
        ] {
            let mut t2 = before.clone();
            let one: BTreeMap<String, Value> = [(k.to_owned(), v)].into();
            assert!(apply_change(&mut t2, &one, &[], None).is_err(), "{k}");
        }
        // an unset removes the key and the emptied table
        apply_change(
            &mut t,
            &BTreeMap::new(),
            &[
                "converter.equip_price".to_owned(),
                "converter.text_fixes".to_owned(),
            ],
            None,
        )
        .unwrap();
        assert!(!t.contains_key(crate::config::load::CONVERTER_TABLE));
        assert!(t.contains_key("bots"));
    }
}
