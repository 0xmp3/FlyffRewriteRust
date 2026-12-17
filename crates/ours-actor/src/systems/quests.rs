//! Quests from their own data (`QuestProp`): [`run`] plays one quest through like a player, as far as the data
//! says what it needs, and answers a verdict (`notes\harness-quests-plan.md`, phase 2).
//!
//! The quest's own path stays real: the giver's and the ender's dialogs (`npc::quest`), the server's begin and end
//! conditions, the kill counting (real swings, `combat::hunt`), the rewards. Test tools only replace what is not
//! under test, and the verdict lists each one (`stand_ins`): the level and job set by `/lv`, earlier quests ended by
//! `/eq`, items by `/ci` (begin items, end items, quest drops), travel by teleport.
//!
//! With `RunOptions::real_drops` (the `quest_items` sweep) items come the way a player gets them, where the runner
//! can drive it: a quest drop from real kills of its monster; any other begin / end item ([`source_of`], test plan
//! item 8) bought from a placed vendor, picked up where the world places it (a `.rgn` item respawn), or dropped by a
//! monster's table at retail's odds ([`table_chance`]: a miss by luck under one in a million fails the run). The
//! first piece is real, the rest of a count by `/ci`; an item with no source the runner drives stays on `/ci` with
//! the reason named from the data (`items_gm`: another quest's reward or quest drop, a chip shop, unspawned or
//! flying monsters ...).
//!
//! Verdicts: `pass` (no stand-in beyond setup and travel), `pass-with-gm` (items given), `fail` (a reason and the
//! step), `skipped` (a condition the runner does not do yet: party, guild, pet, disguise, skills, dialogs ...).
//!
//! The end is checked for what it PAYS (test plan item 2, [`check_rewards`]): reward and removed items, gold, EXP
//! (exact, with retail's master / hero half and job-level caps), skill points, PK, teleport, removed quests and the
//! job change at the end of each job chain, all from the quest data and retail's `__EndQuest`, against the server's
//! diff of the ender's dialog. A mismatch fails the run; the verdict's `rewards` lists checked / unchecked / extras.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::systems::{combat, gm, npc, stats, travel};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_data::quest::QuestProp;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// `QS_END`: a finished quest.
pub const QS_END: u32 = 14;
/// A job tier the runner can set up with `/lv`, in the order it prefers them: `(job type, lowest level, highest
/// level, /lv legend argument)`. `/lv`'s own rule (`gm/cmd/progress.rs` `level_rule`): up to 15 the character becomes
/// a Vagrant whatever job is named, 16..=60 needs a first job, 61..=120 a second one (also at exactly 60); the
/// legend argument skips the range check for master / hero.
const TIERS: [(u32, u32, u32, &str); 5] = [
    (flyff_common::defs::job::JTYPE_BASE, 1, 15, ""),
    (flyff_common::defs::job::JTYPE_EXPERT, 16, 60, ""),
    (flyff_common::defs::job::JTYPE_PRO, 60, 120, ""),
    (flyff_common::defs::job::JTYPE_MASTER, 60, 120, " 1"),
    (flyff_common::defs::job::JTYPE_HERO, 60, 129, " 2"),
];
/// `/cn` spawns at most this many at once (`gm/cmd/spawn.rs` `MAX_SPAWN`): bigger kill goals are hunted in rounds.
const SPAWN_ROUND: u32 = 100;
/// Kill goals above this are not run (VS19 has one of 5000 Meteonykers): too long for a sweep.
const MAX_KILLS: i32 = 1000;

/// The verdict of one quest run, as JSON.
#[derive(Default)]
struct Run {
    stand_ins: Vec<String>,
    steps: Vec<String>,
    gm_items: bool,
    /// Quest drops proven from real kills (`RunOptions::real_drops`).
    drops_proven: Vec<Value>,
    /// Quest drops the runner could not hunt (a method problem; the items came by `/ci`).
    drops_unproven: Vec<Value>,
    /// What the end gave and took, checked against the data ([`check_rewards`]).
    rewards: Value,
    /// Begin and end items that are not quest drops, got for real (`RunOptions::real_drops`): bought from a vendor
    /// or dropped by a monster's table (test plan item 8).
    items_real: Vec<Value>,
    /// Begin and end items that still came by `/ci`, each with the reason no real source was driven.
    items_gm: Vec<Value>,
    /// A quest of a chain (`RunOptions::chain`): an item held at the start came from earlier in the chain.
    chain: bool,
}

/// Quests verified to be uncompletable in retail V15 too (the server matches retail; not a runner gap): left out of
/// the batches with the reason. `QUEST_SCENARIO1_1` (1001): `SetEndCondState( 13 )`, and no retail NPC script or
/// item sets state 13 (`NpcScript.cpp` never calls `SetQuestState` for it; its end item Astro Paper has no source):
/// an unfinished scenario chain (B96, 2026-12-16).
const RETAIL_DEAD: &[u32] = &[1001];

/// What the runner does not do yet: a reason to skip, or `None` (no game time: the batches leave these out).
pub fn unsupported(p: &QuestProp) -> Option<&'static str> {
    if RETAIL_DEAD.contains(&p.id) {
        return Some(
            "cannot be completed in retail either (B96: its end state is set by no script)",
        );
    }
    if p.begin_cond_party != 0 || p.end_cond_party != 0 {
        return Some("party condition");
    }
    if p.begin_cond_guild != 0 || p.end_cond_guild != 0 {
        return Some("guild condition");
    }
    if p.begin_cond_pet_level >= 0
        || p.end_cond_pet_level >= 0
        || p.begin_cond_pet_exp != 0
        || p.end_cond_pet_exp != 0
    {
        return Some("pet condition");
    }
    if p.begin_cond_disguise_mover_index > 0
        || p.end_cond_disguise_mover_index > 0
        || p.begin_set_disguise_mover_index > 0
    {
        return Some("disguise");
    }
    if p.begin_cond_skill_idx != 0 || p.end_cond_skill_idx != 0 {
        return Some("skill condition");
    }
    // the tutorial chain needs a tutorial state a fresh actor does not have (QUEST_TUTORIAL01: 16)
    if p.begin_cond_tutorial_state > 0 {
        return Some("tutorial state condition");
    }
    if p.end_cond_dialog.is_some() {
        return Some("dialog condition");
    }
    if p.end_cond_gold != 0 {
        return Some("gold condition");
    }
    if p.end_cond_exp_percent_min != 0 || p.end_cond_exp_percent_max != 0 {
        return Some("EXP condition");
    }
    if !p.end_cond_one_item.is_empty() {
        return Some("one-of-these-items condition");
    }
    // an actor is created male (sex 0) with PK value 0 and no TSP
    if p.begin_cond_sex == 1 {
        return Some("female characters only");
    }
    if p.begin_cond_pk_value != 0 {
        return Some("PK value condition");
    }
    if p.begin_cond_tsp != 0 || p.end_cond_tsp != 0 {
        return Some("TSP condition");
    }
    if p.end_cond_kill_npc.iter().any(|k| k.num > MAX_KILLS) {
        return Some("kill goal above 1000");
    }
    if p.end_character.is_empty() {
        return Some("no end character (a multi-giver quest the dialogs never complete)");
    }
    None
}

/// The NPC keys that give quest `q` (`quest_src`, lower-cased keys), in key order.
pub fn givers(a: &Actor<'_>, q: u32) -> Vec<String> {
    a.host()
        .data()
        .quests
        .quest_src
        .iter()
        .filter(|(_, qs)| qs.contains(&q))
        .map(|(k, _)| k.clone())
        .collect()
}

/// NPC `key` stands somewhere in the world (the server's own search; one tick). Event NPCs (Valentine, Christmas
/// ...) are defined but placed only while their event runs.
pub fn placed(a: &mut Actor<'_>, key: &str) -> Result<bool, Failure> {
    Ok(a.find(key)?
        .iter()
        .any(|h| h.kind == flyff_game::admin::map::EntityKind::Npc))
}

/// Why quest `q` cannot be played now, before any game time is spent on it: what the runner does not do yet
/// ([`unsupported`]), no giver at all, no giver placed, the ender not placed. `None`: it can start. The answer
/// names the first reason.
pub fn preflight(a: &mut Actor<'_>, q: u32) -> Result<Option<String>, Failure> {
    let data = a.host().data();
    let Some(p) = data.quests.quests.get(q) else {
        return Ok(Some("not in the data".to_owned()));
    };
    if let Some(why) = unsupported(p) {
        return Ok(Some(why.to_owned()));
    }
    let gs = givers(a, q);
    if gs.is_empty() {
        return Ok(Some("no NPC gives it".to_owned()));
    }
    let mut any = false;
    for g in &gs {
        if placed(a, g)? {
            any = true;
            break;
        }
    }
    if !any {
        return Ok(Some("giver not placed (an event NPC?)".to_owned()));
    }
    if !placed(a, &p.end_character.to_ascii_lowercase())? {
        return Ok(Some("ender not placed (an event NPC?)".to_owned()));
    }
    Ok(None)
}

/// The quest's state on the server now (`None`: not in the book).
fn state(a: &mut Actor<'_>, q: u32) -> Result<Option<u32>, Failure> {
    Ok(a.detail()?
        .quests
        .iter()
        .find(|x| x.quest == q)
        .map(|x| x.state))
}

/// The `/lv` line the runner sets up for `p`: the lowest allowed level, and of the allowed jobs (any job when the
/// quest names none) the first of the lowest tier that reaches that level (a Vagrant stops at 15, a first job at 60:
/// `/lv vagrant 20` or `/lv mercenary 85` leave the quest's level condition unmet). `None` when no allowed job
/// reaches it.
fn setup_line(a: &Actor<'_>, p: &QuestProp) -> Option<(String, usize, u32)> {
    // the end may need more than the begin (E6: QUEST_VOLCANETELEPORT ends at 120, begins at 1): the higher one,
    // inside the begin's range
    let want = u32::from(p.begin_cond_level_min.max(p.end_cond_level_min).max(1));
    let begin_max = match p.begin_cond_level_max {
        0 => u32::MAX,
        m => u32::from(m),
    };
    let data = a.host().data();
    let allowed: Vec<usize> = if p.begin_cond_job.is_empty() {
        (0..data.jobs.info.len()).collect()
    } else {
        p.begin_cond_job
            .iter()
            .filter_map(|j| usize::try_from(*j).ok())
            .collect()
    };
    for (tier, low, high, legend) in TIERS {
        // a tier's own lowest level: `/lv mercenary 10` makes a Vagrant
        let level = want.max(low);
        if level > high || level > begin_max {
            continue;
        }
        let pick = allowed.iter().find_map(|j| {
            data.jobs
                .info
                .get(*j)
                .and_then(Option::as_ref)
                .filter(|info| info.job_type == tier)
                .map(|info| (*j, info.name.clone()))
        });
        if let Some((job, name)) = pick {
            return Some((format!("/lv {name} {level}{legend}"), job, level));
        }
    }
    None
}

/// The item ids this actor ever got by `/ci` from the runner: in a chain, an item held at a quest's start counts
/// as real only if none of it came by `/ci` (review of item 9).
#[derive(Default)]
struct GmGiven(std::collections::BTreeSet<u32>);

/// Puts `num` of item `id` into the bag with `/ci` and checks it is there: `/ci` caps a stack at the item's
/// `pack_max` (so more stacks are created) and creates nothing in a full bag, both silently.
fn give(a: &mut Actor<'_>, id: u32, num: i32) -> Result<(), Failure> {
    let held = |a: &Actor<'_>| held_count(a, id);
    let item = define_of(a, "II_", id);
    let pack = a.host().data().item(id).map_or(1, |i| i.pack_max.max(1));
    let target = held(a) + i64::from(num);
    for _ in 0..20 {
        let have = held(a);
        if have >= target {
            return Ok(());
        }
        let n = u32::try_from(target - have).unwrap_or(u32::MAX).min(pack);
        gm::line(a, &format!("/ci {item} {n}"))?;
        a.ext::<GmGiven>().0.insert(id);
        a.wait_ticks(1)?;
        if held(a) == have {
            return Err(a.failure(
                "quest.run",
                format!("setup: /ci {item} {n} created nothing (bag full?)"),
            ));
        }
    }
    Err(a.failure("quest.run", format!("setup: {item} x{num} not reached")))
}

/// How many of item `id` the bag holds (not worn).
fn held_count(a: &Actor<'_>, id: u32) -> i64 {
    crate::systems::items::held(a)
        .iter()
        .filter(|h| h.item_id == id && !h.worn)
        .map(|h| i64::from(h.num))
        .sum()
}

/// Kills per round while waiting for a real quest drop, and the most kills before giving up.
const DROP_ROUND: u32 = 10;
/// See [`DROP_ROUND`]: the most kills for any drop. The limit per drop is [`drop_kills`].
pub const MAX_DROP_KILLS: u32 = 3000;

/// Kills for a drop of `prob` (out of 3e9 a kill) so that a miss by bad luck happens less than once in a million
/// (review 2026-12-17: a flat 300 missed a 1.5 % drop about 1 run in 90), in whole rounds, at most
/// [`MAX_DROP_KILLS`].
pub fn drop_kills(prob: u32) -> u32 {
    let p = f64::from(prob) / 3e9;
    if p <= 0.0 {
        return MAX_DROP_KILLS;
    }
    if p >= 1.0 {
        return DROP_ROUND;
    }
    let n = ((1e-6_f64).ln() / (1.0 - p).ln()).ceil();
    let rounds = (n / f64::from(DROP_ROUND)).ceil().max(1.0);
    ((rounds * f64::from(DROP_ROUND)) as u32).min(MAX_DROP_KILLS)
}

/// Proves quest drop `d` of item `id` from real kills: kills its monster (spawned at the actor, one-hit) in rounds
/// until the item reaches the bag (upstream `quest/drops.rs`: straight into the killer's bag, only while the quest is
/// at exactly the entry's state; not scaled by the drop rate). Answers `Ok(Ok(kills))`, `Ok(Err(why))` when the runner
/// could not hunt the monster at all (a method problem, not the quest's: the caller notes it and falls back), or a
/// failure when the kills came and the drop did not (the chance and the quest's state in the reason).
fn prove_drop(
    a: &mut Actor<'_>,
    q: u32,
    id: u32,
    d: &flyff_data::quest::QuestItemDef,
) -> Result<Result<u32, String>, Failure> {
    let mover = define_of(a, "MI_", d.mover);
    let item = define_of(a, "II_", id);
    let before = held_count(a, id);
    let mut kills = 0;
    let limit = drop_kills(d.prob);
    while kills < limit {
        if let Err(f) = combat::hunt(a, &mover, DROP_ROUND) {
            return Ok(Err(format!("could not hunt {mover}: {}", f.why)));
        }
        kills += DROP_ROUND;
        a.wait_ticks(1)?;
        if held_count(a, id) > before {
            return Ok(Ok(kills));
        }
    }
    let st = state(a, q)?;
    Err(a.failure(
        "quest.run",
        format!(
            "no real drop of {item} in {kills} kills of {mover} (chance {:.2} % a kill; the drop needs the quest at \
             state {}, it is at {st:?})",
            f64::from(d.prob) / 3e7,
            d.state
        ),
    ))
}

/// Teleports next to a live monster `mover` (the server's search, nearest in the actor's world first) and waits
/// for the world change; `Some(stand-in text)`, or `None` when none lives anywhere (the caller hunts where it is).
fn to_habitat(a: &mut Actor<'_>, mover: u32) -> Result<Option<String>, Failure> {
    let Some(name) = a.host().data().mover(mover).map(|m| m.name.clone()) else {
        return Ok(None);
    };
    let me = a.detail()?;
    let hits = a.find(&name)?;
    let Some(h) = hits
        .iter()
        .filter(|h| h.kind == flyff_game::admin::map::EntityKind::Monster && h.prop == mover)
        .min_by(|x, y| {
            let d = |h: &&flyff_game::admin::queries::world::FindHit| {
                (
                    u8::from(h.world != me.world),
                    (h.x - me.x).hypot(h.z - me.z),
                )
            };
            d(x).partial_cmp(&d(y)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .cloned()
    else {
        return Ok(None);
    };
    // the monster's own height, read before going: `/teleport world x z` puts the actor at a height of its own (y 100
    // at one spot, up to 15 m off the ground at others), while monsters and their drops stand on the ground, and a
    // pick-up is a 3-D arrival (2026-12-17: 3 of 4 failed pick-ups stood within 1 m in x / z, 7-15 m off in y)
    let y = a.inspect_object(h.obj_id).ok().map(|d| d.y);
    gm::line(a, &format!("/teleport {} {} {}", h.world, h.x, h.z))?;
    for _ in 0..60 {
        if a.detail()?.world == h.world {
            break;
        }
        a.tick()?;
    }
    a.wait_ticks(3)?;
    if let Some(y) = y {
        gm::line(a, &format!("/goto {} {y} {}", h.x, h.z))?;
        a.wait_ticks(2)?;
    }
    Ok(Some(format!(
        "teleported to a live {} ({}, {} in world {})",
        define_of(a, "MI_", mover),
        h.x.round(),
        h.z.round(),
        h.world
    )))
}

// ---- where an item comes from (test plan item 8) ----------------------------------------------------------------

/// A source of an item the runner can drive for real, or why none.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A placed penya vendor that a player can open (`MMI_TRADE`) with the item in its stock (the shop sweep proves
    /// the stock is retail's).
    Shop { vendor: String },
    /// The world itself places the item on the ground (a `.rgn` respawn of `OT_ITEM`: quest items lying in a
    /// field, retail `CRespawner`): its world, the respawn's position and its time in seconds.
    /// Every spot: `(world, position, respawn time in seconds)`.
    Ground { spots: Vec<(u32, [f32; 3], u32)> },
    /// A monster the world spawns (not flying) whose drop table has the item: the chance per kill at the actor's
    /// level ([`table_chance`]) and the kills for a miss by luck under one in a million.
    Table { mover: u32, chance: f64, kills: u32 },
    /// No source the runner drives: the item stays on `/ci`, with this reason.
    None(String),
}

/// How far from the actor a drop of its own hunt can lie (the monsters stand at its feet; retail scatters a drop
/// +-1 m around the monster).
const NEAR_DROP_M: f32 = 8.0;

/// How far from its `.rgn` position the world's ground item can lie (VS19's item respawn rectangles are at most a few
/// tens of metres across).
const GROUND_SPOT_M: f32 = 40.0;

/// `OT_ITEM`: a `.rgn` respawn of an item.
const OT_ITEM: u32 = 4;

/// `NULL_ID` in a drop entry's number: one piece, not counted against `Maxitem`.
const NULL_NUMBER: u32 = u32::MAX;

/// The chance that one kill of `m` by a player of `level` drops `item` from the monster's table, written from
/// retail `CMover::DropItem` (`_Common/Mover.cpp:7720-7850`, `__VER 15`) and `CDropItemGenerator::GetAt`
/// (`_Common/Project.cpp:171`):
/// - the item roll first: `xRandom(100) < nProbability * GetItemDropRateFactor` with `nProbability` 100 / 80 / 60 /
///   30 / 10 at a level gap `d = player - monster` of <= 1 / 2 / <= 4 / <= 7 / more (the factor is 1.0 on the clean
///   base; the few movers retail exempts from the gate only make it likelier);
/// - then the entries in table order, each `xRandom(3e9) / fPiece < dwProbability` (piece factor 1.0): a hit of a
///   `DROPTYPE_NORMAL` entry whose `dwNumber != NULL_ID` counts, and the table stops when the count reaches
///   `m_dwMax` (`if( nNumber == m_dwMax ) break;`, tested after every normal hit: with `Maxitem` 0 a NULL_ID hit
///   before any counted one stops it, a counted one never);
/// - so an entry drops with its own chance times the chance that fewer than `Maxitem` counted entries before it hit
///   (an exact distribution over those, independent rolls). Several entries of the item: the best one (a lower
///   bound: never claims more certainty than retail gives).
pub fn table_chance(m: &flyff_data::props::mover::MoverProp, item: u32, level: u32) -> f64 {
    use flyff_data::mover_ex::DropType;
    let d = i64::from(level) - i64::from(m.level);
    let gate = match d {
        i64::MIN..=1 => 1.0,
        2 => 0.8,
        3 | 4 => 0.6,
        5..=7 => 0.3,
        _ => 0.1,
    };
    let table = &m.ex.drops;
    let max = table.max_item as usize;
    // dist[n]: the chance that exactly n counted entries hit so far and the table still runs (n < Maxitem). The stop
    // test runs after EVERY normal hit, a NULL_ID one too (`if( nNumber == m_dwMax ) break;`): with `Maxitem` 0 a
    // NULL_ID hit while nothing counted yet stops the table, a counted hit (n = 1) makes it run to the end (`free`)
    // (review 2026-12-17: the first version let `Maxitem` 0 never stop)
    let mut dist = vec![0.0_f64; max.max(1)];
    dist[0] = 1.0;
    let mut free = 0.0_f64;
    let mut best = 0.0_f64;
    for e in table.items.iter().filter(|e| e.dtype == DropType::Normal) {
        let p = (f64::from(e.probability) / 3e9).min(1.0);
        let reach = dist.iter().sum::<f64>() + free;
        if e.item == item {
            best = best.max(reach * p);
        }
        match (max, e.number == NULL_NUMBER) {
            // NULL_ID, nothing counted: 0 == 0 stops the table
            (0, true) => dist[0] *= 1.0 - p,
            (0, false) => {
                free += dist[0] * p;
                dist[0] *= 1.0 - p;
            }
            // NULL_ID under a Maxitem: n stays below it
            (_, true) => {}
            (_, false) => {
                let mut next = vec![0.0_f64; max];
                for (n, w) in dist.iter().enumerate() {
                    next[n] += w * (1.0 - p);
                    if n + 1 < max {
                        next[n + 1] += w * p;
                    }
                }
                dist = next;
            }
        }
    }
    gate * best
}

/// Kills (in whole rounds of [`DROP_ROUND`]) for an event of chance `p` a kill to be missed by luck less than once
/// in a million; `None` above [`MAX_DROP_KILLS`].
fn kills_for(p: f64) -> Option<u32> {
    if p <= 0.0 {
        return None;
    }
    let n = if p >= 1.0 {
        1.0
    } else {
        ((1e-6_f64).ln() / (1.0 - p).ln()).ceil()
    };
    let k = (n / f64::from(DROP_ROUND)).ceil().max(1.0) * f64::from(DROP_ROUND);
    (k <= f64::from(MAX_DROP_KILLS)).then_some(k as u32)
}

/// Where a player of `level` gets item `id` for real ([`Source`]): first a placed penya vendor that sells it, then
/// a ground item the world places, then the monster whose table gives it the best chance a kill; else the reason, named from the data (a chip shop, a
/// vendor nobody can reach, flying or unspawned monsters, too rare, `DropKind` only, another quest's reward, an
/// event item, or none of these).
pub fn source_of(a: &mut Actor<'_>, id: u32, level: u32) -> Result<Source, Failure> {
    use flyff_common::defs::neuz::MMI_TRADE;
    let data = a.host().data();
    // vendors
    let mut chip = Vec::new();
    let mut unreachable = Vec::new();
    let mut keys: Vec<(String, bool)> = data
        .npcs
        .by_key
        .iter()
        .filter(|(_, d)| {
            d.vendor
                .tabs
                .iter()
                .any(|t| t.stock.iter().any(|s| s.item == id))
        })
        .map(|(k, d)| {
            (
                k.clone(),
                d.vendor.vendor_type == 1 || !d.menus.contains(&MMI_TRADE),
            )
        })
        .collect();
    keys.sort();
    for (key, odd) in &keys {
        let def = data.npc(key);
        if def.is_some_and(|d| d.vendor.vendor_type == 1) {
            chip.push(key.clone());
            continue;
        }
        if *odd || !placed(a, key)? {
            unreachable.push(key.clone());
            continue;
        }
        return Ok(Source::Shop {
            vendor: key.clone(),
        });
    }
    // the world's own ground items (`OT_ITEM` respawns): every spot, tried in turn
    let spots: Vec<(u32, [f32; 3], u32)> = data
        .worlds
        .folders
        .values()
        .filter_map(|f| f.world_ids.first().map(|w| (*w, f)))
        .flat_map(|(w, f)| {
            f.respawns
                .iter()
                .filter(|r| r.obj_type == OT_ITEM && r.index == id)
                .map(move |r| (w, r.pos, r.time_s))
        })
        .collect();
    if !spots.is_empty() {
        return Ok(Source::Ground { spots });
    }
    // monster tables
    let spawned: std::collections::BTreeSet<u32> = data
        .worlds
        .folders
        .values()
        .flat_map(|f| f.respawns.iter())
        .filter(|r| r.obj_type == 5)
        .map(|r| r.index)
        .collect();
    let (mut flying, mut unspawned) = (Vec::new(), Vec::new());
    let mut best: Option<(u32, f64)> = None;
    for (mid, m) in data.movers.iter() {
        if !m
            .ex
            .drops
            .items
            .iter()
            .any(|e| e.item == id && e.dtype == flyff_data::mover_ex::DropType::Normal)
        {
            continue;
        }
        if m.flying != 0 {
            flying.push(mid);
            continue;
        }
        if !spawned.contains(&mid) {
            unspawned.push(mid);
            continue;
        }
        let c = table_chance(m, id, level);
        if c > best.map_or(0.0, |b| b.1) {
            best = Some((mid, c));
        }
    }
    if let Some((mover, chance)) = best {
        return Ok(match kills_for(chance) {
            Some(kills) => Source::Table {
                mover,
                chance,
                kills,
            },
            None => Source::None(format!(
                "drop too rare: best {} at {:.4} % a kill at level {level} (a miss under 1e-6 needs more than {} \
                 kills)",
                define_of(a, "MI_", mover),
                chance * 100.0,
                MAX_DROP_KILLS
            )),
        });
    }
    let names = |a: &Actor<'_>, ids: &[u32]| {
        ids.iter()
            .take(3)
            .map(|m| define_of(a, "MI_", *m))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !chip.is_empty() {
        return Ok(Source::None(format!(
            "chip shop only ({}): bought with Red Chips from the Guild Siege",
            chip.join(", ")
        )));
    }
    if !unreachable.is_empty() {
        return Ok(Source::None(format!(
            "sold only by vendors no player reaches (not placed, or no MMI_TRADE): {}",
            unreachable.join(", ")
        )));
    }
    if !flying.is_empty() {
        return Ok(Source::None(format!(
            "dropped only by flying monsters ({}): a ground player cannot hit them (a flying actor is not built)",
            names(a, &flying)
        )));
    }
    if !unspawned.is_empty() {
        return Ok(Source::None(format!(
            "dropped only by monsters no world spawns ({}): event, dungeon-boss or summoned monsters",
            names(a, &unspawned)
        )));
    }
    let p = data.item(id);
    if let Some(p) = p
        && data.movers.values().any(|m| {
            m.ex.drops.kinds.iter().any(|k| {
                k.ik3 == p.item_kind3
                    && i64::from(p.item_rare) >= i64::from(k.min_uniq)
                    && i64::from(p.item_rare) <= i64::from(k.max_uniq)
            })
        })
    {
        return Ok(Source::None(
            "dropped only at random by kind (DropKind): no table names it".to_owned(),
        ));
    }
    let dropped_for: Vec<String> = data
        .quests
        .quests
        .iter()
        .filter(|(_, o)| o.quest_items.iter().any(|d| d.item == id))
        .map(|(qid, _)| define_of(a, "QUEST_", qid))
        .take(3)
        .collect();
    if !dropped_for.is_empty() {
        return Ok(Source::None(format!(
            "a quest drop of another quest ({}): it drops only while that quest runs; carried over from an \
             earlier quest of the chain, ended by GM here",
            dropped_for.join(", ")
        )));
    }
    let from_quests: Vec<String> = data
        .quests
        .quests
        .iter()
        .filter(|(_, o)| {
            o.end_reward_items.iter().any(|e| e.item == id)
                || o.begin_set_add_items
                    .iter()
                    .any(|e| e.item == id && e.num > 0)
        })
        .map(|(qid, _)| define_of(a, "QUEST_", qid))
        .take(3)
        .collect();
    if !from_quests.is_empty() {
        return Ok(Source::None(format!(
            "another quest gives it ({}): an earlier quest of the chain, ended by GM here",
            from_quests.join(", ")
        )));
    }
    Ok(Source::None(
        "no vendor, drop table or quest gives it in the data (an NPC script, an event or a crafted item?)".to_owned(),
    ))
}

/// Gets `num` of item `id` for quest `q` the way a player would (test plan item 8): what the bag already holds
/// counts (the begin may give it); else from its [`Source`]: a vendor sells all of them (gold by `/gg`), a monster's
/// table drops the first one (the rest by `/ci`, as quest drops). Answers how many the bag gained for real; with
/// no source the reason goes into the verdict's `items_gm` and the caller gives them by `/ci`. A vendor that does
/// not sell what its stock lists, or a table drop that does not come within its kills, fails the run.
fn acquire(
    a: &mut Actor<'_>,
    q: u32,
    p: &QuestProp,
    id: u32,
    num: i32,
    which: &str,
    r: &mut Run,
) -> Result<i64, Failure> {
    let item = define_of(a, "II_", id);
    let held = held_count(a, id);
    if held >= i64::from(num) {
        // credited to the begin only at the end (the begin has run) and only when no begin item of the same id came
        // by `/ci` first (review 2026-12-17)
        if which == "end"
            && p.begin_set_add_items
                .iter()
                .any(|x| x.item == id && x.num > 0)
            && !p.begin_cond_item.iter().any(|x| x.item == id)
        {
            r.items_real
                .push(json!({"item": item, "num": num, "how": "given by the quest's begin", "which": which}));
        } else if r.chain && !a.ext_ref::<GmGiven>().is_some_and(|g| g.0.contains(&id)) {
            r.items_real.push(json!({"item": item, "num": num, "which": which,
                "how": "held: an earlier quest of the chain gave it (no /ci of it on this actor)"}));
        } else if r.chain {
            r.items_gm
                .push(json!({"item": item, "num": num, "which": which,
                "why": "held: came by /ci earlier in the chain"}));
        } else {
            r.items_gm.push(json!({"item": item, "num": num, "which": which,
                "why": "held already: the same item came earlier in this run (a begin item by /ci, or a GM-ended \
                        earlier quest)"}));
        }
        return Ok(i64::from(num));
    }
    let level = a.detail()?.level;
    match source_of(a, id, level)? {
        Source::Shop { vendor } => {
            let got = buy_from(a, &vendor, id, i64::from(num) - held)?;
            r.steps
                .push(format!("{which} item {item}: bought {got} from {vendor}"));
            r.stand_ins
                .push(format!("gold for {item} from {vendor} by /gg"));
            r.items_real.push(
                json!({"item": item, "num": num, "how": "bought", "vendor": vendor, "which": which}),
            );
            Ok(held + got)
        }
        Source::Ground { spots } => {
            // every spot in turn: one that never shows its item is a failure only when none does
            let mut tried = Vec::new();
            let mut got = None;
            for &(world, pos, time_s) in &spots {
                match pick_from_ground(a, id, world, pos, time_s)? {
                    Ok(unpicked) => {
                        got = Some((world, pos, unpicked));
                        break;
                    }
                    Err(why) => tried.push(why),
                }
            }
            let Some((world, pos, unpicked)) = got else {
                return Err(a.failure("quest.run", tried.join("; ")));
            };
            let have = held_count(a, id);
            r.stand_ins.push(format!(
                "to the {item} ground spot by /teleport + /goto (world {world}, {:.0}, {:.0})",
                pos[0], pos[2]
            ));
            r.steps.push(format!(
                "{which} item {item}: the world's own ground item{}",
                unpicked
                    .as_ref()
                    .map(|w| format!("; {w}"))
                    .unwrap_or_default()
            ));
            r.items_real.push(json!({"item": item, "num": num, "how": "ground item of the world",
                "world": world, "which": which, "picked_up": unpicked.is_none(), "unpicked": unpicked}));
            Ok(have)
        }
        Source::Table {
            mover,
            chance,
            kills: _,
        } => {
            let mname = define_of(a, "MI_", mover);
            // where the actor stands first (at an NPC, height right; the monster sweep hunts every monster in one
            // spot): a teleport into the monster's field can leave the actor at a wrong height, where swings never
            // land (2026-12-17: 7 hunts in dungeon worlds). The field only when the hunt here fails
            let mut res = prove_table_drop(a, q, id, mover)?;
            if let Err(why) = &res {
                r.steps.push(format!(
                    "{which} item {item}: no hunt where the actor stands: {why}"
                ));
                if let Some(went) = to_habitat(a, mover)? {
                    r.stand_ins.push(went);
                    res = prove_table_drop(a, q, id, mover)?;
                }
            }
            match res {
                Ok(proof) => {
                    let have = held_count(a, id);
                    r.stand_ins
                        .push(format!("onto the {item} drop by /goto before the pick-up"));
                    r.steps.push(format!(
                        "{which} item {item}: first table drop after {} kills of {mname} ({:.2} % a kill){}",
                        proof.kills,
                        chance * 100.0,
                        proof
                            .unpicked
                            .as_ref()
                            .map(|w| format!("; {w}"))
                            .unwrap_or_default()
                    ));
                    r.items_real
                        .push(json!({"item": item, "num": num, "how": "table drop",
                        "monster": mname, "kills": proof.kills, "chance": chance, "which": which,
                        "picked_up": proof.unpicked.is_none(), "unpicked": proof.unpicked}));
                    Ok(have)
                }
                Err(why) => {
                    r.items_gm
                        .push(json!({"item": item, "num": num, "which": which,
                        "why": format!("could not hunt {mname}: {why}")}));
                    Ok(held)
                }
            }
        }
        Source::None(why) => {
            r.items_gm
                .push(json!({"item": item, "num": num, "which": which, "why": why}));
            Ok(held)
        }
    }
}

/// Buys `n` of item `id` from vendor `key` (walks there, opens the shop, a stack at a time; gold granted first).
fn buy_from(a: &mut Actor<'_>, key: &str, id: u32, n: i64) -> Result<i64, Failure> {
    let item = define_of(a, "II_", id);
    let (cost, pack) = a.host().data().item(id).map_or((0, 1), |p| {
        (i64::from(p.cost), i64::from(p.pack_max.max(1)))
    });
    let npc = travel::npc_of(&travel::to_npc(a, key)?);
    crate::systems::shop::open(a, npc)?;
    if !crate::systems::shop::wares(a)
        .iter()
        .any(|w| w.item_id == id)
    {
        return Err(a.failure(
            "quest.run",
            format!("{key}'s stock lists {item} but its shop window has none"),
        ));
    }
    let need = (cost.max(1) * n * 2 + 1000).min(i64::from(i32::MAX) / 2);
    gm::line(a, &format!("/gg {need}"))?;
    let start = held_count(a, id);
    for _ in 0..50 {
        let have = held_count(a, id) - start;
        if have >= n {
            break;
        }
        let k = i32::try_from((n - have).min(pack)).unwrap_or(1);
        crate::systems::shop::buy(a, id, k).map_err(|f| {
            a.failure(
                "quest.run",
                format!("buying {k} {item} from {key}: {}", f.why),
            )
        })?;
        if held_count(a, id) - start == have {
            return Err(a.failure(
                "quest.run",
                format!("buying {k} {item} from {key} gave nothing"),
            ));
        }
    }
    let _ = crate::systems::shop::close(a);
    Ok(held_count(a, id) - start)
}

/// Goes to the spot where the world places item `id` (a `.rgn` `OT_ITEM` respawn in `world` at `pos`), waits for it
/// to respawn when it is not lying there (respawns are counted per pass: [`Actor::fast_forward`], up to three of
/// its `time_s`), stands on it and picks it up. `Ok(None)` picked up; `Ok(Some(why))` seen but the pick-up missed
/// (the height rule of [`prove_table_drop`]); `Err(why)` when it never shows at this spot. Only an item without an
/// owner counts (a respawned item has none; a monster's drop left nearby by an earlier hunt has its killer).
fn pick_from_ground(
    a: &mut Actor<'_>,
    id: u32,
    world: u32,
    pos: [f32; 3],
    time_s: u32,
) -> Result<Result<Option<String>, String>, Failure> {
    use flyff_proto::pb::server_msg::Msg;
    let item = define_of(a, "II_", id);
    let mark = a.log.len();
    gm::line(a, &format!("/teleport {world} {} {}", pos[0], pos[2]))?;
    for _ in 0..60 {
        if a.detail()?.world == world {
            break;
        }
        a.tick()?;
    }
    gm::line(a, &format!("/goto {} {} {}", pos[0], pos[1], pos[2]))?;
    a.wait_ticks(3)?;
    // a respawn puts it inside the respawn's rectangle: the in-view ones of this id, nearest first, without an owner
    let candidates = |a: &Actor<'_>, from: usize| -> Vec<(u32, [f32; 3])> {
        let mut v: Vec<(u32, [f32; 3])> = a.log[from..]
            .iter()
            .filter_map(|e| match &e.msg {
                Msg::SpawnItem(s) if s.item.as_ref().is_some_and(|it| it.item_id == id) => {
                    let p = s.obj.as_ref().and_then(|o| o.pos.as_ref())?;
                    Some((e.obj_id, [p.x, p.y, p.z]))
                }
                _ => None,
            })
            .filter(|(g, _)| a.in_view.contains(g))
            // near its respawn spot (the respawn's rectangle is a few metres): an ownerless drop elsewhere in view is
            // not the world's item (tier-1 review, 2026-12-17)
            .filter(|(_, p)| (p[0] - pos[0]).hypot(p[2] - pos[2]) < GROUND_SPOT_M)
            .collect();
        let d = |p: [f32; 3]| (p[0] - pos[0]).hypot(p[2] - pos[2]);
        v.sort_by(|x, y| {
            d(x.1)
                .partial_cmp(&d(y.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        v.dedup_by_key(|x| x.0);
        v
    };
    let mut waited = 0;
    let wait_max = time_s.max(1) * 15 * 3;
    let found = loop {
        let mut hit = None;
        for (g, p) in candidates(a, mark) {
            if a.inspect_object(g).is_ok_and(|o| o.owner == 0) {
                hit = Some((g, p));
                break;
            }
        }
        if hit.is_some() || waited >= wait_max {
            break hit;
        }
        a.fast_forward(150)?;
        waited += 150;
    };
    let Some((g, [x, y, z])) = found else {
        return Ok(Err(format!(
            "{item}: the world's ground item never showed at ({:.0}, {:.0}) in world {world} ({waited} ticks, \
             respawn time {time_s} s)",
            pos[0], pos[2]
        )));
    };
    let before = held_count(a, id);
    gm::line(a, &format!("/goto {x} {y} {z}"))?;
    a.wait_ticks(2)?;
    Ok(Ok(match crate::systems::items::pick_up(a, g) {
        Ok(_) if held_count(a, id) > before => None,
        Ok(_) => Some("the pick-up settled but the bag did not grow".to_owned()),
        Err(f) => {
            let h = crate::systems::movement::position(a)?[1];
            Some(format!(
                "pick-up missed: the item lies at height {y:.1}, the actor's walk at {h:.1} ({})",
                f.why.lines().next().unwrap_or("")
            ))
        }
    }))
}

/// A table drop proven by [`prove_table_drop`].
struct TableProof {
    /// Kills until the first drop.
    kills: u32,
    /// `None`: picked up into the bag; else why the pick-up could not reach it (the bag then gets it by `/ci`).
    unpicked: Option<String>,
}

/// Kills `mover` (spawned at the actor, one-hit) in rounds until a ground item of `id` appears at the actor's feet
/// with the actor as its owner (retail gives a monster's drop to its killer: `m_idOwn`): that ground item is the
/// proof. Then the actor stands on it (`/goto`) and picks it up. `Ok(Ok(proof))`; `Ok(Err(why))` when the monster
/// could not be hunted (a method problem: the caller falls back to `/ci`); a failure when `kills` kills (a miss by
/// luck under 1e-6 at `chance` a kill) brought none.
///
/// The pick-up can miss for a harness reason: a server-driven walk sets the actor's height from the terrain, while
/// a drop on an object's floor (a bridge, a deck) lies above it, and the pick-up is a 3-D arrival (2026-12-17: 3-15 m
/// apart in 7 of 305 quests; a real client sends its own height). That piece then comes by `/ci`, the reason kept.
fn prove_table_drop(
    a: &mut Actor<'_>,
    q: u32,
    id: u32,
    mover_id: u32,
) -> Result<Result<TableProof, String>, Failure> {
    use flyff_proto::pb::server_msg::Msg;
    let item = define_of(a, "II_", id);
    let mover = define_of(a, "MI_", mover_id);
    let mover = mover.as_str();
    let me = a.obj_id;
    let data = a.host().data();
    let Some(m) = data.mover(mover_id) else {
        return Ok(Err(format!("{mover} not in propMover")));
    };
    // retail leaves a `RANK_SUPER` monster's drop without an owner (`bJJim = FALSE`: anyone may take it)
    let ownerless_ok = m.class == a.define("RANK_SUPER")?;
    let mut done = 0;
    // the chance that every kill so far missed, each round at the actor's level THEN: kills give EXP, and a level-up
    // can cross a gate step (review 2026-12-17: one chance from the start overstated later rounds)
    let mut miss = 1.0_f64;
    let mut seen = std::collections::BTreeSet::new();
    while miss >= 1e-6 {
        if done >= MAX_DROP_KILLS {
            return Ok(Err(format!(
                "drop too rare: {done} kills of {mover} left a miss chance of {miss:.1e} (the level rose)"
            )));
        }
        let level = a.detail()?.level;
        let p = table_chance(m, id, level);
        // objects already in view are not this round's drops (an earlier hunt's leftovers, review 2026-12-17)
        let in_view_before = a.in_view.clone();
        let mark = a.log.len();
        if let Err(f) = combat::hunt(a, mover, DROP_ROUND) {
            return Ok(Err(f.why));
        }
        done += DROP_ROUND;
        miss *= (1.0 - p).powi(DROP_ROUND as i32);
        a.wait_ticks(2)?;
        // only what dropped at the actor's feet (the hunt's monsters stand there): a ground item of the same kind
        // that an earlier actor's hunt left in this field also arrives as `SpawnItem` when it comes into view
        let at = crate::systems::movement::position(a)?;
        let grounds: Vec<(u32, [f32; 3])> = a.log[mark..]
            .iter()
            .filter_map(|e| match &e.msg {
                Msg::SpawnItem(s) if s.item.as_ref().is_some_and(|it| it.item_id == id) => {
                    let p = s.obj.as_ref().and_then(|o| o.pos.as_ref())?;
                    ((p.x - at[0]).hypot(p.z - at[2]) < NEAR_DROP_M)
                        .then_some((e.obj_id, [p.x, p.y, p.z]))
                }
                _ => None,
            })
            .filter(|(g, _)| !in_view_before.contains(g) && seen.insert(*g))
            .collect();
        for (g, [x, y, z]) in grounds {
            // ours: the owner is the killer (an earlier hunt's leftovers belong to another actor); an object gone
            // meanwhile is skipped
            let Ok(owner) = a.inspect_object(g).map(|o| o.owner) else {
                continue;
            };
            if owner != me && !(ownerless_ok && owner == 0) {
                continue;
            }
            let before = held_count(a, id);
            gm::line(a, &format!("/goto {x} {y} {z}"))?;
            a.wait_ticks(2)?;
            let unpicked = match crate::systems::items::pick_up(a, g) {
                Ok(_) if held_count(a, id) > before => None,
                Ok(_) => Some("the pick-up settled but the bag did not grow".to_owned()),
                Err(f) => {
                    let h = crate::systems::movement::position(a)?[1];
                    Some(format!(
                        "pick-up missed: the drop lies at height {y:.1}, the actor's walk at {h:.1} ({})",
                        f.why.lines().next().unwrap_or("")
                    ))
                }
            };
            return Ok(Ok(TableProof {
                kills: done,
                unpicked,
            }));
        }
    }
    let st = state(a, q)?;
    let level = a.detail()?.level;
    Err(a.failure(
        "quest.run",
        format!(
            "no table drop of {item} in {done} kills of {mover} (retail: missing all of them by luck {miss:.1e}; \
             now level {level}, {:.3} % a kill; quest state {st:?})",
            table_chance(m, id, level) * 100.0
        ),
    ))
}

/// How a run gets what the quest needs beyond setup: [`Default`] is the fast sweep (end items by `/ci`).
#[derive(Clone, Copy, Debug, Default)]
pub struct RunOptions {
    /// Quest drops proven from real kills (the first one; the rest by `/ci`): the `quest-items` mode.
    pub real_drops: bool,
    /// One quest of a CHAIN on one character (test plan item 9): nothing is set up for the begin. The level, the
    /// job, the earlier quests and the begin items must already be what the begin asks for (the chain's earlier
    /// quests gave them); a gap fails the run as "chain: ...". `/ok` and `/ud` stay (the fight is not under test).
    /// The EXP condition (master / hero) is the chain's to reach, so it is not a skip here.
    pub chain: bool,
}

/// A define's name for id `id` with `prefix` (`MI_`, `II_`, `QUEST_`), or the number.
fn define_of(a: &Actor<'_>, prefix: &str, id: u32) -> String {
    i32::try_from(id)
        .ok()
        .and_then(|v| {
            a.host()
                .data()
                .defines
                .name_of(prefix, v)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| id.to_string())
}

/// Plays quest `q` on actor `a` (a fresh actor is best: its level, job and book are set up here) and answers the
/// verdict. Never a `Failure`: a broken step is a `fail` verdict that says which step and why.
pub fn run(a: &mut Actor<'_>, q: u32) -> Value {
    run_with(a, q, RunOptions::default())
}

/// [`run`] with options (`RunOptions::real_drops`: quest drops from real kills).
pub fn run_with(a: &mut Actor<'_>, q: u32, opts: RunOptions) -> Value {
    let t0 = Instant::now();
    let tick0 = a.now();
    let mut r = Run {
        chain: opts.chain,
        ..Run::default()
    };
    let res = run_inner(a, q, &mut r, opts);
    let data = a.host().data();
    let title = data
        .quests
        .quests
        .get(q)
        .map(|p| p.title.clone())
        .unwrap_or_default();
    let (verdict, reason) = match res {
        Ok(None) if r.gm_items => ("pass-with-gm", None),
        Ok(None) => ("pass", None),
        Ok(Some(skip)) => ("skipped", Some(skip)),
        Err(f) => ("fail", Some(f.to_string())),
    };
    let mut v = json!({
        "quest": q,
        "define": define_of(a, "QUEST_", q),
        "title": title,
        "verdict": verdict,
        "stand_ins": r.stand_ins,
        "steps": r.steps,
        "drops_proven": r.drops_proven,
        "drops_unproven": r.drops_unproven,
        "items_real": r.items_real,
        "items_gm": r.items_gm,
        "rewards": r.rewards,
        "ticks": a.now().saturating_sub(tick0),
        "ms": t0.elapsed().as_millis(),
    });
    if let Some(why) = reason {
        v["reason"] = json!(why);
    }
    v
}

/// The run's steps; `Ok(Some(reason))` = skipped, `Err` = failed.
fn run_inner(
    a: &mut Actor<'_>,
    q: u32,
    r: &mut Run,
    opts: RunOptions,
) -> Result<Option<String>, Failure> {
    let data = a.host().data();
    let Some(p) = data.quests.quests.get(q).cloned() else {
        return Ok(Some(format!("no quest {q} in the data")));
    };
    // a chain reaches the master / hero EXP condition itself (the chain test): only that reason is lifted, every
    // other one still skips (`unsupported` answers the first reason only: test without the EXP condition)
    let check = if opts.chain {
        let mut c = p.clone();
        c.end_cond_exp_percent_min = 0;
        c.end_cond_exp_percent_max = 0;
        c
    } else {
        p.clone()
    };
    if let Some(why) = unsupported(&check) {
        return Ok(Some(why.to_owned()));
    }
    let givers = givers(a, q);
    if givers.is_empty() {
        return Err(a.failure("quest.run", "no NPC gives it (quest_src)".to_owned()));
    }

    if opts.chain {
        chain_begin_state(a, &p)?;
        gm::line(a, "/ok")?;
        r.stand_ins.push("/ok one-hit kills".to_owned());
        gm::line(a, "/ud")?;
        r.stand_ins.push("/ud undying".to_owned());
    } else {
        setup(a, q, &p, r, opts)?;
    }
    begin_and_end(a, q, &p, r, opts, &givers)
}

/// A chain's quest begins on the state the earlier quests left (`RunOptions::chain`): the begin's level range and
/// job, the earlier quests in their wanted state, the begin items held. Fails with what is missing, nothing set up.
fn chain_begin_state(a: &mut Actor<'_>, p: &QuestProp) -> Result<(), Failure> {
    let d = a.detail()?;
    let mut gaps = Vec::new();
    // retail `__IsBeginQuestCondition` ("레벨"): `LevelMin == 0 || (level >= min && level <= max)`
    let (lo, hi) = (
        u32::from(p.begin_cond_level_min),
        u32::from(p.begin_cond_level_max),
    );
    if lo != 0 && (d.level < lo || d.level > hi) {
        gaps.push(format!("level {} outside the begin's {lo}..={hi}", d.level));
    }
    if !p.begin_cond_job.is_empty() && !p.begin_cond_job.iter().any(|j| *j as u32 == d.job) {
        gaps.push(format!(
            "job {} not among the begin's {:?}",
            d.job, p.begin_cond_job
        ));
    }
    // the earlier quests by the condition's type (upstream `quest/predicates.rs` B1, retail's): 0 in the book
    // (running or done), 1 done, 2 running and not done
    let kind = p.begin_cond_previous_quest_type;
    for prev in p.begin_cond_previous_quest.iter().filter(|x| **x != 0) {
        let prev = u32::from(*prev);
        let st = d.quests.iter().find(|x| x.quest == prev).map(|x| x.state);
        let (ok, want) = match kind {
            1 => (st == Some(QS_END), "done"),
            2 => (st.is_some_and(|s| s != QS_END), "running"),
            0 => (st.is_some(), "in the book"),
            _ => (false, "of a known condition type"),
        };
        if !ok {
            gaps.push(format!(
                "earlier quest {} not {want} (state {st:?}, condition type {kind})",
                define_of(a, "QUEST_", prev)
            ));
        }
    }
    for it in p
        .begin_cond_item
        .iter()
        .filter(|i| i.item != 0 && i.num > 0)
    {
        let have = held_count(a, it.item);
        if have < i64::from(it.num) {
            gaps.push(format!(
                "begin item {} x{} not held ({have})",
                define_of(a, "II_", it.item),
                it.num
            ));
        }
    }
    if gaps.is_empty() {
        Ok(())
    } else {
        Err(a.failure("quest.run", format!("chain: {}", gaps.join("; "))))
    }
}

/// The setup of a quest on its own (not a chain): level and job by `/lv`, earlier quests by GM, begin items.
fn setup(
    a: &mut Actor<'_>,
    q: u32,
    p: &QuestProp,
    r: &mut Run,
    opts: RunOptions,
) -> Result<(), Failure> {
    let p = p.clone();
    // setup: level and job, earlier quests, items the begin needs
    let Some((lv, job, level)) = setup_line(a, &p) else {
        return Err(a.failure(
            "quest.run",
            format!(
                "no allowed job reaches level {} ({:?})",
                p.begin_cond_level_min, p.begin_cond_job
            ),
        ));
    };
    gm::line(a, &lv)?;
    // `/lv` refuses with a text line only (NotExpert ...): check it took
    let d = a.detail()?;
    if d.level != level || usize::try_from(d.job).ok() != Some(job) {
        return Err(a.failure(
            "quest.run",
            format!("setup: {lv} gave level {} job {}", d.level, d.job),
        ));
    }
    r.stand_ins.push(lv);
    // one-hit kills: the kills still count on the server; the fight is not under test
    gm::line(a, "/ok")?;
    r.stand_ins.push("/ok one-hit kills".to_owned());
    // undying: a hunt in a monster's own field stands among live aggressive monsters (a dead actor's swings never
    // land); `/ud` sets MATCHLESS (no toggle)
    gm::line(a, "/ud")?;
    r.stand_ins.push("/ud undying".to_owned());
    // earlier quests by the condition's type (upstream `quest/predicates.rs` B1, retail's): 0 active or completed,
    // 1 completed (and not active), 2 active and NOT completed (a scenario's sub-quests need their head running)
    let must_end = p.begin_cond_previous_quest_type == 1;
    for prev in p.begin_cond_previous_quest.iter().filter(|x| **x != 0) {
        let prev = u32::from(*prev);
        gm::line(a, &format!("/bq {prev}"))?;
        if must_end {
            gm::line(a, &format!("/eq {prev}"))?;
        }
        let st = state(a, prev)?;
        let ok = if must_end {
            st == Some(QS_END)
        } else {
            st.is_some_and(|s| s != QS_END)
        };
        if !ok {
            return Err(a.failure(
                "quest.run",
                format!(
                    "earlier quest {prev} not {} by GM (state {st:?})",
                    if must_end { "ended" } else { "begun" }
                ),
            ));
        }
        r.stand_ins.push(format!(
            "earlier quest {prev} {} by GM",
            if must_end { "ended" } else { "begun" }
        ));
    }
    for it in p
        .begin_cond_item
        .iter()
        .filter(|i| i.item != 0 && i.num > 0)
    {
        let item = define_of(a, "II_", it.item);
        let got = if opts.real_drops {
            acquire(a, q, &p, it.item, it.num, "begin", r)?
        } else {
            0
        };
        let rest = i64::from(it.num) - got;
        if rest > 0 {
            give(a, it.item, i32::try_from(rest).unwrap_or(i32::MAX))?;
            r.stand_ins
                .push(format!("begin item {item} x{rest} by /ci"));
            r.gm_items = true;
        }
    }
    Ok(())
}

/// The giver, the end conditions the runner does, the ender, and the reward check.
fn begin_and_end(
    a: &mut Actor<'_>,
    q: u32,
    p: &QuestProp,
    r: &mut Run,
    opts: RunOptions,
    givers: &[String],
) -> Result<Option<String>, Failure> {
    let p = p.clone();
    // the giver: the first placed one that offers it
    let mut begun = false;
    let mut last_err = None;
    for key in givers {
        let npc = match travel::to_npc(a, key) {
            Ok(rep) => travel::npc_of(&rep),
            Err(f) => {
                last_err = Some(f);
                continue;
            }
        };
        r.steps.push(format!("giver {key}"));
        match npc::quest(a, npc, q, |s| s.is_some()) {
            Ok(rep) => {
                r.steps.push(format!("begun: {}", rep.settled.data["path"]));
                begun = true;
                break;
            }
            Err(f) => last_err = Some(f),
        }
    }
    if !begun {
        return Err(
            last_err.unwrap_or_else(|| a.failure("quest.run", "no giver reached".to_owned()))
        );
    }

    // the end conditions the runner does
    for k in p
        .end_cond_kill_npc
        .iter()
        .filter(|k| k.mover != 0 && k.num > 0)
    {
        let mover = define_of(a, "MI_", k.mover);
        let n = u32::try_from(k.num).unwrap_or(0);
        // `/cn` spawns at most 100 at once: rounds
        let mut left = n;
        let mut ticks = 0;
        while left > 0 {
            let round = left.min(SPAWN_ROUND);
            ticks += combat::hunt(a, &mover, round)?.settled.ticks;
            left -= round;
        }
        r.steps.push(format!("killed {n} {mover} in {ticks} ticks"));
        r.stand_ins
            .push(format!("{n} {mover} spawned at the actor by /cn"));
    }
    for it in p.end_cond_item.iter().filter(|i| i.item != 0 && i.num > 0) {
        let item = define_of(a, "II_", it.item);
        let drops: Vec<_> = p
            .quest_items
            .iter()
            .filter(|d| d.item == it.item)
            .copied()
            .collect();
        let drop = drops.first().copied();
        let mut have = 0;
        if opts.real_drops && drops.is_empty() {
            // not a quest drop: a vendor or a monster's table (test plan item 8)
            have = acquire(a, q, &p, it.item, it.num, "end", r)?;
        }
        if opts.real_drops && !drops.is_empty() {
            // where its monster lives, as a player would hunt it (the giver's spot may be a peace zone, or a
            // place `/cn` does not spawn): the first of the drop's monsters that lives somewhere
            let mut chosen = drops[0];
            for d in &drops {
                if let Some(went) = to_habitat(a, d.mover)? {
                    r.stand_ins.push(went);
                    chosen = *d;
                    break;
                }
            }
            let mover = define_of(a, "MI_", chosen.mover);
            match prove_drop(a, q, it.item, &chosen)? {
                Ok(kills) => {
                    have = held_count(a, it.item);
                    r.steps.push(format!(
                        "{item}: first real drop after {kills} kills of {mover} ({have} held)"
                    ));
                    r.drops_proven.push(
                        json!({"item": item, "monster": mover, "kills": kills, "held": have}),
                    );
                }
                Err(why) => {
                    r.steps
                        .push(format!("{item}: drop not provable here: {why}"));
                    r.drops_unproven
                        .push(json!({"item": item, "monster": mover, "why": why}));
                }
            }
        }
        let rest = i64::from(it.num) - have;
        if rest > 0 {
            give(a, it.item, i32::try_from(rest).unwrap_or(i32::MAX))?;
            r.stand_ins.push(format!(
                "end item {item} x{rest} by /ci{}",
                match (&drop, opts.real_drops, have > 0) {
                    (Some(_), true, true) => " (the rest, after a real drop)",
                    (Some(_), true, false) => " (a quest drop: its monster could not be hunted)",
                    (Some(_), false, _) => " (a quest drop: no real drop proven)",
                    (None, true, true) => " (the rest, after a real one)",
                    (None, _, _) => "",
                }
            ));
            r.gm_items = true;
        }
    }
    if let Some(patrol) = &p.end_cond_patrol {
        let [l, t, rgt, b] = patrol.rect;
        let (x, z) = ((l + rgt) / 2, (t + b) / 2);
        gm::line(a, &format!("/teleport {} {x} {z}", patrol.world))?;
        // a world change takes more than a tick: wait until the server has the actor there, then a few ticks for
        // the patrol check
        let want = patrol.world;
        for _ in 0..60 {
            if a.detail()?.world == want {
                break;
            }
            a.tick()?;
        }
        a.wait_ticks(5)?;
        r.stand_ins
            .push(format!("patrol zone by teleport ({x}, {z})"));
    }

    // the ender
    let ender = p.end_character.to_ascii_lowercase();
    let npc = travel::npc_of(&travel::to_npc(a, &ender)?);
    r.steps.push(format!("ender {ender}"));
    let repeat = p.repeat;
    let before = Before::take(a)?;
    // a repeat quest leaves the book when it ends: that is its completion here
    let rep = match npc::quest(a, npc, q, |s| s == Some(QS_END) || (repeat && s.is_none())) {
        Ok(rep) => rep,
        Err(f) => {
            // the end needs the quest in its end state (E10, `end_state_ok`): say where it stands
            let now = state(a, q)?;
            let need = match p.end_cond_state {
                0 => p.last_defined_state(),
                s => s,
            };
            return Err(a.failure(
                "quest.run",
                format!(
                    "the ender did not complete it: quest state {now:?}, the end needs state {need}{}; {}",
                    if p.end_cond_state != 0 {
                        " (SetEndCondState: something before the ender must set it)"
                    } else {
                        ""
                    },
                    f.why
                ),
            ));
        }
    };
    r.steps.push(format!(
        "ended: {}{}",
        rep.settled.data["path"],
        if repeat {
            " (a repeat quest: completion seen as its removal from the book)"
        } else {
            ""
        }
    ));
    // what the end paid: the data's rewards and removals against the server's diff of the ender's dialog
    let c = check_rewards(a, &p, &before)?;
    // an extra (a change the quest table does not explain: an item, gold, EXP, skill points, a job change outside a
    // chain end) fails too: none happens on VS19 (2026-12-17), so a new one is a server change to look at
    let bad: Vec<String> = c.mismatches.iter().chain(&c.extras).cloned().collect();
    r.rewards = c.to_json();
    if !bad.is_empty() {
        return Err(a.failure("quest.run", format!("rewards: {}", bad.join("; "))));
    }
    Ok(None)
}

// ---- the rewards ------------------------------------------------------------------------------------------------

/// The actor just before the ender's dialog: what the reward rules read (sex, job, items owned) and the EXACT EXP
/// (`stats::progress`; the admin detail has only a permille).
struct Before {
    prog: stats::Progress,
    job: i32,
    items: BTreeMap<u32, i64>,
    gold: i64,
    /// The quests in the book (a removal is checked only for a quest that was there).
    quests: Vec<u32>,
}

impl Before {
    fn take(a: &mut Actor<'_>) -> Result<Before, Failure> {
        let s = a.snapshot()?;
        let gold = s
            .values()
            .iter()
            .find(|(k, _)| *k == "gold")
            .map_or(0, |(_, v)| *v);
        Ok(Before {
            prog: stats::progress(a),
            job: i32::try_from(s.detail.job).unwrap_or(-1),
            items: s.items(),
            gold,
            quests: s.detail.quests.iter().map(|x| x.quest).collect(),
        })
    }
}

/// The reward check of one end ([`check_rewards`]).
#[derive(Default)]
struct RewardCheck {
    /// What was checked and matched (one line each).
    checked: Vec<String>,
    /// What the data asks for and the end did not do (the run fails).
    mismatches: Vec<String>,
    /// What the data asks for and the runner cannot see here (with why).
    unchecked: Vec<String>,
    /// Changes the quest table does not explain (the NPC script's own: a job change, script items): sorted by hand.
    extras: Vec<String>,
}

impl RewardCheck {
    fn to_json(&self) -> Value {
        json!({
            "checked": self.checked,
            "mismatches": self.mismatches,
            "unchecked": self.unchecked,
            "extras": self.extras,
        })
    }
}

/// The total EXP of `level` + `exp` (the levels below summed from `expCharacter`: `next_exp(l)` is row `l + 1`).
pub fn total_exp(data: &flyff_data::GameData, level: u32, exp: i64) -> i64 {
    (1..level)
        .map(|l| data.exp.character.get(l as usize + 1).map_or(0, |r| r.exp1))
        .sum::<i64>()
        + exp
}

/// `(level, exp)` after retail `CMover::AddExperience(n, .., bMultiPly = FALSE)` (`_Common/MoverParam.cpp`,
/// `__VER 15`; a quest reward: no factor, no angel buff on a runner's actor), step by step as the C++:
/// - a master or hero gets half, at EVERY call: the level-up's recursive call halves the overflow again;
/// - at the job's cap (a Vagrant at 15, a first job at 60) the EXP inside the level is reset to 0 and nothing is
///   gained (`m_nExp1 = 0; return TRUE`), so a grant that crosses the cap loses its overflow;
/// - a second job / master past 120, a hero past 129: the level is clamped and EXP stops one short of the next level;
/// - a level-up keeps the overflow (`nExptmp`) and grants it again through the recursive call.
pub fn retail_add_exp(
    data: &flyff_data::GameData,
    job_type: u32,
    level: u32,
    exp: i64,
    n: i64,
) -> (u32, i64) {
    use flyff_common::defs::job::{
        JTYPE_BASE, JTYPE_EXPERT, JTYPE_HERO, JTYPE_MASTER, JTYPE_PRO, MAX_EXP_LEVEL,
        MAX_JOB_LEVEL, MAX_LEGEND_LEVEL, MAX_LEVEL,
    };
    let need = |l: u32| {
        data.exp
            .character
            .get(l as usize)
            .map_or(i64::MAX, |r| r.exp1)
    };
    let legend = job_type == JTYPE_MASTER || job_type == JTYPE_HERO;
    let hero = job_type == JTYPE_HERO;
    let (mut level, mut exp, mut n) = (level, exp, n);
    // the recursion as a loop (each pass is one call; at most one level per pass)
    for _ in 0..1000 {
        if n <= 0 {
            break;
        }
        if legend {
            n /= 2;
        }
        if (job_type == JTYPE_BASE && level >= MAX_JOB_LEVEL)
            || (job_type == JTYPE_EXPERT && level >= MAX_JOB_LEVEL + MAX_EXP_LEVEL)
        {
            return (level, 0);
        }
        if (job_type == JTYPE_PRO || job_type == JTYPE_MASTER) && level > MAX_LEVEL {
            return (MAX_LEVEL, exp);
        }
        if hero && level > MAX_LEGEND_LEVEL {
            return (MAX_LEGEND_LEVEL, exp);
        }
        let next = level + 1;
        exp += n;
        if exp < need(next) {
            return (level, exp);
        }
        if hero && next > MAX_LEGEND_LEVEL {
            return (MAX_LEGEND_LEVEL, need(next) - 1);
        }
        if !hero && next > MAX_LEVEL {
            return (MAX_LEVEL, need(next) - 1);
        }
        let over = exp - need(next);
        exp = 0;
        level = next;
        if (job_type == JTYPE_BASE && level > MAX_JOB_LEVEL)
            || (job_type == JTYPE_EXPERT && level > MAX_JOB_LEVEL + MAX_EXP_LEVEL)
        {
            // `bLevelUp = FALSE`: the level is set back and the overflow dropped
            return (level - 1, 0);
        }
        if (job_type == JTYPE_PRO || job_type == JTYPE_MASTER) && level > MAX_LEVEL {
            return (MAX_LEVEL, need(next) - 1);
        }
        if hero && level > MAX_LEGEND_LEVEL {
            return (MAX_LEGEND_LEVEL, need(next) - 1);
        }
        n = over;
    }
    (level, exp)
}

/// The skill points retail `CMover::AddSkillPoint(n)` (`_Common/Mover.cpp:9201`, `__VER 15`) grants a player of
/// `job` who was granted `skill_level` (`m_nSkillLevel`) so far: the total ever granted is capped at the job's
/// maximum (`nMaxPoint = 1280; // 최대인 JOB_ELEMENTOR 꺼로 설정함`, and for a pro (`IsPro()`): Knight / Blade 870,
/// Jester / Ranger 910, Ringmaster 902, Billposter / Psykeeper 950); `if( m_nSkillLevel >= nMaxPoint ) return;`,
/// else at most what is left.
pub fn retail_add_skill_point(
    data: &flyff_data::GameData,
    job: i32,
    skill_level: i32,
    n: i32,
) -> i32 {
    use flyff_common::defs::job::JTYPE_PRO;
    let pro = data
        .jobs
        .info
        .get(usize::try_from(job).unwrap_or(usize::MAX))
        .and_then(Option::as_ref)
        .is_some_and(|j| j.job_type == JTYPE_PRO);
    let max = if pro {
        match job {
            6 | 7 => 870,   // JOB_KNIGHT, JOB_BLADE
            8 | 9 => 910,   // JOB_JESTER, JOB_RANGER
            10 => 902,      // JOB_RINGMASTER
            11 | 12 => 950, // JOB_BILLPOSTER, JOB_PSYCHIKEEPER
            _ => 1280,
        }
    } else {
        1280
    };
    if skill_level >= max {
        return 0;
    }
    n.min(max - skill_level)
}

/// Whether a reward entry applies: retail `__EndQuest` (`_Common/ScriptHelper.cpp:259-292`, written from the C++,
/// not from upstream's `quest/effects.rs`): the sex is -1 or the player's; type 0 = a job (-1 any), type 1 = an item
/// the player owns (-1 any); and an item index.
fn applies(
    e: &flyff_data::quest::QuestPropItem,
    sex: u32,
    job: i32,
    owned: &BTreeMap<u32, i64>,
) -> bool {
    let sex_ok = e.sex == -1 || i64::from(e.sex) == i64::from(sex);
    let who_ok = match e.kind {
        0 => e.job_or_item == -1 || e.job_or_item == job,
        1 => {
            e.job_or_item == -1
                || u32::try_from(e.job_or_item)
                    .is_ok_and(|id| owned.get(&id).copied().unwrap_or(0) > 0)
        }
        _ => false,
    };
    sex_ok && who_ok && e.item != 0
}

/// What the end of quest `p` must give and take (retail `__EndQuest`, `ScriptHelper.cpp:243-465`, in its order:
/// reward items, pet level-up, gold, EXP, skill points, PK, teleport, campus points, removed items, removed gold,
/// removed quests), checked over the whole end (before the ender's first talk -> after its last). Gold and EXP are
/// rolled in `min..=max`.
fn check_rewards(
    a: &mut Actor<'_>,
    p: &QuestProp,
    before: &Before,
) -> Result<RewardCheck, Failure> {
    let data = a.host().data();
    let mut c = RewardCheck::default();
    if before.prog.level == 0 {
        return Err(a.failure(
            "quest.run",
            "rewards: the actor's own spawn was never folded (no level / EXP to compare)"
                .to_owned(),
        ));
    }
    // the whole end (every talk with the ender), not only the last talk's diff
    let after_s = a.snapshot()?;
    let after_items = after_s.items();
    let after_gold = after_s
        .values()
        .iter()
        .find(|(k, _)| *k == "gold")
        .map_or(0, |(_, v)| *v);
    let after = after_s.detail;
    let prog = stats::progress(a);
    let name = |id: u32| define_of(a, "II_", id);

    // items: rewards then removals, per item id (a removal takes at most what is there)
    let mut want: BTreeMap<u32, i64> = BTreeMap::new();
    // retail tests "owns the item" inside the loop that creates the rewards (`GetItemNum` per entry): an item an
    // earlier entry of the same end gave counts as owned
    let mut owned = before.items.clone();
    for e in &p.end_reward_items {
        if applies(e, before.prog.sex, before.job, &owned) && data.item(e.item).is_some() {
            *want.entry(e.item).or_insert(0) += i64::from(e.num);
            *owned.entry(e.item).or_insert(0) += i64::from(e.num);
        }
    }
    // retail `RemoveItemA(id, n)`: -1 removes every one (`RemoveAllItem`), other counts below 1 nothing
    for slot in p
        .end_remove_items
        .iter()
        .filter(|s| s.item != 0 && (s.num > 0 || s.num == -1))
    {
        let have = (before.items.get(&slot.item).copied().unwrap_or(0)
            + want.get(&slot.item).copied().unwrap_or(0))
        .max(0);
        let take = if slot.num == -1 {
            have
        } else {
            i64::from(slot.num).min(have)
        };
        *want.entry(slot.item).or_insert(0) -= take;
    }
    let got_of = |id: u32| {
        after_items.get(&id).copied().unwrap_or(0) - before.items.get(&id).copied().unwrap_or(0)
    };
    let mut ids: Vec<u32> = want.keys().copied().collect();
    ids.extend(before.items.keys().chain(after_items.keys()).copied());
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        let w = want.get(&id).copied().unwrap_or(0);
        let got = got_of(id);
        if got == 0 && !want.contains_key(&id) {
            continue;
        }
        let line = format!("{} {got:+}", name(id));
        if !want.contains_key(&id) {
            c.extras
                .push(format!("item {line} (not in the quest table)"));
        } else if w == got {
            c.checked.push(format!("item {line}"));
        } else {
            c.mismatches
                .push(format!("item {} {got:+}, the data says {w:+}", name(id)));
        }
    }

    // gold: the roll minus the removal (clamped to what is there)
    if p.end_reward_gold_min != 0 || p.end_remove_gold != 0 {
        let (lo, hi) = if p.end_reward_gold_min != 0 {
            let (a1, b1) = (
                i64::from(p.end_reward_gold_min),
                i64::from(p.end_reward_gold_max),
            );
            (a1.min(b1), a1.max(b1))
        } else {
            (0, 0)
        };
        // retail `__RemoveGold(n)` = `AddGold(-n)`: the total clamped to 0..=INT_MAX (a negative n adds)
        let end = |gain: i64| {
            (before.gold + gain - i64::from(p.end_remove_gold)).clamp(0, i64::from(i32::MAX))
                - before.gold
        };
        let got = after_gold - before.gold;
        let (lo, hi) = (end(lo), end(hi));
        if (lo..=hi).contains(&got) {
            c.checked.push(format!("gold {got:+}"));
        } else {
            c.mismatches
                .push(format!("gold {got:+}, the data says {lo:+}..={hi:+}"));
        }
    } else if after_gold != before.gold {
        c.extras.push(format!(
            "gold {:+} (not in the quest table)",
            after_gold - before.gold
        ));
    }

    // the master / hero ends: the NPC script changes the job and SETS the level (`mada_redrobegirl_8`:
    // `SetLevel(60)` / `SetLevel(121)`; retail `CMover::SetLevel` = `m_nLevel = n; m_nExp1 = 0`, no points): the
    // level and EXP are the job chain test's to check, the skill points stay exact (no level-up gave any)
    let define = define_of(a, "QUEST_", p.id);
    let legend_end = define == "QUEST_MASTER" || define == "QUEST_HERO";
    let script_level = legend_end && after.job != before.job as u32;
    // EXP, as totals (a level-up in between keeps it comparable)
    let levelled = prog.level != before.prog.level && !script_level;
    if script_level {
        c.unchecked.push(format!(
            "level {} -> {} and EXP set by the NPC script (SetLevel; the job chain test checks them)",
            before.prog.level, prog.level
        ));
    } else if p.end_reward_exp_min != 0 {
        let jtype = data
            .jobs
            .info
            .get(usize::try_from(before.job).unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
            .map_or(u32::MAX, |j| j.job_type);
        let base = total_exp(&data, before.prog.level, before.prog.exp);
        let rule = |n: i64| {
            let (l, e) = retail_add_exp(&data, jtype, before.prog.level, before.prog.exp, n);
            total_exp(&data, l, e) - base
        };
        let (lo, hi) = {
            let (a1, b1) = (
                i64::from(p.end_reward_exp_min),
                i64::from(p.end_reward_exp_max),
            );
            (rule(a1.min(b1)), rule(a1.max(b1)))
        };
        let got = total_exp(&data, prog.level, prog.exp)
            - total_exp(&data, before.prog.level, before.prog.exp);
        let lv = if levelled {
            format!(" (level {} -> {})", before.prog.level, prog.level)
        } else {
            String::new()
        };
        let ruled = if lo == i64::from(p.end_reward_exp_min.min(p.end_reward_exp_max)) {
            String::new()
        } else if lo <= 0 {
            format!(
                " (the data's {}: none at the job's level cap, retail AddExperience)",
                p.end_reward_exp_min
            )
        } else {
            format!(
                " (the data's {}: halved for master / hero or capped, retail AddExperience)",
                p.end_reward_exp_min
            )
        };
        if (lo..=hi).contains(&got) {
            c.checked.push(format!("exp {got:+}{lv}{ruled}"));
        } else {
            c.mismatches
                .push(format!("exp {got:+}{lv}, the data says {lo}..={hi}"));
        }
    } else {
        let got = total_exp(&data, prog.level, prog.exp)
            - total_exp(&data, before.prog.level, before.prog.exp);
        if got != 0 {
            c.extras
                .push(format!("exp {got:+} (not in the quest table)"));
        }
    }

    // skill points: only comparable without a level-up (a level gives its own points)
    let sp = prog.skill_point - before.prog.skill_point;
    if p.end_reward_skill_point != 0 {
        let want = retail_add_skill_point(
            &data,
            before.job,
            before.prog.skill_level,
            p.end_reward_skill_point,
        );
        let capped = if want == p.end_reward_skill_point {
            String::new()
        } else {
            format!(
                " (the data's {:+}, capped: {} granted before, retail AddSkillPoint)",
                p.end_reward_skill_point, before.prog.skill_level
            )
        };
        if levelled {
            c.unchecked.push(format!(
                "skill points {sp:+} (the data gives {}; a level-up in between adds its own)",
                p.end_reward_skill_point
            ));
        } else if sp == want {
            c.checked.push(format!("skill points {sp:+}{capped}"));
        } else {
            c.mismatches.push(format!(
                "skill points {sp:+}, the data says {want:+}{capped}"
            ));
        }
    } else if sp != 0 && !levelled {
        c.extras
            .push(format!("skill points {sp:+} (not in the quest table)"));
    }

    // PK: retail only when min <= max, the value falls by the roll, not below 0
    if p.end_reward_pk_value_min != 0 || p.end_reward_pk_value_max != 0 {
        if before.prog.pk_value == 0 {
            c.unchecked
                .push("PK value (already 0: nothing to lower)".to_owned());
        } else if p.end_reward_pk_value_min <= p.end_reward_pk_value_max {
            let lo = (before.prog.pk_value - p.end_reward_pk_value_max).max(0);
            let hi = (before.prog.pk_value - p.end_reward_pk_value_min).max(0);
            if (lo..=hi).contains(&prog.pk_value) {
                c.checked.push(format!("PK value {}", prog.pk_value));
            } else {
                c.mismatches.push(format!(
                    "PK value {} -> {}, the data says {lo}..={hi}",
                    before.prog.pk_value, prog.pk_value
                ));
            }
        }
    }

    // teleport
    if p.end_reward_teleport != 0 {
        let [x, _, z] = p.end_reward_teleport_pos;
        let d = (after.x - x).hypot(after.z - z);
        if after.world == p.end_reward_teleport && d < 3.0 {
            c.checked.push(format!(
                "teleport to world {} ({x}, {z})",
                p.end_reward_teleport
            ));
        } else {
            c.mismatches.push(format!(
                "teleport: world {} at ({}, {}), the data says world {} ({x}, {z})",
                after.world, after.x, after.z, p.end_reward_teleport
            ));
        }
    }

    // other quests removed (done or running)
    for other in p.end_remove_quests.iter().filter(|q| **q > 0) {
        let other = *other as u32;
        // a quest never in the book proves nothing (tier-1 review, 2026-12-17)
        if !before.quests.contains(&other) {
            c.unchecked
                .push(format!("quest {other} removed (it was not in the book)"));
        } else if after.quests.iter().any(|s| s.quest == other) {
            c.mismatches.push(format!(
                "quest {other} still in the book, the data removes it"
            ));
        } else {
            c.checked.push(format!("quest {other} removed"));
        }
    }

    // what the runner cannot see here
    if p.end_reward_pet_levelup {
        c.unchecked.push("pet level-up (no pet)".to_owned());
    }
    if p.end_reward_tsp != 0 || p.end_remove_tsp != 0 {
        c.unchecked.push("campus points (no campus)".to_owned());
    }
    // the job change: the NPC script's, not the table's. The last quest of each first-job chain (`QUEST_VOC*_TRN3`)
    // and second-job chain (`QUEST_HERO*_TRN5`), and the master and hero quests, must change the job to one whose
    // `dwJobBase` is the old job
    let chain_end = (define.starts_with("QUEST_VOC") && define.ends_with("_TRN3"))
        || (define.starts_with("QUEST_HERO") && define.ends_with("_TRN5"))
        || legend_end;
    let job_name = |j: i64| {
        data.jobs
            .info
            .get(usize::try_from(j).unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
            .map_or_else(
                || j.to_string(),
                // a master or hero has its pro's name: the id tells them apart
                |i| format!("{} ({j})", i.name),
            )
    };
    let job_change = (i64::from(before.job) != i64::from(after.job))
        .then(|| (i64::from(before.job), i64::from(after.job)));
    match job_change {
        Some((x, y)) => {
            let from_old = data
                .jobs
                .info
                .get(usize::try_from(y).unwrap_or(usize::MAX))
                .and_then(Option::as_ref)
                .is_some_and(|i| i64::from(i.job_base) == x);
            let line = format!("job {} -> {} (the NPC script)", job_name(x), job_name(y));
            if !chain_end {
                c.extras.push(line);
            } else if from_old {
                c.checked.push(line);
            } else {
                c.mismatches.push(format!(
                    "{line}: the new job does not advance from the old one"
                ));
            }
        }
        None if chain_end => c.mismatches.push(format!(
            "no job change, the last quest of a job chain changes it (job stays {})",
            job_name(i64::from(before.job))
        )),
        None => {}
    }
    Ok(c)
}

fn verb_run(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let q = args::u32(a, v, "quest.run", "quest")?;
    let start = a.now();
    let out = run(a, q);
    let verdict = out["verdict"].as_str().unwrap_or("?").to_owned();
    Ok(Report::new(
        "quest.run",
        Settled::new(Outcome::Done(verdict), 0, start).with(out),
        crate::diff::Diff::default(),
    ))
}

/// Registers `quest.run`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "quest.run",
        help: "play a quest through from its data on this actor (level and job set up, real dialogs at the giver \
               and the ender, real kills, items by GM): a verdict pass / pass-with-gm / fail / skipped with the \
               stand-ins used. Best on a fresh actor: it changes level, job, quests and the bag",
        args: const { &[Arg::req("quest", Kind::Num, "the quest id")] },
        run: verb_run,
    });
}

#[cfg(test)]
mod tests {
    use super::{kills_for, table_chance};
    use flyff_data::mover_ex::{DropItem, DropType};
    use flyff_data::props::mover::MoverProp;

    fn entry(item: u32, probability: u32, number: u32) -> DropItem {
        DropItem {
            dtype: DropType::Normal,
            item,
            probability,
            level: 0,
            number,
            number2: 0,
        }
    }

    fn mover(level: u32, max_item: u32, items: Vec<DropItem>) -> MoverProp {
        let mut m = MoverProp {
            level,
            ..Default::default()
        };
        m.ex.drops.max_item = max_item;
        m.ex.drops.items = items;
        m
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn table_chance_follows_retail_drop_item() {
        // half a chance each; the item third in the table
        let half = 1_500_000_000;
        let items = vec![entry(1, half, 1), entry(2, half, 1), entry(9, half, 1)];
        // no Maxitem: its own chance
        assert!(close(
            table_chance(&mover(10, 0, items.clone()), 9, 10),
            0.5
        ));
        // Maxitem 1: reached only when neither earlier entry hit (1/4)
        assert!(close(
            table_chance(&mover(10, 1, items.clone()), 9, 10),
            0.125
        ));
        // Maxitem 2: reached unless both hit (3/4)
        assert!(close(
            table_chance(&mover(10, 2, items.clone()), 9, 10),
            0.375
        ));
        // a NULL_ID number does not count against Maxitem
        let free = vec![entry(1, half, u32::MAX), entry(9, half, 1)];
        assert!(close(table_chance(&mover(10, 1, free.clone()), 9, 10), 0.5));
        // Maxitem 0: a NULL_ID hit before any counted one stops the table (0 == 0), so the item after it is reached
        // only when that entry missed (review 2026-12-17)
        assert!(close(table_chance(&mover(10, 0, free), 9, 10), 0.25));
        // Maxitem 0: a counted hit first makes it run to the end; else the NULL_ID entry must miss too: 1/2 + 1/4
        let mixed = vec![
            entry(1, half, 1),
            entry(2, half, u32::MAX),
            entry(9, half, 1),
        ];
        assert!(close(table_chance(&mover(10, 0, mixed), 9, 10), 0.375));
        // the level gate: a gap of 2 / 4 / 7 / 8 = 80 / 60 / 30 / 10 %; at or below 1, certain
        let one = vec![entry(9, 3_000_000_000, 1)];
        for (lv, want) in [
            (5, 1.0),
            (11, 1.0),
            (12, 0.8),
            (14, 0.6),
            (17, 0.3),
            (18, 0.1),
        ] {
            assert!(
                close(table_chance(&mover(10, 0, one.clone()), 9, lv), want),
                "level {lv}"
            );
        }
        // not in the table
        assert!(close(table_chance(&mover(10, 0, one), 7, 10), 0.0));
    }

    #[test]
    fn kills_for_a_miss_under_one_in_a_million() {
        // 50 %: 20 kills miss with 2^-20 < 1e-6
        assert_eq!(kills_for(0.5), Some(20));
        assert_eq!(kills_for(1.0), Some(10));
        assert_eq!(kills_for(0.0), None);
        // 0.1 %: ~13,800 kills, above the cap
        assert_eq!(kills_for(0.001), None);
    }
}
