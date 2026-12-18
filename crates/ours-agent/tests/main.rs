//! ours-agent's integration tests, ONE binary (`all`, issue #34): every file in `tests/` is a module of it, so
//! cargo links the server once instead of once per file. Each file starts its own test servers.
//!
//! One file's tests: `cargo nextest run --cargo-profile fasttest -p ours-agent -E 'test(/^<file>::/)'` (the test
//! names start with the file's name, e.g. `hook::`); `tools/ci/data_tests.py -t <file>` does the same.
//! A new test file: add its `mod` line here (`autotests = false` in Cargo.toml: cargo no longer finds it alone).

mod hook;
mod tools;
