//! The switch and its settings: `[bots]` in `<home>/ours.toml`, off by default (#164).

use super::gate::Rules;
use crate::types::{Class, Finery, Shares};
use ours_settings::read_ours;
use std::path::Path;

/// The most bots `count` may ask for.
pub const MAX_COUNT: u32 = 1000;

/// The highest level a bot may start at.
pub const MAX_SPREAD: u32 = 120;

/// The most levels `level_band` may ask for.
pub const MAX_BAND: u32 = 120;

/// The biggest share of a class.
pub const MAX_SHARE: u32 = 100;

/// The most metres `active_radius` may ask for.
pub const MAX_RADIUS: u32 = 100_000;

/// The longest `logout_after_s`: a day.
pub const MAX_STAY_S: u32 = 86_400;

/// The setting that removes all bots: not one for the admin panel.
pub const RESET: &str = "reset";

/// The chances of a costume, from the lowest levels to the highest: none may be above a later one, else a bot would be promised a
/// costume and lose the chance again by growing.
const COSTUMES: [&str; 4] = [
    "costumes_low",
    "costumes_from",
    "costumes_to",
    "costumes_high",
];

/// A share of a hundred bots.
const PERCENT: Takes = Takes::Whole(0, 100);

/// How the names of the shares begin.
const SHARE: &str = "share_";

/// When a changed setting counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies {
    /// At once, when the admin panel changes it; else at the next start.
    Now,
    /// At the next start, for all bots.
    Restart,
    /// At the next start, for new bots and for those that have never been in the game.
    NewBots,
}

impl Applies {
    /// Its name in the admin panel's answers.
    pub fn key(self) -> &'static str {
        match self {
            Self::Now => "now",
            Self::Restart => "restart",
            Self::NewBots => "new_bots",
        }
    }
}

/// What a setting takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// `true` or `false`.
    Switch,
    /// A whole number from the first to the second.
    Whole(u32, u32),
    /// Any number from 0 to this.
    UpTo(u32),
}

impl std::fmt::Display for Takes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Switch => f.write_str("true or false"),
            Self::Whole(least, most) => write!(f, "a whole number from {least} to {most}"),
            Self::UpTo(most) => write!(f, "a number from 0 to {most}"),
        }
    }
}

/// One setting of `[bots]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Its key.
    pub key: String,
    /// What it takes.
    pub takes: Takes,
    /// When a change counts.
    pub applies: Applies,
}

/// Every setting, the shares of the classes last.
pub fn fields() -> Vec<Field> {
    use Applies::{NewBots, Now, Restart};
    let field = |key: &str, takes, applies| Field {
        key: key.to_owned(),
        takes,
        applies,
    };
    let mut all = vec![
        field("on", Takes::Switch, Restart),
        field("count", Takes::Whole(1, MAX_COUNT), Restart),
        field("max_online", Takes::Whole(0, MAX_COUNT), Now),
        field("active_radius", Takes::UpTo(MAX_RADIUS), Now),
        field("logout_after_s", Takes::Whole(0, MAX_STAY_S), Now),
        field("level_lowest", Takes::Whole(1, MAX_SPREAD), NewBots),
        field("level_spread", Takes::Whole(1, MAX_SPREAD), NewBots),
        field("level_band", Takes::Whole(0, MAX_BAND), Restart),
        field("costumes", Takes::Switch, Now),
        field("costumes_low", PERCENT, Now),
        field("costumes_from", PERCENT, Now),
        field("costumes_to", PERCENT, Now),
        field("costumes_high", PERCENT, Now),
        field("upgrades", Takes::Switch, Now),
        field("maxed", PERCENT, Now),
        field(RESET, Takes::Switch, Restart),
    ];
    let share = |c: Class| {
        field(
            &format!("{SHARE}{}", c.key()),
            Takes::Whole(0, MAX_SHARE),
            NewBots,
        )
    };
    all.extend(Class::ALL.map(share));
    all
}

/// Something wrong in `[bots]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    /// The setting; of several that do not go together one of them.
    pub key: String,
    /// What is wrong with it.
    pub why: String,
}

impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[bots] {}{}", self.key, self.why)
    }
}

/// `[bots]` of `<home>/ours.toml`, read once at the server's start:
///
/// ```toml
/// [bots]
/// on = true             # default false: no bot, no account, no file, no thread
/// count = 20            # 1 to 1000
/// max_online = 0        # 0 to 1000: no more than so many are online at once, those nearest to a player first; 0: no limit
/// active_radius = 300   # metres: a bot is online while a real player is this near to its place; 0: always
/// logout_after_s = 60   # how long it stays when nobody is near any more
///
/// # For new bots, and for those that have never been in the game. Any other keeps its class and level:
/// level_lowest = 1      # 1 to 120: start levels are spread evenly from this ... (from 60 on with the second job, from 70 on
///                       # with a finished set)
/// level_spread = 14     # 1 to 120: ... to this
/// share_blade = 12      # 0 to 100: how many bots are of a class, out of the sum of all nine; 0: none
/// share_knight = 12
/// share_ranger = 12
/// share_jester = 12
/// share_psykeeper = 12
/// share_elementor = 12
/// share_billposter = 12
/// share_ringmaster = 8
/// share_full_assist = 4 # becomes a Ringmaster too, but all for its buffs
///
/// # Costumes. They only show. Who has one keeps it, also when these go down:
/// costumes = true       # false: nobody gets one any more
/// costumes_low = 3      # 0 to 100: so many of a hundred bots below level 30 wear one. No number may be above a later one
/// costumes_from = 5     # of those of level 30 ...
/// costumes_to = 20      # ... rising evenly to this at level 69
/// costumes_high = 80    # from level 70 on
///
/// # The finished sets that bots with a second job have from level 70 on. When these change, the bots change their gear:
/// upgrades = true       # false: the same sets without upgrades, elements and cards
/// maxed = 5             # 0 to 100: so many of a hundred bots of level 120 have everything as high as it goes
///
/// # For all bots:
/// level_band = 3        # 0 to 120: a bot stops growing this many levels above its home level; 0: it never stops
/// reset = false         # true: remove all bot characters at the next start and make new ones, once. It may stay true:
///                       # nothing more is removed. For another reset start the server once with false, then with true.
///                       # (That it was done is noted in the home's playerbots.reset. Where that file is lost, or the home
///                       # is copied without it, a true that is still here removes all bots once more)
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The bots run.
    pub on: bool,
    /// How many there are.
    pub count: u32,
    /// No more than so many are online at once; 0: no limit.
    pub max_online: u32,
    /// A bot is online while a real player is within this many metres of its place; 0: every bot always is.
    pub active_radius: f32,
    /// How long a bot stays when nobody is near any more, in seconds.
    pub logout_after_s: u32,
    /// New bots start at levels spread evenly from this ...
    pub level_lowest: u32,
    /// ... to this.
    pub level_spread: u32,
    /// A bot gains no EXP from this many levels above its home level on; 0: no limit.
    pub level_band: u32,
    /// Remove all bot characters at the start, unless that was done already ([`crate::roster::reset`]). `None`: the setting
    /// is neither true nor false. That removes nothing, and does not take back a reset either: else correcting a mistyped
    /// `true` would remove all bots a second time.
    pub reset: Option<bool>,
    /// How many bots there are of each class; never all 0.
    pub shares: Shares,
    /// Costumes and upgraded sets.
    pub finery: Finery,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            on: false,
            count: 20,
            max_online: 0,
            active_radius: 300.0,
            logout_after_s: 60,
            level_lowest: 1,
            level_spread: 14, // as the first version's bots (`roster::levels::TOP_LEVEL`)
            level_band: 3,
            reset: Some(false),
            shares: Shares::default(),
            finery: Finery::default(),
        }
    }
}

impl Config {
    /// Reads `[bots]` from `<home>/ours.toml`. What is missing has its default; so has what is wrong, with a warning
    /// for each. Never a refused start.
    pub fn read(home: &Path) -> (Self, Vec<String>) {
        let (c, wrong) = match read_ours(home) {
            Ok(table) => match table.get("bots") {
                None => return (Self::default(), Vec::new()),
                Some(toml::Value::Table(section)) => Self::of(section),
                Some(other) => {
                    let why = format!("bots = {other} in ours.toml is not a section");
                    return (
                        Self::default(),
                        vec![format!("{why}; the playerbots are off")],
                    );
                }
            },
            Err(why) => {
                return (
                    Self::default(),
                    vec![format!("{why}; the playerbots are off")],
                );
            }
        };
        (c, wrong.iter().map(Wrong::to_string).collect())
    }

    /// Who is online by these settings.
    pub fn rules(&self) -> Rules {
        Rules {
            radius: self.active_radius,
            stay: u64::from(self.logout_after_s) * flyff_common::Tick::PER_SECOND,
            most: self.max_online,
        }
    }

    /// The settings of the section `[bots]`, and all that is wrong in it.
    pub fn of(section: &toml::Table) -> (Self, Vec<Wrong>) {
        let mut c = Self::default();
        let mut wrong = Vec::new();
        let fields = fields();
        for key in section.keys() {
            if !fields.iter().any(|f| f.key == *key) {
                wrong.push(Wrong {
                    key: key.clone(),
                    why: ": there is no such setting; ignored".to_owned(),
                });
            }
        }
        for Field { key, takes, .. } in fields {
            let Some(v) = section.get(&key) else {
                continue;
            };
            if c.set(&key, takes, v) {
                continue;
            }
            if key == RESET {
                c.reset = None;
            }
            let using = c
                .value(&key)
                .map_or("neither".to_owned(), |v| v.to_string());
            let why = format!(" = {v}: not {takes}; using {using}");
            wrong.push(Wrong { key, why });
        }
        if c.level_lowest > c.level_spread {
            wrong.push(Wrong {
                key: "level_lowest".to_owned(),
                why: format!(
                    " = {}: above level_spread; using {}",
                    c.level_lowest, c.level_spread
                ),
            });
            c.level_lowest = c.level_spread;
        }
        wrong.extend(c.finery_in_order());
        if c.shares.total() == 0 {
            c.shares = Shares::default();
            wrong.push(Wrong {
                key: SHARE.to_owned(),
                why: ": every share is 0: no class is left; using the defaults".to_owned(),
            });
        }
        (c, wrong)
    }

    /// Lowers each chance of a costume that is above a later one to the lowest of those, and says so.
    fn finery_in_order(&mut self) -> Vec<Wrong> {
        let f = &mut self.finery;
        let chances = [
            &mut f.costumes_low,
            &mut f.costumes_from,
            &mut f.costumes_to,
            &mut f.costumes_high,
        ];
        let mut wrong = Vec::new();
        let mut least = (u32::MAX, "");
        for (chance, key) in chances.into_iter().zip(COSTUMES).rev() {
            if *chance > least.0 {
                let why = format!(" = {chance}: above {}; using {}", least.1, least.0);
                wrong.push(Wrong {
                    key: key.to_owned(),
                    why,
                });
                *chance = least.0;
            } else {
                least = (*chance, key);
            }
        }
        wrong.reverse();
        wrong
    }

    /// Takes over a value if it is one that the setting takes.
    fn set(&mut self, key: &str, takes: Takes, v: &toml::Value) -> bool {
        match takes {
            Takes::Switch => {
                let Some(b) = v.as_bool() else {
                    return false;
                };
                match key {
                    "on" => self.on = b,
                    "costumes" => self.finery.costumes = b,
                    "upgrades" => self.finery.upgrades = b,
                    // it removes all bots: only ever by its own name
                    RESET => self.reset = Some(b),
                    _ => return false,
                }
            }
            Takes::UpTo(most) => {
                let metres = v.as_float().or_else(|| v.as_integer().map(|n| n as f64));
                let Some(m) = metres.filter(|m| (0.0..=f64::from(most)).contains(m)) else {
                    return false;
                };
                self.active_radius = m as f32;
            }
            Takes::Whole(least, most) => {
                let n = v.as_integer().and_then(|n| u32::try_from(n).ok());
                let Some(n) = n.filter(|n| (least..=most).contains(n)) else {
                    return false;
                };
                match key {
                    "count" => self.count = n,
                    "max_online" => self.max_online = n,
                    "logout_after_s" => self.logout_after_s = n,
                    "level_lowest" => self.level_lowest = n,
                    "level_spread" => self.level_spread = n,
                    "level_band" => self.level_band = n,
                    "costumes_low" => self.finery.costumes_low = n,
                    "costumes_from" => self.finery.costumes_from = n,
                    "costumes_to" => self.finery.costumes_to = n,
                    "costumes_high" => self.finery.costumes_high = n,
                    "maxed" => self.finery.maxed = n,
                    _ => match class_of(key) {
                        Some(class) => self.shares.set(class, n),
                        None => return false,
                    },
                }
            }
        }
        true
    }

    /// The value of a setting. `None`: there is no such one, or [`Config::reset`] is neither.
    pub fn value(&self, key: &str) -> Option<toml::Value> {
        let whole = |n: u32| Some(toml::Value::Integer(i64::from(n)));
        match key {
            "on" => Some(toml::Value::Boolean(self.on)),
            RESET => self.reset.map(toml::Value::Boolean),
            "count" => whole(self.count),
            "max_online" => whole(self.max_online),
            "active_radius" => Some(toml::Value::Float(f64::from(self.active_radius))),
            "logout_after_s" => whole(self.logout_after_s),
            "level_lowest" => whole(self.level_lowest),
            "level_spread" => whole(self.level_spread),
            "level_band" => whole(self.level_band),
            "costumes" => Some(toml::Value::Boolean(self.finery.costumes)),
            "costumes_low" => whole(self.finery.costumes_low),
            "costumes_from" => whole(self.finery.costumes_from),
            "costumes_to" => whole(self.finery.costumes_to),
            "costumes_high" => whole(self.finery.costumes_high),
            "upgrades" => Some(toml::Value::Boolean(self.finery.upgrades)),
            "maxed" => whole(self.finery.maxed),
            _ => class_of(key).and_then(|c| whole(self.shares.of(c))),
        }
    }

    /// Whether the admin panel may write `after` in the place of the section `before`, when it changes the settings `changed`.
    /// An error names what is wrong with them; what was wrong before and is not touched does not count.
    pub fn check(
        before: &toml::Table,
        after: &toml::Table,
        changed: &[&str],
    ) -> Result<(), String> {
        let old = Self::of(before).1;
        let is_share = |k: &str| k.starts_with(SHARE);
        let touched = |w: &Wrong| {
            changed.contains(&w.key.as_str())
                || w.key == SHARE && changed.iter().any(|k| is_share(k))
                || !old.contains(w)
        };
        let wrong = Self::of(after).1;
        let all: Vec<String> = wrong
            .iter()
            .filter(|w| touched(w))
            .map(|w| {
                // (nothing is used instead: it is not written)
                let text = w.to_string();
                text.split(';').next().unwrap_or(&text).to_owned()
            })
            .collect();
        if all.is_empty() {
            Ok(())
        } else {
            Err(all.join("; "))
        }
    }
}

fn class_of(key: &str) -> Option<Class> {
    let class = key.strip_prefix(SHARE)?;
    Class::ALL.into_iter().find(|c| c.key() == class)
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
            max_online: 0,
            active_radius: 300.0,
            logout_after_s: 60,
            level_lowest: 1,
            level_spread: 14,
            level_band: 3,
            reset: Some(false),
            shares: Shares::default(),
            finery: Finery::default(),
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
            "[bots]\non = true\ncount = 600\nmax_online = 40\nactive_radius = 0\nlogout_after_s = 5\nlevel_lowest = 20\nlevel_spread = 60\n\
             level_band = 0\nreset = true\nshare_blade = 0\nshare_full_assist = 100\ncostumes = false\ncostumes_low = 1\n\
             costumes_from = 2\ncostumes_to = 30\ncostumes_high = 40\nupgrades = false\nmaxed = 100\n",
        );
        let mut shares = Shares::default();
        shares.set(Class::Blade, 0);
        shares.set(Class::FullAssist, 100);
        let expected = Config {
            on: true,
            count: 600,
            max_online: 40,
            active_radius: 0.0,
            logout_after_s: 5,
            level_lowest: 20,
            level_spread: 60,
            level_band: 0,
            reset: Some(true),
            shares,
            finery: Finery {
                costumes: false,
                costumes_low: 1,
                costumes_from: 2,
                costumes_to: 30,
                costumes_high: 40,
                upgrades: false,
                maxed: 100,
            },
        };
        assert_eq!((c, warnings), (expected, vec![]));
        assert_eq!(read("[bots]\nactive_radius = 62.5\n").0.active_radius, 62.5);
        // the other ends of the ranges
        let (c, warnings) = read("[bots]\nlevel_spread = 1\nlevel_band = 120\n");
        assert_eq!((c.level_spread, c.level_band, warnings), (1, 120, vec![]));
        let (c, warnings) = read("[bots]\nlevel_lowest = 120\nlevel_spread = 120\n");
        assert_eq!(
            (c.level_lowest, c.level_spread, warnings),
            (120, 120, vec![])
        );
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

    /// It changes nothing: a mistyped `reset` is no reset.
    #[test]
    fn an_unknown_key_warns_and_is_ignored() {
        for key in ["Reset", "rest", "share_mage", "share_", "blade"] {
            let (c, warnings) = read(&format!("[bots]\non = true\n{key} = true\n"));
            let on = Config {
                on: true,
                ..Config::default()
            };
            assert_eq!(c, on, "{key}");
            assert!(
                warnings.len() == 1 && warnings[0].contains(&format!("[bots] {key}:")),
                "{key}: {warnings:?}"
            );
        }
    }

    #[test]
    fn a_wrong_value_warns_and_has_its_default() {
        for (key, values) in [
            ("count", &["0", "-1", "1001", "2.5", "\"20\""][..]),
            ("active_radius", &["-1", "-0.5", "nan", "inf", "\"far\""]),
            ("max_online", &["-1", "1001", "true"]),
            ("logout_after_s", &["-1", "1.5", "true", "86401"]),
            // (15: above the highest level, which is 14)
            ("level_lowest", &["0", "121", "1.5"]),
            ("level_spread", &["0", "-1", "121", "2.5", "\"60\""]),
            ("level_band", &["-1", "121", "0.5", "false"]),
            ("reset", &["1", "\"true\""]),
            ("costumes", &["1", "\"on\""]),
            ("upgrades", &["0", "\"off\""]),
            ("costumes_low", &["-1", "101", "2.5"]),
            ("costumes_high", &["-1", "101", "true"]),
            ("maxed", &["-1", "101", "0.5"]),
            ("share_ringmaster", &["-1", "101", "0.5", "\"many\""]),
        ] {
            for v in values {
                let (c, warnings) = read(&format!("[bots]\non = true\n{key} = {v}\n"));
                let on = Config {
                    on: true,
                    // this one is told from a real false
                    reset: (key != "reset").then_some(false),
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

    #[test]
    fn the_lowest_level_is_not_above_the_highest() {
        let (c, warnings) = read("[bots]\nlevel_lowest = 30\nlevel_spread = 20\n");
        assert_eq!(
            (c.level_lowest, c.level_spread, warnings.len()),
            (20, 20, 1)
        );
        let (c, warnings) = read("[bots]\nlevel_lowest = 20\nlevel_spread = 20\n");
        assert_eq!((c.level_lowest, warnings), (20, vec![]));
    }

    /// A bot keeps its luck, so with a chance that falls it would lose by growing what it was promised.
    #[test]
    fn the_chances_of_a_costume_never_fall_with_the_level() {
        let chances = |text: &str| {
            let (c, warnings) = read(&format!("[bots]\n{text}"));
            let f = c.finery;
            assert!((1..120).all(|l| f.costume_chance(l) <= f.costume_chance(l + 1)));
            let all = [
                f.costumes_low,
                f.costumes_from,
                f.costumes_to,
                f.costumes_high,
            ];
            (all, warnings)
        };
        let even = "costumes_low = 7\ncostumes_from = 7\ncostumes_to = 7\ncostumes_high = 7\n";
        assert_eq!(chances(even), ([7; 4], vec![]));
        let (all, warnings) = chances("costumes_from = 40\n");
        assert_eq!(all, [3, 20, 20, 80]);
        assert_eq!(
            warnings,
            ["[bots] costumes_from = 40: above costumes_to; using 20"]
        );
        // each is told with the one that is too low for it
        let (all, warnings) = chances("costumes_low = 50\ncostumes_high = 4\n");
        assert_eq!(all, [4; 4]);
        assert_eq!(
            warnings,
            [
                "[bots] costumes_low = 50: above costumes_high; using 4",
                "[bots] costumes_from = 5: above costumes_high; using 4",
                "[bots] costumes_to = 20: above costumes_high; using 4",
            ]
        );
    }

    /// `reset` removes all bots: no other switch, and no unknown one, may turn into it.
    #[test]
    fn no_other_switch_is_a_reset() {
        let switches = fields().into_iter().filter(|f| f.takes == Takes::Switch);
        let mut keys: Vec<String> = switches.map(|f| f.key).filter(|k| k != RESET).collect();
        assert_eq!(keys, ["on", "costumes", "upgrades"]);
        keys.push("new".to_owned());
        for key in keys {
            for b in [true, false] {
                let mut c = Config {
                    reset: None,
                    ..Config::default()
                };
                let known = c.set(&key, Takes::Switch, &toml::Value::Boolean(b));
                assert_eq!((c.reset, known), (None, key != "new"), "{key} = {b}");
            }
        }
    }

    /// What the admin panel shows of a setting is what the bots use.
    #[test]
    fn every_setting_has_a_value_and_takes_it() {
        let c = Config::default();
        for Field { key, takes, .. } in fields() {
            let v = c.value(&key).unwrap();
            let mut other = Config {
                count: 7,
                shares: Shares::default(),
                ..c.clone()
            };
            assert!(other.set(&key, takes, &v), "{key} = {v}");
            assert_eq!(other.value(&key), Some(v));
            let one = match takes {
                Takes::Switch => toml::Value::Boolean(true),
                _ => toml::Value::Integer(1),
            };
            assert!(other.set(&key, takes, &one), "{key} = {one}");
            let now = other.value(&key).unwrap();
            assert!(now == one || now == toml::Value::Float(1.0), "{key}: {now}");
        }
        assert_eq!(c.value("share_mage"), None);
    }

    #[test]
    fn the_panel_may_not_write_what_is_wrong() {
        let table = |text: &str| toml::from_str::<toml::Table>(text).unwrap();
        let before = table("old = 1\nlevel_band = 500\nlevel_spread = 30\n");
        let check = |more: &str, changed: &[&str]| {
            let mut after = before.clone();
            after.extend(table(more));
            Config::check(&before, &after, changed)
        };
        // what was wrong before does not stand in the way
        assert_eq!(check("count = 50", &["count"]), Ok(()));
        let why = check("count = 5000", &["count"]).unwrap_err();
        assert_eq!(
            why,
            "[bots] count = 5000: not a whole number from 1 to 1000"
        );
        // unless it is written again
        assert!(check("level_band = 500", &["level_band"]).is_err());
        assert!(check("level_lowest = 31", &["level_lowest"]).is_err());
        assert_eq!(check("level_lowest = 30", &["level_lowest"]), Ok(()));
        let both = check(
            "level_lowest = 40\nlevel_spread = 50",
            &["level_lowest", "level_spread"],
        );
        assert_eq!(both, Ok(()));
        let none: String = Class::ALL
            .map(|c| format!("share_{} = 0\n", c.key()))
            .concat();
        assert!(
            check(&none, &["share_blade"])
                .unwrap_err()
                .contains("share")
        );
        assert!(check("share_mage = 1", &["share_mage"]).is_err());
        assert_eq!(
            check("costumes_to = 81", &["costumes_to"]).unwrap_err(),
            "[bots] costumes_to = 81: above costumes_high"
        );
        let both = check(
            "costumes_to = 81\ncostumes_high = 90",
            &["costumes_to", "costumes_high"],
        );
        assert_eq!(both, Ok(()));
        // the one that is changed need not be the one that is told
        assert!(check("costumes_high = 10", &["costumes_high"]).is_err());
    }
}
