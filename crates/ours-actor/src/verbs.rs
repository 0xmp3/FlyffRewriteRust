//! Verbs by name: each system module registers its verbs here, so a new system shows up in tests, the MCP tools
//! (plan step 4) and later the playerbot brain without touching anything else.
//!
//! A verb takes JSON arguments (what an MCP tool or a brain sends) and returns a [`Report`]. Tests usually call
//! the modules' typed functions directly; the registry is the uniform door.

use crate::actor::Actor;
use crate::report::{Failure, Report};
use serde_json::Value;
use std::collections::BTreeMap;

/// A verb's body.
pub type VerbFn = for<'h> fn(&mut Actor<'h>, &Value) -> Result<Report, Failure>;

/// One registered verb.
#[derive(Clone, Copy)]
pub struct Verb {
    /// `"<system>.<verb>"`.
    pub name: &'static str,
    /// One line for the tool list.
    pub help: &'static str,
    /// Its arguments, as `name: meaning` lines.
    pub args: &'static str,
    /// The body.
    pub run: VerbFn,
}

/// The verbs, by name.
#[derive(Default)]
pub struct Registry {
    verbs: BTreeMap<&'static str, Verb>,
}

impl Registry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every system of [`crate::systems`].
    pub fn with_all() -> Self {
        let mut r = Self::new();
        crate::systems::register_all(&mut r);
        r
    }

    /// Adds a verb (a second verb of the same name replaces the first: a system may override a basic one).
    pub fn register(&mut self, v: Verb) {
        self.verbs.insert(v.name, v);
    }

    /// The verbs, by name.
    pub fn verbs(&self) -> impl Iterator<Item = &Verb> {
        self.verbs.values()
    }

    /// Runs verb `name` with `args` on `actor`.
    pub fn call(&self, actor: &mut Actor<'_>, name: &str, args: &Value) -> Result<Report, Failure> {
        match self.verbs.get(name) {
            Some(v) => (v.run)(actor, args),
            None => Err(actor.failure(
                name,
                format!(
                    "no verb {name}; known: {}",
                    self.verbs.keys().copied().collect::<Vec<_>>().join(", ")
                ),
            )),
        }
    }
}

/// Argument helpers for verb bodies.
pub mod args {
    use super::*;

    /// A required string argument.
    pub fn str<'a>(a: &Actor<'_>, v: &'a Value, verb: &str, key: &str) -> Result<&'a str, Failure> {
        v.get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| a.failure(verb, format!("argument {key} (a string) is missing")))
    }

    /// A required number argument.
    pub fn u32(a: &Actor<'_>, v: &Value, verb: &str, key: &str) -> Result<u32, Failure> {
        v.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| a.failure(verb, format!("argument {key} (a number) is missing")))
    }

    /// An optional number argument.
    pub fn u32_or(v: &Value, key: &str, default: u32) -> u32 {
        v.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(default)
    }
}
