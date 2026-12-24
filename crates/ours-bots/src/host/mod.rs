//! The host: runs all bots on a few threads, one step per bot and tick (#164).
//!
//! - [`config`]: the switch, `[bots]` in `<home>/ours.toml`.
//! - [`gate`]: who is online: the bots near a real player.
//! - [`status`]: what the admin panel sees and changes of them.
//! - [`run`]: the brains it gives them, and what those share.
//!
//! **Threads.** One for each [`BOTS_A_THREAD`] bots, at most [`MAX_THREADS`], steps the bots that are online once a
//! tick. One more, the director, decides who is online: it asks the server every few seconds where everybody is, logs
//! bots in and out, and writes down what is to be remembered. A third works only at the start: it finds or makes the
//! bots' characters ([`Roster::open`]), which takes long the first time.
//!
//! **The server's stop.** The bots have to be out before the game stops, or nobody can tell whether they were saved. The
//! server does not call anyone before it stops, so the director watches its state: as soon as a shutdown is asked for,
//! all bots log out, while the countdown runs (`server.shutdown_countdown_s`, or what the administrator said). When the
//! countdown is cancelled they come back. When nobody else is online the countdown is for nobody: once the last bot is
//! out the server is asked to stop at once ([`Alone`]). A shutdown without a countdown closes everybody within a tick; the server
//! then saves the bots as it saves its players.
//!
//! **The start of a new bot** counts as given only when the database has it. The server saves a character every 90
//! seconds; what a bot wears before that is lost when the server is killed, and the bots' file must not say otherwise.
//! It is given out of everybody's sight, in the [`NURSERY`]; then the bot goes to where it belongs.
//!
//! **Where a bot lives** (`Lives`, [`crate::roster::bands`]). Each has a home ground of its level. While it is logged out it
//! counts as being there, and there it comes in, wherever it left the world. Without a ground that has room it stays away until
//! one has. A bot that has outgrown its ground, by hunting or by its time away, gets another one before it logs in. At every
//! login ([`Arrival`]) it is told its EXP ceiling first, and then gets the EXP for its time away. Only then it has a brain.
//!
//! **A start that nobody can have** (`Cell::waits`). The server gives no first job a level above 60. A new bot whose start asked
//! for that would log in, fail and come back for ever. None is dealt since [`Start::of`] gives the second job from level 60 on;
//! should one come up all the same, it stays away and takes no place on a hunting ground. It stays a bot that has never been in
//! the game, and is dealt anew at every start of the server.

pub mod config;
pub mod gate;
pub mod run;
pub mod status;

use crate::body::{Body, Out, Parts, Stage};
use crate::brain::{Shared, kit, supplies};
use crate::roster::accounts::Trouble;
use crate::roster::bands::{self, Away, Home, Homes, Progress, Spot};
use crate::roster::classes::{FIRST_JOB_LEVEL, job_name, job_top};
use crate::roster::levels::{Piece, Start};
use crate::roster::{self, Bot, NURSERY, Roster, Wanted, same_place};
use crate::types::{Action, Actions, Area, BagItem, Brain, Me, Place, View};
use config::Config;
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::neuz::{PARTS_LWEAPON, PARTS_RWEAPON};
use flyff_common::rt::{HealthState, ReplyRx, Telemetry, reply::ReplyError, reply_pair};
use flyff_common::{CharacterId, WorldId};
use flyff_data::GameData;
use flyff_db::{DbError, PersistHandle, queries};
use flyff_game::GameInput;
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput};
use flyff_rules::names::NameLimits;
use gate::{Gate, Wish};
use ours_actor::Host;
use parking_lot::Mutex;
use status::Status;
use std::collections::HashSet;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Log target.
pub const TARGET: &str = "ours::bots";

/// So many bots share a thread, up to [`MAX_THREADS`]. The bodies would need no second one (50 take under 1 ms of a tick's
/// 67, #160); this leaves room for brains, whose slowest steps (a search for a route) take many milliseconds.
pub const BOTS_A_THREAD: usize = 25;
/// The most threads that step bots.
pub const MAX_THREADS: usize = 4;

/// Ticks between two looks at where everybody is: 3 seconds.
const LOOK_EVERY: u64 = 45;
/// Ticks between two logins: 3 a second.
const LOGIN_EVERY: u64 = 5;
/// Ticks before a bot that failed tries again: 15 seconds. The character of a lost session stays online for about 10,
/// and nobody else can log in as it until then. Twice as long after each further failure, up to 32 times (8 minutes).
const RETRY_AFTER: u64 = 225;
const MAX_DOUBLINGS: u32 = 5;
/// A bot that has been in the world this long, in ticks (5 minutes), is well: earlier failures are forgotten.
const WELL_AFTER: u64 = 4500;
/// Ticks for one thing of a bot's start (its level, its penya, an item, putting it on) to show.
const GIFT_TICKS: u64 = 60;
/// Ticks until all of it is saved (30 seconds), and between two looks into the database.
const SAVED_WITHIN: u64 = 450;
const SAVED_LOOK: u64 = 8;
/// Ticks between two tries to write the bots' file, when something is not in it yet: 15 seconds.
const SAVE_AGAIN: u64 = 225;
/// Ticks until the bots without a home look for one again: 30 seconds.
const HOMES_EVERY: u64 = 450;
/// So far around its home ground a bot is at home, metres: it is not put anywhere.
const YARD_M: f32 = 30.0;

/// Ticks without a swing before a bot leaves the world. A character that is saved in the middle of a swing keeps it, and
/// cannot move after its next login (measured: 4 ticks after a hit is too soon, 8 are enough).
const CALM_TICKS: u64 = 15;
/// It leaves after this long in any case. A swing that never lands is given up by the body after 4 seconds.
const CALM_WAIT: Duration = Duration::from_secs(6);

/// How long the bots may take to log out when the host itself is stopped. The server's own stop never waits for it.
const STOP_WAIT: Duration = Duration::from_secs(8);
/// The host's threads look this often whether there is something to do: the director, a thread with bots online, and one
/// without.
const DIRECTOR_NAP: Duration = Duration::from_millis(10);
const BUSY_NAP: Duration = Duration::from_millis(2);
const IDLE_NAP: Duration = Duration::from_millis(50);
/// A server that does not tick: its bots are stepped this often all the same, as they have limits in real time.
const NO_TICK: Duration = Duration::from_millis(200);

/// Makes the brain of a bot, a new one for each login. It is called, and the brain runs, on the thread that steps the
/// bot, never on the game's. What all brains share is made once by whoever makes this, and kept in it.
pub type NewBrain = Arc<dyn Fn(&Bot) -> Box<dyn Brain> + Send + Sync>;

/// What all brains share, as soon as it is made: the host needs its hunting grounds.
pub type SharedOf = Arc<dyn Fn() -> Option<Arc<Shared>> + Send + Sync>;

/// The bots' brains, and the hunting grounds their homes are on.
#[derive(Clone)]
pub struct Brains {
    /// Makes them.
    pub new: NewBrain,
    /// No bot logs in before it is there. `None`: there are no homes, and a bot comes back where it left the world.
    pub shared: Option<SharedOf>,
}

impl From<NewBrain> for Brains {
    /// Without homes.
    fn from(new: NewBrain) -> Self {
        Self { new, shared: None }
    }
}

/// Asks the server to stop now. Called when its shutdown was asked for, all bots are out and nobody else is in the world.
/// Whoever makes it sees to it that nobody is about to come in, and that it stays the shutdown that was asked for.
pub type Alone = Box<dyn Fn() + Send>;

/// A brain that does nothing: the bot stands where it is. For tests of the host alone; the server's bots have
/// [`run::Hunting`].
pub struct Stand;

impl Brain for Stand {
    fn step(&mut self, _: &View) -> Actions {
        Actions::none()
    }
}

// ---- the handle ----

/// The running bots. Dropping it logs them out and ends its threads.
pub struct BotHost {
    stop: Arc<AtomicBool>,
    director: Option<JoinHandle<()>>,
}

impl BotHost {
    /// Starts the bots of `config` (its switch is the caller's matter) and returns at once. `limits` are the server's own
    /// for players' names, `home` is the server's home, where the bots are remembered.
    pub fn start(
        parts: Parts,
        limits: NameLimits,
        home: &Path,
        config: &Config,
        brains: impl Into<Brains>,
        alone: Alone,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let director = Director {
            parts,
            limits,
            home: home.to_owned(),
            wanted: Wanted {
                count: config.count,
                level_lowest: config.level_lowest,
                level_spread: config.level_spread,
                shares: config.shares,
                finery: config.finery,
            },
            status: Status::begin(home, config),
            band: config.level_band,
            reset: config.reset,
            brains: brains.into(),
            alone,
            stop: Arc::clone(&stop),
        };
        let thread = std::thread::Builder::new()
            .name("ours-bots".to_owned())
            .spawn(move || director.run())?;
        Ok(Self {
            stop,
            director: Some(thread),
        })
    }

    /// Its threads have ended: the server has stopped, or there was no bot to run.
    pub fn ended(&self) -> bool {
        self.director.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Logs all bots out, waits for their final saves and ends the threads, within about ten seconds whatever happens.
    pub fn stop(mut self) {
        self.end();
    }

    fn end(&mut self) {
        self.stop.store(true, Ordering::Release);
        let Some(thread) = self.director.take() else {
            return;
        };
        // the director has its own limits; this one is for a file or a database that hangs
        if !ends_within(&thread, STOP_WAIT + Duration::from_secs(3)) {
            tracing::error!(target: TARGET, "the playerbots did not stop in time: left behind");
        } else if thread.join().is_err() {
            tracing::error!(target: TARGET, "the playerbots' director had panicked");
        }
    }
}

impl Drop for BotHost {
    fn drop(&mut self) {
        self.end();
    }
}

fn ends_within<T>(thread: &JoinHandle<T>, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    while !thread.is_finished() {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

// ---- the bots, as the threads share them ----

/// One bot. The director and its worker lock it for a moment each.
struct Cell {
    bot: Bot,
    /// Its login, while there is one.
    player: Option<Player>,
    /// How it was last seen in the world.
    seen: Option<Seen>,
    /// The level at whose start its EXP stops.
    ceiling: Option<u32>,
    /// Its home ground; [`Bot::place`] is the entry of it then.
    home: Option<Area>,
    /// Where on it the bot is put: not all that live there on one spot.
    spot: Option<Place>,
    /// No ground has room for it: it stays away.
    homeless: bool,
    /// Out of the world since this tick, and not given the EXP for that yet.
    away: Option<u64>,
    /// It has its whole start and a save was asked for. The bot waits until that is in the database and written down.
    given: bool,
    /// Its last login ended so.
    out: Option<Out>,
}

/// How a bot was when it was last looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    place: Place,
    at: Progress,
    job: u32,
}

impl Seen {
    fn of(me: &Me) -> Self {
        Self {
            place: me.place,
            at: Progress {
                level: me.level,
                exp: me.exp,
            },
            job: me.job,
        }
    }
}

/// One login of one bot.
struct Player {
    body: Body,
    /// What comes before everything else; `None` once it is done.
    arrival: Option<Arrival>,
    /// Since it is in the world and has its start.
    brain: Option<Box<dyn Brain>>,
    gift: Gift,
    /// It has to leave because of this.
    trouble: Option<String>,
    /// It is to leave as soon as it is safe, since then ([`Player::leave`]).
    leaving: Option<Instant>,
    /// The last tick it was swinging in.
    swung: Option<u64>,
}

impl Player {
    /// Sends the bot out of the world, whatever the reason. The one way for all: its brain is not asked any more, and it
    /// goes once [`Player::may_go`] says so.
    fn leave(&mut self) {
        self.leaving.get_or_insert_with(Instant::now);
    }

    /// Takes note of a swing, a shot or a cast: asked for, under way, or just ended.
    fn watch_swings(&mut self) {
        if let Some(v) = self.body.view()
            && (v.pending.iter().any(is_swing) || v.ended.iter().any(|e| is_swing(&e.action)))
        {
            self.swung = Some(v.tick);
        }
    }

    /// It is safe to leave now, or it has waited for that long enough.
    fn may_go(&self, since: Instant) -> bool {
        since.elapsed() > CALM_WAIT
            || self.body.view().is_none_or(|v| {
                self.swung
                    .is_none_or(|t| v.tick.saturating_sub(t) >= CALM_TICKS)
            })
    }
}

/// What a bot does not leave the world in the middle of.
fn is_swing(action: &Action) -> bool {
    matches!(
        action,
        Action::Attack { .. }
            | Action::Shoot { .. }
            | Action::WandAttack { .. }
            | Action::CastSkill { .. }
    )
}

struct Crew {
    cells: Vec<Mutex<Cell>>,
    brains: Brains,
    telemetry: Arc<Telemetry>,
    done: AtomicBool,
}

impl Cell {
    fn new(bot: Bot) -> Self {
        Self {
            bot,
            player: None,
            seen: None,
            ceiling: None,
            home: None,
            spot: None,
            homeless: false,
            away: None,
            given: false,
            out: None,
        }
    }

    /// It is new, and the server would not give it the start it was dealt: that job never has such a level. A safety net:
    /// [`Start::of`] deals no such start.
    fn waits(&self) -> bool {
        let start = &self.bot.start;
        self.bot.new && start.level > job_top(start.job)
    }

    /// Where the bot is by the time it logs in at tick `now`, and the EXP it gets for the time until then.
    fn grown(&self, away: &Away, now: u64) -> (Progress, i64) {
        let level = if self.bot.new {
            self.bot.start.level
        } else {
            self.bot.level
        };
        let (at, job) = match self.seen {
            Some(s) => (s.at, s.job),
            // not looked at since the server's start
            None => (Progress { level, exp: 0 }, self.bot.job),
        };
        let top = job_top(job);
        let stop = self.ceiling.map_or(top, |c| c.min(top));
        let ticks = self.away.map_or(0, |since| now.saturating_sub(since));
        away.gain(at, ticks, Some(stop))
    }

    /// One tick of the bot.
    fn step(&mut self, brains: &Brains) {
        let Some(player) = &mut self.player else {
            return;
        };
        if let Stage::Out(why) = player.body.step() {
            self.out = Some(match player.trouble.take() {
                Some(trouble) => Out::Ended(trouble),
                None => why,
            });
            self.player = None;
            return;
        }
        player.watch_swings();
        if let Some(since) = player.leaving {
            if player.may_go(since) {
                player.body.leave();
            } else {
                player.body.act(&Actions::none());
            }
        }
        let Some(view) = player.body.view() else {
            return;
        };
        self.seen = Some(Seen::of(&view.me));
        if player.leaving.is_some() {
            return;
        }
        let actions = if let Some(arrival) = &mut player.arrival {
            match arrival.next(&view.me, view.tick) {
                Next::Line(line) => {
                    if !player.body.run_line(&line) {
                        arrival.asked = None;
                    }
                }
                Next::Failed(why) => {
                    player.trouble = Some(format!("it could not settle in: {why}"));
                    player.leave();
                    return;
                }
                Next::Done => {
                    player.arrival = None;
                    self.away = None;
                }
                Next::Wait | Next::Do(_) => {}
            }
            Actions::none()
        } else if self.given {
            Actions::none()
        } else if self.bot.new {
            let home = self.spot.unwrap_or(self.bot.place);
            if player.gift.may_pack(&self.bot.start, &view.me)
                && let Some(shared) = brains.shared.as_ref().and_then(|s| s())
            {
                let food = supplies::first(&shared, &view.me, &self.bot.identity);
                self.bot.start.gear.extend(food.into_iter().map(in_bag));
            }
            match player.gift.next(&self.bot.start, home, &view.me, view.tick) {
                // the director sees to the rest, and then the bot is not new any more
                Next::Done => {
                    let save = format!("/save {}", self.bot.identity.name);
                    self.given = player.body.run_line(&save);
                    Actions::none()
                }
                Next::Wait => Actions::none(),
                Next::Line(line) => {
                    if !player.body.run_line(&line) {
                        // the game's inbox is full
                        player.gift.again();
                    }
                    Actions::none()
                }
                Next::Do(action) => Actions::one(action),
                Next::Failed(why) => {
                    player.trouble = Some(format!("its start could not be given: {why}"));
                    player.leave();
                    return;
                }
            }
        } else {
            player
                .brain
                .get_or_insert_with(|| (brains.new)(&self.bot))
                .step(view)
        };
        player.body.act(&actions);
        player.watch_swings();
        for end in player.body.take_line_ends() {
            match &mut player.arrival {
                Some(arrival) => arrival.answered(end.answer),
                None => player.gift.answered(end.answer),
            }
        }
    }

    /// [`Cell::step`]; a panic in it ends this bot's login and nothing else.
    fn step_guarded(&mut self, brains: &Brains) {
        if catch_unwind(AssertUnwindSafe(|| self.step(brains))).is_err() {
            // a body that is dropped leaves the world
            self.player = None;
            self.out = Some(Out::Ended("it panicked (see the log above)".to_owned()));
        }
    }
}

impl Crew {
    /// Steps every `of`th bot, from number `first`, once a tick, until [`Crew::done`].
    fn work(&self, first: usize, of: usize) {
        let mut ticked = 0;
        let mut stepped = Instant::now();
        let mut busy = false;
        while !self.done.load(Ordering::Acquire) {
            // a tick that has ended: what it sent is there
            let tick = self.telemetry.last_tick_end_ns.load(Ordering::Acquire);
            if tick != ticked || stepped.elapsed() > NO_TICK {
                (ticked, stepped) = (tick, Instant::now());
                busy = false;
                for cell in self.cells.iter().skip(first).step_by(of) {
                    let mut cell = cell.lock();
                    cell.step_guarded(&self.brains);
                    busy |= cell.player.is_some();
                }
            }
            std::thread::sleep(if busy { BUSY_NAP } else { IDLE_NAP });
        }
    }
}

/// How long a bot stays away after a failure that so many others preceded, in ticks.
fn retry_after(failures: u32) -> u64 {
    RETRY_AFTER << failures.min(MAX_DOUBLINGS)
}

/// How many threads step this many bots.
fn threads(bots: usize) -> usize {
    bots.div_ceil(BOTS_A_THREAD).clamp(1, MAX_THREADS)
}

// ---- a login ----

/// What the server does for a bot at each login before it plays, one thing after the other. The order matters: the ceiling
/// comes before any EXP, as every login starts without one, and the level-ups of the time away are seen at home.
#[derive(Default)]
struct Arrival {
    /// Its home ground and the spot there to be put on.
    home: Option<(Area, Place)>,
    /// Not told yet.
    ceiling: Option<u32>,
    /// For its time away; 0: none, or given.
    exp: i64,
    /// What was asked for, and the tick it has to be done by.
    asked: Option<(Step, u64)>,
    failed: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Home,
    Ceiling,
    /// Ends the `/ExpUpStop` that the bots of before #181 had: it is saved with the character. On a server with
    /// `features.exp_stop` the bot would gain nothing for ever, nor would those who hit its monsters.
    NoStop,
    Exp,
}

impl Arrival {
    fn next(&mut self, me: &Me, now: u64) -> Next {
        if let Some(why) = self.failed.take() {
            return Next::Failed(why);
        }
        let away = |(area, _): &(Area, Place)| !is_home(area, me.place);
        let step = if self.home.as_ref().is_some_and(away) {
            Step::Home
        } else if self.ceiling.is_some() {
            Step::Ceiling
        } else if me.exp_stopped {
            Step::NoStop
        } else if self.exp > 0 {
            Step::Exp
        } else {
            return Next::Done;
        };
        // it is there: from now on it may go where it wants
        if step != Step::Home {
            self.home = None;
        }
        if let Some((asked, until)) = self.asked
            && asked == step
        {
            return if now > until {
                Next::Failed(format!("{step:?} did not come"))
            } else {
                Next::Wait
            };
        }
        self.asked = Some((step, now + GIFT_TICKS));
        match (step, self.home, self.ceiling) {
            (Step::Home, Some((_, to)), _) => Next::Line(teleport(to)),
            (Step::Ceiling, _, Some(level)) => Next::Line(format!("/expceiling {level}")),
            (Step::NoStop, ..) => Next::Line("/ExpUpStop".to_owned()),
            (Step::Exp, ..) => Next::Line(format!("/giveexp {}", self.exp)),
            _ => Next::Wait,
        }
    }

    fn answered(&mut self, answer: Result<Vec<String>, String>) {
        let step = self.asked.map(|(step, _)| step);
        match (step, answer) {
            // refused to a dead one: it goes without, and is not sent away over that
            (Some(Step::Exp), answer) => {
                if let Err(why) = answer {
                    tracing::debug!(target: TARGET, "no EXP for the time away: {why}");
                }
                self.exp = 0;
            }
            (_, Err(why)) => self.failed = Some(why),
            (Some(Step::Ceiling), Ok(_)) => self.ceiling = None,
            // these show in the view
            (Some(Step::Home | Step::NoStop) | None, Ok(_)) => {}
        }
    }
}

/// On the ground, or so near to it that nobody would call it another place.
fn is_home(area: &Area, p: Place) -> bool {
    area.world == p.world
        && (area.x1 - YARD_M..=area.x2 + YARD_M).contains(&p.x)
        && (area.z1 - YARD_M..=area.z2 + YARD_M).contains(&p.z)
}

/// The line takes whole metres.
fn teleport(to: Place) -> String {
    format!("/teleport {} {:.0} {:.0}", to.world.0, to.x, to.z)
}

// ---- the start of a new bot ----

/// Gives a new bot its start ([`Start`]), last of all its first supplies ([`supplies::first`]), and takes it out of the nursery, one thing after the other: each is asked for once
/// and has to show in the bot's own view before the next. What is there already is not given again: the start may have
/// been cut short before.
#[derive(Default)]
struct Gift {
    /// What was asked for, and the tick it has to show by.
    asked: Option<(Want, u64)>,
    /// A line answered that it did not run.
    refused: Option<String>,
    /// Its supplies were chosen.
    packed: bool,
}

/// An item of a start that stays in the bag.
fn in_bag((item, count): (u32, u32)) -> Piece {
    Piece {
        item,
        count,
        worn: false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// Its level, and its job with it where the server allows that.
    Level,
    /// Its first job at the very level of the job change.
    Job,
    /// Its penya.
    Penya,
    /// To have nothing in its right hand that is not of its start: this item (by its place in the bag) comes off.
    Bare(u32),
    /// To have so many of this item.
    Item(u32, u32),
    /// To wear it. The second number: how many equal pieces of the start come before it (a Blade's second weapon has one). Both may
    /// be in the bag already, and each is waited for by itself.
    Worn(u32, usize),
    /// To have this piece of its set, by its place in [`Start::kit`].
    Piece(usize),
    /// To wear that one on its part.
    Dressed(usize),
    /// To be where it belongs.
    Home,
}

#[derive(Debug, PartialEq)]
enum Next {
    /// The bot has everything.
    Done,
    Wait,
    /// Run this GM line for it.
    Line(String),
    Do(Action),
    Failed(String),
}

impl Gift {
    /// The first thing that is missing. The order matters:
    ///
    /// - The job comes before the gear, which only that job may wear.
    /// - The journey home comes last: whoever is there sees the bot as it is to be, and a bot that is saved outside of the
    ///   nursery has been saved with everything before it ([`Saving`]).
    fn missing(start: &Start, me: &Me) -> Option<Want> {
        if me.level < start.level {
            return Some(Want::Level);
        }
        if me.job != start.job {
            // its own line only where the one for the level makes a Vagrant. That one sets, it does not add: it may run
            // again
            let by_itself = start.job != JOB_VAGRANT && start.level <= FIRST_JOB_LEVEL;
            return Some(if by_itself { Want::Job } else { Want::Level });
        }
        if me.gold < start.penya {
            return Some(Want::Penya);
        }
        if let Some(b) = in_the_way(start, me) {
            return Some(Want::Bare(b.storage_id));
        }
        let gear = start.gear.iter().enumerate().find_map(|(i, p)| {
            // two equal weapons are two pieces. What stays in the bag may have joined a stack that is there: one will do
            let equal = |q: &&Piece| p.worn && q.worn && q.item == p.item;
            let before = start.gear.iter().take(i).filter(equal).count();
            let held = me.bag.iter().filter(|b| b.item == p.item);
            if held.clone().count() <= before {
                Some(Want::Item(p.item, p.count))
            } else if p.worn && held.filter(|b| b.worn).count() <= before {
                Some(Want::Worn(p.item, before))
            } else {
                None
            }
        });
        let set = || {
            start.kit.iter().enumerate().find_map(|(i, p)| {
                // two equal rings are two pieces: this is the second one when there is one before it
                let equal = |q: &&kit::Piece| (q.item, q.finish) == (p.item, p.finish);
                let before = start.kit.iter().take(i).filter(equal).count();
                let mut held = me.bag.iter().filter(|b| p.is(b));
                if held.clone().count() <= before {
                    Some(Want::Piece(i))
                } else if p.part.is_some() && !held.any(|b| b.part == p.part) {
                    Some(Want::Dressed(i))
                } else {
                    None
                }
            })
        };
        gear.or_else(set)
            .or_else(|| same_place(me.place, NURSERY).then_some(Want::Home))
    }

    /// It has everything but the journey home: now its supplies can be chosen. `true` once for each login. They are given in the
    /// nursery like the rest, so a bot that has left it never gets them again.
    fn may_pack(&mut self, start: &Start, me: &Me) -> bool {
        !self.packed && {
            self.packed = Self::missing(start, me) == Some(Want::Home);
            self.packed
        }
    }

    fn next(&mut self, start: &Start, home: Place, me: &Me, now: u64) -> Next {
        if let Some(why) = self.refused.take() {
            return Next::Failed(why);
        }
        let Some(want) = Self::missing(start, me) else {
            return Next::Done;
        };
        if let Some((asked, until)) = self.asked
            && asked == want
        {
            return if now > until {
                Next::Failed(format!("{want:?} did not come"))
            } else {
                Next::Wait
            };
        }
        self.asked = Some((want, now + GIFT_TICKS));
        match want {
            // up to the level of the job change this line makes Vagrants, whatever job it names
            Want::Level if start.level <= FIRST_JOB_LEVEL => {
                Next::Line(format!("/lv {} {}", job_name(JOB_VAGRANT), start.level))
            }
            Want::Level => Next::Line(format!("/lv {} {}", job_name(start.job), start.level)),
            Want::Job => Next::Line(format!("/npcjob {}", job_name(start.job))),
            // only what is missing: a new character may have some
            Want::Penya => Next::Line(format!("/gg {}", start.penya - me.gold)),
            Want::Bare(storage_id) => Next::Do(Action::TakeOff { storage_id }),
            Want::Item(item, count) => Next::Line(format!("/ci {item} {count}")),
            Want::Worn(item, _) => match me.bag.iter().find(|b| b.item == item && !b.worn) {
                Some(b) => Next::Do(Action::UseItem {
                    storage_id: b.storage_id,
                }),
                None => Next::Wait,
            },
            Want::Piece(i) => match start.kit.get(i) {
                Some(p) => Next::Do(p.gift()),
                None => Next::Wait,
            },
            Want::Dressed(i) => {
                let piece = start.kit.get(i).and_then(|p| Some((p, p.part?)));
                let new = piece.and_then(|(p, part)| {
                    let b = me.bag.iter().find(|b| p.is(b) && !b.worn)?;
                    let storage_id = b.storage_id;
                    Some(Action::Equip { storage_id, part })
                });
                new.map_or(Next::Wait, Next::Do)
            }
            Want::Home => Next::Line(teleport(home)),
        }
    }

    /// The last thing was not asked for after all.
    fn again(&mut self) {
        self.asked = None;
    }

    fn answered(&mut self, answer: Result<Vec<String>, String>) {
        // what did run shows in the view
        if let Err(why) = answer {
            self.refused = Some(why);
        }
    }
}

/// What is in the right hand of a bot that is to have a weapon in each, when it is none of them. A new character has a sword
/// there. The server puts a Blade's next weapon into the left hand then, and the one after that into the left again.
fn in_the_way<'a>(start: &Start, me: &'a Me) -> Option<&'a BagItem> {
    let twice = |i: usize, p: &Piece| {
        let mut later = start.gear.iter().skip(i + 1);
        p.worn && later.any(|q| q.worn && q.item == p.item)
    };
    let two = start.gear.iter().enumerate().any(|(i, p)| twice(i, p))
        || start.kit.iter().any(|p| p.part == Some(PARTS_LWEAPON));
    let of_it = |b: &BagItem| {
        let mut right = start.kit.iter().filter(|p| p.part == Some(PARTS_RWEAPON));
        start.gear.iter().any(|p| p.worn && p.item == b.item) || right.any(|p| p.is(b))
    };
    let right = me.bag.iter().find(|b| b.part == Some(PARTS_RWEAPON));
    right.filter(|b| two && !of_it(b))
}

// ---- where the bots live ----

/// The homes of all bots, once there are hunting grounds.
struct Lives {
    shared: Arc<Shared>,
    homes: Homes,
    away: Away,
}

impl Lives {
    /// Gives every bot a home: those that have one keep it, if it still has room; the others are dealt around them. One that
    /// waits ([`Cell::waits`]) gets none: it would take the place of a bot that can play.
    fn deal(shared: Arc<Shared>, roster: &mut Roster, crew: &Crew, now: u64) -> Self {
        let mut lives = Self {
            homes: Homes::new(crew.cells.len()),
            away: Away::new(&shared.data, &shared.grounds),
            shared,
        };
        for (slot, cell) in crew.cells.iter().enumerate() {
            let cell = cell.lock();
            if cell.waits() {
                continue;
            }
            let home = roster.home(cell.bot.identity.index);
            if let Some(spot) = home.and_then(|h| h.ground) {
                lives.homes.restore(&lives.shared.grounds, slot, spot);
            }
        }
        let mut homeless = 0;
        for (slot, cell) in crew.cells.iter().enumerate() {
            let mut cell = cell.lock();
            if cell.waits() {
                continue;
            }
            lives.settle(slot, &mut cell, roster, now);
            homeless += u32::from(cell.homeless);
        }
        if homeless > 0 {
            tracing::info!(
                target: TARGET,
                "{homeless} playerbots stay away: no hunting ground of their level has room for them now"
            );
        }
        lives
    }

    /// Sees to it that a bot that is out has a home for the level it comes back with, or is homeless. `true`: it is another
    /// one than before.
    fn settle(&mut self, slot: usize, cell: &mut Cell, roster: &mut Roster, now: u64) -> bool {
        let (grown, _) = cell.grown(&self.away, now);
        let who = &cell.bot.identity;
        let before = self.homes.ground(slot);
        let grounds = &self.shared.grounds;
        let who = (who.index, who.personality);
        let after = self.homes.settle(grounds, slot, who, grown.level);
        let ground = after.and_then(|i| grounds.get(i));
        cell.homeless = ground.is_none();
        cell.home = ground.map(|g| g.area);
        let maps = &self.shared.maps;
        cell.spot = after.map(|i| grounds.arrival(maps, i, who.0));
        if let Some(g) = ground {
            cell.bot.place = g.entry;
        }
        if let Some(home) = roster.home(who.0) {
            let ground = ground.map(Spot::of);
            roster.set_home(who.0, Home { ground, ..home });
        }
        before != after
    }
}

// ---- the director ----

struct Director {
    parts: Parts,
    limits: NameLimits,
    home: PathBuf,
    wanted: Wanted,
    /// Who is online, and what the admin panel is told.
    status: Arc<Status>,
    /// Levels from a bot's home level to its ceiling; 0: no ceiling.
    band: u32,
    /// Remove all bot characters first, unless that was done already ([`Config::reset`]).
    reset: Option<bool>,
    brains: Brains,
    alone: Alone,
    stop: Arc<AtomicBool>,
}

/// While the server is stopping: is anybody but the bots there?
enum Others {
    /// To be asked once the last bot is out.
    Ask,
    Asked(ReplyRx<AdminOutput>),
    /// Known, or it does not matter: no bot was online.
    Known,
}

/// What the director knows of one bot beside its [`Cell`].
#[derive(Default)]
struct Desk {
    gate: Gate,
    /// Its gate is open, and there is room for it ([`gate::admit`]).
    may: bool,
    /// Logins that failed since the last one that went well.
    failures: u32,
    /// Not to log in before this tick.
    not_before: u64,
    /// In the world since this tick, with its start.
    since: Option<u64>,
    /// Its start on its way into the database.
    saving: Option<Saving>,
}

/// An answer of the database, looked at once in a while.
type Asked<T> = Pin<Box<dyn Future<Output = Result<T, DbError>> + Send>>;

/// Waits until a bot's start is in the database.
struct Saving {
    until: u64,
    next: u64,
    asked: Option<Asked<bool>>,
}

impl Saving {
    fn new(now: u64) -> Self {
        Self {
            until: now + SAVED_WITHIN,
            next: now,
            asked: None,
        }
    }

    /// Looks once, and never waits. What stays in the bag and the penya are not looked at: they are given before the
    /// journey, and a character is saved as a whole.
    /// `Some(true)`: the database has it. `Some(false)`: not in time.
    fn look(&mut self, persist: &PersistHandle, bot: &Bot, now: u64) -> Option<bool> {
        if let Some(asked) = &mut self.asked {
            if let Poll::Ready(answer) =
                asked.as_mut().poll(&mut Context::from_waker(Waker::noop()))
            {
                self.asked = None;
                self.next = now + SAVED_LOOK;
                // an error (many ask at once) is not a no: asked again
                if answer.unwrap_or(false) {
                    return Some(true);
                }
            }
        } else if now >= self.next {
            let (persist, account, character) = (persist.clone(), bot.account, bot.character);
            let start = bot.start.clone();
            self.asked = Some(Box::pin(async move {
                let list = persist
                    .read(move |c| queries::character_list(c, account))
                    .await?;
                Ok(list.iter().any(|e| {
                    let [x, _, z] = e.pos;
                    let world = WorldId(e.world_id);
                    e.id == character
                        && !same_place(Place { world, x, z }, NURSERY)
                        && u32::from(e.level) >= start.level
                        && u32::from(e.job) == start.job
                        && is_dressed(&start, &e.equipment_preview)
                }))
            }));
        }
        (now > self.until).then_some(false)
    }
}

/// `worn` (items by part) has all that a bot of this start puts on, equal pieces as often as the start has them.
fn is_dressed(start: &Start, worn: &[u32]) -> bool {
    let gear = start.gear.iter().filter(|p| p.worn).map(|p| p.item);
    let kit = start.kit.iter().filter(|p| p.part.is_some());
    let all: Vec<u32> = gear.chain(kit.map(|p| p.item)).collect();
    let count = |list: &[u32], item| list.iter().filter(|i| **i == item).count();
    all.iter().all(|i| count(worn, *i) >= count(&all, *i))
}

impl Desk {
    /// The bot is in the world and has its start, or it is not.
    fn well(&mut self, is_in: bool, now: u64) {
        self.since = is_in.then(|| self.since.unwrap_or(now));
        if self
            .since
            .is_some_and(|t| now.saturating_sub(t) >= WELL_AFTER)
        {
            self.failures = 0;
        }
    }

    /// Its login failed. Returns how long it stays away, in ticks.
    fn failed(&mut self, now: u64) -> u64 {
        let wait = retry_after(self.failures);
        self.failures += 1;
        self.not_before = now + wait;
        wait
    }
}

impl Director {
    /// The game thread has ended.
    fn gone(&self) -> bool {
        self.parts.game.is_disconnected()
    }

    /// The host has to end.
    fn over(&self) -> bool {
        self.stop.load(Ordering::Acquire) || self.gone()
    }

    /// The server's shutdown was asked for. Its countdown may still be cancelled.
    fn closing(&self) -> bool {
        self.parts.telemetry.health.state() == HealthState::ShuttingDown
    }

    fn now(&self) -> u64 {
        self.parts.telemetry.tick.load(Ordering::Relaxed)
    }

    fn run(self) {
        let Some(mut roster) = self.open_roster() else {
            return;
        };
        if roster.bots().is_empty() {
            tracing::warn!(target: TARGET, "no playerbot could be made: none will come");
            return;
        }
        let crew = Arc::new(Crew {
            cells: roster
                .bots()
                .iter()
                .cloned()
                .map(|b| Mutex::new(Cell::new(b)))
                .collect(),
            brains: self.brains.clone(),
            telemetry: Arc::clone(&self.parts.telemetry),
            done: AtomicBool::new(false),
        });
        let of = threads(crew.cells.len());
        let mut workers = Vec::new();
        for first in 0..of {
            let mine = Arc::clone(&crew);
            let worker = std::thread::Builder::new()
                .name(format!("ours-bots-{first}"))
                .spawn(move || mine.work(first, of));
            match worker {
                Ok(w) => workers.push(w),
                Err(e) => {
                    tracing::error!(target: TARGET, "the playerbots do not run: no thread for them ({e})");
                    crew.done.store(true, Ordering::Release);
                    return;
                }
            }
        }
        tracing::info!(
            target: TARGET,
            "{} playerbots on {of} thread(s), online {}",
            crew.cells.len(),
            if self.status.rules().radius > 0.0 {
                format!("within {} m of a player", self.status.rules().radius)
            } else {
                "always".to_owned()
            }
        );
        *self.status.fresh.lock() = Some(roster.fresh().clone());
        self.direct(&mut roster, &crew);
        crew.done.store(true, Ordering::Release);
        if roster.is_unsaved() {
            save(&mut roster);
        }
        for w in workers {
            let _ = w.join();
        }
    }

    /// Finds or makes the bots, on a thread of its own: it blocks, and the server may want to stop meanwhile. `None`:
    /// the host has to end.
    fn open_roster(&self) -> Option<Roster> {
        loop {
            if self.over() {
                return None;
            }
            if self.closing() {
                std::thread::sleep(DIRECTOR_NAP);
                continue;
            }
            let quit = Arc::new(AtomicBool::new(false));
            let host = Quittable {
                parts: self.parts.clone(),
                quit: Arc::clone(&quit),
            };
            let (limits, home, wanted) = (self.limits, self.home.clone(), self.wanted.clone());
            let reset = self.reset;
            let opening = std::thread::Builder::new()
                .name("ours-bots-roster".to_owned())
                .spawn(move || {
                    roster::reset(&host, &home, reset)?;
                    Ok::<_, Trouble>(Roster::open(&host, limits, &home, &wanted))
                });
            let opening = match opening {
                Ok(t) => t,
                Err(e) => {
                    tracing::error!(target: TARGET, "the playerbots do not run: no thread for them ({e})");
                    return None;
                }
            };
            while !opening.is_finished() && !self.over() && !self.closing() {
                std::thread::sleep(DIRECTOR_NAP);
            }
            if !opening.is_finished() {
                tracing::info!(target: TARGET, "the server is stopping: no more playerbots are made");
                quit.store(true, Ordering::Release);
                if !ends_within(&opening, STOP_WAIT) {
                    tracing::warn!(target: TARGET, "the database does not answer: the playerbots are given up");
                    return None;
                }
            }
            let Ok(opened) = opening.join() else {
                tracing::error!(target: TARGET, "the playerbots do not run: making them panicked");
                return None;
            };
            // a server that is stopping makes no characters: the roster may have ended over that before this thread saw it
            if !(quit.load(Ordering::Acquire) || self.over() || self.closing()) {
                return match opened {
                    Ok(roster) => Some(roster),
                    Err(why) => {
                        tracing::error!(target: TARGET, "the playerbots do not run: they could not all be removed ({why})");
                        None
                    }
                };
            }
            // cut short. If the countdown is cancelled: once more, those that were made are found
        }
    }

    /// Logs bots in and out until the host has to end and all of them are out.
    fn direct(&self, roster: &mut Roster, crew: &Crew) {
        let bots: HashSet<CharacterId> = roster.bots().iter().map(|b| b.character).collect();
        let mut desks: Vec<Desk> = crew.cells.iter().map(|_| Desk::default()).collect();
        let mut asked: Option<ReplyRx<AdminOutput>> = None;
        let (mut next_look, mut next_login) = (0, 0);
        let mut stopping: Option<Instant> = None;
        // how many were still online when that was last logged, while the server is stopping
        let mut told: Option<usize> = None;
        let mut others = Others::Known;
        self.begin(roster, crew);
        let mut lives: Option<Lives> = None;
        let (mut next_save, mut next_homes) = (0, 0);
        loop {
            let now = self.now();
            let online = self.collect(roster, crew, &mut desks, now);
            self.status
                .online
                .store(u32::try_from(online).unwrap_or(u32::MAX), Ordering::Relaxed);
            let rules = self.status.rules();
            if let Some(lives) = &lives {
                lives.shared.set_finery(self.status.finery());
            }
            // also what could not be written before
            if roster.is_unsaved() && now >= next_save {
                next_save = now + SAVE_AGAIN;
                save(roster);
            }
            let over = self.over();
            if over || self.closing() {
                if told.is_none() {
                    told = Some(online);
                    others = if online > 0 {
                        Others::Ask
                    } else {
                        Others::Known
                    };
                    tracing::info!(target: TARGET, "the server is stopping: {online} playerbots log out");
                } else if online == 0 && told != Some(0) {
                    told = Some(0);
                    tracing::info!(target: TARGET, "all playerbots are out");
                }
                for cell in &crew.cells {
                    if let Some(p) = &mut cell.lock().player {
                        p.leave();
                    }
                }
                if over {
                    let since = *stopping.get_or_insert_with(Instant::now);
                    if online == 0 {
                        return;
                    }
                    if since.elapsed() > STOP_WAIT {
                        tracing::warn!(target: TARGET, "{online} playerbots did not log out in time");
                        return;
                    }
                }
                if online == 0 && !over {
                    others = self.stop_now_if_alone(others);
                }
                // asked before the stop: old by the time it goes on
                asked = None;
            } else if let Some(shared) = &self.brains.shared
                && lives.is_none()
            {
                // nobody comes before there are homes
                if let Some(shared) = shared() {
                    shared.set_finery(self.status.finery());
                    lives = Some(Lives::deal(shared, roster, crew, now));
                    next_homes = now + HOMES_EVERY;
                }
            } else {
                told = None;
                let players = match &asked {
                    // nobody is asked where he is: all bots are always online
                    None if rules.radius <= 0.0 => Some(Vec::new()),
                    None => {
                        if now >= next_look {
                            next_look = now + LOOK_EVERY;
                            asked = self.ask_who_is_online();
                        }
                        None
                    }
                    Some(answer) => match answer.try_recv() {
                        Err(ReplyError::Empty) => None,
                        answer => {
                            asked = None;
                            match answer {
                                Ok(AdminOutput::Online(all)) => Some(
                                    all.iter()
                                        // world 0: on its way between two worlds
                                        .filter(|e| e.world != 0 && !bots.contains(&e.character_id))
                                        .map(|e| Place {
                                            world: WorldId(e.world),
                                            x: e.pos[0],
                                            z: e.pos[2],
                                        })
                                        .collect(),
                                ),
                                _ => None,
                            }
                        }
                    },
                };
                if let Some(players) = players {
                    self.look(&players, crew, &mut desks, now);
                }
                if let Some(lives) = &mut lives
                    && now >= next_homes
                {
                    next_homes = now + HOMES_EVERY;
                    for (slot, cell) in crew.cells.iter().enumerate() {
                        let mut cell = cell.lock();
                        if cell.homeless {
                            lives.settle(slot, &mut cell, roster, now);
                        }
                    }
                }
                // those that are to make room are out first
                let full = rules.most > 0 && online >= rules.most as usize;
                if now >= next_login
                    && !full
                    && self.log_one_in(roster, crew, &mut desks, lives.as_mut(), now)
                {
                    next_login = now + LOGIN_EVERY;
                }
            }
            std::thread::sleep(DIRECTOR_NAP);
        }
    }

    /// Gives each bot its home level, if it has none yet, and its ceiling. They have been away since now: the time the server
    /// was down does not count.
    fn begin(&self, roster: &mut Roster, crew: &Crew) {
        let now = self.now();
        let waiting = crew.cells.iter().filter(|c| c.lock().waits()).count();
        if waiting > 0 {
            tracing::warn!(
                target: TARGET,
                "{waiting} playerbots stay away: they were dealt a start level above that of their job"
            );
        }
        for cell in &crew.cells {
            let mut cell = cell.lock();
            let bot = &cell.bot;
            let index = bot.identity.index;
            let known = roster.home(index);
            let level = match known {
                // a new one's start may have changed with the settings
                Some(home) if !bot.new => home.level,
                _ => bands::home_level(bot.new, bot.start.level, bot.level, self.band),
            };
            let ground = known.and_then(|h| h.ground);
            roster.set_home(index, Home { level, ground });
            cell.ceiling = bands::ceiling(level, self.band);
            cell.away = (!cell.bot.new).then_some(now);
        }
    }

    /// The bots kept the server from stopping at once, as it does when nobody is online: they are out now, so it need not
    /// wait for the end of its countdown. Asked once; a countdown with a player in the world is never touched, not even
    /// after they have left.
    fn stop_now_if_alone(&self, others: Others) -> Others {
        match others {
            Others::Ask => self.ask_who_is_online().map_or(Others::Ask, Others::Asked),
            Others::Asked(answer) => match answer.try_recv() {
                Err(ReplyError::Empty) => Others::Asked(answer),
                Ok(AdminOutput::Online(all)) if all.is_empty() && self.closing() => {
                    tracing::info!(target: TARGET, "nobody else is online: the server stops now");
                    (self.alone)();
                    Others::Known
                }
                _ => Others::Known,
            },
            Others::Known => Others::Known,
        }
    }

    /// Every online character with its place: one existing command of the server's console.
    fn ask_who_is_online(&self) -> Option<ReplyRx<AdminOutput>> {
        let (reply, answer) = reply_pair();
        let input = GameInput::Admin {
            cmd: AdminCmd::ListOnline { limit: None },
            actor: AdminActor::Console,
            reply,
        };
        self.parts.game.try_send(input).ok().map(|()| answer)
    }

    /// Opens and closes the bots' gates; those that are not to be online log out.
    fn look(&self, players: &[Place], crew: &Crew, desks: &mut [Desk], now: u64) {
        let rules = self.status.rules();
        let mut wishes = Vec::with_capacity(desks.len());
        for (cell, desk) in crew.cells.iter().zip(&mut *desks) {
            let cell = cell.lock();
            // Out of the world it is at home. A new bot is where it will be: the nursery is nowhere near anybody
            let elsewhere = cell.bot.new || cell.home.is_some() && cell.player.is_none();
            let seen = cell.seen.filter(|_| !elsewhere);
            let place = seen.map_or(cell.bot.place, |s| s.place);
            wishes.push(Wish {
                open: !cell.homeless
                    && !cell.waits()
                    && desk.gate.look(rules, place, players, now)
                    // one that waits after a failed login takes nobody's place meanwhile
                    && (rules.most == 0 || cell.player.is_some() || now >= desk.not_before),
                online: cell.player.is_some(),
                metres: gate::nearest(place, players),
            });
        }
        let may = gate::admit(rules, &wishes);
        for ((cell, desk), may) in crew.cells.iter().zip(desks).zip(may) {
            desk.may = may;
            if !may && let Some(p) = &mut cell.lock().player {
                p.leave();
            }
        }
    }

    /// Logs in the first bot that should be online and is not. One at a time: a player who arrives where many bots live
    /// does not cost the server a burst of logins.
    fn log_one_in(
        &self,
        roster: &mut Roster,
        crew: &Crew,
        desks: &mut [Desk],
        mut lives: Option<&mut Lives>,
        now: u64,
    ) -> bool {
        for (slot, (cell, desk)) in crew.cells.iter().zip(desks).enumerate() {
            if !desk.may || now < desk.not_before {
                continue;
            }
            let mut cell = cell.lock();
            // the end of the last login is taken note of first
            if cell.player.is_some() || cell.out.is_some() || cell.given {
                continue;
            }
            let mut arrival = Arrival {
                ceiling: cell.ceiling,
                ..Arrival::default()
            };
            if let Some(lives) = &mut lives
                && !cell.bot.new
            {
                if lives.settle(slot, &mut cell, roster, now) {
                    // somewhere else now: perhaps nobody is near there
                    desk.gate = Gate::default();
                    desk.may = false;
                    continue;
                }
                arrival.home = cell.home.zip(cell.spot);
                arrival.exp = cell.grown(&lives.away, now).1;
            }
            tracing::debug!(target: TARGET, "{} logs in", cell.bot.identity.name);
            if let Some(fresh) = &mut *self.status.fresh.lock() {
                fresh.remove(&cell.bot.identity.index);
            }
            cell.player = Some(Player {
                body: Body::join(self.parts.clone(), cell.bot.account, cell.bot.character),
                arrival: Some(arrival),
                brain: None,
                gift: Gift::default(),
                trouble: None,
                leaving: None,
                swung: None,
            });
            return true;
        }
        false
    }

    /// Takes note of what became of the bots, and returns how many are online or on their way.
    fn collect(&self, roster: &mut Roster, crew: &Crew, desks: &mut [Desk], now: u64) -> usize {
        let mut online = 0;
        let mut dirty = false;
        for (cell, desk) in crew.cells.iter().zip(desks) {
            let mut cell = cell.lock();
            let index = cell.bot.identity.index;
            if cell.given
                && let Some(seen) = cell.seen
            {
                let saving = desk.saving.get_or_insert_with(|| Saving::new(now));
                match saving.look(&self.parts.persist, &cell.bot, now) {
                    None => {}
                    // Written down at once, and only then it goes on. If that fails it is tried again and again, and the
                    // next start sees by the character that it has begun (`accounts::has_begun`)
                    Some(true) => {
                        roster.remember(index, seen.place, seen.at.level);
                        save(roster);
                        cell.given = false;
                        cell.bot.new = false;
                        desk.saving = None;
                    }
                    // it stays new, and is given what is missing at the next login
                    Some(false) => {
                        cell.given = false;
                        desk.saving = None;
                        if let Some(p) = &mut cell.player {
                            p.trouble = Some("its start was not saved in time".to_owned());
                            p.leave();
                        }
                    }
                }
            }
            desk.well(cell.player.as_ref().is_some_and(|p| p.brain.is_some()), now);
            online += usize::from(cell.player.is_some());
            let Some(why) = cell.out.take() else {
                continue;
            };
            if !cell.bot.new {
                cell.away.get_or_insert(now);
                if let Some(seen) = cell.seen {
                    cell.bot.level = seen.at.level;
                    dirty |= roster.remember(index, seen.place, seen.at.level);
                }
            }
            let name = &cell.bot.identity.name;
            if why == Out::Left {
                tracing::debug!(target: TARGET, "{name} has logged out");
                desk.failures = 0;
                continue;
            }
            if self.gone() || (self.closing() && !matches!(why, Out::NotSaved(_))) {
                // the server closed everybody, and saves them itself; or it lets nobody in any more
                tracing::debug!(target: TARGET, "{name}: the server stopped first ({why:?})");
                continue;
            }
            let wait = desk.failed(now);
            tracing::warn!(
                target: TARGET,
                "{name} is out: {why:?}. It may come back in {} s",
                wait / flyff_common::Tick::PER_SECOND
            );
        }
        if dirty {
            save(roster);
        }
        online
    }
}

fn save(roster: &mut Roster) {
    if let Err(e) = roster.save() {
        tracing::warn!(target: TARGET, "the playerbots' file was not written: {e}");
    }
}

// ---- making the characters, and being able to stop that ----

/// The server for [`Roster::open`], which cannot be told to stop. Once `quit` is set, this server is gone as far as the
/// roster can see: its database and its game do not answer, and it runs no ticks. The roster then gives up at its next
/// step. What it had asked for is still done, and found at the next start.
struct Quittable {
    parts: Parts,
    quit: Arc<AtomicBool>,
}

impl Quittable {
    fn quit(&self) -> bool {
        self.quit.load(Ordering::Acquire)
    }
}

impl Host for Quittable {
    fn game(&self) -> flume::Sender<GameInput> {
        if self.quit() {
            // nobody receives
            flume::unbounded().0
        } else {
            self.parts.game.clone()
        }
    }

    fn persist(&self) -> PersistHandle {
        if self.quit() {
            PersistHandle::detached()
        } else {
            self.parts.persist.clone()
        }
    }

    fn data(&self) -> Arc<GameData> {
        Arc::clone(&self.parts.data)
    }

    fn telemetry(&self) -> Arc<Telemetry> {
        Arc::clone(&self.parts.telemetry)
    }

    /// Waits for the next tick, on whatever clock the server runs.
    fn tick(&self) -> Result<u64, String> {
        const WAIT: Duration = Duration::from_secs(5);
        let ended = &self.parts.telemetry.last_tick_end_ns;
        let from = ended.load(Ordering::Acquire);
        let until = Instant::now() + WAIT;
        while ended.load(Ordering::Acquire) == from {
            if self.quit() || self.parts.game.is_disconnected() {
                return Err("the server is stopping".to_owned());
            }
            if Instant::now() > until {
                return Err(format!("the server ran no tick in {} s", WAIT.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(self.now())
    }

    fn live(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Finish, Gauge, Stats};
    use flyff_common::ObjId;
    use flyff_common::defs::job::{JOB_ASSIST, JOB_RINGMASTER};

    #[test]
    fn a_bot_that_keeps_failing_tries_less_and_less_often() {
        let seconds = [0, 1, 2, 5, 6, u32::MAX].map(|n| retry_after(n) / 15);
        assert_eq!(seconds, [15, 30, 60, 480, 480, 480]);

        // well for a while: forgotten. In and out does not count as well
        let mut desk = Desk::default();
        assert_eq!([desk.failed(0), desk.failed(1000)], [225, 450]);
        assert_eq!(desk.not_before, 1450);
        desk.well(true, 2000);
        desk.well(false, 6000);
        desk.well(true, 6001);
        desk.well(true, 10_500);
        assert_eq!(desk.failures, 2);
        desk.well(true, 10_501);
        assert_eq!(desk.failures, 0);
    }

    /// Only in the nursery, when everything else is there, and once.
    #[test]
    fn the_supplies_are_chosen_once_right_before_the_journey_home() {
        let sword = Piece {
            item: 5,
            count: 1,
            worn: true,
        };
        let start = Start {
            level: 8,
            job: JOB_VAGRANT,
            penya: 0,
            gear: vec![sword],
            kit: Vec::new(),
        };
        let mut gift = Gift::default();
        assert!(!gift.may_pack(&start, &me(1, &[])), "no level yet");
        assert!(!gift.may_pack(&start, &me(8, &[(5, false)])), "not worn");
        let ready = me(8, &[(5, true)]);
        assert!(gift.may_pack(&start, &ready));
        assert!(!gift.may_pack(&start, &ready), "twice");
        let home = Me {
            place: HOME,
            ..ready
        };
        assert!(!Gift::default().may_pack(&start, &home), "after its start");
    }

    #[test]
    fn a_few_threads_share_all_bots() {
        assert_eq!([1, 20, 25, 26, 100, 1000].map(threads), [1, 1, 1, 2, 4, 4]);
    }

    const HOME: Place = Place {
        x: 6971.98,
        z: 3336.88,
        ..NURSERY
    };

    fn me(level: u32, bag: &[(u32, bool)]) -> Me {
        let gauge = Gauge::default();
        Me {
            id: ObjId(1),
            place: NURSERY,
            y: 0.0,
            dead: false,
            sitting: false,
            hp: gauge,
            mp: gauge,
            fp: gauge,
            level,
            job: 0,
            skills: Vec::new(),
            skill_points: 0,
            buffs: Vec::new(),
            exp: 0,
            exp_stopped: false,
            stats: Stats::default(),
            stat_points: 0,
            gold: 0,
            bag: bag
                .iter()
                .zip(40..)
                .map(|(&(item, worn), storage_id)| BagItem {
                    storage_id,
                    item,
                    count: 1,
                    worn,
                    part: None,
                    finish: Finish::default(),
                })
                .collect(),
        }
    }

    /// Two pieces to wear; no penya and a Vagrant, so that only level and gear count.
    fn start() -> Start {
        Start {
            level: 6,
            job: JOB_VAGRANT,
            penya: 0,
            gear: [21, 22].map(|item| piece(item, 1, true)).to_vec(),
            kit: Vec::new(),
        }
    }

    fn piece(item: u32, count: u32, worn: bool) -> Piece {
        Piece { item, count, worn }
    }

    fn line(l: &str) -> Next {
        Next::Line(l.to_owned())
    }

    fn wear(storage_id: u32) -> Next {
        Next::Do(Action::UseItem { storage_id })
    }

    #[test]
    fn a_start_is_given_one_thing_at_a_time() {
        let mut gift = Gift::default();
        let start = start();
        for (now, level, bag, next) in [
            (10, 1, &[][..], line("/lv Vagrant 6")),
            // asked for once, however long it takes
            (11, 1, &[], Next::Wait),
            (70, 1, &[], Next::Wait),
            (71, 6, &[], line("/ci 21 1")),
            (72, 6, &[(21, false)], wear(40)),
            (73, 6, &[(21, false)], Next::Wait),
            // a second one in the bag does no harm
            (74, 6, &[(21, false), (21, true)], line("/ci 22 1")),
            (75, 6, &[(21, true), (22, false)], wear(41)),
            // only now to where others are
            (
                76,
                6,
                &[(21, true), (22, true)],
                line("/teleport 1 6972 3337"),
            ),
            (77, 6, &[(21, true), (22, true)], Next::Wait),
        ] {
            let next_is = gift.next(&start, HOME, &me(level, bag), now);
            assert_eq!(next_is, next, "tick {now}");
        }
        let there = Me {
            place: HOME,
            ..me(6, &[(21, true), (22, true)])
        };
        assert_eq!(gift.next(&start, HOME, &there, 78), Next::Done);
        // cut short and begun again: what is there is not given twice
        let next = Gift::default().next(&start, HOME, &me(6, &[(22, false), (21, true)]), 5);
        assert_eq!(next, wear(40));
        let there = Me {
            place: HOME,
            ..me(9, &[(22, true), (21, true)])
        };
        let next = Gift::default().next(&start, HOME, &there, 5);
        assert_eq!(next, Next::Done);
    }

    /// A Blade's weapons are two equal pieces. Each is asked for and put on by itself, with its own time to show.
    #[test]
    fn two_equal_weapons_are_two_pieces() {
        let start = Start {
            gear: vec![piece(21, 1, true), piece(21, 1, true)],
            ..start()
        };
        let mut gift = Gift::default();
        for (now, bag, next) in [
            (10, &[][..], line("/ci 21 1")),
            (60, &[(21, false)], wear(40)),
            (110, &[(21, true)], line("/ci 21 1")),
            // (the first one's time is long over)
            (111, &[(21, true)], Next::Wait),
            (160, &[(21, true), (21, false)], wear(41)),
            (161, &[(21, true), (21, false)], Next::Wait),
            (220, &[(21, true), (21, false)], Next::Wait),
        ] {
            let next_is = gift.next(&start, HOME, &me(6, bag), now);
            assert_eq!(next_is, next, "tick {now}");
        }
        let both = me(6, &[(21, true), (21, true)]);
        assert!(gift.may_pack(&start, &both));
        // cut short with both in the bag: none is given again, and they are put on one right after the other
        let mut gift = Gift::default();
        let mut next = |now, bag| gift.next(&start, HOME, &me(6, bag), now);
        assert_eq!(next(5, &[(21, false), (21, false)]), wear(40));
        assert_eq!(next(6, &[(21, true), (21, false)]), wear(41));
        // supplies that have joined one stack are not waited for
        let start = Start {
            gear: vec![piece(23, 9, false), piece(23, 9, false)],
            ..start
        };
        assert!(Gift::default().may_pack(&start, &me(6, &[(23, false)])));
    }

    /// The sword of a new character. Beside it both new weapons would go to the left hand, one after the other.
    #[test]
    fn who_gets_a_weapon_for_each_hand_lays_its_old_one_down_first() {
        let with = |item, finish| {
            let mut me = me(6, &[(9, true), (item, true)]);
            me.bag[1].part = Some(PARTS_RWEAPON);
            me.bag[1].finish = finish;
            me
        };
        let old = with(7, Finish::default());
        let off = Next::Do(Action::TakeOff { storage_id: 41 });
        let next = |start: &Start, me: &Me| Gift::default().next(start, HOME, me, 5);
        let two = Start {
            gear: vec![piece(21, 1, true), piece(21, 1, true)],
            ..start()
        };
        assert_eq!(next(&two, &old), off);
        assert_eq!(next(&two, &with(21, Finish::default())), line("/ci 21 1"));
        // one weapon takes its place by itself
        assert_eq!(next(&start(), &old), line("/ci 21 1"));
        // a finished set: the same weapon without its upgrade is in the way too
        let sword = kit::Piece {
            item: 21,
            count: 1,
            finish: Finish::plus(3),
            card: 0,
            part: Some(PARTS_RWEAPON),
        };
        let left = kit::Piece {
            part: Some(PARTS_LWEAPON),
            ..sword
        };
        let set = two.clone().finished(vec![sword, left]);
        assert_eq!(next(&set, &with(21, Finish::default())), off);
        let given = Next::Do(sword.gift());
        assert_eq!(next(&set, &with(21, sword.finish)), given);
        let one = two.finished(vec![sword]);
        assert_eq!(next(&one, &old), given);
    }

    #[test]
    fn a_saved_start_has_equal_pieces_as_often_as_they_are_worn() {
        let ring = kit::Piece {
            item: 50,
            count: 1,
            finish: Finish::default(),
            card: 0,
            part: Some(20),
        };
        let stick = kit::Piece {
            item: 51,
            part: None,
            ..ring
        };
        let start = Start {
            gear: vec![piece(21, 1, true), piece(21, 1, true), piece(22, 1, false)],
            kit: vec![ring, ring, stick],
            ..start()
        };
        assert!(is_dressed(&start, &[0, 21, 50, 21, 50]));
        assert!(!is_dressed(&start, &[0, 21, 50, 0, 50]), "one weapon");
        assert!(!is_dressed(&start, &[0, 21, 50, 21, 0]), "one ring");
    }

    /// A Billposter: a job, penya, something for the bag and something to wear.
    fn with_job(level: u32) -> Start {
        Start {
            level,
            job: JOB_ASSIST,
            penya: 40_000,
            gear: vec![piece(31, 1, false), piece(32, 1000, true)],
            kit: Vec::new(),
        }
    }

    #[test]
    fn a_start_with_a_job_gives_all_of_it_and_nothing_twice() {
        let start = with_job(20);
        let mut gift = Gift::default();
        let see = |level, job, gold, bag: &[(u32, bool)]| Me {
            job,
            gold,
            ..me(level, bag)
        };
        let fresh = see(1, JOB_VAGRANT, 0, &[]);
        assert_eq!(gift.next(&start, HOME, &fresh, 10), line("/lv Assist 20"));
        gift.answered(Ok(vec![]));
        // answered, but the level or the job does not show yet
        assert_eq!(gift.next(&start, HOME, &fresh, 11), Next::Wait);
        let half = see(20, JOB_VAGRANT, 0, &[]);
        assert_eq!(gift.next(&start, HOME, &half, 11), Next::Wait);
        let see = |gold, bag: &[(u32, bool)]| see(20, JOB_ASSIST, gold, bag);
        let mut ask = |now, me: &Me| gift.next(&start, HOME, me, now);
        // a new character's own penya counts
        assert_eq!(ask(12, &see(500, &[])), line("/gg 39500"));
        assert_eq!(ask(13, &see(500, &[])), Next::Wait);
        assert_eq!(ask(14, &see(40_000, &[])), line("/ci 31 1"));
        // it stays in the bag
        let bag = &[(31, false)][..];
        assert_eq!(ask(15, &see(40_000, bag)), line("/ci 32 1000"));
        let bag = &[(31, false), (32, false)][..];
        assert_eq!(ask(16, &see(40_000, bag)), wear(41));
        let bag = &[(31, false), (32, true)][..];
        let home = line("/teleport 1 6972 3337");
        assert_eq!(ask(17, &see(40_000, bag)), home);
        // cut short there: level and job, which would take the points back, are not given again
        let mut again = Gift::default();
        assert_eq!(again.next(&start, HOME, &see(40_000, bag), 5), home);
    }

    /// A set with two equal rings and something that stays in the bag. The rings are asked for one after the other, each by what
    /// is in the bag, and the supplies come after all of it.
    #[test]
    fn a_finished_set_is_given_and_put_on_piece_by_piece() {
        let of = |item, upgrade, part| kit::Piece {
            item,
            count: 1,
            finish: Finish::plus(upgrade),
            card: 0,
            part,
        };
        let (ring, stick) = (of(50, 3, Some(20)), of(51, 0, None));
        let start = Start {
            level: 6,
            job: JOB_VAGRANT,
            penya: 0,
            gear: Vec::new(),
            kit: vec![ring, of(50, 3, Some(21)), stick],
        };
        let has = |all: &[(u32, u8, Option<u32>)]| {
            let mut me = me(6, &[]);
            let items = all.iter().zip(40..);
            me.bag = items
                .map(|(&(item, upgrade, part), storage_id)| BagItem {
                    storage_id,
                    item,
                    count: 1,
                    worn: part.is_some(),
                    part,
                    finish: Finish::plus(upgrade),
                })
                .collect();
            me
        };
        let on = |storage_id, part| Next::Do(Action::Equip { storage_id, part });
        let (one, two) = ((50, 3, Some(20)), (50, 3, Some(21)));
        let mut gift = Gift::default();
        for (now, bag, next) in [
            // a plain one is not the ring
            (10, &[(50, 0, None)][..], Next::Do(ring.gift())),
            (11, &[(50, 0, None)], Next::Wait),
            (12, &[(50, 0, None), (50, 3, None)], on(41, 20)),
            (13, &[one], Next::Do(ring.gift())),
            (14, &[one, (50, 3, None)], on(41, 21)),
            (15, &[one, two], Next::Do(stick.gift())),
            (
                16,
                &[one, two, (51, 0, None)],
                line("/teleport 1 6972 3337"),
            ),
        ] {
            assert!(gift.may_pack(&start, &has(bag)) == (now == 16));
            assert_eq!(gift.next(&start, HOME, &has(bag), now), next, "tick {now}");
        }
    }

    /// `/lv` makes a Vagrant of everybody up to level 15, so the job comes by its own line there.
    #[test]
    fn at_the_level_of_the_job_change_the_job_comes_second() {
        let start = with_job(15);
        let mut gift = Gift::default();
        assert_eq!(
            gift.next(&start, HOME, &me(1, &[]), 10),
            line("/lv Vagrant 15")
        );
        gift.answered(Ok(vec![]));
        let raised = me(15, &[]);
        assert_eq!(gift.next(&start, HOME, &raised, 11), line("/npcjob Assist"));
        gift.answered(Ok(vec![]));
        assert_eq!(gift.next(&start, HOME, &raised, 12), Next::Wait);
        let changed = Me {
            job: JOB_ASSIST,
            ..raised
        };
        assert_eq!(gift.next(&start, HOME, &changed, 13), line("/gg 40000"));
    }

    /// A bot at its home level, last seen before the server's start.
    fn unseen(level: u32, job: u32) -> Cell {
        let bot = Bot {
            job,
            level,
            ..run::tests::bot(1)
        };
        Cell {
            away: Some(1000),
            ceiling: Some(level + 3),
            ..Cell::new(bot)
        }
    }

    /// The server's `/lv` gives a first job no level above 60, without a word.
    #[test]
    fn a_new_bot_whose_job_cannot_have_its_level_stays_away() {
        let new = |level, job| {
            let mut cell = unseen(level, job);
            cell.bot.new = true;
            (cell.bot.start.level, cell.bot.start.job) = (level, job);
            cell
        };
        assert!(!new(60, JOB_ASSIST).waits());
        assert!(new(61, JOB_ASSIST).waits());
        // with a second job it may come
        assert!(!new(61, JOB_RINGMASTER).waits());
        assert!(!new(120, JOB_RINGMASTER).waits());
        // whoever has played is where it is, whatever would be dealt today
        let mut old = new(61, JOB_ASSIST);
        old.bot.new = false;
        assert!(!old.waits());
    }

    #[test]
    fn at_level_15_only_a_vagrant_gains_nothing_while_it_is_away() {
        let away = bands::tests::flat(3600.0, 10_000);
        let hour = 3600 * flyff_common::Tick::PER_SECOND;
        let gain = |level, job| unseen(level, job).grown(&away, 1000 + hour).1;
        assert_eq!(gain(15, JOB_ASSIST), 3600);
        assert_eq!(gain(15, JOB_VAGRANT), 0);
        assert_eq!(gain(14, JOB_VAGRANT), 3600);
    }

    #[test]
    fn a_bot_is_away_from_its_logout_on_and_for_two_hours_at_most() {
        let away = bands::tests::flat(3600.0, 100_000);
        let hour = 3600 * flyff_common::Tick::PER_SECOND;
        let cell = unseen(9, JOB_VAGRANT);
        let gain = |hours: u64| cell.grown(&away, 1000 + hours * hour).1;
        assert_eq!([0, 1, 2, 3, 50].map(gain), [0, 3600, 7200, 7200, 7200]);
        let never_out = Cell { away: None, ..cell };
        assert_eq!(never_out.grown(&away, 50 * hour).1, 0);
    }

    /// The field around [`HOME`].
    const FIELD: Area = Area {
        world: NURSERY.world,
        x1: 6950.0,
        z1: 3300.0,
        x2: 7000.0,
        z2: 3350.0,
    };

    #[test]
    fn at_a_login_the_ceiling_comes_before_the_exp_and_both_after_the_way_home() {
        let mut a = Arrival {
            home: Some((FIELD, HOME)),
            ceiling: Some(9),
            exp: 500,
            ..Arrival::default()
        };
        let far = Me {
            exp_stopped: true,
            ..me(6, &[])
        };
        let there = |x, exp_stopped| Me {
            place: Place { x, ..HOME },
            exp_stopped,
            ..me(6, &[])
        };
        assert_eq!(a.next(&far, 10), line("/teleport 1 6972 3337"));
        a.answered(Ok(vec![]));
        assert_eq!(a.next(&far, 11), Next::Wait, "it is not there yet");
        assert_eq!(a.next(&there(6972.0, true), 12), line("/expceiling 9"));
        assert_eq!(a.next(&there(6972.0, true), 13), Next::Wait);
        a.answered(Ok(vec![]));
        // what a bot of before has: only a toggle, so not while it is off
        assert_eq!(a.next(&there(6972.0, true), 14), line("/ExpUpStop"));
        a.answered(Ok(vec![]));
        assert_eq!(a.next(&there(6972.0, true), 15), Next::Wait);
        assert_eq!(a.next(&there(6972.0, false), 16), line("/giveexp 500"));
        assert_eq!(a.next(&there(6972.0, false), 17), Next::Wait);
        a.answered(Ok(vec![]));
        assert_eq!(a.next(&there(6972.0, false), 18), Next::Done);

        // near its ground it stays where it is; without a band there is no ceiling
        let mut a = Arrival {
            home: Some((FIELD, HOME)),
            ..Arrival::default()
        };
        assert_eq!(a.next(&there(7029.0, false), 10), Next::Done);
        let mut a = Arrival {
            home: Some((FIELD, HOME)),
            ..Arrival::default()
        };
        let outside = a.next(&there(7031.0, false), 10);
        assert_eq!(outside, line("/teleport 1 6972 3337"));
    }

    #[test]
    fn a_ceiling_that_is_refused_sends_the_bot_away_and_a_gift_does_not() {
        let arrival = |ceiling, exp| Arrival {
            ceiling,
            exp,
            ..Arrival::default()
        };
        let me = me(6, &[]);
        let mut a = arrival(Some(9), 500);
        a.next(&me, 10);
        a.answered(Err("no".to_owned()));
        assert_eq!(a.next(&me, 11), Next::Failed("no".to_owned()));
        // never answered: it does not play without
        let mut a = arrival(Some(9), 500);
        a.next(&me, 10);
        assert_eq!(a.next(&me, 70), Next::Wait);
        assert!(matches!(a.next(&me, 71), Next::Failed(_)));
        let mut a = arrival(None, 500);
        a.next(&me, 10);
        a.answered(Err("the character is dead".to_owned()));
        assert_eq!(a.next(&me, 11), Next::Done);
    }

    #[test]
    fn no_bot_leaves_in_a_swing_a_shot_or_a_cast() {
        let target = ObjId(7);
        for a in [
            Action::Attack { target },
            Action::Shoot { target },
            Action::WandAttack { target },
            Action::CastSkill { skill: 1, target },
        ] {
            assert!(is_swing(&a), "{a:?}");
        }
        for a in [
            Action::Follow { target, range: 1.0 },
            Action::PickUp { item: target },
            Action::UseItem { storage_id: 1 },
            Action::SitDown,
        ] {
            assert!(!is_swing(&a), "{a:?}");
        }
    }

    #[test]
    fn a_start_that_does_not_come_fails() {
        let failed = |n: Next| matches!(n, Next::Failed(_));
        // no answer shows
        let mut gift = Gift::default();
        gift.next(&start(), HOME, &me(1, &[]), 10);
        assert!(!failed(gift.next(&start(), HOME, &me(1, &[]), 70)));
        assert!(failed(gift.next(&start(), HOME, &me(1, &[]), 71)));
        // the line answers that it did not run
        let mut gift = Gift::default();
        gift.next(&start(), HOME, &me(1, &[]), 10);
        gift.answered(Ok(vec![]));
        assert_eq!(gift.next(&start(), HOME, &me(1, &[]), 11), Next::Wait);
        gift.answered(Err("no such line".to_owned()));
        assert!(failed(gift.next(&start(), HOME, &me(1, &[]), 12)));
        // it could not be sent: at once again
        let mut gift = Gift::default();
        let first = gift.next(&start(), HOME, &me(1, &[]), 10);
        gift.again();
        assert_eq!(gift.next(&start(), HOME, &me(1, &[]), 11), first);
    }
}
