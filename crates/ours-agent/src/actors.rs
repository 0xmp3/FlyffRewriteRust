//! One thread per actor. `Actor::spawn` blocks on the database and on ticks, and every verb waits for real ticks
//! on a live server: none of that may run on the game thread or an HTTP worker. The thread owns the actor; tool
//! calls arrive as [`Cmd`]s and are answered on a reply channel. Between calls the thread drains the actor's sink
//! every [`IDLE_DRAIN`], so the log and the folded state (bag, view, last invite) stay current and the bounded sink
//! never overflows.

use ours_actor::{Actor, Host, Registry};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// How often an idle actor drains its sink.
pub const IDLE_DRAIN: Duration = Duration::from_millis(100);

/// A tool call's answer: the JSON, and whether it is an error.
pub type Answer = (Value, bool);

/// What an actor thread is asked to do.
pub enum Cmd {
    /// Run a verb of the registry with JSON arguments.
    Verb {
        /// `"party.invite"`.
        verb: String,
        /// Its arguments.
        args: Value,
        /// Where the answer goes.
        reply: flume::Sender<Answer>,
    },
    /// Leave the world and end the thread.
    Leave {
        /// Where the answer goes.
        reply: flume::Sender<Answer>,
    },
}

/// Who an actor is (answered once the join is done).
#[derive(Clone, Debug)]
pub struct Ident {
    /// The character name.
    pub name: String,
    /// The avatar's object id.
    pub obj_id: u32,
    /// The character id.
    pub character_id: u32,
    /// The account id.
    pub account_id: u32,
    /// Joined as an existing actor character (saved level, items, quests), not a new one.
    pub rejoined: bool,
}

/// The agent's side of an actor thread.
pub struct ActorThread {
    /// Who it is.
    pub ident: Ident,
    tx: flume::Sender<Cmd>,
    thread: Option<JoinHandle<()>>,
    /// A leave was answered: the thread has ended or is ending.
    left: AtomicBool,
}

impl ActorThread {
    /// Spawns an actor named `name` on its own thread and waits (at most `timeout`) for the join.
    pub fn spawn(
        host: Arc<dyn Host + Send + Sync>,
        registry: Arc<Registry>,
        name: &str,
        timeout: Duration,
    ) -> Result<Self, Value> {
        let (tx, rx) = flume::unbounded::<Cmd>();
        let (ready_tx, ready_rx) = flume::bounded::<Result<Ident, Value>>(1);
        let owned = name.to_owned();
        let thread = std::thread::Builder::new()
            .name(format!("ours-actor-{name}"))
            .spawn(move || run(&*host, &registry, &owned, &rx, &ready_tx))
            .map_err(|e| json!({"error": format!("no thread for {name}: {e}")}))?;
        match ready_rx.recv_timeout(timeout) {
            Ok(Ok(ident)) => Ok(Self {
                ident,
                tx,
                thread: Some(thread),
                left: AtomicBool::new(false),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err(json!({"error": format!("{name}: no join in {} s", timeout.as_secs())})),
        }
    }

    /// `true` while the thread runs (the actor is in the world).
    pub fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Asks the thread to leave without waiting; the receiver gets the answer (`None` if the thread has ended).
    pub fn begin_leave(&self) -> Option<flume::Receiver<Answer>> {
        if self.left.swap(true, Ordering::Relaxed) {
            return None;
        }
        let (reply, rx) = flume::bounded(1);
        self.tx.send(Cmd::Leave { reply }).ok().map(|()| rx)
    }

    /// Takes the actor out of the world and ends its thread.
    pub fn leave(&self, timeout: Duration) -> Answer {
        let a = self.ask(|reply| Cmd::Leave { reply }, timeout);
        self.left.store(true, Ordering::Relaxed);
        a
    }

    /// Sends `cmd` and waits (at most `timeout`) for the answer.
    pub fn ask(
        &self,
        make: impl FnOnce(flume::Sender<Answer>) -> Cmd,
        timeout: Duration,
    ) -> Answer {
        let (reply, rx) = flume::bounded(1);
        if self.tx.send(make(reply)).is_err() {
            return (
                json!({"error": format!("{} has left (its thread ended)", self.ident.name)}),
                true,
            );
        }
        match rx.recv_timeout(timeout) {
            Ok(a) => a,
            Err(flume::RecvTimeoutError::Timeout) => (
                json!({"error": format!(
                    "{}: no answer in {} s (the call keeps running on the actor's thread; the next call waits for it)",
                    self.ident.name,
                    timeout.as_secs()
                )}),
                true,
            ),
            Err(flume::RecvTimeoutError::Disconnected) => (
                json!({"error": format!("{} has left (its thread ended mid-call)", self.ident.name)}),
                true,
            ),
        }
    }
}

impl Drop for ActorThread {
    /// Asks the thread to leave and waits a little; a busy thread notices when its call ends.
    fn drop(&mut self) {
        if !self.left.load(Ordering::Relaxed) {
            let (reply, rx) = flume::bounded(1);
            if self.tx.send(Cmd::Leave { reply }).is_ok() {
                let _ = rx.recv_timeout(Duration::from_secs(2));
            }
        }
        if let Some(t) = self.thread.take()
            && t.is_finished()
        {
            let _ = t.join();
        }
    }
}

/// The thread's body: join, answer `ready`, then serve commands until a leave or a closed session.
fn run(
    host: &dyn Host,
    registry: &Registry,
    name: &str,
    rx: &flume::Receiver<Cmd>,
    ready: &flume::Sender<Result<Ident, Value>>,
) {
    let mut a = match Actor::spawn(host, name) {
        Ok(a) => a,
        Err(f) => {
            let _ = ready.send(Err(f.to_json()));
            return;
        }
    };
    let _ = ready.send(Ok(Ident {
        name: a.name.clone(),
        obj_id: a.obj_id,
        character_id: a.character.0,
        account_id: a.account.0,
        rejoined: a.rejoined,
    }));
    tracing::info!(target: crate::TARGET, actor = name, obj = a.obj_id, "actor joined");
    loop {
        match rx.recv_timeout(IDLE_DRAIN) {
            Ok(Cmd::Verb { verb, args, reply }) => {
                let answer = match registry.call(&mut a, &verb, &args) {
                    Ok(r) => (r.to_json(), false),
                    Err(f) => (f.to_json(), true),
                };
                let _ = reply.send(answer);
            }
            Ok(Cmd::Leave { reply }) => {
                let r = a.leave();
                let _ = reply.send(match r {
                    Ok(()) => (json!({"left": a.name}), false),
                    Err(f) => (f.to_json(), true),
                });
                break;
            }
            Err(flume::RecvTimeoutError::Timeout) => {
                // keep the log and the folded state current; a closed session (kick, shutdown) ends the actor
                if let Err(f) = a.drain() {
                    tracing::info!(target: crate::TARGET, actor = name, "actor ended: {}", f.why);
                    break;
                }
            }
            // the agent is gone (server stopping): leave
            Err(flume::RecvTimeoutError::Disconnected) => {
                let _ = a.leave();
                break;
            }
        }
    }
    tracing::info!(target: crate::TARGET, actor = name, "actor left");
}
