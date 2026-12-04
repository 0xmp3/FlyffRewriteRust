//! `flyff-e2e`: rule tests without a browser. The real server runs in-process in a temporary home ([`TestServer`]) and headless bots
//! play on it over the real protocol, in lockstep with its ticks (game time costs only the work of the server).
//!
//! The server wrapper and the bot are by GravityLizard (the `tests/` crate of the author's full source, 2026-12-01).

// test code: a failed expectation is the report
#![allow(clippy::unwrap_used)]

pub mod rig;
pub mod server;

// the bot itself lives in `flyff-bot` (the playerbots use it too); the old paths stay
pub use flyff_bot::{bot, http, ws};

pub use server::{PackKind, TestServer, TestServerOptions};
