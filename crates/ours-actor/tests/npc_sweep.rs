//! Every NPC talks (test coverage plan, item 3).
//!
//! For each NPC of the loaded `character.inc` files that has a dialog key and that the world places, a fresh actor
//! (a level-1 Vagrant, as a new player) travels to it, opens the dialog (`#init`) and follows every key the NPC
//! offers (`AddKey` / `AddAnswer`; quest buttons are item 2's), replaying the path from `#init` for each one (the
//! server accepts only keys the open dialog offered, VR-060). Around each request the server's own dialog counters
//! (`Telemetry::dialog_requests`: ok / throttled / range / noscript / rejected / faulted) say what happened, so a Lua
//! fault is told apart from a normal exit. Findings per key:
//! - `faulted`: the NPC function failed (the dialog closed, the script is disabled until reload);
//! - `noscript`: the NPC has a dialog key but no script;
//! - `silent`: the request ran (`ok`) but nothing came back: the script has no function for an offered key (a dead
//!   link), or the function does nothing;
//! - `rejected` / `range` / `throttled`: the request never ran (a runner problem, or the key was not offered).
//!
//! Report: `target/npc-report/sweep.json`. VS19 data; BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `cargo nextest run --cargo-profile fasttest -p ours-actor --test npc_sweep`. A sweep: filter it out of
//! targeted runs (`-E 'not binary(npc_sweep)'`). `NPC_KEYS=a,b` runs only those NPCs.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use flyff_proto::pb::dialog_op::Op;
use ours_actor::Actor;
use ours_actor::systems::{gm, npc, quests, travel};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Findings sorted by hand (2026-12-16): `(kind, npc key, verdict)`. A verdict starts with `retail:` (retail V15
/// does the same: its data or its C++), `unreachable:` (no player can open this dialog) or `fixed:`, and says why.
/// Any other finding fails the test; a sorted one that no longer happens is stale and fails too.
const SORTED: &[(&str, &str, &str)] = &[
    (
        "noscript",
        "mafl_colinse",
        "unreachable: the collecting manager's menus are MMI_COLLECT01 / 02 / TRADE, no MMI_DIALOG; retail: its \
         m_szDialog MaFl_Colinse.txt has no function in NpcScript.cpp either",
    ),
    (
        "noscript",
        "mafl_kingaide",
        "unreachable: the lord's aide offers only the MMI_LORD_* windows, no MMI_DIALOG; retail: no script for it \
         in NpcScript.cpp",
    ),
    (
        "noscript",
        "mafl_heavenman",
        "unreachable: no MMI_DIALOG in its menus; retail: m_szDialog MaFl_HEAVENMAN.txt has no function in \
         NpcScript.cpp",
    ),
    (
        "noscript",
        "mafl_kawibawibo",
        "unreachable: no MMI_DIALOG in its menus; retail: m_szDialog MaFl_Kawibawibo.txt has no script (retail's \
         are mafl_kawibawibo01 / 03, bound to other NPCs)",
    ),
    (
        "silent",
        "npc_door",
        "unreachable: no MMI_DIALOG in its menus; retail: mafl_Door_* are registered with capital letters, so \
         retail's own dispatch never calls them (upstream's KEEP-QUIRK D20-05: the transpile keeps them \
         unreachable)",
    ),
    (
        "silent",
        "npc_guildhouse_door",
        "unreachable: as npc_door (the same script mafl_door, never dispatched in retail)",
    ),
];

/// The players each NPC is asked by (scripts branch on level and job): a new Vagrant, a level-60 first job, a
/// level-129 hero. `(name, GM setup line)`.
const SETUPS: [(&str, Option<&str>); 3] = [
    ("Vagrant 1", None),
    ("Mercenary 60", Some("/lv Mercenary 60")),
    ("Knight hero 129", Some("/lv Knight 129 2")),
];

/// Most keys followed per NPC.
const MAX_KEYS: usize = 40;
/// Deepest path from `#init`.
const MAX_DEPTH: usize = 5;
/// The counter names, in `Telemetry::dialog_requests` order.
const RESULTS: [&str; 6] = flyff_common::rt::telemetry::DIALOG_RESULTS;

fn counters(server: &ours_testkit::TestServer) -> [u64; 6] {
    let t = server.handle().telemetry();
    std::array::from_fn(|i| t.dialog_requests[i].load(Ordering::Relaxed))
}

/// What one request did: the counter that moved, and the answer.
struct Step {
    result: String,
    ops: Vec<flyff_proto::pb::DialogOp>,
    messages: Vec<String>,
}

/// Sends `key` (after replaying `path` from `#init`) and classifies the LAST request.
fn ask(
    a: &mut Actor<'_>,
    server: &ours_testkit::TestServer,
    npc_id: u32,
    path: &[(String, u32, u32)],
) -> Result<Step, String> {
    let mut last = None;
    for (i, (key, param, quest)) in std::iter::once(&(String::new(), 0, 0))
        .chain(path.iter())
        .enumerate()
    {
        let before = counters(server);
        let r = npc::talk(a, npc_id, key, *param, *quest).map_err(|f| f.to_string())?;
        // the counters are published at the end of a tick
        a.tick().map_err(|f| f.to_string())?;
        let after = counters(server);
        let moved: Vec<&str> = (0..6)
            .filter(|&k| after[k] > before[k])
            .map(|k| RESULTS[k])
            .collect();
        // a fault counts `ok` (the request ran) and `faulted` (its function failed): the fault is the result
        let result = match moved.as_slice() {
            _ if moved.contains(&"faulted") => "faulted".to_owned(),
            [] => "no request".to_owned(),
            [one] => (*one).to_owned(),
            many => many.join("+"),
        };
        let ops = npc::ops_of(a, &r);
        let result = if result == "ok" && ops.is_empty() {
            "silent".to_owned()
        } else {
            result
        };
        if i < path.len() && result != "ok" {
            return Err(format!(
                "replay: {:?} gave {result} on the way",
                if key.is_empty() { "#init" } else { key }
            ));
        }
        last = Some(Step {
            result,
            ops,
            messages: r.diff.messages.keys().cloned().collect(),
        });
    }
    Ok(last.unwrap())
}

/// The keys an answer offers (not the quest buttons, not exits).
fn offered(ops: &[flyff_proto::pb::DialogOp]) -> Vec<(String, u32, u32)> {
    ops.iter()
        .filter_map(|op| match &op.op {
            Some(Op::AddKey(k)) | Some(Op::AddAnswer(k)) if k.quest_id == 0 => {
                Some((k.key.clone(), k.param, k.quest_id))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn every_npc_talks() {
    let Some(server) = common::start() else {
        return;
    };
    let t0 = Instant::now();
    let data = server.handle().data();
    let only: Option<BTreeSet<String>> = std::env::var("NPC_KEYS").ok().map(|s| {
        s.split(',')
            .map(|k| k.trim().to_ascii_lowercase())
            .collect()
    });
    // the client opens a dialog only through `MMI_DIALOG`: an NPC without menus, or one that lists it
    // (`web/src/features/npc/menu.ts`, retail `CWndWorld::ShowMoverMenu`)
    let mmi_dialog = flyff_common::defs::neuz::MMI_DIALOG;
    let mut keys: Vec<(String, String, bool)> = data
        .npcs
        .by_key
        .iter()
        .filter_map(|(k, d)| {
            let reachable =
                d.menus.is_empty() || d.menus.iter().any(|m| u32::from(*m) == mmi_dialog);
            d.dialog_key.clone().map(|dk| (k.clone(), dk, reachable))
        })
        .filter(|(k, _, _)| only.as_ref().is_none_or(|o| o.contains(k)))
        .collect();
    keys.sort();

    let mut scout = Actor::spawn(&server, "NpcScout").unwrap_or_else(|f| panic!("{f}"));
    let mut not_placed = Vec::new();
    let mut rows: Vec<Value> = Vec::new();
    let mut findings: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // (kind, npc, line) of every finding, for the sorted check
    let mut found: Vec<(String, String, String)> = Vec::new();
    let mut placed = Vec::new();
    for k in &keys {
        if quests::placed(&mut scout, &k.0).unwrap_or(false) {
            placed.push(k.clone());
        } else {
            not_placed.push(k.0.clone());
        }
    }
    let mut seen_findings: BTreeSet<(String, String, String)> = BTreeSet::new();
    let mut n = 0_usize;
    for (setup, line) in SETUPS {
        for (key, dialog_key, reachable) in &placed {
            n += 1;
            let t = Instant::now();
            let mut a = match Actor::spawn(&server, &format!("Npc{n}")) {
                Ok(a) => a,
                Err(f) => {
                    rows.push(json!({"npc": key, "setup": setup, "error": format!("spawn: {f}")}));
                    continue;
                }
            };
            if let Some(line) = line
                && let Err(f) = gm::line(&mut a, line)
            {
                rows.push(json!({"npc": key, "setup": setup, "error": format!("setup: {f}")}));
                let _ = a.leave();
                continue;
            }
            let npc_id = match travel::to_npc(&mut a, key) {
                Ok(r) => travel::npc_of(&r),
                Err(f) => {
                    findings
                        .entry("travel".into())
                        .or_default()
                        .push(format!("{key}: {}", f.why));
                    rows.push(json!({"npc": key, "error": format!("travel: {}", f.why)}));
                    let _ = a.leave();
                    continue;
                }
            };
            // depth-first over the offered keys; each visit replays its path from #init
            let mut visited: BTreeSet<String> = BTreeSet::new();
            let mut todo: Vec<Vec<(String, u32, u32)>> = vec![Vec::new()];
            let mut steps: Vec<Value> = Vec::new();
            while let Some(path) = todo.pop() {
                if steps.len() >= MAX_KEYS {
                    break;
                }
                let label = path.last().map_or("#init".to_owned(), |k| k.0.clone());
                let step = match ask(&mut a, &server, npc_id, &path) {
                    Ok(s) => s,
                    Err(e) => {
                        steps.push(json!({"key": label, "result": "replay failed", "why": e}));
                        if seen_findings.insert((
                            "replay failed".into(),
                            key.clone(),
                            label.clone(),
                        )) {
                            found.push((
                                "replay failed".into(),
                                key.clone(),
                                format!("{key} {label}: {e}"),
                            ));
                        }
                        findings
                            .entry("replay failed".into())
                            .or_default()
                            .push(format!("{key} {label}: {e}"));
                        continue;
                    }
                };
                if step.result != "ok"
                    && seen_findings.insert((step.result.clone(), key.clone(), label.clone()))
                {
                    found.push((
                        step.result.clone(),
                        key.clone(),
                        format!("{key} ({dialog_key}) {label}"),
                    ));
                    findings
                        .entry(step.result.clone())
                        .or_default()
                        .push(format!(
                            "{key} ({dialog_key}) {label}{}",
                            if *reachable {
                                ""
                            } else {
                                " [no player can open it: no MMI_DIALOG]"
                            }
                        ));
                }
                let next = offered(&step.ops);
                steps.push(json!({
                    "key": label,
                    "result": step.result,
                    "ops": npc::ops_json(&step.ops),
                    "messages": step.messages,
                }));
                if path.len() < MAX_DEPTH {
                    for k in next.into_iter().rev() {
                        if visited.insert(k.0.clone()) {
                            let mut p = path.clone();
                            p.push(k);
                            todo.push(p);
                        }
                    }
                }
            }
            rows.push(json!({
                "npc": key,
                "setup": setup,
                "dialog_key": dialog_key,
                "obj_id": npc_id,
                "reachable": reachable,
                "keys": steps.len(),
                "ms": t.elapsed().as_millis(),
                "steps": steps,
            }));
            let _ = a.leave();
        }
    }
    let summary = json!({
        "npcs_with_dialog": keys.len(),
        "placed": placed.len(),
        "setups": SETUPS.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
        "not_placed": not_placed,
        "keys_asked": rows.iter().map(|r| r["keys"].as_u64().unwrap_or(0)).sum::<u64>(),
        "findings_by_kind": findings.iter().map(|(k, v)| (k.clone(), json!(v.len()))).collect::<serde_json::Map<_, _>>(),
        "findings": findings,
        "wall_ms": t0.elapsed().as_millis(),
        "npcs": rows,
    });
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/npc-report");
    std::fs::create_dir_all(dir).unwrap();
    let file = format!("{dir}/sweep.json");
    std::fs::write(&file, serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    eprintln!(
        "{} NPCs with a dialog, {} placed, {} keys asked in {} ms; findings {} -> {file}",
        summary["npcs_with_dialog"],
        summary["placed"],
        summary["keys_asked"],
        summary["wall_ms"],
        summary["findings_by_kind"]
    );

    // every finding must be sorted; a sorted one that no longer happens is stale
    for (_, _, v) in SORTED {
        assert!(
            ["retail:", "unreachable:", "fixed:"]
                .iter()
                .any(|p| v.starts_with(p)),
            "a verdict starts with retail: / unreachable: / fixed: ({v})"
        );
    }
    let unsorted: Vec<&str> = found
        .iter()
        .filter(|(k, n, _)| !SORTED.iter().any(|(sk, sn, _)| sk == k && sn == n))
        .map(|(_, _, line)| line.as_str())
        .collect();
    let stale: Vec<String> = SORTED
        .iter()
        .filter(|(_, sn, _)| only.as_ref().is_none_or(|o| o.contains(*sn)))
        .filter(|(sk, sn, _)| !found.iter().any(|(k, n, _)| k == sk && n == sn))
        .map(|(k, n, _)| format!("{k} {n}"))
        .collect();
    assert!(stale.is_empty(), "sorted but no longer found: {stale:?}");
    assert!(
        unsorted.is_empty(),
        "{} finding(s) not sorted (report {file}):\n{}",
        unsorted.len(),
        unsorted.join("\n")
    );
}
