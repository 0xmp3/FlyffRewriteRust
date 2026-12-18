//! Persistence round trip (test coverage plan, item 17): an actor with a full state leaves and re-joins; everything
//! comes back as it was.
//!
//! The state: level and exact EXP (`stats::progress`), job, spent stat points, every job skill levelled, the bag
//! (a stack, a single item, a worn armour piece), gold, a running quest (with its state) and a finished one, an item
//! buff (with its time left), HP / MP / FP, the position (world, x, z), and a party with a second actor. Compared
//! before the leave and after the re-join: the server's character detail, both containers, the actor's own folds
//! (EXP, skill points). Retail saves all of these (`CDbManager::SavePlayer` / `CUser` serialisation: level, EXP,
//! stats, GP, skills, inventory, quests, buffs with their remaining time, position, HP / MP / FP); a buff's time does
//! not run while offline. Not here: the bank (item 11 has its verbs), pets, mail.
//!
//! The leave is the actor's immediate one (`KickAccount{GmKick}`) followed by upstream's save barrier
//! (`flush_blocking`), as the lobby waits before a login.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^persistence::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, items, party, stats};
use std::collections::BTreeMap;

/// Everything compared across the round trip.
#[derive(Debug, PartialEq)]
struct Saved {
    level: u32,
    exp: i64,
    job: u32,
    stats: [u32; 4],
    gp: u32,
    skill_points: i32,
    skills: BTreeMap<u32, u32>,
    quests: BTreeMap<u32, u32>,
    /// `(buff key, level)`; the time left is compared apart (it may move by the ticks of the trip).
    buffs: Vec<(u32, u32)>,
    pools: [u32; 3],
    world: u32,
    /// x and z to a tenth of a metre.
    pos: (i32, i32),
    gold: i64,
    /// `(item, count, worn, upgrade level)`, sorted.
    items: Vec<(u32, i32, bool, u32)>,
    party: u32,
    /// The pool maxima (not compared: the check that a pool is below its maximum).
    max: [u32; 3],
}

fn saved(a: &mut Actor<'_>) -> (Saved, BTreeMap<u32, u32>) {
    must(a.wait_ticks(3));
    let d = must(a.detail());
    let s = must(a.snapshot());
    let gold = s
        .values()
        .iter()
        .find(|(k, _)| *k == "gold")
        .map_or(0, |(_, v)| *v);
    let p = stats::progress(a);
    let mut held: Vec<(u32, i32, bool, u32)> = items::held(a)
        .iter()
        .map(|h| (h.item_id, h.num, h.worn, h.level))
        .collect();
    held.sort_unstable();
    let times = d.buffs.iter().map(|b| (b.buff, b.remaining_ms)).collect();
    (
        Saved {
            level: d.level,
            exp: p.exp,
            job: d.job,
            stats: [d.str, d.sta, d.dex, d.int],
            gp: d.stat_points,
            skill_points: p.skill_point,
            skills: d.skills.iter().map(|x| (x.skill, x.level)).collect(),
            quests: d.quests.iter().map(|q| (q.quest, q.state)).collect(),
            buffs: d.buffs.iter().map(|b| (b.buff, b.level)).collect(),
            pools: [d.hp, d.mp, d.fp],
            world: d.world,
            pos: ((d.x * 10.0).round() as i32, (d.z * 10.0).round() as i32),
            gold,
            items: held,
            party: d.party_id,
            max: [d.hp_max, d.mp_max, d.fp_max],
        },
        times,
    )
}

#[test]
fn a_full_state_survives_leave_and_rejoin() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "PersistA"));
    let mut b = must(Actor::spawn(&server, "PersistB"));

    // level, job, EXP in the bar, stats spent, skills
    must(gm::line(&mut a, "/lv mercenary 30"));
    must(gm::line(&mut a, "/ok"));
    // a level-121 monster: no level-gap cut (an Aibatt gives a level 30 nothing)
    must(combat::hunt(&mut a, "MI_SKELWOLF", 1));
    must(stats::spend(&mut a, [3, 2, 1, 1]));
    must(gm::line(&mut a, "/skilllevelAll"));
    // items: a stack, a single item worn, gold
    must(gm::line(&mut a, "/ci II_CHR_POT_DRI_VITALX 7"));
    must(gm::line(&mut a, "/ci II_CHR_FOO_COO_BULLHAMS 3"));
    must(gm::line(&mut a, "/gg 123456"));
    must(a.wait_ticks(2));
    // a buff: the Mercenary's Blazing Sword on itself (the starter sword is worn); the Bullhams in the bag is an
    // online-time item mode on VS19, not a buff in the list
    let blaze = must(a.define("SI_MER_SUP_BLAZINGSWORD"));
    let me = a.obj_id;
    must(combat::cast(&mut a, blaze, me, 60));
    // quests: one running, one finished
    let running = must(a.define("QUEST_VOCMER_BFTRN"));
    let done = must(a.define("QUEST_VOCMER_TRN1"));
    must(gm::line(&mut a, &format!("/bq {running}")));
    must(gm::line(&mut a, &format!("/bq {done}")));
    must(gm::line(&mut a, &format!("/eq {done}")));
    // the worn item is the starter sword every new character wears
    // the position: a spot in the Flaris field
    must(gm::line(&mut a, "/teleport 1 6971 3330"));
    must(a.wait_ticks(10));
    // a party with b
    must(party::invite(&mut a, b.character.0));
    must(b.drain());
    must(party::accept(&mut b, a.character.0));
    must(a.drain());

    let (before, before_times) = saved(&mut a);
    eprintln!("before: {before:?}");
    // every setup step took (review of item 17: a step that silently did nothing compares empty with empty)
    assert!(before.exp > 0, "no EXP in the bar");
    assert_ne!(before.party, 0, "not in a party");
    assert_eq!((before.level, before.job), (30, 1), "/lv mercenary 30");
    assert_eq!(before.gold, 123_456, "/gg");
    assert!(
        before.skills.values().all(|l| *l > 0) && before.skills.len() > 10,
        "/skilllevelAll"
    );
    assert_eq!(
        before.stats,
        [18, 17, 16, 16],
        "the spent stats (15 + [3, 2, 1, 1])"
    );
    for (id, n) in [("II_CHR_POT_DRI_VITALX", 7), ("II_CHR_FOO_COO_BULLHAMS", 3)] {
        let id = must(a.define(id));
        assert!(
            before.items.iter().any(|x| x.0 == id && x.1 == n),
            "/ci {id} {n}"
        );
    }
    assert!(before.items.iter().any(|x| x.2), "nothing worn");
    assert!(
        before.pools.iter().zip(&before.max).any(|(v, m)| v < m),
        "every pool full: a re-join that refills them would pass ({:?} of {:?})",
        before.pools,
        before.max
    );
    assert_eq!(before.pos, (69710, 33300), "the teleport");
    assert!(!before.buffs.is_empty(), "no buff");
    assert!(before.quests.len() >= 2, "{:?}", before.quests);

    must(a.leave());
    drop(a);
    must(b.drain());
    let mut a = must(Actor::spawn(&server, "PersistA"));
    assert!(a.rejoined, "not re-joined");
    must(b.drain());
    let (after, after_times) = saved(&mut a);
    eprintln!("after:  {after:?}");

    // the buffs' time left: the same up to the trip's ticks (a buff does not run offline)
    for (k, t) in &before_times {
        let t2 = after_times.get(k).copied().unwrap_or(0);
        assert!(
            t2 <= *t && t - t2 < 5_000,
            "buff {k}: {t} ms left before, {t2} after"
        );
    }
    let diff: Vec<String> = [
        ("level", before.level != after.level),
        ("exp", before.exp != after.exp),
        ("job", before.job != after.job),
        ("stats", before.stats != after.stats),
        ("gp", before.gp != after.gp),
        ("skill points", before.skill_points != after.skill_points),
        ("skills", before.skills != after.skills),
        ("quests", before.quests != after.quests),
        ("buffs", before.buffs != after.buffs),
        ("pools", before.pools != after.pools),
        ("world", before.world != after.world),
        ("pos", before.pos != after.pos),
        ("gold", before.gold != after.gold),
        ("items", before.items != after.items),
        ("party", before.party != after.party),
        ("pool maxima", before.max != after.max),
    ]
    .iter()
    .filter(|(_, d)| *d)
    .map(|(n, _)| (*n).to_owned())
    .collect();
    assert!(
        diff.is_empty(),
        "changed by the round trip: {diff:?}\nbefore {before:?}\nafter  {after:?}"
    );
}
