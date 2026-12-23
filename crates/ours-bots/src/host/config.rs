//! The switch and its settings: `[bots]` in `<home>/ours.toml`, off by default (#164).

use ours_settings::{bots_on, read_ours};
use std::path::Path;

/// The most bots `count` may ask for.
pub const MAX_COUNT: u32 = 1000;

/// `[bots]` of `<home>/ours.toml`, read once at the server's start:
///
/// ```toml
/// [bots]
/// on = true             # default false: no bot, no account, no file, no thread
/// count = 20            # 1 to 1000
/// active_radius = 300   # metres: a bot is online while a real player is this near to its place; 0: always
/// logout_after_s = 60   # how long it stays when nobody is near any more
/// ```
///
/// With the bots on the server also runs with `features.exp_stop` on ([`ours_settings::start_overrides`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The bots run.
    pub on: bool,
    /// How many there are.
    pub count: u32,
    /// A bot is online while a real player is within this many metres of its place; 0: every bot always is.
    pub active_radius: f32,
    /// How long a bot stays when nobody is near any more, in seconds.
    pub logout_after_s: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            on: false,
            count: 20,
            active_radius: 300.0,
            logout_after_s: 60,
        }
    }
}

impl Config {
    /// Reads `[bots]` from `<home>/ours.toml`. What is missing has its default; so has what is wrong, with a warning
    /// for each. Never a refused start.
    pub fn read(home: &Path) -> (Self, Vec<String>) {
        let mut c = Self::default();
        let mut warnings = Vec::new();
        match bots_on(home) {
            Ok(on) => c.on = on,
            Err(why) => warnings.push(format!("{why}; the playerbots are off")),
        }
        let table = read_ours(home).unwrap_or_default();
        let Some(section) = table.get("bots").and_then(toml::Value::as_table) else {
            return (c, warnings);
        };
        let mut wrong = |key: &str, v: &toml::Value, range: &str, default: String| {
            warnings.push(format!("[bots] {key} = {v}: not {range}; using {default}"));
        };
        let whole = |v: &toml::Value| v.as_integer().and_then(|n| u32::try_from(n).ok());
        if let Some(v) = section.get("count") {
            match whole(v) {
                Some(n) if (1..=MAX_COUNT).contains(&n) => c.count = n,
                _ => wrong(
                    "count",
                    v,
                    &format!("a whole number from 1 to {MAX_COUNT}"),
                    c.count.to_string(),
                ),
            }
        }
        if let Some(v) = section.get("active_radius") {
            let metres = v.as_float().or_else(|| whole(v).map(f64::from));
            match metres {
                Some(m) if (0.0..=100_000.0).contains(&m) => c.active_radius = m as f32,
                _ => wrong(
                    "active_radius",
                    v,
                    "a number of metres (0: always online)",
                    c.active_radius.to_string(),
                ),
            }
        }
        if let Some(v) = section.get("logout_after_s") {
            match whole(v) {
                Some(s) => c.logout_after_s = s,
                None => wrong(
                    "logout_after_s",
                    v,
                    "a whole number of seconds",
                    c.logout_after_s.to_string(),
                ),
            }
        }
        (c, warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Config, Vec<String>) {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(ours_settings::OURS_FILE), text).unwrap();
        Config::read(home.path())
    }

    #[test]
    fn off_with_the_defaults_unless_switched_on() {
        let default = Config {
            on: false,
            count: 20,
            active_radius: 300.0,
            logout_after_s: 60,
        };
        let home = tempfile::tempdir().unwrap();
        assert_eq!(Config::read(home.path()), (default.clone(), vec![]));
        assert_eq!(read("[base]\ncheck = \"off\"\n"), (default.clone(), vec![]));
        assert_eq!(read("[bots]\non = false\n"), (default.clone(), vec![]));
        let on = Config {
            on: true,
            ..default
        };
        assert_eq!(read("[bots]\non = true\n"), (on, vec![]));
    }

    #[test]
    fn every_setting_is_read() {
        let (c, warnings) =
            read("[bots]\non = true\ncount = 600\nactive_radius = 0\nlogout_after_s = 5\n");
        let expected = Config {
            on: true,
            count: 600,
            active_radius: 0.0,
            logout_after_s: 5,
        };
        assert_eq!((c, warnings), (expected, vec![]));
        assert_eq!(read("[bots]\nactive_radius = 62.5\n").0.active_radius, 62.5);
    }

    #[test]
    fn a_wrong_value_warns_and_has_its_default() {
        for (key, values) in [
            ("count", &["0", "-1", "1001", "2.5", "\"20\""][..]),
            ("active_radius", &["-1", "-0.5", "nan", "inf", "\"far\""]),
            ("logout_after_s", &["-1", "1.5", "true"]),
        ] {
            for v in values {
                let (c, warnings) = read(&format!("[bots]\non = true\n{key} = {v}\n"));
                let on = Config {
                    on: true,
                    ..Config::default()
                };
                assert_eq!(c, on, "{key} = {v}");
                assert!(
                    warnings.len() == 1 && warnings[0].contains(key),
                    "{key} = {v}: {warnings:?}"
                );
            }
        }
        // a wrong switch is off; the rest is read all the same
        let (c, warnings) = read("[bots]\non = \"yes\"\ncount = 7\n");
        assert_eq!((c.on, c.count, warnings.len()), (false, 7, 1));
        for broken in ["bots = true\n", "[bots\n"] {
            let (c, warnings) = read(broken);
            assert_eq!((c, warnings.len()), (Config::default(), 1), "{broken}");
        }
    }
}
