//! `ours-testbot`: a headless client for the tests of our additions (Phase 3,
//! `Documents\Flyff\notes\phase3-tests.md`).
//!
//! Ours, not upstream's. It talks to the server exactly like the web client: `POST /api/register`,
//! `POST /api/login` (the password as `md5(salt + password)`), then the WebSocket `/ws` with upstream's protobuf
//! envelopes (`Hello`, `CharList`, `CreatePlayer`, `EnterWorld`, ...). It is blocking and owns no clock: the test
//! advances the server with [`ours_testkit::TestServer::step`], and [`Bot::wait_until`] steps one tick at a time
//! until a condition holds, failing with the bot's last state after `max_ticks` instead of hanging.
//!
//! The operations grow only as our additions need them.

use flyff_proto::pb;
use md5::{Digest, Md5};
use ours_testkit::TestServer;
use prost::Message as _;
use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// `auth.legacy_md5_salt`, upstream's default.
pub const DEFAULT_MD5_SALT: &str = "kikugalanet";

/// The password every test account gets unless the test chooses one (test value only).
pub const TEST_PASSWORD: &str = "ourstest1";

/// Why a bot operation failed.
#[derive(Debug)]
pub enum BotError {
    /// The HTTP side (`/api/*`): status and body, or the I/O error.
    Http(String),
    /// The WebSocket.
    Ws(tungstenite::Error),
    /// A frame that is not a `ServerBatch`.
    Decode(prost::DecodeError),
    /// The server ticks could not be stepped.
    Step(String),
    /// The lobby refused (code, tid).
    Lobby(pb::LobbyError),
    /// The server closed or kicked the session.
    Closed(String),
    /// `wait_until` ran out of ticks.
    Timeout {
        /// What was awaited.
        what: String,
        /// Ticks stepped.
        ticks: u32,
        /// The last messages received (names), newest last.
        last: Vec<String>,
    },
}

impl fmt::Display for BotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BotError::Http(s) => write!(f, "http: {s}"),
            BotError::Ws(e) => write!(f, "websocket: {e}"),
            BotError::Decode(e) => write!(f, "decode: {e}"),
            BotError::Step(s) => write!(f, "step: {s}"),
            BotError::Lobby(e) => write!(f, "lobby error code {} tid {}", e.code, e.tid),
            BotError::Closed(s) => write!(f, "closed: {s}"),
            BotError::Timeout { what, ticks, last } => {
                write!(
                    f,
                    "waited {ticks} ticks for {what}; last messages: {last:?}"
                )
            }
        }
    }
}

impl std::error::Error for BotError {}

impl From<tungstenite::Error> for BotError {
    fn from(e: tungstenite::Error) -> Self {
        BotError::Ws(e)
    }
}

/// `md5_hex_lower(salt + password)`: the `pwhash` the web client sends.
pub fn legacy_pw_hash(salt: &str, password: &str) -> String {
    let digest = Md5::digest(format!("{salt}{password}").as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// `POST <path>` with a JSON body over plain HTTP/1.1; returns the status and the parsed body (`Null` when empty
/// or not JSON).
pub fn post_json(
    addr: SocketAddr,
    path: &str,
    body: &serde_json::Value,
) -> Result<(u16, serde_json::Value), BotError> {
    http_json(addr, "POST", path, Some(body))
}

/// `PUT <path>` with a JSON body; returns the status and the parsed body.
pub fn put_json(
    addr: SocketAddr,
    path: &str,
    body: &serde_json::Value,
) -> Result<(u16, serde_json::Value), BotError> {
    http_json(addr, "PUT", path, Some(body))
}

/// `GET <path>`; returns the status and the parsed body.
pub fn get_json(addr: SocketAddr, path: &str) -> Result<(u16, serde_json::Value), BotError> {
    http_json(addr, "GET", path, None)
}

/// `GET <path>`; returns the status and the body as text (e.g. `/metrics`).
pub fn get_text(addr: SocketAddr, path: &str) -> Result<(u16, String), BotError> {
    http_raw(addr, "GET", path, None)
}

/// `POST <path>` with a JSON body and an `Idempotency-Key` header (the admin routes marked `.idem()`).
pub fn post_json_idem(
    addr: SocketAddr,
    path: &str,
    body: &serde_json::Value,
    key: &str,
) -> Result<(u16, serde_json::Value), BotError> {
    let header = format!("Idempotency-Key: {key}\r\n");
    let (status, text) = http_raw_with(addr, "POST", path, Some(body), &header)?;
    Ok((
        status,
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
    ))
}

fn http_json(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
) -> Result<(u16, serde_json::Value), BotError> {
    let (status, text) = http_raw(addr, method, path, body)?;
    let json = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    Ok((status, json))
}

fn http_raw(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
) -> Result<(u16, String), BotError> {
    http_raw_with(addr, method, path, body, "")
}

/// `http_raw` with extra header lines (each ending in CRLF).
fn http_raw_with(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
    extra: &str,
) -> Result<(u16, String), BotError> {
    let payload = body.map(ToString::to_string).unwrap_or_default();
    let mut s = TcpStream::connect(addr).map_err(|e| BotError::Http(format!("connect: {e}")))?;
    s.set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| BotError::Http(e.to_string()))?;
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nAccept: application/json\r\n\
         {extra}Content-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    s.write_all(req.as_bytes())
        .map_err(|e| BotError::Http(format!("write: {e}")))?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw)
        .map_err(|e| BotError::Http(format!("read: {e}")))?;
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| BotError::Http(format!("no header end in {text:?}")))?;
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| BotError::Http(format!("bad status line in {head:?}")))?;
    let chunked = head.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    let body = if chunked {
        dechunk(body)
    } else {
        body.to_owned()
    };
    Ok((status, body))
}

/// Joins an HTTP/1.1 chunked body.
fn dechunk(mut rest: &str) -> String {
    let mut out = String::new();
    while let Some((size, after)) = rest.split_once("\r\n") {
        let Ok(n) = usize::from_str_radix(size.trim(), 16) else {
            break;
        };
        if n == 0 || after.len() < n {
            break;
        }
        let (chunk, tail) = after.split_at(n);
        out.push_str(chunk);
        rest = tail.strip_prefix("\r\n").unwrap_or(tail);
    }
    out
}

/// `POST /api/register`. Fails unless the server answers 201.
pub fn register(addr: SocketAddr, account: &str, password: &str) -> Result<(), BotError> {
    let body = serde_json::json!({
        "account": account,
        "pwhash": legacy_pw_hash(DEFAULT_MD5_SALT, password),
    });
    match post_json(addr, "/api/register", &body)? {
        (201, _) => Ok(()),
        (status, json) => Err(BotError::Http(format!(
            "/api/register {account}: {status} {json}"
        ))),
    }
}

/// `GET /api/bootstrap`: the embedded web build id, which `Hello.client_build` must equal (the lobby answers
/// `RELOAD_REQUIRED`, close 4012, otherwise).
pub fn web_build_id(addr: SocketAddr) -> Result<String, BotError> {
    match get_json(addr, "/api/bootstrap")? {
        (200, json) => json
            .get("build_id")
            .and_then(|t| t.as_str())
            .map(str::to_owned)
            .ok_or_else(|| BotError::Http(format!("/api/bootstrap: no build_id in {json}"))),
        (status, json) => Err(BotError::Http(format!("/api/bootstrap: {status} {json}"))),
    }
}

/// `POST /api/login`: the session token.
pub fn login(addr: SocketAddr, account: &str, password: &str) -> Result<String, BotError> {
    let body = serde_json::json!({
        "account": account,
        "pwhash": legacy_pw_hash(DEFAULT_MD5_SALT, password),
        "force": false,
    });
    match post_json(addr, "/api/login", &body)? {
        (200, json) => json
            .get("token")
            .and_then(|t| t.as_str())
            .map(str::to_owned)
            .ok_or_else(|| BotError::Http(format!("/api/login: no token in {json}"))),
        (status, json) => Err(BotError::Http(format!(
            "/api/login {account}: {status} {json}"
        ))),
    }
}

/// The name of a server message case, for error reports.
fn msg_name(m: &pb::ServerMsg) -> String {
    match &m.msg {
        None => "<unknown>".to_owned(),
        Some(msg) => {
            let dbg = format!("{msg:?}");
            dbg.split(['(', ' ', '{']).next().unwrap_or("?").to_owned()
        }
    }
}

/// A headless client.
pub struct Bot {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    /// The account name.
    pub account: String,
    /// Every server message received, in order.
    pub received: Vec<pb::ServerMsg>,
    /// `server_frame` of the last batch.
    pub server_frame: u64,
    /// The last `CharList`.
    pub char_list: Option<pb::CharList>,
    /// `SpawnSelf` and the object id it came with, once in the world.
    pub spawn_self: Option<(u32, pb::SpawnSelf)>,
    /// The `HelloAck`.
    pub hello_ack: Option<pb::HelloAck>,
    closed: Option<String>,
}

impl Bot {
    /// Registers `account` (password [`TEST_PASSWORD`]), logs in, opens the WebSocket and says `Hello`; returns once
    /// the `HelloAck` is OK and the `CharList` arrived.
    pub fn connect(server: &TestServer, account: &str) -> Result<Bot, BotError> {
        let addr = server.addr();
        register(addr, account, TEST_PASSWORD)?;
        let token = login(addr, account, TEST_PASSWORD)?;
        let client_build = web_build_id(addr)?;
        let (ws, _resp) = tungstenite::connect(format!("ws://{addr}/ws"))?;
        if let MaybeTlsStream::Plain(s) = ws.get_ref() {
            s.set_nonblocking(true)
                .map_err(|e| BotError::Closed(e.to_string()))?;
            s.set_nodelay(true)
                .map_err(|e| BotError::Closed(e.to_string()))?;
        }
        let mut bot = Bot {
            ws,
            account: account.to_owned(),
            received: Vec::new(),
            server_frame: 0,
            char_list: None,
            spawn_self: None,
            hello_ack: None,
            closed: None,
        };
        bot.send(pb::client_envelope::Msg::Hello(pb::Hello {
            token,
            proto_hash: flyff_proto::PROTO_HASH.to_owned(),
            client_build,
            client_frame: 0,
            reattach: false,
        }))?;
        bot.wait_until(server, 150, "HelloAck and CharList", |b| {
            b.hello_ack.is_some() && b.char_list.is_some()
        })?;
        let result = bot.hello_ack.as_ref().map(|a| a.result).unwrap_or(0);
        if result != pb::hello_ack::Result::Ok as i32 {
            return Err(BotError::Closed(format!("HelloAck result {result}")));
        }
        Ok(bot)
    }

    /// Sends one client message.
    pub fn send(&mut self, msg: pb::client_envelope::Msg) -> Result<(), BotError> {
        let env = pb::ClientEnvelope { msg: Some(msg) };
        let bytes = env.encode_to_vec();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut pending = Some(Message::Binary(bytes.into()));
        loop {
            let res = match pending.take() {
                Some(m) => self.ws.send(m),
                None => self.ws.flush(),
            };
            match res {
                Ok(()) => return Ok(()),
                Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                    if Instant::now() > deadline {
                        return Err(BotError::Closed("send blocked for 10 s".to_owned()));
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Reads every frame that is waiting (never blocks); returns how many messages arrived.
    pub fn poll(&mut self) -> Result<usize, BotError> {
        let mut n = 0;
        loop {
            match self.ws.read() {
                Ok(Message::Binary(bytes)) => {
                    let batch =
                        pb::ServerBatch::decode(bytes.as_ref()).map_err(BotError::Decode)?;
                    self.server_frame = batch.server_frame;
                    for m in batch.msgs {
                        self.observe(&m)?;
                        self.received.push(m);
                        n += 1;
                    }
                }
                Ok(Message::Close(frame)) => {
                    let why = frame.map_or_else(
                        || "no close frame".to_owned(),
                        |f| format!("{} {}", f.code, f.reason),
                    );
                    self.closed = Some(why.clone());
                    return Err(BotError::Closed(why));
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                    // Answers to pings are queued by `read`; push them out.
                    let _ = self.ws.flush();
                    return Ok(n);
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Keeps the state the operations wait for.
    fn observe(&mut self, m: &pb::ServerMsg) -> Result<(), BotError> {
        match &m.msg {
            Some(pb::server_msg::Msg::HelloAck(a)) => self.hello_ack = Some(a.clone()),
            Some(pb::server_msg::Msg::CharList(c)) => self.char_list = Some(c.clone()),
            Some(pb::server_msg::Msg::SpawnSelf(s)) => {
                self.spawn_self = Some((m.obj_id, (**s).clone()));
            }
            Some(pb::server_msg::Msg::LobbyError(e)) => return Err(BotError::Lobby(*e)),
            Some(pb::server_msg::Msg::Kick(k)) => {
                return Err(BotError::Closed(format!("kicked: {k:?}")));
            }
            _ => {}
        }
        Ok(())
    }

    /// Polls; while `pred` is false, steps the server one tick and polls again, at most `max_ticks` ticks.
    /// The server sends from its own threads after a tick, so each poll waits up to 3 ms for frames.
    pub fn wait_until(
        &mut self,
        server: &TestServer,
        max_ticks: u32,
        what: &str,
        mut pred: impl FnMut(&Bot) -> bool,
    ) -> Result<(), BotError> {
        let mut ticks = 0;
        loop {
            let settle = Instant::now() + Duration::from_millis(3);
            loop {
                self.poll()?;
                if pred(self) {
                    return Ok(());
                }
                if Instant::now() >= settle {
                    break;
                }
                std::thread::sleep(Duration::from_micros(200));
            }
            if ticks >= max_ticks {
                return Err(BotError::Timeout {
                    what: what.to_owned(),
                    ticks,
                    last: self
                        .received
                        .iter()
                        .rev()
                        .take(12)
                        .rev()
                        .map(msg_name)
                        .collect(),
                });
            }
            server.step(1).map_err(|e| BotError::Step(e.to_string()))?;
            ticks += 1;
        }
    }

    /// Creates a vagrant in `slot` (bank PIN "1234", a test value); returns its slot entry.
    pub fn create_character(
        &mut self,
        server: &TestServer,
        slot: u32,
        name: &str,
    ) -> Result<pb::CharSlot, BotError> {
        self.char_list = None;
        self.send(pb::client_envelope::Msg::CreatePlayer(pb::CreatePlayer {
            slot,
            name: name.to_owned(),
            skin_set: 0,
            hair_mesh: 0,
            sex: 0,
            head_mesh: 0,
            bank_pin: "1234".to_owned(),
        }))?;
        let want = name.to_owned();
        self.wait_until(server, 150, &format!("CharList with {name}"), |b| {
            b.char_list
                .as_ref()
                .is_some_and(|c| c.slots.iter().any(|s| s.name == want))
        })?;
        self.char_list
            .as_ref()
            .and_then(|c| c.slots.iter().find(|s| s.name == name).cloned())
            .ok_or_else(|| BotError::Closed("character vanished".to_owned()))
    }

    /// Enters the world with the character in `slot`; returns once `SpawnSelf` arrived.
    pub fn enter_world(
        &mut self,
        server: &TestServer,
        slot: &pb::CharSlot,
    ) -> Result<(), BotError> {
        self.send(pb::client_envelope::Msg::EnterWorld(pb::EnterWorld {
            slot: slot.slot,
            id_player: slot.id_player,
        }))?;
        self.wait_until(server, 300, "SpawnSelf", |b| b.spawn_self.is_some())
    }

    /// Why the server closed the socket, if it did.
    pub fn closed(&self) -> Option<&str> {
        self.closed.as_deref()
    }

    /// The names of the messages received so far (for reports).
    pub fn received_names(&self) -> Vec<String> {
        self.received.iter().map(msg_name).collect()
    }
}
