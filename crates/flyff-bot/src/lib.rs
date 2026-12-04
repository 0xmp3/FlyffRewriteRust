//! `flyff-bot`: a headless client that plays through the real protocol (WebSocket and HTTP, the same messages as the web client).
//! It is the body of the rule-test bots (`tests/`, crate `flyff-e2e`) and of the playerbots.
//!
//! By GravityLizard (the `tests/` crate of the author's full source, 2026-12-01), moved into its own crate for the playerbots.

// the bot reports a failed expectation by panicking in the tests that drive it
#![allow(clippy::unwrap_used)]

pub mod bot;
pub mod http;
pub mod playerbots;
pub mod ws;
