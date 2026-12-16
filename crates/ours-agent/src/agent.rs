//! The tool layer: the MCP tools as plain calls (`tools()`, `call(name, args)`), testable without HTTP.
//!
//! Tools, by area:
//! - **actors:** `actor_spawn {name, preset?, near?}` (a new player in the world; a preset first, then next to a
//!   player), `actor_list`, `actor_leave {actor}`;
//! - **observe:** `observe {actor, near?}`: level, job, stats, HP/MP/FP, position, party, quests, the bag with
//!   storage ids, gold, what is near;
//! - **verbs:** every verb of the actor's registry, named with `_` for `.` (`party.invite` -> `party_invite`: MCP
//!   tool names allow `[a-zA-Z0-9_-]` only), with an extra `actor` argument. A new system module shows up here by
//!   itself.
//!
//! Every verb answers how it settled and the diff (the server's state before / after), or a failure that says why
//! with the last messages; an argument that names nobody lists what the actor sees around it.

use crate::actors::{ActorThread, Cmd};
use ours_actor::verbs::Kind;
use ours_actor::{Host, Registry};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long a spawn may take (the join; a live server's DB write).
const SPAWN_TIMEOUT: Duration = Duration::from_secs(30);
/// How long one verb may take on a live server (a long hunt is game time: 15 ticks a second).
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// How long [`Agent::leave_all`] waits for all actors together.
const LEAVE_ALL_WAIT: Duration = Duration::from_secs(3);

/// One tool call's answer.
#[derive(Clone, Debug)]
pub struct ToolResult {
    /// The answer (a report, a failure, a list ...).
    pub value: Value,
    /// It is an error (MCP `isError`).
    pub is_error: bool,
}

impl ToolResult {
    fn ok(value: Value) -> Self {
        Self {
            value,
            is_error: false,
        }
    }

    fn err(why: impl Into<String>) -> Self {
        Self {
            value: json!({"error": why.into()}),
            is_error: true,
        }
    }
}

/// The agent: the host, the verbs, the actors by name.
pub struct Agent {
    host: Arc<dyn Host + Send + Sync>,
    registry: Arc<Registry>,
    actors: Mutex<BTreeMap<String, Arc<ActorThread>>>,
    /// Set by [`Agent::leave_all`]: no new actors (the server is stopping).
    closed: AtomicBool,
}

impl Agent {
    /// An agent on `host` with every system's verbs.
    pub fn new(host: Arc<dyn Host + Send + Sync>) -> Self {
        Self {
            host,
            registry: Arc::new(Registry::with_all()),
            actors: Mutex::new(BTreeMap::new()),
            closed: AtomicBool::new(false),
        }
    }

    /// The tool list (MCP `tools/list`: name, description, inputSchema).
    pub fn tools(&self) -> Vec<Value> {
        let actor_arg = json!({"type": "string", "description": "the actor's name (actor_spawn made it; actor_list lists them)"});
        let mut out = vec![
            tool(
                "actor_spawn",
                "Put an actor into the world: a real player with no client (new account + Vagrant at the start). \
                 A name an earlier actor used on this home re-joins as that character (saved level, items, quests; \
                 the answer says rejoined); a player's character is never taken. Optionally apply a preset (merc30, merc30field, vagrant15, assist30, smith, field, fresh) and then \
                 stand next to an online player. Answers who it is and where.",
                json!({"type": "object", "properties": {
                    "name": {"type": "string", "description": "character name (letters and digits): free, or an earlier actor's to re-join it"},
                    "preset": {"type": "string", "description": "a preset of content/presets.toml, applied first"},
                    "near": {"type": "string", "description": "an online player's name: stand next to them (after the preset)"}
                }, "required": ["name"]}),
            ),
            tool(
                "actor_list",
                "The agent's actors: name, object id, character id, still in the world.",
                json!({"type": "object", "properties": {}}),
            ),
            tool(
                "actor_leave",
                "Take an actor out of the world at once (the game saves it; no logout delay).",
                json!({"type": "object", "properties": {"actor": actor_arg}, "required": ["actor"]}),
            ),
            tool(
                "observe",
                "An actor now: level, job, stats, HP/MP/FP, world and position, party, quests, the bag with storage \
                 ids (what item verbs name), gold, and the objects in view nearest first.",
                json!({"type": "object", "properties": {
                    "actor": actor_arg,
                    "near": {"type": "integer", "description": "how many objects in view to list (default 15)"}
                }, "required": ["actor"]}),
            ),
        ];
        for v in self.registry.verbs() {
            if v.name == "world.observe" {
                continue;
            }
            let mut schema = v.schema();
            if let Some(p) = schema.get_mut("properties").and_then(Value::as_object_mut) {
                p.insert("actor".to_owned(), actor_arg.clone());
            }
            // a verb without required arguments has no `required` list: the actor is required in every verb tool
            match schema.get_mut("required").and_then(Value::as_array_mut) {
                Some(r) => r.insert(0, json!("actor")),
                None => schema["required"] = json!(["actor"]),
            }
            let names = v
                .args
                .iter()
                .any(|a| matches!(a.kind, Kind::Target | Kind::Character));
            let help = if names {
                format!(
                    "{} (verb {}; objects and players by id or name). Answers how it settled and the server's diff.",
                    v.help, v.name
                )
            } else {
                format!(
                    "{} (verb {}). Answers how it settled and the server's diff.",
                    v.help, v.name
                )
            };
            out.push(tool(&tool_name(v.name), &help, schema));
        }
        out
    }

    /// Runs tool `name` with `args`.
    pub fn call(&self, name: &str, args: &Value) -> ToolResult {
        let t0 = Instant::now();
        let mut r = match name {
            "actor_spawn" => self.spawn(args),
            "actor_list" => ToolResult::ok(self.list()),
            "actor_leave" => self.leave(args),
            "observe" => self.verb("world.observe", args),
            _ => match self.registry.verbs().find(|v| tool_name(v.name) == name) {
                Some(v) => self.verb(v.name, args),
                None => {
                    return ToolResult::err(format!(
                        "no tool {name}; tools: {}",
                        self.tools()
                            .iter()
                            .filter_map(|t| t["name"].as_str().map(str::to_owned))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            },
        };
        if let Some(o) = r.value.as_object_mut() {
            o.insert("ms".to_owned(), json!(t0.elapsed().as_millis()));
        }
        r
    }

    /// Every actor leaves (the server is stopping, or a test ends).
    ///
    /// Closes the agent first (a spawn in flight or on another connection leaves again at once), then asks every
    /// actor to leave and only then waits: at most [`LEAVE_ALL_WAIT`] for all together, not per actor.
    pub fn leave_all(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let all: Vec<_> = std::mem::take(&mut *self.actors.lock())
            .into_values()
            .collect();
        let waits: Vec<_> = all.iter().filter_map(|t| t.begin_leave()).collect();
        let deadline = Instant::now() + LEAVE_ALL_WAIT;
        for rx in waits {
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = rx.recv_timeout(left);
        }
        drop(all);
    }

    fn actor(&self, args: &Value) -> Result<Arc<ActorThread>, ToolResult> {
        let Some(name) = args.get("actor").and_then(Value::as_str) else {
            return Err(ToolResult::err(format!(
                "argument actor (the actor's name) is missing; actors: {}",
                self.names()
            )));
        };
        let actors = self.actors.lock();
        let found = actors
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, t)| Arc::clone(t));
        found.ok_or_else(|| {
            ToolResult::err(format!(
                "no actor {name}; actors: {} (actor_spawn makes one)",
                self.names_of(&actors)
            ))
        })
    }

    fn names(&self) -> String {
        self.names_of(&self.actors.lock())
    }

    fn names_of(&self, actors: &BTreeMap<String, Arc<ActorThread>>) -> String {
        if actors.is_empty() {
            "none yet".to_owned()
        } else {
            actors.keys().cloned().collect::<Vec<_>>().join(", ")
        }
    }

    fn verb(&self, verb: &str, args: &Value) -> ToolResult {
        let t = match self.actor(args) {
            Ok(t) => t,
            Err(e) => return e,
        };
        let mut rest: Map<String, Value> = args.as_object().cloned().unwrap_or_default();
        rest.remove("actor");
        let verb = verb.to_owned();
        let (value, is_error) = t.ask(
            |reply| Cmd::Verb {
                verb,
                args: Value::Object(rest),
                reply,
            },
            CALL_TIMEOUT,
        );
        ToolResult { value, is_error }
    }

    fn spawn(&self, args: &Value) -> ToolResult {
        let Some(name) = args.get("name").and_then(Value::as_str) else {
            return ToolResult::err("argument name (the new character's name) is missing");
        };
        if self.closed.load(Ordering::SeqCst) {
            return ToolResult::err("the server is stopping: no new actors");
        }
        // names are matched without case everywhere (`actor()`), so here too
        if let Some((k, _)) = self
            .actors
            .lock()
            .iter()
            .find(|(k, t)| k.eq_ignore_ascii_case(name) && t.alive())
        {
            return ToolResult::err(format!("{k} is already an actor of this agent"));
        }
        let t = match ActorThread::spawn(
            Arc::clone(&self.host),
            Arc::clone(&self.registry),
            name,
            SPAWN_TIMEOUT,
        ) {
            Ok(t) => Arc::new(t),
            Err(e) => {
                return ToolResult {
                    value: e,
                    is_error: true,
                };
            }
        };
        let ident = t.ident.clone();
        self.actors
            .lock()
            .insert(ident.name.clone(), Arc::clone(&t));
        // closed while this spawn was joining: take it out again (leave_all has already run)
        if self.closed.load(Ordering::SeqCst) {
            self.actors.lock().remove(&ident.name);
            let _ = t.leave(Duration::from_secs(2));
            return ToolResult::err("the server is stopping: no new actors");
        }
        let mut steps = Vec::new();
        let at = json!({"actor": ident.name});
        if let Some(p) = args.get("preset").and_then(Value::as_str) {
            let mut a = at.clone();
            a["name"] = json!(p);
            let r = self.verb("preset.apply", &a);
            if r.is_error {
                return with_actor(
                    r,
                    &ident.name,
                    "the actor is in the world; its preset failed",
                );
            }
            steps.push(r.value);
        }
        if let Some(n) = args.get("near").and_then(Value::as_str) {
            let mut a = at.clone();
            a["player"] = json!(n);
            let r = self.verb("travel.player", &a);
            if r.is_error {
                return with_actor(
                    r,
                    &ident.name,
                    "the actor is in the world; it could not reach the player",
                );
            }
            steps.push(r.value);
        }
        ToolResult::ok(json!({
            "actor": ident.name,
            "obj_id": ident.obj_id,
            "character_id": ident.character_id,
            "account_id": ident.account_id,
            "rejoined": ident.rejoined,
            "steps": steps,
        }))
    }

    fn list(&self) -> Value {
        let actors = self.actors.lock();
        let list: Vec<Value> = actors
            .values()
            .map(|t| {
                json!({
                    "actor": t.ident.name,
                    "obj_id": t.ident.obj_id,
                    "character_id": t.ident.character_id,
                    "in_world": t.alive(),
                })
            })
            .collect();
        json!({"actors": list, "live": self.host.live(), "tick": self.host.now()})
    }

    fn leave(&self, args: &Value) -> ToolResult {
        let t = match self.actor(args) {
            Ok(t) => t,
            Err(e) => return e,
        };
        // answered first, removed after: a leave queued behind a long verb that times out keeps the actor listed
        // (and addressable) until it really left
        let (value, is_error) = t.leave(CALL_TIMEOUT);
        if !is_error || !t.alive() {
            self.actors.lock().remove(&t.ident.name);
        }
        ToolResult { value, is_error }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.leave_all();
    }
}

/// `party.invite` -> `party_invite`.
pub fn tool_name(verb: &str) -> String {
    verb.replace('.', "_")
}

fn tool(name: &str, description: &str, schema: Value) -> Value {
    json!({"name": name, "description": description, "inputSchema": schema})
}

fn with_actor(mut r: ToolResult, actor: &str, note: &str) -> ToolResult {
    if let Some(o) = r.value.as_object_mut() {
        o.insert("actor".to_owned(), json!(actor));
        o.insert("note".to_owned(), json!(note));
    }
    r
}
