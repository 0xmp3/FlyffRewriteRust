//! `flyff-bot`'s world client (Plan/60 §11, D9; WP-TEST-09, WP-TEST-10, WP-TEST-29): a faithful protocol client that
//! logs in over HTTP exactly like the browser, speaks the WebSocket protocol, enters the world and walks with the
//! shared `flyff-sim` (the same code the browser runs through `SimWorld`).
//!
//! | module | content |
//! |---|---|
//! | [`transport`] | the socket as channels, latency injection, async HTTP helpers |
//! | [`session`] | HTTP login, admin account creation, the generated `ServerHandlers` of the bot |
//! | [`clock`] | the server-frame estimator (median of five, like `web/src/net/clock.ts`) |
//! | [`assets`] | `BotShared`: bundles, motion table, bounds and the shared collision-chunk cache |
//! | [`mirror`] | `WorldMirror`: entities, relays and the extrapolation through `flyff-sim` |
//! | [`me`] | `SelfState`: the reporter of the local control core and the walk driver |
//! | [`kpi`] | `KpiCollector`, `KpiReport` (K1-K8) |
//! | [`lockstep`] | `Pace::Lockstep` against a manually ticked `TestServer` |
//! | [`items`] | `ItemMirror`: inventory, equipment and gold from the item messages (WP-TEST-13) |
//! | [`fight`] | `FightLog`, `Vitals`: the combat messages in order and the own HP / EXP / level with their invariants |
//! | [`dialog`] | `DialogLog`: the NPC dialog store (keys, answers, pages, the stale rule) (WP-TEST-19) |
//! | [`prices`] | `ShopRates`: what a purchase and a sale must cost (`flyff_rules::item::price`) (WP-TEST-19) |
//! | [`shopwin`] | `ShopWindow`: the four tabs of the open NPC shop (WP-TEST-19) |
//! | [`buffs`] | `BuffMirror`: the own buffs from `SetSkillState` / `RemoveSkillInfluence` (WP-TEST-19) |
//! | [`skills`] | `SkillMirror` (the 45 slots, skill points, `UseSkillNtf`, job changes) and the `DstLedger` of every `SetDestParam` / `ResetDestParam` (WP-TEST-22) |
//! | [`party`] | `PartyMirror`: the party record, invitations, `PartyExp` (WP-TEST-22) |
//! | [`duel`] | `DuelMirror`: `SetDuel`, `DuelStart` flags, the countdown (WP-TEST-22) |
//! | [`flight`] | `FlightMirror`: ride notifications, `SetFuel`, flight EXP (WP-TEST-22) |
//! | [`trade`], [`bank`], [`mailbox`], [`vendor`], [`pet`], [`smelt`], [`notices`] | the M4b mirrors: the player trade, the three bank compartments, the mailbox, the personal shops, the summoned pet, the safe-smelt answers and the `Text` lines (WP-TEST-19) |
//! | [`actions`] | `target`, `attack_until_dead`, `pick_up_nearby`, `wait_level`, `revive`, the inventory actions and (M4) the NPC, shop, buff, ctrl, trade, bank, mail, vendor, upgrade and pet actions |
//!
//! The bot is one task's value: every operation is an `async fn` on `&mut Bot` that pumps the socket and the
//! simulation (60 Hz in real time, 4 frames per server tick in lockstep) until its condition holds. Several bots in
//! one test are driven with `tokio::join!` over their futures. The time base of every wait is the bot's own sim
//! frame counter (`within` = frames / 60), so a wait behaves the same in both paces.

pub mod actions;
pub mod assets;
pub mod bank;
pub mod buffs;
pub mod chat;
pub mod clock;
pub mod cost;
pub mod dialog;
pub mod duel;
pub mod fight;
pub mod flight;
pub mod guild;
pub mod guildbank;
pub mod items;
pub mod karma;
pub mod kpi;
pub mod lockstep;
pub mod mailbox;
pub mod me;
pub mod messenger;
pub mod mirror;
pub mod notices;
pub mod party;
pub mod pet;
pub mod playerdata;
pub mod prices;
pub mod reattach;
pub mod relation;
pub mod session;
pub mod shopwin;
pub mod siege;
pub mod skills;
pub mod smelt;
pub mod trade;
pub mod transport;
pub mod vendor;
pub mod war;
// ---- the M7 mirrors (task tests-m7)
pub mod event;
pub mod lord;
pub mod quiz;
pub mod secretroom;

use crate::ws;
use anyhow::Context as _;
use assets::BotShared;
use clock::{ClockEstimator, FRAME_MS};
use flyff_proto::{PROTO_HASH, dispatch_server, pb};
use flyff_sim::num::Vec3;
use kpi::{KpiCollector, KpiHub, PosSample, PosSink};
use lockstep::LockMember;
use me::{JobStatus, SelfState};
use mirror::{WorldEvent, WorldMirror};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use transport::{Inbound, Link};

pub use assets::WorldInfo;
pub use me::{Arrival, WalkMode};
pub use transport::LatencySpec;

/// Frames of the simulation per second.
pub const FRAMES_PER_SECOND: f64 = 60.0;
/// Sim frames per server tick.
pub const FRAMES_PER_TICK: u64 = 4;
/// The most frames one catch-up step runs (the browser's `MAX_STEPS_PER_CALL` is 60).
const MAX_CATCH_UP: u64 = 8;
/// How long a lockstep turn waits, after the tick, for the answer of the lobby to the request that tick handled (see
/// `Bot::lock_settle`): the answer needs a few milliseconds on the socket; a request that needs a further tick is answered later.
const LOBBY_ANSWER_WAIT: Duration = Duration::from_millis(250);

/// How a bot is paced (Plan/60 §11.3).
#[derive(Clone)]
pub enum Pace {
    /// The bot runs its own 60 Hz loop; waits are generous.
    RealTime,
    /// The bot is one seat of a lockstep group over a manually ticked in-process server.
    Lockstep(LockMember),
}

impl std::fmt::Debug for Pace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Pace::RealTime => f.write_str("RealTime"),
            Pace::Lockstep(m) => write!(f, "Lockstep(seat {})", m.index),
        }
    }
}

/// How `leave` ends the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaveMode {
    /// `ReturnToCharSelect`: the socket stays open, the character list follows.
    CharSelect,
    /// `ReqLeave`, then the socket is closed.
    Quit,
    /// The socket is dropped without a word.
    DropSocket,
}

/// The kind of a chat line (`chat`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatKind {
    /// A plain line, heard by the visibility set.
    Say,
    /// `/shout text`.
    Shout,
    /// `/whisper name text`.
    Whisper(String),
}

/// The character the bot plays.
#[derive(Clone, Debug)]
pub struct CharSpec {
    /// Name (4..16 letters).
    pub name: String,
    /// Character slot (0..2).
    pub slot: u32,
    /// 0 male, 1 female.
    pub sex: u32,
    /// The bank PIN (4 digits).
    pub bank_pin: String,
}

impl CharSpec {
    /// A male character in slot 0.
    pub fn new(name: &str) -> CharSpec {
        CharSpec {
            name: name.to_owned(),
            slot: 0,
            sex: 0,
            bank_pin: "1234".to_owned(),
        }
    }
}

/// Another mover's HP is believed for this long after it was last seen (20 s): no message tells a regeneration.
pub const OTHERS_HP_FRESH_FRAMES: u64 = 1200;

/// Everything a bot needs to start (Plan/60 §11.4).
#[derive(Clone)]
pub struct BotConfig {
    /// `http://host:port` of the server.
    pub base_url: String,
    /// Account name.
    pub account: String,
    /// Account password.
    pub password: String,
    /// `force` of the login (takes over a lingering session).
    pub force_login: bool,
    /// The character.
    pub character: CharSpec,
    /// Pacing.
    pub pace: Pace,
    /// Latency injection (real time only).
    pub latency: Option<LatencySpec>,
    /// Seed of the cosmetic RNG of the sim.
    pub seed: u64,
    /// Decoded messages kept for failure reports (200).
    pub log_capacity: usize,
    /// The process-wide shared data and chunk cache; `None`: this bot has its own copy of everything.
    pub shared: Option<Arc<BotShared>>,
    /// The K7 hub of the run.
    pub hub: Option<Arc<KpiHub>>,
    /// A short name for reports and K7 (default: the account).
    pub label: String,
    /// `Hello.client_build` instead of the web build id of the server (tests of the reload path).
    pub client_build: Option<String>,
    /// Lean client sim (playerbots): remote movers that stand still are not stepped ([`flyff_sim::client::ClientSim::set_lean`]).
    /// Off for the rule tests, which compare positions with the browser's.
    pub lean: bool,
}

impl BotConfig {
    /// A real-time bot with a character named after nothing yet (call [`BotConfig::character`]).
    pub fn new(base_url: &str, account: &str, password: &str, character: &str) -> BotConfig {
        BotConfig {
            base_url: base_url.to_owned(),
            account: account.to_owned(),
            password: password.to_owned(),
            force_login: false,
            character: CharSpec::new(character),
            pace: Pace::RealTime,
            latency: None,
            seed: 1,
            log_capacity: 200,
            shared: None,
            hub: None,
            label: account.to_owned(),
            client_build: None,
            lean: false,
        }
    }
}

/// Why a bot failed.
#[derive(Clone, Debug, PartialEq)]
pub enum BotErrorKind {
    /// The setup failed (HTTP, WebSocket, data).
    Setup(String),
    /// `POST /api/login` was refused.
    LoginRefused {
        /// HTTP status.
        status: u16,
        /// `code` of the body.
        code: i32,
        /// `tid` of the body.
        tid: i32,
    },
    /// `HelloAck{RELOAD_REQUIRED}`: a test failure (Plan/60 §11.2 item 1).
    ReloadRequired,
    /// Another refusing `HelloAck`.
    HelloRefused(String),
    /// A `Kick`.
    Kicked {
        /// The reason.
        reason: String,
        /// The detail text.
        detail: String,
        /// The close code, when one was seen.
        code: Option<u16>,
    },
    /// The connection ended.
    Closed(Option<u16>),
    /// A `LobbyError`.
    Lobby {
        /// The legacy code.
        code: i32,
        /// The message id.
        tid: i32,
    },
    /// A wait ran out.
    Timeout(String),
    /// The server sent something the bot cannot follow.
    Protocol(String),
}

impl std::fmt::Display for BotErrorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BotErrorKind::Setup(s) => write!(f, "setup failed: {s}"),
            BotErrorKind::LoginRefused { status, code, tid } => {
                write!(f, "login refused (HTTP {status}, code {code}, tid {tid})")
            }
            BotErrorKind::ReloadRequired => f.write_str("HelloAck RELOAD_REQUIRED"),
            BotErrorKind::HelloRefused(r) => write!(f, "HelloAck refused: {r}"),
            BotErrorKind::Kicked {
                reason,
                detail,
                code,
            } => write!(f, "kicked: {reason} {detail} (close code {code:?})"),
            BotErrorKind::Closed(c) => write!(f, "the connection closed (code {c:?})"),
            BotErrorKind::Lobby { code, tid } => write!(f, "LobbyError code {code} tid {tid}"),
            BotErrorKind::Timeout(w) => write!(f, "timed out waiting for {w}"),
            BotErrorKind::Protocol(p) => write!(f, "protocol: {p}"),
        }
    }
}

/// A bot failure: what, in which step, with the last decoded messages (boxed: it is the `Err` of every operation).
#[derive(Clone, Debug, PartialEq)]
pub struct BotError(pub Box<BotErrorData>);

impl std::ops::Deref for BotError {
    type Target = BotErrorData;
    fn deref(&self) -> &BotErrorData {
        &self.0
    }
}

impl BotError {
    /// A failure of `bot` in `step`.
    pub fn new(step: &str, bot: &str, kind: BotErrorKind, last_messages: Vec<String>) -> BotError {
        BotError(Box::new(BotErrorData {
            step: step.to_owned(),
            bot: bot.to_owned(),
            kind,
            last_messages,
        }))
    }
}

/// The data of a [`BotError`].
#[derive(Clone, Debug, PartialEq)]
pub struct BotErrorData {
    /// The scenario step (`login`, `enter_world`, `walk_to`, ...).
    pub step: String,
    /// The bot's label.
    pub bot: String,
    /// What went wrong.
    pub kind: BotErrorKind,
    /// The last `log_capacity` decoded messages (JSON lines).
    pub last_messages: Vec<String>,
}

/// One message of a bot's log ([`Bot::message_log`]): the message itself, rendered to its JSON line only when read.
#[derive(Clone, Debug)]
struct LogEntry {
    frame: u64,
    obj: u32,
    body: pb::server_msg::Msg,
}

impl LogEntry {
    /// The JSON line `{"f", "obj", "msg", "d"}` (the debug text cut at 360 bytes).
    fn render(&self) -> String {
        let mut t = format!("{:?}", self.body);
        if t.len() > 360 {
            let mut cut = 360;
            while !t.is_char_boundary(cut) {
                cut -= 1;
            }
            t.truncate(cut);
            t.push_str("...");
        }
        serde_json::json!({ "f": self.frame, "obj": self.obj, "msg": self.body.case().name(), "d": t })
            .to_string()
    }
}

impl std::fmt::Display for BotErrorData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "bot {} failed in step `{}`: {}",
            self.bot, self.step, self.kind
        )?;
        if !self.last_messages.is_empty() {
            write!(f, "\nlast {} messages:", self.last_messages.len())?;
            for l in &self.last_messages {
                write!(f, "\n  {l}")?;
            }
        }
        Ok(())
    }
}

impl std::fmt::Display for BotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for BotError {}

/// Where the bot is in the session (11 §2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotState {
    /// Connected, `Hello` sent.
    Connecting,
    /// At the character select.
    Lobby,
    /// `EnterWorld` sent / the world is loading.
    Entering,
    /// In the world.
    InWorld,
    /// The session ended.
    Closed,
}

/// The own position at one step, for the oracles of the scenarios (`Bot::trace`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TracePoint {
    /// Lockstep: server ticks completed when the step ran (the tick that processes what this step sends);
    /// real time: 0.
    pub tick: u64,
    /// The local sim frame after the step.
    pub frame: u64,
    /// The own position after the step.
    pub pos: Vec3,
}

/// The tallies of one bot (the observed-message report).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Received `ServerMsg` cases.
    pub server: BTreeMap<&'static str, u64>,
    /// Sent `ClientEnvelope` cases.
    pub client: BTreeMap<&'static str, u64>,
    /// Received cases the bot has no handler for.
    pub unhandled: BTreeMap<&'static str, u64>,
}

/// One slot of the character list.
#[derive(Clone, Debug, PartialEq)]
pub struct CharSlotInfo {
    /// Slot.
    pub slot: u32,
    /// Character id.
    pub id_player: u32,
    /// Name.
    pub name: String,
    /// The world listed.
    pub world_id: u32,
    /// The saved position.
    pub pos: Option<Vec3>,
}

/// What `walk_route` reports.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteReport {
    /// One arrival per waypoint.
    pub arrivals: Vec<Arrival>,
    /// Total sim frames.
    pub frames: u64,
}

/// A received message picked by `expect_msg`.
#[derive(Clone, Debug, PartialEq)]
pub struct Got<M> {
    /// `ServerMsg.obj_id`.
    pub obj_id: u32,
    /// The message.
    pub msg: M,
}

/// A server message type `expect_msg` can pick.
pub trait ServerMsgCase: Sized + Clone {
    /// The message when `m` is this case.
    fn pick(m: &pb::server_msg::Msg) -> Option<&Self>;
}

macro_rules! server_msg_cases {
    ($($t:ident),* $(,)?) => {$(
        impl ServerMsgCase for pb::$t {
            fn pick(m: &pb::server_msg::Msg) -> Option<&Self> {
                match m {
                    pb::server_msg::Msg::$t(v) => Some(v),
                    _ => None,
                }
            }
        }
    )*};
}
server_msg_cases!(
    MoverStateNtf,
    MoverKeyframe,
    DestPosNtf,
    SetDestObjNtf,
    DelObj,
    MotionNtf,
    ChatNtf,
    ServerTime,
    HelloAck,
    Kick,
    LobbyError,
    CharList,
    WorldReadInfo,
    Replace,
    GameTimer,
    Environment,
    EnvironmentAll,
    DestAngle,
    SetPos,
    Shout,
    Whisper,
    Say,
    ReturnSay,
    DefinedText,
    Text,
    SystemNotice,
    AddGameJoin,
    BotListNtf,
);

macro_rules! boxed_server_msg_cases {
    ($($t:ident),* $(,)?) => {$(
        impl ServerMsgCase for pb::$t {
            fn pick(m: &pb::server_msg::Msg) -> Option<&Self> {
                match m {
                    pb::server_msg::Msg::$t(v) => Some(&**v),
                    _ => None,
                }
            }
        }
    )*};
}
boxed_server_msg_cases!(SpawnSelf, SpawnPlayer, SpawnNpc, SpawnItem);

/// A fetched collision chunk `(lx, lz, bytes or the error text)`.
type ChunkResult = (u32, u32, Result<Arc<Vec<u8>>, String>);

/// The headless bot.
pub struct Bot {
    pub(crate) cfg: BotConfig,
    addr: SocketAddr,
    /// The shared data.
    pub shared: Arc<BotShared>,
    pub(crate) link: Option<Link>,
    pub(crate) clock: ClockEstimator,
    pub(crate) world: WorldMirror,
    pub(crate) me: SelfState,
    pub(crate) items: items::ItemMirror,
    pub(crate) fight: fight::FightLog,
    pub(crate) dialog: dialog::DialogLog,
    pub(crate) shop: shopwin::ShopWindow,
    /// The answers to `QuestHelperReqNpcPos`: how many came, the last place (`None`: the server said it does not know).
    pub(crate) npc_pos: (u32, Option<Vec3>),
    /// `ResurrectionMessage` offers received (a priest offers to resurrect the dead bot).
    pub(crate) resurrection_offers: u32,
    /// The frames from which food and pills may be used again (the server's cooldown groups 1 and 2, `CooltimeMgr`), set by
    /// [`Bot::use_item`] (session 45: a pill tried again within its 10 s was refused unseen).
    pub(crate) item_ready_at: [u64; 2],
    pub(crate) buffs: buffs::BuffMirror,
    pub(crate) skills: skills::SkillMirror,
    pub(crate) dst: skills::DstLedger,
    pub(crate) karma: karma::KarmaMirror,
    pub(crate) party: party::PartyMirror,
    pub(crate) duel: duel::DuelMirror,
    pub(crate) flight: flight::FlightMirror,
    pub(crate) trade: trade::TradeMirror,
    pub(crate) bank: bank::BankMirror,
    pub(crate) mailbox: mailbox::MailMirror,
    pub(crate) vendor: vendor::VendorMirror,
    pub(crate) pet: pet::PetMirror,
    pub(crate) smelt: smelt::SmeltLog,
    pub(crate) notices: notices::NoticeLog,
    // ---- the M6 mirrors (task tests-m6)
    pub(crate) guild: guild::GuildMirror,
    pub(crate) guildbank: guildbank::GuildBankMirror,
    pub(crate) war: war::WarMirror,
    pub(crate) siege: siege::SiegeMirror,
    pub(crate) messenger: messenger::MessengerMirror,
    pub(crate) chat: chat::ChatLog,
    pub(crate) relation: relation::RelationMirror,
    pub(crate) playerdata: playerdata::PlayerCache,
    // ---- tax (task tax-tower)
    /// The last `TaxAllInfo` the server sent (the join batch, every rate set and every weekly change).
    pub(crate) tax_info: Option<pb::TaxAllInfo>,
    /// The last `TaxSetTaxRateOpenWnd` (the master of the next owner at login and at the secret room's close).
    pub(crate) tax_rate_wnd: Option<pb::TaxSetTaxRateOpenWnd>,
    // ---- the M7 mirrors (task tests-m7)
    pub(crate) events: event::EventMirror,
    pub(crate) lord: lord::LordMirror,
    pub(crate) secret_room: secretroom::SecretRoomMirror,
    pub(crate) quiz: quiz::QuizMirror,
    /// The frame of the last `QueryPostMail` / `QueryMailBoxReq` the bot sent (the pauses of VR-029).
    pub(crate) last_mail_send: Option<u64>,
    pub(crate) last_mail_query: Option<u64>,
    /// The frame of the last `SmeltSafetyReq` (PL-076 pacing).
    pub(crate) last_smelt: Option<u64>,
    /// The frame of the last `ScriptDlg` the bot sent (the 400 ms throttle of VR-061).
    pub(crate) last_dialog_send: Option<u64>,
    pub(crate) state: BotState,
    t0: Instant,
    pub(crate) inbox: VecDeque<(u32, pb::server_msg::Msg)>,
    log: VecDeque<LogEntry>,
    /// What was sent and received, by case.
    pub tally: Tally,
    fatal: Option<BotErrorKind>,
    step: String,
    pub(crate) hello_ack: Option<pb::HelloAck>,
    pub(crate) char_list: Option<pb::CharList>,
    pub(crate) lobby_error: Option<pb::LobbyError>,
    token: String,
    // clock
    pub(crate) time_echoes: Vec<u32>,
    /// `client_frame` sent -> the frames it was shifted by (half the measured round trip, see `send_time_req`).
    pub(crate) time_shifts: std::collections::HashMap<u32, u32>,
    time_reqs_sent: u32,
    next_time_req: Instant,
    // world loading
    pub(crate) pending_world: Option<(WorldInfo, Vec3)>,
    chunk_tx: mpsc::UnboundedSender<ChunkResult>,
    chunk_rx: mpsc::UnboundedReceiver<ChunkResult>,
    chunks_loaded: HashSet<(u32, u32)>,
    chunks_inflight: HashSet<(u32, u32)>,
    window_land: Option<(i64, i64)>,
    /// Chunk failures (the window keeps going).
    pub chunk_errors: Vec<String>,
    // frames
    pub(crate) last_batch_frame: u64,
    pub(crate) batch_no: u64,
    join_batch: Vec<&'static str>,
    pub(crate) joined_at: Option<(u64, u64)>,
    pub(crate) join_pos: Option<Vec3>,
    last_job: JobStatus,
    /// A walk or a fight ends early when an invitation arrives while the bot is in no party ([`Bot::set_break_on_invite`]).
    break_on_invite: bool,
    /// Whispers from outside the connection ([`Bot::set_inbox`]).
    told: Option<chat::Inbox>,
    /// Set from outside: the walk or fight under way ends at once ([`Bot::talk_waiting`]; the GM's `/bot summon`).
    poke: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// The invitations its owner has answered ([`Bot::note_invites_answered`]).
    invites_answered: usize,
    /// The fight log's sequence number up to which its owner has read what was said to it and the trade and duel requests
    /// ([`Bot::note_talk_seen`]).
    talk_seen: u64,
    /// The frame each skill was last sent in a fight ([`Bot::attack_until_dead`]): its cool-down runs across fights.
    pub(crate) skill_sent_at: BTreeMap<u32, u64>,
    /// Melee combo steps (ATK2..ATK4) the own sim chained and the bot sent ([`Bot::step_frames`]).
    pub combo_steps: u64,
    // lockstep
    lock_started: bool,
    /// The game inbox length before `EnterWorld` was sent (lockstep: wait until the join is in the inbox).
    enter_base: Option<usize>,
    /// The frame the current lockstep round started at (what the round's time requests announce).
    lock_frame: Option<u32>,
    trace: Option<Vec<TracePoint>>,
    sink: Option<Arc<PosSink>>,
}

pub(crate) fn parse_addr(base_url: &str) -> Result<SocketAddr, BotErrorKind> {
    let rest = base_url
        .strip_prefix("http://")
        .or_else(|| base_url.strip_prefix("ws://"))
        .ok_or_else(|| BotErrorKind::Setup(format!("{base_url:?} is not an http:// URL")))?;
    let authority = rest.split('/').next().unwrap_or(rest);
    authority
        .to_socket_addrs()
        .map_err(|e| BotErrorKind::Setup(format!("{authority:?} does not resolve: {e}")))?
        .next()
        .ok_or_else(|| BotErrorKind::Setup(format!("{authority:?} does not resolve")))
}

impl Bot {
    // ---- construction ------------------------------------------------------------------------------------------

    /// Login + `Hello` (Plan/60 §11.4 `connect`): returns at the character select.
    pub async fn connect(cfg: BotConfig) -> Result<Bot, BotError> {
        let label = cfg.label.clone();
        let fail = |step: &str, kind: BotErrorKind| BotError::new(step, &label, kind, Vec::new());
        let addr = parse_addr(&cfg.base_url).map_err(|k| fail("connect", k))?;
        let shared = match &cfg.shared {
            Some(s) => Arc::clone(s),
            None => BotShared::load(addr)
                .await
                .map_err(|e| fail("connect", BotErrorKind::Setup(format!("{e:#}"))))?,
        };
        let ok = session::login(&shared, addr, &cfg.account, &cfg.password, cfg.force_login)
            .await
            .map_err(|k| fail("login", k))?;
        let link = Link::connect(&format!("ws://{addr}/ws"), cfg.latency)
            .await
            .map_err(|e| fail("connect", BotErrorKind::Setup(format!("{e:#}"))))?;
        let mut world = WorldMirror::new(Arc::clone(&shared), cfg.seed as u32)
            .map_err(|e| fail("connect", BotErrorKind::Setup(format!("{e:#}"))))?;
        world.sim.set_lean(cfg.lean);
        let (chunk_tx, chunk_rx) = mpsc::unbounded_channel();
        let now = Instant::now();
        let mut bot = Bot {
            cfg,
            addr,
            shared,
            link: Some(link),
            clock: ClockEstimator::new(),
            world,
            me: SelfState::new(),
            items: items::ItemMirror::new(),
            fight: fight::FightLog::default(),
            dialog: dialog::DialogLog::default(),
            shop: shopwin::ShopWindow::default(),
            npc_pos: (0, None),
            resurrection_offers: 0,
            item_ready_at: [0; 2],
            buffs: buffs::BuffMirror::default(),
            skills: skills::SkillMirror::default(),
            dst: skills::DstLedger::default(),
            karma: karma::KarmaMirror::default(),
            party: party::PartyMirror::default(),
            duel: duel::DuelMirror::default(),
            flight: flight::FlightMirror::default(),
            trade: trade::TradeMirror::default(),
            bank: bank::BankMirror::default(),
            mailbox: mailbox::MailMirror::default(),
            vendor: vendor::VendorMirror::default(),
            pet: pet::PetMirror::default(),
            smelt: smelt::SmeltLog::default(),
            notices: notices::NoticeLog::default(),
            guild: guild::GuildMirror::default(),
            guildbank: guildbank::GuildBankMirror::default(),
            war: war::WarMirror::default(),
            siege: siege::SiegeMirror::default(),
            messenger: messenger::MessengerMirror::default(),
            chat: chat::ChatLog::default(),
            relation: relation::RelationMirror::default(),
            playerdata: playerdata::PlayerCache::default(),
            tax_info: None,
            tax_rate_wnd: None,
            events: event::EventMirror::default(),
            lord: lord::LordMirror::default(),
            secret_room: secretroom::SecretRoomMirror::default(),
            quiz: quiz::QuizMirror::default(),
            last_mail_send: None,
            last_mail_query: None,
            last_smelt: None,
            last_dialog_send: None,
            state: BotState::Connecting,
            t0: now,
            inbox: VecDeque::new(),
            log: VecDeque::new(),
            tally: Tally::default(),
            fatal: None,
            step: "hello".to_owned(),
            hello_ack: None,
            char_list: None,
            lobby_error: None,
            token: ok.token,
            time_echoes: Vec::new(),
            time_shifts: std::collections::HashMap::new(),
            time_reqs_sent: 0,
            next_time_req: now,
            pending_world: None,
            chunk_tx,
            chunk_rx,
            chunks_loaded: HashSet::new(),
            chunks_inflight: HashSet::new(),
            window_land: None,
            chunk_errors: Vec::new(),
            last_batch_frame: 0,
            batch_no: 0,
            join_batch: Vec::new(),
            joined_at: None,
            join_pos: None,
            last_job: JobStatus::Idle,
            break_on_invite: false,
            told: None,
            poke: None,
            invites_answered: 0,
            talk_seen: 0,
            skill_sent_at: BTreeMap::new(),
            combo_steps: 0,
            lock_started: false,
            enter_base: None,
            lock_frame: None,
            trace: None,
            sink: None,
        };
        bot.send_hello();
        bot.step("hello");
        bot.wait_until_real(
            Duration::from_secs(20),
            "the HelloAck and the CharList",
            |b| b.hello_ack.is_some() && b.char_list.is_some(),
        )
        .await?;
        Ok(bot)
    }

    fn send_hello(&mut self) {
        let msg = pb::Hello {
            token: self.token.clone(),
            proto_hash: PROTO_HASH.to_owned(),
            client_build: self
                .cfg
                .client_build
                .clone()
                .unwrap_or_else(|| self.shared.build_id.clone()),
            client_frame: 0,
            reattach: false,
        };
        self.send(msg);
    }

    /// Names the step the following operations belong to (reported with an error).
    pub fn step(&mut self, name: &str) {
        self.step = name.to_owned();
    }

    // ---- accessors ----------------------------------------------------------------------------------------------

    /// The world mirror.
    pub fn world(&self) -> &WorldMirror {
        &self.world
    }

    /// The own character's state.
    pub fn me(&self) -> &SelfState {
        &self.me
    }

    /// The own inventory, equipment and gold as the item messages told them (WP-TEST-13).
    pub fn items(&self) -> &items::ItemMirror {
        &self.items
    }

    /// The combat messages in order and the own HP / EXP / level (WP-TEST-13).
    pub fn fight(&self) -> &fight::FightLog {
        &self.fight
    }

    /// Mutable access to the fight record (a script that starts a new measurement clears lists).
    pub fn fight_mut(&mut self) -> &mut fight::FightLog {
        &mut self.fight
    }

    /// The NPC dialog as the player sees it (WP-TEST-19).
    pub fn dialog(&self) -> &dialog::DialogLog {
        &self.dialog
    }

    /// The open NPC shop (WP-TEST-19).
    pub fn shop(&self) -> &shopwin::ShopWindow {
        &self.shop
    }

    /// The own buffs (WP-TEST-19).
    pub fn buffs(&self) -> &buffs::BuffMirror {
        &self.buffs
    }

    /// The own job-skill table, skill points and the casts in view (WP-TEST-22).
    pub fn skills(&self) -> &skills::SkillMirror {
        &self.skills
    }

    /// The sum of every `SetDestParam` / `ResetDestParam` per mover and DST (WP-TEST-22).
    pub fn dst(&self) -> &skills::DstLedger {
        &self.dst
    }

    /// The karma of the players in view (before v8).
    pub fn karma(&self) -> &karma::KarmaMirror {
        &self.karma
    }

    /// The party the bot is in and its invitations (WP-TEST-22).
    pub fn party(&self) -> &party::PartyMirror {
        &self.party
    }

    /// The duel messages (WP-TEST-22).
    pub fn duel(&self) -> &duel::DuelMirror {
        &self.duel
    }

    /// Rides, fuel and flight EXP (WP-TEST-22).
    pub fn flight(&self) -> &flight::FlightMirror {
        &self.flight
    }

    /// The player trade: requests, the open trade with both offers, how trades ended (WP-TEST-19).
    pub fn trade(&self) -> &trade::TradeMirror {
        &self.trade
    }

    /// The three bank compartments and the answers of the bank dialog (WP-TEST-19).
    pub fn bank(&self) -> &bank::BankMirror {
        &self.bank
    }

    /// The mailbox (WP-TEST-19).
    pub fn mailbox(&self) -> &mailbox::MailMirror {
        &self.mailbox
    }

    /// The own personal shop and the shops in view (WP-TEST-19).
    pub fn vendor(&self) -> &vendor::VendorMirror {
        &self.vendor
    }

    /// The summoned pet (WP-TEST-19).
    pub fn pet(&self) -> &pet::PetMirror {
        &self.pet
    }

    /// The answers of the safe smelt (WP-TEST-19).
    pub fn smelt(&self) -> &smelt::SmeltLog {
        &self.smelt
    }

    /// The `Text` lines received (WP-TEST-19).
    pub fn notices(&self) -> &notices::NoticeLog {
        &self.notices
    }

    /// The guild table and the own guild (task tests-m6).
    pub fn guild(&self) -> &guild::GuildMirror {
        &self.guild
    }

    /// The guild bank window (task tests-m6).
    pub fn guildbank(&self) -> &guildbank::GuildBankMirror {
        &self.guildbank
    }

    /// The declared guild war (task tests-m6).
    pub fn war(&self) -> &war::WarMirror {
        &self.war
    }

    /// The weekly guild siege (task tests-m6).
    pub fn siege(&self) -> &siege::SiegeMirror {
        &self.siege
    }

    // ---- the M7 mirrors (task tests-m7)

    /// The event flags, the Event.lua descriptions, the game rates, the coupons and the captions (task tests-m7). Named `event_mirror` because
    /// [`Bot::events`] is the world-event log (spawn, despawn, teleport) of the visibility scenario.
    pub fn event_mirror(&self) -> &event::EventMirror {
        &self.events
    }

    /// The lord system: the election, the lord events and skills (task tests-m7).
    pub fn lord(&self) -> &lord::LordMirror {
        &self.lord
    }

    /// The secret room: manager and side states, tender and line-up windows, the war info (task tests-m7).
    pub fn secret_room(&self) -> &secretroom::SecretRoomMirror {
        &self.secret_room
    }

    /// The quiz: states, messages, questions and notices (task tests-m7).
    pub fn quiz(&self) -> &quiz::QuizMirror {
        &self.quiz
    }

    // ---- tax (task tax-tower)

    /// The last `TaxAllInfo`: owners (`NULL_ID` = none) and rates of East, West and the lord.
    pub fn tax_info(&self) -> Option<&pb::TaxAllInfo> {
        self.tax_info.as_ref()
    }

    /// The last `TaxSetTaxRateOpenWnd`: the continent whose rates this master has to choose and the bounds.
    pub fn tax_rate_wnd(&self) -> Option<&pb::TaxSetTaxRateOpenWnd> {
        self.tax_rate_wnd.as_ref()
    }

    /// The owner (guild id; the lord's character id for `255`) and the rates `(kind, percent)` of `continent` (15 East,
    /// 240 West, 255 the lord) in the last `TaxAllInfo`.
    pub fn tax_of(&self, continent: u32) -> Option<(u32, Vec<(u32, i32)>)> {
        self.tax_info
            .as_ref()?
            .continents
            .iter()
            .find(|c| c.continent == continent)
            .map(|c| {
                (
                    c.owner_id,
                    c.rates.iter().map(|r| (r.kind, r.rate)).collect(),
                )
            })
    }

    /// `TaxSetTaxRate`: the master of the guild that will own `continent` chooses its next rates (percent). The server
    /// refuses silently; the answer is a `TaxAllInfo` to everybody.
    pub fn set_tax_rate(&mut self, continent: u32, sales: i32, purchase: i32) {
        self.send(pb::TaxSetTaxRate {
            continent,
            sales_rate: sales,
            purchase_rate: purchase,
        });
    }

    /// `HeavenTowerTeleport`: buys floor `floor` (1..=5) of the Heaven Tower at the NPC.
    pub fn heaven_tower(&mut self, floor: i32) {
        self.send(pb::HeavenTowerTeleport { floor });
    }

    /// The messenger: friends, requests, notes, summons (task tests-m6).
    pub fn messenger(&self) -> &messenger::MessengerMirror {
        &self.messenger
    }

    /// The chat lines heard and the defined texts with their arguments (task tests-m6).
    pub fn chat_log(&self) -> &chat::ChatLog {
        &self.chat
    }

    /// Couple, campus, honor and cheering (task tests-m6).
    pub fn relation(&self) -> &relation::RelationMirror {
        &self.relation
    }

    /// The player-data cache (task tests-m6).
    pub fn playerdata(&self) -> &playerdata::PlayerCache {
        &self.playerdata
    }

    /// The KPIs observed so far.
    pub fn kpi(&self) -> &KpiCollector {
        &self.world.kpi
    }

    /// Mutable KPIs (the scenario samples K3 into them).
    pub fn kpi_mut(&mut self) -> &mut KpiCollector {
        &mut self.world.kpi
    }

    /// The session state.
    pub fn state(&self) -> BotState {
        self.state
    }

    /// The server's HTTP address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The configuration the bot was started with.
    pub fn config(&self) -> &BotConfig {
        &self.cfg
    }

    /// The character [`Bot::ensure_character`] creates when the account has none (a playerbot tries another name after a refusal).
    pub fn set_character(&mut self, spec: CharSpec) {
        self.cfg.character = spec;
    }

    /// Starts (`true`) or stops recording the own position after every step.
    pub fn trace(&mut self, on: bool) {
        self.trace = on.then(Vec::new);
    }

    /// Publishes the own position after every step into `sink` (for the observers of the run).
    pub fn publish_to(&mut self, sink: Arc<PosSink>) {
        self.sink = Some(sink);
    }

    /// The positions recorded since [`Bot::trace`] was switched on.
    pub fn trace_points(&self) -> &[TracePoint] {
        self.trace.as_deref().unwrap_or_default()
    }

    /// Lockstep: the server ticks completed so far; real time: 0.
    pub fn tick(&self) -> u64 {
        match &self.cfg.pace {
            Pace::Lockstep(m) => m.group.ticks(),
            Pace::RealTime => 0,
        }
    }

    /// The label.
    pub fn label(&self) -> &str {
        &self.cfg.label
    }

    /// The local sim frame (the time base of every wait).
    pub fn frame(&self) -> u64 {
        self.world.sim.frame()
    }

    /// The own position, when in the world.
    pub fn pos(&self) -> Option<Vec3> {
        self.me.pos(&self.world.sim)
    }

    /// The own object id (0 outside the world).
    pub fn obj_id(&self) -> u32 {
        self.me.obj_id
    }

    /// The message names of the join batch (the frame that carried `SpawnSelf`), in wire order.
    pub fn join_batch(&self) -> &[&'static str] {
        &self.join_batch
    }

    /// The position of the join (`SpawnSelf.obj.pos`).
    pub fn join_pos(&self) -> Option<Vec3> {
        self.join_pos
    }

    /// The character list of the last `CharList`.
    pub fn char_list(&self) -> Option<&pb::CharList> {
        self.char_list.as_ref()
    }

    /// The `HelloAck`.
    pub fn hello_ack(&self) -> Option<&pb::HelloAck> {
        self.hello_ack.as_ref()
    }

    /// The server's frame now by this bot's clock estimate.
    pub fn server_frame_now(&self) -> f64 {
        self.clock.server_frame_at(self.frame())
    }

    /// The clock estimator.
    pub fn clock(&self) -> &ClockEstimator {
        &self.clock
    }

    /// The world events (spawns, despawns, teleports) in message order.
    pub fn events(&self) -> &[WorldEvent] {
        &self.world.events
    }

    /// The last decoded messages as JSON lines (at most `log_capacity`).
    pub fn message_log(&self) -> Vec<String> {
        self.log.iter().map(LogEntry::render).collect()
    }

    /// `true` once the collision window around the own position is loaded in the sim.
    pub fn world_ready(&self) -> bool {
        match (&self.world.world, self.pos()) {
            (Some(w), Some(p)) => {
                let win = w.window(p.x, p.z);
                !win.is_empty() && win.iter().all(|l| self.chunks_loaded.contains(l))
            }
            _ => false,
        }
    }

    /// Link counters: `(messages sent, bytes sent, messages received, bytes received)`.
    pub fn link_stats(&self) -> transport::LinkStats {
        self.link.as_ref().map(|l| l.stats).unwrap_or_default()
    }

    /// Seconds of in-world time since the join (frames / 60).
    pub fn seconds_in_world(&self) -> f64 {
        self.joined_at.map_or(0.0, |(f, _)| {
            (self.frame().saturating_sub(f)) as f64 / FRAMES_PER_SECOND
        })
    }

    // ---- errors --------------------------------------------------------------------------------------------------

    pub(crate) fn fail(&mut self, kind: BotErrorKind) {
        if self.fatal.is_none() {
            self.fatal = Some(kind);
        }
    }

    /// A [`BotError`] of this bot in the current step (the scripts of the tests raise their own failures with it).
    pub fn error(&self, kind: BotErrorKind) -> BotError {
        BotError::new(
            &self.step,
            &self.cfg.label,
            kind,
            self.log.iter().map(LogEntry::render).collect(),
        )
    }

    fn check(&self) -> Result<(), BotError> {
        match &self.fatal {
            Some(k) => Err(self.error(k.clone())),
            None => Ok(()),
        }
    }

    // ---- sending ---------------------------------------------------------------------------------------------------

    /// Sends one client message.
    pub fn send(&mut self, msg: impl Into<pb::client_envelope::Msg>) {
        let msg: pb::client_envelope::Msg = msg.into();
        *self.tally.client.entry(msg.case().name()).or_default() += 1;
        if let (Some(hub), pb::client_envelope::Msg::PlayerMoveState(s)) = (&self.cfg.hub, &msg)
            && let Some(p) = &s.pos
        {
            hub.note_send(self.me.obj_id, p.x, p.y, p.z);
        }
        let bytes = ws::encode(msg);
        if let Some(l) = self.link.as_mut() {
            l.send(bytes);
        }
    }

    pub(crate) fn perf_ms(&self) -> f64 {
        match self.cfg.pace {
            Pace::RealTime => self.t0.elapsed().as_secs_f64() * 1000.0,
            Pace::Lockstep(_) => self.frame() as f64 * FRAME_MS,
        }
    }

    /// `ServerTimeReq`. The server derives the stamp offset of the session as `estimate - client_frame` at the
    /// moment the request ARRIVES, which includes the one-way delay of the request: every state this client sends
    /// would be stamped late by that delay, and the observers' copies of this player lag by `delay x speed` (1.2 m
    /// at 200 ms and running speed; found by K3 with injected latency). The request therefore announces the frame
    /// the client will have reached when it arrives: `client_frame + rtt / 2` (the round trip measured so far; no
    /// shift before the first sample). The client's own estimator takes the shift out again (`time_shifts`).
    ///
    /// In lockstep both requests of a round (the echo at the start of the turn and the flush after the script's step)
    /// announce the frame the round started at, so that every sample of the gateway's median of five is the same
    /// `server frame - client frame` (the flush runs four frames later, before the tick).
    fn send_time_req(&mut self) -> u32 {
        let shift = if self.clock.synced() {
            (self.clock.rtt_ms() / 2.0 / FRAME_MS).round() as u32 // BOUNDS: a round trip is far below 2^32 frames
        } else {
            0
        };
        let base = self.lock_frame.unwrap_or(self.frame() as u32); // BOUNDS: the wire carries the low 32 bits
        let sent = base.wrapping_add(shift);
        self.time_shifts.insert(sent, shift);
        if self.time_shifts.len() > 64 {
            let oldest = self.time_shifts.keys().min().copied();
            if let Some(k) = oldest {
                self.time_shifts.remove(&k);
            }
        }
        let msg = pb::ServerTimeReq {
            client_frame: sent,
            client_perf_ms: self.perf_ms(),
        };
        self.time_reqs_sent += 1;
        self.next_time_req = Instant::now() + clock::next_request_after(self.time_reqs_sent);
        self.send(msg);
        sent
    }

    // ---- receiving ------------------------------------------------------------------------------------------------

    fn ingest(&mut self, item: Inbound) {
        match item {
            Inbound::Frame { raw, .. } => {
                cost::timed(cost::Part::Ingest, || self.ingest_frame(&raw))
            }
            Inbound::Closed(code) => {
                if self.state != BotState::Closed {
                    self.state = BotState::Closed;
                    // a kick that already named the reason keeps it; the close code is added
                    match &mut self.fatal {
                        Some(BotErrorKind::Kicked { code: c, .. }) => *c = code,
                        Some(_) => {}
                        None => self.fatal = Some(BotErrorKind::Closed(code)),
                    }
                }
            }
        }
    }

    fn ingest_frame(&mut self, raw: &[u8]) {
        let batch = match flyff_proto::decode_batch(raw) {
            Ok(b) => b,
            Err(e) => {
                self.fail(BotErrorKind::Protocol(format!(
                    "undecodable ServerBatch: {e}"
                )));
                return;
            }
        };
        self.batch_no += 1;
        self.last_batch_frame = batch.server_frame;
        let names: Vec<&'static str> = batch
            .msgs
            .iter()
            .filter_map(|m| m.msg.as_ref().map(|b| b.case().name()))
            .collect();
        let has_spawn_self = names.contains(&"SpawnSelf");
        for m in batch.msgs {
            let Some(body) = m.msg else { continue };
            let name = body.case().name();
            *self.tally.server.entry(name).or_default() += 1;
            self.log_line(m.obj_id, name, &body);
            if self.inbox.len() >= 4096 {
                self.inbox.pop_front();
            }
            self.inbox.push_back((m.obj_id, body.clone()));
            dispatch_server(self, m.obj_id, body);
        }
        if self.cfg.lean {
            self.sync_lean_keep();
        }
        if has_spawn_self {
            self.join_batch = names;
        }
    }

    /// Lean sim: the remote players it keeps stepping are the party's members in view (a bot follows and heals them by their sim
    /// position); every other player is left where the server's messages put it ([`flyff_sim::client::ClientSim::set_lean_keep`]).
    fn sync_lean_keep(&mut self) {
        let members: &[u32] = self
            .party
            .party
            .as_ref()
            .map_or(&[], |p| p.members.as_slice());
        let keep: Vec<flyff_common::ObjId> = if members.is_empty() {
            Vec::new()
        } else {
            self.world
                .players()
                .filter(|e| members.contains(&e.id_player))
                .map(|e| flyff_common::ObjId(e.id))
                .collect()
        };
        if keep.as_slice() != self.world.sim.lean_keep() {
            self.world.sim.set_lean_keep(keep);
        }
    }

    fn log_line(&mut self, obj_id: u32, name: &str, body: &pb::server_msg::Msg) {
        // `ServerTime` is session plumbing (the lockstep sync echoes); its frame estimate depends on the wall clock
        if self.cfg.log_capacity == 0 || name == "ServerTime" {
            return;
        }
        // The lobby replies come when the database write is done, on the real clock: their frame is not part of the
        // tick-exact record (a lockstep replay compares everything else of them).
        let frame = if matches!(name, "CharList" | "LobbyError" | "HelloAck") {
            0
        } else {
            self.last_batch_frame
        };
        // kept as the message, formatted only when read ([`LogEntry::render`]): formatting every message of every bot cost the
        // playerbots a good part of their ingest (session 40)
        let line = LogEntry {
            frame,
            obj: obj_id,
            body: body.clone(),
        };
        if self.log.len() >= self.cfg.log_capacity {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    // ---- the pump -------------------------------------------------------------------------------------------------

    /// Waits real time for a condition during the setup (the sim is not stepped by the caller's frames, the
    /// pump runs normally).
    async fn wait_until_real(
        &mut self,
        within: Duration,
        what: &str,
        mut pred: impl FnMut(&Bot) -> bool,
    ) -> Result<(), BotError> {
        let deadline = Instant::now() + within;
        loop {
            self.check()?;
            if pred(self) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(self.error(BotErrorKind::Timeout(what.to_owned())));
            }
            self.advance_real().await?;
        }
    }

    /// One unit of progress: in real time the next frame is stepped (or the next inbound item handled), in
    /// lockstep one server tick passes (see [`lockstep`]).
    pub async fn advance(&mut self) -> Result<(), BotError> {
        match self.cfg.pace.clone() {
            Pace::RealTime => self.advance_real().await,
            Pace::Lockstep(m) => self.advance_lock(&m).await,
        }
    }

    async fn advance_real(&mut self) -> Result<(), BotError> {
        self.check()?;
        self.drain_ready();
        self.start_world_load();
        self.check()?;
        // in lockstep the sim only runs in the turns of the group: waiting for the session setup never steps it
        let free_running = matches!(self.cfg.pace, Pace::RealTime);
        let target = (self.t0.elapsed().as_secs_f64() * FRAMES_PER_SECOND) as u64;
        let now = self.frame();
        if free_running && target > now {
            self.step_frames((target - now).min(MAX_CATCH_UP));
            return self.check();
        }
        let wake = if free_running {
            self.t0 + Duration::from_secs_f64((now + 1) as f64 / FRAMES_PER_SECOND)
        } else {
            Instant::now() + Duration::from_millis(5)
        };
        let Some(link) = self.link.as_mut() else {
            return Err(self.error(BotErrorKind::Closed(None)));
        };
        tokio::select! {
            biased;
            item = link.recv() => match item {
                Some(i) => self.ingest(i),
                None => self.ingest(Inbound::Closed(None)),
            },
            chunk = self.chunk_rx.recv() => {
                if let Some((lx, lz, r)) = chunk {
                    self.on_chunk(lx, lz, r);
                }
            }
            () = tokio::time::sleep_until(wake.into()) => {}
        }
        self.check()
    }

    /// Everything that is already there: inbound frames, fetched chunks and the whispers of the inbox.
    fn drain_ready(&mut self) {
        while let Some(item) = self.link.as_mut().and_then(Link::try_recv) {
            self.ingest(item);
        }
        let told = self
            .told
            .as_ref()
            .and_then(|i| i.lock().ok().map(|mut v| std::mem::take(&mut *v)))
            .unwrap_or_default();
        for m in told {
            let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
            self.chat.on_whisper(0, &m, seq, frame);
        }
        while let Ok((lx, lz, r)) = self.chunk_rx.try_recv() {
            self.on_chunk(lx, lz, r);
        }
    }

    /// Runs `n` sim frames, one `step(1)` at a time like the browser's loop at 60 Hz: the walk driver's input, the
    /// observations that fall due, `step`, the reporter's messages, the per-frame bookkeeping.
    fn step_frames(&mut self, n: u64) {
        cost::timed(cost::Part::Step, || self.step_frames_inner(n));
    }

    fn step_frames_inner(&mut self, n: u64) {
        for _ in 0..n {
            let frame = self.frame();
            self.world.resolve();
            self.last_job = self.me.drive(&mut self.world.sim, frame);
            cost::timed(cost::Part::Sim, || self.world.sim.step(1));
            let report = self.world.sim.control().report;
            for m in self.me.after_step(&report, 0) {
                self.send(m);
            }
            if self.state == BotState::InWorld {
                self.world.kpi.player_frame();
                let moving = self.world.moving_npc_count();
                self.world.kpi.moving_npcs(moving);
            }
            // of the sim's events the bot reads one: `LocalAttack`, the next step of a melee combo started at the end of the last
            // one (the auto-attack of [`Bot::attack_until_dead`]); the browser sends it as `MeleeAttackReq` in the same frame
            for (msg, target, flags) in local_attacks(self.world.sim.take_events(), self.me.obj_id)
            {
                self.combo_steps += 1;
                self.send(pb::MeleeAttackReq {
                    atk_msg: msg,
                    target,
                    param2: 0,
                    param3: flags << 16,
                });
            }
            self.publish_step();
        }
        self.maintain_window();
        if let Pace::RealTime = self.cfg.pace
            && self.state != BotState::Closed
            && Instant::now() >= self.next_time_req
        {
            self.send_time_req();
        }
        if let Some((f, bytes)) = self.joined_at {
            let now_bytes = self.link.as_ref().map_or(0, |l| l.stats.received_bytes);
            self.world.kpi.bytes_down = now_bytes.saturating_sub(bytes);
            self.world.kpi.bytes_secs = self.frame().saturating_sub(f) as f64 / FRAMES_PER_SECOND;
        }
    }

    /// The position sink and the trace after a frame.
    fn publish_step(&mut self) {
        let Some(pos) = self.pos() else { return };
        let moving = self
            .world
            .sim
            .mover(flyff_common::ObjId(self.me.obj_id))
            .is_some_and(|m| {
                matches!(m.sim.act.state.bits() & 0xFF, 4 | 5 | 6 | 7 | 9 | 0xA | 0xB)
            });
        let yaw = self
            .world
            .sim
            .mover(flyff_common::ObjId(self.me.obj_id))
            .map_or(0.0, |m| m.sim.angle);
        if let Some(sink) = &self.sink {
            sink.push(PosSample {
                at: Instant::now(),
                tick: self.tick(),
                frame: self.frame(),
                server_frame: self.server_frame_now(),
                yaw,
                pos,
                moving,
            });
        }
        if self.trace.is_some() {
            let point = TracePoint {
                tick: self.tick(),
                frame: self.frame(),
                pos,
            };
            if let Some(t) = self.trace.as_mut() {
                t.push(point);
            }
        }
    }

    /// A lockstep turn (module docs of [`lockstep`]). The echo that proves "everything before it has been handled" is
    /// only used in the world: while a lobby request that needs the game thread is pending (`CreatePlayer`,
    /// `EnterWorld`) the gateway's ordered reader waits for it, so an echo requested behind it would only come back
    /// when the next tick has run; there the turn gives the server a few real milliseconds instead.
    async fn advance_lock(&mut self, m: &LockMember) -> Result<(), BotError> {
        self.check()?;
        if self.lock_started {
            self.lock_settle(false).await?;
            m.group.pass(m.index).await;
        }
        if let Err(e) = m.group.wait_turn(m.index).await {
            return Err(self.error(BotErrorKind::Setup(format!("lockstep: {e}"))));
        }
        self.lock_frame = Some(self.frame() as u32); // BOUNDS: the wire carries the low 32 bits
        self.lock_settle(true).await?;
        self.start_world_load();
        self.step_frames(FRAMES_PER_TICK);
        self.lock_started = true;
        self.check()
    }

    /// In the world: the echo (and the collision chunks the last round asked for); elsewhere: CONDITION waits, never a fixed
    /// pause (drained and checked in the loop). `after_tick` is the settle at the start of a turn, after the tick of the last
    /// round ran; the other one runs before the turn is handed on.
    ///
    /// * `Connecting`: until the lobby has answered the `Hello` (`HelloAck`, then the `CharList`; a re-attach is answered by the
    ///   `HelloAck` alone), deadline 30 s. The lobby answers on the real clock, so a tick that ran before the answer arrived
    ///   would stamp it with the next server frame (found by the M0-M3 regression: the first logged message came 4 frames apart).
    /// * a lobby request that goes through the game thread (`EnterWorld`, `CreatePlayer`), before the turn is handed on: until
    ///   it is in the game inbox, so that the tick that picks it up is the same in every run (the lobby flow before it runs on the
    ///   real clock), deadline 30 s.
    /// * after the tick, in the lobby or while entering: until the answer to the request that tick handled (the `CharList` of a
    ///   `CreatePlayer`, the `SpawnSelf` of a join, a `LobbyError`) has arrived, bounded by [`LOBBY_ANSWER_WAIT`]. The
    ///   answer travels the socket after the tick's flush; a request that needs a further tick (the database ticket of a
    ///   creation) is answered later, and the bound lets that round go on.
    /// * otherwise nothing is pending: whatever has arrived is taken.
    async fn lock_settle(&mut self, after_tick: bool) -> Result<(), BotError> {
        if self.state == BotState::InWorld {
            return self.sync_echo().await;
        }
        if self.state == BotState::Connecting {
            self.settle_wait(Duration::from_secs(30), true, Self::hello_unanswered)
                .await?;
            self.drain_ready();
            return self.check();
        }
        let group = match &self.cfg.pace {
            Pace::Lockstep(m) => Some(Arc::clone(&m.group)),
            Pace::RealTime => None,
        };
        if let (Some(base), Some(group)) = (self.enter_base, group) {
            // The lobby flow of an `EnterWorld` or a `CreatePlayer` (checks, database read) runs on the real clock and ends
            // with the input to the game thread; no tick may run before that input has arrived in the inbox, or the tick that
            // picks it up differs from run to run. The inbox probe has no wake-up: it is polled.
            let deadline = Instant::now() + Duration::from_secs(30);
            while group.inbox_len().unwrap_or(0) <= base && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_micros(500)).await; // a poll of the condition, not a pause
                self.drain_ready();
                self.check()?;
                // the request was refused before the game thread (a `LobbyError`), or the state moved on
                let refused = self.lobby_error.is_some();
                let moved = match self.state {
                    BotState::Entering => false,
                    BotState::Lobby => self.char_list.is_some(),
                    _ => true,
                };
                if refused || moved {
                    break;
                }
            }
            self.enter_base = None;
            return Ok(());
        }
        if after_tick && self.lobby_answer_pending() {
            self.settle_wait(LOBBY_ANSWER_WAIT, false, Self::lobby_answer_pending)
                .await?;
        }
        self.drain_ready();
        self.check()
    }

    /// Takes inbound frames until `pending` is false or `within` has passed (`fail`: a timeout is an error, else the wait ends).
    async fn settle_wait(
        &mut self,
        within: Duration,
        fail: bool,
        pending: fn(&Bot) -> bool,
    ) -> Result<(), BotError> {
        let deadline = Instant::now() + within;
        while pending(self) {
            self.check()?;
            let Some(link) = self.link.as_mut() else {
                return Err(self.error(BotErrorKind::Closed(None)));
            };
            match tokio::time::timeout_at(deadline.into(), link.recv()).await {
                Ok(Some(i)) => self.ingest(i),
                Ok(None) => self.ingest(Inbound::Closed(None)),
                Err(_) if fail => {
                    return Err(self.error(BotErrorKind::Timeout(
                        "the answer of the lobby to the Hello".into(),
                    )));
                }
                Err(_) => break,
            }
        }
        Ok(())
    }

    /// The lobby has not answered the `Hello` yet: no `HelloAck`, or a `HelloAck` that is no re-attach and no `CharList` after it.
    fn hello_unanswered(&self) -> bool {
        match &self.hello_ack {
            None => true,
            Some(a) => !a.reattached && self.char_list.is_none(),
        }
    }

    /// The answer to the last lobby request is outstanding: the join (`SpawnSelf`) of an entering bot, or the `CharList` of a
    /// creation at the character select (`ensure_character` clears the list before it sends `CreatePlayer`).
    fn lobby_answer_pending(&self) -> bool {
        if self.lobby_error.is_some() {
            return false;
        }
        match self.state {
            BotState::Entering => true,
            BotState::Lobby => self.char_list.is_none(),
            _ => false,
        }
    }

    /// `ServerTimeReq` and the wait for its echo: every earlier frame of the ordered socket has been handled.
    async fn sync_echo(&mut self) -> Result<(), BotError> {
        let frame = self.send_time_req();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.check()?;
            if self.time_echoes.contains(&frame) {
                self.time_echoes.retain(|f| *f != frame);
                // the collision window of the previous round has landed completely, in every run: the fetches run on the
                // real clock, and a chunk that was still in flight at the echo would be loaded one round later in a slow run
                while !self.chunks_inflight.is_empty() {
                    match tokio::time::timeout_at(deadline.into(), self.chunk_rx.recv()).await {
                        Ok(Some((lx, lz, r))) => self.on_chunk(lx, lz, r),
                        Ok(None) => break,
                        Err(_) => {
                            return Err(self.error(BotErrorKind::Timeout(
                                "the collision chunks of the last round".into(),
                            )));
                        }
                    }
                }
                while let Ok((lx, lz, r)) = self.chunk_rx.try_recv() {
                    self.on_chunk(lx, lz, r);
                }
                return Ok(());
            }
            let Some(link) = self.link.as_mut() else {
                return Err(self.error(BotErrorKind::Closed(None)));
            };
            match tokio::time::timeout_at(deadline.into(), link.recv()).await {
                Ok(Some(i)) => self.ingest(i),
                Ok(None) => self.ingest(Inbound::Closed(None)),
                Err(_) => {
                    return Err(self.error(BotErrorKind::Timeout("the ServerTime echo".into())));
                }
            }
        }
    }

    /// Real time: runs the frames the bot is behind the wall clock. A bot that was not pumped while the other bot of a two-bot script waited has a lag of
    /// seconds, and a wait that counts frames from there would be used up by the catch-up before the server's answer can arrive (found by the vendor
    /// round of `economy_round`: a close request after a silent 3 s wait of the buyer timed out). The actions of the economy call it before they send.
    /// Lockstep: nothing (a round is a tick).
    pub async fn catch_up(&mut self) -> Result<(), BotError> {
        if let Pace::RealTime = self.cfg.pace {
            loop {
                let target = (self.t0.elapsed().as_secs_f64() * FRAMES_PER_SECOND) as u64;
                if self.frame() + 2 >= target || self.state == BotState::Closed {
                    return Ok(());
                }
                self.advance().await?;
            }
        }
        Ok(())
    }

    /// Parks the bot until `stop` or the end of its connection: the sim stops and the socket is only drained, the frames
    /// dropped undecoded (the server's pings are answered by the socket task). For a bot that only stands where it is and
    /// needs to know nothing (a shop bot behind its stall, `playerbots::stall`): the cost of a socket. Its mirrors go stale:
    /// after a park the bot only leaves.
    pub async fn park(&mut self, stop: &std::sync::atomic::AtomicBool) -> Result<(), BotError> {
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            let Some(link) = self.link.as_mut() else {
                return Err(self.error(BotErrorKind::Closed(None)));
            };
            tokio::select! {
                item = link.recv() => match item {
                    Some(Inbound::Frame { .. }) => {}
                    Some(closed @ Inbound::Closed(_)) => {
                        self.ingest(closed);
                        return self.check();
                    }
                    None => {
                        self.ingest(Inbound::Closed(None));
                        return self.check();
                    }
                },
                () = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
        }
        Ok(())
    }

    /// Runs `n` frames (real time: waits for them).
    pub async fn run_frames(&mut self, n: u64) -> Result<(), BotError> {
        let until = self.frame() + n;
        while self.frame() < until {
            self.advance().await?;
        }
        Ok(())
    }

    /// Runs for `d` of bot time (frames / 60).
    pub async fn run_for(&mut self, d: Duration) -> Result<(), BotError> {
        self.run_frames((d.as_secs_f64() * FRAMES_PER_SECOND).ceil() as u64)
            .await
    }

    // ---- collision chunks ------------------------------------------------------------------------------------------

    fn start_world_load(&mut self) {
        if let Some((world, pos)) = self.pending_world.take() {
            self.chunks_loaded.clear();
            self.chunks_inflight.clear();
            self.window_land = None;
            self.request_window(&world, pos.x, pos.z);
        }
    }

    fn request_window(&mut self, world: &WorldInfo, x: f32, z: f32) {
        self.window_land = Some(world.land_of(x, z));
        let window = world.window(x, z);
        for (lx, lz) in window {
            if self.chunks_loaded.contains(&(lx, lz)) || self.chunks_inflight.contains(&(lx, lz)) {
                continue;
            }
            self.chunks_inflight.insert((lx, lz));
            let shared = Arc::clone(&self.shared);
            let folder = world.folder.clone();
            let tx = self.chunk_tx.clone();
            tokio::spawn(async move {
                let r = shared
                    .chunk(&folder, lx, lz)
                    .await
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send((lx, lz, r));
            });
        }
    }

    fn on_chunk(&mut self, lx: u32, lz: u32, r: Result<Arc<Vec<u8>>, String>) {
        cost::timed(cost::Part::Chunk, || self.on_chunk_inner(lx, lz, r));
    }

    fn on_chunk_inner(&mut self, lx: u32, lz: u32, r: Result<Arc<Vec<u8>>, String>) {
        self.chunks_inflight.remove(&(lx, lz));
        match r {
            Ok(bytes) => {
                if self.world.world.is_none() {
                    return;
                }
                match self.world.sim.load_chunk(lx, lz, &bytes) {
                    Ok(()) => {
                        self.chunks_loaded.insert((lx, lz));
                    }
                    Err(e) => self.chunk_errors.push(format!("chunk {lx}-{lz}: {e}")),
                }
            }
            Err(e) => self.chunk_errors.push(e),
        }
    }

    /// Keeps the `(2r+1)^2` window of lands around the own position loaded (web `assets/land.ts`).
    fn maintain_window(&mut self) {
        let (Some(world), Some(pos)) = (self.world.world.clone(), self.pos()) else {
            return;
        };
        let land = world.land_of(pos.x, pos.z);
        if self.window_land == Some(land) {
            return;
        }
        self.request_window(&world, pos.x, pos.z);
        // forget the lands more than one beyond the window
        let r = world.window_radius() + 1;
        let far: Vec<(u32, u32)> = self
            .chunks_loaded
            .iter()
            .copied()
            .filter(|(lx, lz)| {
                (i64::from(*lx) - land.0).abs() > r || (i64::from(*lz) - land.1).abs() > r
            })
            .collect();
        for (lx, lz) in far {
            self.world.sim.unload_chunk(lx, lz);
            self.chunks_loaded.remove(&(lx, lz));
        }
    }

    // ---- the plan's API ----------------------------------------------------------------------------------------------

    fn frames_of(d: Duration) -> u64 {
        (d.as_secs_f64() * FRAMES_PER_SECOND).ceil() as u64
    }

    /// Waits (at most `within` of bot time) until `pred` holds.
    pub async fn wait_until(
        &mut self,
        within: Duration,
        mut pred: impl FnMut(&Bot) -> bool,
    ) -> Result<(), BotError> {
        let deadline = self.frame() + Self::frames_of(within);
        loop {
            self.check()?;
            if pred(self) {
                return Ok(());
            }
            if self.frame() >= deadline {
                return Err(self.error(BotErrorKind::Timeout("the wait condition".to_owned())));
            }
            self.advance().await?;
        }
    }

    /// Waits for the next message of case `M` accepted by `pred`; earlier messages are skipped.
    pub async fn expect_msg<M: ServerMsgCase>(
        &mut self,
        within: Duration,
        pred: impl Fn(&M) -> bool,
    ) -> Result<Got<M>, BotError> {
        let deadline = self.frame() + Self::frames_of(within);
        loop {
            self.check()?;
            let found = self
                .inbox
                .iter()
                .position(|(_, m)| M::pick(m).is_some_and(&pred));
            if let Some(i) = found {
                self.inbox.drain(..i);
                let Some((obj_id, m)) = self.inbox.pop_front() else {
                    return Err(self.error(BotErrorKind::Protocol(
                        "expect_msg: the inbox changed".into(),
                    )));
                };
                let msg = M::pick(&m).cloned().ok_or_else(|| {
                    self.error(BotErrorKind::Protocol("expect_msg: case vanished".into()))
                })?;
                return Ok(Got { obj_id, msg });
            }
            if self.frame() >= deadline {
                return Err(self.error(BotErrorKind::Timeout(format!(
                    "a {} message",
                    std::any::type_name::<M>()
                        .rsplit("::")
                        .next()
                        .unwrap_or("?")
                ))));
            }
            self.advance().await?;
        }
    }

    /// Forgets the messages received so far (`expect_msg` then only sees later ones).
    pub fn clear_inbox(&mut self) {
        self.inbox.clear();
    }

    /// Takes every message received since the last call (`(obj_id, message)` in wire order). The inbox is bounded
    /// (4096), so a long-running script drains it often.
    pub fn drain_inbox(&mut self) -> Vec<(u32, pb::server_msg::Msg)> {
        self.inbox.drain(..).collect()
    }

    /// Asks the server to walk the own mover to object `target` (a ground item, a monster) and stop at `range`:
    /// `SetDestObjReq` stamped with the local state. For a ground item the arrival is the pick-up (19 §6.7). Objects
    /// that are not movers have no sim body in the bot, so the local sim does not walk; the caller stands next to the
    /// object first.
    pub fn request_dest_obj(&mut self, target: u32, range: f32) {
        let pos = self.pos().unwrap_or(Vec3::ZERO);
        let angle = self
            .world
            .sim
            .mover(flyff_common::ObjId(self.me.obj_id))
            .map_or(0.0, |m| m.sim.angle);
        let msg = pb::SetDestObjReq {
            target_obj_id: target,
            range,
            start: Some(pb::ClientStamp {
                client_frame: self.frame() as u32, // BOUNDS: the wire carries the low 32 bits
                pos: Some(pb::Vec3 {
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                }),
                angle,
                state: 0,
                state_flags: 0,
            }),
        };
        self.send(msg);
    }

    /// Back to the character list, then into the world as the account's character in `slot` (created when the slot is empty).
    pub async fn switch_character(&mut self, slot: u32, name: &str) -> Result<(), BotError> {
        self.leave(LeaveMode::CharSelect).await?;
        self.cfg.character.slot = slot;
        self.cfg.character.name = name.to_owned();
        self.ensure_character().await?;
        self.enter_world().await
    }

    /// Creates the character in `character.slot` when that slot is empty; returns the slot used.
    pub async fn ensure_character(&mut self) -> Result<CharSlotInfo, BotError> {
        self.step("ensure_character");
        self.check()?;
        let mine = self.cfg.character.slot;
        let have = self
            .char_list
            .as_ref()
            .is_some_and(|l| l.slots.iter().any(|s| s.slot == mine));
        if !have {
            // Player ids are handed out in the order the characters are created. In a lockstep group the members
            // would race for it, and a replay needs the same ids: member `i` waits `4 i` rounds, so the creations
            // are far enough apart for each to be answered before the next arrives.
            if let Pace::Lockstep(m) = &self.cfg.pace {
                let rounds = 4 * m.index as u64;
                self.run_frames(rounds * FRAMES_PER_TICK).await?;
            }
            let spec = self.cfg.character.clone();
            self.lobby_error = None;
            self.char_list = None;
            // lockstep: the settle of the turn waits until the request has reached the game inbox (see `lock_settle`)
            self.enter_base = match &self.cfg.pace {
                Pace::Lockstep(m) => m.group.inbox_len(),
                Pace::RealTime => None,
            };
            self.send(pb::CreatePlayer {
                slot: spec.slot,
                name: spec.name.clone(),
                skin_set: 0,
                hair_mesh: 0,
                sex: spec.sex,
                head_mesh: 0,
                bank_pin: spec.bank_pin.clone(),
            });
            self.wait_until(Duration::from_secs(20), |b| {
                b.char_list.is_some() || b.lobby_error.is_some()
            })
            .await?;
            if let Some(e) = self.lobby_error.take() {
                return Err(self.error(BotErrorKind::Lobby {
                    code: e.code,
                    tid: e.tid,
                }));
            }
        }
        self.first_slot()
    }

    fn first_slot(&self) -> Result<CharSlotInfo, BotError> {
        let list = self
            .char_list
            .as_ref()
            .ok_or_else(|| self.error(BotErrorKind::Protocol("no CharList".into())))?;
        let s = list
            .slots
            .iter()
            .find(|s| s.slot == self.cfg.character.slot)
            .or_else(|| list.slots.first())
            .ok_or_else(|| {
                self.error(BotErrorKind::Protocol(
                    "the account has no character".into(),
                ))
            })?;
        Ok(CharSlotInfo {
            slot: s.slot,
            id_player: s.id_player,
            name: s.name.clone(),
            world_id: s.world_id,
            pos: s.pos.map(|p| Vec3::new(p.x, p.y, p.z)),
        })
    }

    /// `EnterWorld`; returns when `SpawnSelf` and the join batch are in and the collision window is loaded.
    pub async fn enter_world(&mut self) -> Result<(), BotError> {
        self.step("enter_world");
        self.check()?;
        let slot = self.first_slot()?;
        self.lobby_error = None;
        self.state = BotState::Entering;
        self.enter_base = match &self.cfg.pace {
            Pace::Lockstep(m) => m.group.inbox_len(),
            Pace::RealTime => None,
        };
        self.send(pb::EnterWorld {
            slot: slot.slot,
            id_player: slot.id_player,
        });
        let within = Duration::from_secs(60);
        let deadline = self.frame() + Self::frames_of(within);
        loop {
            self.check()?;
            if let Some(e) = self.lobby_error.take() {
                return Err(self.error(BotErrorKind::Lobby {
                    code: e.code,
                    tid: e.tid,
                }));
            }
            if self.state == BotState::InWorld && self.world_ready() {
                return Ok(());
            }
            if self.frame() >= deadline {
                return Err(self.error(BotErrorKind::Timeout(
                    "SpawnSelf and the collision window".to_owned(),
                )));
            }
            self.advance().await?;
        }
    }

    /// Whispers put in from outside the connection are heard with the inbound messages (the playerbot host's `/bot`).
    /// `poke`, set from outside, ends a walk or a fight as a command does ([`Bot::talk_waiting`]); the brain clears it.
    pub fn set_inbox(&mut self, inbox: chat::Inbox, poke: Arc<std::sync::atomic::AtomicBool>) {
        self.told = Some(inbox);
        self.poke = Some(poke);
    }

    /// Walks to `p`; `tol_m` is the arrival tolerance.
    /// Walks and fights end early when an invitation arrives while the bot is in no party (the playerbots: a player stops to
    /// accept; session 46, a bot on its way to its ground answered only when the walk or the fight on the way was over: the user
    /// waited minutes). Off by default: the scripted tests walk to the end.
    pub fn set_break_on_invite(&mut self, on: bool) {
        self.break_on_invite = on;
    }

    /// The owner has answered every invitation received so far (the brain, at the top of its round): a walk or a fight breaks
    /// off for newer ones only.
    pub fn note_invites_answered(&mut self) {
        self.invites_answered = self.party.invites.len();
    }

    /// The owner has read everything said to the bot and every trade and duel request so far ([`Bot::talk_waiting`]).
    pub fn note_talk_seen(&mut self) {
        self.talk_seen = self.fight.seq();
    }

    /// The point up to which the owner has read ([`Bot::note_talk_seen`]).
    pub fn talk_seen(&self) -> u64 {
        self.talk_seen
    }

    /// A command was said to the bot (party chat, a whisper or `/say`; [`crate::playerbots::talk::parse`]), or a trade or duel
    /// request came, since [`Bot::note_talk_seen`], and the bot breaks for it ([`Bot::set_break_on_invite`]): its walk or fight
    /// ends so the brain answers at once (session 47: "stop" has to stop a fight, a trade window must not wait for a walk).
    pub fn talk_waiting(&self) -> bool {
        if !self.break_on_invite {
            return false;
        }
        let after = self.talk_seen;
        if self
            .poke
            .as_ref()
            .is_some_and(|p| p.load(std::sync::atomic::Ordering::Relaxed))
        {
            return true;
        }
        if self.trade.requests.last().is_some_and(|r| r.seq > after)
            || self.duel.requests.last().is_some_and(|r| r.0 > after)
        {
            return true;
        }
        let me = self.me.name.as_str();
        self.chat
            .lines
            .iter()
            .rev()
            .take_while(|l| l.seq > after)
            .any(|l| crate::playerbots::talk::to_me(l, me).is_some())
    }

    /// Another player's maximum HP before its gear and buffs, as the client's party window computes it from the spawn
    /// (`GetMaxOriginHitPoint`, `flyff_rules::stats::max_hp_origin`: `a = factor * L / 2`, `a * (L + 1) / 4 * (1 + sta / 50) +
    /// sta * 10 + 80`, single precision); `None` for a mover that is no player or a job the data lacks.
    pub fn max_hp_of(&self, obj: u32) -> Option<i32> {
        let e = self.world.players().find(|e| e.id == obj && e.level > 0)?;
        let factor = self.shared.job_hp_factor(e.job)?;
        let (level, sta) = (e.level as f32, e.sta as f32);
        let a = factor * level / 2.0;
        let b = a * ((level + 1.0) / 4.0) * (1.0 + sta / 50.0) + sta * 10.0;
        Some((b + 80.0) as i32)
    }

    /// The HP share of mover `obj` (its own from the vitals, another's from the last `Damage` or `SetPointParam` seen, of its
    /// maximum: the higher of [`Bot::max_hp_of`] and the most HP seen of it), when known lately ([`OTHERS_HP_FRESH_FRAMES`]);
    /// `Some(0.0)` for a dead one. The most seen alone made a member first seen hurt (a healer joining mid-fight) count as full
    /// (session 46: Ringmasters that "attack and dont heal").
    pub fn hp_share_of(&self, obj: u32) -> Option<f32> {
        let (hp, max) = self.hp_of(obj)?;
        Some(hp as f32 / max.max(1) as f32)
    }

    /// `(HP, maximum)` of mover `obj`, as [`Bot::hp_share_of`] reads them (a dead one: HP 0).
    pub fn hp_of(&self, obj: u32) -> Option<(i32, i32)> {
        if obj == self.obj_id() {
            let v = &self.fight.vitals;
            let max = v.hp_max_seen.max(1);
            return Some(if v.dead { (0, max) } else { (v.hp?, max) });
        }
        let (hp, most, at) = *self.fight.others_hp.get(&obj)?;
        let most = most.max(self.max_hp_of(obj).unwrap_or(0)).max(1);
        (at + OTHERS_HP_FRESH_FRAMES > self.frame() || hp == 0).then_some((hp, most))
    }

    /// The HP one cast of its own skill `skill` restores at the level it has, from its base intelligence
    /// ([`BotShared::heal_size`]); `None` when it lacks the skill or the skill heals nothing.
    pub fn heal_size(&self, skill: u32) -> Option<u32> {
        self.skills.slot_of(skill)?;
        let level = self.skills.level_of(skill).max(1);
        self.shared.heal_size(skill, level, self.fight.vitals.int)
    }

    /// An invitation is waiting for an answer, the bot is in no party and breaks for it ([`Bot::set_break_on_invite`]): every walk
    /// and fight ends at once until it is answered (a retry or the next leg of a path would otherwise walk on).
    pub fn invite_waiting(&self) -> bool {
        (self.break_on_invite
            && self.party.invites.len() > self.invites_answered
            && !self
                .party
                .party
                .as_ref()
                .is_some_and(|p| p.members.len() > 1))
            || self.talk_waiting()
    }

    pub async fn walk_to(
        &mut self,
        p: Vec3,
        mode: WalkMode,
        tol_m: f32,
    ) -> Result<Arrival, BotError> {
        self.walk(p, mode, tol_m, true).await
    }

    /// Walks to `p` as a waypoint of a longer way: as [`Bot::walk_to`], without waiting for the stop to settle, so the next walk
    /// starts at once (a player clicking the next spot).
    pub async fn walk_via(
        &mut self,
        p: Vec3,
        mode: WalkMode,
        tol_m: f32,
    ) -> Result<Arrival, BotError> {
        self.walk(p, mode, tol_m, false).await
    }

    async fn walk(
        &mut self,
        p: Vec3,
        mode: WalkMode,
        tol_m: f32,
        settle: bool,
    ) -> Result<Arrival, BotError> {
        self.step("walk_to");
        self.check()?;
        let start = self
            .pos()
            .ok_or_else(|| self.error(BotErrorKind::Protocol("not in the world".into())))?;
        let dist = ((p.x - start.x).powi(2) + (p.z - start.z).powi(2)).sqrt();
        // run speed is well above 4 m/s; allow generous time
        let budget = Duration::from_secs_f64(20.0 + f64::from(dist) / 3.0);
        let deadline = self.frame() + Self::frames_of(budget);
        self.me.start_walk(mode, p, tol_m.max(0.05), self.frame());
        self.last_job = JobStatus::Walking;
        let mut best = dist;
        let mut best_at = self.frame();
        loop {
            self.advance().await?;
            let Some(pos) = self.pos() else {
                return Err(self.error(BotErrorKind::Protocol(
                    "the avatar vanished during a walk".into(),
                )));
            };
            if self.last_job == JobStatus::Arrived {
                break;
            }
            if self.invite_waiting() {
                self.me.stop(&mut self.world.sim);
                return Err(self.error(BotErrorKind::Timeout(
                    "the walk broke off for an invitation".into(),
                )));
            }
            let d = ((p.x - pos.x).powi(2) + (p.z - pos.z).powi(2)).sqrt();
            if d < best - 0.25 {
                best = d;
                best_at = self.frame();
            }
            if self.frame() >= deadline || self.frame() > best_at + 6 * FRAMES_PER_SECOND as u64 {
                self.me.stop(&mut self.world.sim);
                return Err(self.error(BotErrorKind::Timeout(format!(
                    "the walk to ({:.1}, {:.1}): stopped at ({:.1}, {:.1}), {d:.2} m away",
                    p.x, p.z, pos.x, pos.z
                ))));
            }
        }
        // let the stop settle and the final state go out
        if settle {
            self.run_frames(8).await?;
        }
        Ok(self.me.finish(&self.world.sim, p, self.frame()))
    }

    /// Walks through `pts` in order.
    pub async fn walk_route(
        &mut self,
        pts: &[Vec3],
        mode: WalkMode,
    ) -> Result<RouteReport, BotError> {
        let start = self.frame();
        let mut arrivals = Vec::new();
        for p in pts {
            arrivals.push(self.walk_to(*p, mode, 1.0).await?);
        }
        Ok(RouteReport {
            arrivals,
            frames: self.frame() - start,
        })
    }

    /// Follows object `target` at `dist_m` for `for_` (`SetDestObjReq`).
    pub async fn follow(
        &mut self,
        target: u32,
        dist_m: f32,
        for_: Duration,
    ) -> Result<(), BotError> {
        self.step("follow");
        self.me.start_follow(target, dist_m, self.frame());
        self.run_for(for_).await?;
        self.me.stop(&mut self.world.sim);
        self.run_frames(4).await
    }

    /// Fast-forwards the server by `n` ticks (lockstep only; [`lockstep::LockstepGroup::skip_ticks`]): for waits of game time too
    /// long for the rounds (an hour of buff). The bot is still afterwards; its next rounds catch up with what was sent meanwhile.
    pub fn skip_ticks(&mut self, n: u32) -> Result<(), BotError> {
        let Pace::Lockstep(m) = self.cfg.pace.clone() else {
            return Err(self.error(BotErrorKind::Setup(
                "skip_ticks needs a lockstep run (a manually ticked server)".to_owned(),
            )));
        };
        m.group
            .skip_ticks(n)
            .map_err(|e| self.error(BotErrorKind::Setup(format!("skip_ticks: {e:#}"))))
    }

    /// The script is about to ask for a teleport of the own mover (a GM command): the `SetPos` that answers it is not
    /// counted as a self correction (K4); [`Bot::teleports`] counts the answers.
    pub fn expect_teleport(&mut self) {
        self.world.requested_teleports += 1;
    }

    /// Teleports of the own mover that arrived (`SetPos` after [`Bot::expect_teleport`]).
    pub fn teleports(&self) -> u32 {
        self.world.teleports
    }

    /// Stands still: ends a walk or a follow.
    pub fn stop(&mut self) {
        self.me.stop(&mut self.world.sim);
    }

    /// Sends a chat line.
    pub async fn chat(&mut self, kind: ChatKind, text: &str) -> Result<(), BotError> {
        self.step("chat");
        let line = match kind {
            ChatKind::Say => text.to_owned(),
            ChatKind::Shout => format!("/shout {text}"),
            ChatKind::Whisper(name) => format!("/whisper {name} {text}"),
        };
        self.send(pb::ChatReq {
            text: line,
            shortcut: false,
        });
        self.advance().await
    }

    /// Leaves the world (Plan/60 §11.4).
    pub async fn leave(&mut self, mode: LeaveMode) -> Result<(), BotError> {
        self.step("leave");
        match mode {
            LeaveMode::DropSocket => {
                self.link = None;
                self.state = BotState::Closed;
                Ok(())
            }
            LeaveMode::Quit => {
                self.send(pb::ReqLeave::default());
                self.run_frames(2).await?;
                self.link = None;
                self.state = BotState::Closed;
                Ok(())
            }
            LeaveMode::CharSelect => {
                self.char_list = None;
                self.send(pb::ReturnToCharSelect::default());
                self.wait_until(Duration::from_secs(40), |b| b.char_list.is_some())
                    .await?;
                self.state = BotState::Lobby; // else `lock_settle` waits for a time echo, which the lobby does not send
                Ok(())
            }
        }
    }

    /// Starts following object `target` at `dist_m` without waiting (the caller pumps the bot; [`Bot::stop`] ends it).
    pub fn start_follow(&mut self, target: u32, dist_m: f32) {
        self.me.start_follow(target, dist_m, self.frame());
    }

    /// Stops taking part in the lockstep group (a bot whose script ended must call it, or the others wait).
    pub fn retire(&mut self) {
        if let Pace::Lockstep(m) = &self.cfg.pace {
            m.group.retire(m.index);
        }
    }

    /// `anyhow` context helper for scenario code.
    pub fn context_err<T>(r: Result<T, BotError>, what: &str) -> anyhow::Result<T> {
        r.map_err(anyhow::Error::from).context(what.to_owned())
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.retire();
    }
}

impl std::fmt::Debug for Bot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bot")
            .field("label", &self.cfg.label)
            .field("state", &self.state)
            .field("frame", &self.frame())
            .finish()
    }
}

/// The `LocalAttack` records of a sim event buffer (`[count, dropped, (kind, obj, frame, a..e)...]`) raised by the mover `me`:
/// `(msg, target, flags)`.
fn local_attacks(words: &[u32], me: u32) -> Vec<(u32, u32, i32)> {
    use flyff_sim::wire::{EVENT_HEADER_WORDS, EVENT_WORDS, event_kind};
    let Some(kind) = event_kind("LocalAttack") else {
        return Vec::new();
    };
    words
        .get(EVENT_HEADER_WORDS..)
        .unwrap_or_default()
        .chunks_exact(EVENT_WORDS)
        .filter(|r| r.first() == Some(&kind) && r.get(1) == Some(&me))
        .filter_map(|r| Some((*r.get(3)?, *r.get(4)?, *r.get(5)? as i32))) // BOUNDS: bit pattern
        .collect()
}
