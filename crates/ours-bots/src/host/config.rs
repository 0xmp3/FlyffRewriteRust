//! The switch and its settings: `[bots]` in `<home>/ours.toml`, off by default (#164).

use crate::types::{Class, Shares};
use ours_settings::{bots_on, read_ours};
use std::path::Path;

/// The most bots `count` may ask for.
pub const MAX_COUNT: u32 = 1000;

/// The highest level `level_spread` may ask for.
pub const MAX_SPREAD: u32 = 60;

/// The most levels `level_band` may ask for.
pub const MAX_BAND: u32 = 120;

/// The biggest share of a class.
pub const MAX_SHARE: u32 = 100;

/// `[bots]` of `<home>/ours.toml`, read once at the server's start:
///
/// ```toml
/// [bots]
/// on = true             # default false: no bot, no account, no file, no thread
/// count = 20            # 1 to 1000
/// active_radius = 300   # metres: a bot is online while a real player is this near to its place; 0: always
/// logout_after_s = 60   # how long it stays when nobody is near any more
///
/// # For new bots. A bot that is there already keeps its class, and its level once it has played:
/// level_spread = 14     # 1 to 60: start levels are spread evenly from 1 to this; 1: every bot starts at level 1
/// share_blade = 11      # 0 to 100: how many bots are of a class, out of the sum of all nine; 0: none
/// share_knight = 11
/// share_ranger = 11
/// share_jester = 11
/// share_psykeeper = 11
/// share_elementor = 11
/// share_billposter = 11
/// share_ringmaster = 19
/// share_full_assist = 4
///
/// # These are read and checked, but have NO EFFECT YET (#181). Another value than the default gives a warning:
/// level_band = 3        # 0 to 120: a bot stops growing this many levels above its home level; 0: it never stops
/// reset = false         # true: remove all bot characters at the next start. For now nothing is removed
/// ```
///
/// Until #181 no bot gains EXP from the end of level 14 on, so those that start higher stay at their level; and all of
/// them begin where new characters do, among monsters of the first levels.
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
    /// New bots start at levels spread evenly from 1 to this.
    pub level_spread: u32,
    /// A bot gains no EXP from this many levels above its home level on; 0: no limit. No effect yet.
    pub level_band: u32,
    /// Remove all bot characters at the next start. No effect yet: nothing is removed.
    pub reset: bool,
    /// How many bots there are of each class; never all 0.
    pub shares: Shares,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            on: false,
            count: 20,
            active_radius: 300.0,
            logout_after_s: 60,
            level_spread: 14, // as the first version's bots (`roster::levels::TOP_LEVEL`)
            level_band: 3,
            reset: false,
            shares: Shares::default(),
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
        for (key, value, least, most) in [
            ("level_spread", &mut c.level_spread, 1, MAX_SPREAD),
            ("level_band", &mut c.level_band, 0, MAX_BAND),
        ] {
            if let Some(v) = section.get(key) {
                match whole(v) {
                    Some(n) if (least..=most).contains(&n) => *value = n,
                    _ => wrong(
                        key,
                        v,
                        &format!("a whole number from {least} to {most}"),
                        value.to_string(),
                    ),
                }
            }
        }
        if let Some(v) = section.get("reset") {
            match v.as_bool() {
                Some(reset) => c.reset = reset,
                None => wrong("reset", v, "true or false", c.reset.to_string()),
            }
        }
        for class in Class::ALL {
            let key = format!("share_{}", class.key());
            if let Some(v) = section.get(&key) {
                match whole(v) {
                    Some(n) if n <= MAX_SHARE => c.shares.set(class, n),
                    _ => wrong(
                        &key,
                        v,
                        &format!("a whole number from 0 to {MAX_SHARE}"),
                        c.shares.of(class).to_string(),
                    ),
                }
            }
        }
        if c.shares.total() == 0 {
            c.shares = Shares::default();
            warnings.push("[bots] every share_ is 0: no class is left; using the defaults".into());
        }
        if c.on {
            warnings.extend(c.without_effect());
        }
        (c, warnings)
    }

    /// A warning when settings that do nothing yet have another value than the default (#181 takes them out of here).
    fn without_effect(&self) -> Option<String> {
        let default = Self::default();
        let idle: Vec<&str> = [
            ("level_band", self.level_band != default.level_band),
            ("reset", self.reset != default.reset),
        ]
        .into_iter()
        .filter_map(|(key, changed)| changed.then_some(key))
        .collect();
        (!idle.is_empty()).then(|| {
            format!(
                "[bots] {}: no effect yet in this version of the server",
                idle.join(", ")
            )
        })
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
            level_spread: 14,
            level_band: 3,
            reset: false,
            shares: Shares::default(),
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
        let (c, warnings) = read(
            "[bots]\non = true\ncount = 600\nactive_radius = 0\nlogout_after_s = 5\nlevel_spread = 60\n\
             level_band = 0\nreset = true\nshare_blade = 0\nshare_full_assist = 100\n",
        );
        let mut shares = Shares::default();
        shares.set(Class::Blade, 0);
        shares.set(Class::FullAssist, 100);
        let expected = Config {
            on: true,
            count: 600,
            active_radius: 0.0,
            logout_after_s: 5,
            level_spread: 60,
            level_band: 0,
            reset: true,
            shares,
        };
        assert_eq!(c, expected);
        // only what does nothing yet
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(read("[bots]\nactive_radius = 62.5\n").0.active_radius, 62.5);
        // the other ends of the ranges
        let (c, warnings) = read("[bots]\nlevel_spread = 1\nlevel_band = 120\n");
        assert_eq!((c.level_spread, c.level_band, warnings), (1, 120, vec![]));
    }

    #[test]
    fn a_setting_without_effect_warns_once_it_is_changed() {
        let warning = |keys: &str| {
            let (_, warnings) = read(&format!("[bots]\non = true\n{keys}"));
            warnings.join("|")
        };
        let idle =
            |keys: &str| format!("[bots] {keys}: no effect yet in this version of the server");
        assert_eq!(warning("level_band = 5\n"), idle("level_band"));
        assert_eq!(warning("reset = true\n"), idle("reset"));
        assert_eq!(
            warning("reset = true\nlevel_band = 0\n"),
            idle("level_band, reset")
        );
        // the defaults written down, and what does have an effect
        assert_eq!(warning("level_band = 3\nreset = false\n"), "");
        assert_eq!(warning("level_spread = 60\nshare_blade = 0\n"), "");
        // no bots, no warning
        assert_eq!(read("[bots]\nreset = true\n").1, [""; 0]);
    }

    #[test]
    fn each_class_has_a_key_and_not_all_are_0() {
        let all = |weight: &dyn Fn(usize) -> usize| {
            let lines = Class::ALL.iter().enumerate();
            let lines = lines.map(|(i, c)| format!("share_{} = {}\n", c.key(), weight(i)));
            read(&format!("[bots]\n{}", lines.collect::<String>()))
        };
        let (c, warnings) = all(&|i| i + 1);
        let read = Class::ALL.map(|class| c.shares.of(class));
        assert_eq!((read, warnings), ([1, 2, 3, 4, 5, 6, 7, 8, 9], vec![]));
        let (c, warnings) = all(&|_| 0);
        assert_eq!((c, warnings.len()), (Config::default(), 1), "{warnings:?}");
    }

    #[test]
    fn a_wrong_value_warns_and_has_its_default() {
        for (key, values) in [
            ("count", &["0", "-1", "1001", "2.5", "\"20\""][..]),
            ("active_radius", &["-1", "-0.5", "nan", "inf", "\"far\""]),
            ("logout_after_s", &["-1", "1.5", "true"]),
            ("level_spread", &["0", "-1", "61", "2.5", "\"60\""]),
            ("level_band", &["-1", "121", "0.5", "false"]),
            ("reset", &["1", "\"true\""]),
            ("share_ringmaster", &["-1", "101", "0.5", "\"many\""]),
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
