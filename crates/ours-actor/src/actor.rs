//! The actor: join, send, tick, the event log, settle, and the reads (GM lines, admin queries).

use crate::diff::Snapshot;
use crate::host::Host;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::sink::MemSink;
use flyff_common::gm::Authority;
use flyff_common::rt::{ReplyRx, reply_pair};
use flyff_common::time::UnixTime;
use flyff_common::{AccountId, CharacterId, SessionId};
use flyff_db::model::account::{CreatedVia, NewAccountRecord};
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
    /// Every message received since the join, in order.
    pub log: Vec<Event>,
    /// Objects in view (spawned and not deleted since).
    pub in_view: BTreeSet<u32>,
    /// Per-system state, keyed by type (see [`Actor::ext`]).
    ext: HashMap<TypeId, Box<dyn Any + Send>>,
}

impl<'h> Actor<'h> {
    /// Creates an account and a character `name` (a new Vagrant at the data's start), and joins the world.
    pub fn spawn(host: &'h dyn Host, name: &str) -> Result<Actor<'h>, Failure> {
        let fail = |why: String| Failure::new("spawn", why, host.now(), Vec::new());
        let h = host.handle();
        let n = NEXT_SESSION.fetch_sub(1, Ordering::Relaxed);
        // `[a-z][a-z0-9]{2,15}`, unique per process
        let mut acct: String = format!("ac{}", n % 100_000);
        acct.extend(
            name.chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase()),
        );
        acct.truncate(16);
        let rec = NewAccountRecord::new(
            acct.clone(),
            "ours-actor: no password login",
            UnixTime(0),
            CreatedVia::Cli,
        );
        let account = match h.persist().call_blocking(AtomicBatch::of_ops(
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
                sex: 0,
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
        // the lobby's load (`charsel/enter.rs` step 6), without the HTTP login before it
        let load = h
            .persist()
            .read_blocking(move |c| queries::load_character(c, account, character))
            .map_err(|e| fail(format!("load {name}: {e}")))?;
        let session = SessionId(n);
        let sink = MemSink::new(h.telemetry());
        let req = JoinRequest {
            session,
            account,
            authority: Authority::from_db_byte(b'F'),
            character: Box::new(load),
            sink: Box::new(sink.clone()),
            client_build: "ours-actor".to_owned(),
        };
        h.game_sender()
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
            log: Vec::new(),
            in_view: BTreeSet::new(),
            ext: HashMap::new(),
        };
        for _ in 0..SETUP_TICKS {
            a.tick()?;
            if let Some(e) = a.log.iter().find(|e| matches!(e.msg, Msg::SpawnSelf(_))) {
                a.obj_id = e.obj_id;
                return Ok(a);
            }
            if let Some(r) = a.sink.closed() {
                return Err(a.failure("spawn", format!("join refused: {r:?}")));
            }
        }
        Err(a.failure("spawn", "no SpawnSelf after the join".to_owned()))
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

    /// Queues one client message (handled in the next tick).
    pub fn send(&mut self, msg: ClientMsg) -> Result<(), Failure> {
        let input = GameInput::Client {
            session: self.session,
            msg,
        };
        self.host
            .handle()
            .game_sender()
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
                self.log.push(Event {
                    tick,
                    obj_id: m.obj_id,
                    msg,
                });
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
    /// about the actor itself, or `max` ticks. Never sleeps.
    pub fn settle(
        &mut self,
        mark: usize,
        max: u32,
        idle: Option<u32>,
        mut stop: impl FnMut(&Actor<'h>, &[Event]) -> Option<String>,
    ) -> Result<Settled, Failure> {
        let start = self.now();
        let mut quiet = 0;
        for t in 1..=max {
            let before = self.log.len();
            self.tick()?;
            if let Some(why) = stop(self, &self.log[mark..]) {
                return Ok(Settled::new(Outcome::Done(why), t, start));
            }
            let mine = self.log[before..].iter().any(|e| e.obj_id == self.obj_id);
            quiet = if mine { 0 } else { quiet + 1 };
            if idle.is_some_and(|n| quiet >= n) {
                return Ok(Settled::new(Outcome::Idle, t, start));
            }
        }
        Ok(Settled::new(Outcome::Timeout, max, start))
    }

    /// The authoritative state now: character detail and inventory (one tick: both queries are answered in it).
    pub fn snapshot(&mut self) -> Result<Snapshot, Failure> {
        let (a, ra) = reply_pair();
        let (b, rb) = reply_pair();
        self.queue_query(AdminQuery::InspectCharacter(self.character), a)?;
        self.queue_query(
            AdminQuery::Containers {
                character: self.character,
                container: ContainerLoc::Inventory,
            },
            b,
        )?;
        let (detail, inv) = (self.await_query(&ra)?, self.await_query(&rb)?);
        match (detail, inv) {
            (AdminQueryResult::Character(d), AdminQueryResult::Container(c)) => {
                Ok(Snapshot::new(*d, *c))
            }
            (d, c) => Err(self.failure("snapshot", format!("answered {d:?} / {c:?}"))),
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
        let after = self.snapshot()?;
        Ok(Report::new(
            verb,
            settled,
            before.diff(&after, &self.log[mark..], self.obj_id),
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
            .handle()
            .game_sender()
            .send(input)
            .map_err(|_| self.failure("gm", "the game thread is gone".to_owned()))?;
        match self.await_query(&rx)? {
            // upstream answers `Lines` for every outcome (`gm/admin.rs` `run_admin_line`): its fixed failure texts
            // are recognised here; a handler's free-text refusal (`CmdError::Refused`) is not (B89)
            AdminOutput::Lines(l) => match l.iter().find(|t| gm_failure_text(t)) {
                Some(t) => Err(self.failure("gm", format!("{line}: {t}"))),
                None => Ok(l),
            },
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
            .handle()
            .data()
            .defines
            .value_u32(name)
            .ok_or_else(|| self.failure("define", format!("no define {name}")))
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
            .handle()
            .game_sender()
            .send(input)
            .map_err(|_| self.failure("query", "the game thread is gone".to_owned()))
    }

    /// Ticks until the reply on `rx` is there.
    fn await_query<T>(&mut self, rx: &ReplyRx<T>) -> Result<T, Failure> {
        for _ in 0..SETUP_TICKS {
            if let Ok(v) = rx.try_recv() {
                return Ok(v);
            }
            self.tick()?;
        }
        rx.try_recv()
            .map_err(|e| self.failure("query", format!("no answer: {e:?}")))
    }
}

/// `true` for the texts upstream's GM dispatch writes when a line did not run (`flyff-game/src/gm/mod.rs`
/// `dispatch_line`: unknown or denied, usage, client-side, not available, no character, internal error).
fn gm_failure_text(t: &str) -> bool {
    t == flyff_game::gm::UNKNOWN_COMMAND
        || t.starts_with("Usage: /")
        || t == "client-side command"
        || t.contains(": not available (")
        || t.starts_with("this command needs a character")
        || t == "internal error"
}

/// Sends `input` and ticks until its reply arrives (no actor yet).
fn wait_reply<T>(host: &dyn Host, input: GameInput, rx: &ReplyRx<T>) -> Result<T, String> {
    host.handle()
        .game_sender()
        .send(input)
        .map_err(|_| "the game thread is gone".to_owned())?;
    for _ in 0..SETUP_TICKS {
        host.tick()?;
        if let Ok(v) = rx.try_recv() {
            return Ok(v);
        }
    }
    Err(format!("no answer in {SETUP_TICKS} ticks"))
}
