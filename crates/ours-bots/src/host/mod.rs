//! The host: runs all bots on a few threads, one step per bot and tick (#164).
//!
//! - [`config`]: the switch, `[bots]` in `<home>/ours.toml`.
//! - [`gate`]: who is online: the bots near a real player.
//!
//! **Threads.** One for each [`BOTS_A_THREAD`] bots, at most [`MAX_THREADS`], steps the bots that are online once a
//! tick. One more, the director, decides who is online: it asks the server every few seconds where everybody is, logs
//! bots in and out, and writes down what is to be remembered. A third works only at the start: it finds or makes the
//! bots' characters ([`Roster::open`]), which takes long the first time.
//!
//! **The server's stop.** The bots have to be out before the game stops, or nobody can tell whether they were saved. The
//! server does not call anyone before it stops, so the director watches its state: as soon as a shutdown is asked for,
//! all bots log out, while the countdown runs (`server.shutdown_countdown_s`, or what the administrator said). When the
//! countdown is cancelled they come back. A shutdown without a countdown closes everybody within a tick; the server
//! then saves the bots as it saves its players.

pub mod config;
pub mod gate;
pub mod run;

use crate::body::{Body, Out, Parts, Stage};
use crate::roster::levels::Start;
use crate::roster::{Bot, Roster};
use crate::types::{Action, Actions, Brain, Me, Place, View};
use config::Config;
use flyff_common::rt::{HealthState, ReplyRx, Telemetry, reply::ReplyError, reply_pair};
use flyff_common::{CharacterId, WorldId};
use flyff_data::GameData;
use flyff_db::PersistHandle;
use flyff_game::GameInput;
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput};
use flyff_rules::names::NameLimits;
use gate::{Gate, Rules};
use ours_actor::Host;
use parking_lot::Mutex;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
/// Ticks for one thing of a bot's start (its level, an item, putting it on) to show.
const GIFT_TICKS: u64 = 60;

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

/// A brain that does nothing: the bot stands where it is. What the server uses until the real one is connected (#165).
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
        brains: NewBrain,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let director = Director {
            parts,
            limits,
            home: home.to_owned(),
            count: config.count,
            rules: Rules {
                radius: config.active_radius,
                stay: u64::from(config.logout_after_s) * flyff_common::Tick::PER_SECOND,
            },
            brains,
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
    /// Where it was last seen in the world, and its level.
    seen: Option<(Place, u32)>,
    /// It has its level and gear, and that is not written down yet: the bot waits for it.
    given: bool,
    /// Its last login ended so.
    out: Option<Out>,
}

/// One login of one bot.
struct Player {
    body: Body,
    /// Since it is in the world and has its start.
    brain: Option<Box<dyn Brain>>,
    gift: Gift,
    /// It has to leave because of this.
    trouble: Option<String>,
}

struct Crew {
    cells: Vec<Mutex<Cell>>,
    brains: NewBrain,
    telemetry: Arc<Telemetry>,
    done: AtomicBool,
}

impl Cell {
    fn new(bot: Bot) -> Self {
        Self {
            bot,
            player: None,
            seen: None,
            given: false,
            out: None,
        }
    }

    /// One tick of the bot.
    fn step(&mut self, brains: &NewBrain) {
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
        let Some(view) = player.body.view() else {
            return;
        };
        self.seen = Some((view.me.place, view.me.level));
        let actions = if self.bot.new {
            match player.gift.next(&self.bot.start, &view.me, view.tick) {
                // the director writes it down, and then the bot is not new any more
                Next::Done => {
                    self.given = true;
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
                    player.body.leave();
                    return;
                }
            }
        } else {
            player
                .brain
                .get_or_insert_with(|| brains(&self.bot))
                .step(view)
        };
        player.body.act(&actions);
        for end in player.body.take_line_ends() {
            player.gift.answered(end.answer);
        }
    }

    /// [`Cell::step`]; a panic in it ends this bot's login and nothing else.
    fn step_guarded(&mut self, brains: &NewBrain) {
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
        while !self.done.load(Ordering::Acquire) {
            // a tick that has ended: what it sent is there
            let tick = self.telemetry.last_tick_end_ns.load(Ordering::Acquire);
            let mut busy = true;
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

// ---- the start of a new bot ----

/// Gives a new bot its level and its gear, one thing after the other: each is asked for once and has to show in the
/// bot's own view before the next. What is there already is not given again: the start may have been cut short before.
#[derive(Default)]
struct Gift {
    /// What was asked for, and the tick it has to show by.
    asked: Option<(Want, u64)>,
    /// A line answered that it did not run.
    refused: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Level(u32),
    /// To have this item.
    Item(u32),
    /// To wear it.
    Worn(u32),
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
    /// The first thing that is missing.
    fn missing(start: &Start, me: &Me) -> Option<Want> {
        if me.level < start.level {
            return Some(Want::Level(start.level));
        }
        start.gear.iter().find_map(|&item| {
            let mut held = me.bag.iter().filter(|b| b.item == item);
            if held.clone().any(|b| b.worn) {
                None
            } else if held.next().is_some() {
                Some(Want::Worn(item))
            } else {
                Some(Want::Item(item))
            }
        })
    }

    fn next(&mut self, start: &Start, me: &Me, now: u64) -> Next {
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
            Want::Level(level) => Next::Line(format!("/lv vagrant {level}")),
            Want::Item(item) => Next::Line(format!("/ci {item} 1")),
            Want::Worn(item) => match me.bag.iter().find(|b| b.item == item) {
                Some(b) => Next::Do(Action::UseItem {
                    storage_id: b.storage_id,
                }),
                None => Next::Wait,
            },
        }
    }

    /// The last thing was not asked for after all.
    fn again(&mut self) {
        self.asked = None;
    }

    fn answered(&mut self, answer: Result<Vec<String>, String>) {
        if let Err(why) = answer {
            self.refused = Some(why);
        }
    }
}

// ---- the director ----

struct Director {
    parts: Parts,
    limits: NameLimits,
    home: PathBuf,
    count: u32,
    rules: Rules,
    brains: NewBrain,
    stop: Arc<AtomicBool>,
}

/// What the director knows of one bot beside its [`Cell`].
#[derive(Default)]
struct Desk {
    gate: Gate,
    /// Logins that failed since the last one that went well.
    failures: u32,
    /// Not to log in before this tick.
    not_before: u64,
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
            brains: Arc::clone(&self.brains),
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
            if self.rules.radius > 0.0 {
                format!("within {} m of a player", self.rules.radius)
            } else {
                "always".to_owned()
            }
        );
        self.direct(&mut roster, &crew);
        crew.done.store(true, Ordering::Release);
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
            let (limits, home, count) = (self.limits, self.home.clone(), self.count);
            let opening = std::thread::Builder::new()
                .name("ours-bots-roster".to_owned())
                .spawn(move || Roster::open(&host, limits, &home, count));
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
            let Ok(roster) = opening.join() else {
                tracing::error!(target: TARGET, "the playerbots do not run: making them panicked");
                return None;
            };
            // a server that is stopping makes no characters: the roster may have ended over that before this thread saw it
            if !(quit.load(Ordering::Acquire) || self.over() || self.closing()) {
                return Some(roster);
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
        loop {
            let now = self.now();
            let online = self.collect(roster, crew, &mut desks, now);
            let over = self.over();
            if over || self.closing() {
                if told.is_none() {
                    told = Some(online);
                    tracing::info!(target: TARGET, "the server is stopping: {online} playerbots log out");
                } else if online == 0 && told != Some(0) {
                    told = Some(0);
                    tracing::info!(target: TARGET, "all playerbots are out");
                }
                for cell in &crew.cells {
                    if let Some(p) = &mut cell.lock().player {
                        p.body.leave();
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
                // asked before the stop: old by the time it goes on
                asked = None;
            } else {
                told = None;
                let players = match &asked {
                    // nobody is asked where he is: all bots are always online
                    None if self.rules.radius <= 0.0 => Some(Vec::new()),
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
                if now >= next_login && self.log_one_in(crew, &desks, now) {
                    next_login = now + LOGIN_EVERY;
                }
            }
            std::thread::sleep(DIRECTOR_NAP);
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

    /// Opens and closes the bots' gates; those whose gate is closed log out.
    fn look(&self, players: &[Place], crew: &Crew, desks: &mut [Desk], now: u64) {
        for (cell, desk) in crew.cells.iter().zip(desks) {
            let mut cell = cell.lock();
            let place = cell.seen.map_or(cell.bot.place, |(place, _)| place);
            if !desk.gate.look(self.rules, place, players, now)
                && let Some(p) = &mut cell.player
            {
                p.body.leave();
            }
        }
    }

    /// Logs in the first bot that should be online and is not. One at a time: a player who arrives where many bots live
    /// does not cost the server a burst of logins.
    fn log_one_in(&self, crew: &Crew, desks: &[Desk], now: u64) -> bool {
        for (cell, desk) in crew.cells.iter().zip(desks) {
            if !desk.gate.open() || now < desk.not_before {
                continue;
            }
            let mut cell = cell.lock();
            // the end of the last login is taken note of first
            if cell.player.is_some() || cell.out.is_some() || cell.given {
                continue;
            }
            tracing::debug!(target: TARGET, "{} logs in", cell.bot.identity.name);
            cell.player = Some(Player {
                body: Body::join(self.parts.clone(), cell.bot.account, cell.bot.character),
                brain: None,
                gift: Gift::default(),
                trouble: None,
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
                && let Some((place, level)) = cell.seen
            {
                // written down at once: until then a crash makes the bot new again. Only then it goes on
                roster.remember(index, place, level);
                save(roster);
                cell.given = false;
                cell.bot.new = false;
            }
            online += usize::from(cell.player.is_some());
            let Some(why) = cell.out.take() else {
                continue;
            };
            if !cell.bot.new
                && let Some((place, level)) = cell.seen
            {
                dirty |= roster.remember(index, place, level);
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
            let wait = retry_after(desk.failures);
            desk.failures += 1;
            desk.not_before = now + wait;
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

fn save(roster: &Roster) {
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
    use crate::types::{BagItem, Gauge, Stats};
    use flyff_common::ObjId;

    #[test]
    fn a_bot_that_keeps_failing_tries_less_and_less_often() {
        let seconds = [0, 1, 2, 5, 6, u32::MAX].map(|n| retry_after(n) / 15);
        assert_eq!(seconds, [15, 30, 60, 480, 480, 480]);
    }

    #[test]
    fn a_few_threads_share_all_bots() {
        assert_eq!([1, 20, 25, 26, 100, 1000].map(threads), [1, 1, 1, 2, 4, 4]);
    }

    fn me(level: u32, bag: &[(u32, bool)]) -> Me {
        let gauge = Gauge::default();
        Me {
            id: ObjId(1),
            place: Place {
                world: WorldId(1),
                x: 0.0,
                z: 0.0,
            },
            y: 0.0,
            dead: false,
            hp: gauge,
            mp: gauge,
            fp: gauge,
            level,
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
                })
                .collect(),
        }
    }

    fn start() -> Start {
        Start {
            level: 6,
            gear: vec![21, 22],
        }
    }

    #[test]
    fn a_start_is_given_one_thing_at_a_time() {
        let mut gift = Gift::default();
        let start = start();
        let line = |l: &str| Next::Line(l.to_owned());
        let wear = |storage_id| Next::Do(Action::UseItem { storage_id });
        for (now, level, bag, next) in [
            (10, 1, &[][..], line("/lv vagrant 6")),
            // asked for once, however long it takes
            (11, 1, &[], Next::Wait),
            (70, 1, &[], Next::Wait),
            (71, 6, &[], line("/ci 21 1")),
            (72, 6, &[(21, false)], wear(40)),
            (73, 6, &[(21, false)], Next::Wait),
            // a second one in the bag does no harm
            (74, 6, &[(21, false), (21, true)], line("/ci 22 1")),
            (75, 6, &[(21, true), (22, false)], wear(41)),
            (76, 6, &[(21, true), (22, true)], Next::Done),
        ] {
            assert_eq!(gift.next(&start, &me(level, bag), now), next, "tick {now}");
        }
        // cut short and begun again: what is there is not given twice
        let next = Gift::default().next(&start, &me(6, &[(22, false), (21, true)]), 5);
        assert_eq!(next, wear(40));
        let next = Gift::default().next(&start, &me(9, &[(22, true), (21, true)]), 5);
        assert_eq!(next, Next::Done);
    }

    #[test]
    fn a_start_that_does_not_come_fails() {
        let failed = |n: Next| matches!(n, Next::Failed(_));
        // no answer shows
        let mut gift = Gift::default();
        gift.next(&start(), &me(1, &[]), 10);
        assert!(!failed(gift.next(&start(), &me(1, &[]), 70)));
        assert!(failed(gift.next(&start(), &me(1, &[]), 71)));
        // the line answers that it did not run
        let mut gift = Gift::default();
        gift.next(&start(), &me(1, &[]), 10);
        gift.answered(Ok(vec![]));
        assert_eq!(gift.next(&start(), &me(1, &[]), 11), Next::Wait);
        gift.answered(Err("no such line".to_owned()));
        assert!(failed(gift.next(&start(), &me(1, &[]), 12)));
        // it could not be sent: at once again
        let mut gift = Gift::default();
        let first = gift.next(&start(), &me(1, &[]), 10);
        gift.again();
        assert_eq!(gift.next(&start(), &me(1, &[]), 11), first);
    }
}
