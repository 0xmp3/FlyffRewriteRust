//! `ours-actor`: a player inside the server process, for tests, the live MCP harness and later the playerbots
//! (`Documents\Flyff\notes\harness-basics-plan.md`, step 1).
//!
//! An [`Actor`] joins upstream's game thread the way the lobby does (`GameInput::Join`), but with an in-memory
//! [`sink::MemSink`] instead of a WebSocket, and sends decoded client messages (`GameInput::Client`). There is no
//! HTTP, no socket, no protobuf encoding on the way in and no client simulation. Setup and reads go through the
//! same inbox: GM lines (`AdminCmd::RunLine`) and upstream's read-only admin queries (`InspectCharacter`,
//! `Containers`, `Find`, `InspectObject`), so the diff is the server's own state, not a client's guess.
//!
//! Every verb is one call: send, **settle** on events counted in ticks, return a [`Report`] with the diff
//! ([`diff::Diff`]: own values, items, quest states, messages, texts) or a [`Failure`] that says why. Nothing
//! sleeps: the host steps the game one tick at a time ([`host::Host`]).
//!
//! Systems live in [`systems`], one module each; each registers its verbs by name in a [`verbs::Registry`], so a
//! new system (collecting, dice upgrading ...) is a new module and shows up in tests, MCP tools and the bot brain
//! without touching the core.

pub mod actor;
pub mod diff;
pub mod host;
pub mod log;
pub mod report;
pub mod sink;
pub mod systems;
pub mod verbs;

pub use actor::{Actor, Event, msg_name};
pub use diff::{Diff, Snapshot};
pub use host::{Host, LiveHost};
pub use log::EventLog;
pub use report::{Failure, Outcome, Report, Settled};
pub use verbs::Registry;
