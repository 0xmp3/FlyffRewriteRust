//! Ours, not upstream's: the pieces of our additions that need upstream's server types (the admin API state, the
//! config loader). Everything that does not lives in an `ours-` crate. Hooked in by `pub mod ours;` in `lib.rs` and
//! one `mount` line in `admin/api/mod.rs`, one line in `runtime.rs` for [`client`] and one in `cli.rs` for
//! [`agent`] (each marked `ours:`).

pub mod agent;
pub mod client;
pub mod play_settings;
pub mod view;
pub mod weather;
