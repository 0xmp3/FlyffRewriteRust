//! The roster: who the bots are. The same index is the same person at every server start (#162).
//!
//! - [`names`]: name, personality and looks, drawn from the index.
//! - [`classes`]: what each class is, and which bot gets which (#179).
//! - [`levels`]: the level a bot starts at, and the gear and penya for it.
//! - [`bands`]: home grounds, level bands and the time away (#181).
//! - [`accounts`]: its account and character in the database.
//! - [`store`]: the file that remembers where it was, and the reset that was carried out.

pub mod accounts;
pub mod bands;
pub mod classes;
pub mod levels;
pub mod names;
pub mod store;

use crate::brain::kit::kit;
use crate::types::{BotIndex, Class, Finery, Identity, Place, Shares};
use accounts::{Found, Removed, Trouble};
use bands::Home;
use classes::Seat;
use flyff_common::{AccountId, CharacterId, WorldId};
use flyff_data::GameData;
use flyff_db::ops::{AtomicBatch, AtomicKind, DbOp};
use flyff_game::persist::new_character::MADRIGAL_BEGIN;
use flyff_rules::names::NameLimits;
use levels::Start;
use ours_actor::Host;
use std::collections::BTreeSet;
use std::path::Path;
use store::{Record, Reset, Store};

/// Where a new bot is at its first login, until it has its start: a corner of Madrigal in the open sea, 10 km from every
/// monster and region. Where it belongs everybody near would see it grow from level 1 to its own.
pub const NURSERY: Place = Place {
    world: WorldId(1),
    x: 14_950.0,
    z: 14_950.0,
};

/// This near to a place is there, metres (the nursery, and a new bot's own place after the journey from it).
pub const THERE_M: f32 = 30.0;

/// `a` and `b` are the same place, give or take [`THERE_M`].
pub fn same_place(a: Place, b: Place) -> bool {
    a.distance(b).is_some_and(|d| d <= THERE_M)
}

/// One bot of the roster.
#[derive(Clone, Debug, PartialEq)]
pub struct Bot {
    /// Who it is. The name and the sex are the character's, as saved.
    pub identity: Identity,
    /// Its account.
    pub account: AccountId,
    /// Its character.
    pub character: CharacterId,
    /// What it is given at its first login.
    pub start: Start,
    /// It has not been given [`Bot::start`] yet.
    pub new: bool,
    /// Where it was last; of a new bot: where new characters begin, and where it goes once it has its start. Until then
    /// its character is in the [`NURSERY`].
    pub place: Place,
    /// Its level then.
    pub level: u32,
    /// The job its character had at the server's start (`JOB_*`).
    pub job: u32,
}

/// Which bots there are to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    /// How many.
    pub count: u32,
    /// New ones start at levels spread evenly from this ...
    pub level_lowest: u32,
    /// ... to this.
    pub level_spread: u32,
    /// How many of each class. Who has been in the game keeps its class.
    pub shares: Shares,
    /// Whether the sets that new bots start with are upgraded.
    pub finery: Finery,
}

impl Wanted {
    /// `count` bots, else as with the default settings.
    pub fn new(count: u32) -> Self {
        Self {
            count,
            level_lowest: 1,
            level_spread: levels::TOP_LEVEL,
            shares: Shares::default(),
            finery: Finery::default(),
        }
    }
}

/// All bots, and what is remembered of them.
#[derive(Debug)]
pub struct Roster {
    bots: Vec<Bot>,
    failed: Vec<(BotIndex, Trouble)>,
    store: Store,
    fresh: BTreeSet<BotIndex>,
    /// The file does not have the last changes.
    unsaved: bool,
}

/// Removes the characters of all bots when the settings ask for it (`reset`), once for each time they do: a `reset = true`
/// that stays in the settings does nothing at the next starts. A start with `reset = false` in between makes the next `true`
/// count again. Remembered in [`store::RESET_FILE`]. One that was cut short goes on at the next start.
///
/// `asked` is [`crate::host::config::Config::reset`]: `None`, a mistyped setting, does nothing at all.
///
/// A bot that the game does not delete stays, and the bots' file keeps what it knows of it. It is not tried again: the
/// new bots would go too.
///
/// Call it before [`Roster::open`], which then makes new characters. It blocks as that does. Returns what was removed;
/// `None`: nothing had to be. An error: no bot may be made now, or the next start would remove it again.
pub fn reset(
    host: &dyn Host,
    home: &Path,
    asked: Option<bool>,
) -> Result<Option<Removed>, Trouble> {
    let Some(asked) = asked else {
        return Ok(None);
    };
    let note = Reset::read(home);
    if !asked {
        if note != Reset::Asked
            && let Err(e) = Reset::Asked.write(home)
        {
            tracing::warn!(
                target: "ours::bots",
                "{} was not removed ({e}): as long as it is there, [bots] reset = true does nothing",
                store::RESET_FILE
            );
        }
        return Ok(None);
    }
    if note == Reset::Done {
        tracing::info!(
            target: "ours::bots",
            "[bots] reset = true was carried out at an earlier start: nothing is removed. For another reset, start the server once with reset = false"
        );
        return Ok(None);
    }
    // first of all: what cannot be remembered would be done at every start
    if let Err(e) = Reset::Begun.write(home) {
        tracing::error!(
            target: "ours::bots",
            "[bots] reset = true: nothing is removed, as {} cannot be written: {e}",
            store::RESET_FILE
        );
        return Ok(None);
    }
    let done = accounts::delete_characters(host)?;
    let note = |e| Trouble::Bot(format!("the reset cannot be written down: {e}"));
    Store::keep_only(home, &done.stayed).map_err(note)?;
    Reset::Done.write(home).map_err(note)?;
    tracing::warn!(
        target: "ours::bots",
        "[bots] reset = true: {done}. New ones are made for the rest. This was once: set it back to false"
    );
    Ok(Some(done))
}

impl Roster {
    /// The bots `wanted` (`0..count`) of the server home `home`. Those that have no character yet get one; `limits` are the
    /// server's own for players' names (`gameplay.min_name_letters`, `max_name_letters`).
    ///
    /// **Who keeps what.** A bot that has been in the game keeps its class, and its level for good. One that never was is dealt
    /// both anew at each start, by `wanted` as it is now ([`Roster::fresh`]): nobody has seen it, and nothing of its old deal is in
    /// its character. That takes proof: the bots' file calls it new, and its character is untouched
    /// ([`accounts::never_played`]). Without that it counts as one that was.
    ///
    /// It never fails as a whole: a bot that could not be made is missing from [`Roster::bots`], is in
    /// [`Roster::failed`], and is tried again at the next start.
    ///
    /// **It blocks** on the database, and on a few game ticks for each new bot, unlike the rest of the crate. Call it
    /// once, before any bot runs, never from the game thread or an async worker. It cannot be cancelled.
    pub fn open(host: &dyn Host, limits: NameLimits, home: &Path, wanted: &Wanted) -> Self {
        let count = wanted.count;
        let mut met = Vec::new();
        let mut roster = Self {
            bots: Vec::new(),
            failed: Vec::new(),
            store: Store::open(home),
            fresh: BTreeSet::new(),
            unsaved: false,
        };
        let mut created = 0;
        for index in (0..count).map(BotIndex) {
            let bot = accounts::find_or_create(host, limits, index).and_then(|found| {
                created += u32::from(found.created);
                meet(host, index, found, roster.store.get(index))
            });
            match bot {
                Ok(bot) => met.push(bot),
                Err(why) => {
                    tracing::warn!(target: "ours::bots", "bot {} stays away: {why}", index.0);
                    let stop = matches!(why, Trouble::Server(_));
                    roster.failed.push((index, why));
                    if stop {
                        break;
                    }
                }
            }
        }
        let seats: Vec<Seat> = met.iter().map(|m| m.seat(wanted)).collect();
        let data = host.data();
        for (m, class) in met.into_iter().zip(classes::deal(&seats, &wanted.shares)) {
            let home = m.last.home;
            if m.fresh {
                roster.fresh.insert(m.index);
            }
            let bot = m.into_bot(&data, class, wanted);
            roster.store.set(bot.identity.index, record(&bot, home));
            roster.unsaved = true;
            roster.bots.push(bot);
        }
        tracing::info!(
            target: "ours::bots",
            "{} of {count} bots, {created} of them new",
            roster.bots.len()
        );
        if count > 0
            && let Err(e) = roster.save()
        {
            tracing::warn!(target: "ours::bots", "the bots' file was not written: {e}");
        }
        roster
    }

    /// The bots, by index. One that failed is missing.
    pub fn bots(&self) -> &[Bot] {
        &self.bots
    }

    /// The bots that could not be found or made, and why. After a [`Trouble::Server`] the rest was not tried.
    pub fn failed(&self) -> &[(BotIndex, Trouble)] {
        &self.failed
    }

    /// The bots that had never been in the game when the roster was opened.
    pub fn fresh(&self) -> &BTreeSet<BotIndex> {
        &self.fresh
    }

    /// Remembers where a bot is and its level, in memory until [`Roster::save`]. The bot counts as new no longer: call
    /// it only after the bot was given its start, and save right after that: until then a crash gives it a second time. `false`: no such bot, or the place is not a number.
    pub fn remember(&mut self, index: BotIndex, place: Place, level: u32) -> bool {
        // a NaN would be written as `null` and make the whole file unreadable
        if !(place.x.is_finite() && place.z.is_finite()) {
            return false;
        }
        let Some(bot) = self.bots.iter_mut().find(|b| b.identity.index == index) else {
            return false;
        };
        bot.place = place;
        bot.level = level;
        bot.new = false;
        let home = self.store.get(index).and_then(|r| r.home);
        self.store.set(index, record(bot, home));
        self.unsaved = true;
        true
    }

    /// Where a bot lives. `None`: it was not given a home yet.
    pub fn home(&self, index: BotIndex) -> Option<Home> {
        self.store.get(index).and_then(|r| r.home)
    }

    /// Remembers where a bot lives, in memory until [`Roster::save`].
    pub fn set_home(&mut self, index: BotIndex, home: Home) {
        if let Some(r) = self.store.get(index).copied()
            && r.home != Some(home)
        {
            let home = Some(home);
            self.store.set(index, Record { home, ..r });
            self.unsaved = true;
        }
    }

    /// Something is remembered that the file does not have: never saved, or that failed.
    pub fn is_unsaved(&self) -> bool {
        self.unsaved
    }

    /// Writes what is remembered into the server home.
    pub fn save(&mut self) -> std::io::Result<()> {
        self.store.save()?;
        self.unsaved = false;
        Ok(())
    }
}

/// A bot whose character is found; only its class may still be missing.
struct Met {
    index: BotIndex,
    found: Found,
    last: Record,
    /// It has never been in the game: `last` has neither class nor home.
    fresh: bool,
}

/// Looks up what is known of the bot with this character.
fn meet(
    host: &dyn Host,
    index: BotIndex,
    found: Found,
    remembered: Option<&Record>,
) -> Result<Met, Trouble> {
    // the file may be of an older database, where the same number was somebody else
    let remembered = remembered
        .filter(|r| !found.created && r.character == found.entry.id)
        .copied();
    // Nothing in the file: it is lost, or the server stopped after the character was made and before the file was
    // written. An untouched character is new then, also one that starts at level 1. Or the file says that the bot is new:
    // it is not, when the file could not be written after the start
    let ask = remembered.is_none_or(|r| r.new);
    let untouched = ask && accounts::untouched(host, &found)?;
    let begun = ask && {
        let gear = levels::gear(&host.data(), 1, found.entry.sex);
        accounts::has_begun(&found, untouched, &gear)
    };
    let entry = &found.entry;
    let [x, _, z] = entry.pos;
    let at = Place {
        world: WorldId(entry.world_id),
        x,
        z,
    };
    let level = u32::from(entry.level);
    let called_new = found.created || remembered.is_some_and(|r| r.new);
    let fresh = called_new && !begun && accounts::never_played(host, &found);
    let last = match remembered {
        Some(r) if fresh => Record {
            class: None,
            home: None,
            ..r
        },
        // its start is done, and the file knows only of the time before
        Some(r) if r.new && begun => Record {
            place: at,
            level,
            new: false,
            ..r
        },
        Some(r) => r,
        None => from_database(entry.id, at, level, untouched && !begun),
    };
    if last.new && !same_place(at, NURSERY) {
        hide(host, entry.id);
    }
    Ok(Met {
        index,
        found,
        last,
        fresh,
    })
}

impl Met {
    /// The level it starts at, or started at.
    fn start_level(&self, wanted: &Wanted) -> u32 {
        // a start that was cut short goes on at the level it was given, also when the settings have changed since
        match (u32::from(self.found.entry.level), self.last.home) {
            (given, _) if self.last.new && given > 1 => given,
            (_, Some(home)) if self.last.new => home.level,
            _ => levels::level_between(self.index, wanted.level_lowest, wanted.level_spread),
        }
    }

    fn seat(&self, wanted: &Wanted) -> Seat {
        let start = self.start_level(wanted);
        Seat {
            index: self.index,
            level: match self.last.home {
                Some(home) => home.level,
                None if self.last.new => start,
                // it has played, and nobody knows its home any more: where it is now
                None => self.last.level,
            },
            class: self.last.class,
            job: u32::from(self.found.entry.job),
        }
    }

    fn into_bot(self, data: &GameData, class: Class, wanted: &Wanted) -> Bot {
        let level = self.start_level(wanted);
        let Self {
            index, found, last, ..
        } = self;
        let Found { account, entry, .. } = found;
        let set = kit(data, index, class, entry.sex, level, &wanted.finery);
        Bot {
            start: Start::of(data, index, class, entry.sex, level).finished(set),
            identity: Identity {
                index,
                name: entry.name,
                sex: entry.sex,
                personality: names::personality(index),
                class,
            },
            account,
            character: entry.id,
            new: last.new,
            place: last.place,
            level: last.level,
            job: u32::from(entry.job),
        }
    }
}

/// What is known of a bot that the file says nothing about: its character is at `at` and has `level`. `untouched`: it has
/// never gained anything.
fn from_database(character: CharacterId, at: Place, level: u32, untouched: bool) -> Record {
    let hidden = same_place(at, NURSERY);
    let [x, _, z] = MADRIGAL_BEGIN;
    Record {
        character,
        // the nursery is no place to be
        place: if hidden {
            Place { x, z, ..NURSERY }
        } else {
            at
        },
        level,
        // a bot leaves the nursery with its start: one that is still there has not got all of it, whatever its level is
        new: untouched || hidden,
        class: None,
        home: None,
    }
}

/// Puts a new bot's character into the [`NURSERY`]. It is offline: the roster is made before any bot logs in. A bot that
/// stays where it is gets its start all the same, before everybody's eyes.
fn hide(host: &dyn Host, character: CharacterId) {
    let put = host.persist().call_blocking(AtomicBatch::of_ops(
        AtomicKind::Other("ours.bots"),
        vec![DbOp::SetCharacterPosition {
            character_id: character,
            world_id: NURSERY.world.0,
            pos: [NURSERY.x, 0.0, NURSERY.z],
        }],
    ));
    if let Err(e) = put {
        tracing::warn!(target: "ours::bots", "new bot {character} is not hidden: {e}");
    }
}

fn record(bot: &Bot, home: Option<Home>) -> Record {
    Record {
        character: bot.character,
        place: bot.place,
        level: bot.level,
        new: bot.new,
        class: Some(bot.identity.class),
        home,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file is lost after the start was cut short: level given, but gear and journey not. Else the bot would stay in
    /// the open sea for good.
    #[test]
    fn a_bot_still_in_the_nursery_is_new_whatever_its_level_is() {
        let [x, _, z] = MADRIGAL_BEGIN;
        let begin = Place { x, z, ..NURSERY };
        let field = Place {
            x: 6971.0,
            z: 3336.0,
            ..NURSERY
        };
        let known = |at, level, untouched| {
            let r = from_database(CharacterId(7), at, level, untouched);
            (r.place, r.level, r.new)
        };
        assert_eq!(known(NURSERY, 6, false), (begin, 6, true), "cut short");
        assert_eq!(known(NURSERY, 1, true), (begin, 1, true), "not begun");
        assert_eq!(known(field, 6, false), (field, 6, false), "it has played");
        assert_eq!(known(field, 1, true), (field, 1, true), "never hidden");
    }
}
