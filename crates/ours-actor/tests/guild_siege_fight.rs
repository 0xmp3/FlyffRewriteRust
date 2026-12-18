//! The guild siege, second half (test coverage plan, item 33b part 2; issue #26): the line-up, the entry, the waves,
//! the fight and its points, a fighter who logs out, the early end, the result with its tie-breaks, the red chips,
//! the 98 % refund, the claims and the win streak, on the script's tick clock. Every expectation is written from retail
//! V15's C++ (VS19 `Source`, quoted below) and from `GuildCombat.txt` read here (`common::siege::Settings`), never
//! from upstream's port (`flyff-game/src/social/siege/{lineup,fight,result}.rs`); upstream's admin siege panel is read
//! as the SUBJECT. `__S_BUG_GC` and `__VER >= 15` are on in VS19.
//!
//! Retail:
//! - **The line-up** (`CDPSrvr::OnGCSelectPlayer`, `WORLDSERVER/DPSrvr.cpp:7520`): not `NOTENTER_COUNT_STATE` ->
//!   `AddText( TID_GAME_GUILDCOMBAT_CANNOT_MAKEUP )`; a guild outside the first `MAXJOINGUILDSIZE` of the ranking ->
//!   `CANNOT_MAKEUP_FAIL`; not the master or a kingpin -> nothing at all. A submission of more than `MAXJOINMEMBERSIZE`
//!   ids -> `return`, no answer; it is stored (`SelectPlayerClear`, then `AddSelectPlayer` for the online ids of
//!   level 30 or more, the defender by `SetDefender`) only when the list holds the master or a kingpin, the defender
//!   is in it, and the master is not the defender of a list of more than one. The answer is `GC_SELECTPLAYER`
//!   (`AddGCSelectPlayerWindow`, `WORLDSERVER/User.cpp:6796`: `MAXJOINMEMBERSIZE`, `MAXWARPLAYER`, admitted, and for
//!   a window request the stored defender and ids).
//! - **The entry** (`OnGCJoin` at an `MMI_GUILDWAR_JOIN` NPC, `MaFl_GuildWar` in `character.inc`; `GuildCombatEnter`,
//!   `_Common/eveschool.cpp:2170`): while `OPEN_STATE` only in `ENTER_STATE`, else `AddText( NOT_JOIN )`;
//!   `JoinObserver` (`:699`): a vagrant gets `AddDiagText( WAR_ENTER )`; else the observer spot (1361.6, 1273.3) of
//!   `WI_WORLD_GUILDWAR`, `AddText( WELCOME )`, `AddText( ZOOM_USE )`, and a selected player with lives the state 2.
//!   `SetEnter` (`:2414`): `SendSystem( TID_GAME_GUILDCOMBAT_ENTER )` and `AddGCTele` to every online selected player.
//! - **The waves** (`SetMaintenance`, `:2207`): per admitted guild the queue is every selected player with lives; the
//!   front one in the siege world fights (`AddGCJoinWarWindow( nMap, MAXMAPTIME )`), any other loses a life and goes
//!   to the back while he has lives, until `MAXWARPLAYER` fight or the queue is empty, so an absent player loses ALL
//!   his lives when too few are there. Every selected player in the siege world gets `AddDiagText( JOIN_MSG_MASTER /
//!   _DEFENDER / _GENERAL )`. `MAXMAPTIME` seconds later `ProcessJoinWar` puts him at his gate (`JoinWar`, `:573`:
//!   `v3Pos[nMap]`, 99 = `xRandom(4)`); `SetGuildCombatStart` (`:2468`) gives the fighters the state 1. The board
//!   (`CUserMng::AddGCGuildStatus`, `User.cpp:5974`): the fighters in line-up order, the queue, then the eliminated
//!   in reverse line-up order; `MAXWARPLAYER` while somebody waits, else 0.
//! - **A death** (`CMover::DoDie` -> `CWorld::_OnDie`, `_Common/World.cpp:1945`: only with a player killer):
//!   `OutWar` -> `SetPlayerChange` (`:3289`: a life lost, the next of the queue pulled) and `UserOutGuildCombatResult`
//!   (`:964`: a guild without lives ends the siege when exactly one other admitted guild has lives: `m_nStopWar =
//!   1`), then `GetPoint` (`:3402`): 2, +1 the attacker is his guild's master, +1 the victim is his guild's defender,
//!   +1 the attacker is on his last life (`nlife == 1`), +1 for "another guild than the last kill" NEVER (`uKillidGuild`
//!   is written nowhere in the source); captions `POINT_MASTER` / `POINT_GENERAL` to the attacker's guild and
//!   `POINT_DEFENDER` (`"%s"` quoted) to the defender's, in the siege world.
//! - **A logout** (`User.cpp:4202`, in `MAINTENANCE_STATE` or `WAR_WAR_STATE`): `OutWar( pUser, NULL, TRUE )`; a
//!   defender who leaves is replaced by a random online selected player with lives who is neither master nor defender.
//! - **The end** (`ProcessCommand`, `:2856`, the `OPEN` block of `GuildCombat.txt`): `SetGuildCombatClose` (`:2541`)
//!   adds Σ lives to each guild (`POINT_REVIVAL` caption); `GuildCombatResult` (`:1064`): the winner by Σ (points +
//!   lives), then Σ lives, then the integer average level of the online players with lives, then the first in rank
//!   order; the streak `+1` for the same winner, else 1; `END` as a system notice; `GetBestPlayer` (`:1890`): the most
//!   points, a tie to the LOWEST level, then the lowest EXP. `GuildCombatResultRanking` (`:1450`): a partial bubble
//!   sort by points, lives, average level (`1.0` for nobody), and `II_CHP_RED` to every online selected player of the
//!   first three: `(int)( JOINPENYA * nBidders * 0.9f * 0.00001f * 0.1f * {0.7f, 0.2f, 0.1f} )`, at least 1,
//!   `AddDefinedText( TID_GAME_GUILDCOMBAT1TO1_WARGUILDWINCHIP )`. `SendGuildCombatResult` (`DPDatabaseClient.cpp:461`):
//!   a bidder that was not admitted gets `(int)( dwPenya * ( NOTREQUESTPERCENT / 100.0f ) )` by mail, single precision.
//! - **The claims** (`OnGCGetPenyaGuild` / `OnGCGetPenyaPlayer`, `DPSrvr.cpp:7680`): the master only; an unpaid row
//!   -> the penya, none -> `GC_GETPENYAGUILD{2}` / `GC_GETPENYAPLAYER{1}`. The rows (`uspGradeCombatGuild` and
//!   `uspLoadCombatUnpaidList`, `Database/1. Database.sql`): no refund and no reward = paid at once (`'31'`), so with
//!   `MAXGUILDPERCENT` / `MAXPLAYERPERCENT` 0 there is never anything to claim.
//!
//! Upstream's choices kept (not retail, accepted as fixes): a line-up with a non-member is refused (FIX VR-049: retail
//! checked the LAST id it parsed for every id, so `[master, outsider, member]` let the outsider fight for the guild);
//! a defender the level filter drops refuses the line-up (FIX: retail stored a defender who is not selected); a
//! death without a player killer also costs a life (silent FIX, not exercised); the server revives a dead fighter
//! in the siege world (PL-109, retail's client asked); `CANNOT_MAKEUP` and `NOT_JOIN` come as a `DefinedText` of the
//! same text (retail `AddText( prj.GetText(..) )`, the same chat line).
//!
//! Stand-ins, named: `/bq` + `/eq QUEST_CREGUILD`, `/gg`, `/ci` (guilds), `/lv` (a level 29 and a level 31), `/ok`
//! (one-hit kills), `/goto` (`travel::to_player`, to stand by the victim), `Actor::skip` (the script's timeline,
//! the tick clock), `Actor::leave` (the logout). Not covered: the lives tie-break of the winner, the streak lost
//! when the winner does not take part, `TeleGuildCombat`, the gate of an invalid `nMap` (retail indexed past
//! `v3Pos`, a crash: upstream counts it as random), the order of `GC_PLAYERPOINT` (the client sorts), 1:1 guild
//! combat (item 28).
//!
//! Breaks (`tools/breaks.py` sets `siege_fight`, `siege_result`): 56 / 56 red at their check.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor -E
//! 'test(/^guild_siege_fight::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::{count_of, detail, gm, rank, set_gold, tid, tids};
use common::must;
use common::siege::{
    Clock, Settings, TPS, gc_states, gcs, guild_at, lines, mailed_gold, notices, ranking, spawn,
    start, text, war_states,
};
use flyff_common::GuildId;
use flyff_game::social::guild::GuildRank;
use flyff_proto::pb::guild_combat::{GcLogRealtime, Sub};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{combat, guild, siege, stats, travel};
use std::collections::BTreeMap;

/// `WI_WORLD_GUILDWAR`.
const GW: u32 = 202;
/// `JoinObserver`'s spot (x, z).
const OBSERVER: (f32, f32) = (1361.6, 1273.3);
/// `JoinWar`'s `v3Pos` (x, z).
const GATES: [(f32, f32); 4] = [
    (1263.0, 1303.0),
    (1310.0, 1303.0),
    (1265.0, 1254.0),
    (1314.0, 1253.0),
];

/// The war state as upstream's panel has it.
fn war(a: &mut Actor<'_>) -> i32 {
    must(siege::panel(a)).war_state_code
}

/// The siege state as upstream's panel has it.
fn state(a: &mut Actor<'_>) -> i32 {
    must(siege::panel(a)).state_code
}

/// Opens the siege: the clock to the `AUTO_OPEN_IDC` minute (of next week when `next_week`); returns the tick the
/// war state 100 came in.
fn open(clock: &mut Clock, out: &mut Actor<'_>, gc: &Settings, next_week: bool) -> u64 {
    let (d, h, m) = gc.open;
    if next_week {
        clock.ms += 7 * common::siege::DAY_MS;
    }
    clock.set(d, h, m - 1, 50);
    must(out.wait_ticks(30));
    must(out.drain());
    let mark = {
        must(out.drain());
        out.log.len()
    };
    clock.set(d, h, m, 10);
    must(out.wait_ticks(30));
    assert!(gc_states(out, mark).contains(&0), "OPEN_STATE");
    let t = war_states(out, mark)
        .into_iter()
        .find(|(_, w)| *w == 100)
        .expect("NOTENTER_STATE");
    t.0
}

/// The script holds `from` for `GuildCombat.txt`'s seconds since `began` (the tick it came in) and then reaches
/// `to`. `ProcessCommand` runs ONE row per pass (once a second), so a row without a wait still costs a pass: the
/// zero-wait rows run in real ticks, then the long wait is skipped to one second before its end (still `from`), and
/// three real seconds later it is `to`, within the script's seconds plus a pass per row. Returns the tick `to` came
/// in.
fn cross(
    clock: &mut Clock,
    out: &mut Actor<'_>,
    gc: &Settings,
    from: i32,
    to: i32,
    began: u64,
) -> u64 {
    let secs = gc.secs_in(i64::from(from));
    let mut p = must(siege::panel(out));
    for _ in 0..5 * TPS {
        if p.step_in_s >= 2 || p.war_state_code != from {
            break;
        }
        must(out.wait_ticks(1));
        p = must(siege::panel(out));
    }
    assert_eq!(p.war_state_code, from, "{from}: its long wait runs");
    clock.skip(out, u64::from(p.step_in_s - 1) * TPS);
    assert_eq!(
        war(out),
        from,
        "{from}: still one second before its {secs} s"
    );
    let mark = {
        must(out.drain());
        out.log.len()
    };
    must(out.wait_ticks(u32::try_from(3 * TPS).unwrap()));
    clock.refreeze(3);
    assert_eq!(war(out), to, "{from} -> {to} after {secs} s");
    let t = war_states(out, mark)
        .into_iter()
        .find(|(_, w)| *w == to)
        .unwrap_or_else(|| panic!("a GC_GCSTATE {to}"))
        .0;
    let rows = gc_rows(gc, i64::from(from));
    let took = t - began;
    assert!(
        took + TPS >= u64::try_from(secs).unwrap() * TPS
            && took <= (u64::try_from(secs).unwrap() + rows + 1) * TPS,
        "{from} -> {to} took {took} ticks: {secs} s and {rows} passes"
    );
    t
}

/// The rows the script runs from the one that sets `war` up to the next war state (one pass each).
fn gc_rows(gc: &Settings, war: i64) -> u64 {
    let start = if war == 100 {
        0
    } else {
        gc.script
            .iter()
            .position(|r| r.kind == "WARSTATE" && r.command == war)
            .unwrap()
    };
    let n = gc.script[start + 1..]
        .iter()
        .position(|r| r.kind == "WARSTATE")
        .unwrap_or(0);
    n as u64 + 1
}

/// Skips ahead (a minute at a time) until the war state is `to`; no timing asserted.
fn until(clock: &mut Clock, out: &mut Actor<'_>, to: i32) {
    for _ in 0..200 {
        if war(out) == to {
            return;
        }
        let left = u64::from(must(siege::panel(out)).step_in_s);
        clock.skip(out, (left.clamp(1, 60)) * TPS);
        must(out.wait_ticks(3));
    }
    panic!("war state {to} never came");
}

/// The defined texts `a` got since `mark`: (tid, args).
fn defined(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some((t.tid as u32, t.args.clone())),
            _ => None,
        })
        .collect()
}

/// The `GC_SELECTPLAYER` answers `a` got since `mark`: (admitted, window, defender, ids, max join, max war).
type Select = (bool, bool, u32, Vec<u32>, i32, i32);
fn selects(a: &mut Actor<'_>, mark: usize) -> Vec<Select> {
    gcs(a, mark, |s| match s {
        Sub::GcSelectPlayer(p) => Some((
            p.request_war,
            p.window,
            p.defender,
            p.ids.clone(),
            p.max_join_member,
            p.max_war_player,
        )),
        _ => None,
    })
}

/// The stored line-up of `a`'s guild as the editor opens it: (defender, ids).
fn stored(a: &mut Actor<'_>) -> (u32, Vec<u32>) {
    let mark = {
        must(a.drain());
        a.log.len()
    };
    must(siege::select_player(a, true, 0, &[]));
    let s = selects(a, mark).pop().expect("a GC_SELECTPLAYER");
    assert!(s.0 && s.1, "{}: an admitted window answer", a.name);
    (s.2, s.3)
}

/// The last `GC_GUILDSTATUS` `a` got since `mark`: (max war player, [(id, lives)]).
fn board(a: &mut Actor<'_>, mark: usize) -> (i32, Vec<(u32, i32)>) {
    gcs(a, mark, |s| match s {
        Sub::GcGuildStatus(b) => Some((
            b.max_war_player,
            b.players.iter().map(|p| (p.id_player, p.lives)).collect(),
        )),
        _ => None,
    })
    .pop()
    .unwrap_or_else(|| panic!("{}: a GC_GUILDSTATUS", a.name))
}

/// The `GC_SELECTWARPOS` `a` got since `mark`: (map, seconds).
fn war_pos(a: &mut Actor<'_>, mark: usize) -> Vec<(i32, i32)> {
    gcs(a, mark, |s| match s {
        Sub::GcSelectWarPos(p) => Some((p.map, p.join_time_s)),
        _ => None,
    })
}

/// The states `a` got for itself since `mark` (`GC_USERSTATE`).
fn my_states(a: &mut Actor<'_>, mark: usize) -> Vec<i32> {
    let me = a.obj_id;
    gcs(a, mark, |s| match s {
        Sub::GcUserState(u) if u.mover_obj_id == me => Some(u.state),
        _ => None,
    })
}

/// The defender of `g`'s entry in the last `GC_WARPLAYERLIST` `a` got since `mark` (entries in rank order).
fn listed_defender(a: &mut Actor<'_>, mark: usize, rank: usize) -> u32 {
    gcs(a, mark, |s| match s {
        Sub::GcWarPlayerList(l) => l.guilds.get(rank).map(|g| g.defender),
        _ => None,
    })
    .pop()
    .expect("a GC_WARPLAYERLIST")
}

/// (world, x, z) of `a` as the server has it.
fn place(a: &mut Actor<'_>) -> (u32, f32, f32) {
    let d = must(a.detail());
    (d.world, d.x, d.z)
}

fn near(p: (u32, f32, f32), at: (f32, f32)) -> bool {
    p.0 == GW && (p.1 - at.0).abs() < 1.0 && (p.2 - at.1).abs() < 1.0
}

/// Goes to the entry NPC in Flaris and asks to enter.
fn enter(a: &mut Actor<'_>) -> usize {
    must(travel::to_npc(a, "MaFl_GuildWar"));
    must(a.drain());
    let mark = {
        must(a.drain());
        a.log.len()
    };
    must(siege::join(a));
    must(a.wait_ticks(3));
    mark
}

/// Waits (bounded) until the last state `v` got for itself is 1 (fighting).
fn fighting(v: &mut Actor<'_>) {
    for _ in 0..80 {
        if my_states(v, 0).last() == Some(&1) {
            return;
        }
        must(v.wait_ticks(5));
    }
    panic!("{} never fought again", v.name);
}

/// `a` kills `v` in the siege (both waited for until they fight: a revived fighter is standby until his gate; `a`
/// stands by `v` first) and returns the `GC_LOG_REALTIME` of it, which
/// `a` (in the siege world) gets. Waits until `v` is out of the fight (its state 0).
fn kill(a: &mut Actor<'_>, v: &mut Actor<'_>) -> GcLogRealtime {
    fighting(a);
    fighting(v);
    must(travel::to_player(a, &v.name));
    must(v.drain());
    let vmark = {
        must(v.drain());
        v.log.len()
    };
    let mark = {
        must(a.drain());
        a.log.len()
    };
    must(combat::kill(a, v.obj_id));
    for _ in 0..20 {
        if my_states(v, vmark).contains(&0) {
            break;
        }
        must(a.wait_ticks(3));
    }
    assert!(
        my_states(v, vmark).contains(&0),
        "{} out of the fight",
        v.name
    );
    let logs = gcs(a, mark, |s| match s {
        Sub::GcLogRealtime(l) => Some(l.clone()),
        _ => None,
    });
    assert_eq!(
        logs.len(),
        1,
        "{} kills {}: one GC_LOG_REALTIME",
        a.name,
        v.name
    );
    let l = logs.into_iter().next().unwrap();
    assert_eq!(
        (l.player_attack, l.player_defence),
        (a.character.0, v.character.0)
    );
    l
}

/// The log's points and bonus flags: (point, master, defender, last life, another guild).
fn bonus(l: &GcLogRealtime) -> (i32, bool, bool, bool, bool) {
    (
        l.point,
        l.master,
        l.defender,
        l.last_life,
        l.kill_other_guild,
    )
}

/// `GetPoint`: 2, +1 master, +1 defender, +1 last life (the "other guild" +1 never).
fn retail_points(master: bool, defender: bool, last_life: bool) -> i32 {
    2 + i32::from(master) + i32::from(defender) + i32::from(last_life)
}

/// `GuildCombatResultRanking`'s chips of a rank, in single precision as retail computes them.
fn retail_chips(join: u32, n: usize, share: f32) -> i32 {
    let f = (u64::from(join) * n as u64) as f32 * 0.9f32 * 0.00001f32 * 0.1f32 * share;
    (f as i32).max(1)
}

/// The line-up and its refusals, the entry, the waves with absent players, the gate, the points of every kind, and a
/// defender who logs out; the script's timeline from the opening to the fight.
#[test]
fn lineup_entry_waves_and_points() {
    let Some(server) = start() else { return };
    let gc = Settings::read();
    eprintln!(
        "GuildCombat.txt: lives {}, line-up {}, wave {}, gate {} s, script {:?}",
        gc.max_life, gc.max_join_member, gc.max_war_player, gc.max_map_time, gc.script
    );
    let mut clock = Clock::freeze(&server);
    let lv = gc.guild_level;
    // Ravens: Rex master, Kip kingpin, Rae the defender, Rob (never enters), Roy, Ray, Rio (level 29)
    let mut ravens: Vec<Actor<'_>> = ["Rex", "Kip", "Rae", "Rob", "Roy", "Ray", "Rio"]
        .iter()
        .map(|n| spawn(&server, n))
        .collect();
    let mut wolves: Vec<Actor<'_>> = ["Wes", "Wil", "Wyn"]
        .iter()
        .map(|n| spawn(&server, n))
        .collect();
    // Bears: Ben never enters
    let mut bears: Vec<Actor<'_>> = ["Cal", "Bob", "Ben"]
        .iter()
        .map(|n| spawn(&server, n))
        .collect();
    let mut out = spawn(&server, "Outis");
    let mut vag = must(Actor::spawn(&server, "Vagr"));
    let rg = guild_at(&mut ravens, "Ravens", lv);
    let wg = guild_at(&mut wolves, "Wolves", lv);
    let bg = guild_at(&mut bears, "Bears", lv);
    let kip_c = ravens[1].character.0;
    must(guild::member_level(&mut ravens[0], kip_c, 1));
    assert_eq!(
        rank(&detail(&mut ravens[0], rg), &ravens[1]),
        Some(GuildRank::Kingpin),
        "setup: Kip a kingpin"
    );
    gm(&mut ravens[6], "/lv mercenary 29");
    assert_eq!(must(ravens[6].detail()).level, 29, "setup: Rio level 29");
    let id = |a: &Actor<'_>| a.character.0;
    let r: Vec<u32> = ravens.iter().map(id).collect();
    let w: Vec<u32> = wolves.iter().map(id).collect();
    let b: Vec<u32> = bears.iter().map(id).collect();
    let base = gc.join_penya;
    for (m, fee) in [
        (&mut ravens[0], base + 20_000_000),
        (&mut wolves[0], base + 10_000_000),
        (&mut bears[0], base),
    ] {
        set_gold(m, u64::from(fee));
        must(siege::bid(m, fee));
    }
    assert_eq!(
        ranking(&mut out).iter().map(|x| x.0).collect::<Vec<_>>(),
        vec![rg.0, wg.0, bg.0]
    );

    // ---- closed: no line-up ----
    let makeup = tid(&out, "TID_GAME_GUILDCOMBAT_CANNOT_MAKEUP");
    let rex = &mut ravens[0];
    let mark = {
        must(rex.drain());
        rex.log.len()
    };
    must(siege::select_player(rex, true, 0, &[]));
    assert!(tids(rex, mark).contains(&makeup), "closed: CANNOT_MAKEUP");
    assert!(selects(rex, mark).is_empty());

    // ---- the opening, 100 -> 101 ----
    // closed: anybody may watch (`GuildCombatEnter`: `CLOSE_STATE` -> `JoinObserver`, KEEP)
    let mark = enter(&mut out);
    assert!(near(place(&mut out), OBSERVER), "closed: Outis watches");
    assert!(lines(&out, mark).contains(&(1, text(&out, "TID_GAME_GUILDCOMBAT_WELCOME", &[]))));
    let t100 = open(&mut clock, &mut out, &gc, false);
    let t101 = cross(&mut clock, &mut out, &gc, 100, 101, t100);
    // NOTENTER_COUNT_STATE empties the siege world (`ProcessCommand`: `ReplaceWorld( WI_WORLD_GUILDWAR, ..)`)
    must(out.wait_ticks(5));
    assert_ne!(place(&mut out).0, GW, "101: everybody sent home");

    // ---- the line-up's refusals ----
    let fail = tid(&out, "TID_GAME_GUILDCOMBAT_CANNOT_MAKEUP_FAIL");
    let mark = {
        must(out.drain());
        out.log.len()
    };
    must(siege::select_player(&mut out, true, 0, &[]));
    assert!(
        tids(&out, mark).contains(&fail),
        "no admitted guild: CANNOT_MAKEUP_FAIL"
    );
    {
        let wil = &mut wolves[1];
        let mark = {
            must(wil.drain());
            wil.log.len()
        };
        must(siege::select_player(wil, true, 0, &[]));
        must(siege::select_player(wil, false, w[1], &w));
        assert!(
            selects(wil, mark).is_empty()
                && tids(wil, mark).is_empty()
                && lines(wil, mark).is_empty(),
            "a rookie: no answer at all: {:?} {:?} {:?}",
            selects(wil, mark),
            tids(wil, mark),
            lines(wil, mark)
        );
    }
    let rex = &mut ravens[0];
    let mark = {
        must(rex.drain());
        rex.log.len()
    };
    must(siege::select_player(rex, true, 0, &[]));
    assert_eq!(
        selects(rex, mark),
        vec![(
            true,
            true,
            0,
            Vec::new(),
            i32::try_from(gc.max_join_member).unwrap(),
            i32::try_from(gc.max_war_player).unwrap()
        )],
        "the editor: nothing stored yet"
    );
    // more than MAXJOINMEMBERSIZE: no answer, nothing stored
    let mut eleven: Vec<u32> = r.clone();
    eleven.extend(&w);
    eleven.push(out.character.0);
    assert!(eleven.len() > gc.max_join_member);
    let mark = {
        must(rex.drain());
        rex.log.len()
    };
    must(siege::select_player(rex, false, r[2], &eleven));
    assert!(selects(rex, mark).is_empty(), "too many ids: no answer");
    let refused: Vec<(&str, u32, Vec<u32>)> = vec![
        ("no master or kingpin in it", r[2], vec![r[2], r[3]]),
        (
            "the master as the defender of two",
            r[0],
            vec![r[0], r[2], r[3]],
        ),
        ("a defender outside the list", r[3], vec![r[0], r[2]]),
        // FIX VR-049: retail checked the LAST id for all, so this order let Outis fight for the Ravens
        ("an outsider (FIX)", r[2], vec![r[0], out.character.0, r[2]]),
        // FIX: retail stored Rio as the defender while the level filter dropped him from the line-up
        (
            "a defender under level 30 (FIX)",
            r[6],
            vec![r[0], r[1], r[6]],
        ),
    ];
    for (why, d, ids) in refused {
        let mark = {
            must(rex.drain());
            rex.log.len()
        };
        must(siege::select_player(rex, false, d, &ids));
        let got = selects(rex, mark);
        assert_eq!(got.len(), 1, "{why}: one answer");
        assert!(got[0].0 && !got[0].1, "{why}: a submission's answer");
        assert_eq!(stored(rex), (0, Vec::new()), "{why}: nothing stored");
    }
    // the kingpin submits: Rio (level 29) is dropped, the rest kept in order
    let rob_mark = {
        must(ravens[3].drain());
        ravens[3].log.len()
    };
    let kip = &mut ravens[1];
    must(siege::select_player(kip, false, r[2], &r));
    let want_r: Vec<u32> = r[..6].to_vec();
    assert_eq!(
        stored(kip),
        (r[2], want_r.clone()),
        "the kingpin's line-up, level 30+"
    );
    let rob = &mut ravens[3];
    assert!(
        !gcs(rob, rob_mark, |s| matches!(s, Sub::GcGuildStatus(_))
            .then_some(()))
        .is_empty(),
        "the guild gets its board"
    );
    must(siege::select_player(&mut wolves[0], false, w[1], &w));
    must(siege::select_player(&mut bears[0], false, b[1], &b));
    assert_eq!(stored(&mut wolves[0]), (w[1], w.clone()));
    assert_eq!(stored(&mut bears[0]), (b[1], b.clone()));
    // Roy picks gate 2
    must(siege::select_map(&mut ravens[4], 2));

    // ---- the entry before ENTER_STATE ----
    let not_join = tid(&out, "TID_GAME_GUILDCOMBAT_NOT_JOIN");
    let rex = &mut ravens[0];
    let mark = enter(rex);
    assert!(tids(rex, mark).contains(&not_join), "101: NOT_JOIN");
    assert_ne!(place(rex).0, GW, "101: not let in");

    // ---- 101 -> 102: SetEnter ----
    let omark = {
        must(out.drain());
        out.log.len()
    };
    let rob_mark = {
        must(ravens[3].drain());
        ravens[3].log.len()
    };
    let t102 = cross(&mut clock, &mut out, &gc, 101, 102, t101);
    let enter_text = text(&out, "TID_GAME_GUILDCOMBAT_ENTER", &[]);
    assert!(
        notices(&out, omark).contains(&enter_text),
        "ENTER to everybody"
    );
    let tele = text(&out, "TID_GAME_GUILDCOMBAT_TELE", &[]);
    assert_eq!(
        gcs(&mut ravens[3], rob_mark, |s| match s {
            Sub::GcTele(t) => Some(t.text.clone()),
            _ => None,
        }),
        vec![tele],
        "a selected player gets the teleport offer"
    );
    assert!(
        gcs(&mut out, omark, |s| matches!(s, Sub::GcTele(_))
            .then_some(()))
        .is_empty(),
        "an outsider does not"
    );

    // ---- the entry ----
    let war_enter = text(&out, "TID_GAME_GUILDCOMBAT_WAR_ENTER", &[]);
    let mark = enter(&mut vag);
    assert!(
        lines(&vag, mark).contains(&(2, war_enter)),
        "a vagrant: WAR_ENTER, {:?}",
        lines(&vag, mark)
    );
    assert_ne!(place(&mut vag).0, GW, "a vagrant stays out");
    let welcome = text(&out, "TID_GAME_GUILDCOMBAT_WELCOME", &[]);
    let zoom = text(&out, "TID_GAME_GUILDCOMBAT_ZOOM_USE", &[]);
    let inside = |a: &mut Actor<'_>, selected: bool| {
        let mark = enter(a);
        let got = lines(a, mark);
        assert!(
            got.contains(&(1, welcome.clone())) && got.contains(&(1, zoom.clone())),
            "{}: WELCOME and ZOOM_USE, {got:?}",
            a.name
        );
        assert!(near(place(a), OBSERVER), "{}: at the observer spot", a.name);
        let want: Vec<i32> = if selected { vec![2] } else { Vec::new() };
        assert_eq!(
            my_states(a, mark),
            want,
            "{}: standby when selected",
            a.name
        );
    };
    for (i, a) in ravens.iter_mut().enumerate() {
        if i == 3 {
            continue; // Rob stays in Flaris
        }
        inside(a, i < 6);
    }
    for a in wolves.iter_mut() {
        inside(a, true);
    }
    inside(&mut bears[0], true);
    inside(&mut bears[1], true); // Ben stays in Flaris
    inside(&mut out, false);

    // ---- 102 -> 103: the waves ----
    let marks: Vec<usize> = ravens
        .iter_mut()
        .chain(wolves.iter_mut())
        .chain(bears.iter_mut())
        .map(|a| {
            must(a.drain());
            a.log.len()
        })
        .collect();
    let omark = {
        must(out.drain());
        out.log.len()
    };
    let t103 = cross(&mut clock, &mut out, &gc, 102, 103, t102);
    assert!(gc_states(&mut out, omark).contains(&2), "WAR_STATE");
    assert_eq!(state(&mut out), 2);
    let (rm, wm, bm) = (&marks[..7], &marks[7..10], &marks[10..]);
    let lives = gc.max_life;
    let wave = i32::try_from(gc.max_war_player).unwrap();
    let gate_s = i32::try_from(gc.max_map_time).unwrap();
    // Ravens: Rex, Kip, Rae fight; Rob absent: a life lost, to the back; Roy, Ray: five fight, Rob waits
    assert_eq!(
        board(&mut ravens[0], rm[0]),
        (
            wave,
            vec![
                (r[0], lives),
                (r[1], lives),
                (r[2], lives),
                (r[4], lives),
                (r[5], lives),
                (r[3], lives - 1)
            ]
        ),
        "Ravens: five fight, Rob waits with a life less"
    );
    // Bears: Ben absent: he loses every life in the one pass (two fighters only)
    assert_eq!(
        board(&mut bears[0], bm[0]),
        (0, vec![(b[0], lives), (b[1], lives), (b[2], 0)]),
        "Bears: Ben, absent, out of lives"
    );
    assert_eq!(
        board(&mut wolves[0], wm[0]),
        (0, vec![(w[0], lives), (w[1], lives), (w[2], lives)])
    );
    let master_msg = text(&out, "TID_GAME_GUILDCOMBAT_JOIN_MSG_MASTER", &[]);
    let defender_msg = text(&out, "TID_GAME_GUILDCOMBAT_JOIN_MSG_DEFENDER", &[]);
    let general_msg = text(&out, "TID_GAME_GUILDCOMBAT_JOIN_MSG_GENERAL", &[]);
    for (i, want) in [
        (0, Some(&master_msg)),
        (1, Some(&general_msg)),
        (2, Some(&defender_msg)),
        (3, None),
        (4, Some(&general_msg)),
        (5, Some(&general_msg)),
    ] {
        let a = &mut ravens[i];
        must(a.drain());
        let msgs: Vec<String> = lines(a, rm[i])
            .into_iter()
            .filter(|(k, _)| *k == 2)
            .map(|(_, t)| t)
            .collect();
        assert_eq!(
            msgs,
            want.into_iter().cloned().collect::<Vec<_>>(),
            "{}'s box",
            a.name
        );
        let pos = war_pos(a, rm[i]);
        let gate = if i == 4 { 2 } else { 99 };
        let want_pos = if i == 3 {
            Vec::new()
        } else {
            vec![(gate, gate_s)]
        };
        assert_eq!(pos, want_pos, "{}: GC_SELECTWARPOS", a.name);
    }
    assert_eq!(war_pos(&mut bears[2], bm[2]), Vec::new());
    // MAXMAPTIME later: at the gates, standby
    must(out.wait_ticks(u32::try_from((gc.max_map_time + 1) as u64 * TPS).unwrap()));
    clock.refreeze(gc.max_map_time + 1);
    assert!(
        near(place(&mut ravens[4]), GATES[2]),
        "Roy at gate 2: {:?}",
        place(&mut ravens[4])
    );
    for a in ravens[..3]
        .iter_mut()
        .chain(wolves.iter_mut())
        .chain(bears[..2].iter_mut())
    {
        let p = place(a);
        assert!(
            GATES.iter().any(|g| near(p, *g)),
            "{} at a gate: {p:?}",
            a.name
        );
        assert_eq!(
            my_states(a, 0).last(),
            Some(&2),
            "{}: standby in 103",
            a.name
        );
    }

    // ---- 103 -> 104: the fight ----
    let marks: Vec<usize> = ravens
        .iter_mut()
        .map(|a| {
            must(a.drain());
            a.log.len()
        })
        .collect();
    cross(&mut clock, &mut out, &gc, 103, 104, t103);
    for i in [0, 1, 2, 4, 5] {
        assert_eq!(
            my_states(&mut ravens[i], marks[i]),
            vec![1],
            "{} fights",
            ravens[i].name
        );
    }
    assert!(my_states(&mut ravens[3], marks[3]).is_empty(), "Rob waits");

    // ---- the points ----
    for a in ravens
        .iter_mut()
        .chain(wolves.iter_mut())
        .chain(bears[..2].iter_mut())
    {
        gm(a, "/ok");
    }
    let general_tid = tid(&out, "TID_GAME_GUILDCOMBAT_POINT_GENERAL");
    let master_tid = tid(&out, "TID_GAME_GUILDCOMBAT_POINT_MASTER");
    let defender_tid = tid(&out, "TID_GAME_GUILDCOMBAT_POINT_DEFENDER");
    // Rae (a general) kills Wil (the Wolves' defender)
    let kip_mark = {
        must(ravens[1].drain());
        ravens[1].log.len()
    };
    let wes_mark = {
        must(wolves[0].drain());
        wolves[0].log.len()
    };
    let (rae, wil) = (&mut ravens[2], &mut wolves[1]);
    let l = kill(rae, wil);
    assert_eq!(
        bonus(&l),
        (retail_points(false, true, false), false, true, false, false),
        "the defender killed"
    );
    assert!(
        defined(&mut ravens[1], kip_mark).contains(&(general_tid, vec![l.point.to_string()])),
        "the attacker's guild: POINT_GENERAL"
    );
    assert!(
        defined(&mut wolves[0], wes_mark).contains(&(defender_tid, vec!["\"Ravens\"".to_owned()])),
        "the defender's guild: POINT_DEFENDER with the killers' name"
    );
    // Rex (the master) kills Wyn (a general)
    let kip_mark = {
        must(ravens[1].drain());
        ravens[1].log.len()
    };
    let l = kill(&mut ravens[0], &mut wolves[2]);
    assert_eq!(
        bonus(&l),
        (retail_points(true, false, false), true, false, false, false),
        "the master kills"
    );
    assert!(defined(&mut ravens[1], kip_mark).contains(&(master_tid, vec![l.point.to_string()])));
    // Kip (a kingpin, no bonus) kills Cal (a master victim: no bonus either)
    let l = kill(&mut ravens[1], &mut bears[0]);
    assert_eq!(
        bonus(&l),
        (
            retail_points(false, false, false),
            false,
            false,
            false,
            false
        ),
        "a master victim earns nothing more"
    );
    // Wes kills Roy: Roy back in the queue; Rob, still absent, loses one more life; Roy is pulled again
    let rmark = {
        must(ravens[0].drain());
        ravens[0].log.len()
    };
    let roy_mark = {
        must(ravens[4].drain());
        ravens[4].log.len()
    };
    let l = kill(&mut wolves[0], &mut ravens[4]);
    assert_eq!(l.point, retail_points(true, false, false));
    must(ravens[0].wait_ticks(3));
    assert_eq!(
        board(&mut ravens[0], rmark),
        (
            wave,
            vec![
                (r[0], lives),
                (r[1], lives),
                (r[2], lives),
                (r[4], lives - 1),
                (r[5], lives),
                (r[3], lives - 2)
            ]
        ),
        "SetPlayerChange: Rob passed over again, Roy back in"
    );
    assert_eq!(
        war_pos(&mut ravens[4], roy_mark),
        vec![(2, gate_s)],
        "Roy pulled again, his gate kept"
    );
    // Wyn on his last life: Rex kills him down to one
    for _ in 1..lives - 1 {
        let l = kill(&mut ravens[0], &mut wolves[2]);
        assert_eq!(l.point, retail_points(true, false, false));
    }
    must(wolves[0].wait_ticks(3));
    let wb = board(&mut wolves[0], 0).1;
    assert_eq!(
        wb.iter().find(|(c, _)| *c == w[2]).map(|x| x.1),
        Some(1),
        "Wyn on his last life: {wb:?}"
    );
    let l = kill(&mut wolves[2], &mut ravens[5]);
    assert_eq!(
        bonus(&l),
        (retail_points(false, false, true), false, false, true, false),
        "a kill on the last life"
    );

    // ---- Rae (the defender) logs out in the fight ----
    // retail: a life lost, the queue pass runs with Rae and Rob both away: both lose every life; the defender
    // passes to a random online selected player with lives who is not the master (Kip, Roy or Ray)
    must(ravens[0].drain());
    let rmark = {
        must(ravens[0].drain());
        ravens[0].log.len()
    };
    must(ravens[2].leave());
    must(ravens[0].wait_ticks(5));
    let rb = board(&mut ravens[0], rmark);
    let lives_of: BTreeMap<u32, i32> = rb.1.iter().copied().collect();
    assert_eq!(rb.0, 0, "nobody waits any more");
    assert_eq!(
        lives_of,
        BTreeMap::from([
            (r[0], lives),
            (r[1], lives),
            (r[2], 0),
            (r[3], 0),
            (r[4], lives - 1),
            (r[5], lives - 1)
        ]),
        "Rae and Rob out of lives"
    );
    let d = listed_defender(&mut ravens[0], rmark, 0);
    assert!(
        [r[1], r[4], r[5]].contains(&d),
        "a new defender among Kip, Roy, Ray: {d}"
    );
    assert_eq!(war(&mut out), 104, "the fight goes on");
}

/// Siege 1: three single-master line-ups, two guilds wiped out: the early end, the result, the chips of nine bidders,
/// the 98 % refund in single precision, the claims and the ranking. Siege 2: nobody fights; the timer ends it, the
/// average level decides the tie, the streak goes to 2, the lowest level is the best player.
#[test]
fn result_rewards_and_streak() {
    let Some(server) = start() else { return };
    let gc = Settings::read();
    let mut clock = Clock::freeze(&server);
    let n = gc.max_guilds + 1;
    let mut guilds: Vec<Vec<Actor<'_>>> = (0..n)
        .map(|i| {
            (0..3)
                .map(|j| spawn(&server, &format!("G{i}m{j}")))
                .collect()
        })
        .collect();
    let ids: Vec<GuildId> = guilds
        .iter_mut()
        .enumerate()
        .map(|(i, g)| guild_at(g, &format!("Guild{i}"), gc.guild_level))
        .collect();
    let mut out = spawn(&server, "Outis");
    // ranks 1..8 from 200M down in steps of 5M; the 9th 123,456,789 (not admitted; f32 rounds it)
    let fees: Vec<u32> = (0..gc.max_guilds)
        .map(|i| 200_000_000 - 5_000_000 * u32::try_from(i).unwrap())
        .chain([123_456_789])
        .collect();
    for (g, fee) in guilds.iter_mut().zip(&fees) {
        set_gold(&mut g[0], u64::from(*fee));
        must(siege::bid(&mut g[0], *fee));
    }
    let ninth = n - 1;
    let m: Vec<u32> = guilds.iter().map(|g| g[0].character.0).collect();

    // ---- siege 1 ----
    let t100 = open(&mut clock, &mut out, &gc, false);
    let _ = t100;
    until(&mut clock, &mut out, 101);
    // the 9th bid but is not admitted: CANNOT_MAKEUP_FAIL (`IsRequestWarGuild( .., FALSE )`, the first MAXJOINGUILDSIZE)
    let fail = tid(&out, "TID_GAME_GUILDCOMBAT_CANNOT_MAKEUP_FAIL");
    let a = &mut guilds[ninth][0];
    let mark = {
        must(a.drain());
        a.log.len()
    };
    must(siege::select_player(a, true, 0, &[]));
    assert!(
        tids(a, mark).contains(&fail),
        "not admitted: CANNOT_MAKEUP_FAIL"
    );
    assert!(selects(a, mark).is_empty(), "not admitted: no editor");
    // a master alone is his own defender (retail: the master may not defend a list of MORE than one)
    for i in 0..3 {
        let a = &mut guilds[i][0];
        must(siege::select_player(a, false, m[i], &[m[i]]));
        assert_eq!(stored(a), (m[i], vec![m[i]]), "Guild{i}: the master alone");
    }
    until(&mut clock, &mut out, 102);
    for g in &mut guilds[..3] {
        enter(&mut g[0]);
    }
    enter(&mut out);
    until(&mut clock, &mut out, 103);
    assert_eq!(state(&mut out), 2, "three line-ups: no cancel");
    until(&mut clock, &mut out, 104);
    for g in &mut guilds[..3] {
        gm(&mut g[0], "/ok");
    }
    let lives = gc.max_life;
    let each = retail_points(true, true, false); // a master kills a master who defends alone
    let (g0, rest) = guilds.split_first_mut().unwrap();
    let a = &mut g0[0];
    for v in [1, 2] {
        for k in 0..lives {
            let l = kill(a, &mut rest[v - 1][0]);
            assert_eq!(
                bonus(&l),
                (each, true, true, false, false),
                "kill {k} of G{v}m0"
            );
            if v == 1 && k == lives - 1 {
                // Guild1 out, but two guilds still have lives: on (two script passes later too)
                must(a.wait_ticks(u32::try_from(2 * TPS).unwrap()));
                assert_eq!(state(&mut out), 2, "still WAR_STATE");
                assert_eq!(war(&mut out), 104, "Guild0 and Guild2 still fight");
            }
        }
    }
    // Guild2 out: Guild0 alone: the early end, no waiting for the war's timer
    let omark = {
        must(out.drain());
        out.log.len()
    };
    must(out.wait_ticks(u32::try_from(2 * TPS).unwrap()));
    let ws = war_states(&mut out, 0);
    let t105 = ws
        .iter()
        .rev()
        .find(|(_, w)| *w == 105)
        .expect("WAR_CLOSE_STATE")
        .0;
    assert!(gc_states(&mut out, 0).contains(&3), "COMPLET_CLOSE_STATE");
    let _ = omark;
    // COMPLET_CLOSE_STATE: nobody gets in (`GuildCombatEnter`: `AddText( NOT_OPEN )`)
    let not_open = tid(&out, "TID_GAME_GUILDCOMBAT_NOT_OPEN");
    let mark = enter(&mut guilds[3][0]);
    assert_eq!(state(&mut out), 3, "setup: still COMPLET_CLOSE_STATE");
    assert!(
        tids(&guilds[3][0], mark).contains(&not_open),
        "COMPLET_CLOSE: NOT_OPEN"
    );
    assert_ne!(place(&mut guilds[3][0]).0, GW, "COMPLET_CLOSE: not let in");
    let marks: Vec<usize> = guilds
        .iter_mut()
        .map(|g| {
            must(g[0].drain());
            g[0].log.len()
        })
        .collect();
    let omark = {
        must(out.drain());
        out.log.len()
    };
    let t106 = cross(&mut clock, &mut out, &gc, 105, 106, t105);

    // ---- the result ----
    let pts = each * lives * 2;
    let win = gcs(&mut out, omark, |s| match s {
        Sub::GcWinGuild(w) => Some((w.win_guild, w.win_count)),
        _ => None,
    });
    assert_eq!(win, vec![(ids[0].0, 1)], "Guild0 wins, streak 1");
    let best = gcs(&mut out, omark, |s| match s {
        Sub::GcBestPlayer(b) => Some(b.id_player),
        _ => None,
    });
    assert_eq!(best, vec![m[0]], "G0m0, {pts} points");
    let end = text(&out, "TID_GAME_GUILDCOMBAT_END", &[]);
    assert!(notices(&out, omark).contains(&end), "END to everybody");
    // the chips: nine active bidders; Guild0, then Guild1 and Guild2 (all 0: rank order kept)
    let chip_tid = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_WARGUILDWINCHIP");
    for (i, share) in [(0, 0.7f32), (1, 0.2), (2, 0.1)] {
        let want = retail_chips(gc.join_penya, n, share);
        let a = &mut guilds[i][0];
        assert_eq!(
            count_of(a, "II_CHP_RED"),
            want,
            "Guild{i}'s master: {want} chips"
        );
        assert!(
            defined(a, marks[i]).contains(&(chip_tid, vec![want.to_string()])),
            "Guild{i}: WARGUILDWINCHIP"
        );
    }
    eprintln!(
        "chips of {n} bidders: {} / {} / {}",
        retail_chips(gc.join_penya, n, 0.7),
        retail_chips(gc.join_penya, n, 0.2),
        retail_chips(gc.join_penya, n, 0.1)
    );
    assert_eq!(
        count_of(&mut guilds[0][1], "II_CHP_RED"),
        0,
        "not selected: no chips"
    );
    assert_eq!(
        count_of(&mut guilds[3][0], "II_CHP_RED"),
        0,
        "rank 4: no chips"
    );

    // ---- 106 -> 107: everybody home ----
    cross(&mut clock, &mut out, &gc, 106, 107, t106);
    must(out.wait_ticks(5));
    assert_eq!(state(&mut out), 1, "closed again");
    assert_ne!(place(&mut guilds[0][0]).0, GW, "G0m0 sent home");
    assert_ne!(place(&mut out).0, GW, "the observer too");
    // the 98 % refund of the 9th, in single precision
    let pct = gc.not_request_percent as f32 / 100.0f32;
    let refund = (fees[ninth] as f32 * pct) as i64;
    let exact = i64::from(fees[ninth]) * gc.not_request_percent / 100;
    eprintln!(
        "refund of {}: {refund} (f64 would give {exact})",
        fees[ninth]
    );
    assert_eq!(
        mailed_gold(&mut guilds[ninth][0]),
        vec![u32::try_from(refund).unwrap()],
        "the 9th: (int)( dwPenya * 0.98f )"
    );
    for (i, g) in guilds.iter_mut().enumerate().take(gc.max_guilds) {
        assert!(
            mailed_gold(&mut g[0]).is_empty(),
            "Guild{i}: nothing mailed (0 % prizes)"
        );
    }

    // ---- the claims: with 0 % prizes nothing to claim ----
    let claim = |a: &mut Actor<'_>, guild_claim: bool| -> Vec<(i32, i64)> {
        let mark = {
            must(a.drain());
            a.log.len()
        };
        must(if guild_claim {
            siege::claim_guild(a)
        } else {
            siege::claim_player(a)
        });
        gcs(a, mark, |s| match s {
            Sub::GcGetPenyaGuild(p) if guild_claim => Some((p.result, p.penya)),
            Sub::GcGetPenyaPlayer(p) if !guild_claim => Some((p.result, p.penya)),
            _ => None,
        })
    };
    assert_eq!(
        claim(&mut guilds[0][0], true),
        vec![(2, 0)],
        "the winner: nothing to claim"
    );
    assert_eq!(
        claim(&mut guilds[ninth][0], true),
        vec![(2, 0)],
        "the 9th: the refund went by mail"
    );
    assert_eq!(
        claim(&mut guilds[0][1], true),
        Vec::new(),
        "not the master: no answer"
    );
    assert_eq!(
        claim(&mut guilds[0][0], false),
        vec![(1, 0)],
        "the best player: nothing to claim"
    );
    // the player ranking: only G0m0 has points
    let mark = {
        must(out.drain());
        out.log.len()
    };
    must(siege::player_point(&mut out));
    let pp = gcs(&mut out, mark, |s| match s {
        Sub::GcPlayerPoint(p) => Some(
            p.entries
                .iter()
                .map(|e| (e.id_player, e.point))
                .collect::<Vec<_>>(),
        ),
        _ => None,
    });
    assert_eq!(
        pp,
        vec![vec![(m[0], pts)]],
        "the ranking: players with points"
    );
    assert!(
        ranking(&mut out).is_empty(),
        "the bids are gone with the result"
    );

    // ---- siege 2: Guild1, Guild2, Guild0 by bid; Guild0's master at level 31 ----
    let order = [1, 2, 0];
    for (k, i) in order.iter().enumerate() {
        let fee = gc.join_penya + 20_000_000 - 10_000_000 * u32::try_from(k).unwrap();
        set_gold(&mut guilds[*i][0], u64::from(fee));
        must(siege::bid(&mut guilds[*i][0], fee));
    }
    assert_eq!(
        ranking(&mut out).iter().map(|x| x.0).collect::<Vec<_>>(),
        order.iter().map(|i| ids[*i].0).collect::<Vec<_>>()
    );
    gm(&mut guilds[0][0], "/lv mercenary 31");
    assert_eq!(
        must(guilds[0][0].detail()).level,
        31,
        "setup: G0m0 level 31"
    );
    open(&mut clock, &mut out, &gc, true);
    until(&mut clock, &mut out, 101);
    for i in 0..3 {
        let a = &mut guilds[i][0];
        must(siege::select_player(a, false, m[i], &[m[i]]));
    }
    until(&mut clock, &mut out, 102);
    for g in &mut guilds[..3] {
        enter(&mut g[0]);
    }
    enter(&mut out);
    until(&mut clock, &mut out, 104);
    let t104 = war_states(&mut out, 0)
        .iter()
        .rev()
        .find(|(_, w)| *w == 104)
        .unwrap()
        .0;
    // nobody fights: the war's timer ends it
    let marks: Vec<usize> = guilds
        .iter_mut()
        .map(|g| {
            must(g[0].drain());
            g[0].log.len()
        })
        .collect();
    let t105 = cross(&mut clock, &mut out, &gc, 104, 105, t104);
    let revival = tid(&out, "TID_GAME_GUILDCOMBAT_POINT_REVIVAL");
    for i in 0..3 {
        assert!(
            defined(&mut guilds[i][0], marks[i]).contains(&(revival, vec![lives.to_string()])),
            "Guild{i}: {lives} revival points"
        );
    }
    let omark = {
        must(out.drain());
        out.log.len()
    };
    let marks: Vec<usize> = guilds
        .iter_mut()
        .map(|g| {
            must(g[0].drain());
            g[0].log.len()
        })
        .collect();
    let t106 = cross(&mut clock, &mut out, &gc, 105, 106, t105);
    // all three: 6 points, 6 lives; the average level: 31 beats 30, though Guild0 bid least
    let win = gcs(&mut out, omark, |s| match s {
        Sub::GcWinGuild(w) => Some((w.win_guild, w.win_count)),
        _ => None,
    });
    assert_eq!(
        win,
        vec![(ids[0].0, 2)],
        "Guild0 by the average level, streak 2"
    );
    // the best player: all 0 points: the LOWEST level, then the lowest EXP, first in rank order
    let mut want_best = None;
    let mut low = (u32::MAX, i64::MAX);
    for i in order {
        let p = stats::progress(&guilds[i][0]);
        let key = (p.level, p.exp);
        if key < low {
            low = key;
            want_best = Some(m[i]);
        }
    }
    let best = gcs(&mut out, omark, |s| match s {
        Sub::GcBestPlayer(b) => Some(b.id_player),
        _ => None,
    });
    assert_eq!(
        best,
        vec![want_best.unwrap()],
        "the lowest level of the tied"
    );
    assert_ne!(want_best, Some(m[0]), "setup: not the level 31");
    // the chips: three bidders; the bubble order puts Guild0 (31) first, then Guild1, Guild2
    for (i, share) in [(0, 0.7f32), (1, 0.2), (2, 0.1)] {
        let want = retail_chips(gc.join_penya, 3, share);
        assert!(
            defined(&mut guilds[i][0], marks[i]).contains(&(chip_tid, vec![want.to_string()])),
            "siege 2, Guild{i}: {want} chips"
        );
    }
    cross(&mut clock, &mut out, &gc, 106, 107, t106);
    assert_eq!(must(siege::panel(&mut out)).win_count, 2);
}
