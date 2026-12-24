//! The body: one bot as a player inside the server. It joins, keeps the view of what the bot sees, and sends its
//! actions. It decides nothing and never blocks (#160).
//!
//! One tick of one bot, on whichever thread it is the bot's turn:
//!
//! ```text
//! body.step();                                    // takes in what the server sent
//! if let Some(view) = body.view() {
//!     let actions = brain.step(view);
//!     body.act(&actions);                         // also when there are none: it marks the view as seen
//! }
//! ```
//!
//! A [`Body`] is one login. Once its [`Stage`] is [`Stage::Out`] it stays there; the next login is a new body.

pub mod act;
pub mod join;
pub mod view;

pub use view::cast_of;

pub use join::{Out, Stage, is_bot_session};

use crate::types::{Actions, Ended, View};
use act::{Hands, Link};
use flyff_common::rt::reply::ReplyError;
use flyff_common::rt::{ReplyRx, Telemetry, reply_pair};
use flyff_common::{AccountId, CharacterId, ObjId};
use flyff_data::GameData;
use flyff_db::PersistHandle;
use flyff_game::GameInput;
use flyff_game::admin::{AdminConnId, AdminQuery, AdminQueryResult, AdminViewOp};
use flyff_game::input::AdminOutput;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use flyff_sim::anim::motion_table::MotionTable;
use flyff_sim::bounds::ModelBounds;
use join::Login;
use ours_actor::Host;
use prost::Message as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use view::{Eyes, FRAMES_PER_TICK};

/// A bot that stands still and does nothing asks for its position this often, in ticks. Else at every tick.
const IDLE_FIX: u64 = 5;

/// The parts of the running server that a body uses. Cheap to clone, and all bodies share them.
#[derive(Clone)]
pub struct Parts {
    /// The game's inbox.
    pub game: flume::Sender<GameInput>,
    /// The database.
    pub persist: PersistHandle,
    /// The loaded game data.
    pub data: Arc<GameData>,
    /// The tick counter.
    pub telemetry: Arc<Telemetry>,
    /// How big the monsters are (`ServerDerived::bounds`): how near one has to go to reach them. Without it all are
    /// taken to be as big as a player.
    pub bounds: Option<Arc<ModelBounds>>,
    /// How long the animations are (`ServerDerived::motions`): when a cast is over. Without it each cast is taken to be as
    /// long as the longest ([`Parts::with_motions`]).
    pub motions: Option<Arc<MotionTable>>,
}

impl Parts {
    /// The parts of `host`.
    pub fn of(host: &dyn Host, bounds: Option<Arc<ModelBounds>>) -> Self {
        Self {
            game: host.game(),
            persist: host.persist(),
            data: host.data(),
            telemetry: host.telemetry(),
            bounds,
            motions: None,
        }
    }

    /// With the server's motion table.
    #[must_use]
    pub fn with_motions(mut self, motions: Option<Arc<MotionTable>>) -> Self {
        self.motions = motions;
        self
    }

    /// The last tick started.
    fn now(&self) -> u64 {
        self.telemetry.tick.load(Ordering::Relaxed)
    }

    /// The frame the world is at: a tick that is over has run all its frames.
    fn frame(&self, tick: u64) -> u64 {
        let t = &self.telemetry;
        let over =
            t.last_tick_end_ns.load(Ordering::Acquire) >= t.tick_start_ns.load(Ordering::Acquire);
        (tick + u64::from(over)) * FRAMES_PER_TICK
    }
}

/// A GM line that was run for the bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineEnd {
    /// The line.
    pub line: String,
    /// What it answered, or why it did not run.
    pub answer: Result<Vec<String>, String>,
}

/// One bot as a player inside the server, for one login. Nothing in it waits.
pub struct Body {
    parts: Parts,
    login: Login,
    link: Link,
    /// Since its own spawn arrived.
    eyes: Option<Eyes>,
    hands: Hands,
    /// Actions that ended since the brain was last asked.
    ended: Vec<Ended>,
    /// The bot's own position, asked for in this tick.
    asked: Option<(u64, ReplyRx<AdminQueryResult>)>,
    lines: Vec<(String, ReplyRx<AdminOutput>)>,
    line_ends: Vec<LineEnd>,
}

impl Body {
    /// Starts to join as the saved `character` of `account`: an ordinary player without GM rights. [`Body::step`] does
    /// the rest. A join that is refused ends as [`Out::Refused`] and is not tried again.
    pub fn join(parts: Parts, account: AccountId, character: CharacterId) -> Self {
        let login = Login::new(parts.clone(), account, character);
        Self {
            link: Link {
                game: parts.game.clone(),
                session: login.session,
                character,
                name: String::new(),
                seq: 0,
                grants: 0,
            },
            parts,
            login,
            eyes: None,
            hands: Hands::default(),
            ended: Vec::new(),
            asked: None,
            lines: Vec::new(),
            line_ends: Vec::new(),
        }
    }

    /// Where it is on its way in or out.
    pub fn stage(&self) -> Stage {
        self.login.stage()
    }

    /// What the bot sees, as of the last [`Body::step`]; `None` unless it is in the world.
    pub fn view(&self) -> Option<&View> {
        match self.stage() {
            Stage::InWorld => self.eyes.as_ref().map(|e| &e.view),
            _ => None,
        }
    }

    /// Starts to leave the world: the avatar goes at once, and [`Stage::Out`] comes when everything it had is saved.
    /// Pending actions are dropped.
    pub fn leave(&mut self) {
        self.login.leave(Out::Left);
    }

    /// Takes in what the server sent since the last call and moves on whatever is under way. Once a tick; more often
    /// does no harm. Returns at once.
    pub fn step(&mut self) -> Stage {
        if let Err(why) = self.take_messages() {
            self.login.leave(Out::Ended(why));
        }
        // after the messages: a session that was closed is done once they are read
        self.login.step();
        self.take_answers();
        if self.stage() == Stage::InWorld
            && let Some(eyes) = &mut self.eyes
        {
            let tick = self.parts.now();
            eyes.look(tick, self.parts.frame(tick));
            let notes = eyes.take_notes();
            self.hands.tick(
                &notes,
                &self.parts.data,
                eyes,
                &mut self.link,
                &mut self.ended,
            );
            eyes.view.ended.append(&mut self.ended);
            self.show_pending();
            self.ask_position();
        }
        self.stage()
    }

    /// Takes the brain's answer to the view. Call it after every look of the brain, with no actions too: what ended is
    /// shown until then.
    pub fn act(&mut self, actions: &Actions) {
        if self.stage() != Stage::InWorld {
            return;
        }
        let Some(eyes) = &mut self.eyes else { return };
        eyes.view.ended.clear();
        for a in actions.as_slice() {
            self.hands.take(*a, eyes, &mut self.link, &mut self.ended);
        }
        self.show_pending();
        self.ask_position();
    }

    /// Runs a GM line for the bot, as the server's owner (the bot itself has no GM rights), without waiting for the
    /// answer: [`Body::take_line_ends`]. `false`: not in the world, or the game's inbox is full.
    pub fn run_line(&mut self, line: &str) -> bool {
        if self.stage() != Stage::InWorld {
            return false;
        }
        let Some(rx) = self.link.line(line) else {
            return false;
        };
        self.lines.push((line.to_owned(), rx));
        true
    }

    /// The GM lines that were answered since the last call.
    pub fn take_line_ends(&mut self) -> Vec<LineEnd> {
        std::mem::take(&mut self.line_ends)
    }

    fn show_pending(&mut self) {
        if let Some(eyes) = &mut self.eyes {
            eyes.view.pending.clear();
            eyes.view.pending.extend(self.hands.pending());
        }
    }

    /// Folds the new batches, and the answer about the bot's own position at its place among them. An error: a batch
    /// did not decode, so the view cannot be trusted any more.
    fn take_messages(&mut self) -> Result<(), String> {
        let Some(sink) = self.login.sink() else {
            return Ok(());
        };
        let sink = sink.clone();
        // the position first: a batch that comes in between is newer
        let mut fix = self.take_fix();
        let batches = sink.take();
        for (tick, bytes) in batches {
            // asked at the start of a tick: newer than all messages of the ticks before, older than those of its own
            if let (Some((at, d)), Some(eyes)) = (&fix, &mut self.eyes)
                && *at <= tick
            {
                eyes.fixed(*at, d);
                fix = None;
            }
            let batch = pb::ServerBatch::decode(bytes)
                .map_err(|e| format!("a batch of tick {tick} did not decode: {e}"))?;
            for m in batch.msgs {
                match m.msg {
                    None => {}
                    Some(Msg::SpawnSelf(s)) => self.spawned(tick, m.obj_id, &s)?,
                    Some(msg) => {
                        if let Some(eyes) = &mut self.eyes {
                            eyes.fold(tick, m.obj_id, msg);
                        }
                    }
                }
            }
        }
        if let (Some((at, d)), Some(eyes)) = (fix, &mut self.eyes) {
            eyes.fixed(at, &d);
        }
        Ok(())
    }

    /// The bot's own spawn: the join, or its arrival in another world.
    fn spawned(&mut self, tick: u64, id: u32, spawn: &pb::SpawnSelf) -> Result<(), String> {
        let world = match &self.eyes {
            // `Replace` said which
            Some(e) => e.view.me.place.world,
            None => self.login.world,
        };
        let mut eyes = Eyes::new(
            Arc::clone(&self.parts.data),
            (self.parts.bounds.clone(), self.parts.motions.clone()),
            world,
            tick,
            id,
            spawn,
        )
        .ok_or("the bot's own spawn was not complete")?;
        if let Some(old) = self.eyes.take() {
            eyes.go_on_from(old);
        }
        self.eyes = Some(eyes);
        self.link.name.clone_from(&self.login.name);
        self.login.entered();
        Ok(())
    }

    fn take_answers(&mut self) {
        let ends = &mut self.line_ends;
        self.lines.retain(|(line, rx)| match act::answer(rx) {
            Some(answer) => {
                ends.push(LineEnd {
                    line: line.clone(),
                    answer,
                });
                false
            }
            None => true,
        });
    }

    /// Asks the game where the bot is and how much HP it can have: upstream's read-only query, answered in the next
    /// tick. No message tells either ([`view`]).
    fn ask_position(&mut self) {
        let Some(eyes) = &self.eyes else { return };
        let now = eyes.view.tick;
        let moving = now.saturating_sub(eyes.moved_at) < IDLE_FIX;
        let due = now.saturating_sub(eyes.fix.tick) >= IDLE_FIX;
        if self.asked.is_some() || !(self.hands.needs_fix() || moving || due) {
            return;
        }
        let (reply, answer) = reply_pair();
        let sent = self.parts.game.try_send(GameInput::AdminView {
            conn: AdminConnId(0),
            op: AdminViewOp::Query {
                q: AdminQuery::InspectObject(ObjId(eyes.view.me.id.0)),
                reply,
            },
        });
        if sent.is_ok() {
            self.asked = Some((now, answer));
        }
    }

    /// The answer, with the tick it was given in: the one after the question.
    fn take_fix(&mut self) -> Option<(u64, Box<flyff_game::admin::events::EntityDetail>)> {
        let (tick, rx) = self.asked.take()?;
        match rx.try_recv() {
            Ok(AdminQueryResult::Object(d)) => Some((tick + 1, d)),
            // gone for a moment (between two worlds): asked again
            Ok(_) | Err(ReplyError::Disconnected) => None,
            Err(ReplyError::Empty) => {
                self.asked = Some((tick, rx));
                None
            }
        }
    }
}
