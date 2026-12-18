//! Every monster (test coverage plan, item 5).
//!
//! Every monster the world spawns (the mover respawns of every world folder's `.rgn`), one at a time: an actor at
//! the monster's level plus a gap that cycles 0 / 1 / 2 / 3 / 4 / 5 / 7 / 9 (every branch of retail's level-gap
//! rules) spawns [`KILLS`] of it with `/cn`, kills each (`/ok` one-hit kills, `/ud` undying) and checks, against rules written in
//! this file from retail V15's C++ (VS19 `Source`):
//! - **model**: the client can draw it (`MakeModelName`: the `.o3d`, and the `.chr` of an animated mesh, exist in
//!   `Resource\Model`);
//! - **spawn / kill**: `/cn` makes it, one-hit kills end it;
//! - **EXP** of every kill, exactly: `CMover::SubExperience` / `AddExperienceKillMember` / `AddExperienceSolo`
//!   (`_Common/Mover.cpp`): `nExpValue` (x `m_fExp_Rate` 1.0), x 0.7 / 0.4 / 0.1 at a gap of 1-2 / 3-4 / 5+, capped
//!   at the player level's `nLimitExp`, then `AddExperience(n, TRUE, TRUE)` (`MoverParam.cpp`: `n * GetExpFactor()`,
//!   1.0 with no buff and no event; master / hero half; the job caps) = `quests::retail_add_exp`;
//! - **drops** (`CMover::DropItem`): every dropped thing is explained by the monster's table (a `DropItem` entry
//!   with a count in `1..=number`, a `DropKind` item of that IK3 and rarity range, a gold seed); gold
//!   `number + xRandom(number2 - number)`, x the level gap's penya rate, in the seed retail picks for that amount
//!   (`II_GOLD_SEED1..4` by `dwAbilityMax`); at a gap of 0 / 1 every kill of a monster with gold drops it (unless
//!   `Maxitem` stopped the table first), and every entry that hits at least 90 % of the time shows up.
//!
//! VS19's `Event.lua` has no live event (only the commented sample): every event factor is 1.0.
//! Findings are sorted by hand in [`SORTED`]; any other fails the test, a sorted one no longer found is stale.
//! Report: `target/monster-report/sweep.json`. BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^monster_sweep::/)'`. `MONSTERS=MI_A,MI_B`
//! runs only those.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::defs::item::{II_GOLD_SEED1, II_GOLD_SEED2, II_GOLD_SEED3, II_GOLD_SEED4};
use flyff_data::GameData;
use flyff_data::mover_ex::DropType;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, quests, stats};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Findings sorted by hand: `(kind, mover define, verdict)`. A verdict starts with `retail:`, `fixed:` or `open:`
/// (filed in BUGS.md, not settled).
const SORTED: &[(&str, &str, &str)] = &[
    (
        "over Maxitem",
        "MI_SHUHAMMA4",
        "open: B108, one kill's table pass gave more counted items than Maxitem (one generate call, one pass); not \
         settled",
    ),
    (
        "over Maxitem",
        "MI_KIMERADON5",
        "open: B108, one kill's table pass gave more counted items than Maxitem (one generate call, one pass); not \
         settled",
    ),
    (
        "over Maxitem",
        "MI_Hatsalra04",
        "open: B108, one kill's table pass gave more counted items than Maxitem (4 MEATSALAD from 3 entries); not \
         settled",
    ),
    (
        "kill never landed",
        "MI_MAFL_PATROL",
        "retail: a RANK_GUARD; a non-chaotic player cannot attack it (`MoverAttack.cpp` GetHitType -> IsAttackAbleNPC, \n         `Ctrl.cpp`); its EXP and drops need a chaotic actor (item 14)",
    ),
    (
        "kill never landed",
        "MI_FLBYRIGEN1",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_FLBYRIGEN2",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_FLBYRIGEN3",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_FLBYRIGEN4",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_MOTHBEE1",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_MOTHBEE2",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_MOTHBEE3",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_MOTHBEE4",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_ROCKEPELLER1",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_ROCKEPELLER2",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_ROCKEPELLER3",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
    (
        "kill never landed",
        "MI_ROCKEPELLER4",
        "retail: a flying monster; only a flying player hits it (`MoverAttack.cpp` GetHitType: bAttackerFly / \n         bDefenderFly); its EXP and drops need a flying actor (harness)",
    ),
];

/// The monsters VS19's worlds spawn (distinct `.rgn` mover respawns; 2026-12-17).
const MONSTERS: usize = 479;
/// Kills per monster.
const KILLS: u32 = 8;
/// The level gaps cycled over the monsters (player level - monster level): every branch of retail's gate and penya
/// rate (<= 1, 2, 3-4, 5-7, 8+; tier-1 review, 2026-12-17: 2 and 8+ were reached only by accident).
const GAPS: [i32; 8] = [0, 1, 2, 3, 4, 5, 7, 9];
/// `NULL_ID`.
const NULL_ID: u32 = u32::MAX;
/// `OT_MOVER`.
const OT_MOVER: u32 = 5;
/// `MODELTYPE_ANIMATED_MESH`.
const ANIMATED: u32 = 2;

/// The player for a target level: `(level, /lv line)`. A Vagrant at 15 and a first job at 60 gain nothing
/// (their caps), so those two levels move one up.
fn setup(level: i32) -> (u32, String) {
    let l = level.clamp(1, 129) as u32;
    match l {
        1..=14 => (l, format!("/lv Vagrant {l}")),
        15..=59 => {
            let l = l.max(16);
            (l, format!("/lv Mercenary {l}"))
        }
        60..=120 => (l, format!("/lv Knight {l}")),
        _ => (l, format!("/lv Knight {l} 2")),
    }
}

/// Retail's kill EXP for a solo player of `level` (job type `jtype`, `exp` into the level) killing mover `m`:
/// `(level, exp)` after.
fn kill_exp(
    data: &GameData,
    jtype: u32,
    level: u32,
    exp: i64,
    m: &flyff_data::props::mover::MoverProp,
) -> (u32, i64) {
    // EXPFLOAT is a double; the gap factors are float literals
    // `fExpValue` is a double, but `AddExperienceKillMember` narrows the solo share to float
    // (`float fExpValuePerson = (float)( fExpValue * ( hits / maxhits ) )`) before `AddExperienceSolo`
    let mut f = f64::from((m.exp_value as f64 * 1.0_f64) as f32);
    let d = level as i64 - i64::from(m.level);
    if d > 0 {
        f *= f64::from(match d {
            1 | 2 => 0.7_f32,
            3 | 4 => 0.4_f32,
            _ => 0.1_f32,
        });
    }
    let limit = data
        .exp
        .character
        .get(level as usize)
        .map_or(i64::MAX, |r| r.limit_exp);
    if f > limit as f64 {
        f = limit as f64;
    }
    // `AddExperience((EXPINTEGER)f, TRUE, TRUE, TRUE)`: `nExp * GetExpFactor()` (an int64 times a float: float)
    let n = ((f as i64) as f32 * 1.0_f32) as i64;
    quests::retail_add_exp(data, jtype, level, exp, n)
}

/// Retail's penya rate for a level gap (`nPenyaRate`) and whether items drop for sure (`nProbability` 100).
fn gap_rates(d: i64) -> (i64, bool) {
    match d {
        i64::MIN..=1 => (100, true),
        2 => (100, false),
        3 | 4 => (80, false),
        5..=7 => (65, false),
        _ => (50, false),
    }
}

/// The seed retail uses for `gold` (`II_GOLD_SEED1..3` while the amount fits their `dwAbilityMax`).
fn seed_for(data: &GameData, gold: i64) -> u32 {
    for s in [II_GOLD_SEED1, II_GOLD_SEED2, II_GOLD_SEED3] {
        if gold <= i64::from(data.items.get(s).map_or(0, |p| p.ability_max as i32)) {
            return s;
        }
    }
    II_GOLD_SEED4
}

/// The actor's gold (the server's snapshot).
fn gold(a: &mut Actor<'_>) -> i64 {
    must(a.snapshot())
        .values()
        .iter()
        .find(|(k, _)| *k == "gold")
        .map_or(0, |(_, v)| *v)
}

#[derive(Default)]
struct Log {
    found: Vec<(String, String, String)>,
    seen: BTreeSet<(String, String)>,
}

impl Log {
    /// One finding per (kind, monster): the first line is kept.
    fn note(&mut self, kind: &str, mover: &str, line: String) {
        if self.seen.insert((kind.into(), mover.into())) {
            eprintln!("FINDING {kind}: {line}");
            self.found.push((kind.into(), mover.into(), line));
        }
    }
}

#[test]
fn every_monster() {
    let Some(server) = common::start() else {
        return;
    };
    let t0 = Instant::now();
    let data = server.handle().data();
    let res = ours_testkit::resource_vs19_from_env().unwrap();
    let model_dir = std::path::Path::new(&res).join("Model");
    let only: Option<BTreeSet<String>> = std::env::var("MONSTERS").ok().map(|s| {
        s.split(',')
            .map(|k| k.trim().to_ascii_uppercase())
            .collect()
    });
    let names: BTreeMap<u32, String> = data
        .defines
        .iter()
        .filter(|(n, _)| n.starts_with("MI_"))
        .map(|(n, v)| (v as u32, n.to_owned()))
        .collect();
    let item_name = |id: u32| {
        data.defines
            .name_of("II_", id as i32)
            .map_or_else(|| id.to_string(), str::to_owned)
    };
    // the monsters the world spawns
    let mut ids: BTreeSet<u32> = BTreeSet::new();
    for f in data.worlds.folders.values() {
        for r in &f.respawns {
            if r.obj_type == OT_MOVER {
                ids.insert(r.index);
            }
        }
    }
    let ids: Vec<u32> = ids
        .into_iter()
        .filter(|id| {
            only.as_ref().is_none_or(|o| {
                names
                    .get(id)
                    .is_some_and(|n| o.contains(&n.to_ascii_uppercase()))
            })
        })
        .collect();

    // coverage pinned: a changed count is a data or loader change to explain, then re-pin
    assert!(
        only.is_some() || ids.len() == MONSTERS,
        "respawned monsters changed: {}, pinned {MONSTERS}",
        ids.len()
    );
    let mut a = must(Actor::spawn(&server, "MobSweep"));
    must(gm::line(&mut a, "/ok"));
    must(gm::line(&mut a, "/ud"));
    let mut log = Log::default();
    let mut rows: Vec<Value> = Vec::new();
    let mut ground_seen: BTreeSet<u32> = BTreeSet::new();
    let (mut kills_done, mut exp_checked, mut drops_seen) = (0_u32, 0_u32, 0_u32);
    for (i, &id) in ids.iter().enumerate() {
        let t = Instant::now();
        let name = names.get(&id).cloned().unwrap_or_else(|| id.to_string());
        let Some(m) = data.movers.get(id) else {
            log.note(
                "data",
                &name,
                format!("{name}: respawned but not in propMover"),
            );
            continue;
        };
        // model
        match data.models.model_file(OT_MOVER, id) {
            None => log.note("model", &name, format!("{name}: no mdlDyna entry")),
            Some(file) => {
                let mut missing: Vec<String> = Vec::new();
                if !model_dir.join(&file).exists() {
                    missing.push(file);
                }
                if data
                    .models
                    .get(OT_MOVER, id)
                    .is_some_and(|e| e.model_type == ANIMATED)
                    && let Some(chr) = data.models.bone_file(OT_MOVER, id)
                    && !model_dir.join(&chr).exists()
                {
                    missing.push(chr);
                }
                if !missing.is_empty() {
                    log.note("model", &name, format!("{name}: missing {missing:?}"));
                }
            }
        }
        // the player
        let gap = GAPS[i % GAPS.len()];
        let (level, line) = setup(m.level as i32 + gap);
        must(gm::line(&mut a, &line));
        let det = must(a.detail());
        if det.level != level {
            log.note(
                "setup",
                &name,
                format!("{name}: {line} gave level {}", det.level),
            );
            continue;
        }
        let jtype = data
            .jobs
            .info
            .get(det.job as usize)
            .and_then(Option::as_ref)
            .map_or(u32::MAX, |j| j.job_type);
        let d = i64::from(level) - i64::from(m.level);
        let (penya_rate, sure) = gap_rates(d);
        // spawn
        let targets = match combat::spawn(&mut a, &name, KILLS, false) {
            Ok((t, _)) => t,
            Err(f) => {
                log.note("spawn", &name, format!("{name}: {}", f.why));
                continue;
            }
        };
        let table = &m.ex.drops;
        let gold_row = table
            .items
            .iter()
            .find(|e| e.dtype == DropType::Seed && e.number > 0);
        let mut hits: BTreeMap<u32, u32> = BTreeMap::new();
        let mut kill_rows = Vec::new();
        for &target in &targets {
            let p0 = stats::progress(&a);
            let gold0 = gold(&mut a);
            let mark = a.log.len();
            if let Err(f) = combat::kill(&mut a, target) {
                // the kind names the way it failed: a sorted "never landed" (flying, guard) must not hide another
                let kind = if f.why.contains("never landed") {
                    "kill never landed"
                } else {
                    "kill"
                };
                log.note(kind, &name, format!("{name}: {}", f.why));
                break;
            }
            kills_done += 1;
            // the kill's drops, all of them: until no ground item has come for 5 ticks (tier-1 review fixes,
            // 2026-12-17: a flat 3 ticks let one kill's late drops count for the next, which then showed 6 table
            // items against Maxitem 5 and the kill before only its gold)
            let mut quiet = 0;
            for _ in 0..60 {
                let before = a.log.len();
                let _ = a.wait_ticks(1);
                if a.log[before..]
                    .iter()
                    .any(|e| matches!(e.msg, Msg::SpawnItem(_)))
                {
                    quiet = 0;
                } else {
                    quiet += 1;
                    if quiet >= 5 {
                        break;
                    }
                }
            }
            // EXP
            let p1 = stats::progress(&a);
            let (wl, we) = kill_exp(&data, jtype, p0.level, p0.exp, m);
            let got = quests::total_exp(&data, p1.level, p1.exp)
                - quests::total_exp(&data, p0.level, p0.exp);
            let want =
                quests::total_exp(&data, wl, we) - quests::total_exp(&data, p0.level, p0.exp);
            exp_checked += 1;
            if got != want {
                log.note(
                    "exp",
                    &name,
                    format!(
                        "{name} (level {}, nExpValue {}) killed at level {} (gap {d}): EXP {got:+}, retail {want:+}",
                        m.level, m.exp_value, p0.level
                    ),
                );
            }
            // drops: new ground items, and for a flying monster what went straight into the bag
            let mut drops: Vec<(u32, i64, i64)> = Vec::new(); // (item, count, gold)
            for e in &a.log[mark..] {
                if let Msg::SpawnItem(s) = &e.msg
                    && ground_seen.insert(e.obj_id)
                    && let Some(it) = &s.item
                {
                    drops.push((it.item_id, i64::from(it.num), i64::from(it.hit_point)));
                }
            }
            if m.flying != 0 {
                let gold1 = gold(&mut a);
                if gold1 > gold0 {
                    drops.push((seed_for(&data, gold1 - gold0), 1, gold1 - gold0));
                }
            }
            drops_seen += u32::try_from(drops.len()).unwrap_or(0);
            let mut counted = 0_u32;
            let mut gold_seen = false;
            for &(item, count, gold) in &drops {
                if [II_GOLD_SEED1, II_GOLD_SEED2, II_GOLD_SEED3, II_GOLD_SEED4].contains(&item) {
                    gold_seen = true;
                    let Some(g) = gold_row else {
                        log.note(
                            "gold without DropGold",
                            &name,
                            format!("{name}: gold {gold} dropped, the table has no DropGold"),
                        );
                        continue;
                    };
                    let (lo, hi) = (
                        i64::from(g.number),
                        i64::from(g.number2.max(g.number + 1)) - 1,
                    );
                    let (lo, hi) = (lo * penya_rate / 100, hi * penya_rate / 100);
                    if !(lo..=hi).contains(&gold) {
                        log.note(
                            "gold range",
                            &name,
                            format!("{name}: gold {gold} at gap {d}, retail {lo}..={hi}"),
                        );
                    }
                    if m.flying == 0 && item != seed_for(&data, gold) {
                        log.note(
                            "gold seed",
                            &name,
                            format!(
                                "{name}: {gold} penya as {}, retail {}",
                                item_name(item),
                                item_name(seed_for(&data, gold))
                            ),
                        );
                    }
                    continue;
                }
                let entries: Vec<_> = table
                    .items
                    .iter()
                    .filter(|e| e.dtype == DropType::Normal && e.item == item)
                    .collect();
                if !entries.is_empty() {
                    *hits.entry(item).or_insert(0) += 1;
                    if entries.iter().any(|e| e.number != NULL_ID) {
                        counted += 1;
                    }
                    let max = entries
                        .iter()
                        .map(|e| {
                            if e.number == NULL_ID {
                                1
                            } else {
                                i64::from(e.number)
                            }
                        })
                        .max()
                        .unwrap_or(1);
                    if !(1..=max.max(1)).contains(&count) {
                        log.note(
                            "count",
                            &name,
                            format!("{name}: {} x{count}, retail 1..={max}", item_name(item)),
                        );
                    }
                    continue;
                }
                let p = data.items.get(item);
                let by_kind = p.is_some_and(|p| {
                    table.kinds.iter().any(|k| {
                        k.ik3 == p.item_kind3
                            && i64::from(p.item_rare) >= i64::from(k.min_uniq)
                            && i64::from(p.item_rare) <= i64::from(k.max_uniq)
                    })
                });
                if !by_kind {
                    log.note(
                        "unexplained",
                        &name,
                        format!(
                            "{name}: dropped {} x{count}, not in its table",
                            item_name(item)
                        ),
                    );
                }
            }
            // `Maxitem` is an upper bound too: retail stops the table when the counted drops reach it
            if table.max_item > 0 && counted > table.max_item {
                log.note(
                    "over Maxitem",
                    &name,
                    format!(
                        "{name}: {counted} counted drops in one kill, retail stops at Maxitem {}",
                        table.max_item
                    ),
                );
            }
            // gold is certain at a small gap, unless `Maxitem` stopped the table before the gold row
            if sure
                && gold_row.is_some()
                && !gold_seen
                && (table.max_item == 0 || counted < table.max_item)
            {
                log.note(
                    "gold missing",
                    &name,
                    format!(
                        "{name}: no gold at gap {d} ({counted} items, Maxitem {})",
                        table.max_item
                    ),
                );
            }
            kill_rows.push(json!({"exp": got, "drops": drops.iter().map(|(i, c, g)| json!([item_name(*i), c, g])).collect::<Vec<_>>()}));
        }
        // some table item drops (review 2026-12-17): at a small gap a kill with NO table item has the chance
        // prod(1 - p) over the Normal entries (`Maxitem` only stops the table after drops, so it cannot cause this);
        // when missing in every kill is under one in a million, at least one must show up
        if sure && !kill_rows.is_empty() {
            let none: f64 = table
                .items
                .iter()
                .filter(|e| e.dtype == DropType::Normal)
                .map(|e| 1.0 - (f64::from(e.probability) / 3e9).min(1.0))
                .product();
            let n = i32::try_from(kill_rows.len()).unwrap_or(i32::MAX);
            if none.powi(n) < 1e-6 && hits.is_empty() {
                log.note(
                    "no table item",
                    &name,
                    format!(
                        "{name}: no table item in {n} kills (a kill without one: {:.2} %)",
                        none * 100.0
                    ),
                );
            }
        }
        // the near-certain entries (per kill >= 90 %) show up, at a small gap, unless `Maxitem` always cut them off
        if sure && !kill_rows.is_empty() {
            for (idx, e) in table.items.iter().enumerate().filter(|(_, e)| {
                e.dtype == DropType::Normal && f64::from(e.probability) >= 0.9 * 3e9
            }) {
                // retail stops the table when `nNumber == m_dwMax`: an entry is surely reached when fewer than
                // `Maxitem` counted entries come before it (review 2026-12-17: `Maxitem` is set on 513 of 518)
                let before = table.items[..idx]
                    .iter()
                    .filter(|x| x.dtype == DropType::Normal && x.number != NULL_ID)
                    .count();
                let reached = table.max_item == 0 || (before as u32) < table.max_item;
                if !hits.contains_key(&e.item) && reached {
                    log.note(
                        "missing",
                        &name,
                        format!(
                            "{name}: {} (chance {:.0} %) never dropped in {} kills",
                            item_name(e.item),
                            f64::from(e.probability) / 3e7,
                            kill_rows.len()
                        ),
                    );
                }
            }
        }
        let _ = gm::line(&mut a, "/InvenClear");
        rows.push(json!({
            "mover": name,
            "level": m.level,
            "player": level,
            "gap": d,
            "kills": kill_rows.len(),
            "ms": t.elapsed().as_millis(),
            "per_kill": kill_rows,
        }));
    }
    let summary = json!({
        "monsters": ids.len(),
        "kills": kills_done,
        "exp_checked": exp_checked,
        "drops": drops_seen,
        "findings": log.found.iter().map(|f| &f.2).collect::<Vec<_>>(),
        "wall_ms": t0.elapsed().as_millis(),
        "rows": rows,
    });
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/monster-report");
    std::fs::create_dir_all(dir).unwrap();
    let file = format!("{dir}/sweep.json");
    std::fs::write(&file, serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    eprintln!(
        "{} monsters, {kills_done} kills ({exp_checked} EXP checks), {drops_seen} drops in {} ms; {} findings -> {file}",
        ids.len(),
        summary["wall_ms"],
        log.found.len()
    );

    for (_, _, v) in SORTED {
        assert!(
            ["retail:", "fixed:", "open:"]
                .iter()
                .any(|p| v.starts_with(p)),
            "verdict: {v}"
        );
    }
    let unsorted: Vec<&str> = log
        .found
        .iter()
        .filter(|(k, n, _)| !SORTED.iter().any(|(sk, sn, _)| sk == k && sn == n))
        .map(|f| f.2.as_str())
        .collect();
    let stale: Vec<String> = SORTED
        .iter()
        .filter(|(_, sn, _)| {
            only.as_ref()
                .is_none_or(|o| o.contains(&sn.to_ascii_uppercase()))
        })
        .filter(|(sk, sn, _)| !log.found.iter().any(|(k, n, _)| k == sk && n == sn))
        // an open bug that depends on rolls may not show in every run: not stale (brief look, 2026-12-17)
        .filter(|(_, _, v)| !v.starts_with("open:"))
        .map(|(k, n, _)| format!("{k} {n}"))
        .collect();
    assert!(stale.is_empty(), "sorted but no longer found: {stale:?}");
    assert!(
        unsorted.is_empty(),
        "{} unsorted findings:\n{}",
        unsorted.len(),
        unsorted.join("\n")
    );
}
