//! The quest sweep's shard, shared by `quest_batch` (the fast sweep: end items by `/ci`) and `quest_items` (quest
//! drops proven from real kills): see those files.

use super::start;
use ours_actor::Actor;
use ours_actor::systems::quests;
use serde_json::{Value, json};
use std::time::Instant;

/// The VS19 quests the runner can play (305 of 585, 2026-12-16; the rest: `skipped_by_data` in the report).
const RUNNABLE: usize = 305;

/// Quests per batch.
pub const BATCH: usize = 24;

fn env_num(key: &str, default: usize) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// One shard of a run: `prefix` names the reports (`batch`, `items-batch`), `opts` the runner mode.
pub fn shard(s: usize, prefix: &str, opts: quests::RunOptions) {
    let shards = env_num("QUEST_SHARDS", 4).clamp(1, 8);
    if s >= shards {
        return;
    }
    // `QUEST_BATCH`: one batch (`3`) or a range (`1-7`)
    let spec = std::env::var("QUEST_BATCH").unwrap_or_else(|_| "1".to_owned());
    // a spec that does not parse is an error, not batch 1 with a green report
    let num = |t: &str| -> usize {
        t.trim()
            .parse()
            .unwrap_or_else(|_| panic!("QUEST_BATCH={spec:?}: not a batch number or a range a-b"))
    };
    let (lo, hi) = match spec.split_once('-') {
        Some((a, b)) => (num(a), num(b)),
        None => (num(&spec), num(&spec)),
    };
    assert!(
        lo >= 1 && hi >= lo,
        "QUEST_BATCH={spec:?}: batches start at 1, a range is low-high"
    );
    let ids: Option<Vec<u32>> = std::env::var("QUEST_IDS").ok().map(|v| {
        let mut ids: Vec<u32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        // each id once: a second run would re-join the first one's saved character (not fresh)
        let mut seen = std::collections::BTreeSet::new();
        ids.retain(|q| seen.insert(*q));
        ids
    });
    // the report's name: the batch, or `ids` for a rerun of given quests (never overwriting a batch's report)
    let batch = match (&ids, lo == hi) {
        (Some(_), _) => "ids".to_owned(),
        (None, true) => lo.to_string(),
        (None, false) => format!("{lo}-{hi}"),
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
    // coverage pinned (review 2026-12-17): a placement or preflight regression would move quests from run to
    // skipped and stay green. A new number is a change to explain (and then pin)
    assert_eq!(
        runnable, RUNNABLE,
        "runnable quests changed: {runnable}, pinned {RUNNABLE}; skipped: {skipped_by_data:?}"
    );
    // `QUEST_IDS=94,95`: only these quests (a rerun of failures); else the batch range
    let in_batch: Vec<u32> = match &ids {
        Some(ids) => ids.clone(),
        None => all
            .iter()
            .skip((lo - 1) * BATCH)
            .take((hi - lo + 1) * BATCH)
            .map(|(_, id)| *id)
            .collect(),
    };
    assert!(
        !in_batch.is_empty(),
        "QUEST_BATCH={spec:?} / QUEST_IDS: no quests (there are {} batches)",
        runnable.div_ceil(BATCH)
    );
    // a given quest that cannot start gets the catalogue's verdict, as in a batch
    let why_not: std::collections::BTreeMap<u32, String> = skipped_by_data
        .iter()
        .flat_map(|(why, qs)| qs.iter().map(move |q| (*q, why.clone())))
        .collect();
    let mine: Vec<u32> = in_batch
        .iter()
        .enumerate()
        .filter(|(i, _)| i % shards == s)
        .map(|(_, q)| *q)
        .collect();
    let mut results: Vec<Value> = Vec::new();
    for q in &mine {
        if let Some(why) = why_not.get(q) {
            eprintln!("[shard {s}] quest {q}: skipped - {why}");
            results.push(json!({"quest": q, "verdict": "skipped", "reason": why}));
            continue;
        }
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
        let mut v = quests::run_with(&mut a, *q, opts);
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
    // test plan item 8: begin / end items got for real by how, and what stays on `/ci` by reason (the reason's
    // first clause: the kind of source missing)
    let mut items_real: std::collections::BTreeMap<String, usize> = Default::default();
    let mut items_gm: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for v in &results {
        for x in v["items_real"].as_array().into_iter().flatten() {
            let how = x["how"].as_str().unwrap_or("?");
            let how = if x["picked_up"] == false {
                format!("{how} (seen on the ground, the pick-up missed: the bag by /ci)")
            } else {
                how.to_owned()
            };
            *items_real.entry(how).or_default() += 1;
        }
        for x in v["items_gm"].as_array().into_iter().flatten() {
            let why = x["why"].as_str().unwrap_or("?");
            let kind = why
                .split([':', '('])
                .next()
                .unwrap_or(why)
                .trim()
                .to_owned();
            items_gm.entry(kind).or_default().push(format!(
                "{} {}",
                v["quest"],
                x["item"].as_str().unwrap_or("?")
            ));
        }
    }
    let summary = json!({
        "items_real": items_real,
        "items_gm_by_reason": items_gm.iter().map(|(k, v)| (k.clone(), json!({"count": v.len(), "quest_items": v}))).collect::<serde_json::Map<_, _>>(),
        "batch": batch,
        "mode": prefix,
        "real_drops": opts.real_drops,
        "drops_unproven": results.iter().map(|v| v["drops_unproven"].as_array().map_or(0, Vec::len)).sum::<usize>(),
        "drops_proven": results.iter().map(|v| v["drops_proven"].as_array().map_or(0, Vec::len)).sum::<usize>(),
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
    let file = format!("{dir}/{prefix}{batch}-shard{s}.json");
    std::fs::write(&file, serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    eprintln!(
        "[shard {s}] {prefix} {batch}: {} quests, pass {} / with gm {} / fail {} / skipped {}; server {} ms, all {} ms -> {file}",
        summary["ran"],
        summary["pass"],
        summary["pass_with_gm"],
        summary["fail"],
        summary["skipped"],
        summary["server_start_ms"],
        summary["wall_ms"]
    );
    // test plan item 8: every item left on `/ci` has a reason named from the data; the generic one means a source
    // the runner does not know yet (2026-12-17: none left)
    // a hunt that failed would hide a monster the server cannot spawn or kill behind `/ci`: it fails too (review
    // 2026-12-17)
    let unexplained: Vec<&String> = items_gm
        .iter()
        .filter(|(k, _)| {
            k.starts_with("no vendor, drop table or quest gives it")
                || k.starts_with("could not hunt")
        })
        .flat_map(|(_, v)| v)
        .collect();
    assert!(
        unexplained.is_empty(),
        "items on /ci without a named source (report {file}): {unexplained:?}"
    );
    // the baseline is 0 fails (2026-12-16, rewards checked): a fail is a regression, not a line in the JSON only
    let failed: Vec<String> = results
        .iter()
        .filter(|v| v["verdict"] == "fail")
        .map(|v| {
            format!(
                "{} {}: {}",
                v["quest"],
                v["define"].as_str().unwrap_or(""),
                v["reason"]
                    .as_str()
                    .unwrap_or("")
                    .lines()
                    .next()
                    .unwrap_or("")
            )
        })
        .collect();
    assert!(
        failed.is_empty(),
        "{} quest(s) failed (report {file}):\n{}",
        failed.len(),
        failed.join("\n")
    );
    // what the run proved, pinned for the batch ranges the user runs (tier-1 review, 2026-12-17): a regression in
    // `/cn`, the habitat search or the item sources would move proof to `/ci` and stay green otherwise. A single
    // quest-drop proof that fails to come is a fail above; one the runner could not hunt is an unproven drop
    let job_changes = results
        .iter()
        .flat_map(|v| {
            v["rewards"]["checked"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|c| c.as_str().is_some_and(|c| c.starts_with("job ")))
        .count();
    let real_total: usize = items_real.values().sum();
    let unpicked = results
        .iter()
        .flat_map(|v| v["items_real"].as_array().cloned().unwrap_or_default())
        .filter(|x| x["picked_up"] == false)
        .count();
    if ids.is_none() && shards == 1 {
        // (range, job changes, quest drops proven, other items real)
        const PINS: [(&str, usize, usize, usize); 3] = [
            ("1-7", 12, 50, 76),
            ("8-13", 0, 13, 96),
            ("1-13", 12, 63, 172),
        ];
        if let Some(&(_, jobs, drops, real)) = PINS.iter().find(|p| p.0 == batch) {
            let got = (
                job_changes,
                summary["drops_proven"].as_u64().unwrap_or(0) as usize,
                if opts.real_drops { real_total } else { 0 },
            );
            let want = (
                jobs,
                if opts.real_drops { drops } else { 0 },
                if opts.real_drops { real } else { 0 },
            );
            assert_eq!(
                got, want,
                "coverage changed (job changes, quest drops proven, items real): explain it, then re-pin (report {file})"
            );
        }
    }
    assert_eq!(
        summary["drops_unproven"].as_u64(),
        Some(0),
        "quest drops the runner could not hunt (report {file})"
    );
    assert_eq!(
        unpicked, 0,
        "real drops seen but not picked up (report {file})"
    );
}
