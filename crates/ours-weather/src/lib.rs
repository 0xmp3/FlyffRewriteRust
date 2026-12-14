//! Ours, not upstream's: the weather source (`Documents\Flyff\notes\weather.md`, plan step 2).
//!
//! VS22's `EnvironmentEffect.txt` is a single `0`, so upstream's weather (the original's `CEnvironment`: a minute job rolls
//! the rain *effect*, the season table decides rain or snow) never shows anything. `<home>/ours.toml`:
//!
//! ```toml
//! [weather]
//! mode = "game"   # default: upstream's roll, untouched
//! mode = "ours"   # our schedule: clear by default, now and then overcast, rain, a storm
//! ```
//!
//! In `"ours"` mode the minute job (`flyff-game` `event::weather::minute`, one `ours:` line) asks [`Shared::minute`]
//! instead of rolling. The schedule is a small chain of weathers, each lasting a random number of minutes:
//!
//! | weather  | minutes | then |
//! | -------- | ------- | ---- |
//! | clear    | 30-80   | overcast |
//! | overcast | 6-15    | clear 45 %, rain 40 %, storm 15 % |
//! | rain     | 8-20    | overcast 50 %, clear 30 %, storm 20 % |
//! | storm    | 4-10    | rain (a storm tails off into rain) |
//! | snow     | 10-25   | clear (only when forced: our snow is not built yet) |
//!
//! So the sky darkens before it rains, and roughly 60 % of the time is clear. The draws come from the caller (the game's
//! `event` random stream: a fixed seed gives a fixed schedule in tests). Each weather goes to the clients through
//! upstream's existing messages (rain / storm: season SUMMER + effect on; snow: WINTER + on; clear / overcast: effect
//! off), so a client without our upgrades still sees the game's own rain; the exact weather (overcast, storm) is served by
//! `GET /api/ours/weather` (`flyff-server/src/ours/weather.rs`).
//!
//! One [`Shared`] per server home: made fresh by [`start`] when the server builds its world (the game thread steps it),
//! looked up by [`for_home`] at every request of the HTTP route (it only reads). A forced weather goes through the game's
//! own admin command (recorded input), never from an HTTP thread.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The values `[weather] mode` accepts; the first is the default.
pub const MODE_NAMES: &[&str] = &["game", "ours"];

/// Where the weather comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Upstream's roll (the default).
    Game,
    /// Our schedule.
    Ours,
}

impl Mode {
    /// `[weather] mode` of `<home>/ours.toml` (a missing file, section or key: `Game`; an unknown value: `Game` with a
    /// warning).
    pub fn read(home: &Path) -> Mode {
        let table = match ours_settings::read_ours(home) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(target: "ours::weather", error = %e.0, "ours.toml unreadable, weather mode \"game\"");
                return Mode::Game;
            }
        };
        let raw = table
            .get("weather")
            .and_then(toml::Value::as_table)
            .and_then(|t| t.get("mode"));
        match raw.map(|v| v.as_str()) {
            None => Mode::Game,
            Some(Some("game")) => Mode::Game,
            Some(Some("ours")) => Mode::Ours,
            Some(_) => {
                tracing::warn!(target: "ours::weather", value = ?raw, "[weather] mode: unknown value, using \"game\"");
                Mode::Game
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Game => "game",
            Mode::Ours => "ours",
        }
    }
}

/// A weather (the client's preset of the same name: `web/src/ours/graphics/weather/state.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Clear,
    Overcast,
    Rain,
    Storm,
    Snow,
}

/// `SEASON_NONE`, `SEASON_SUMMER`, `SEASON_WINTER` (the client draws rain in summer, snow in winter).
const SEASON_NONE: i32 = 0;
const SEASON_SUMMER: i32 = 2;
const SEASON_WINTER: i32 = 4;

impl Preset {
    pub const ALL: [Preset; 5] = [
        Preset::Clear,
        Preset::Overcast,
        Preset::Rain,
        Preset::Storm,
        Preset::Snow,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Clear => "clear",
            Preset::Overcast => "overcast",
            Preset::Rain => "rain",
            Preset::Storm => "storm",
            Preset::Snow => "snow",
        }
    }

    pub fn parse(s: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.name() == s)
    }

    /// The season upstream's messages carry for this weather (`EnvironmentAll.season`).
    pub fn season(self) -> i32 {
        match self {
            Preset::Rain | Preset::Storm => SEASON_SUMMER,
            Preset::Snow => SEASON_WINTER,
            Preset::Clear | Preset::Overcast => SEASON_NONE,
        }
    }

    /// Whether upstream's weather effect is on (`Environment.effect`): something falls.
    pub fn effect(self) -> bool {
        matches!(self, Preset::Rain | Preset::Storm | Preset::Snow)
    }

    /// How long a forced weather lasts, minutes (the admin command; the GM's `/frain` and `/sr` have their own).
    pub fn forced_minutes(self) -> u32 {
        match self {
            Preset::Clear => 30,
            Preset::Overcast => 10,
            Preset::Rain => 15,
            Preset::Storm => 8,
            Preset::Snow => 15,
        }
    }

    /// The index in [`Preset::ALL`] (the admin command's weather kind is the game's `OURS_KIND_BASE` + index).
    pub fn index(self) -> u8 {
        match self {
            Preset::Clear => 0,
            Preset::Overcast => 1,
            Preset::Rain => 2,
            Preset::Storm => 3,
            Preset::Snow => 4,
        }
    }

    /// How long this weather lasts, minutes (inclusive range).
    fn minutes(self) -> (u32, u32) {
        match self {
            Preset::Clear => (30, 80),
            Preset::Overcast => (6, 15),
            Preset::Rain => (8, 20),
            Preset::Storm => (4, 10),
            Preset::Snow => (10, 25),
        }
    }

    /// What may follow, with weights.
    fn next(self) -> &'static [(Preset, u32)] {
        match self {
            Preset::Clear => &[(Preset::Overcast, 1)],
            Preset::Overcast => &[(Preset::Clear, 45), (Preset::Rain, 40), (Preset::Storm, 15)],
            Preset::Rain => &[
                (Preset::Overcast, 50),
                (Preset::Clear, 30),
                (Preset::Storm, 20),
            ],
            Preset::Storm => &[(Preset::Rain, 1)],
            Preset::Snow => &[(Preset::Clear, 1)],
        }
    }
}

/// Minutes of the first clear spell after a start (the schedule's first change comes this many minutes in).
pub const FIRST_CLEAR_MINUTES: u32 = 20;

/// What the routes show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub mode: Mode,
    pub preset: Preset,
    /// Minutes until the schedule moves on (counted by the minute job).
    pub minutes_left: u32,
    /// Grows by one with every change (a client can tell a new weather from the same one).
    pub version: u64,
}

#[derive(Debug)]
struct State {
    mode: Mode,
    preset: Preset,
    left: u32,
    version: u64,
    /// A forced change the game thread has not announced yet.
    pending: bool,
    /// The season the game thread announced last (`swap_announced_season`).
    announced_season: i32,
}

/// The weather of one server.
#[derive(Debug)]
pub struct Shared {
    state: Mutex<State>,
}

impl Shared {
    pub fn new(mode: Mode) -> Shared {
        Shared {
            state: Mutex::new(State {
                mode,
                preset: Preset::Clear,
                left: FIRST_CLEAR_MINUTES,
                version: 0,
                pending: false,
                announced_season: SEASON_NONE,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // a panic while holding it leaves plain values behind: keep going with them
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn mode(&self) -> Mode {
        self.lock().mode
    }

    pub fn snapshot(&self) -> Snapshot {
        let s = self.lock();
        Snapshot {
            mode: s.mode,
            preset: s.preset,
            minutes_left: s.left,
            version: s.version,
        }
    }

    /// The minute job, in `"ours"` mode: `Some(weather)` when the clients must be told (the schedule moved on, or a
    /// forced weather waits to be announced), else `None`. `draw(n)` returns a number in `0..n`.
    pub fn minute(&self, draw: &mut dyn FnMut(u32) -> u32) -> Option<Preset> {
        let mut s = self.lock();
        if s.pending {
            s.pending = false;
            return Some(s.preset);
        }
        if s.left > 1 {
            s.left -= 1;
            return None;
        }
        let next = pick(s.preset.next(), draw);
        let (lo, hi) = next.minutes();
        s.preset = next;
        s.left = lo + draw(hi - lo + 1);
        s.version += 1;
        tracing::info!(target: "ours::weather", weather = next.name(), minutes = s.left, "weather changes");
        Some(next)
    }

    /// Forces a weather for `minutes` (at least 1), announced by the next minute job; the schedule goes on from it
    /// afterwards. For tests: the server forces with [`Shared::set_now`] on the game thread (recorded admin input).
    pub fn force(&self, preset: Preset, minutes: u32) {
        self.set(preset, minutes, true);
    }

    /// Like [`Shared::force`], for a caller on the game thread that announces the weather itself (a GM command, the
    /// admin command).
    pub fn set_now(&self, preset: Preset, minutes: u32) {
        self.set(preset, minutes, false);
    }

    /// The season the clients hold: the one the game thread announced last (0 at start).
    pub fn announced_season(&self) -> i32 {
        self.lock().announced_season
    }

    /// The season the game thread announced last (0 at start); stores `season` in its place.
    pub fn swap_announced_season(&self, season: i32) -> i32 {
        std::mem::replace(&mut self.lock().announced_season, season)
    }

    /// The next minute job announces the current weather again (the game thread's announce split a change in two).
    pub fn announce_next_minute(&self) {
        self.lock().pending = true;
    }

    fn set(&self, preset: Preset, minutes: u32, pending: bool) {
        let mut s = self.lock();
        s.preset = preset;
        s.left = minutes.max(1);
        s.version += 1;
        s.pending = pending;
        tracing::info!(target: "ours::weather", weather = preset.name(), minutes = s.left, "weather forced");
    }
}

fn pick(options: &[(Preset, u32)], draw: &mut dyn FnMut(u32) -> u32) -> Preset {
    let total: u32 = options.iter().map(|(_, w)| w).sum();
    let mut r = draw(total.max(1));
    for (p, w) in options {
        if r < *w {
            return *p;
        }
        r -= w;
    }
    options.first().map_or(Preset::Clear, |(p, _)| *p)
}

type Registry = Mutex<Vec<(PathBuf, Arc<Shared>)>>;

fn registry() -> MutexGuard<'static, Vec<(PathBuf, Arc<Shared>)>> {
    static REG: OnceLock<Registry> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A server starts: a fresh weather for `home` with the mode its `ours.toml` has now (replacing what an earlier start in
/// this process left). Per home, so the test servers of one process stay apart.
pub fn start(home: &Path) -> Arc<Shared> {
    let mode = Mode::read(home);
    if mode == Mode::Ours {
        tracing::info!(target: "ours::weather", "weather: our schedule ([weather] mode = \"ours\")");
    }
    let w = Arc::new(Shared::new(mode));
    let mut reg = registry();
    reg.retain(|(h, _)| h != home);
    reg.push((home.to_path_buf(), Arc::clone(&w)));
    w
}

/// The weather of the server whose home is `home`: the one [`start`] made (before any start, a fresh one).
pub fn for_home(home: &Path) -> Arc<Shared> {
    let found = registry()
        .iter()
        .find(|(h, _)| h == home)
        .map(|(_, w)| Arc::clone(w));
    found.unwrap_or_else(|| start(home))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fixed sequence of draws (each taken modulo `n`).
    fn seq(values: &[u32]) -> impl FnMut(u32) -> u32 + '_ {
        let mut i = 0;
        move |n| {
            let v = values[i % values.len()] % n.max(1);
            i += 1;
            v
        }
    }

    #[test]
    fn mode_from_ours_toml() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(Mode::read(home.path()), Mode::Game, "no file");
        std::fs::write(
            home.path().join("ours.toml"),
            "[weather]\nmode = \"ours\"\n",
        )
        .unwrap();
        assert_eq!(Mode::read(home.path()), Mode::Ours);
        std::fs::write(
            home.path().join("ours.toml"),
            "[weather]\nmode = \"sunny\"\n",
        )
        .unwrap();
        assert_eq!(Mode::read(home.path()), Mode::Game, "unknown value");
    }

    #[test]
    fn first_clear_spell_then_overcast() {
        let w = Shared::new(Mode::Ours);
        let mut d = seq(&[0]);
        for _ in 1..FIRST_CLEAR_MINUTES {
            assert_eq!(w.minute(&mut d), None);
        }
        assert_eq!(
            w.minute(&mut d),
            Some(Preset::Overcast),
            "clear always darkens first"
        );
        let s = w.snapshot();
        assert_eq!(
            (s.preset, s.minutes_left, s.version),
            (Preset::Overcast, 6, 1)
        );
    }

    #[test]
    fn chain_reaches_rain_and_storm_and_storm_tails_into_rain() {
        let w = Shared::new(Mode::Ours);
        // weights of overcast: clear 0..45, rain 45..85, storm 85..100
        w.force(Preset::Overcast, 1);
        let mut d = seq(&[50, 0]);
        assert_eq!(
            w.minute(&mut d),
            Some(Preset::Overcast),
            "the forced weather is announced first"
        );
        assert_eq!(w.minute(&mut d), Some(Preset::Rain));
        w.force(Preset::Overcast, 1);
        let _ = w.minute(&mut d);
        let mut d = seq(&[90, 0]);
        assert_eq!(w.minute(&mut d), Some(Preset::Storm));
        let mut d = seq(&[0]);
        for _ in 1..4 {
            assert_eq!(w.minute(&mut d), None);
        }
        assert_eq!(w.minute(&mut d), Some(Preset::Rain));
    }

    #[test]
    fn durations_stay_in_range() {
        let w = Shared::new(Mode::Ours);
        let mut x: u32 = 7;
        let mut d = move |n: u32| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (x >> 8) % n.max(1)
        };
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..20_000 {
            if let Some(p) = w.minute(&mut d) {
                let (lo, hi) = p.minutes();
                let left = w.snapshot().minutes_left;
                assert!((lo..=hi).contains(&left), "{p:?} {left}");
                seen.insert(p.name());
            }
        }
        assert!(
            seen.contains("rain") && seen.contains("storm") && seen.contains("clear"),
            "{seen:?}"
        );
        assert!(!seen.contains("snow"), "snow comes only when forced");
    }

    #[test]
    fn messages_of_each_weather() {
        assert_eq!((Preset::Rain.season(), Preset::Rain.effect()), (2, true));
        assert_eq!((Preset::Storm.season(), Preset::Storm.effect()), (2, true));
        assert_eq!((Preset::Snow.season(), Preset::Snow.effect()), (4, true));
        assert!(!Preset::Clear.effect() && !Preset::Overcast.effect());
        assert_eq!(Preset::parse("storm"), Some(Preset::Storm));
        assert_eq!(Preset::parse("hail"), None);
    }

    #[test]
    fn one_shared_per_home_fresh_at_each_start() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let first = start(a.path());
        assert!(Arc::ptr_eq(&first, &for_home(a.path())));
        assert!(!Arc::ptr_eq(&for_home(a.path()), &for_home(b.path())));
        // a second start in this process reads ours.toml again and drops the old state
        first.force(Preset::Storm, 5);
        std::fs::write(a.path().join("ours.toml"), "[weather]\nmode = \"ours\"\n").unwrap();
        let second = start(a.path());
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(second.mode(), Mode::Ours);
        assert_eq!(for_home(a.path()).snapshot().preset, Preset::Clear);
    }

    #[test]
    fn admin_kinds_round_trip() {
        for p in Preset::ALL {
            assert_eq!(Preset::ALL[usize::from(p.index())], p);
            assert!(p.forced_minutes() >= 1);
        }
    }
}
