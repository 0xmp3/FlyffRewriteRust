//! Ours, not upstream's: the pieces of our additions that need upstream's server types (the admin API state, the
//! config loader). Everything that does not lives in an `ours-` crate. Hooked in by `pub mod ours;` in `lib.rs` and
//! one `mount` line in `admin/api/mod.rs`, one line in `runtime.rs` each for [`client`] and [`upgrade_odds`], and one each in
//! `cli.rs` for [`agent`] and [`bots`] (each marked `ours:`).

pub mod agent;
pub mod bots;
pub mod client;
pub mod play_settings;
pub mod upgrade_odds;
pub mod view;
pub mod weather;
