//! The roster: who the bots are. The same index is the same person at every server start (#162).
//!
//! - [`names`]: name, personality and looks, drawn from the index.
//! - [`levels`]: the level a bot starts at, and the gear for it.
//! - [`accounts`]: its account and character in the database.
//! - [`store`]: the file that remembers where it was.

pub mod accounts;
pub mod levels;
pub mod names;
pub mod store;

use crate::types::{BotIndex, Identity, Place};
use accounts::{Found, Trouble};
use flyff_common::{AccountId, CharacterId, WorldId};
use flyff_db::ops::{AtomicBatch, AtomicKind, DbOp};
use flyff_game::persist::new_character::MADRIGAL_BEGIN;
use flyff_rules::names::NameLimits;
use levels::Start;
use ours_actor::Host;
use std::path::Path;
use store::{Record, Store};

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
}

/// All bots, and what is remembered of them.
#[derive(Debug)]
pub struct Roster {
    bots: Vec<Bot>,
    failed: Vec<(BotIndex, Trouble)>,
    store: Store,
}

impl Roster {
    /// The bots `0..count` of the server home `home`. Those that have no character yet get one; `limits` are the
    /// server's own for players' names (`gameplay.min_name_letters`, `max_name_letters`).
    ///
    /// It never fails as a whole: a bot that could not be made is missing from [`Roster::bots`], is in
    /// [`Roster::failed`], and is tried again at the next start.
    ///
    /// **It blocks** on the database, and on a few game ticks for each new bot, unlike the rest of the crate. Call it
    /// once, before any bot runs, never from the game thread or an async worker. It cannot be cancelled.
    pub fn open(host: &dyn Host, limits: NameLimits, home: &Path, count: u32) -> Self {
        let mut roster = Self {
            bots: Vec::new(),
            failed: Vec::new(),
            store: Store::open(home),
        };
        let mut created = 0;
        for index in (0..count).map(BotIndex) {
            let bot = accounts::find_or_create(host, limits, index).and_then(|found| {
                created += u32::from(found.created);
                known(host, index, found, roster.store.get(index))
            });
            match bot {
                Ok(bot) => {
                    roster.store.set(index, record(&bot));
                    roster.bots.push(bot);
                }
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
        self.store.set(index, record(bot));
        true
    }

    /// Writes what is remembered into the server home.
    pub fn save(&self) -> std::io::Result<()> {
        self.store.save()
    }
}

/// A bot from its character and what the file says about it.
fn known(
    host: &dyn Host,
    index: BotIndex,
    found: Found,
    remembered: Option<&Record>,
) -> Result<Bot, Trouble> {
    // the file may be of an older database, where the same number was somebody else
    let remembered = remembered
        .filter(|r| !found.created && r.character == found.entry.id)
        .copied();
    // nothing in the file: it is lost, or the server stopped after the character was made and before the file was
    // written. An untouched character is new then, also one that starts at level 1
    let untouched = remembered.is_none() && accounts::untouched(host, &found)?;
    let Found { account, entry, .. } = found;
    let start = Start::of(&host.data(), index, entry.sex);
    let level = u32::from(entry.level);
    let [x, _, z] = entry.pos;
    let at = Place {
        world: WorldId(entry.world_id),
        x,
        z,
    };
    let hidden = same_place(at, NURSERY);
    let [x, _, z] = MADRIGAL_BEGIN;
    let begin = Place { x, z, ..NURSERY };
    let saved = Record {
        character: entry.id,
        // the file is lost, and the nursery is no place to be
        place: if hidden { begin } else { at },
        level,
        new: untouched,
    };
    let last = remembered.unwrap_or(saved);
    if last.new && !hidden {
        hide(host, entry.id);
    }
    Ok(Bot {
        identity: Identity {
            index,
            name: entry.name,
            sex: entry.sex,
            personality: names::personality(index),
        },
        account,
        character: entry.id,
        start,
        new: last.new,
        place: last.place,
        level: last.level,
    })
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

fn record(bot: &Bot) -> Record {
    Record {
        character: bot.character,
        place: bot.place,
        level: bot.level,
        new: bot.new,
    }
}
