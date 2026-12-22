//! The 1:1 guild combat (test coverage plan, item 28b; issue #86), from the tender to the chips. Every expectation is
//! written from retail V15's C++ (VS19 `Source`, quoted below) and from `GuildCombat1TO1.lua` read here ([`Script`]),
//! never from upstream's port (`flyff-game/src/social/gc1to1/*`); upstream's admin panel is read as the SUBJECT.
//!
//! Compiled into retail V15: `#if __VER >= 11 // __GUILD_COMBAT_1TO1`; `LoadScript`'s `#ifndef __MAINSERVER
//! m_nMinJoinPlayer = 1` does not apply (`WORLDSERVER/VersionCommon.h:3` defines `__MAINSERVER`). VS19's
//! `WorldServer.ini` lists `GUILDCOMBAT1TO1`; `events.guild_combat_1to1` is off by default here, the test turns it on.
//!
//! Retail (`_Common/GuildCombat1to1.cpp`, `CGuildCombat1to1Mng` the event, `CGuildCombat1to1` one arena):
//! - **The tender** (`SetTenderGuild`), in order: `m_nState != GC1TO1_CLOSE` -> `AddDiagText( NOTENDER )`, a box;
//!   `IsGCTenderGuild` (an active siege bid) -> `ISGCTENDER`, before the master check (the window, `SendTenderGuildOpenWnd`,
//!   asks for the master first); not the master -> `NOTMASTER`; `m_nLevel < MinGuildLevel` -> `LOWGUILDLEVEL "%d"`;
//!   `nPenya < MinJoinPenya` -> `LIMIT_MIN`; a tender not above the own one -> `MORE_CURRENT_REQUEST`; short of the
//!   difference -> `TID_GAME_LACKMONEY`; else the difference leaves the master, box `MORETENDER` (difference, total) or
//!   `TENDERPENYA`. The list is bubble-sorted with `<`: an equal amount goes BEHIND the ones already there, after a raise
//!   and after a cancel too.
//! - **The cancel** (`SetCancelTenderGuild`): `(int)( nPenya * ( (float)CancelReturnRate / 100 ) )`, single precision, into
//!   the purse (box `CANCELTENDER`); an overflow -> `TID_GAME_LACKSPACE`; no tender -> nothing at all.
//! - **The failed tender's refund** (`SetFailedTenderGuild`): `FailReturnRate` the same way (box `FAILRETURN`), else
//!   `NOTRETURNGUILD`; forfeited at the next opening time (`GuildCombat1to1Open`: `'N'`, the list cleared first, also when
//!   the event is then cancelled).
//! - **The opening** (`CheckOpenTime` once a minute, `DatabaseServer.cpp:565`; `GuildCombat1to1Open`): fewer tenders than
//!   `MinJoinGuild` -> `SendCaption( NOGAME )`, still closed, the tenders kept; else the captions `OPEN`, `LINEUP`, the
//!   tenders beyond `MaxJoinGuild` fail, then the last of an odd number (`FAILTENDER` to the master), and `SendNowState`
//!   `{1, MemberLineUpTime}` goes to every online member of the guilds left.
//! - **The line-up** (`OnGC1to1MemberLineUp`, `DPSrvr.cpp:10531`: more ids than `MaxJoinPlayer` -> `return`;
//!   `SetMemberLineUp`), in order: not `GC1TO1_OPEN` -> `NOLINEUP`; no tender -> `CANNOT_MAKEUP`; fewer than `MinJoinPlayer`
//!   -> `LOWMINPLAYER "%d"`; neither master nor kingpin -> `NOLINEUPAUTH`; an online fighter below `MinJoinPlayerLevel` ->
//!   `LIMIT_LEVEL_NOTICE`; no online master or kingpin among them -> `HAVENOT_MASTER`; offline fighters pass; a new list
//!   replaces the old one (`LINEUPCOMPLETE`).
//! - **The pairing** (`CreateGuildCombat1to1`): two guilds to each arena world `WI_WORLD_GUILDWAR1TO1_0 + stage`, position 0
//!   the better tender. **The entrance** (`GuildCombat1to1EntranceWait`): the caption `ENTRANCETIME` and `{2,
//!   EntranceWaitTime, members, enemy}` to the fighters, `{3, 0}` to a master who does not fight. `SetTeleportToStage`:
//!   `NOENTRANCETIME`, `NOT_GUILD_MEMBER`, else the waiting area (256 / 272, 277 / 212, `xRandom(4) - 2` each), state 2,
//!   `RemoveCommonBuffs`, out of the party.
//! - **A round** (`GuildCombat1to1WarWait`, `GuildCombat1to1War`, `GuildCombat1to1WarResultCheck`): both k-th fighters there ->
//!   `{101, WarWaitTime, k}`, then (260, 252) / (260, 235), state 1, `{102, WarTime}` and `WarResult{201, own k-th}`; one
//!   absent -> the other wins at once with `WARNOOTHER`; both absent -> a draw at once. A death takes the one life
//!   (`PlayerLife`); the time up with equal lives is a draw; a fighter who logs out loses (`User.cpp:4205`). The winner gets
//!   `(int)WinChipNum` `II_CHP_RED` (a full bag: by mail, `WINCHIPPOST`) and the box `WARWIN`, the loser `WARLOST`, a draw
//!   `WARDRAW` to both. In the next pass `{103, 0}`, `WarResult{own result, own k-th, own wins, other wins}`, the caption
//!   `WINMSG` / `DRAWMSG` to everybody there, and both fighters back to the waiting area.
//! - **The end** (`GuildCombat1to1CloseWait`): after the longer line-up `{104, WarCloseWaitTime}`; the guild with more won
//!   rounds: the chips AGAIN to each fighter there, `WARGUILDWIN`, `WARGUILDWINCHIP`; `WARGUILDLOST`; equal `WARGUILDDRAW`,
//!   no chips. `GuildCombat1to1Close`: `{100, 0}`, Madrigal (6983, 3326). When every arena is closed the caption `ALLCLOSE`
//!   to everybody, `{0, 0}` to the guilds, the tenders gone.
//! - **Against the siege:** `IsGCTenderGuild` above; a 1:1 tenderer's siege window -> `ISGC1TO1TENDER` (`DPSrvr.cpp:7490`).
//! - **In an arena** (`IsPossibleUser`): no party (`CANNOT_PARTY`), trade (`CANNOT_TRADE`), friend request
//!   (`CANNOT_FRIENDADD`), blinkwing (`NOBLINKWING`); only two fighters in state 1 can hit each other
//!   (`IsGuildCombatTarget`); a death costs no EXP and the revival fills the HP (`m_bGuildCombat`, `DPSrvr.cpp:1093`).
//! - Logging in inside an arena world: Madrigal (6983, 3330) (`DPDatabaseClient.cpp:1131`).
//!
//! A win streak (named in the issue) does not exist in retail's 1:1 combat: no table, message or rule counts one; what is
//! counted is the rounds won.
//!
//! Upstream's choices kept (accepted as fixes): a line-up with a non-member or with a fighter twice is refused silently
//! (retail took any id); `TeleportToNpc` only for a living fighter (retail: anybody, free); only the death of the fighter
//! whose round runs counts (retail re-ran the check for any member's death); the siege's BID is refused too, not only its
//! window; a tenderer may not lose a member while the event runs (retail: its client only) and may not dissolve the guild
//! (upstream's own rule: retail has none, its client checks only the siege's `m_bRequest`, `WndGuildTabInfo.cpp:75`); any
//! killer counts for a fighter's death (retail queued only deaths by a player, `CWorld::OnDie`); `TeleportToStage` drops a
//! dead fighter silently (retail teleported anyone); the
//! time to the opening comes from the schedule (the Lua's `GetRemainNextTime` answers the same outside the opening minute);
//! `CANNOT_PARTY` / `_TRADE` / `_FRIENDADD` come as a `DefinedText` of the same text (retail `AddText`); a k-th fighter
//! beyond the line-up is id 0 (retail `NULL_ID`).
//!
//! Stand-ins, named: `/bq` + `/eq QUEST_CREGUILD`, `/gg`, `/ci`, `/lv` (a level 29), `/ok` (one-hit kills), `/goto`
//! (`travel::to_player`, the exit portal), `Actor::skip` (the event's timers, the tick clock), `Actor::leave` (the logout).
//! Not covered: more than one life (`PlayerLife` is 1, so "more lives left" at the time up cannot happen), how evenly the
//! pairing draws, the state after a server restart (only the order of the stored tenders is), the dialogs and menus of the two managers (the client's), tickets, return scrolls, stalls
//! and the friend summon inside an arena, an event switched off while it runs, the GM commands.
//!
//! Breaks (`tools/breaks/sets/guild_combat_1to1.py`: `gc1_tender`, `gc1_match`, `gc1_pairs`): all red at their check.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor -E
//! 'test(/^guild_combat_1to1::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::{count_of, gm, gold, guild_of, level_to, party_of, set_gold, tid};
use common::must;
use common::siege::{
    Clock, DAY_MS, Settings, TPS, gcs, guild_at, lines, ranking as siege_ranking, refused_line,
    spawn, text,
};
use flyff_common::GuildId;
use flyff_game::admin::map::EntityKind;
use flyff_game::social::gc1to1::Gc1to1Service;
use flyff_proto::pb;
use flyff_proto::pb::defined_text::Display;
use flyff_proto::pb::guild_combat::Sub;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{
    combat, friends, gc1to1, guild, instance, items, mail, party, siege, stats, trade, travel,
};
use ours_actor::{Actor, Failure, Host, Report};
use ours_testkit::TestServer;

/// `WI_WORLD_GUILDWAR1TO1_0` (`defineWorld.h`).
const ARENA_0: u32 = 241;
/// The waiting areas of position 0 and 1 (x, y, z; `x` and `z` get `xRandom(4) - 2`).
const WAIT: [(f32, f32, f32); 2] = [(256.0, 90.0, 277.0), (272.0, 90.0, 212.0)];
/// The fight spots.
const FIGHT: [(f32, f32, f32); 2] = [(260.0, 75.0, 252.0), (260.0, 75.0, 235.0)];

// ---- GuildCombat1TO1.lua -------------------------------------------------------------------------------------------

/// `GuildCombat1TO1.lua`, read here.
struct Script {
    min_penya: i32,
    guild_level: usize,
    min_guilds: usize,
    max_guilds: usize,
    min_players: usize,
    max_players: usize,
    min_level: i32,
    cancel_rate: i32,
    fail_rate: i32,
    lineup_ms: i32,
    entrance_ms: i32,
    wait_ms: i32,
    war_ms: i32,
    close_ms: i32,
    /// `(int)WinChipNum`.
    chips: i32,
    /// `OPENTIME[1]`: (day 1..7 = Sunday..Saturday, hour, minute).
    open: (i64, i64, i64),
}

impl Script {
    fn read() -> Script {
        let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
        let b = std::fs::read(std::path::Path::new(&dir).join("GuildCombat1TO1.lua")).unwrap();
        let s = String::from_utf8_lossy(&b).into_owned();
        let value = |k: &str| -> String {
            s.lines()
                .filter_map(|l| l.split("--").next())
                .filter_map(|l| l.split_once('='))
                .find(|(name, _)| name.trim() == k)
                .unwrap_or_else(|| panic!("GuildCombat1TO1.lua: no {k}"))
                .1
                .trim()
                .to_owned()
        };
        let num = |k: &str| -> i32 { value(k).parse().unwrap() };
        let size = |k: &str| -> usize { value(k).parse().unwrap() };
        assert_eq!(num("PlayerLife"), 1, "one life a round");
        assert_eq!(
            value("WinChipNum"),
            "MinJoinPenya * 0.9 * 0.00001 / MaxJoinPlayer"
        );
        assert!(!s.contains("OPENTIME[2]"), "one opening a week");
        let t = value("OPENTIME[1]");
        let t = t.trim_matches('"');
        let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
            .iter()
            .position(|d| t.starts_with(d))
            .unwrap();
        let (h, m) = t[4..].split_once(':').unwrap();
        Script {
            min_penya: num("MinJoinPenya"),
            guild_level: size("MinGuildLevel"),
            min_guilds: size("MinJoinGuild"),
            max_guilds: size("MaxJoinGuild"),
            min_players: size("MinJoinPlayer"),
            max_players: size("MaxJoinPlayer"),
            min_level: num("MinJoinPlayerLevel"),
            cancel_rate: num("CancelReturnRate"),
            fail_rate: num("FailReturnRate"),
            lineup_ms: num("MemberLineUpTime"),
            entrance_ms: num("EntranceWaitTime"),
            wait_ms: num("WarWaitTime"),
            war_ms: num("WarTime"),
            close_ms: num("WarCloseWaitTime"),
            chips: (f64::from(num("MinJoinPenya")) * 0.9 * 0.00001
                / f64::from(num("MaxJoinPlayer"))) as i32,
            open: (
                i64::try_from(day).unwrap() + 1,
                h.parse().unwrap(),
                m.parse().unwrap(),
            ),
        }
    }

    /// `GetRemainNextTime` before this week's opening: seconds from the clock to `OPENTIME[1]`.
    fn remain_s(&self, now_ms: i64) -> i32 {
        let days = now_ms.div_euclid(DAY_MS);
        let wday = (days + 4).rem_euclid(7); // 1970-01-01 was a Thursday
        let s = now_ms.rem_euclid(DAY_MS) / 1000;
        let (d, h, m) = self.open;
        i32::try_from((d - 1 - wday) * 86_400 + h * 3600 + m * 60 - s).unwrap()
    }
}

/// `(int)( nPenya * ( (float)nRate / 100 ) )`, single precision.
fn refund(penya: i32, rate: i32) -> i32 {
    (penya as f32 * (rate as f32 / 100.0f32)) as i32
}

/// A VS19 server in UTC with the 1:1 guild combat on.
fn start() -> Option<TestServer> {
    start_pk(false)
}

/// [`start`] with the PK tokens of VS19's `WorldServer.ini` (`EVE_PK`, `EVE_PKCOST`) by `pk`.
fn start_pk(pk: bool) -> Option<TestServer> {
    common::start_with(&[
        ("server.timezone", toml::Value::String("UTC".to_owned())),
        ("events.guild_combat_1to1", toml::Value::Boolean(true)),
        ("events.pk", toml::Value::Boolean(pk)),
        ("events.pk_cost", toml::Value::Boolean(pk)),
    ])
}

// ---- what an actor heard ---------------------------------------------------------------------------------------------

/// The log's end now, everything sent so far taken in.
fn mark(a: &mut Actor<'_>) -> usize {
    must(a.drain());
    a.log.len()
}

fn pick<T>(a: &mut Actor<'_>, mark: usize, f: impl Fn(&Msg) -> Option<T>) -> Vec<(u64, T)> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| f(&e.msg).map(|t| (e.tick, t)))
        .collect()
}

fn plain<T>(v: Vec<(u64, T)>) -> Vec<T> {
    v.into_iter().map(|(_, t)| t).collect()
}

/// The big captions of the 1:1 combat (`SendCaption`; other events of the same minute, the Secret Room's and the tax's,
/// are left out).
fn captions(a: &mut Actor<'_>, mark: usize) -> Vec<String> {
    let ours: Vec<String> = ["NOGAME", "OPEN", "LINEUP", "ALLCLOSE"]
        .iter()
        .map(|n| text(a, &format!("TID_GAME_GUILDCOMBAT1TO1_{n}"), &[]))
        .collect();
    plain(pick(a, mark, |m| match m {
        Msg::Caption(c) if !c.small && ours.contains(&c.text) => Some(c.text.clone()),
        _ => None,
    }))
}

/// The small captions (`AddDefinedCaption( TRUE, .. )`).
fn small(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    plain(pick(a, mark, |m| match m {
        Msg::DefinedText(t) if t.display == Display::CaptionSmall as i32 => {
            Some((t.tid as u32, t.args.clone()))
        }
        _ => None,
    }))
}

/// The defined texts that are no captions (`AddDefinedText`).
fn defined(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    plain(pick(a, mark, |m| match m {
        Msg::DefinedText(t) if t.display != Display::CaptionSmall as i32 => {
            Some((t.tid as u32, t.args.clone()))
        }
        _ => None,
    }))
}

/// The message boxes (`AddDiagText`).
fn boxes(a: &mut Actor<'_>, mark: usize) -> Vec<String> {
    must(a.drain());
    lines(a, mark)
        .into_iter()
        .filter(|(k, _)| *k == 2)
        .map(|(_, t)| t)
        .collect()
}

/// The `Gc1to1NowState`s.
fn states(a: &mut Actor<'_>, mark: usize) -> Vec<(u64, pb::Gc1to1NowState)> {
    pick(a, mark, |m| match m {
        Msg::Gc1to1NowState(s) => Some(s.clone()),
        _ => None,
    })
}

/// [`states`] as (state, time).
fn codes(a: &mut Actor<'_>, mark: usize) -> Vec<(i32, i32)> {
    states(a, mark)
        .into_iter()
        .map(|(_, s)| (s.state, s.time_ms))
        .collect()
}

/// The `Gc1to1WarResult`s: (tick, (state, k-th fighter, own wins, other wins)).
fn results(a: &mut Actor<'_>, mark: usize) -> Vec<(u64, (i32, u32, i32, i32))> {
    pick(a, mark, |m| match m {
        Msg::Gc1to1WarResult(r) => Some((r.state, r.id_player, r.win_count0, r.win_count1)),
        _ => None,
    })
}

/// The combat states `a` got for itself.
fn my_states(a: &mut Actor<'_>, mark: usize) -> Vec<i32> {
    let me = a.obj_id;
    gcs(a, mark, |s| match s {
        Sub::GcUserState(u) if u.mover_obj_id == me => Some(u.state),
        _ => None,
    })
}

/// The tender window `a` is shown: (own tender, minimum).
fn window(a: &mut Actor<'_>) -> Option<(i32, i32)> {
    let m = mark(a);
    must(gc1to1::window(a));
    plain(pick(a, m, |m| match m {
        Msg::Gc1to1TenderOpenWndNtf(w) => Some((w.my_penya, w.join_penya)),
        _ => None,
    }))
    .pop()
}

/// The ranking `a` is shown: (own guild's tender, its rank, seconds to the opening, the guilds in rank order).
fn view(a: &mut Actor<'_>) -> Option<(i32, i32, i32, Vec<u32>)> {
    let m = mark(a);
    must(gc1to1::view(a));
    plain(pick(a, m, |m| match m {
        Msg::Gc1to1TenderViewNtf(v) => Some((v.penya, v.ranking, v.remain_s, v.guilds.clone())),
        _ => None,
    }))
    .pop()
}

/// The line-up window `a` is shown: (level, min, max, stored ids).
fn lineup_window(a: &mut Actor<'_>) -> Option<(i32, i32, i32, Vec<u32>)> {
    let m = mark(a);
    must(gc1to1::lineup_window(a));
    plain(pick(a, m, |m| match m {
        Msg::Gc1to1MemberLineUpOpenWndNtf(w) => {
            Some((w.min_level, w.min_players, w.max_players, w.ids.clone()))
        }
        _ => None,
    }))
    .pop()
}

/// The tenders in rank order as upstream's panel has them.
fn tenders(a: &mut Actor<'_>) -> Vec<(u32, i32)> {
    must(gc1to1::panel(a))
        .tenders
        .iter()
        .map(|t| (t.guild.id, t.penya))
        .collect()
}

/// The tenders in rank order as the next start would load them: upstream's own load over the stored rows.
fn stored(server: &TestServer) -> Vec<(u32, i32)> {
    let persist = Host::persist(server);
    persist
        .flush_blocking(std::time::Duration::from_secs(30))
        .unwrap();
    let load = persist
        .read_blocking(flyff_db::repo::siege::load_gc1to1)
        .unwrap();
    Gc1to1Service::load(&load, &flyff_db::MetaCounters::default())
        .tenders()
        .iter()
        .map(|t| (t.guild.0, t.penya))
        .collect()
}

/// The failed tenders that can still be claimed.
fn failed(a: &mut Actor<'_>) -> Vec<(u32, i32)> {
    must(gc1to1::panel(a))
        .failed
        .iter()
        .map(|t| (t.guild.id, t.penya))
        .collect()
}

/// The event's state.
fn state(a: &mut Actor<'_>) -> i32 {
    must(gc1to1::panel(a)).state_code
}

/// Sends a request and asserts that `a` got exactly the text `name` with `args`, and that no penya and no tender moved.
fn refused<'s>(
    a: &mut Actor<'s>,
    name: &str,
    args: &[&str],
    f: impl FnOnce(&mut Actor<'s>) -> Result<Report, Failure>,
) {
    let want = (
        tid(a, name),
        args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
    );
    let before = (gold(a), tenders(a), failed(a));
    let m = mark(a);
    must(f(a));
    assert_eq!(defined(a, m), vec![want], "{}: {name}", a.name);
    assert_eq!(
        (gold(a), tenders(a), failed(a)),
        before,
        "{}: {name}: nothing moved",
        a.name
    );
}

/// Sends a request and asserts that nothing at all comes back and nothing moved.
fn silent<'s>(
    a: &mut Actor<'s>,
    why: &str,
    f: impl FnOnce(&mut Actor<'s>) -> Result<Report, Failure>,
) {
    let before = (gold(a), tenders(a), failed(a));
    let m = mark(a);
    must(f(a));
    assert_eq!(defined(a, m), Vec::new(), "{}: {why}", a.name);
    assert_eq!(boxes(a, m), Vec::<String>::new(), "{}: {why}", a.name);
    assert_eq!(
        (gold(a), tenders(a), failed(a)),
        before,
        "{}: {why}",
        a.name
    );
}

/// Sends a request that moves penya: asserts the box and the purse after.
fn paid<'s>(
    a: &mut Actor<'s>,
    want_box: &str,
    want_gold: i64,
    f: impl FnOnce(&mut Actor<'s>) -> Result<Report, Failure>,
) {
    let m = mark(a);
    must(f(a));
    assert_eq!(boxes(a, m), vec![want_box.to_owned()], "{}", a.name);
    assert_eq!(
        i64::try_from(gold(a)).unwrap(),
        want_gold,
        "{}: {want_box}",
        a.name
    );
}

// ---- the clock ----------------------------------------------------------------------------------------------------------

/// Crosses the opening minute (of next week when `next_week`): nothing ten seconds before it, then what `out` got as big
/// captions ten seconds into it.
fn cross_opening(
    clock: &mut Clock,
    out: &mut Actor<'_>,
    s: &Script,
    next_week: bool,
) -> Vec<String> {
    let (d, h, m) = s.open;
    if next_week {
        clock.ms += 7 * DAY_MS;
    }
    clock.set(d, h, m - 1, 50);
    let k = mark(out);
    must(out.wait_ticks(30));
    let early = (captions(out, k), state(out));
    assert_eq!(
        early,
        (Vec::new(), 0),
        "nothing a minute before the opening"
    );
    let k = mark(out);
    clock.set(d, h, m, 10);
    must(out.wait_ticks(30));
    captions(out, k)
}

/// A timer of `ms` that began at tick `began` ends with the state `code` at `a`: not a second before its end, and
/// within the pass after it (the event runs once a second). Returns the tick the state came in and its message.
fn timed(
    clock: &mut Clock,
    a: &mut Actor<'_>,
    began: u64,
    ms: i32,
    code: i32,
) -> (u64, pb::Gc1to1NowState) {
    let len = u64::try_from(ms).unwrap() / 1000 * TPS;
    let k = mark(a);
    let now = a.now();
    assert!(
        began + len - 2 * TPS >= now,
        "the timer before {code} is over"
    );
    // a skip runs ONE tick at its end: a deadline that passed inside the jump would only fire after it. So the jump
    // stops two seconds short and the last-but-one second runs tick by tick: an early deadline fires there.
    clock.skip(a, began + len - 2 * TPS - now);
    must(a.wait_ticks(u32::try_from(TPS).unwrap()));
    assert!(
        states(a, k).iter().all(|(_, s)| s.state != code),
        "{}: {code} a second before its {ms} ms",
        a.name
    );
    let (t, s) = until(a, k, code, 3 * TPS);
    let took = t - began;
    assert!(
        took + 1 >= len && took <= len + TPS + 2,
        "{code} after {took} ticks, {ms} ms are {len}"
    );
    (t, s)
}

/// [`timed`] by upstream's panel, for a step nobody is told of: the event's state goes from `from` to `to` `ms` after
/// `began`, within the pass after. Returns the tick it changed.
fn phase(clock: &mut Clock, a: &mut Actor<'_>, began: u64, ms: i32, from: i32, to: i32) -> u64 {
    let len = u64::try_from(ms).unwrap() / 1000 * TPS;
    let now = a.now();
    // as in `timed`: the last-but-one second tick by tick
    clock.skip(a, began + len - 2 * TPS - now);
    must(a.wait_ticks(u32::try_from(TPS).unwrap()));
    assert_eq!(state(a), from, "{from} a second before its {ms} ms");
    for _ in 0..3 * TPS {
        must(a.tick());
        if state(a) == to {
            let took = a.now() - began;
            assert!(
                took + 1 >= len && took <= len + TPS + 3,
                "{to} after {took} ticks, {ms} ms are {len}"
            );
            return a.now();
        }
    }
    panic!("no state {to} after {from}");
}

/// Ticks until `a` got the state `code` since `mark`.
fn until(a: &mut Actor<'_>, mark: usize, code: i32, max: u64) -> (u64, pb::Gc1to1NowState) {
    for _ in 0..max {
        if let Some(s) = states(a, mark).into_iter().find(|(_, s)| s.state == code) {
            return s;
        }
        must(a.tick());
    }
    panic!("{}: no state {code} in {max} ticks", a.name);
}

/// Runs the event to its end without looking (nobody in the arenas).
fn run_out(clock: &mut Clock, out: &mut Actor<'_>) {
    for _ in 0..200 {
        let p = must(gc1to1::panel(out));
        if p.state_code == 0 {
            return;
        }
        let left = u64::from(p.remaining_ms / 1000).clamp(1, 3_000);
        clock.skip(out, left * TPS);
        must(out.wait_ticks(u32::try_from(TPS).unwrap()));
    }
    panic!("the event never closed");
}

// ---- places ---------------------------------------------------------------------------------------------------------------

/// (world, x, y, z) as the server has it.
fn place(a: &mut Actor<'_>) -> (u32, f32, f32, f32) {
    let id = a.obj_id;
    let d = must(a.inspect_object(id));
    (d.world, d.x, d.y, d.z)
}

/// `a` stands in the waiting area of `side` in `world` (`xRandom(4) - 2` = -2..=1 on x and z).
fn waits(a: &mut Actor<'_>, world: u32, side: usize) {
    let p = place(a);
    let w = WAIT[side];
    assert!(
        p.0 == world && (-2.1..=1.1).contains(&(p.1 - w.0)) && (-2.1..=1.1).contains(&(p.3 - w.2)),
        "{}: {p:?}, the waiting area is {w:?} in {world}",
        a.name
    );
}

/// `a` stands at the fight spot of `side` in `world`.
fn fights(a: &mut Actor<'_>, world: u32, side: usize) {
    let p = place(a);
    let w = FIGHT[side];
    assert!(
        p.0 == world && (p.1 - w.0).abs() < 0.6 && (p.3 - w.2).abs() < 0.6 && p.2 < 85.0,
        "{}: {p:?}, the fight spot is {w:?} in {world}",
        a.name
    );
}

/// `a` stands at `(x, z)` in Madrigal.
fn in_madrigal(a: &mut Actor<'_>, x: f32, z: f32) {
    let p = place(a);
    assert!(
        p.0 == 1 && (p.1 - x).abs() < 1.0 && (p.3 - z).abs() < 1.0,
        "{}: {p:?}, not Madrigal ({x}, {z})",
        a.name
    );
}

fn ids(g: &[Actor<'_>]) -> Vec<u32> {
    g.iter().map(|a| a.character.0).collect()
}

fn crew<'h>(server: &'h TestServer, names: &[&str]) -> Vec<Actor<'h>> {
    names.iter().map(|n| spawn(server, n)).collect()
}

// ---- the tests ------------------------------------------------------------------------------------------------------------

/// The tender and its refusals, the rank of equal amounts, the cancel, the siege against the 1:1 combat, a Saturday
/// with too few guilds, one with three (the odd one fails and claims 98 %), an event without a line-up to its end, and a
/// refund forfeited at the next opening time.
#[test]
fn tenders_ranking_refunds_and_openings() {
    let Some(server) = start() else { return };
    let s = Script::read();
    let gc = Settings::read();
    let mut clock = Clock::freeze(&server);
    let lv = s.guild_level;
    assert!(
        lv >= gc.guild_level,
        "setup: a 1:1 guild may bid for the siege"
    );
    let mut ravens = crew(&server, &["Rex", "Ria", "Rob"]);
    let mut bears = crew(&server, &["Cal", "Bea", "Ben"]);
    let mut wolves = crew(&server, &["Wes", "Wil", "Wyn"]);
    let mut out = spawn(&server, "Outis");
    let rg = guild_at(&mut ravens, "Ravens", lv);
    let bg = guild_at(&mut bears, "Bears", lv);
    let wg = guild_at(&mut wolves, "Wolves", lv - 1);
    let [rex, ria, rob] = &mut ravens[..] else {
        panic!()
    };
    let cal = &mut bears[0];
    let [wes, wil, _] = &mut wolves[..] else {
        panic!()
    };
    let base = s.min_penya;
    let lv_s = lv.to_string();

    // the managers of `WdMadrigal.dyo`
    for key in ["MaFl_Annie", "MaFl_Amos"] {
        assert!(
            must(out.find(key))
                .iter()
                .any(|h| h.kind == EntityKind::Npc && h.world == 1),
            "{key} stands in Madrigal"
        );
    }

    // ---- nothing tendered ----
    assert_eq!(
        view(&mut out),
        Some((0, 0, s.remain_s(clock.ms), Vec::new())),
        "an empty ranking, the time to OPENTIME"
    );
    silent(cal, "a cancel without a tender", gc1to1::cancel);
    refused(
        cal,
        "TID_GAME_GUILDCOMBAT1TO1_NOTRETURNGUILD",
        &[],
        gc1to1::claim,
    );

    // ---- who may tender ----
    let notmaster = "TID_GAME_GUILDCOMBAT1TO1_NOTMASTER";
    set_gold(ria, 2 * u64::try_from(base).unwrap());
    set_gold(&mut out, 2 * u64::try_from(base).unwrap());
    for a in [&mut *ria, &mut out] {
        refused(a, notmaster, &[], gc1to1::window);
        refused(a, notmaster, &[], |a| gc1to1::tender(a, base));
        refused(a, notmaster, &[], gc1to1::cancel);
        refused(a, notmaster, &[], gc1to1::claim);
    }
    let low = "TID_GAME_GUILDCOMBAT1TO1_LOWGUILDLEVEL";
    set_gold(wes, u64::try_from(base).unwrap());
    refused(wes, low, &[&lv_s], gc1to1::window);
    refused(wes, low, &[&lv_s], |a| gc1to1::tender(a, base));

    // ---- an active siege bid ----
    let in_siege = "TID_GAME_GUILDCOMBAT1TO1_ISGCTENDER";
    set_gold(rex, u64::from(gc.join_penya) + 200_000_000);
    must(siege::bid(rex, gc.join_penya));
    assert_eq!(
        siege_ranking(rex),
        vec![(rg.0, gc.join_penya)],
        "setup: Ravens bid for the siege"
    );
    refused(rex, in_siege, &[], gc1to1::window);
    refused(rex, in_siege, &[], |a| gc1to1::tender(a, base));
    // the tender asks for the siege before the master, the window after
    refused(ria, in_siege, &[], |a| gc1to1::tender(a, base));
    refused(ria, notmaster, &[], gc1to1::window);
    must(siege::cancel(rex));
    assert!(siege_ranking(rex).is_empty(), "setup: the bid withdrawn");
    assert_eq!(window(rex), Some((0, base)), "no siege bid: the window");

    // ---- the amount ----
    let limit = "TID_GAME_GUILDCOMBAT1TO1_LIMIT_MIN";
    refused(rex, limit, &[], |a| gc1to1::tender(a, base - 1));
    refused(rex, limit, &[], |a| gc1to1::tender(a, -1));
    let purse = i64::from(base) + 30_000_000;
    set_gold(rex, u64::try_from(purse).unwrap());
    let lack = "TID_GAME_LACKMONEY";
    let over = i32::try_from(purse + 1).unwrap();
    refused(rex, lack, &[], |a| gc1to1::tender(a, over));

    // ---- Ravens tender first, Bears more; Ravens raise to the same amount ----
    assert!(
        rg.0 < bg.0,
        "setup: a tie by id or by the first tender would put Ravens first"
    );
    let big = 123_456_789; // a float rounds it
    assert!(big > base && i64::from(big) <= purse);
    let line = text(
        rex,
        "TID_GAME_GUILDCOMBAT1TO1_TENDERPENYA",
        &[&base.to_string()],
    );
    paid(rex, &line, purse - i64::from(base), |a| {
        gc1to1::tender(a, base)
    });
    clock.refreeze(5);
    set_gold(cal, u64::try_from(big).unwrap());
    let line = text(
        cal,
        "TID_GAME_GUILDCOMBAT1TO1_TENDERPENYA",
        &[&big.to_string()],
    );
    paid(cal, &line, 0, |a| gc1to1::tender(a, big));
    assert_eq!(window(cal), Some((big, base)), "the own tender shown");
    assert_eq!(tenders(rex), vec![(bg.0, big), (rg.0, base)]);
    let more = "TID_GAME_GUILDCOMBAT1TO1_MORE_CURRENT_REQUEST";
    refused(rex, more, &[], |a| gc1to1::tender(a, base));
    refused(rex, lack, &[], |a| gc1to1::tender(a, over));
    // in the SAME second (the clock is frozen): the arrival decides, not the time or the guild id (#128)
    let line = text(
        rex,
        "TID_GAME_GUILDCOMBAT1TO1_MORETENDER",
        &[&(big - base).to_string(), &big.to_string()],
    );
    paid(rex, &line, purse - i64::from(big), |a| {
        gc1to1::tender(a, big)
    });
    refused(rex, more, &[], |a| gc1to1::tender(a, big - 1));
    let remain = s.remain_s(clock.ms);
    assert_eq!(
        view(ria),
        Some((big, 2, remain, vec![bg.0, rg.0])),
        "raised to the same amount: behind Bears; a member sees the guild's tender"
    );
    assert_eq!(
        stored(&server),
        vec![(bg.0, big), (rg.0, big)],
        "the same order after a restart"
    );
    assert_eq!(
        view(&mut out),
        Some((0, 0, remain, vec![bg.0, rg.0])),
        "an outsider: the guilds only"
    );

    // ---- the siege refuses a 1:1 tenderer ----
    let in_gc1 = "TID_GAME_GUILDCOMBAT1TO1_ISGC1TO1TENDER";
    refused(rex, in_gc1, &[], siege::window);
    set_gold(cal, u64::from(gc.join_penya));
    refused(cal, in_gc1, &[], |a| siege::bid(a, gc.join_penya)); // upstream's FIX: retail the window only
    assert!(siege_ranking(rex).is_empty());
    // upstream's server rule: no dissolving with a tender
    refused(
        rex,
        "TID_GAME_GUILDCOMBAT_NOT_DISSOLVE_GUILD",
        &[],
        guild::destroy,
    );
    assert_eq!(guild_of(rex, rex.character.0), Some(rg));

    // ---- the cancel ----
    set_gold(cal, 2_147_000_000);
    refused(cal, "TID_GAME_LACKSPACE", &[], gc1to1::cancel);
    set_gold(cal, 1_000);
    let back = refund(big, s.cancel_rate);
    assert_ne!(
        i64::from(back),
        i64::from(big) * i64::from(s.cancel_rate) / 100,
        "setup: single precision shows"
    );
    let line = text(
        cal,
        "TID_GAME_GUILDCOMBAT1TO1_CANCELTENDER",
        &[&back.to_string()],
    );
    paid(cal, &line, 1_000 + i64::from(back), gc1to1::cancel);
    assert_eq!(tenders(rex), vec![(rg.0, big)], "Bears out of the ranking");
    silent(cal, "a second cancel", gc1to1::cancel);
    // a new tender after a cancel pays in full and goes behind the equal one, in the same second too
    set_gold(cal, u64::try_from(big).unwrap());
    must(gc1to1::tender(cal, big));
    assert_eq!(gold(cal), 0);
    assert_eq!(
        tenders(rex),
        vec![(rg.0, big), (bg.0, big)],
        "Bears lost the first place with the cancel"
    );
    must(gc1to1::cancel(cal));

    // ---- Saturday with one tender ----
    assert!(s.min_guilds > 1);
    let k = mark(rex);
    let nogame = text(&out, "TID_GAME_GUILDCOMBAT1TO1_NOGAME", &[]);
    assert_eq!(
        cross_opening(&mut clock, &mut out, &s, false),
        vec![nogame.clone()],
        "too few guilds: NOGAME to everybody"
    );
    assert_eq!(state(&mut out), 0, "still closed");
    assert_eq!(tenders(rex), vec![(rg.0, big)], "the tender stays");
    assert!(codes(rex, k).is_empty(), "no state for the tenderer");

    // ---- next Saturday with three: the odd last one fails ----
    level_to(wes, wg, lv);
    let third = 112_345_678; // a float rounds it
    assert!(third > base && third < big);
    set_gold(cal, u64::try_from(big).unwrap());
    must(gc1to1::tender(cal, big));
    set_gold(wes, u64::try_from(third).unwrap());
    must(gc1to1::tender(wes, third));
    assert_eq!(
        tenders(rex),
        vec![(rg.0, big), (bg.0, big), (wg.0, third)],
        "setup: three tenders"
    );
    let ks = [mark(rex), mark(ria), mark(cal), mark(wes), mark(wil)];
    let open = text(&out, "TID_GAME_GUILDCOMBAT1TO1_OPEN", &[]);
    let lineup = text(&out, "TID_GAME_GUILDCOMBAT1TO1_LINEUP", &[]);
    let k = mark(&mut out);
    assert_eq!(
        cross_opening(&mut clock, &mut out, &s, true),
        vec![open.clone(), lineup.clone()]
    );
    let opened = vec![(1, s.lineup_ms)];
    assert_eq!(codes(rex, ks[0]), opened, "a master: the line-up time");
    assert_eq!(codes(ria, ks[1]), opened, "every member");
    assert_eq!(codes(cal, ks[2]), opened);
    assert!(codes(wes, ks[3]).is_empty() && codes(wil, ks[4]).is_empty());
    assert!(codes(&mut out, k).is_empty(), "nobody else");
    let fail = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_FAILTENDER");
    assert_eq!(defined(wes, ks[3]), vec![(fail, Vec::new())]);
    assert!(defined(wil, ks[4]).is_empty(), "only the master is told");
    assert!(!defined(cal, ks[2]).iter().any(|t| t.0 == fail));
    assert_eq!(tenders(rex), vec![(rg.0, big), (bg.0, big)]);
    assert_eq!(failed(rex), vec![(wg.0, third)]);
    let t_open = states(rex, ks[0])[0].0;

    // ---- what a running event refuses ----
    let busy = text(&out, "TID_GAME_GUILDCOMBAT1TO1_NOTENDER", &[]);
    set_gold(rex, 100_000_000);
    refused_line(rex, 2, &busy, gc1to1::window);
    refused_line(rex, 2, &busy, gc1to1::view);
    refused_line(rex, 2, &busy, |a| gc1to1::tender(a, big + 1));
    refused_line(rex, 2, &busy, gc1to1::cancel);
    refused_line(&mut out, 2, &busy, gc1to1::view);
    assert_eq!(tenders(rex), vec![(rg.0, big), (bg.0, big)]);
    let out_obj = out.obj_id;
    let invited = |a: &mut Actor<'_>, k: usize| {
        !pick(a, k, |m| matches!(m, Msg::GuildInviteNtf(_)).then_some(())).is_empty()
    };
    let k = mark(&mut out);
    refused(
        rex,
        "TID_GAME_GUILDCOMBAT1TO1_NOT_INVITATION_GUILD",
        &[],
        |a| guild::invite(a, out_obj),
    );
    assert!(!invited(&mut out, k), "no invite from a tenderer");
    let rob_c = rob.character.0;
    refused(rob, "TID_GAME_GUILDCOMBAT1TO1_NOTLEAVEGUILD", &[], |a| {
        guild::remove(a, rob_c)
    });
    assert_eq!(guild_of(rex, rob_c), Some(rg), "still a member");
    must(guild::invite(wes, out_obj));
    assert!(invited(&mut out, k), "control: the failed guild invites");

    // ---- the failed tender's 98 % ----
    refused(wil, notmaster, &[], gc1to1::claim);
    set_gold(wes, 2_147_000_000);
    refused(wes, "TID_GAME_LACKSPACE", &[], gc1to1::claim);
    set_gold(wes, 7);
    let back = refund(third, s.fail_rate);
    assert_ne!(
        i64::from(back),
        i64::from(third) * i64::from(s.fail_rate) / 100,
        "setup: single precision shows"
    );
    let line = text(
        wes,
        "TID_GAME_GUILDCOMBAT1TO1_FAILRETURN",
        &[&back.to_string()],
    );
    paid(wes, &line, 7 + i64::from(back), gc1to1::claim);
    let noreturn = "TID_GAME_GUILDCOMBAT1TO1_NOTRETURNGUILD";
    refused(wes, noreturn, &[], gc1to1::claim);
    refused(rex, noreturn, &[], gc1to1::claim);

    // ---- no line-up: the event runs to its end ----
    let k = mark(ria);
    let (t, st) = timed(&mut clock, rex, t_open, s.lineup_ms, 3);
    assert_eq!(st.time_ms, 0, "a master who does not fight: {{3, 0}}");
    assert!(codes(ria, k).is_empty(), "a member who does not: nothing");
    assert_eq!(state(rex), 2, "the entrance time");
    refused_line(&mut out, 2, &busy, gc1to1::view);
    // empty line-ups: no round at all; the close wait runs, then everything closes
    let t = phase(&mut clock, rex, t, s.entrance_ms, 2, 3);
    let k = mark(&mut out);
    let kr = mark(ria);
    let (_, st) = timed(&mut clock, rex, t, s.close_ms, 0);
    assert_eq!(st.time_ms, 0);
    must(out.wait_ticks(2));
    assert_eq!(
        captions(&mut out, k),
        vec![text(&out, "TID_GAME_GUILDCOMBAT1TO1_ALLCLOSE", &[])]
    );
    assert_eq!(codes(ria, kr), vec![(0, 0)], "{{0, 0}} to every member");
    assert_eq!(state(&mut out), 0);
    assert!(tenders(rex).is_empty(), "the tenders are spent");
    set_gold(rex, 5);
    silent(rex, "nothing back for a guild that was in", gc1to1::cancel);

    // ---- a third event: Bears fail and do not claim; the next opening time forfeits the refund ----
    for (a, p) in [
        (&mut *rex, base + 2),
        (&mut *wes, base + 1),
        (&mut *cal, base),
    ] {
        set_gold(a, u64::try_from(p).unwrap());
        must(gc1to1::tender(a, p));
    }
    assert_eq!(
        tenders(rex),
        vec![(rg.0, base + 2), (wg.0, base + 1), (bg.0, base)],
        "a spent or refunded guild tenders again"
    );
    assert_eq!(
        cross_opening(&mut clock, &mut out, &s, true),
        vec![open, lineup]
    );
    run_out(&mut clock, &mut out);
    assert_eq!(failed(rex), vec![(bg.0, base)], "Bears may still claim");
    assert_eq!(
        cross_opening(&mut clock, &mut out, &s, true),
        vec![nogame],
        "no tender at all: NOGAME"
    );
    assert!(failed(rex).is_empty(), "forfeited");
    refused(cal, noreturn, &[], gc1to1::claim);
}

/// The line-up and its refusals, the entrance, seven rounds (a kill, the time up, a logout, an absent fighter, two absent
/// ones, a kill with a full bag, the longer line-up), the result, the chips and the way back; then a second event that
/// ends in a draw.
#[test]
fn lineup_rounds_result_and_chips() {
    // `EVE_PKCOST` on: a death by a player's hand costs EXP (`m_bLastPK` FALSE), unless `m_bGuildCombat` spares it
    let Some(server) = start_pk(true) else { return };
    let s = Script::read();
    let mut clock = Clock::freeze(&server);
    let lv = s.guild_level;
    // Ravens: Rex the master (does not fight), Kip a kingpin, the rookies, Low (level 29), four more rookies (so that
    // more than MaxJoinPlayer fighters can all be valid members)
    let mut ravens = crew(
        &server,
        &[
            "Rex", "Kip", "Rae", "Rob", "Roy", "Ryn", "Ray", "Rio", "Low", "Rhi", "Rua", "Rud",
            "Rye",
        ],
    );
    let mut wolves = crew(&server, &["Wes", "Wil", "Wyn", "Wat", "Wob", "Wiz"]);
    let mut out = spawn(&server, "Outis");
    let rg = guild_at(&mut ravens, "Ravens", lv);
    let wg = guild_at(&mut wolves, "Wolves", lv);
    let r = ids(&ravens);
    let w = ids(&wolves);
    must(guild::member_level(&mut ravens[0], r[1], 1));
    gm(
        &mut ravens[8],
        &format!("/lv mercenary {}", s.min_level - 1),
    );
    assert_eq!(
        i64::from(must(ravens[8].detail()).level),
        i64::from(s.min_level - 1),
        "setup: Low"
    );
    // Wes has some EXP to lose
    gm(&mut wolves[0], "/teleport 1 6925 2995");
    gm(&mut wolves[0], "/ok");
    must(combat::hunt(&mut wolves[0], "MI_SKELWOLF", 1));
    let wes_exp = stats::progress(&wolves[0]).exp;
    assert!(wes_exp > 0, "setup: Wes has EXP");

    let nolineup = "TID_GAME_GUILDCOMBAT1TO1_NOLINEUP";
    let noenter = "TID_GAME_GUILDCOMBAT1TO1_NOENTRANCETIME";
    refused(&mut ravens[0], nolineup, &[], gc1to1::lineup_window);
    refused(&mut ravens[0], nolineup, &[], |a| {
        gc1to1::lineup(a, &r[1..8])
    });
    for (a, p) in [
        (&mut ravens[0], s.min_penya + 10),
        (&mut wolves[0], s.min_penya),
    ] {
        set_gold(a, u64::try_from(p).unwrap());
        must(gc1to1::tender(a, p));
    }
    let k = mark(&mut ravens[1]);
    assert_eq!(cross_opening(&mut clock, &mut out, &s, false).len(), 2);
    assert_eq!(state(&mut out), 1, "setup: the line-up time");
    let t_open = until(&mut ravens[1], k, 1, 1).0;

    // ---- the line-up's refusals ----
    let min_s = s.min_players.to_string();
    let nomakeup = "TID_GAME_GUILDCOMBAT1TO1_CANNOT_MAKEUP";
    let noauth = "TID_GAME_GUILDCOMBAT1TO1_NOLINEUPAUTH";
    let lowmin = "TID_GAME_GUILDCOMBAT1TO1_LOWMINPLAYER";
    let fighters: Vec<u32> = r[1..8].to_vec(); // Kip, Rae, Rob, Roy, Ryn, Ray, Rio
    let rookies: Vec<u32> = r[2..8].to_vec();
    assert_eq!(rookies.len(), s.min_players);
    let empty = Some((
        s.min_level,
        i32::try_from(s.min_players).unwrap(),
        i32::try_from(s.max_players).unwrap(),
        Vec::new(),
    ));
    refused(&mut out, nomakeup, &[], gc1to1::lineup_window);
    refused(&mut out, nomakeup, &[], |a| gc1to1::lineup(a, &fighters));
    refused(&mut ravens[2], noauth, &[], gc1to1::lineup_window);
    refused(&mut ravens[2], noauth, &[], |a| {
        gc1to1::lineup(a, &fighters)
    });
    // the number of fighters is asked before the rank
    refused(&mut ravens[2], lowmin, &[&min_s], |a| {
        gc1to1::lineup(a, &fighters[..s.min_players - 1])
    });
    let rex = &mut ravens[0];
    refused(rex, lowmin, &[&min_s], |a| {
        gc1to1::lineup(a, &fighters[..s.min_players - 1])
    });
    // members of level 30 or more only, the master among them: refused for the number alone
    let many: Vec<u32> = r
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 8)
        .map(|(_, c)| *c)
        .take(s.max_players + 1)
        .collect();
    assert_eq!(many.len(), s.max_players + 1, "setup: enough Ravens");
    silent(rex, "more than MaxJoinPlayer", |a| gc1to1::lineup(a, &many));
    let mut with_low = fighters.clone();
    with_low.push(r[8]);
    refused(
        rex,
        "TID_GAME_GUILDCOMBAT1TO1_LIMIT_LEVEL_NOTICE",
        &[],
        |a| gc1to1::lineup(a, &with_low),
    );
    refused(rex, "TID_GAME_GUILDCOMBAT1TO1_HAVENOT_MASTER", &[], |a| {
        gc1to1::lineup(a, &rookies)
    });
    // upstream's FIXes: retail took any id
    let mut foreign = fighters.clone();
    foreign.push(out.character.0);
    silent(rex, "an outsider (FIX)", |a| gc1to1::lineup(a, &foreign));
    let mut twice = fighters.clone();
    twice.push(r[1]);
    silent(rex, "a fighter twice (FIX)", |a| gc1to1::lineup(a, &twice));
    assert_eq!(lineup_window(rex), empty, "nothing stored so far");

    // ---- the master's line-up, then the kingpin's replaces it; an offline fighter (Ryn) passes ----
    must(ravens[5].leave());
    let complete = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_LINEUPCOMPLETE");
    let submit = |a: &mut Actor<'_>, list: &[u32]| {
        let k = mark(a);
        must(gc1to1::lineup(a, list));
        assert_eq!(defined(a, k), vec![(complete, Vec::new())], "{}", a.name);
        assert_eq!(
            lineup_window(a).map(|x| x.3),
            Some(list.to_vec()),
            "{}: stored in fight order",
            a.name
        );
    };
    let mut reversed = fighters.clone();
    reversed.reverse();
    submit(&mut ravens[0], &reversed);
    submit(&mut ravens[1], &fighters);
    submit(&mut wolves[0], &w);

    // ---- the entrance ----
    refused(&mut ravens[1], noenter, &[], gc1to1::to_stage);
    refused(&mut ravens[1], noenter, &[], gc1to1::to_npc);
    let ks = [
        mark(&mut ravens[0]),
        mark(&mut ravens[8]),
        mark(&mut wolves[5]),
    ];
    let k = mark(&mut ravens[1]);
    let (t_ent, st) = timed(&mut clock, &mut ravens[1], t_open, s.lineup_ms, 2);
    assert_eq!(
        (st.time_ms, st.members, st.enemy_guild),
        (s.entrance_ms, fighters.clone(), wg.0),
        "a fighter: the time, his line-up, the other guild"
    );
    let ent = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_ENTRANCETIME");
    assert_eq!(small(&mut ravens[1], k), vec![(ent, Vec::new())]);
    let st = until(&mut wolves[5], ks[2], 2, 1).1;
    assert_eq!((st.members, st.enemy_guild), (w.clone(), rg.0));
    assert_eq!(
        codes(&mut ravens[0], ks[0]),
        vec![(3, 0)],
        "Rex does not fight"
    );
    assert!(small(&mut ravens[0], ks[0]).is_empty());
    assert!(codes(&mut ravens[8], ks[1]).is_empty(), "Low hears nothing");
    let nomember = "TID_GAME_GUILDCOMBAT1TO1_NOT_GUILD_MEMBER";
    refused(&mut ravens[0], nomember, &[], gc1to1::to_stage);
    refused(&mut out, nomember, &[], gc1to1::to_stage);

    // Kip: to the managers, then in, without his buff and his party
    let kip = &mut ravens[1];
    gm(kip, "/teleport 1 6925 2995");
    must(gc1to1::to_npc(kip));
    must(kip.wait_ticks(3));
    in_madrigal(kip, 6983.0, 3326.0);
    let skill = must(kip.define("SI_MER_SUP_SWORDMASTER"));
    let me = kip.obj_id;
    let c = must(combat::cast(kip, skill, me, 60));
    assert_eq!(c.settled.data["cast_seen"], true, "setup: {}", c.to_json());
    let buffed = |a: &mut Actor<'_>| {
        must(a.detail())
            .buffs
            .iter()
            .any(|b| b.buff & 0xffff == skill)
    };
    must(kip.wait_ticks(3));
    assert!(buffed(kip), "setup: Sword Mastery on Kip");
    let (a, b) = ravens.split_at_mut(2);
    party_of(&mut a[1], &mut [&mut b[0]]);
    must(a[1].drain());
    assert!(
        party::view(&a[1]).in_party && party::view(&b[0]).in_party,
        "setup: Kip and Rae in a party"
    );
    for i in [1, 2, 3, 4, 6, 7] {
        enter(&mut ravens[i], 0);
    }
    for i in [0, 1, 2, 3, 5] {
        enter(&mut wolves[i], 1);
    }
    let kip = &mut ravens[1];
    assert!(!buffed(kip), "RemoveCommonBuffs");
    assert!(!party::view(kip).in_party, "out of the party");
    // Roy walks out through the exit portal: he will be absent
    let roy = &mut ravens[4];
    let k = mark(roy);
    let step = must(instance::step_on(roy, 244.0, 310.0));
    assert_eq!(step.settled.data["world"], 1, "the portal leads home");
    must(roy.wait_ticks(u32::try_from(2 * TPS).unwrap()));
    in_madrigal(roy, 6983.0, 3326.0);
    assert_eq!(my_states(roy, k).last(), Some(&0), "Roy: state 0 outside");

    // ---- what an arena refuses ----
    let (rae_c, rae_obj) = (ravens[2].character.0, ravens[2].obj_id);
    let kip = &mut ravens[1];
    must(kip.drain());
    for (what, name) in [
        ("party", "TID_GAME_GUILDCOMBAT_CANNOT_PARTY"),
        ("friend", "TID_GAME_GUILDCOMBAT_CANNOT_FRIENDADD"),
        ("trade", "TID_GAME_GUILDCOMBAT_CANNOT_TRADE"),
        ("blink", "TID_GAME_GUILDCOMBAT1TO1_NOBLINKWING"),
    ] {
        let t = tid(kip, name);
        if what == "blink" {
            gm(kip, "/ci II_SYS_BLI_TWO_TOWNBLINKWING 1");
        }
        let k = mark(kip);
        let res = match what {
            "party" => party::invite(kip, rae_c),
            "friend" => friends::request(kip, rae_c),
            "trade" => trade::request(kip, rae_obj),
            _ => {
                let wing = must(items::find(kip, "II_SYS_BLI_TWO_TOWNBLINKWING", None));
                items::use_item(kip, wing.obj_id)
            }
        };
        // a wing is refused when its cast time ends (`DoUseItemBlinkWing` runs after the base motion)
        let _ = res;
        for _ in 0..10 * TPS {
            if !defined(kip, k).is_empty() {
                break;
            }
            must(kip.tick());
        }
        must(kip.wait_ticks(3));
        assert_eq!(
            defined(kip, k),
            vec![(t, Vec::new())],
            "{what} in the arena"
        );
    }
    assert_eq!(count_of(kip, "II_SYS_BLI_TWO_TOWNBLINKWING"), 1, "not used");
    assert_eq!(place(kip).0, ARENA_0);
    // which side: retail's `InviteParty` asks for the INVITEE only (`pUser` is the member, `DPSrvr.cpp:9761`), a friend
    // request for either side (`:1521`)
    let (kip_c, out_c) = (kip.character.0, out.character.0);
    for (what, name) in [
        ("party", "TID_GAME_GUILDCOMBAT_CANNOT_PARTY"),
        ("friend", "TID_GAME_GUILDCOMBAT_CANNOT_FRIENDADD"),
    ] {
        let t = tid(&out, name);
        let k = mark(&mut out);
        // a refusal text comes back as the verb's failure: the text is what is checked
        let _ = if what == "party" {
            party::invite(&mut out, kip_c)
        } else {
            friends::request(&mut out, kip_c)
        };
        must(out.wait_ticks(3));
        assert_eq!(
            defined(&mut out, k),
            vec![(t, Vec::new())],
            "an outsider's {what} request to a fighter"
        );
    }
    let k = mark(&mut out);
    must(party::invite(kip, out_c));
    assert!(
        pick(&mut out, k, |m| matches!(m, Msg::PartyRequest(_))
            .then_some(()))
        .len()
            == 1,
        "a fighter may invite an outsider (retail checks the invitee only)"
    );

    // ---- the war: round 1, Kip kills Wes ----
    let [k_kip, k_rae, k_wes] = [
        mark(&mut ravens[1]),
        mark(&mut ravens[2]),
        mark(&mut wolves[0]),
    ];
    let (t_wait, st) = timed(&mut clock, &mut ravens[1], t_ent, s.entrance_ms, 101);
    assert_eq!((st.time_ms, st.prog_count), (s.wait_ms, 0));
    assert_eq!(
        codes(&mut wolves[0], k_wes),
        vec![(3, 0), (101, s.wait_ms)],
        "the war, then the wait for round 1"
    );
    let (t_war, st) = timed(&mut clock, &mut ravens[1], t_wait, s.wait_ms, 102);
    assert_eq!(st.time_ms, s.war_ms);
    must(ravens[1].wait_ticks(3));
    fights(&mut ravens[1], ARENA_0, 0);
    fights(&mut wolves[0], ARENA_0, 1);
    assert_eq!(my_states(&mut ravens[1], k_kip), vec![1], "Kip fights");
    assert_eq!(my_states(&mut wolves[0], k_wes), vec![1], "Wes fights");
    assert!(my_states(&mut ravens[2], k_rae).is_empty(), "Rae waits");
    waits(&mut ravens[2], ARENA_0, 0);
    let last = |a: &mut Actor<'_>, k: usize| results(a, k).last().map(|x| x.1);
    assert_eq!(last(&mut ravens[2], k_rae), Some((201, r[1], 0, 0)));
    assert_eq!(last(&mut wolves[0], k_wes), Some((201, w[0], 0, 0)));
    // a fighter cannot hit one who waits (Wes has one-hit kills on)
    let rae_hp = must(ravens[2].detail()).hp;
    // landed first, as in `slay`, so the refusal is the rule's and not the fall's (`slay` below is the control: a
    // fighter is hit at the same spot)
    must(wolves[0].wait_ticks(u32::try_from(2 * TPS).unwrap()));
    must(travel::to_player(&mut wolves[0], "Rae"));
    must(wolves[0].wait_ticks(u32::try_from(TPS).unwrap()));
    assert!(
        combat::kill(&mut wolves[0], rae_obj).is_err(),
        "Wes hits Rae, who waits"
    );
    assert_eq!(must(ravens[2].detail()).hp, rae_hp, "Rae unhurt");

    let ks = [
        mark(&mut ravens[1]),
        mark(&mut ravens[2]),
        mark(&mut wolves[0]),
        mark(&mut wolves[1]),
    ];
    slay(&mut ravens[1], &mut wolves[0]);
    let chips = s.chips;
    eprintln!("WinChipNum {chips}");
    let warwin = text(
        &out,
        "TID_GAME_GUILDCOMBAT_1TO1_WARWIN",
        &[&chips.to_string()],
    );
    let warlost = text(&out, "TID_GAME_GUILDCOMBAT_1TO1_WARLOST", &[]);
    let wardraw = text(&out, "TID_GAME_GUILDCOMBAT_1TO1_WARDRAW", &[]);
    let win_tid = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_WINMSG");
    let draw_tid = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_DRAWMSG");
    let winmsg =
        |n: u32, g: &str, who: &str| (win_tid, vec![n.to_string(), g.to_owned(), who.to_owned()]);
    let (t_wait, st) = until(&mut ravens[1], ks[0], 101, 2 * TPS);
    assert_eq!((st.time_ms, st.prog_count), (s.wait_ms, 1), "round 2 waits");
    must(ravens[1].wait_ticks(3));
    assert_eq!(boxes(&mut ravens[1], ks[0]), vec![warwin.clone()]);
    assert_eq!(boxes(&mut wolves[0], ks[2]), vec![warlost.clone()]);
    assert!(boxes(&mut ravens[2], ks[1]).is_empty(), "Rae: no box");
    assert_eq!(count_of(&mut ravens[1], "II_CHP_RED"), chips, "Kip's chips");
    assert_eq!(count_of(&mut wolves[0], "II_CHP_RED"), 0);
    assert_eq!(count_of(&mut ravens[2], "II_CHP_RED"), 0);
    let (w0, w1) = wolves.split_at_mut(1);
    for (a, k, want) in [
        (&mut ravens[1], ks[0], (202, r[1], 1, 0)),
        (&mut w0[0], ks[2], (203, w[0], 0, 1)),
        (&mut w1[0], ks[3], (203, w[0], 0, 1)),
    ] {
        assert_eq!(codes(a, k), vec![(103, 0), (101, s.wait_ms)], "{}", a.name);
        assert_eq!(plain(results(a, k)), vec![want], "{}", a.name);
        assert_eq!(small(a, k), vec![winmsg(1, "Ravens", "Kip")], "{}", a.name);
    }
    waits(&mut ravens[1], ARENA_0, 0);
    waits(&mut wolves[0], ARENA_0, 1);
    assert_eq!(my_states(&mut ravens[1], ks[0]), vec![2], "Kip waits again");
    assert!(t_wait > t_war);
    // Wes revives where he is, with full HP and no EXP lost
    let wes = &mut wolves[0];
    assert_eq!(
        must(wes.detail()).hp,
        0,
        "Wes lies dead in the waiting area"
    );
    must(combat::revive_lodestar(wes));
    must(wes.wait_ticks(5));
    let d = must(wes.detail());
    assert_eq!((d.world, d.hp), (ARENA_0, d.hp_max), "full HP, still there");
    // (with `EVE_PKCOST` on only `m_bGuildCombat` spares it: `death_revival.rs` has the PK victim who pays, #99)
    assert_eq!(stats::progress(wes).exp, wes_exp, "no EXP lost");

    // ---- round 2: Rae and Wil let the time run out ----
    let (t_war, _) = timed(&mut clock, &mut ravens[1], t_wait, s.wait_ms, 102);
    must(ravens[1].wait_ticks(3));
    fights(&mut ravens[2], ARENA_0, 0);
    fights(&mut wolves[1], ARENA_0, 1);
    let ks = [
        mark(&mut ravens[1]),
        mark(&mut ravens[2]),
        mark(&mut wolves[1]),
    ];
    let k = ks[0];
    // decided in the pass after `WarTime`, shown in the next one
    let len = u64::try_from(s.war_ms).unwrap() / 1000 * TPS;
    let now = ravens[1].now();
    clock.skip(&mut ravens[1], t_war + len - TPS - now);
    assert!(
        boxes(&mut ravens[2], ks[1]).is_empty() && codes(&mut ravens[1], k).is_empty(),
        "no draw before the time is up"
    );
    let (t_wait, st) = until(&mut ravens[1], k, 101, 4 * TPS);
    assert!(t_wait - t_war >= len && t_wait - t_war <= len + 2 * TPS + 2);
    assert_eq!(st.prog_count, 2);
    must(ravens[1].wait_ticks(3));
    for (a, k, want) in [
        (&mut ravens[2], ks[1], (204, r[2], 1, 0)),
        (&mut wolves[1], ks[2], (204, w[1], 0, 1)),
    ] {
        assert_eq!(boxes(a, k), vec![wardraw.clone()], "{}", a.name);
        assert_eq!(plain(results(a, k)), vec![want], "{}", a.name);
        assert_eq!(small(a, k), vec![(draw_tid, vec!["2".to_owned()])]);
        assert_eq!(count_of(a, "II_CHP_RED"), 0, "{}: no chips", a.name);
    }
    assert!(boxes(&mut ravens[1], k).is_empty());

    // ---- rounds 3 to 5: Wyn logs out against Rob; Roy is absent against Wat; Ryn and Wob both ----
    timed(&mut clock, &mut ravens[1], t_wait, s.wait_ms, 102);
    let noother = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_WARNOOTHER");
    let ks = [
        mark(&mut ravens[1]),
        mark(&mut ravens[3]),
        mark(&mut wolves[3]),
    ];
    must(wolves[2].leave());
    let (t_wait, st) = until(&mut ravens[1], ks[0], 101, 5 * TPS);
    assert_eq!(st.prog_count, 5, "rounds 4 and 5 without a wait");
    must(ravens[1].wait_ticks(3));
    for (a, k) in [(&mut ravens[3], ks[1]), (&mut wolves[3], ks[2])] {
        assert_eq!(boxes(a, k), vec![warwin.clone()], "{}", a.name);
        assert_eq!(defined(a, k), vec![(noother, Vec::new())], "{}", a.name);
        assert_eq!(count_of(a, "II_CHP_RED"), chips, "{}", a.name);
    }
    let kip = &mut ravens[1];
    let got = results(kip, ks[0]);
    assert_eq!(
        got.iter().map(|x| x.1).collect::<Vec<_>>(),
        vec![(202, r[3], 2, 0), (203, r[4], 2, 1), (204, r[5], 2, 1)],
        "Rob wins, Roy loses, Ryn draws"
    );
    assert!(
        got.windows(2).all(|g| g[1].0 - g[0].0 == TPS),
        "one pass a round: {got:?}"
    );
    assert_eq!(
        small(kip, ks[0]),
        vec![
            winmsg(3, "Ravens", "Rob"),
            winmsg(4, "Wolves", "Wat"),
            (draw_tid, vec!["5".to_owned()])
        ]
    );
    assert_eq!(
        plain(results(&mut wolves[3], ks[2])),
        vec![(203, w[2], 0, 2), (202, w[3], 1, 2), (204, w[4], 1, 2)],
        "the same rounds from the other side"
    );
    // Wyn comes back: not into the arena
    wolves[2] = must(Actor::spawn(&server, "Wyn"));
    must(wolves[2].wait_ticks(3));
    in_madrigal(&mut wolves[2], 6983.0, 3330.0);
    assert_eq!(codes(&mut wolves[2], 0), vec![(3, 0)], "Wyn: the war runs");

    // ---- round 6: Wiz, his bag full, kills Ray ----
    fill_bag(&mut wolves[5]);
    let k = mark(&mut ravens[1]);
    timed(&mut clock, &mut ravens[1], t_wait, s.wait_ms, 102);
    let ks = [mark(&mut wolves[5]), mark(&mut ravens[7])];
    slay(&mut wolves[5], &mut ravens[6]);

    // ---- round 7: the Wolves have no seventh: Rio wins; then the result ----
    let (t_close, st) = until(&mut ravens[1], k, 104, 5 * TPS);
    assert_eq!(st.time_ms, s.close_ms);
    must(ravens[1].wait_ticks(3));
    let kip = &mut ravens[1];
    assert_eq!(
        plain(results(kip, k)),
        vec![(201, r[6], 0, 0), (203, r[6], 2, 2), (202, r[7], 3, 2)]
    );
    assert_eq!(
        plain(results(&mut wolves[5], ks[0])),
        vec![(202, w[5], 2, 2), (203, 0, 2, 3)],
        "no seventh Wolf: id 0 (retail NULL_ID)"
    );
    let guildwin = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_WARGUILDWIN");
    let guildlost = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_WARGUILDLOST");
    let guilddraw = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_WARGUILDDRAW");
    let guildchip = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_WARGUILDWINCHIP");
    let won = (guildchip, vec![chips.to_string()]);
    let end = [winmsg(6, "Wolves", "Wiz"), winmsg(7, "Ravens", "Rio")];
    let rio = &mut ravens[7];
    assert_eq!(boxes(rio, ks[1]), vec![warwin.clone()]);
    assert_eq!(
        defined(rio, ks[1]),
        vec![(noother, Vec::new()), won.clone()],
        "Rio: no opponent, then the guild's chips"
    );
    assert_eq!(
        small(rio, ks[1]),
        [&end[..], &[(guildwin, Vec::new())]].concat()
    );
    assert_eq!(
        small(&mut wolves[5], ks[0]),
        [&end[..], &[(guildlost, Vec::new())]].concat()
    );
    assert_eq!(boxes(&mut wolves[5], ks[0]), vec![warwin.clone()]);
    assert!(defined(&mut wolves[5], ks[0]).is_empty(), "no guild chips");
    // the round's chips and the guild's: (Ravens there: all but Roy and Ryn)
    for (i, want) in [(0, 0), (1, 2), (2, 1), (3, 2), (4, 0), (6, 1), (7, 2)] {
        let a = &mut ravens[i];
        assert_eq!(count_of(a, "II_CHP_RED"), want * chips, "{}", a.name);
    }
    for (i, want) in [(0, 0), (1, 0), (2, 0), (3, 1), (4, 0), (5, 0)] {
        let a = &mut wolves[i];
        assert_eq!(count_of(a, "II_CHP_RED"), want * chips, "{}", a.name);
    }

    // ---- the way back ----
    let ks = [
        mark(&mut ravens[0]),
        mark(&mut ravens[2]),
        mark(&mut wolves[0]),
        mark(&mut out),
        mark(&mut ravens[4]),
    ];
    let (t, _) = timed(&mut clock, &mut ravens[1], t_close, s.close_ms, 100);
    must(ravens[1].wait_ticks(3));
    for (a, k) in [(&mut ravens[2], ks[1]), (&mut wolves[0], ks[2])] {
        in_madrigal(a, 6983.0, 3326.0);
        assert_eq!(my_states(a, k).last(), Some(&0), "{}", a.name);
        let got = states(a, k);
        assert_eq!(
            got.iter().map(|(_, s)| s.state).collect::<Vec<_>>(),
            vec![100, 0],
            "{}: the arena closed, then the event",
            a.name
        );
        assert_eq!(got[0].0, t);
    }
    let allclose = text(&out, "TID_GAME_GUILDCOMBAT1TO1_ALLCLOSE", &[]);
    assert_eq!(captions(&mut out, ks[3]), vec![allclose]);
    assert!(codes(&mut out, ks[3]).is_empty());
    assert_eq!(codes(&mut ravens[0], ks[0]), vec![(0, 0)], "Rex too");
    assert_eq!(codes(&mut ravens[4], ks[4]), vec![(0, 0)], "Roy, outside");
    assert_eq!(state(&mut out), 0);
    assert!(tenders(&mut out).is_empty());
    // Wiz's chips came by mail
    let red = must(out.define("II_CHP_RED"));
    let post = text(&out, "TID_GAME_GUILDCOMBAT1TO1_WINCHIPPOST", &[]);
    let wiz = &mut wolves[5];
    must(mail::mailbox(wiz));
    let got: Vec<(u32, i32, String)> = mail::last_box(wiz)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| {
            let i = m.item.as_ref()?;
            Some((i.item_id, i.num, m.text.clone()))
        })
        .collect();
    assert_eq!(got, vec![(red, chips, post)], "the mail of a full bag");

    // ---- a second event: one round runs out of time, five are empty: the guilds draw ----
    for (a, p) in [
        (&mut ravens[0], s.min_penya + 10),
        (&mut wolves[0], s.min_penya),
    ] {
        set_gold(a, u64::try_from(p).unwrap());
        must(gc1to1::tender(a, p));
    }
    let k = mark(&mut ravens[1]);
    assert_eq!(cross_opening(&mut clock, &mut out, &s, true).len(), 2);
    let t = until(&mut ravens[1], k, 1, 1).0;
    assert_eq!(
        lineup_window(&mut ravens[0]),
        empty,
        "last week's line-up is gone"
    );
    submit(&mut ravens[1], &fighters[..6]);
    submit(&mut wolves[0], &w);
    let (t, _) = timed(&mut clock, &mut ravens[1], t, s.lineup_ms, 2);
    enter(&mut ravens[1], 0);
    enter(&mut wolves[0], 1);
    let (t, _) = timed(&mut clock, &mut ravens[1], t, s.entrance_ms, 101);
    timed(&mut clock, &mut ravens[1], t, s.wait_ms, 102);
    let ks = [mark(&mut ravens[1]), mark(&mut wolves[0])];
    clock.skip(
        &mut ravens[1],
        u64::try_from(s.war_ms).unwrap() / 1000 * TPS,
    );
    until(&mut ravens[1], ks[0], 104, 10 * TPS);
    must(ravens[1].wait_ticks(3));
    let draws: Vec<_> = (1..=6)
        .map(|n| (draw_tid, vec![n.to_string()]))
        .chain([(guilddraw, Vec::new())])
        .collect();
    for (a, k, had) in [
        (&mut ravens[1], ks[0], 2 * chips),
        (&mut wolves[0], ks[1], 0),
    ] {
        assert_eq!(small(a, k), draws, "{}: 0 : 0", a.name);
        assert!(defined(a, k).is_empty(), "{}", a.name);
        assert_eq!(
            results(a, k).last().map(|x| (x.1.2, x.1.3)),
            Some((0, 0)),
            "{}",
            a.name
        );
        assert_eq!(count_of(a, "II_CHP_RED"), had, "{}: no chips", a.name);
    }
}

/// Nine guilds: the ninth fails by its rank, the eight best are paired into the four arenas.
#[test]
fn nine_guilds_eight_paired() {
    let Some(server) = start() else { return };
    let s = Script::read();
    let mut clock = Clock::freeze(&server);
    let n = s.max_guilds + 1;
    let mut guilds: Vec<Vec<Actor<'_>>> = (0..n)
        .map(|i| {
            (0..3)
                .map(|j| spawn(&server, &format!("G{i}m{j}")))
                .collect()
        })
        .collect();
    let gid: Vec<GuildId> = guilds
        .iter_mut()
        .enumerate()
        .map(|(i, g)| guild_at(g, &format!("Guild{i}"), s.guild_level))
        .collect();
    let mut out = spawn(&server, "Outis");
    // the lowest tender first, so the rank is the reverse of the founding and of the tendering
    for (i, g) in guilds.iter_mut().enumerate() {
        let p = s.min_penya + i32::try_from(i).unwrap() * 1_000;
        set_gold(&mut g[0], u64::try_from(p).unwrap());
        must(gc1to1::tender(&mut g[0], p));
    }
    let ranked: Vec<u32> = gid.iter().rev().map(|g| g.0).collect();
    assert_eq!(view(&mut out).unwrap().3, ranked, "by penya");
    let ks: Vec<usize> = guilds.iter_mut().map(|g| mark(&mut g[0])).collect();
    assert_eq!(cross_opening(&mut clock, &mut out, &s, false).len(), 2);
    let fail = tid(&out, "TID_GAME_GUILDCOMBAT1TO1_FAILTENDER");
    for (i, g) in guilds.iter_mut().enumerate() {
        let told = defined(&mut g[0], ks[i]);
        let got = codes(&mut g[0], ks[i]);
        if i == 0 {
            assert_eq!(told, vec![(fail, Vec::new())], "rank 9 fails");
            assert!(got.is_empty());
        } else {
            assert!(told.is_empty(), "Guild{i} is in");
            assert_eq!(got, vec![(1, s.lineup_ms)]);
        }
    }
    assert_eq!(failed(&mut out), vec![(gid[0].0, s.min_penya)]);
    let eight = &ranked[..s.max_guilds];
    let p = must(gc1to1::panel(&mut out));
    assert!(
        p.arenas.is_empty(),
        "not paired before the line-up time ends"
    );
    let t = states(&mut guilds[1][0], ks[1])[0].0;
    timed(&mut clock, &mut guilds[1][0], t, s.lineup_ms, 3);
    let p = must(gc1to1::panel(&mut out));
    let worlds: Vec<u32> = p.arenas.iter().map(|a| a.world).collect();
    let want: Vec<u32> = (0..u32::try_from(s.max_guilds / 2).unwrap())
        .map(|i| ARENA_0 + i)
        .collect();
    assert_eq!(worlds, want, "an arena world a pair");
    let rank = |g: u32| eight.iter().position(|x| *x == g).expect("a ranked guild");
    let mut seen = Vec::new();
    for a in &p.arenas {
        let side: Vec<usize> = a.sides.iter().map(|x| rank(x.guild.id)).collect();
        assert_eq!(side.len(), 2);
        assert!(
            side[0] < side[1],
            "world {}: position 0 is the better tender: {side:?}",
            a.world
        );
        seen.extend(side);
    }
    seen.sort_unstable();
    assert_eq!(
        seen,
        (0..s.max_guilds).collect::<Vec<_>>(),
        "every guild once"
    );
}

/// A fighter enters his arena's waiting area: the place, the state 2.
fn enter(a: &mut Actor<'_>, side: usize) {
    let k = mark(a);
    must(gc1to1::to_stage(a));
    must(a.wait_ticks(3));
    assert!(defined(a, k).is_empty(), "{} gets in", a.name);
    waits(a, ARENA_0, side);
    assert_eq!(my_states(a, k), vec![2], "{} waits", a.name);
}

/// `a` goes to `v` and kills him with one hit (both landed first: the fight spot is set 75 high and they fall to the
/// ground, and an attack in the air is dropped).
fn slay(a: &mut Actor<'_>, v: &mut Actor<'_>) {
    gm(a, "/ok");
    must(a.wait_ticks(u32::try_from(2 * TPS).unwrap()));
    must(v.drain());
    must(travel::to_player(a, &v.name));
    must(a.wait_ticks(u32::try_from(TPS).unwrap()));
    must(combat::kill(a, v.obj_id));
}

/// Fills the bag with swords to the last slot.
fn fill_bag(a: &mut Actor<'_>) {
    let inv = must(a.inventory());
    for _ in 0..inv.capacity as usize - inv.items.len() {
        gm(a, "/ci II_WEA_SWO_WOODEN 1");
    }
    let inv = must(a.inventory());
    assert_eq!(inv.items.len(), inv.capacity as usize, "setup: a full bag");
}
