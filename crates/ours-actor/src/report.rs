//! What a verb returns: a [`Report`] (how it settled, the diff, verb data) or a [`Failure`] (why, the tick, the last
//! messages). Both turn into JSON for the MCP tools later.

use crate::diff::Diff;
use serde_json::{Value, json};

/// Why a settle ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The verb's own end condition, named (`"arrived"`, `"dialog"`, `"target dead"` ...).
    Done(String),
    /// No event about the actor for the idle span.
    Idle,
    /// The tick budget ran out.
    Timeout,
}

/// How a settle went.
#[derive(Clone, Debug)]
pub struct Settled {
    /// Why it ended.
    pub outcome: Outcome,
    /// Ticks it took.
    pub ticks: u32,
    /// The tick it started at.
    pub start: u64,
    /// Verb data (dialog ops, the target ...).
    pub data: Value,
}

impl Settled {
    /// A settle result without data.
    pub fn new(outcome: Outcome, ticks: u32, start: u64) -> Self {
        Self {
            outcome,
            ticks,
            start,
            data: Value::Null,
        }
    }

    /// The same with `data`.
    pub fn with(mut self, data: Value) -> Self {
        self.data = data;
        self
    }

    /// `true` when the verb's own end condition was met.
    pub fn done(&self) -> bool {
        matches!(self.outcome, Outcome::Done(_))
    }
}

/// One verb's result: how it settled and what changed.
#[derive(Clone, Debug)]
pub struct Report {
    /// The verb (`"npc.talk"`).
    pub verb: String,
    /// The settle.
    pub settled: Settled,
    /// What changed.
    pub diff: Diff,
}

impl Report {
    /// A report.
    pub fn new(verb: &str, settled: Settled, diff: Diff) -> Self {
        Self {
            verb: verb.to_owned(),
            settled,
            diff,
        }
    }

    /// As JSON.
    pub fn to_json(&self) -> Value {
        let outcome = match &self.settled.outcome {
            Outcome::Done(w) => w.clone(),
            Outcome::Idle => "idle".to_owned(),
            Outcome::Timeout => "timeout".to_owned(),
        };
        json!({
            "verb": self.verb,
            "result": outcome,
            "ticks": self.settled.ticks,
            "tick": self.settled.start,
            "data": self.settled.data,
            "diff": self.diff.to_json(),
        })
    }
}

/// Why a verb failed, with evidence.
#[derive(Clone, Debug)]
pub struct Failure {
    /// The verb.
    pub verb: String,
    /// Why.
    pub why: String,
    /// The tick.
    pub tick: u64,
    /// The last messages received (`t<tick> #<obj> <name>`).
    pub last: Vec<String>,
}

impl Failure {
    /// A failure.
    pub fn new(verb: &str, why: String, tick: u64, last: Vec<String>) -> Self {
        Self {
            verb: verb.to_owned(),
            why,
            tick,
            last,
        }
    }

    /// As JSON.
    pub fn to_json(&self) -> Value {
        json!({"verb": self.verb, "error": self.why, "tick": self.tick, "last": self.last})
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} failed at tick {}: {}\n  last messages: {}",
            self.verb,
            self.tick,
            self.why,
            self.last.join(", ")
        )
    }
}

impl std::error::Error for Failure {}
