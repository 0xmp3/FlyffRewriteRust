//! Every item (test coverage plan, item 6).
//!
//! - [`every_item_equips`]: each equippable item (a `dwParts`, rides aside) is worn by a player that retail lets wear
//!   it and refused to one it does not, against `CMover::IsEquipAble` (`_Common/MoverEquip.cpp`, written here from the
//!   C++): the sex (`dwItemSex`), the job (`IsInteriorityJob`, `MoverParam.cpp`: the item's job, a second job of its
//!   first job, master / hero of theirs, a hero may wear master items), the level (`CItemElem::IsLimitLevel`,
//!   `Item.cpp`: not for a master / hero above the item job's type), and arrows only with a bow in hand. Per item:
//!   the allowed player wears it; one level short, the other sex, another job of the same tier are refused.
//! - [`every_consumable`]: each food, potion and refresher (no paid circle time) is used by a fresh character and
//!   does what `CMover::DoUseItemFood` (`MoverSkill.cpp`) does: per `dwDestParam`, HP / MP / FP rise by
//!   `nAdjParamVal` up to the maximum, or by 30 % of it when the point is already at `dwAbilityMin` or more; any other
//!   parameter is a buff (`DoApplySkill`) with the item's id; one piece is used up.
//!
//! Findings are sorted by hand in [`SORTED`]; any other fails, a sorted one no longer found is stale. Reports:
//! `target/item-report/`. BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile
//! fasttest -p ours-actor -E 'test(/^item_sweep::/)'`. `ITEMS=II_A,II_B` runs only those.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::defs::attribute::{DST_FP, DST_HP, DST_MP};
use flyff_common::defs::item::II_GEN_FOO_INS_SUPERHOTDOG;
use flyff_common::defs::itemkind::{IK2_FOOD, IK2_POTION, IK2_REFRESHER, IK3_ARROW};
use flyff_common::defs::job::{JTYPE_BASE, JTYPE_EXPERT, JTYPE_HERO, JTYPE_MASTER, JTYPE_PRO};
use flyff_common::defs::neuz::PARTS_RIDE;
use flyff_common::defs::text::{TID_GAME_REQLEVEL, TID_GAME_WRONGJOB, TID_GAME_WRONGSEX};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use ours_actor::Actor;
use ours_actor::systems::{gm, items};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Findings sorted by hand: `(kind, item define, verdict)`. A verdict starts with `retail:` or `fixed:`.
const SORTED: &[(&str, &str, &str)] = &[];

/// `NULL_ID`.
const NULL_ID: u32 = u32::MAX;

fn job_type(data: &GameData, job: u32) -> u32 {
    data.jobs
        .info
        .get(job as usize)
        .and_then(Option::as_ref)
        .map_or(NULL_ID, |j| j.job_type)
}

fn job_name(data: &GameData, job: u32) -> String {
    data.jobs
        .info
        .get(job as usize)
        .and_then(Option::as_ref)
        .map_or_else(|| job.to_string(), |j| j.name.clone())
}

/// The `/lv` line that makes `job` at `level`: master and hero through their second job (`/lv Knight 90 1` / `2`).
fn lv_line(data: &GameData, job: u32, level: u32) -> String {
    match job_type(data, job) {
        JTYPE_MASTER => format!("/lv {} {level} 1", job_name(data, job - 10)),
        JTYPE_HERO => format!("/lv {} {level} 2", job_name(data, job - 18)),
        _ => format!("/lv {} {level}", job_name(data, job)),
    }
}

/// The lowest and highest level `/lv` gives a job type (`quests.rs` TIERS).
fn tier(jt: u32) -> (u32, u32) {
    match jt {
        JTYPE_BASE => (1, 15),
        JTYPE_EXPERT => (16, 60),
        JTYPE_PRO | JTYPE_MASTER => (60, 120),
        _ => (60, 129),
    }
}

/// Retail `CMover::IsInteriorityJob(nJob)` for a player of job `me` (`MoverParam.cpp`).
fn interiority(data: &GameData, me: u32, job: u32) -> bool {
    use flyff_common::defs::job::{MAX_EXPERT, MAX_MASTER, MAX_PROFESSIONAL};
    if job == 0 || job == me {
        return true;
    }
    let jt = job_type(data, me);
    if jt == JTYPE_PRO && job < MAX_EXPERT && (job * 2 + 4 == me || job * 2 + 5 == me) {
        return true;
    }
    if jt == JTYPE_MASTER {
        if job < MAX_EXPERT {
            return job * 2 + 14 == me || job * 2 + 15 == me;
        }
        if job < MAX_PROFESSIONAL {
            return job + 10 == me;
        }
    }
    if jt == JTYPE_HERO {
        if job < MAX_EXPERT {
            return job * 2 + 22 == me || job * 2 + 23 == me;
        }
        if job < MAX_PROFESSIONAL {
            return job + 18 == me;
        }
        if job < MAX_MASTER {
            return job + 8 == me;
        }
    }
    false
}

/// A player retail lets wear `p`: `(job, level)`, or `None` when no `/lv` setup reaches it.
fn allowed(data: &GameData, p: &ItemProp) -> Option<(u32, u32)> {
    let lim = if p.limit_level1 == NULL_ID {
        1
    } else {
        p.limit_level1
    };
    let by_level = |l: u32| match l {
        0..=15 => Some((0, l.max(1))),
        16..=60 => Some((1, l)),
        61..=120 => Some((6, l)),
        121..=129 => Some((24, l)),
        _ => None,
    };
    let ij = p.item_job;
    if ij == NULL_ID || ij == 0 {
        return by_level(lim);
    }
    // the item's own job if its tier reaches the level, else a job grown from it
    let mut cands = vec![ij];
    match job_type(data, ij) {
        JTYPE_EXPERT => cands.extend([ij * 2 + 4, ij * 2 + 22]),
        JTYPE_PRO => cands.push(ij + 18),
        JTYPE_MASTER => cands.push(ij + 8),
        _ => {}
    }
    cands.into_iter().find_map(|j| {
        let (lo, hi) = tier(job_type(data, j));
        let l = lim.max(lo);
        (l <= hi).then_some((j, l))
    })
}

#[derive(Default)]
struct Log {
    found: Vec<(String, String, String)>,
    seen: BTreeSet<(String, String)>,
}

impl Log {
    fn note(&mut self, kind: &str, item: &str, line: String) {
        if self.seen.insert((kind.into(), item.into())) {
            eprintln!("FINDING {kind}: {line}");
            self.found.push((kind.into(), item.into(), line));
        }
    }

    fn check(self, only: Option<&BTreeSet<String>>) {
        for (_, _, v) in SORTED {
            assert!(
                ["retail:", "fixed:"].iter().any(|p| v.starts_with(p)),
                "verdict: {v}"
            );
        }
        let unsorted: Vec<&str> = self
            .found
            .iter()
            .filter(|(k, n, _)| !SORTED.iter().any(|(sk, sn, _)| sk == k && sn == n))
            .map(|f| f.2.as_str())
            .collect();
        let stale: Vec<String> = SORTED
            .iter()
            .filter(|(_, sn, _)| only.is_none_or(|o| o.contains(*sn)))
            .filter(|(sk, sn, _)| !self.found.iter().any(|(k, n, _)| k == sk && n == sn))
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
}

fn item_names(data: &GameData) -> BTreeMap<u32, String> {
    data.defines
        .iter()
        .filter(|(n, _)| n.starts_with("II_"))
        .map(|(v, n)| (n as u32, v.to_owned()))
        .collect()
}

fn only() -> Option<BTreeSet<String>> {
    std::env::var("ITEMS").ok().map(|s| {
        s.split(',')
            .map(|k| k.trim().to_ascii_uppercase())
            .collect()
    })
}

fn report(name: &str, v: &Value) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/item-report");
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        format!("{dir}/{name}.json"),
        serde_json::to_string_pretty(v).unwrap(),
    )
    .unwrap();
}

/// One equip try: which actor (sex), the `/lv` line, the item, whether retail lets it on, and why.
struct Case {
    sex: u8,
    line: String,
    item: u32,
    ok: bool,
    why: &'static str,
}

#[test]
fn every_item_equips() {
    let Some(server) = common::start() else {
        return;
    };
    let t0 = Instant::now();
    let data = server.handle().data();
    let names = item_names(&data);
    let only = only();
    let mut log = Log::default();
    let mut cases: Vec<Case> = Vec::new();
    let mut no_setup = Vec::new();
    let mut equippable = 0_usize;
    for p in data.items.values() {
        if p.parts == NULL_ID || p.parts == PARTS_RIDE {
            continue;
        }
        let Some(name) = names.get(&p.id) else {
            continue;
        };
        if only.as_ref().is_some_and(|o| !o.contains(name)) {
            continue;
        }
        equippable += 1;
        let Some((job, level)) = allowed(&data, p) else {
            no_setup.push(name.clone());
            continue;
        };
        let sex = if p.item_sex == NULL_ID {
            0
        } else {
            p.item_sex as u8
        };
        let arrow = p.item_kind3 == IK3_ARROW;
        cases.push(Case {
            sex,
            line: lv_line(&data, job, level),
            item: p.id,
            ok: !arrow,
            why: if arrow {
                "an arrow without a bow"
            } else {
                "allowed"
            },
        });
        // one level short (a master / hero above the item job's type ignores the level)
        let jt = job_type(&data, job);
        let ignores =
            jt >= JTYPE_MASTER && p.item_job != NULL_ID && jt > job_type(&data, p.item_job);
        if p.limit_level1 != NULL_ID && level == p.limit_level1 && level > tier(jt).0 && !ignores {
            cases.push(Case {
                sex,
                line: lv_line(&data, job, level - 1),
                item: p.id,
                ok: false,
                why: "a level short",
            });
        }
        // the other sex
        if p.item_sex != NULL_ID {
            cases.push(Case {
                sex: 1 - sex.min(1),
                line: lv_line(&data, job, level),
                item: p.id,
                ok: false,
                why: "the other sex",
            });
        }
        // another job of the same tier that retail does not let wear it
        if p.item_job != NULL_ID && p.item_job != 0 {
            let other = (0..data.jobs.info.len() as u32)
                .filter(|j| job_type(&data, *j) == jt && *j != job)
                .find(|j| !interiority(&data, *j, p.item_job));
            if let Some(w) = other {
                cases.push(Case {
                    sex,
                    line: lv_line(&data, w, level),
                    item: p.id,
                    ok: false,
                    why: "another job",
                });
            }
        }
    }
    cases.sort_by(|a, b| (a.sex, &a.line).cmp(&(b.sex, &b.line)));
    let mut actors = [
        must(Actor::spawn_as(&server, "EquipM", 0)),
        must(Actor::spawn_as(&server, "EquipF", 1)),
    ];
    let mut current = [String::new(), String::new()];
    let (mut worn, mut refused) = (0_u32, 0_u32);
    for c in &cases {
        let a = &mut actors[c.sex as usize];
        let name = &names[&c.item];
        if current[c.sex as usize] != c.line {
            if let Err(f) = gm::line(a, &c.line) {
                log.note("setup", name, format!("{name}: {}: {}", c.line, f.why));
                continue;
            }
            current[c.sex as usize] = c.line.clone();
        }
        must(gm::line(a, &format!("/ci {} 1", c.item)));
        let Some(h) = items::held(a).into_iter().rfind(|h| h.item_id == c.item) else {
            log.note("create", name, format!("{name}: /ci made nothing"));
            continue;
        };
        let r = items::equip(a, h.obj_id);
        // retail's text for each refusal (`IsEquipAble`): a refusal for another reason (a timeout, another rule)
        // does not count as this rule working; an arrow without a bow is refused silently in retail too
        let text = match c.why {
            "a level short" => Some(TID_GAME_REQLEVEL),
            "the other sex" => Some(TID_GAME_WRONGSEX),
            "another job" => Some(TID_GAME_WRONGJOB),
            _ => None,
        };
        let key = format!("{} ({})", if c.ok { "refused" } else { "worn" }, c.why);
        match (c.ok, r) {
            (true, Ok(_)) => worn += 1,
            (false, Err(f)) => match text {
                Some(t) if !f.why.contains(&format!("tid {t} ")) => log.note(
                    &format!("refused without its text ({})", c.why),
                    name,
                    format!(
                        "{name}: {} refused, but not with tid {t}: {}",
                        c.line, f.why
                    ),
                ),
                _ => refused += 1,
            },
            (true, Err(f)) => log.note(
                &key,
                name,
                format!("{name} ({}): refused to {}: {}", c.why, c.line, f.why),
            ),
            (false, Ok(_)) => log.note(
                &key,
                name,
                format!("{name}: worn by {} ({}), retail refuses", c.line, c.why),
            ),
        }
        must(gm::line(a, "/InvenClear"));
    }
    report(
        "equip",
        &json!({
            "equippable": equippable,
            "cases": cases.len(),
            "worn": worn,
            "refused": refused,
            "no_setup": no_setup,
            "findings": log.found.iter().map(|f| &f.2).collect::<Vec<_>>(),
            "wall_ms": t0.elapsed().as_millis(),
        }),
    );
    eprintln!(
        "{equippable} equippable items, {} tries: {worn} worn, {refused} refused as retail; {} without a setup; {} findings in {} ms",
        cases.len(),
        no_setup.len(),
        log.found.len(),
        t0.elapsed().as_millis()
    );
    log.check(only.as_ref());
    // coverage pinned (tier-1 review, 2026-12-17): a broken setup rule or kind constant would move items into
    // `no_setup` or out of the list and stay green; every try must end worn or refused with retail's text
    if only.is_none() {
        assert_eq!(
            (equippable, cases.len(), no_setup.len()),
            (EQUIPPABLE, TRIES, NO_SETUP),
            "coverage changed: (equippable, tries, without a setup); explain it, then re-pin"
        );
        assert_eq!(
            (worn + refused) as usize,
            cases.len(),
            "tries that ended neither worn nor refused as retail"
        );
    }
}

/// Coverage pins of `every_item_equips` (VS19, 2026-12-17): equippable items (rides aside), tries, items without a
/// player that may wear them.
const EQUIPPABLE: usize = 2728;
const TRIES: usize = 7770;
const NO_SETUP: usize = 0;
/// Coverage pin of `every_consumable`: foods, potions and refreshers checked.
const CONSUMABLES: usize = 96;

#[test]
fn every_consumable() {
    let Some(server) = common::start() else {
        return;
    };
    let t0 = Instant::now();
    let data = server.handle().data();
    let names = item_names(&data);
    let only = only();
    let mut log = Log::default();
    let list: Vec<&ItemProp> = data
        .items
        .values()
        .filter(|p| {
            [IK2_FOOD, IK2_POTION, IK2_REFRESHER].contains(&p.item_kind2)
                && p.circle_time == NULL_ID
        })
        .filter(|p| {
            names
                .get(&p.id)
                .is_some_and(|n| only.as_ref().is_none_or(|o| o.contains(n)))
        })
        .collect();
    let (mut used, mut points, mut buffs) = (0_u32, 0_u32, 0_u32);
    let mut rows = Vec::new();
    for (i, p) in list.iter().enumerate() {
        let name = &names[&p.id];
        let mut a = must(Actor::spawn(&server, &format!("Use{i}")));
        // room below the maximum: more stats raise the maximum, not the current points
        must(gm::line(&mut a, "/stat all 200"));
        must(gm::line(&mut a, &format!("/ci {} 1", p.id)));
        let Some(h) = items::held(&a).into_iter().rfind(|h| h.item_id == p.id) else {
            log.note("create", name, format!("{name}: /ci made nothing"));
            let _ = a.leave();
            continue;
        };
        let d0 = must(a.detail());
        let r = match items::use_item(&mut a, h.obj_id) {
            Ok(r) => r,
            Err(f) => {
                log.note("use", name, format!("{name}: {}", f.why));
                let _ = a.leave();
                continue;
            }
        };
        used += 1;
        let _ = a.wait_ticks(2);
        let d1 = must(a.detail());
        if r.diff.items.get(&p.id).copied().unwrap_or(0) != -1 {
            log.note(
                "count",
                name,
                format!(
                    "{name}: bag {:+}, retail -1",
                    r.diff.items.get(&p.id).copied().unwrap_or(0)
                ),
            );
        }
        // retail's points, in the item's order (each step on the result of the last)
        let mut pts = [(d0.hp, d0.hp_max), (d0.mp, d0.mp_max), (d0.fp, d0.fp_max)]
            .map(|(c, m)| (i64::from(c), i64::from(m)));
        let mut want_buff = false;
        if p.id == II_GEN_FOO_INS_SUPERHOTDOG {
            for x in &mut pts {
                x.0 = x.1;
            }
        } else {
            for k in 0..3 {
                let dst = p.dest_param[k];
                if dst == NULL_ID {
                    continue;
                }
                let slot = match dst {
                    DST_HP => 0,
                    DST_MP => 1,
                    DST_FP => 2,
                    _ => {
                        want_buff = true;
                        continue;
                    }
                };
                let n = i64::from(p.adj_param_val[k]);
                if n == -1 {
                    continue;
                }
                let (cur, max) = pts[slot];
                let floor = i64::from(p.ability_min as i32);
                let next = if cur >= floor {
                    if cur as f32 + n as f32 * 0.3_f32 >= max as f32 {
                        max
                    } else {
                        cur + (n as f32 * 0.3_f32) as i64
                    }
                } else if cur + n >= max {
                    max
                } else {
                    cur + n
                };
                pts[slot].0 = next;
            }
        }
        let got =
            [(d1.hp, d1.hp_max), (d1.mp, d1.mp_max), (d1.fp, d1.fp_max)].map(|(c, _)| i64::from(c));
        for (k, label) in ["HP", "MP", "FP"].iter().enumerate() {
            if got[k] != pts[k].0 {
                log.note(
                    "points",
                    name,
                    format!(
                        "{name}: {label} {} -> {} (max {}), retail {}",
                        [d0.hp, d0.mp, d0.fp][k],
                        got[k],
                        pts[k].1,
                        pts[k].0
                    ),
                );
            }
        }
        points += 1;
        // retail `ApplySkill` (`Ctrl.cpp`): a buff only with a duration of 0 or more (`__Y_FLAG_SKILL_BUFF`: unset is
        // -1, an instant effect such as a cure) and when its chance hits (`nProbability`, unset = always)
        let lasting = (p.skill_time as i32) >= 0;
        let certain = p.probability == -1 || p.probability >= 100;
        let key = p.id; // kind 0 (item) << 16 | id
        let buff = d1.buffs.iter().find(|b| b.buff == key);
        match (want_buff && lasting && certain, buff) {
            (true, Some(b)) => {
                buffs += 1;
                // what the buff does, where the detail shows it: a max-HP rate raises the maximum by that percent
                // (retail `ApplyParam` -> `SetDestParam(DST_HP_MAX_RATE, n)`)
                for k in 0..3 {
                    if p.dest_param[k] == flyff_common::defs::attribute::DST_HP_MAX_RATE {
                        let n = i64::from(p.adj_param_val[k]);
                        let (m0, m1) = (i64::from(d0.hp_max), i64::from(d1.hp_max));
                        let want = m0 + m0 * n / 100;
                        if (m1 - want).abs() > 1 {
                            log.note(
                                "buff effect",
                                name,
                                format!(
                                    "{name}: max HP {m0} -> {m1}, retail about {want} (+{n} %)"
                                ),
                            );
                        }
                    }
                }
                // the buff's time: the item's duration, less the few ticks since
                let want = i64::from(p.skill_time as i32);
                if (i64::from(b.remaining_ms) - want).abs() > 2_000 {
                    log.note(
                        "buff time",
                        name,
                        format!("{name}: buff for {} ms, retail {want} ms", b.remaining_ms),
                    );
                }
            }
            (true, None) => log.note(
                "buff",
                name,
                format!(
                    "{name}: no buff {} after use (dest {:?}, dwSkillTime {}; buffs now {:?})",
                    p.id,
                    p.dest_param,
                    p.skill_time as i32,
                    d1.buffs
                        .iter()
                        .map(|b| (b.buff, b.remaining_ms))
                        .collect::<Vec<_>>()
                ),
            ),
            (false, Some(b)) if !want_buff || !lasting => log.note(
                "buff",
                name,
                format!(
                    "{name}: a buff of {} ms, retail none (dwSkillTime {})",
                    b.remaining_ms, p.skill_time as i32
                ),
            ),
            _ => {}
        }
        rows.push(json!({"item": name, "before": [d0.hp, d0.mp, d0.fp], "after": got, "max": [d0.hp_max, d0.mp_max, d0.fp_max]}));
        let _ = a.leave();
    }
    report(
        "consumables",
        &json!({"items": list.len(), "used": used, "points": points, "buffs": buffs, "findings": log.found.iter().map(|f| &f.2).collect::<Vec<_>>(), "rows": rows, "wall_ms": t0.elapsed().as_millis()}),
    );
    eprintln!(
        "{} consumables: {used} used, {points} point checks, {buffs} buffs; {} findings in {} ms",
        list.len(),
        log.found.len(),
        t0.elapsed().as_millis()
    );
    log.check(only.as_ref());
    if only.is_none() {
        assert_eq!(
            (list.len(), used as usize),
            (CONSUMABLES, CONSUMABLES),
            "consumables changed (listed, used): explain it, then re-pin"
        );
    }
}
