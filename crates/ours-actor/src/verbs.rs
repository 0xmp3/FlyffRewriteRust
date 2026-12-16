//! Verbs by name: each system module registers its verbs here, so a new system shows up in tests, the MCP tools
//! (`ours-agent`) and later the playerbot brain without touching anything else.
//!
//! A verb takes JSON arguments (what an MCP tool or a brain sends) and returns a [`Report`]. Each verb declares its
//! arguments ([`Arg`]): the MCP tool list gets a JSON schema from them, and [`Registry::call`] checks them before the
//! body runs (a missing or unknown argument fails naming the ones the verb takes).
//!
//! **Other objects by name:** an argument of kind [`Kind::Target`] (an object) or [`Kind::Character`] (a player)
//! takes a number (the id) or a name, resolved through the server's own `Find` (online players, live monsters and
//! NPCs: another actor, the user's character, `MI_AIBATT1`, an NPC key ...), nearest first. So two-actor verbs
//! (party, trade, follow) need no directory of their own: every actor is a player the server knows by name.

use crate::actor::Actor;
use crate::report::{Failure, Report};
use flyff_game::admin::queries::world::FindHit;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// A verb's body.
pub type VerbFn = for<'h> fn(&mut Actor<'h>, &Value) -> Result<Report, Failure>;

/// What an argument holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Text (a define, a line, a name).
    Str,
    /// A whole number.
    Num,
    /// A number with a fraction (coordinates).
    Real,
    /// An object: its id, or a name / key / define resolved to the nearest match ([`args::target`]).
    Target,
    /// A player: the character id, or the character's name ([`args::character`]).
    Character,
}

/// One argument of a verb.
#[derive(Clone, Copy, Debug)]
pub struct Arg {
    /// The JSON key.
    pub name: &'static str,
    /// What it holds.
    pub kind: Kind,
    /// Must be given.
    pub required: bool,
    /// One line for the tool list.
    pub help: &'static str,
}

impl Arg {
    /// A required argument.
    pub const fn req(name: &'static str, kind: Kind, help: &'static str) -> Self {
        Self {
            name,
            kind,
            required: true,
            help,
        }
    }

    /// An optional argument.
    pub const fn opt(name: &'static str, kind: Kind, help: &'static str) -> Self {
        Self {
            name,
            kind,
            required: false,
            help,
        }
    }

    /// The JSON schema of this argument.
    fn schema(&self) -> Value {
        let ty: Value = match self.kind {
            Kind::Str => json!("string"),
            Kind::Num => json!("integer"),
            Kind::Real => json!("number"),
            Kind::Target | Kind::Character => json!(["integer", "string"]),
        };
        json!({"type": ty, "description": self.help})
    }

    /// `true` when `v` fits the kind.
    fn fits(&self, v: &Value) -> bool {
        match self.kind {
            Kind::Str => v.is_string(),
            Kind::Num => v.as_u64().is_some(),
            Kind::Real => v.is_number(),
            Kind::Target | Kind::Character => v.is_string() || v.as_u64().is_some(),
        }
    }
}

/// One registered verb.
#[derive(Clone, Copy)]
pub struct Verb {
    /// `"<system>.<verb>"`.
    pub name: &'static str,
    /// One line for the tool list.
    pub help: &'static str,
    /// Its arguments.
    pub args: &'static [Arg],
    /// The body.
    pub run: VerbFn,
}

impl Verb {
    /// The JSON schema of the arguments (an MCP tool's `inputSchema`).
    pub fn schema(&self) -> Value {
        let mut props = Map::new();
        let mut required = Vec::new();
        for a in self.args {
            props.insert(a.name.to_owned(), a.schema());
            if a.required {
                required.push(json!(a.name));
            }
        }
        // an empty `required` is left out (valid either way; some schema checkers dislike the empty list)
        if required.is_empty() {
            json!({"type": "object", "properties": props})
        } else {
            json!({"type": "object", "properties": props, "required": required})
        }
    }

    /// Checks `v` against the arguments: an object, every required one there with the right kind, no unknown
    /// keys. The error names what the verb takes.
    pub fn check(&self, v: &Value) -> Result<(), String> {
        let takes = || {
            if self.args.is_empty() {
                "it takes no arguments".to_owned()
            } else {
                let list: Vec<String> = self
                    .args
                    .iter()
                    .map(|a| {
                        format!(
                            "{}{} ({})",
                            a.name,
                            if a.required { "" } else { "?" },
                            a.help
                        )
                    })
                    .collect();
                format!("it takes: {}", list.join("; "))
            }
        };
        let empty = Map::new();
        let obj = match v {
            Value::Object(o) => o,
            Value::Null => &empty,
            _ => return Err(format!("arguments must be an object; {}", takes())),
        };
        for k in obj.keys() {
            if !self.args.iter().any(|a| a.name == k) {
                return Err(format!("unknown argument {k}; {}", takes()));
            }
        }
        for a in self.args {
            match obj.get(a.name) {
                None | Some(Value::Null) if a.required => {
                    return Err(format!("argument {} is missing; {}", a.name, takes()));
                }
                Some(x) if !x.is_null() && !a.fits(x) => {
                    return Err(format!(
                        "argument {} should be {:?}, got {x}; {}",
                        a.name,
                        a.kind,
                        takes()
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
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

    /// The verb `name`.
    pub fn get(&self, name: &str) -> Option<&Verb> {
        self.verbs.get(name)
    }

    /// Runs verb `name` with `args` on `actor`, after checking the arguments and taking in what arrived since the
    /// last tick (a live actor between calls, or a second actor of a test: a verb that reads the log, such as
    /// `party.accept` looking for the invite, must see it).
    pub fn call(&self, actor: &mut Actor<'_>, name: &str, args: &Value) -> Result<Report, Failure> {
        match self.verbs.get(name) {
            Some(v) => {
                v.check(args).map_err(|e| actor.failure(name, e))?;
                actor.drain()?;
                (v.run)(actor, args)
            }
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

    /// An object argument: a number is the object id as given; a name (a player's name, an NPC's
    /// `character.inc` key or name, a monster define or name) is resolved through the server's `Find` to the
    /// match nearest the actor in its world. Not found: the error lists what the actor sees around it.
    pub fn target(a: &mut Actor<'_>, v: &Value, verb: &str, key: &str) -> Result<u32, Failure> {
        match v.get(key) {
            Some(Value::Number(n)) => n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| a.failure(verb, format!("argument {key}: {n} is not an object id"))),
            Some(Value::String(s)) => {
                let s = s.clone();
                object(a, verb, key, &s)
            }
            _ => Err(a.failure(
                verb,
                format!("argument {key} (an object id or a name) is missing"),
            )),
        }
    }

    /// A character argument: a number is the character id as given; a name is an online player (an actor or a
    /// real player) found by the server, exact name first.
    pub fn character(a: &mut Actor<'_>, v: &Value, verb: &str, key: &str) -> Result<u32, Failure> {
        match v.get(key) {
            Some(Value::Number(n)) => {
                n.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| {
                        a.failure(verb, format!("argument {key}: {n} is not a character id"))
                    })
            }
            Some(Value::String(s)) => {
                let s = s.clone();
                nearest(a, verb, key, &s, true).map(|h| h.character_id)
            }
            _ => Err(a.failure(
                verb,
                format!("argument {key} (a character id or a name) is missing"),
            )),
        }
    }

    /// The object named `name` nearest the actor. First what the actor SEES (its own world and layer, no cap):
    /// a define (`MI_AIBATT1`, `II_...`) matches by prop / item id, else the display name or the NPC key, exact
    /// before partial (case ignored). Only when nothing in view matches: the server's `Find`, kept to the actor's
    /// world and layer (it stops at 50 hits, players first, so it is the fallback, not the source). Not found: the
    /// error lists what is near.
    pub fn object(a: &mut Actor<'_>, verb: &str, key: &str, name: &str) -> Result<u32, Failure> {
        use crate::systems::world::{Seen, in_view};
        let me = a.detail()?;
        let looks_define = name.len() > 3
            && name.as_bytes()[2] == b'_'
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        let prop = looks_define
            .then(|| a.host().data().defines.value_u32(name))
            .flatten();
        let lower = name.to_lowercase();
        let dist = |s: &Seen| (s.x - me.x).powi(2) + (s.z - me.z).powi(2);
        let view: Vec<(u32, Seen)> = in_view(a);
        let pick = |want: &dyn Fn(&Seen) -> bool| {
            view.iter()
                .filter(|(_, s)| want(s))
                .min_by(|x, y| dist(&x.1).total_cmp(&dist(&y.1)))
                .map(|(id, _)| *id)
        };
        let found = match prop {
            Some(p) => pick(&|s: &Seen| s.kind != "player" && s.prop == p),
            None => pick(&|s: &Seen| {
                s.name.eq_ignore_ascii_case(name) || s.key.eq_ignore_ascii_case(name)
            })
            .or_else(|| pick(&|s: &Seen| s.name.to_lowercase().contains(&lower))),
        };
        if let Some(id) = found {
            return Ok(id);
        }
        // not in view: the server's Find, in the actor's world and layer only
        let hits: Vec<FindHit> = a
            .find(name)?
            .into_iter()
            .filter(|h| h.obj_id != a.obj_id && h.world == me.world && h.layer == me.layer)
            .collect();
        let fdist = |h: &FindHit| (h.x - me.x).powi(2) + (h.z - me.z).powi(2);
        let best = hits
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case(name))
            .min_by(|x, y| fdist(x).total_cmp(&fdist(y)))
            .or_else(|| hits.iter().min_by(|x, y| fdist(x).total_cmp(&fdist(y))));
        match best {
            Some(h) => Ok(h.obj_id),
            None => {
                let near = crate::systems::world::near_names(a, (me.x, me.z), 12).join(", ");
                let what = if prop.is_some() {
                    "in view (by define)"
                } else {
                    "in your world"
                };
                Err(a.failure(
                    verb,
                    format!("argument {key}: no object named {name:?} {what}; near you: {near}"),
                ))
            }
        }
    }

    /// The `Find` hit for `name` nearest the actor (players only with `players`): an exact name (or key) first,
    /// then the nearest in the actor's world.
    pub fn nearest(
        a: &mut Actor<'_>,
        verb: &str,
        key: &str,
        name: &str,
        players: bool,
    ) -> Result<FindHit, Failure> {
        let me = a.detail()?;
        let hits: Vec<FindHit> = a
            .find(name)?
            .into_iter()
            .filter(|h| h.obj_id != a.obj_id)
            .filter(|h| !players || h.character_id != 0)
            .collect();
        let exact = |h: &FindHit| h.name.eq_ignore_ascii_case(name);
        let dist = |h: &FindHit| {
            if h.world != me.world {
                return f32::MAX;
            }
            let (dx, dz) = (h.x - me.x, h.z - me.z);
            dx * dx + dz * dz
        };
        let best = hits
            .iter()
            .filter(|h| exact(h))
            .min_by(|x, y| dist(x).total_cmp(&dist(y)))
            .or_else(|| hits.iter().min_by(|x, y| dist(x).total_cmp(&dist(y))));
        match best {
            Some(h) => Ok(h.clone()),
            None => {
                let what = if players { "online player" } else { "object" };
                let near = crate::systems::world::near_names(a, (me.x, me.z), 12).join(", ");
                Err(a.failure(
                    verb,
                    format!("argument {key}: no {what} named {name:?}; near you: {near}"),
                ))
            }
        }
    }
}
