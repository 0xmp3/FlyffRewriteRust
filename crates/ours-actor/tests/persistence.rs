//! Persistence round trip (test coverage plan, item 17): an actor with a full state leaves and re-joins; everything
//! comes back as it was. Once on the running server, once after the server was stopped and started again on the same
//! home and database (`TestServer::restart`): the cold load, with nothing left in memory.
//!
//! The state: level and exact EXP (`stats::progress`), job, spent stat points, every job skill levelled, the bag
//! (a stack, a single item, a worn armour piece), gold, a running quest (with its state) and a finished one, an item
//! buff (with its time left), HP / MP / FP, the position (world, x, z), and a party with a second actor. Compared
//! before the leave and after the re-join: the server's character detail, both containers, the actor's own folds
//! (EXP, skill points). Retail saves all of these (`CDbManager::SavePlayer` / `CUser` serialisation: level, EXP,
//! stats, GP, skills, inventory, quests, buffs with their remaining time, position, HP / MP / FP); a buff's time does
//! not run while offline.
//!
//! Since #108 also: the PK value (`/PKParam`), the level of the last death (a real death), the selected honor title, the
//! marking position (set by a visit to the arena), the mode flags; and every item in full as the client is told it
//! (`ItemElem`: storage id, serial, flags, upgrade, element, sockets, random option, keep time, ...), with one sword that
//! has all of them (an admin grant). All but the modes are read from the
//! `SpawnSelf` of the join.
//!
//! The party is there after a re-join; in the restart case both members leave first, which ends it.
//!
//! Not covered: the slot order in the bag (a save that shuffles it would pass: the items are compared by storage id, not
//! by the slot index); the field position's own column (the logout location overrides it in the last save); quest
//! counters and timers (only the state is compared); PK propensity and PK EXP, death EXP, angel EXP and level, fame, flight EXP, the taskbar, the item timers
//! (`SM_*`), pockets, the honor counters, the return position, attendance, coupons, rest points, the messenger state,
//! mute, a summoned pet, the bank, mail; a save during the session, a lost connection, a crash without the last save.
//!
//! The leave is the actor's immediate one (`KickAccount{GmKick}`) followed by upstream's save barrier
//! (`flush_blocking`), as the lobby waits before a login.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^persistence::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::defs::honor::HI_HUNT_MONSTER;
use flyff_common::defs::item::II_WEA_SWO_LONG;
use flyff_common::defs::world::WI_WORLD_ARENA;
use flyff_common::rt::reply_pair;
use flyff_db::model::ITEM_FLAG_BINDS;
use flyff_game::admin::actions::grants::{
    GrantBatch, GrantMode, GrantNow, GrantOutcome, ItemSpec, KeepUntil, RandomOptLine,
};
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput, GameInput};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use flyff_rules::consts::{
    FRESH_MODE, MATCHLESS_MODE, MATCHLESS2_MODE, ONEKILL_MODE, TRANSPARENT_MODE,
};
use ours_actor::systems::{combat, friends, gm, items, movement, party, presets, stats, travel};
use ours_actor::{Actor, Host};
use ours_testkit::TestServer;
use std::collections::BTreeMap;

/// The modes a login changes by itself: `FRESH_MODE` is set anew, and a player below GM level loses the four GM modes
/// (`WORLDSERVER/DPDatabaseClient.cpp:1019-1022`; `/ok` is one). Actors are players.
const LOGIN_MODES: u32 =
    FRESH_MODE | MATCHLESS_MODE | TRANSPARENT_MODE | ONEKILL_MODE | MATCHLESS2_MODE;
/// The PK value set by `/PKParam`.
const PK_VALUE: i32 = 7;
/// What the client is told at a join ([`joined`]).
#[derive(Debug, PartialEq)]
struct Joined {
    pk_value: i32,
    death_level: i32,
    honor: i32,
    marking_world: u32,
    /// x and z to a tenth of a metre.
    marking: (i32, i32),
}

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
    /// Every item in full as the client is told it, `(worn, item)` by storage id.
    elems: Vec<(bool, pb::ItemElem)>,
    /// Without [`LOGIN_MODES`].
    mode_flags: u32,
    party: u32,
    /// The pool maxima (not compared: the check that a pool is below its maximum).
    max: [u32; 3],
}

fn decimetres(v: f32) -> i32 {
    (v * 10.0).round() as i32
}

/// The values of [`Joined`] from the `SpawnSelf` of this join.
fn joined(a: &Actor<'_>) -> Joined {
    let s = a.log[0..]
        .iter()
        .find_map(|e| match &e.msg {
            Msg::SpawnSelf(s) => Some(s.clone()),
            _ => None,
        })
        .expect("a SpawnSelf at the join");
    let (p, own) = (s.player.unwrap(), s.self_.unwrap());
    let at = own.marking_pos.unwrap();
    Joined {
        pk_value: p.pk_value,
        death_level: own.death_level,
        honor: p.honor,
        marking_world: own.marking_world,
        marking: (decimetres(at.x), decimetres(at.z)),
    }
}

/// Puts one item built from `spec` into the bag of `a` (upstream's admin grant).
fn grant(a: &mut Actor<'_>, spec: ItemSpec) {
    let (reply, rx) = reply_pair();
    let batch = GrantBatch {
        request_id: 1,
        mode: GrantMode::Direct,
        grants: vec![GrantNow {
            character: a.character,
            items: vec![spec],
            gold: 0,
        }],
    };
    a.host()
        .game()
        .send(GameInput::Admin {
            cmd: AdminCmd::GrantBatch(batch),
            actor: AdminActor::Console,
            reply,
        })
        .unwrap();
    for _ in 0..30 {
        must(a.wait_ticks(1));
        if let Ok(out) = rx.try_recv() {
            let AdminOutput::Granted(r) = &out else {
                panic!("the grant: {out:?}");
            };
            assert!(
                matches!(&r.per_recipient[..], [x] if matches!(x.outcome, GrantOutcome::Delivered { .. })),
                "the grant: {r:?}"
            );
            return;
        }
    }
    panic!("the grant was not answered");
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
    let mut elems: Vec<(bool, pb::ItemElem)> =
        [(false, s.inventory.items), (true, s.equipment.items)]
            .into_iter()
            .flat_map(|(worn, v)| v.into_iter().map(move |i| (worn, i)))
            .collect();
    elems.sort_by_key(|(_, i)| i.obj_id);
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
            pos: (decimetres(d.x), decimetres(d.z)),
            gold,
            items: held,
            elems,
            mode_flags: d.mode_flags & !LOGIN_MODES,
            party: d.party_id,
            max: [d.hp_max, d.mp_max, d.fp_max],
        },
        times,
    )
}

/// The two actors with A's full state, each step asserted: what must come back, and the buffs' time left.
fn full_state(server: &TestServer) -> (Actor<'_>, Actor<'_>, Saved, BTreeMap<u32, u32>, Joined) {
    let mut a = must(Actor::spawn(server, "PersistA"));
    let mut b = must(Actor::spawn(server, "PersistB"));

    // level, job, EXP in the bar, stats spent, skills
    must(gm::line(&mut a, "/lv mercenary 30"));
    // a death at level 30 (`/lv` leaves the record at 29), before the EXP: the loss comes off an empty bar
    must(combat::die(&mut a));
    must(combat::revive_lodestar(&mut a));
    // for five seconds after the revival nothing hits and nothing is hit (`m_nDead`: set in `DPSrvr.cpp:1086`, asked in
    // `GetHitType`, `MoverAttack.cpp:1823`): wait them out before the hunt
    must(a.wait_ticks(5 * 15 + 5));
    must(gm::line(&mut a, "/heal")); // the revival leaves too little MP for the buff below
    // the PK value; a title for hunting monsters (no other fact recounts it)
    must(gm::line(&mut a, &format!("/PKParam {PK_VALUE} 0")));
    let title = server
        .handle()
        .data()
        .honor
        .titles
        .iter()
        .find(|t| t.large_group == HI_HUNT_MONSTER)
        .map(|t| (i32::try_from(t.id).unwrap(), t.need))
        .expect("a hunting title");
    must(gm::line(
        &mut a,
        &format!("/HonorTitleSet {} {}", title.0, title.1),
    ));
    must(friends::select_title(&mut a, title.0));
    // the marking position: going into the arena keeps the place left (`SetMarkingPos`, `DPSrvr.cpp` `OnArenaEnter`); no
    // Lodelight (`MMI_MARKING`) stands in the world on VS19
    must(travel::to_npc(&mut a, "MaFl_Ray"));
    let at = must(movement::position(&mut a));
    must(a.send(pb::client_envelope::Msg::ArenaEnter(pb::ArenaEnter {})));
    must(a.wait_ticks(5));
    assert_eq!(must(a.detail()).world, WI_WORLD_ARENA, "in the arena");
    must(a.send(pb::client_envelope::Msg::ArenaExit(pb::ArenaExit {})));
    must(a.wait_ticks(5));
    assert_eq!(must(a.detail()).world, 1, "out of it");
    let want = Joined {
        pk_value: PK_VALUE,
        death_level: 30,
        honor: title.0,
        marking_world: 1,
        marking: (decimetres(at[0]), decimetres(at[2])),
    };
    must(presets::apply(&mut a, "field"));
    must(gm::line(&mut a, "/ok"));
    // a level-121 monster: no level-gap cut (an Aibatt gives a level 30 nothing)
    must(combat::hunt(&mut a, "MI_SKELWOLF", 1));
    must(stats::spend(&mut a, [3, 2, 1, 1]));
    must(gm::line(&mut a, "/skilllevelAll"));
    // items: a stack, a single item worn, gold
    must(gm::line(&mut a, "/ci II_CHR_POT_DRI_VITALX 7"));
    must(gm::line(&mut a, "/ci II_CHR_FOO_COO_BULLHAMS 3"));
    // one sword with everything an item can carry
    let card = must(a.define("II_GEN_MAT_ELE_CANDLEA"));
    grant(
        &mut a,
        ItemSpec {
            item_id: II_WEA_SWO_LONG,
            count: 1,
            upgrade: 3,
            element: 2,
            element_level: 4,
            random_options: vec![RandomOptLine { dst: 1, adj: 5 }],
            piercing: vec![card, 0],
            keep_until: KeepUntil::Duration { secs: 86_400 },
            bound: Some(true),
            ..ItemSpec::default()
        },
    );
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
    assert_ne!(
        before.mode_flags, 0,
        "a mode that a login keeps (a new character has `EQUIP_DENIAL_MODE`)"
    );
    let sword = before
        .elems
        .iter()
        .find(|(_, i)| i.item_id == II_WEA_SWO_LONG)
        .map(|(_, i)| i.clone())
        .expect("the granted sword");
    assert_eq!(
        (
            sword.ability_option,
            sword.item_resist,
            sword.resist_ability_option,
            sword.piercing.clone().unwrap().card_item_ids,
        ),
        (3, 2, 4, vec![card, 0]),
        "the sword: upgrade, element, sockets"
    );
    assert!(
        sword.serial != 0
            && sword.flag & u32::from(ITEM_FLAG_BINDS) != 0
            && sword.random_opt_item_id != 0
            && sword.keep_time_at > 0,
        "the sword: serial, bound, random option, keep time: {sword:?}"
    );
    assert_ne!(joined(&a), want, "setup: a new character has none of it");
    (a, b, before, before_times, want)
}

/// `a` came back as it was.
fn compare(a: &mut Actor<'_>, before: &Saved, before_times: &BTreeMap<u32, u32>, want: &Joined) {
    assert!(a.rejoined, "not re-joined");
    let (after, after_times) = saved(a);
    eprintln!("after:  {after:?}");
    assert_eq!(&joined(a), want, "told at the join");

    // the buffs' time left: the same up to the trip's ticks (a buff does not run offline)
    for (k, t) in before_times {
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
        ("items in full", before.elems != after.elems),
        ("mode flags", before.mode_flags != after.mode_flags),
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

#[test]
fn a_full_state_survives_leave_and_rejoin() {
    let Some(server) = common::start() else {
        return;
    };
    let (mut a, mut b, before, times, want) = full_state(&server);
    must(a.leave());
    drop(a);
    must(b.drain());
    let mut a = must(Actor::spawn(&server, "PersistA"));
    must(b.drain());
    compare(&mut a, &before, &times, &want);
}

#[test]
fn a_full_state_survives_a_server_restart() {
    let Some(mut server) = common::start() else {
        return;
    };
    let (mut a, mut b, mut before, times, want) = full_state(&server);
    must(a.leave());
    must(b.leave());
    drop((a, b));
    let ticks = Host::now(&server);
    server.restart().unwrap();
    assert!(
        Host::now(&server) < ticks,
        "another server: its ticks count from the start again"
    );
    let mut a = must(Actor::spawn(&server, "PersistA"));
    // the party ended when both had left
    before.party = 0;
    compare(&mut a, &before, &times, &want);
}
