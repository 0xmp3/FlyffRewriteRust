//! The bots' accounts and characters: created the first time, found again later (#162).
//!
//! A bot is found by its **account**: the name follows from the index, and the account carries [`BOT_ACCOUNT_MARK`]. So
//! no file is needed to find it, and an account without the mark (a player's, a test actor's) is never touched, whatever
//! it or its characters are called.

use super::names::{looks, names};
use crate::types::{BotIndex, Place};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::rt::reply::ReplyError;
use flyff_common::rt::{Reply, reply_pair};
use flyff_common::time::UnixTime;
use flyff_common::{AccountId, CharacterId, WorldId};
use flyff_db::model::account::{AccountListFilter, CreatedVia, NewAccountRecord};
use flyff_db::model::character::CharacterListEntry;
use flyff_db::ops::{AtomicBatch, AtomicKind, AtomicOutcome, DbOp};
use flyff_db::queries;
use flyff_game::GameInput;
use flyff_game::input::{CharOpError, CreateCharacterRequest};
use flyff_rules::appearance::CreationLimits;
use flyff_rules::names::NameLimits;
use ours_actor::Host;
use std::time::{Duration, Instant};

/// The password hash of every bot account. It is not a hash, so no password matches it, and it tells a bot's account
/// from everybody else's. Not the test actors' mark (`ours_actor::actor::ACTOR_ACCOUNT_MARK`): neither takes the
/// other's characters.
pub const BOT_ACCOUNT_MARK: &str = "ours-bots: no password login";

/// Account names a bot can have: `pbot0007`, then `pbot0007b` to `pbot0007h` for when a player has registered that one.
const SUFFIXES: [&str; 8] = ["", "b", "c", "d", "e", "f", "g", "h"];

/// How long the game may take to answer a character creation (as long as upstream's lobby waits).
const REPLY_WAIT: Duration = Duration::from_secs(10);

/// Why a bot has no character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Something about this bot. The others may do better.
    Bot(String),
    /// The server does not answer (it is stopping, for example): asking for the next bot is pointless.
    Server(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Bot(why) | Trouble::Server(why) => f.write_str(why),
        }
    }
}

/// A bot's character in the database.
#[derive(Clone, Debug)]
pub struct Found {
    /// Its account.
    pub account: AccountId,
    /// The character as the character list shows it: name, sex, level, place.
    pub entry: CharacterListEntry,
    /// It was made just now.
    pub created: bool,
}

/// How all their account names begin.
const ACCOUNT_PREFIX: &str = "pbot";

/// The names bot `index`'s account can have, the usual one first.
fn account_names(index: BotIndex) -> [String; SUFFIXES.len()] {
    SUFFIXES.map(|s| format!("{ACCOUNT_PREFIX}{:04}{s}", index.0))
}

/// Finds the character of bot `index`, or makes its account and character, whichever is missing.
///
/// Blocks on the database and on game ticks (see [`super::Roster::open`]).
pub fn find_or_create(
    host: &dyn Host,
    limits: NameLimits,
    index: BotIndex,
) -> Result<Found, Trouble> {
    let account = match find_account(host, index)? {
        Ok(account) => account,
        Err(free) => create_account(host, free)?,
    };
    if let Some(entry) = character_of(host, account)? {
        return Ok(Found {
            account,
            entry,
            created: false,
        });
    }
    let id = create_character(host, limits, index, account)?;
    match character_of(host, account)? {
        Some(entry) if entry.id == id => Ok(Found {
            account,
            entry,
            created: true,
        }),
        other => Err(Trouble::Bot(format!(
            "character {id} was created, but its account has {:?}",
            other.map(|e| e.id)
        ))),
    }
}

/// The bot's account, or the name for a new one. Every possible name is looked at before a new account is made: the
/// bot's own may be behind that of a player whose account is gone by now.
fn find_account(host: &dyn Host, index: BotIndex) -> Result<Result<AccountId, String>, Trouble> {
    let names = account_names(index);
    host.persist()
        .read_blocking(move |c| {
            let mut free = None;
            for name in names {
                match queries::find_account(c, &name)? {
                    Some(a) if a.password_hash == BOT_ACCOUNT_MARK => return Ok(Some(Ok(a.id))),
                    Some(_) => {}
                    None => free = free.or(Some(name)),
                }
            }
            Ok(free.map(Err))
        })
        .map_err(|e| Trouble::Server(format!("looking up the account: {e}")))?
        .ok_or_else(|| Trouble::Bot("players have all its account names".to_owned()))
}

fn create_account(host: &dyn Host, name: String) -> Result<AccountId, Trouble> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    // authority `F`, a player's
    let record = NewAccountRecord::new(
        name.clone(),
        BOT_ACCOUNT_MARK,
        UnixTime(now),
        CreatedVia::Cli,
    );
    match host.persist().call_blocking(AtomicBatch::of_ops(
        AtomicKind::Other("ours.bots"),
        vec![DbOp::CreateAccount(record)],
    )) {
        Ok(AtomicOutcome::AccountCreated(id)) => Ok(id),
        other => Err(Trouble::Bot(format!("creating account {name}: {other:?}"))),
    }
}

/// The account's character: its first, there is no other.
fn character_of(
    host: &dyn Host,
    account: AccountId,
) -> Result<Option<CharacterListEntry>, Trouble> {
    host.persist()
        .read_blocking(move |c| queries::character_list(c, account))
        .map(|list| list.into_iter().next())
        .map_err(|e| Trouble::Server(format!("the characters of account {account}: {e}")))
}

/// Its whole start was given and saved, whatever the bots' file says. That is so when the character is not in the
/// [`super::NURSERY`] any more: the journey from there is the last thing of a start, and a character is saved as a whole. The
/// file may miss it, as it could not be written, or the server was killed right before.
///
/// Not every character that is somewhere else has left the nursery: one that was only just made was never there. It has no EXP
/// and does not wear the start of level 1 (`gear`, the same for every class).
pub fn has_begun(found: &Found, untouched: bool, gear: &[u32]) -> bool {
    let e = &found.entry;
    let [x, _, z] = e.pos;
    let at = Place {
        world: WorldId(e.world_id),
        x,
        z,
    };
    !super::same_place(at, super::NURSERY)
        && (!untouched || gear.iter().all(|i| e.equipment_preview.contains(i)))
}

/// The character has never gained EXP: it is as it was made.
pub fn untouched(host: &dyn Host, found: &Found) -> Result<bool, Trouble> {
    let (account, id) = (found.account, found.entry.id);
    if found.entry.level > 1 {
        return Ok(false);
    }
    host.persist()
        .read_blocking(move |c| queries::load_character(c, account, id))
        .map(|load| load.row.exp == 0)
        .map_err(|e| Trouble::Bot(format!("loading character {id}: {e}")))
}

/// The character has never been in the game: it is a Vagrant of level 1 without EXP or penya, and it has neither time played
/// nor a logout. So nothing of the class and level it was dealt is in it yet. `false` also when the database does not answer.
pub fn never_played(host: &dyn Host, found: &Found) -> bool {
    let (account, id) = (found.account, found.entry.id);
    let load = host
        .persist()
        .read_blocking(move |c| queries::load_character(c, account, id));
    let (level, job) = (found.entry.level, u32::from(found.entry.job));
    load.is_ok_and(|load| {
        let r = &load.row;
        untouched_row(
            level,
            job,
            [r.exp, r.gold, r.play_time_s, r.last_logout_at.0],
        )
    })
}

/// [`never_played`] by the character's row: level, job, and then EXP, penya, seconds played and the last logout.
fn untouched_row(level: u16, job: u32, zeros: [i64; 4]) -> bool {
    level == 1 && job == JOB_VAGRANT && zeros == [0; 4]
}

/// Makes the character as the lobby does: the rules checked here, the game thread commits it (names are its own).
fn create_character(
    host: &dyn Host,
    limits: NameLimits,
    index: BotIndex,
    account: AccountId,
) -> Result<CharacterId, Trouble> {
    let data = host.data();
    let looks = looks(index, CreationLimits::from_defines(|n| data.defines.get(n)));
    for name in names(index, &data.name_rules, limits) {
        let request = CreateCharacterRequest {
            slot: 0,
            name: name.clone(),
            sex: looks.sex,
            hair_mesh: looks.hair,
            head_mesh: looks.head,
            skin_set: 0,
            // the game refuses "0000"; nobody ever types it
            bank_pin: *b"1234",
        };
        let ask = |reply| GameInput::CreateCharacter {
            account,
            req: Box::new(request),
            reply,
        };
        match ask_game(host, ask)? {
            Ok(id) => return Ok(id),
            // a player's, or another bot's
            Err(CharOpError::NameTaken) => {}
            Err(CharOpError::ShuttingDown) => {
                return Err(Trouble::Server("the server is stopping".to_owned()));
            }
            Err(e) => return Err(Trouble::Bot(format!("creating character {name}: {e}"))),
        }
    }
    Err(Trouble::Bot("no name is left for it".to_owned()))
}

/// What became of the bots' characters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removed {
    /// So many were deleted.
    pub removed: u32,
    /// The game did not delete these.
    pub stayed: Vec<CharacterId>,
}

impl std::fmt::Display for Removed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bot characters were removed", self.removed)?;
        match self.stayed.len() {
            0 => Ok(()),
            n => write!(
                f,
                ", {n} could not be removed and play on (to try again start the server once with reset = false, then \
                 with true: that removes all bots)"
            ),
        }
    }
}

/// Deletes the characters of all bots, also of those beyond today's number, as a player does in the lobby: their names are
/// free at once. The accounts stay and get new characters. An account is a bot's only by its mark ([`BOT_ACCOUNT_MARK`]),
/// whatever its name is. One that the game does not delete stays, with a warning.
///
/// Blocks like [`find_or_create`].
pub fn delete_characters(host: &dyn Host) -> Result<Removed, Trouble> {
    let filter = AccountListFilter {
        name_substr: Some(ACCOUNT_PREFIX.to_owned()),
        limit: u32::MAX,
        ..AccountListFilter::default()
    };
    let all = host
        .persist()
        .read_blocking(move |c| {
            let mut all = Vec::new();
            for listed in queries::list_accounts(c, &filter, UnixTime(0))? {
                let account = queries::find_account(c, &listed.name)?;
                if account.is_some_and(|a| a.password_hash == BOT_ACCOUNT_MARK) {
                    let list = queries::character_list(c, listed.id)?;
                    all.extend(list.into_iter().map(|e| (listed.id, e.id, e.name)));
                }
            }
            Ok(all)
        })
        .map_err(|e| Trouble::Server(format!("looking up the bots' characters: {e}")))?;
    let mut done = Removed::default();
    for (account, character, name) in all {
        let ask = |reply| GameInput::DeleteCharacter {
            account,
            character,
            reply,
        };
        match ask_game(host, ask)? {
            Ok(()) => done.removed += 1,
            Err(CharOpError::ShuttingDown) => {
                return Err(Trouble::Server("the server is stopping".to_owned()));
            }
            Err(e) => {
                tracing::warn!(target: "ours::bots", "bot {name} was not removed: {e}");
                done.stayed.push(character);
            }
        }
    }
    Ok(done)
}

/// Sends a question to the game thread and waits for its answer.
fn ask_game<T: Send + 'static>(
    host: &dyn Host,
    question: impl FnOnce(Reply<Result<T, CharOpError>>) -> GameInput,
) -> Result<Result<T, CharOpError>, Trouble> {
    let (reply, answer) = reply_pair();
    host.game()
        .send(question(reply))
        .map_err(|_| Trouble::Server("the game thread is gone".to_owned()))?;
    let deadline = Instant::now() + REPLY_WAIT;
    loop {
        // on a test's manual clock this is what makes the game answer
        host.tick().map_err(Trouble::Server)?;
        match answer.try_recv() {
            Ok(result) => return Ok(result),
            Err(ReplyError::Disconnected) => {
                return Err(Trouble::Server("the game dropped the request".to_owned()));
            }
            // a character that is made or deleted after all: the next start sees it
            Err(ReplyError::Empty) if Instant::now() > deadline => {
                return Err(Trouble::Server(format!(
                    "no answer in {} s",
                    REPLY_WAIT.as_secs()
                )));
            }
            Err(ReplyError::Empty) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatever_a_character_has_from_the_game_shows_that_it_was_there() {
        assert!(untouched_row(1, JOB_VAGRANT, [0; 4]));
        assert!(!untouched_row(2, JOB_VAGRANT, [0; 4]));
        assert!(!untouched_row(1, 3, [0; 4]));
        for i in 0..4 {
            let mut row = [0; 4];
            row[i] = 1;
            assert!(!untouched_row(1, JOB_VAGRANT, row), "{i}");
        }
    }
}
