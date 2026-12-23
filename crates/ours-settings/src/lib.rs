//! `ours-settings`: the store behind the Play settings page of the admin console (Phase 4a,
//! `notes/phase4a-admin.md`).
//!
//! Ours, not upstream's. Two files in the server home, neither in git, neither read by tests (fresh homes):
//!
//! * **`settings.toml`**: upstream's own config keys that the page sets, one flat quoted key per line:
//!   ```toml
//!   "rates.monster_exp" = 2.0
//!   "features.no_quake" = false
//!   ```
//!   At start they become upstream's programmatic overrides (`ServerOptions::config_overrides`, source `options`), so
//!   upstream validates them like any key. They win over `flyff.toml`. A key that the environment sets
//!   (`FLYFF__SECTION__KEY`) is left out: the environment wins over the page.
//! * **`ours.toml`**: our own switches, by section (`[base] check = "off"`), read by each `ours-` crate. One of them
//!   also sets an upstream key at start: the playerbots' ([`bots_on`]).
//!
//! Hook: one call of [`start_overrides`] in `flyff_server::runtime::start`, before the configuration is loaded.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Upstream keys set by the page.
pub const SETTINGS_FILE: &str = "settings.toml";
/// Our own switches.
pub const OURS_FILE: &str = "ours.toml";

const SETTINGS_HEADER: &str = "# Play settings: written by the admin console (Server -> Play settings). One upstream key per line,\n\
# quoted with its section (\"rates.monster_exp\" = 2.0). They win over flyff.toml; an environment variable\n\
# FLYFF__SECTION__KEY wins over them. Edit by hand only with the server stopped.\n";

const OURS_HEADER: &str = "# Our own switches (the ours- crates), by section. Written by the admin console (Server -> Play\n\
# settings) or by hand with the server stopped.\n";

/// The keys of `settings.toml`, sorted.
pub type Settings = BTreeMap<String, toml::Value>;

/// Why a settings file could not be used.
#[derive(Debug, PartialEq)]
pub struct SettingsError(pub String);

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SettingsError {}

fn read_table(path: &Path) -> Result<Option<toml::Table>, SettingsError> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(SettingsError(format!("{}: {e}", path.display()))),
    };
    toml::from_str::<toml::Table>(&text)
        .map(Some)
        .map_err(|e| SettingsError(format!("{}: {e}", path.display())))
}

/// Writes `text` next to `path` and renames it over `path`, so a crash never leaves half a file.
fn write_atomic(path: &Path, text: &str) -> Result<(), SettingsError> {
    let tmp: PathBuf = path.with_extension("toml.tmp");
    fs::write(&tmp, text).map_err(|e| SettingsError(format!("{}: {e}", tmp.display())))?;
    fs::rename(&tmp, path).map_err(|e| SettingsError(format!("{}: {e}", path.display())))
}

/// `<home>/settings.toml` (empty when the file is missing). A nested table in it is refused: every key is one
/// quoted dotted name.
pub fn read_settings(home: &Path) -> Result<Settings, SettingsError> {
    let path = home.join(SETTINGS_FILE);
    let Some(table) = read_table(&path)? else {
        return Ok(Settings::new());
    };
    let mut out = Settings::new();
    for (k, v) in table {
        if v.is_table() || !k.contains('.') {
            return Err(SettingsError(format!(
                "{}: \"{k}\" is not a quoted \"section.key\" line",
                path.display()
            )));
        }
        out.insert(k, v);
    }
    Ok(out)
}

/// Writes `<home>/settings.toml` (removes it when `settings` is empty).
pub fn write_settings(home: &Path, settings: &Settings) -> Result<(), SettingsError> {
    let path = home.join(SETTINGS_FILE);
    if settings.is_empty() {
        return match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(SettingsError(format!("{}: {e}", path.display()))),
        };
    }
    let table: toml::Table = settings
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let body = toml::to_string(&table).map_err(|e| SettingsError(e.to_string()))?;
    write_atomic(&path, &format!("{SETTINGS_HEADER}\n{body}"))
}

/// `FLYFF__SECTION__KEY` of an upstream key (`rates.monster_exp` -> `FLYFF__RATES__MONSTER_EXP`; deeper keys join
/// with `__` too).
pub fn env_name(key: &str) -> String {
    format!("FLYFF__{}", key.replace('.', "__").to_ascii_uppercase())
}

/// Whether the playerbots are on: `[bots] on = true` in `<home>/ours.toml`. The one check for all who need to know
/// ([`start_overrides`], and the bots' host in `ours-bots`).
///
/// A missing file, section or key is off. An error is off too, and says why: nobody refuses the start over it.
pub fn bots_on(home: &Path) -> Result<bool, SettingsError> {
    let table = read_ours(home)?;
    let Some(section) = table.get("bots") else {
        return Ok(false);
    };
    let Some(section) = section.as_table() else {
        return Err(SettingsError(format!(
            "bots = {section} in ours.toml is not a section"
        )));
    };
    match section.get("on") {
        None => Ok(false),
        Some(toml::Value::Boolean(on)) => Ok(*on),
        Some(v) => Err(SettingsError(format!("[bots] on = {v}: not true or false"))),
    }
}

/// The upstream key that the playerbots need: without it `/ExpUpStop`, which holds a bot at its level, does nothing.
const EXP_STOP: &str = "features.exp_stop";

/// The overrides `runtime::start` adds for `home`: every key of `settings.toml` that the environment does not set.
/// Missing file: none. A broken file: an error naming it (the start stops, as for a broken `flyff.toml`).
///
/// With the playerbots on ([`bots_on`]) `features.exp_stop` is on too, whatever the environment and `settings.toml`
/// say. With them off nothing is added.
pub fn start_overrides(
    home: &Path,
    env: &[(String, String)],
) -> Result<Vec<(String, toml::Value)>, SettingsError> {
    let settings = read_settings(home)?;
    let mut overrides: Vec<(String, toml::Value)> = settings
        .into_iter()
        .filter(|(k, _)| {
            let name = env_name(k);
            !env.iter().any(|(e, _)| e.eq_ignore_ascii_case(&name))
        })
        .collect();
    // why a broken switch is off is said by the bots' host: nothing is logged yet at this point of the start
    if bots_on(home).unwrap_or(false) {
        overrides.retain(|(k, _)| k != EXP_STOP);
        overrides.push((EXP_STOP.to_owned(), toml::Value::Boolean(true)));
    }
    Ok(overrides)
}

/// Applies a change: `set` keys get their values, `unset` keys are removed.
pub fn apply(settings: &mut Settings, set: &Settings, unset: &[String]) {
    for k in unset {
        settings.remove(k);
    }
    for (k, v) in set {
        settings.insert(k.clone(), v.clone());
    }
}

/// `<home>/ours.toml` as a table (empty when missing).
pub fn read_ours(home: &Path) -> Result<toml::Table, SettingsError> {
    Ok(read_table(&home.join(OURS_FILE))?.unwrap_or_default())
}

/// Writes `<home>/ours.toml`.
pub fn write_ours(home: &Path, table: &toml::Table) -> Result<(), SettingsError> {
    let body = toml::to_string(table).map_err(|e| SettingsError(e.to_string()))?;
    write_atomic(&home.join(OURS_FILE), &format!("{OURS_HEADER}\n{body}"))
}

/// Sets `section.key` in an `ours.toml` table (`None` removes it, and the section when it becomes empty).
pub fn set_ours(
    table: &mut toml::Table,
    dotted: &str,
    value: Option<toml::Value>,
) -> Result<(), SettingsError> {
    let Some((section, key)) = dotted.split_once('.') else {
        return Err(SettingsError(format!(
            "\"{dotted}\" is not \"section.key\""
        )));
    };
    match value {
        Some(v) => {
            let sec = table
                .entry(section.to_owned())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            let Some(sec) = sec.as_table_mut() else {
                return Err(SettingsError(format!(
                    "[{section}] in ours.toml is not a table"
                )));
            };
            sec.insert(key.to_owned(), v);
        }
        None => {
            if let Some(sec) = table.get_mut(section).and_then(toml::Value::as_table_mut) {
                sec.remove(key);
                if sec.is_empty() {
                    table.remove(section);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn v(x: i64) -> toml::Value {
        toml::Value::Integer(x)
    }

    #[test]
    fn missing_file_is_empty_and_gives_no_overrides() {
        let home = tempfile::tempdir().unwrap();
        assert!(read_settings(home.path()).unwrap().is_empty());
        assert!(start_overrides(home.path(), &[]).unwrap().is_empty());
    }

    #[test]
    fn round_trip_with_header() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Settings::new();
        s.insert("rates.monster_exp".into(), toml::Value::Float(2.0));
        s.insert("features.no_quake".into(), toml::Value::Boolean(false));
        write_settings(home.path(), &s).unwrap();
        let text = fs::read_to_string(home.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.starts_with("# Play settings"));
        assert!(text.contains("\"rates.monster_exp\" = 2.0"), "{text}");
        assert_eq!(read_settings(home.path()).unwrap(), s);
    }

    #[test]
    fn empty_settings_remove_the_file() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Settings::new();
        s.insert("rates.monster_exp".into(), v(3));
        write_settings(home.path(), &s).unwrap();
        write_settings(home.path(), &Settings::new()).unwrap();
        assert!(!home.path().join(SETTINGS_FILE).exists());
    }

    #[test]
    fn the_environment_wins() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Settings::new();
        s.insert("rates.monster_exp".into(), v(3));
        s.insert("rates.drop".into(), v(2));
        write_settings(home.path(), &s).unwrap();
        let env = vec![("FLYFF__RATES__MONSTER_EXP".to_owned(), "5".to_owned())];
        let o = start_overrides(home.path(), &env).unwrap();
        assert_eq!(o, vec![("rates.drop".to_owned(), v(2))]);
    }

    /// `features.exp_stop` as `start_overrides` gives it, with these files in the home.
    fn exp_stop(ours: Option<&str>, settings: &str, env: &[(String, String)]) -> Vec<toml::Value> {
        let home = tempfile::tempdir().unwrap();
        if let Some(text) = ours {
            fs::write(home.path().join(OURS_FILE), text).unwrap();
        }
        fs::write(home.path().join(SETTINGS_FILE), settings).unwrap();
        let mut all = start_overrides(home.path(), env).unwrap();
        // the other key of `settings.toml` is there in any case
        assert_eq!(all.iter().filter(|(k, _)| k == "rates.drop").count(), 1);
        all.retain(|(k, _)| k != "rates.drop");
        assert!(all.iter().all(|(k, _)| k == EXP_STOP), "{all:?}");
        all.into_iter().map(|(_, v)| v).collect()
    }

    #[test]
    fn the_exp_stop_is_on_with_the_bots_and_as_configured_without() {
        let (yes, no) = (toml::Value::Boolean(true), toml::Value::Boolean(false));
        let env = |v: &str| vec![("FLYFF__FEATURES__EXP_STOP".to_owned(), v.to_owned())];
        let nothing = "\"rates.drop\" = 2\n";
        let off = "\"rates.drop\" = 2\n\"features.exp_stop\" = false\n";
        let on = "\"rates.drop\" = 2\n\"features.exp_stop\" = true\n";

        // bots on: on, once, over whatever says otherwise
        for settings in [nothing, off, on] {
            for env in [vec![], env("false"), env("true")] {
                assert_eq!(
                    exp_stop(Some("[bots]\non = true\n"), settings, &env),
                    std::slice::from_ref(&yes),
                    "{settings} {env:?}"
                );
            }
        }
        // off, missing or broken: as configured, on or off
        for ours in [
            None,
            Some("[base]\ncheck = \"off\"\n"),
            Some("[bots]\non = false\n"),
            Some("[bots]\ncount = 5\n"),
            Some("[bots]\non = \"true\"\n"),
            Some("bots = true\n"),
            Some("[bots\n"),
        ] {
            assert_eq!(exp_stop(ours, nothing, &[]), [], "{ours:?}");
            assert_eq!(
                exp_stop(ours, off, &[]),
                std::slice::from_ref(&no),
                "{ours:?}"
            );
            assert_eq!(
                exp_stop(ours, on, &[]),
                std::slice::from_ref(&yes),
                "{ours:?}"
            );
            // the environment has the word: nothing here
            assert_eq!(exp_stop(ours, on, &env("false")), [], "{ours:?}");
        }
    }

    #[test]
    fn a_broken_bot_switch_is_off_and_says_why() {
        let home = tempfile::tempdir().unwrap();
        let with = |text: &str| {
            fs::write(home.path().join(OURS_FILE), text).unwrap();
            bots_on(home.path())
        };
        assert_eq!(bots_on(home.path()), Ok(false));
        assert_eq!(with("[bots]\non = true\n"), Ok(true));
        assert_eq!(with("[bots]\non = false\n"), Ok(false));
        assert_eq!(with("[bots]\ncount = 5\n"), Ok(false));
        assert!(with("[bots]\non = 1\n").unwrap_err().0.contains("on = 1"));
        assert!(with("bots = true\n").unwrap_err().0.contains("section"));
        assert!(with("[bots\n").unwrap_err().0.contains(OURS_FILE));
    }

    #[test]
    fn a_section_table_is_refused() {
        let home = tempfile::tempdir().unwrap();
        fs::write(
            home.path().join(SETTINGS_FILE),
            "[rates]\nmonster_exp = 2.0\n",
        )
        .unwrap();
        let e = read_settings(home.path()).unwrap_err();
        assert!(e.0.contains("quoted"), "{e}");
    }

    #[test]
    fn broken_toml_is_an_error_naming_the_file() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(SETTINGS_FILE), "\"rates.x\" = \n").unwrap();
        assert!(
            start_overrides(home.path(), &[])
                .unwrap_err()
                .0
                .contains(SETTINGS_FILE)
        );
    }

    #[test]
    fn apply_sets_and_unsets() {
        let mut s = Settings::new();
        s.insert("a.b".into(), v(1));
        s.insert("a.c".into(), v(2));
        let mut set = Settings::new();
        set.insert("a.d".into(), v(4));
        apply(&mut s, &set, &["a.b".to_owned()]);
        assert_eq!(s.keys().collect::<Vec<_>>(), vec!["a.c", "a.d"]);
    }

    #[test]
    fn ours_set_and_unset_keep_the_file_tidy() {
        let home = tempfile::tempdir().unwrap();
        let mut t = read_ours(home.path()).unwrap();
        set_ours(
            &mut t,
            "base.check",
            Some(toml::Value::String("off".into())),
        )
        .unwrap();
        write_ours(home.path(), &t).unwrap();
        let text = fs::read_to_string(home.path().join(OURS_FILE)).unwrap();
        assert!(
            text.contains("[base]") && text.contains("check = \"off\""),
            "{text}"
        );
        let mut t = read_ours(home.path()).unwrap();
        set_ours(&mut t, "base.check", None).unwrap();
        assert!(t.is_empty());
        assert!(set_ours(&mut t, "nodot", None).is_err());
    }

    #[test]
    fn env_names() {
        assert_eq!(env_name("rates.monster_exp"), "FLYFF__RATES__MONSTER_EXP");
        assert_eq!(env_name("net.tls.cert"), "FLYFF__NET__TLS__CERT");
    }
}
