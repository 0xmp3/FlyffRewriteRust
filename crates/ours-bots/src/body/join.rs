//! Joining the world as a saved character, and leaving it with the final save awaited, both in steps (#160).
//!
//! The same way in and out as `ours_actor::Actor`, which blocks its thread on the database and on game ticks. Here each
//! wait is a [`State`] that [`Login::step`] looks at once and leaves as it is when nothing came yet.

use super::Parts;
use flyff_common::gm::Authority;
use flyff_common::rt::{KickReason, LostCause, ReplyRx, reply::ReplyError, reply_pair};
use flyff_common::{AccountId, CharacterId, SessionId, WorldId};
use flyff_db::ops::{AtomicBatch, AtomicKind, AtomicOutcome};
use flyff_db::{CharacterLoad, DbError, DbErrorKind, queries};
use flyff_game::GameInput;
use flyff_game::input::JoinRequest;
use ours_actor::sink::MemSink;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

/// Bot sessions count down from here: far from the gateway's (up from 1) and the actors' (down from half the range).
static NEXT_SESSION: AtomicU64 = AtomicU64::new(FIRST_SESSION);
const FIRST_SESSION: u64 = u64::MAX / 4;
/// More logins than any server sees: where the bots' sessions end.
const LAST_SESSION: u64 = u64::MAX / 8;

/// `session` is a bot's: never the gateway's (a real player), nor a test actor's.
pub fn is_bot_session(session: SessionId) -> bool {
    (LAST_SESSION..=FIRST_SESSION).contains(&session.0)
}

/// The longest a step of the database may take. Its work is real time, not game time.
const DB_WAIT: Duration = Duration::from_secs(10);
/// Ticks the game may take to answer a join or a leave.
const GAME_TICKS: u64 = 60;
/// The same in real time: a game that stands still or has stopped runs no ticks.
const GAME_WAIT: Duration = Duration::from_secs(10);
/// Ticks between a session closed by the server and the save it queues: the same tick, so one more is enough.
const CLOSED_TICKS: u64 = 1;

/// An answer of the database, asked for without waiting. No runtime is needed: it is a future that is looked at once a
/// step.
type Asked<T> = Pin<Box<dyn Future<Output = Result<T, DbError>> + Send>>;

/// Looks once whether `asked` is there.
fn look<T>(asked: &mut Asked<T>) -> Option<Result<T, DbError>> {
    match asked.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => Some(v),
        Poll::Pending => None,
    }
}

/// Where a body is between being asked for and being gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// On its way in.
    Joining,
    /// In the world: it sees and acts.
    InWorld,
    /// On its way out: the avatar leaves and its final save is awaited.
    Leaving,
    /// Out, for good: another login is another body.
    Out(Out),
}

/// Why a body is out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// It left as asked, and everything it had is saved.
    Left,
    /// It never got in, and why. Nothing tries again by itself.
    Refused(String),
    /// The server ended its stay, and why. What it had is saved, as far as the server saved it.
    Ended(String),
    /// It left, but its final save is not certain, and why: a login now could find an older state.
    NotSaved(String),
}

/// How long the game may take.
#[derive(Clone, Copy)]
struct Limit {
    tick: u64,
    at: Instant,
}

impl Limit {
    fn new(now: u64, ticks: u64) -> Self {
        Self {
            tick: now + ticks,
            at: Instant::now() + GAME_WAIT,
        }
    }

    fn over(self, now: u64) -> bool {
        now > self.tick || Instant::now() > self.at
    }
}

enum State {
    /// The saves queued before now are being committed (an earlier stay of the same character).
    Flushing {
        saved: Asked<AtomicOutcome>,
        until: Instant,
    },
    /// The character is being read.
    Loading {
        load: Asked<CharacterLoad>,
        until: Instant,
    },
    /// The game was asked to take it in. With `leave` it goes again as soon as it is in: until the game has answered,
    /// the avatar online on the account may be somebody else's.
    Entering {
        sink: MemSink,
        until: Limit,
        leave: Option<Out>,
    },
    InWorld {
        sink: MemSink,
    },
    /// To be asked to leave (the game's inbox was full so far).
    Going {
        until: Limit,
        why: Out,
    },
    /// The game was asked to let it go.
    Leaving {
        gone: ReplyRx<bool>,
        until: Limit,
        why: Out,
    },
    /// The server closed the session by itself.
    Closed {
        until: Limit,
        why: Out,
    },
    /// The final save is being committed.
    Saving {
        saved: Asked<AtomicOutcome>,
        until: Instant,
        why: Out,
    },
    Out(Out),
}

/// One stay of one character.
pub(super) struct Login {
    parts: Parts,
    account: AccountId,
    character: CharacterId,
    pub session: SessionId,
    /// The character's name, once it is read.
    pub name: String,
    /// The world it was saved in, once it is read.
    pub world: WorldId,
    state: State,
}

impl Login {
    pub fn new(parts: Parts, account: AccountId, character: CharacterId) -> Self {
        let saved = barrier(&parts);
        Self {
            parts,
            account,
            character,
            session: SessionId(NEXT_SESSION.fetch_sub(1, Ordering::Relaxed)),
            name: String::new(),
            world: WorldId(0),
            state: State::Flushing {
                saved,
                until: Instant::now() + DB_WAIT,
            },
        }
    }

    pub fn stage(&self) -> Stage {
        match &self.state {
            State::Flushing { .. }
            | State::Loading { .. }
            | State::Entering { leave: None, .. } => Stage::Joining,
            State::InWorld { .. } => Stage::InWorld,
            State::Entering { .. }
            | State::Going { .. }
            | State::Leaving { .. }
            | State::Closed { .. }
            | State::Saving { .. } => Stage::Leaving,
            State::Out(why) => Stage::Out(why.clone()),
        }
    }

    /// The game's output while it is entering or in the world.
    pub fn sink(&self) -> Option<&MemSink> {
        match &self.state {
            State::Entering { sink, .. } | State::InWorld { sink } => Some(sink),
            _ => None,
        }
    }

    /// Its own spawn arrived.
    pub fn entered(&mut self) {
        if let State::Entering { sink, leave, .. } = &self.state {
            self.state = match leave {
                Some(why) => self.going(why.clone()),
                None => State::InWorld { sink: sink.clone() },
            };
        }
    }

    /// Starts to leave, to end as `why`. Nothing when it is leaving or out already.
    pub fn leave(&mut self, why: Out) {
        match &mut self.state {
            // the game does not know it yet
            State::Flushing { .. } | State::Loading { .. } => self.state = State::Out(why),
            State::Entering { leave, .. } => {
                leave.get_or_insert(why);
            }
            State::InWorld { sink } => {
                self.state = if sink.closed().is_some() {
                    self.closed(why)
                } else {
                    self.going(why)
                };
                self.step();
            }
            _ => {}
        }
    }

    fn going(&self, why: Out) -> State {
        State::Going {
            until: Limit::new(self.parts.now(), GAME_TICKS),
            why,
        }
    }

    fn closed(&self, why: Out) -> State {
        State::Closed {
            until: Limit::new(self.parts.now(), CLOSED_TICKS),
            why,
        }
    }

    /// Lets go of this session only, whatever became of it. Outside of town the game leaves the avatar of a lost
    /// session standing for a while, so this is for a session that never answered.
    fn lose_session(&self) {
        let _ = self.parts.game.try_send(GameInput::SessionLost {
            session: self.session,
            cause: LostCause::PeerClosed,
        });
    }

    /// Looks once at whatever is awaited. Never waits.
    pub fn step(&mut self) {
        let now = self.parts.now();
        let state = std::mem::replace(&mut self.state, State::Out(Out::Left));
        self.state = self.next(state, now);
    }

    fn next(&mut self, state: State, now: u64) -> State {
        let refused = |why: String| State::Out(Out::Refused(why));
        // the game thread has ended: what it was asked and did not answer stays unanswered. Its own last saves are
        // queued by then
        let stopped = self.parts.game.is_disconnected();
        match state {
            State::Flushing { mut saved, until } => match look(&mut saved) {
                Some(Ok(_)) => State::Loading {
                    load: self.read(),
                    until,
                },
                Some(Err(e)) => refused(format!("saves before the join: {e}")),
                None if Instant::now() > until => {
                    refused("saves before the join: the database is too slow".to_owned())
                }
                None => State::Flushing { saved, until },
            },
            State::Loading { mut load, until } => match look(&mut load) {
                Some(Ok(l)) => self.enter(l, now),
                // many log in at once and the reader's queue is full: asked again, not refused
                Some(Err(e)) if e.kind == DbErrorKind::Busy && Instant::now() <= until => {
                    State::Loading {
                        load: self.read(),
                        until,
                    }
                }
                Some(Err(e)) => refused(format!("reading the character: {e}")),
                None if Instant::now() > until => {
                    refused("reading the character: the database is too slow".to_owned())
                }
                None => State::Loading { load, until },
            },
            State::Entering { sink, until, leave } => {
                if let Some(r) = sink.closed() {
                    self.closed(
                        leave
                            .unwrap_or(Out::Refused(format!("the game closed the session: {r:?}"))),
                    )
                } else if let (true, Some(why)) = (sink.released(), &leave) {
                    // it was not let in, and does not want to be any more
                    State::Out(why.clone())
                } else if sink.released() {
                    // a refused join only drops the sink; the reason goes to the gateway's event queue
                    refused(
                        "the game refused the join (the account is online already, or the server is stopping)"
                            .to_owned(),
                    )
                } else if stopped {
                    refused("the game has stopped".to_owned())
                } else if until.over(now) {
                    // it may still come in: then it goes again
                    self.lose_session();
                    refused("the game did not answer in time".to_owned())
                } else {
                    State::Entering { sink, until, leave }
                }
            }
            State::InWorld { sink } => match sink.closed() {
                Some(r) => self.closed(Out::Ended(format!("{r:?}"))),
                None if stopped => self.save(Out::Ended("the game has stopped".to_owned())),
                None if sink.dropped() > 0 => self.going(Out::Ended(
                    "messages were lost: it was not stepped for too long".to_owned(),
                )),
                None => State::InWorld { sink },
            },
            State::Going { until, why } => {
                // an immediate leave (`KickReason::GmKick`): a lost session would leave the avatar standing for a while
                let (reply, gone) = reply_pair();
                let input = GameInput::KickAccount {
                    account: self.account,
                    reason: KickReason::GmKick,
                    reply: Some(reply),
                };
                match self.parts.game.try_send(input) {
                    Ok(()) => State::Leaving {
                        gone,
                        until: Limit::new(now, GAME_TICKS),
                        why,
                    },
                    Err(flume::TrySendError::Full(_)) if until.over(now) => State::Out(
                        Out::NotSaved("the game's inbox is full: it is still online".to_owned()),
                    ),
                    Err(flume::TrySendError::Full(_)) => State::Going { until, why },
                    Err(flume::TrySendError::Disconnected(_)) => self.save(why),
                }
            }
            State::Leaving { why, .. } if stopped => self.save(why),
            State::Leaving { gone, until, why } => match gone.try_recv() {
                // the answer comes after the avatar is gone and its final save is queued
                Ok(_) | Err(ReplyError::Disconnected) => self.save(why),
                Err(ReplyError::Empty) if until.over(now) => State::Out(Out::NotSaved(
                    "the game did not let it go in time".to_owned(),
                )),
                Err(ReplyError::Empty) => State::Leaving { gone, until, why },
            },
            State::Closed { until, why } if stopped || until.over(now) => self.save(why),
            State::Saving {
                mut saved,
                until,
                why,
            } => match look(&mut saved) {
                Some(Ok(_)) if self.parts.persist.is_poisoned(self.account) => {
                    State::Out(Out::NotSaved("the final save failed".to_owned()))
                }
                Some(Ok(_)) => State::Out(why),
                Some(Err(e)) => State::Out(Out::NotSaved(format!("the final save: {e}"))),
                None if Instant::now() > until => State::Out(Out::NotSaved(
                    "the final save: the database is too slow".to_owned(),
                )),
                None => State::Saving { saved, until, why },
            },
            same @ (State::Closed { .. } | State::Out(_)) => same,
        }
    }

    fn save(&self, why: Out) -> State {
        State::Saving {
            saved: barrier(&self.parts),
            until: Instant::now() + DB_WAIT,
            why,
        }
    }

    fn read(&self) -> Asked<CharacterLoad> {
        let (persist, account, character) =
            (self.parts.persist.clone(), self.account, self.character);
        Box::pin(async move {
            persist
                .read(move |c| queries::load_character(c, account, character))
                .await
        })
    }

    /// Asks the game to take the character in, as an ordinary player.
    fn enter(&mut self, load: CharacterLoad, now: u64) -> State {
        self.name.clone_from(&load.identity.name);
        self.world = WorldId(load.row.world_id);
        let sink = MemSink::new(self.parts.telemetry.clone());
        let req = JoinRequest {
            session: self.session,
            account: self.account,
            authority: Authority::from_db_byte(b'F'),
            character: Box::new(load),
            sink: Box::new(sink.clone()),
            client_build: "ours-bots".to_owned(),
        };
        match self.parts.game.try_send(GameInput::Join(Box::new(req))) {
            Ok(()) => State::Entering {
                sink,
                until: Limit::new(now, GAME_TICKS),
                leave: None,
            },
            Err(flume::TrySendError::Full(_)) => {
                State::Out(Out::Refused("the game's inbox is full".to_owned()))
            }
            Err(flume::TrySendError::Disconnected(_)) => {
                State::Out(Out::Refused("the game has stopped".to_owned()))
            }
        }
    }
}

impl Drop for Login {
    /// A body that is dropped in the world leaves it, without anyone waiting for the save.
    fn drop(&mut self) {
        match &self.state {
            // the avatar online on the account may be somebody else's
            State::Entering { .. } => self.lose_session(),
            State::InWorld { sink } if sink.closed().is_some() => {}
            State::InWorld { .. } | State::Going { .. } => {
                let _ = self.parts.game.try_send(GameInput::KickAccount {
                    account: self.account,
                    reason: KickReason::GmKick,
                    reply: None,
                });
            }
            _ => {}
        }
    }
}

/// Resolves once every save queued before it is committed. The writer works through its queue in order, so an empty
/// batch does it (upstream's own `flush` answers either the game thread or a blocked one).
fn barrier(parts: &Parts) -> Asked<AtomicOutcome> {
    let persist = parts.persist.clone();
    // `call` queues the batch when it is first looked at: look now, not a step later
    let mut asked: Asked<AtomicOutcome> = Box::pin(async move {
        persist
            .call(AtomicBatch::of_ops(
                AtomicKind::Other("ours.bots"),
                Vec::new(),
            ))
            .await
    });
    match look(&mut asked) {
        Some(answer) => Box::pin(std::future::ready(answer)),
        None => asked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_bots_sessions_are_theirs() {
        for theirs in [FIRST_SESSION, FIRST_SESSION - 1, LAST_SESSION] {
            assert!(is_bot_session(SessionId(theirs)), "{theirs}");
        }
        // the gateway counts up from 1 and the actors down from half the range; 0 is "no session"
        let others = [
            0,
            1,
            LAST_SESSION - 1,
            FIRST_SESSION + 1,
            u64::MAX / 2,
            u64::MAX,
        ];
        for other in others {
            assert!(!is_bot_session(SessionId(other)), "{other}");
        }
        // what a login really takes
        assert!(is_bot_session(SessionId(
            NEXT_SESSION.load(Ordering::Relaxed)
        )));
    }
}
