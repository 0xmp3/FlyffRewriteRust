//! Quests in batches, from their data (`systems::quests::run`): the quests the runner can do
//! (`quests::unsupported` lists the rest once, by reason, in the report) sorted by their lowest level, then id, cut
//! into batches of `common::batch::BATCH` (24); batch `QUEST_BATCH` (default 1; a range `1-7` runs those batches) split over `QUEST_SHARDS`
//! (default 4, at most 8) shard tests. nextest runs each test in its own process with its own test server, so the
//! shards run in parallel. Each quest runs on a fresh actor. A report per shard:
//! `target/quest-report/batch<b>-shard<s>.json`; a summary on stderr.
//!
//! VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^quest_batch::/)' --no-capture`.
//! Not part of the targeted tests of other changes (it is a sweep): filter it out there.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use ours_actor::systems::quests::RunOptions;

fn shard(s: usize) {
    common::batch::shard(s, "batch", RunOptions::default());
}

#[test]
fn shard_0() {
    shard(0);
}
#[test]
fn shard_1() {
    shard(1);
}
#[test]
fn shard_2() {
    shard(2);
}
#[test]
fn shard_3() {
    shard(3);
}
#[test]
fn shard_4() {
    shard(4);
}
#[test]
fn shard_5() {
    shard(5);
}
#[test]
fn shard_6() {
    shard(6);
}
#[test]
fn shard_7() {
    shard(7);
}
