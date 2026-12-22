//! The actor: join, send, tick, the event log, settle, and the reads (GM lines, admin queries).

use crate::diff::Snapshot;
use crate::host::Host;
use crate::log::EventLog;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::sink::MemSink;
use flyff_common::gm::Authority;
use flyff_common::rt::reply::ReplyError;
use flyff_common::rt::{KickReason, ReplyRx, reply_pair};
use flyff_common::time::UnixTime;
use flyff_common::{AccountId, CharacterId, SessionId};
use flyff_db::admin::CharacterSearch;
use flyff_db::model::account::{CreatedVia, NewAccountRecord};
use flyff_db::model::character::CharacterState;
use flyff_db::ops::{AtomicBatch, AtomicKind, AtomicOutcome, DbOp};
use flyff_db::queries;
use flyff_game::GameInput;
use flyff_game::admin::events::EntityDetail;
use flyff_game::admin::queries::world::FindHit;
use flyff_game::admin::watch::{CharacterDetail, ContainerSnapshot};
use flyff_game::admin::{AdminConnId, AdminQuery, AdminQueryResult, AdminViewOp, ContainerLoc};
use flyff_game::input::{
    AdminActor, AdminCmd, AdminOutput, ClientMsg, CreateCharacterRequest, JoinRequest, OwnerVia,
};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use prost::Message as _;
use std::any::{Any, TypeId};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicU64, Ordering};

/// Actor sessions count down from the top of the id space, far from the gateway's (which count up from 1).
/// The password hash of every actor account: no login can match it (not a PHC string), and it is how
/// [`Actor::spawn`] tells an actor's character from a player's before re-joining one.
pub const ACTOR_ACCOUNT_MARK: &str = "ours-actor: no password login";

/// How long [`Actor::leave`] and a re-join wait for queued saves to be committed (upstream's `flush_blocking`: a
/// barrier behind everything queued before it).
const SAVE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

static NEXT_SESSION: AtomicU64 = AtomicU64::new(u64::MAX / 2);

/// Ticks a join, a character create or a query may take before it counts as failed.
const SETUP_TICKS: u32 = 60;

/// One server message the actor received.
#[derive(Clone, Debug)]
pub struct Event {
    /// The tick the game sent it in.
    pub tick: u64,
    /// `ServerMsg.obj_id`: the object it is about.
    pub obj_id: u32,
    /// The message.
    pub msg: Msg,
}

impl Event {
    /// The message's type name (`SpawnNpc`, `DialogOps` ...).
    pub fn name(&self) -> String {
        msg_name(&self.msg)
    }
}

/// The variant name of a server message, without formatting its payload.
pub fn msg_name(msg: &Msg) -> String {
    // Debug-format into a writer that stops at the first '(' (a SpawnSelf with a full inventory is big).
    struct Head(String);
    impl std::fmt::Write for Head {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            match s.find(['(', ' ', '{']) {
                Some(i) => {
                    self.0.push_str(&s[..i]);
                    Err(std::fmt::Error)
                }
                None => {
                    self.0.push_str(s);
                    Ok(())
                }
            }
        }
    }
    let mut h = Head(String::new());
    let _ = write!(h, "{msg:?}");
    h.0
}

/// How [`Actor::spawn_with`] makes a new character (a re-join keeps the saved one: nothing here applies).
#[derive(Clone, Copy, Debug, Default)]
pub struct SpawnOptions {
    /// 0 male, 1 female.
    pub sex: u8,
    /// The bank PIN is still "0000", never set (the default is "1234"). The character create refuses "0000", so it
    /// is written to the database between the create and the join.
    pub unset_bank_pin: bool,
}

/// A player inside the server process.
pub struct Actor<'h> {
    host: &'h dyn Host,
    /// The character name.
    pub name: String,
    /// The account.
    pub account: AccountId,
    /// The character.
    pub character: CharacterId,
    /// The session (not a socket: the in-memory sink's id).
    pub session: SessionId,
    /// The avatar's object id (from `SpawnSelf`).
    pub obj_id: u32,
    sink: MemSink,
    /// The messages received since the join, in order, by absolute number (a ring: see [`EventLog`]).
    pub log: EventLog,
    /// Objects in view (spawned and not deleted since).
    pub in_view: BTreeSet<u32>,
    /// Per-system state, keyed by type (see [`Actor::ext`]).
    ext: HashMap<TypeId, Box<dyn Any + Send>>,
    /// The session was ended ([`Actor::leave`]).
    left: bool,
    /// [`Actor::spawn`] joined as an existing actor character (saved level, items, quests) instead of a new one.
    pub rejoined: bool,
}

impl<'h> Actor<'h> {
    /// Creates an account and a character `name` (a new Vagrant at the data's start), and joins the world.
    ///
    /// Blocks the calling thread on the database (`call_blocking`, `read_blocking`) and on game ticks: call it from
    /// a test thread or a dedicated worker, never from the game thread or an async runtime worker (the live MCP host
    /// of plan step 4 runs actors on their own threads).
    ///
    /// **Re-join:** when an actor character named `name` already exists on this home (an earlier spawn, before a
    /// leave or a server restart), the actor joins as it instead, with its level, items and quests as saved
    /// ([`Actor::rejoined`] is `true`). A character of that name on a player's account is never taken: that is an
    /// error.
    pub fn spawn(host: &'h dyn Host, name: &str) -> Result<Actor<'h>, Failure> {
        Self::spawn_as(host, name, 0)
    }

    /// [`Actor::spawn`] with the new character's sex (0 male, 1 female; a re-join keeps the saved one).
    pub fn spawn_as(host: &'h dyn Host, name: &str, sex: u8) -> Result<Actor<'h>, Failure> {
        let options = SpawnOptions {
            sex,
            ..SpawnOptions::default()
        };
        Self::spawn_with(host, name, options)
    }

    /// [`Actor::spawn`] with [`SpawnOptions`] for the new character.
    pub fn spawn_with(
        host: &'h dyn Host,
        name: &str,
        options: SpawnOptions,
    ) -> Result<Actor<'h>, Failure> {
        if let Some((account, character, saved)) = Self::find_own(host, name)? {
            // every save queued before now committed (an actor that ended without `leave`: its kick's save)
            host.persist().flush_blocking(SAVE_WAIT).map_err(|e| {
                Failure::new(
                    "spawn",
                    format!("saves before the re-join: {e}"),
                    host.now(),
                    Vec::new(),
                )
            })?;
            let mut a = Self::enter(host, &saved, account, character)?;
            a.rejoined = true;
            return Ok(a);
        }
        let fail = |why: String| Failure::new("spawn", why, host.now(), Vec::new());
        let n = NEXT_SESSION.fetch_sub(1, Ordering::Relaxed);
        // `[a-z][a-z0-9]{2,15}`: unique per process (the counter) and across processes on one home (the pid)
        let mut acct: String = format!("a{:x}{:x}", std::process::id() % 0xfff, n % 0xfff);
        acct.extend(
            name.chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase()),
        );
        acct.truncate(16);
        let rec = NewAccountRecord::new(
            acct.clone(),
            ACTOR_ACCOUNT_MARK,
            UnixTime(0),
            CreatedVia::Cli,
        );
        let account = match host.persist().call_blocking(AtomicBatch::of_ops(
            AtomicKind::Other("ours.actor"),
            vec![DbOp::CreateAccount(rec)],
        )) {
            Ok(AtomicOutcome::AccountCreated(id)) => id,
            other => return Err(fail(format!("account {acct}: {other:?}"))),
        };
        // the character: committed by the game thread (names and serials are its own)
        let (reply, rx) = reply_pair();
        let input = GameInput::CreateCharacter {
            account,
            req: Box::new(CreateCharacterRequest {
                slot: 0,
                name: name.to_owned(),
                sex: options.sex,
                hair_mesh: 0,
                head_mesh: 0,
                skin_set: 0,
                // ASCII digits, not all zero (the game re-checks the PIN: `flyff_rules::pin`)
                bank_pin: *b"1234",
            }),
            reply,
        };
        let character = match wait_reply(host, input, &rx) {
            Ok(Ok(id)) => id,
            Ok(Err(e)) => return Err(fail(format!("character {name}: {e}"))),
            Err(e) => return Err(fail(format!("character {name}: {e}"))),
        };
        if options.unset_bank_pin {
            host.persist()
                .call_blocking(AtomicBatch::of_ops(
                    AtomicKind::Other("ours.actor"),
                    vec![DbOp::SetBankPin {
                        character_id: character,
                        pin: *b"0000",
                    }],
                ))
                .map_err(|e| fail(format!("the bank PIN of {name}: {e:?}")))?;
        }
        Self::enter(host, name, account, character)
    }

    /// The active character named `name` (no case) if it belongs to an actor account: its account, id and saved
    /// name. `None` when no such character exists; an error when a player's account owns it.
    fn find_own(
        host: &'h dyn Host,
        name: &str,
    ) -> Result<Option<(AccountId, CharacterId, String)>, Failure> {
        let fail = |why: String| Failure::new("spawn", why, host.now(), Vec::new());
        let now = UnixTime(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX)),
        );
        let hits = host
            .persist()
            .admin_search_characters_blocking(CharacterSearch::ranked(name, now, 10))
            .map_err(|e| fail(format!("looking up {name}: {e}")))?;
        let Some(hit) = hits
            .items
            .into_iter()
            .find(|h| h.name.eq_ignore_ascii_case(name) && h.state == CharacterState::Active)
        else {
            return Ok(None);
        };
        let owner = hit.account_id;
        let account = host
            .persist()
            .read_blocking(move |c| queries::account_by_id(c, owner))
            .map_err(|e| fail(format!("the account of {name}: {e}")))?;
        match account {
            Some(a) if a.password_hash == ACTOR_ACCOUNT_MARK => {
                Ok(Some((hit.account_id, hit.id, hit.name)))
            }
            _ => Err(fail(format!(
                "the name {} belongs to a player's character (account {}), not an actor's: choose another name",
                hit.name, hit.account_name
            ))),
        }
    }

    /// Joins the world as `character` of `account` (the lobby's load and `GameInput::Join`, without HTTP).
    fn enter(
        host: &'h dyn Host,
        name: &str,
        account: AccountId,
        character: CharacterId,
    ) -> Result<Actor<'h>, Failure> {
        let fail = |why: String| Failure::new("spawn", why, host.now(), Vec::new());
        let n = NEXT_SESSION.fetch_sub(1, Ordering::Relaxed);
        // the lobby's load (`charsel/enter.rs` step 6), without the HTTP login before it
        let load = host
            .persist()
            .read_blocking(move |c| queries::load_character(c, account, character))
            .map_err(|e| fail(format!("load {name}: {e}")))?;
        let session = SessionId(n);
        let sink = MemSink::new(host.telemetry());
        let req = JoinRequest {
            session,
            account,
            authority: Authority::from_db_byte(b'F'),
            character: Box::new(load),
            sink: Box::new(sink.clone()),
            client_build: "ours-actor".to_owned(),
        };
        host.game()
            .send(GameInput::Join(Box::new(req)))
            .map_err(|_| fail("the game thread is gone".to_owned()))?;
        let mut a = Actor {
            host,
            name: name.to_owned(),
            account,
            character,
            session,
            obj_id: 0,
            sink,
            log: EventLog::default(),
            in_view: BTreeSet::new(),
            ext: HashMap::new(),
            left: false,
            rejoined: false,
        };
        for _ in 0..SETUP_TICKS {
            a.tick()?;
            // `drain` takes the avatar's id from `SpawnSelf`
            if a.obj_id != 0 {
                return Ok(a);
            }
            let refused = match a.sink.closed() {
                Some(r) => Some(format!("{r:?}")),
                // the game dropped the sink without closing it (`refuse_join`; the account is online, the server
                // is stopping ...)
                None => a
                    .sink
                    .released()
                    .then(|| "the game dropped the session (already online?)".to_owned()),
            };
            if let Some(r) = refused {
                // refused: nobody joined, so the drop must not kick the account (a refused re-join of a character
                // that is online would kick the avatar that is there)
                a.left = true;
                return Err(a.failure("spawn", format!("join refused: {r}")));
            }
        }
        Err(a.failure("spawn", "no SpawnSelf after the join".to_owned()))
    }

    /// Leaves the world at once: the game saves and removes the avatar (`GameInput::KickAccount` with
    /// `KickReason::GmKick`, an immediate leave). Not a lost connection (`SessionLost`): outside a safe region that
    /// leaves the avatar standing `gameplay.timewait_close_s` (retail's logout delay, kept for players; found
    /// 2026-12-16 by the agent's leave test). Settles on the sink being closed, or a few ticks. Also done (without
    /// waiting) when the actor is dropped.
    pub fn leave(&mut self) -> Result<(), Failure> {
        if self.left {
            return Ok(());
        }
        self.left = true;
        self.host
            .game()
            .send(self.kick())
            .map_err(|_| self.failure("leave", "the game thread is gone".to_owned()))?;
        for _ in 0..5 {
            self.host
                .tick()
                .map_err(|e| Failure::new("leave", e, self.now(), Vec::new()))?;
            if self.sink.closed().is_some() {
                break;
            }
        }
        // a session that did not close has no final save to wait for: a re-join would read an older one (review of
        // item 17)
        if self.sink.closed().is_none() {
            return Err(self.failure(
                "leave",
                "the session did not close within 5 ticks of the kick".to_owned(),
            ));
        }
        let _ = self.sink.take();
        // the leave's final snapshot (`finish_leave`, queued in the tick that closed the session) is committed by
        // the database writer later; wait for it as the lobby does before the next login, so a re-join reads what
        // the actor had, not the save before
        self.host
            .persist()
            .flush_blocking(SAVE_WAIT)
            .map_err(|e| self.failure("leave", format!("the final save: {e}")))
    }

    /// The immediate leave of [`Actor::leave`].
    fn kick(&self) -> GameInput {
        GameInput::KickAccount {
            account: self.account,
            reason: KickReason::GmKick,
            reply: None,
        }
    }

    /// The host.
    pub fn host(&self) -> &'h dyn Host {
        self.host
    }

    /// The tick index now.
    pub fn now(&self) -> u64 {
        self.host.now()
    }

    /// Per-system state of type `T` (created with `T::default()` on first use): how a module keeps its own
    /// bookkeeping (the dialog throttle stamp ...) without a field in the core.
    pub fn ext<T: Any + Send + Default>(&mut self) -> &mut T {
        let b = self
            .ext
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(T::default()));
        match b.downcast_mut::<T>() {
            Some(t) => t,
            None => unreachable!("keyed by its own TypeId"),
        }
    }

    /// Per-system state of type `T`, if the system created it (a read for functions that only borrow the actor).
    pub fn ext_ref<T: Any + Send>(&self) -> Option<&T> {
        self.ext
            .get(&TypeId::of::<T>())
            .and_then(|b| b.downcast_ref::<T>())
    }

    /// Queues one client message (handled in the next tick).
    pub fn send(&mut self, msg: ClientMsg) -> Result<(), Failure> {
        let input = GameInput::Client {
            session: self.session,
            msg,
        };
        self.host
            .game()
            .send(input)
            .map_err(|_| self.failure("send", "the game thread is gone".to_owned()))
    }

    /// Runs one tick and takes what the game sent. Fails when the game closed the session (kick, shutdown) or a
    /// batch did not decode: a verb then says so instead of timing out.
    pub fn tick(&mut self) -> Result<(), Failure> {
        self.host
            .tick()
            .map_err(|e| Failure::new("tick", e, self.now(), Vec::new()))?;
        self.drain()
    }

    /// Skips `ticks` ticks of game time at once (15 = one second), then runs one tick and takes what came. Both
    /// clocks jump, so DEADLINES end without being waited out: buffs, cooldowns, wall-clock expiries. Timers counted
    /// per pass do not move (respawns: once a second `countdown -= 1`, as retail's `CRespawner`; the online-second
    /// item modes such as HP foods): for those use [`Actor::fast_forward`].
    pub fn skip(&mut self, ticks: u64) -> Result<(), Failure> {
        self.host
            .skip(ticks)
            .map_err(|e| Failure::new("skip", e, self.now(), Vec::new()))?;
        self.drain()
    }

    /// Runs `ticks` real ticks in one bulk step (about 1,000-1,250 a second on this machine) and takes what came:
    /// time for timers counted per pass (respawns, online-second item modes), where [`Actor::skip`] cannot help.
    pub fn fast_forward(&mut self, ticks: u32) -> Result<(), Failure> {
        self.host
            .run_ticks(ticks)
            .map_err(|e| Failure::new("fast_forward", e, self.now(), Vec::new()))?;
        self.drain()
    }

    /// Runs (or, live, waits) until `n` ticks have passed: for a game rule with a known period (the buff pass
    /// every 16 ticks), never as a guess.
    pub fn wait_ticks(&mut self, n: u32) -> Result<(), Failure> {
        let until = self.now() + u64::from(n);
        while self.now() < until {
            self.tick()?;
        }
        Ok(())
    }

    /// Decodes the sink's batches into the log (also called by [`Actor::tick`]); fails like [`Actor::tick`].
    pub fn drain(&mut self) -> Result<(), Failure> {
        for (tick, bytes) in self.sink.take() {
            let batch = match pb::ServerBatch::decode(bytes.as_ref()) {
                Ok(b) => b,
                Err(e) => {
                    return Err(self.failure(
                        "tick",
                        format!("a batch of tick {tick} did not decode: {e}"),
                    ));
                }
            };
            for m in batch.msgs {
                let Some(msg) = m.msg else { continue };
                if self.obj_id == 0 && matches!(msg, Msg::SpawnSelf(_)) {
                    self.obj_id = m.obj_id;
                }
                match &msg {
                    Msg::SpawnNpc(_) | Msg::SpawnPlayer(_) | Msg::SpawnItem(_) => {
                        self.in_view.insert(m.obj_id);
                    }
                    Msg::DelObj(_) => {
                        self.in_view.remove(&m.obj_id);
                    }
                    Msg::Replace(_) => self.in_view.clear(),
                    _ => {}
                }
                let ev = Event {
                    tick,
                    obj_id: m.obj_id,
                    msg,
                };
                // the modules' folded state (the bag, the skill slots): it must outlive the ring
                crate::systems::observe(self, &ev);
                self.log.push(ev);
            }
        }
        // after the join only: `spawn` reports a refused join itself
        if self.obj_id != 0
            && let Some(r) = self.sink.closed()
        {
            return Err(self.failure("tick", format!("the game closed the session: {r:?}")));
        }
        Ok(())
    }

    /// Ticks until `stop` names a reason (looking at the events since `mark`), `idle` ticks pass with no event
    /// about the actor itself, or `max` ticks. Never sleeps on a test host; on a live one each tick waits for the
    /// server's. Ticks are counted as `now()` deltas and idle by the events' tick stamps, so a live host that
    /// passed two ticks in one wait counts two.
    pub fn settle(
        &mut self,
        mark: usize,
        max: u32,
        idle: Option<u32>,
        mut stop: impl FnMut(&Actor<'h>, &[Event]) -> Option<String>,
    ) -> Result<Settled, Failure> {
        let start = self.now();
        let mut last_mine = start;
        loop {
            // the ring dropped events of this settle (more than `EventLog::KEEP` since the mark): say so, never
            // judge on half a window
            if mark < self.log.lost_before() {
                return Err(self.failure(
                    "settle",
                    format!(
                        "the event log dropped events since mark {mark} (kept from {}): the settle ran too long",
                        self.log.lost_before()
                    ),
                ));
            }
            let before = self.log.len();
            self.tick()?;
            let now = self.now();
            let t = u32::try_from(now.saturating_sub(start))
                .unwrap_or(u32::MAX)
                .max(1);
            if let Some(why) = stop(self, &self.log[mark..]) {
                return Ok(Settled::new(Outcome::Done(why), t, start));
            }
            let me = self.obj_id;
            if let Some(e) = self.log[before..].iter().rev().find(|e| e.obj_id == me) {
                last_mine = last_mine.max(e.tick);
            }
            if idle.is_some_and(|n| now.saturating_sub(last_mine) >= u64::from(n)) {
                return Ok(Settled::new(Outcome::Idle, t, start));
            }
            if t >= max {
                return Ok(Settled::new(Outcome::Timeout, t, start));
            }
        }
    }

    /// The authoritative state now: character detail and inventory (one tick: both queries are answered in it).
    pub fn snapshot(&mut self) -> Result<Snapshot, Failure> {
        let (a, ra) = reply_pair();
        let (b, rb) = reply_pair();
        let (c, rc) = reply_pair();
        self.queue_query(AdminQuery::InspectCharacter(self.character), a)?;
        for (container, reply) in [(ContainerLoc::Inventory, b), (ContainerLoc::Equipment, c)] {
            self.queue_query(
                AdminQuery::Containers {
                    character: self.character,
                    container,
                },
                reply,
            )?;
        }
        let (detail, inv, worn) = (
            self.await_query(&ra)?,
            self.await_query(&rb)?,
            self.await_query(&rc)?,
        );
        match (detail, inv, worn) {
            (
                AdminQueryResult::Character(d),
                AdminQueryResult::Container(i),
                AdminQueryResult::Container(w),
            ) => Ok(Snapshot::new(*d, *i, *w)),
            (d, i, w) => Err(self.failure("snapshot", format!("answered {d:?} / {i:?} / {w:?}"))),
        }
    }

    /// One verb's frame: snapshot, `act` (sends and settles), snapshot, the diff.
    pub fn run(
        &mut self,
        verb: &str,
        act: impl FnOnce(&mut Actor<'h>) -> Result<Settled, Failure>,
    ) -> Result<Report, Failure> {
        let before = self.snapshot()?;
        let mark = self.log.len();
        let settled = act(self)?;
        // the after-snapshot is answered at the start of the next tick (the state at the end of the act); the
        // events of that tick come after it, so the diff's messages stop here
        let end = self.log.len();
        let after = self.snapshot()?;
        Ok(Report::new(
            verb,
            settled,
            before.diff(&after, &self.log[mark..end], self.obj_id),
        ))
    }

    /// Runs a GM line as this character (the console's `as <character>`); the answer's lines, or why it failed.
    pub fn gm(&mut self, line: &str) -> Result<Vec<String>, Failure> {
        let (reply, rx) = reply_pair();
        let input = GameInput::Admin {
            cmd: AdminCmd::RunLine {
                line: line.to_owned(),
                as_character: Some(self.name.clone()),
            },
            actor: AdminActor::Owner {
                via: OwnerVia::Local,
                remote: IpAddr::V4(Ipv4Addr::LOCALHOST),
            },
            reply,
        };
        self.host
            .game()
            .send(input)
            .map_err(|_| self.failure("gm", "the game thread is gone".to_owned()))?;
        match self.await_query(&rx)? {
            // a line that did not run comes back as `Error` (the B89 hook in `gm/admin.rs`)
            AdminOutput::Lines(l) => Ok(l),
            AdminOutput::Error(e) => Err(self.failure("gm", format!("{line}: {e}"))),
            AdminOutput::Failed(f) => Err(self.failure("gm", format!("{line}: {f:?}"))),
            other => Ok(vec![format!("{other:?}")]),
        }
    }

    /// Asks the game thread a read-only question (answered in the next tick).
    pub fn query(&mut self, q: AdminQuery) -> Result<AdminQueryResult, Failure> {
        let (reply, rx) = reply_pair();
        self.queue_query(q, reply)?;
        self.await_query(&rx)
    }

    /// Online players, monsters and NPCs matching `q` (name, prop id or `character.inc` key).
    pub fn find(&mut self, q: &str) -> Result<Vec<FindHit>, Failure> {
        match self.query(AdminQuery::Find(q.to_owned()))? {
            AdminQueryResult::Find(h) => Ok(h),
            other => Err(self.failure("find", format!("{q}: {other:?}"))),
        }
    }

    /// The live detail of one object (position with height, HP, AI state ...).
    pub fn inspect_object(&mut self, obj: u32) -> Result<EntityDetail, Failure> {
        match self.query(AdminQuery::InspectObject(flyff_common::ObjId(obj)))? {
            AdminQueryResult::Object(d) => Ok(*d),
            other => Err(self.failure("inspect", format!("{obj}: {other:?}"))),
        }
    }

    /// The character's live detail.
    pub fn detail(&mut self) -> Result<CharacterDetail, Failure> {
        match self.query(AdminQuery::InspectCharacter(self.character))? {
            AdminQueryResult::Character(d) => Ok(*d),
            other => Err(self.failure("detail", format!("{other:?}"))),
        }
    }

    /// The character's inventory.
    pub fn inventory(&mut self) -> Result<ContainerSnapshot, Failure> {
        match self.query(AdminQuery::Containers {
            character: self.character,
            container: ContainerLoc::Inventory,
        })? {
            AdminQueryResult::Container(c) => Ok(*c),
            other => Err(self.failure("inventory", format!("{other:?}"))),
        }
    }

    /// A define of the loaded data (`QUEST_...`, `MI_...`): the data's own ids, not upstream's generated (VS22)
    /// constants.
    pub fn define(&self, name: &str) -> Result<u32, Failure> {
        self.host
            .data()
            .defines
            .value_u32(name)
            .ok_or_else(|| self.failure("define", format!("no define {name}")))
    }

    /// The texts shown to the actor since log index `mark` (`DefinedText` by id and arguments, free `Text`): the
    /// reason to give when an expected answer did not come.
    pub fn texts_since(&self, mark: usize) -> Vec<String> {
        self.log[mark.min(self.log.len())..]
            .iter()
            .filter_map(|e| match &e.msg {
                Msg::DefinedText(t) => Some(format!("tid {} {:?}", t.tid, t.args)),
                Msg::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    }

    /// A failure of `verb`, with the last messages as evidence.
    pub fn failure(&self, verb: &str, why: String) -> Failure {
        let last = self
            .log
            .iter()
            .rev()
            .take(12)
            .map(|e| format!("t{} #{} {}", e.tick, e.obj_id, e.name()))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        Failure::new(verb, why, self.now(), last)
    }

    fn queue_query(
        &self,
        q: AdminQuery,
        reply: flyff_common::rt::Reply<AdminQueryResult>,
    ) -> Result<(), Failure> {
        let input = GameInput::AdminView {
            conn: AdminConnId(0),
            op: AdminViewOp::Query { q, reply },
        };
        self.host
            .game()
            .send(input)
            .map_err(|_| self.failure("query", "the game thread is gone".to_owned()))
    }

    /// Ticks until the reply on `rx` is there; a reply the game dropped (`Disconnected`) fails at once.
    fn await_query<T>(&mut self, rx: &ReplyRx<T>) -> Result<T, Failure> {
        for _ in 0..SETUP_TICKS {
            match rx.try_recv() {
                Ok(v) => return Ok(v),
                Err(ReplyError::Disconnected) => {
                    return Err(self.failure(
                        "query",
                        "the game dropped the request unanswered".to_owned(),
                    ));
                }
                Err(ReplyError::Empty) => {}
            }
            self.tick()?;
        }
        rx.try_recv()
            .map_err(|e| self.failure("query", format!("no answer: {e:?}")))
    }
}

/// How long [`wait_reply`] waits in real time: a character's creation is answered after its database commit, which
/// is wall-clock work (a test host ticks ~1 ms apart: 60 ticks were ~60-100 ms, and a commit behind a run of saves
/// took longer; two of 306 quest runs failed so, 2026-12-16).
const REPLY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Sends `input` and ticks until its reply arrives (no actor yet), at most [`REPLY_WAIT`].
fn wait_reply<T>(host: &dyn Host, input: GameInput, rx: &ReplyRx<T>) -> Result<T, String> {
    host.game()
        .send(input)
        .map_err(|_| "the game thread is gone".to_owned())?;
    let deadline = std::time::Instant::now() + REPLY_WAIT;
    let mut ticks = 0u32;
    loop {
        host.tick()?;
        ticks += 1;
        match rx.try_recv() {
            Ok(v) => return Ok(v),
            Err(ReplyError::Disconnected) => {
                return Err("the game dropped the request unanswered".to_owned());
            }
            Err(ReplyError::Empty) => {}
        }
        if std::time::Instant::now() > deadline {
            return Err(format!(
                "no answer in {} s ({ticks} ticks)",
                REPLY_WAIT.as_secs()
            ));
        }
        // past the usual answer time the wait is the database's, not the game's: do not spin game time
        if ticks > SETUP_TICKS {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

impl Drop for Actor<'_> {
    /// A dropped actor leaves (best effort, no waiting): its avatar does not linger in the world.
    fn drop(&mut self) {
        if !self.left {
            let _ = self.host.game().send(self.kick());
        }
    }
}
