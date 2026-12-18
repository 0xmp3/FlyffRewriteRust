//! The quest sweep with quest drops proven from real kills (`quests::RunOptions::real_drops`): the same batches,
//! shards and options as `quest_batch` (`QUEST_BATCH`, `QUEST_SHARDS`, `QUEST_IDS`), but for each end item that is a
//! quest drop the runner kills its monster (spawned at the actor, one-hit) in rounds of 10 until the item really
//! drops into the bag (at most `quests::drop_kills(prob)`: a miss by luck under one in a million), then gives the
//! rest by `/ci`. Other begin / end items come from their retail source where the runner can drive it (test plan item 8,
//! `quests::source_of`): a placed vendor, the world's own ground item, a monster's drop table at retail's odds; what
//! stays on `/ci` has a named reason (`items_gm_by_reason` in the report; a generic "no source" fails the batch).
//! Reports: `target/quest-report/items-batch<b>-shard<s>.json`.
//!
//! Not the default yet (the user, 2026-12-16: compare its time with the fast sweep first). VS19 data; BOTH
//! `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `QUEST_SHARDS=1 QUEST_BATCH=1-7 cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^quest_items::/)'`.
//! Not part of the targeted tests of other changes (a sweep): filter it out there.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use ours_actor::systems::quests::RunOptions;

fn shard(s: usize) {
    common::batch::shard(
        s,
        "items-batch",
        RunOptions {
            real_drops: true,
            ..RunOptions::default()
        },
    );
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
