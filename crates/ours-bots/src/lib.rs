//! `ours-bots`: the playerbots. Ordinary players without GM rights that the server plays itself, so that a world with
//! one real player in it is not empty. Off by default (`[bots]` in `<home>/ours.toml`).
//!
//! First version (#158 to #165): about 20 Vagrants, levels 1 to 14, hunting around Flaris.
//!
//! - [`types`]: what the parts share, and the seam between body and brain.
//! - [`body`]: one player inside the server: joins, sees, acts. Decides nothing.
//! - [`brain`]: decides. Knows no messages, only the [`types::View`] it is given.
//! - [`world`]: where to hunt, and how to walk there.
//! - [`roster`]: who the bots are, and what is remembered of them.
//! - [`host`]: runs all bots on a few threads, brings them online and logs them out, reads the switch.
//!
//! One tick of one bot: the body reads the server's messages into its view, the brain looks at the view and returns
//! at most a few actions, the body sends them. **Nothing blocks and nothing is async:** hundreds of bots share a few
//! threads, so whatever takes time is a state that is looked at again next tick.
//!
//! The server depends on this crate, so this crate must not depend on `flyff-server`: the server hands over the parts a
//! bot needs. Not for its tests either: those on a running server are the crate `ours-bots-tests`, and the unit tests in
//! these files build without the server, in seconds (#200).

pub mod body;
pub mod brain;
pub mod host;
pub mod roster;
pub mod types;
pub mod world;
