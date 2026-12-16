//! Quests in batches, from their data (`systems::quests::run`): the quests the runner can do
//! (`quests::unsupported` lists the rest once, by reason, in the report) sorted by their lowest level, then id, cut
//! into batches of [`BATCH`]; batch `QUEST_BATCH` (default 1; a range `1-7` runs those batches) split over `QUEST_SHARDS`
//! (default 4, at most 8) shard tests. nextest runs each test in its own process with its own test server, so the
//! shards run in parallel. Each quest runs on a fresh actor. A report per shard:
//! `target/quest-report/batch<b>-shard<s>.json`; a summary on stderr.
//!
//! VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `cargo nextest run --cargo-profile fasttest -p ours-actor --test quest_batch --no-capture`.
//! Not part of the targeted tests of other changes (it is a sweep): filter it out there.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use common::start;
use ours_actor::Actor;
use ours_actor::systems::quests;
use serde_json::{Value, json};
use std::time::Instant;

/// Quests per batch.
const BATCH: usize = 24;

fn env_num(key: &str, default: usize) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn shard(s: usize) {
    let shards = env_num("QUEST_SHARDS", 4).clamp(1, 8);
    if s >= shards {
        return;
    }
    // `QUEST_BATCH`: one batch (`3`) or a range (`1-7`)
    let spec = std::env::var("QUEST_BATCH").unwrap_or_else(|_| "1".to_owned());
    let (lo, hi) = match spec.split_once('-') {
        Some((a, b)) => (a.trim().parse().unwrap_or(1), b.trim().parse().unwrap_or(1)),
        None => {
            let n = spec.trim().parse().unwrap_or(1);
            (n, n)
        }
    };
    let (lo, hi): (usize, usize) = (lo.max(1), hi.max(lo.max(1)));
    let batch = if lo == hi {
        lo.to_string()
    } else {
        format!("{lo}-{hi}")
    };
    let t0 = Instant::now();
    let Some(server) = start() else { return };
    let boot = t0.elapsed();
    let data = server.handle().data();
    // the catalogue: what cannot start (the runner does not do it yet, or its giver / ender is not placed) is
    // listed once by a scout actor (a server search per NPC, no quest played), the batches run the rest
    let t_cat = Instant::now();
    let mut scout = Actor::spawn(&server, &format!("Scout{s}")).unwrap_or_else(|f| panic!("{f}"));
    let mut skipped_by_data: std::collections::BTreeMap<String, Vec<u32>> = Default::default();
    let mut all: Vec<(u8, u32)> = Vec::new();
    for (id, p) in data.quests.quests.iter() {
        match quests::preflight(&mut scout, id).unwrap_or_else(|f| panic!("{f}")) {
            Some(why) => skipped_by_data.entry(why).or_default().push(id),
            None => all.push((p.begin_cond_level_min.max(1), id)),
        }
    }
    let _ = scout.leave();
    let catalogue_ms = t_cat.elapsed().as_millis();
    all.sort_unstable();
    let total = data.quests.quests.iter().count();
    let runnable = all.len();
    // `QUEST_IDS=94,95`: only these quests (a rerun of failures), runnable or not; else the batch range
    let in_batch: Vec<u32> = match std::env::var("QUEST_IDS") {
        Ok(ids) => ids
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect(),
        Err(_) => all
            .iter()
            .skip((lo - 1) * BATCH)
            .take((hi - lo + 1) * BATCH)
            .map(|(_, id)| *id)
            .collect(),
    };
    let mine: Vec<u32> = in_batch
        .iter()
        .enumerate()
        .filter(|(i, _)| i % shards == s)
        .map(|(_, q)| *q)
        .collect();
    let mut results: Vec<Value> = Vec::new();
    for q in &mine {
        let t = Instant::now();
        // a fresh actor per quest: its level, job, book and bag are the quest's own
        let mut a = match Actor::spawn(&server, &format!("Qb{q}")) {
            Ok(a) => a,
            Err(f) => {
                results
                    .push(json!({"quest": q, "verdict": "fail", "reason": format!("spawn: {f}")}));
                continue;
            }
        };
        let mut v = quests::run(&mut a, *q);
        v["ms_with_join"] = json!(t.elapsed().as_millis());
        eprintln!(
            "[shard {s}] quest {q} {}: {} in {} ms ({} ticks){}",
            v["define"].as_str().unwrap_or(""),
            v["verdict"].as_str().unwrap_or("?"),
            v["ms"],
            v["ticks"],
            v.get("reason")
                .map(|r| format!(" - {}", r.as_str().unwrap_or("")))
                .unwrap_or_default()
        );
        let _ = a.leave();
        results.push(v);
    }
    let count = |verdict: &str| results.iter().filter(|v| v["verdict"] == verdict).count();
    let summary = json!({
        "batch": batch,
        "shard": s,
        "shards": shards,
        "quests_total": total,
        "runnable": runnable,
        "batches": runnable.div_ceil(BATCH),
        // by reason: how many, and which (to follow up a reason)
        "not_runnable_yet": skipped_by_data.iter().map(|(k, v)| (k.to_string(), json!(v.len()))).collect::<serde_json::Map<_, _>>(),
        "not_runnable_ids": skipped_by_data.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
        "batch_quests": in_batch,
        "ran": results.len(),
        "pass": count("pass"),
        "pass_with_gm": count("pass-with-gm"),
        "fail": count("fail"),
        "skipped": count("skipped"),
        "server_start_ms": boot.as_millis(),
        "catalogue_ms": catalogue_ms,
        "wall_ms": t0.elapsed().as_millis(),
        "results": results,
    });
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/quest-report");
    std::fs::create_dir_all(dir).unwrap();
    let file = format!("{dir}/batch{batch}-shard{s}.json");
    std::fs::write(&file, serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    eprintln!(
        "[shard {s}] batch {batch}: {} quests, pass {} / with gm {} / fail {} / skipped {}; server {} ms, all {} ms -> {file}",
        summary["ran"],
        summary["pass"],
        summary["pass_with_gm"],
        summary["fail"],
        summary["skipped"],
        summary["server_start_ms"],
        summary["wall_ms"]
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
