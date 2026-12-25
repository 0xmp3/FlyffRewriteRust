//! What the admin panel sees and changes of the running bots (#210).
//!
//! The host is found by its server's home: the panel's routes know nothing else of it. Only the settings of who is online
//! ([`Rules`]) and those of costumes and upgrades ([`Finery`]) can be changed while it runs.

use super::config::Config;
use super::gate::Rules;
use crate::roster::store::{Reset, Store};
use crate::types::{BotIndex, Finery};
use parking_lot::Mutex;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Weak};

/// The hosts of this process, by their servers' homes.
static HOSTS: Mutex<Vec<(PathBuf, Weak<Status>)>> = Mutex::new(Vec::new());

/// The running bots of one server.
#[derive(Debug)]
pub struct Status {
    /// The settings it started with.
    config: Config,
    rules: Mutex<Rules>,
    /// The director hands it on to the brains.
    finery: Mutex<Finery>,
    /// How many are in the world, or on their way in or out.
    pub(super) online: AtomicU32,
    /// Who has never been in the game. `None`: the bots are still being made.
    pub(super) fresh: Mutex<Option<BTreeSet<BotIndex>>>,
}

impl Status {
    /// For the host that starts now. It is found as long as somebody holds it.
    pub(super) fn begin(home: &Path, config: &Config) -> Arc<Self> {
        let status = Arc::new(Self {
            config: config.clone(),
            rules: Mutex::new(config.rules()),
            finery: Mutex::new(config.finery),
            online: AtomicU32::new(0),
            fresh: Mutex::new(None),
        });
        let mut hosts = HOSTS.lock();
        hosts.retain(|(h, s)| h != home && s.strong_count() > 0);
        hosts.push((home.to_owned(), Arc::downgrade(&status)));
        status
    }

    /// The running bots of the server with this home.
    pub fn of(home: &Path) -> Option<Arc<Self>> {
        let hosts = HOSTS.lock();
        let (_, status) = hosts.iter().find(|(h, _)| h == home)?;
        status.upgrade()
    }

    /// The settings that are in force now.
    pub fn config(&self) -> Config {
        let rules = self.rules();
        Config {
            max_online: rules.most,
            active_radius: rules.radius,
            logout_after_s: u32::try_from(rules.stay / flyff_common::Tick::PER_SECOND)
                .unwrap_or(u32::MAX),
            finery: self.finery(),
            ..self.config.clone()
        }
    }

    /// Who is online, as of now.
    pub fn rules(&self) -> Rules {
        *self.rules.lock()
    }

    /// Costumes and upgraded sets, as of now.
    pub fn finery(&self) -> Finery {
        *self.finery.lock()
    }

    /// Takes over the settings of `config` that count at once ([`super::config::Applies::Now`]). The brains have its
    /// [`Config::finery`] a moment later. The start of a new bot was made when the server started, and stays as it is: its brain
    /// changes the set once the bot is in the game.
    pub fn apply(&self, config: &Config) {
        *self.rules.lock() = config.rules();
        *self.finery.lock() = config.finery;
    }

    /// How many are in the world, or on their way in or out.
    pub fn online(&self) -> u32 {
        self.online.load(Ordering::Relaxed)
    }
}

/// What becomes of a bot that is there already, when new levels and classes are dealt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// There is no such bot yet.
    Unknown,
    /// It keeps its class and level.
    Keeps,
    /// It has never been in the game, and is dealt a class and a level again.
    Again,
}

/// The [`Fate`] of every bot that the home remembers, by its index: also of those beyond today's number. As the next start will see
/// it. While the server has no bots running it is told by the bots' file alone.
pub fn fates(home: &Path) -> Vec<Fate> {
    let store = Store::peek(home);
    let status = Status::of(home);
    let fresh = status.as_ref().and_then(|s| s.fresh.lock().clone());
    let count = status.as_ref().map_or(0, |s| s.config.count);
    let mut all = Vec::new();
    for (index, record) in &store {
        let known = fresh.as_ref().filter(|_| *index < count);
        let again = record.new && known.is_none_or(|f| f.contains(&BotIndex(*index)));
        let at = usize::try_from(*index).unwrap_or(usize::MAX);
        // (a file by hand could name any number)
        if at >= super::config::MAX_COUNT as usize {
            break;
        }
        all.resize(at, Fate::Unknown);
        all.push(if again { Fate::Again } else { Fate::Keeps });
    }
    all
}

/// The next start with the bots switched on would remove all of them: `config` has `reset = true`, and that was not carried
/// out yet.
pub fn reset_waits(home: &Path, config: &Config) -> bool {
    config.reset == Some(true) && Reset::read(home) != Reset::Done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::store::Record;
    use crate::types::Place;
    use flyff_common::{CharacterId, WorldId};

    fn remember(home: &Path, bots: &[(u32, bool)]) {
        let mut store = Store::open(home);
        for (index, new) in bots {
            let place = Place {
                world: WorldId(1),
                x: 1.0,
                z: 1.0,
            };
            let record = Record {
                character: CharacterId(index + 1),
                place,
                level: 1,
                new: *new,
                class: None,
                home: None,
            };
            store.set(BotIndex(*index), record);
        }
        store.save().unwrap();
    }

    #[test]
    fn the_panel_finds_the_host_by_its_home_and_changes_who_is_online() {
        let (home, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let config = Config {
            on: true,
            count: 9,
            ..Config::default()
        };
        assert!(Status::of(home.path()).is_none());
        let host = Status::begin(home.path(), &config);
        assert!(Status::of(other.path()).is_none());
        let found = Status::of(home.path()).unwrap();
        assert_eq!(found.config(), config);
        let new = Config {
            count: 50,
            max_online: 5,
            active_radius: 80.0,
            logout_after_s: 7,
            level_band: 9,
            finery: Finery {
                costumes: false,
                ..Finery::default()
            },
            ..config.clone()
        };
        found.apply(&new);
        let rules = Rules {
            radius: 80.0,
            stay: 105,
            most: 5,
        };
        assert_eq!(host.rules(), rules);
        // the rest waits for a restart
        let expected = Config {
            count: 9,
            level_band: config.level_band,
            ..new
        };
        assert_eq!(host.config(), expected);
        drop((host, found));
        assert!(Status::of(home.path()).is_none(), "it has ended");
    }

    #[test]
    fn who_was_in_the_game_keeps_what_it_has() {
        use Fate::{Again, Keeps, Unknown};
        let home = tempfile::tempdir().unwrap();
        assert_eq!(fates(home.path()), []);
        remember(home.path(), &[(0, true), (1, false), (3, true), (4, true)]);
        assert_eq!(fates(home.path()), [Again, Keeps, Unknown, Again, Again]);
        // the running host knows better: bot 3 is in the game for the first time. Bot 4 is not one of its bots
        let config = Config {
            count: 4,
            ..Config::default()
        };
        let host = Status::begin(home.path(), &config);
        *host.fresh.lock() = Some(BTreeSet::from([BotIndex(0)]));
        assert_eq!(fates(home.path()), [Again, Keeps, Unknown, Keeps, Again]);
    }

    #[test]
    fn a_reset_that_was_carried_out_removes_nothing() {
        let home = tempfile::tempdir().unwrap();
        let asks = |reset| Config {
            reset,
            ..Config::default()
        };
        assert!(reset_waits(home.path(), &asks(Some(true))));
        assert!(!reset_waits(home.path(), &asks(Some(false))));
        assert!(!reset_waits(home.path(), &asks(None)));
        Reset::Done.write(home.path()).unwrap();
        assert!(!reset_waits(home.path(), &asks(Some(true))));
    }
}
