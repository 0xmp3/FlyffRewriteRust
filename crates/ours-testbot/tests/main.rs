//! ours-testbot's integration tests, ONE binary (`all`, issue #34): every file in `tests/` is a module of it, so
//! cargo links the server once instead of once per file. Each file starts its own test servers.
//!
//! One file's tests: `cargo nextest run --cargo-profile fasttest -p ours-testbot -E 'test(/^<file>::/)'` (the test
//! names start with the file's name, e.g. `client_switches::`); `tools/ci/data_tests.py -t <file>` does the same.
//! A new test file: add its `mod` line here (`autotests = false` in Cargo.toml: cargo no longer finds it alone).

mod client_switches;
mod dashboard;
mod login;
mod play_settings;
mod retail_rules;
mod view_range;
mod vs19_loaders;
mod weather;
