//! MCP over streamable HTTP, the small subset a tool server needs: `POST /mcp` with a JSON-RPC request (or a batch)
//! answered as `application/json`; notifications get `202 Accepted`; `GET` (a server-sent stream) and `DELETE` (a
//! session end) are `405`: the server is stateless (no `Mcp-Session-Id`, every call names its actor), as the
//! transport allows.
//!
//! Plain `std::net`: one accept thread, one thread per connection (keep-alive), bodies up to 1 MB. Bound to
//! 127.0.0.1 only, and every request's `Host` must be `127.0.0.1:<port>` or `localhost:<port>` and its `Origin`, when
//! present, a loopback origin: a web page in the user's browser cannot reach it through DNS rebinding.

use crate::agent::Agent;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// The MCP protocol versions this server speaks (newest first); a client asking for another gets the newest.
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// The largest request body.
const MAX_BODY: usize = 1 << 20;
/// A connection idle this long is closed.
const IDLE: Duration = Duration::from_secs(300);

/// What the server says it is (`initialize`).
const INSTRUCTIONS: &str = "Flyff live harness: actors are real players with no client inside the running game \
server. Start with actor_spawn {name, preset?, near?}; then call verbs with {actor, ...}. Every verb answers how it \
settled (result, ticks; 15 ticks = 1 s) and the diff of the server's own state (values, items, quests, messages, \
texts), or an error with the last messages. observe {actor} reads an actor now. Objects and players can be named \
(nearest first).";

/// The running MCP server. Dropping it stops accepting and takes every actor out of the world.
pub struct AgentServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    agent: Arc<Agent>,
    accept: Option<JoinHandle<()>>,
}

impl AgentServer {
    /// Serves `agent` on `127.0.0.1:port` (0 = any free port).
    pub fn serve(agent: Agent, port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let agent = Arc::new(agent);
        let (s, a) = (Arc::clone(&stop), Arc::clone(&agent));
        let accept = std::thread::Builder::new()
            .name("ours-agent-accept".to_owned())
            .spawn(move || accept_loop(&listener, &s, &a, addr.port()))?;
        tracing::info!(target: crate::TARGET, "MCP harness on http://{addr}/mcp");
        Ok(Self {
            addr,
            stop,
            agent,
            accept: Some(accept),
        })
    }

    /// The bound address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The tool layer (for in-process callers and tests).
    pub fn agent(&self) -> &Agent {
        &self.agent
    }
}

impl Drop for AgentServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // wake the accept loop with a connection of our own
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
        if let Some(t) = self.accept.take() {
            let _ = t.join();
        }
        self.agent.leave_all();
    }
}

fn accept_loop(listener: &TcpListener, stop: &AtomicBool, agent: &Arc<Agent>, port: u16) {
    for conn in listener.incoming() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(stream) = conn else { continue };
        let a = Arc::clone(agent);
        let _ = std::thread::Builder::new()
            .name("ours-agent-conn".to_owned())
            .spawn(move || {
                if let Err(e) = serve_conn(stream, &a, port) {
                    tracing::debug!(target: crate::TARGET, "connection ended: {e}");
                }
            });
    }
}

/// One parsed request.
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn serve_conn(stream: TcpStream, agent: &Agent, port: u16) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IDLE))?;
    let mut out = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    loop {
        let Some(req) = read_request(&mut reader)? else {
            return Ok(());
        };
        let close = req
            .header("connection")
            .is_some_and(|v| v.eq_ignore_ascii_case("close"));
        let (status, body) = handle(&req, agent, port);
        write_response(&mut out, status, body.as_deref(), close)?;
        if close {
            return Ok(());
        }
    }
}

fn read_request(r: &mut BufReader<TcpStream>) -> std::io::Result<Option<Request>> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 {
            return Ok(None);
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let (k, v) = (k.trim().to_owned(), v.trim().to_owned());
            if k.eq_ignore_ascii_case("content-length") {
                len = v.parse().unwrap_or(0);
            }
            headers.push((k, v));
        }
    }
    if len > MAX_BODY {
        return Err(std::io::Error::other("request body too large"));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok(Some(Request {
        method,
        path,
        headers,
        body,
    }))
}

fn write_response(
    out: &mut TcpStream,
    status: u16,
    body: Option<&str>,
    close: bool,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let body = body.unwrap_or("");
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !body.is_empty() {
        head.push_str("Content-Type: application/json\r\n");
    }
    if status == 405 {
        head.push_str("Allow: POST\r\n");
    }
    if close {
        head.push_str("Connection: close\r\n");
    }
    head.push_str("\r\n");
    out.write_all(head.as_bytes())?;
    out.write_all(body.as_bytes())?;
    out.flush()
}

/// `true` for `127.0.0.1:<port>`, `localhost:<port>` (and `[::1]:<port>`).
fn loopback_host(host: &str, port: u16) -> bool {
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|h| host.eq_ignore_ascii_case(&format!("{h}:{port}")))
}

/// `true` for an `http(s)://` origin on a loopback host (any port: a page of the game's own web client may call).
fn loopback_origin(origin: &str) -> bool {
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or("");
    let host = rest.rsplit_once(':').map_or(rest, |(h, _)| h);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

fn handle(req: &Request, agent: &Agent, port: u16) -> (u16, Option<String>) {
    if !req.header("host").is_some_and(|h| loopback_host(h, port)) {
        return (
            403,
            Some(json!({"error": "Host must be 127.0.0.1 or localhost"}).to_string()),
        );
    }
    if req.header("origin").is_some_and(|o| !loopback_origin(o)) {
        return (
            403,
            Some(json!({"error": "Origin must be a loopback origin"}).to_string()),
        );
    }
    let path = req.path.split('?').next().unwrap_or("");
    if path != "/mcp" {
        return (404, None);
    }
    if req.method != "POST" {
        return (405, None);
    }
    let msg: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(e) => {
            return (
                400,
                Some(rpc_error(&Value::Null, -32700, &format!("parse error: {e}")).to_string()),
            );
        }
    };
    match msg {
        Value::Array(batch) => {
            let answers: Vec<Value> = batch.iter().filter_map(|m| rpc(m, agent)).collect();
            if answers.is_empty() {
                (202, None)
            } else {
                (200, Some(Value::Array(answers).to_string()))
            }
        }
        m => match rpc(&m, agent) {
            Some(a) => (200, Some(a.to_string())),
            None => (202, None),
        },
    }
}

/// One JSON-RPC message; `None` for a notification (no answer).
pub fn rpc(m: &Value, agent: &Agent) -> Option<Value> {
    let id = m.get("id")?.clone();
    let method = m.get("method").and_then(Value::as_str).unwrap_or("");
    let params = m.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let v = asked
                .filter(|a| PROTOCOL_VERSIONS.contains(a))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            json!({
                "protocolVersion": v,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "flyff-agent", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": agent.tools()}),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(rpc_error(&id, -32602, "params.name is missing"));
            };
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let r = agent.call(name, &args);
            let text = serde_json::to_string_pretty(&r.value).unwrap_or_default();
            json!({"content": [{"type": "text", "text": text}], "isError": r.is_error})
        }
        _ => return Some(rpc_error(&id, -32601, &format!("no method {method}"))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}
