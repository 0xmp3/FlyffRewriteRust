//! The guild siege, first half (test coverage plan, item 33b; issue #16): the bid, the cancel, the ranking, the
//! weekly opening and what it locks. Every expectation is written from retail V15's C++ (VS19 `Source`, quoted below)
//! and from `GuildCombat.txt` read here, never from upstream's port (`flyff-game/src/social/siege/*`); upstream's
//! admin siege panel is read as the SUBJECT.
//!
//! Retail (`_Common/eveschool.cpp`, `CGuildCombat`; `__S_BUG_GC` is on in VS19's `WORLDSERVER/VersionCommon.h:62`):
//! - **The bid** (`CDPSrvr::OnGCApp`, `WORLDSERVER/DPSrvr.cpp:7467`: not the master -> `AddDiagText(
//!   TID_GAME_GUILDCOMBAT_NOT_GUILD_LEADER )`, a message box; then `GuildCombatRequest`, `:816`), in order: `m_nState
//!   != CLOSE_STATE` -> `AddDiagText( TID_GAME_GUILDCOMBAT_REQUESTEND )`; `pGuild->m_nLevel < m_nGuildLevel` ->
//!   `TID_GAME_GUILDCOMBAT_REQUEST_LEVEL` formatted with the level (`GUILDLEVEL`); `dwPenya > INT_MAX` -> nothing;
//!   `dwPenya < m_nJoinPanya` -> `REQUEST_BASEPENYA` with `JOINPENYA` and `AddText( TID_GAME_LACKMONEY )`; `dwPenya <=
//!   dwExistingPenya` -> `REQUEST_PENYA` with `dwPenya`; gold short of `dwPenya - dwExistingPenya` ->
//!   `REQUEST_NOTPENYA`; else only the difference leaves the master (`AddGold( -(dwPenya - dwExistingPenya) )`).
//! - **The ranking** (`SetRequestRanking`, `:1735`): active entries by penya, highest first; an entry with the same
//!   penya goes AFTER the ones already there, walked in `m_vecGuildCombatMem` order, the order of each guild's FIRST
//!   bid (`JoinGuildCombat`, `:429`, updates an entry in place, so a cancelled guild that bids again keeps its place).
//! - **The cancel** (`OnGCCancel` -> `GuildCombatCancel`, `:906`), the master only (else `AddText(
//!   NOT_GUILD_LEADER )`, a chat line); no active bid ->
//!   `AddText( TID_GAME_GUILDCOMBAT_NOTAPP )`; state not closed -> `TID_GAME_GUILDCOMBAT_NOT_USE`; else
//!   `OutGuildCombat` (`:468`): a mail to the master with `MulDiv( dwPenya, m_nRequestCanclePercent, 100 )` penya
//!   (`REQUESTCANCLEPERCENT`), the entry inactive with penya 0.
//! - **The opening** (`Process`, `:2751`, once a second): on the `AUTO_OPEN_IDC` weekday (1..7 = Sunday..Saturday),
//!   hour and minute, `if( (int)( m_vecGuildCombatMem.size() ) >= m_nMinGuild )` (every entry that ever bid, cancelled
//!   ones too) `GuildCombatOpen` (`:1686`), else `SendSystem( TID_GAME_GUILDCOMBAT_NEXT_COMBAT )` and `..._ENJOY`.
//!
//! The server runs with `server.timezone = "UTC"` and a frozen wall clock (`WallClockSource::Fixed`, moved by hand), so
//! the weekly opening is crossed on purpose; `events.guild_combat` is on by default (VS19's `WorldServer.ini` lists
//! `GUILDCOMBAT`).
//!
//! Upstream's choices kept (not retail, accepted): a bid and a cancel commit in one database batch (VR-018); no NPC is
//! needed to bid (Plan/21 OQ13); the server refuses what retail refused only
//! in its client: dissolving a guild with an active bid (`CWndGuildDisMiss`, `TID_GAME_GUILDCOMBAT_NOT_DISSOLVE_GUILD`)
//! and leaving / kicking while the siege runs (`WndGuildTabMember.cpp:647`, `TID_GAME_GUILDCOMBAT_NOT_LEAVE_GUILD`).
//! Kept, the user's decisions of 2026-12-18: B125 (#29), upstream counts only ACTIVE bids toward
//! `MINJOINGUILDSIZE`, retail every entry (the second Saturday of `bids_cancel_ranking` asserts upstream's choice, the
//! first one a case where both agree); B124 (#27), a siege nobody enters mails no not-admitted refund, as retail and
//! upstream (`opening_locks_and_refunds`).
//!
//! Stand-ins, named: `/bq` + `/eq QUEST_CREGUILD`, `/gg`, `/ci` (gems, `common::guild::GEM`), `Actor::skip` (the
//! siege's timeline, tick clock). Not covered (the second half, issue #26): the line-up, the entry, the fight, the
//! points, the result with its 98 % refund, the rewards; also the 1:1 combat tenderer refusal (item 28).
//!
//! Breaks (`tools/breaks.py` sets `siege_bid`, `siege_open`): 25 / 25 red at their check.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^guild_siege::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::{gold, guild_of, level_to, set_gold, tid, tids};
use common::must;
use common::siege::{
    Clock, Settings, bid_window, gc_diags, gc_states, guild_at, lines, mailed_gold, ranking,
    refused_line, saturday, spawn, start, status_names, text,
};
use flyff_common::GuildId;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{guild, siege};

/// The bid and its refusals, the cancel, the ranking with ties, the bid window, and two Saturdays with too few
/// guilds (one as retail, one under upstream's FIX).
#[test]
fn bids_cancel_ranking() {
    let Some(server) = start() else { return };
    let gc = Settings::read();
    let mut clock = Clock::freeze(&server);
    let mut ravens: Vec<Actor<'_>> = ["Rex", "Ria", "Rob"]
        .iter()
        .map(|n| spawn(&server, n))
        .collect();
    let mut wolves: Vec<Actor<'_>> = ["Wes", "Wolf1", "Wolf2"]
        .iter()
        .map(|n| spawn(&server, n))
        .collect();
    let mut bears: Vec<Actor<'_>> = ["Cal", "Bear1", "Bear2"]
        .iter()
        .map(|n| spawn(&server, n))
        .collect();
    let mut out = spawn(&server, "Outis");
    let lv = gc.guild_level;
    let rg = guild_at(&mut ravens, "Ravens", lv);
    let wg = guild_at(&mut wolves, "Wolves", lv - 1);
    let bg = guild_at(&mut bears, "Bears", lv);
    let [rex, ria, _rob] = &mut ravens[..] else {
        panic!()
    };
    let wes = &mut wolves[0];
    let cal = &mut bears[0];
    let base = gc.join_penya;
    eprintln!(
        "GuildCombat.txt: JOINPENYA {base}, GUILDLEVEL {lv}, guilds {}..{}, cancel {} %, open {:?}",
        gc.min_guilds, gc.max_guilds, gc.cancel_percent, gc.open
    );
    assert_eq!(
        must(siege::panel(rex)).state_code,
        1,
        "CLOSE_STATE at start"
    );

    // ---- the cancel's refusals, before any bid ----
    let leader = text(ria, "TID_GAME_GUILDCOMBAT_NOT_GUILD_LEADER", &[]);
    refused_line(ria, 1, &leader, siege::cancel);
    let notapp = text(cal, "TID_GAME_GUILDCOMBAT_NOTAPP", &[]);
    refused_line(cal, 1, &notapp, siege::cancel);

    // ---- the bid's refusals, in retail's order ----
    refused_line(ria, 2, &leader, |a| siege::bid(a, base));
    refused_line(&mut out, 2, &leader, |a| siege::bid(a, base));
    set_gold(wes, u64::from(base));
    let need = text(
        wes,
        "TID_GAME_GUILDCOMBAT_REQUEST_LEVEL",
        &[&lv.to_string()],
    );
    refused_line(wes, 2, &need, |a| siege::bid(a, base));
    set_gold(rex, 150_000_000);
    let below = text(
        rex,
        "TID_GAME_GUILDCOMBAT_REQUEST_BASEPENYA",
        &[&base.to_string()],
    );
    refused_line(rex, 2, &below, |a| siege::bid(a, base - 1));
    let lack = text(rex, "TID_GAME_LACKMONEY", &[]);
    refused_line(rex, 1, &lack, |a| siege::bid(a, base - 1));
    let short = text(rex, "TID_GAME_GUILDCOMBAT_REQUEST_NOTPENYA", &[]);
    refused_line(rex, 2, &short, |a| siege::bid(a, 150_000_001));
    // more than INT_MAX: nothing at all
    let mark = rex.log.len();
    must(siege::bid(rex, 2_147_483_648));
    assert!(lines(rex, mark).is_empty() && tids(rex, mark).is_empty());
    assert_eq!(gold(rex), 150_000_000, "above INT_MAX: no penya moved");
    assert!(ranking(rex).is_empty(), "no bid yet");

    // ---- Bears bid FIRST: the guild founded later (a higher id) is the first entry ----
    assert!(
        rg.0 < bg.0,
        "setup: Ravens' id is lower, so a tie by id would put Ravens first"
    );
    let raise = base + 20_000_000;
    set_gold(cal, u64::from(raise));
    must(siege::bid(cal, raise));
    assert_eq!(ranking(rex), vec![(bg.0, raise)]);

    // ---- Rex's bid: the penya leaves the master; a raise takes only the difference ----
    must(siege::bid(rex, base));
    assert_eq!(gold(rex), 150_000_000 - u64::from(base));
    assert_eq!(ranking(rex), vec![(bg.0, raise), (rg.0, base)]);
    let same = text(
        rex,
        "TID_GAME_GUILDCOMBAT_REQUEST_PENYA",
        &[&base.to_string()],
    );
    refused_line(rex, 2, &same, |a| siege::bid(a, base));
    must(siege::bid(rex, raise));
    assert_eq!(
        gold(rex),
        150_000_000 - u64::from(raise),
        "a raise takes only the difference"
    );
    assert_eq!(
        ranking(rex),
        vec![(bg.0, raise), (rg.0, raise)],
        "the same penya: Bears (first bid) before Ravens (lower id)"
    );

    // ---- Saturday with two entries (fewer than MINJOINGUILDSIZE, retail and upstream agree): no opening ----
    let (d, h, m) = gc.open;
    assert_eq!(
        saturday(&mut clock, &mut out, gc.open, false),
        vec![
            text(&out, "TID_GAME_GUILDCOMBAT_NEXT_COMBAT", &[]),
            text(&out, "TID_GAME_GUILDCOMBAT_ENJOY", &[])
        ],
        "two entries at {d} {h}:{m}: no siege this week"
    );
    assert_eq!(must(siege::panel(rex)).state_code, 1, "still closed");

    // ---- the ranking: the same penya after the entries already there, three ways tied ----
    // first-bid order Bears, Ravens, Wolves differs from the id order both ways (Ravens < Wolves < Bears)
    assert!(
        rg.0 < wg.0 && wg.0 < bg.0,
        "setup: the ids Ravens < Wolves < Bears"
    );
    level_to(wes, wg, lv);
    set_gold(wes, u64::from(raise));
    must(siege::bid(wes, raise));
    let want = vec![(bg.0, raise), (rg.0, raise), (wg.0, raise)];
    assert_eq!(
        ranking(rex),
        want,
        "three at the same penya: first-bid order"
    );
    assert_eq!(
        status_names(&mut out),
        vec!["Bears", "Ravens", "Wolves"],
        "the window's ranking"
    );
    // the bid window (`OnGCApp` GC_IN_WINDOW: `GetPrizePenya( 2 )` = the top MAXJOINGUILDSIZE bids summed,
    // `GetRequstPenya`, `m_nJoinPanya`)
    let prize = 3 * i64::from(raise);
    assert_eq!(bid_window(rex), (prize, raise, base), "Rex's window");

    // ---- the cancel: 80 % by mail; a second one NOTAPP; a new bid keeps the first-bid place ----
    let refund = (i64::from(raise) * gc.cancel_percent / 100) as u32; // MulDiv, exact here
    let before = gold(cal);
    must(siege::cancel(cal));
    assert_eq!(gold(cal), before, "the refund comes by mail");
    assert_eq!(ranking(rex), vec![(rg.0, raise), (wg.0, raise)]);
    assert!(
        mailed_gold(cal).contains(&refund),
        "Cal mailed {refund}: {:?}",
        mailed_gold(cal)
    );
    assert_eq!(
        bid_window(cal),
        (2 * i64::from(raise), 0, base),
        "after the cancel: Cal's bid 0, out of the prize"
    );
    refused_line(cal, 1, &notapp, siege::cancel);
    set_gold(cal, u64::from(raise));
    must(siege::bid(cal, raise));
    assert_eq!(gold(cal), 0, "after a cancel the whole bid is taken again");
    assert_eq!(
        ranking(rex),
        want,
        "Bears bid first: still first at the same penya after a cancel and a new bid"
    );

    // ---- closed: a bidder may still invite ----
    let omark = out.log.len();
    must(guild::invite(rex, out.obj_id));
    must(out.drain());
    assert!(
        out.log[omark..]
            .iter()
            .any(|e| matches!(&e.msg, Msg::GuildInviteNtf(_))),
        "a bidder invites while the siege is closed"
    );

    // ---- next Saturday, three entries but one active: upstream's FIX ----
    // retail `Process` (`:2774`, `__S_BUG_GC`): `if( (int)( m_vecGuildCombatMem.size() ) >= m_nMinGuild )
    // GuildCombatOpen();` counts the cancelled entries too, so retail OPENS here (3 >= 3); upstream counts active
    // bids only and does not (B125: kept, the user's decision 2026-12-18, #29). This asserts upstream's choice.
    must(siege::cancel(cal));
    must(siege::cancel(wes));
    assert_eq!(ranking(rex).len(), 1);
    assert_eq!(
        saturday(&mut clock, &mut out, gc.open, true),
        vec![
            text(&out, "TID_GAME_GUILDCOMBAT_NEXT_COMBAT", &[]),
            text(&out, "TID_GAME_GUILDCOMBAT_ENJOY", &[])
        ],
        "upstream's FIX (B125, kept 2026-12-18, #29): three entries, one active: no siege (retail would open)"
    );
    assert_eq!(must(siege::panel(rex)).state_code, 1, "still closed");

    // ---- dissolving: never with an active bid (upstream's server rule; retail's client, `CWndGuildDisMiss`) ----
    let no_dissolve = tid(rex, "TID_GAME_GUILDCOMBAT_NOT_DISSOLVE_GUILD");
    let mark = rex.log.len();
    must(guild::destroy(rex));
    assert!(
        tids(rex, mark).contains(&no_dissolve),
        "a bidder may not dissolve"
    );
    assert_eq!(guild_of(rex, rex.character.0), Some(rg));
    must(guild::destroy(cal));
    assert_eq!(
        guild_of(rex, cal.character.0),
        None,
        "control: Bears, cancelled, dissolve"
    );
}

/// A whole siege nobody enters: ten bidders (eight admitted, one not, one cancelled), the Saturday opening and its
/// messages, what an open siege refuses, then the early close and the refunds.
///
/// Retail: `GuildCombatOpen` (`:1686`) sends the state to everybody and to every online master and kingpin of each
/// ranked guild `AddGCDiagMessage( TID_GAME_GUILDCOMBAT_JOIN_OK )` for a rank below `m_nMaxGuild`
/// (`MAXJOINGUILDSIZE`), else `..._JOIN_CANCLE`. While not closed a bid gets `REQUESTEND`, a cancel `NOT_USE`, and a
/// guild with an active bid may not invite (`CDPSrvr::IsInviteAbleGuild`, `WORLDSERVER/DPSrvr.cpp:9877`:
/// `TID_GAME_GUILDCOMBAT_NOT_INVITATION_GUILD`). With fewer guilds that chose players than `m_nMinGuild`,
/// `SetMaintenance` (`:2394`) closes it early through `SetGuildCombatCloseWait( TRUE )` (`m_nStopWar = 2`, which
/// `ProcessCommand`, `:2864`, turns into 200 on its jump to `GM_COLSE_STATE`); the close (`GuildCombatCloseTeleport`,
/// `:1630`) sends the result, and with it the not-admitted refunds (`SendGuildCombatResult`,
/// `WORLDSERVER/DPDatabaseClient.cpp:461`), only `if( m_nStopWar != 200 )`: a siege nobody enters mails nothing, the
/// not-admitted bid is lost (B124, kept as retail: the user's decision 2026-12-18, #27). The 98 % refund of a siege
/// that reaches its result is the second half's.
#[test]
fn opening_locks_and_refunds() {
    let Some(server) = start() else { return };
    let gc = Settings::read();
    let mut clock = Clock::freeze(&server);
    let n = gc.max_guilds + 2;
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
    // guild 0's second member a kingpin (rank 1): told like the master; its third, a rookie, is not
    let k = guilds[0][1].character.0;
    must(guild::member_level(&mut guilds[0][0], k, 1));
    // the bids: ranks 1..8 from 200M down in steps of 5M; the 9th lowest (not admitted); the 10th bids and cancels
    let fees: Vec<u32> = (0..gc.max_guilds)
        .map(|i| 200_000_000 - 5_000_000 * u32::try_from(i).unwrap())
        .chain([123_456_789, 150_000_000])
        .collect();
    for (g, fee) in guilds.iter_mut().zip(&fees) {
        set_gold(&mut g[0], u64::from(*fee));
        must(siege::bid(&mut g[0], *fee));
        assert_eq!(gold(&mut g[0]), 0, "setup: {} bid {fee}", g[0].name);
    }
    let last = n - 1;
    let ninth = n - 2;
    must(siege::cancel(&mut guilds[last][0]));
    let cancel_refund = (i64::from(fees[last]) * gc.cancel_percent / 100) as u32;
    assert!(mailed_gold(&mut guilds[last][0]).contains(&cancel_refund));
    let ranked = ranking(&mut out);
    assert_eq!(ranked.len(), n - 1, "nine active bidders");
    assert_eq!(
        ranked.last(),
        Some(&(ids[ninth].0, fees[ninth])),
        "the 123M bid last"
    );

    // ---- Saturday, the opening minute ----
    let (d, h, m) = gc.open;
    clock.set(d, h, m - 1, 50);
    must(out.wait_ticks(30));
    assert_eq!(
        must(siege::panel(&mut out)).state_code,
        1,
        "closed a minute before"
    );
    let marks: Vec<Vec<usize>> = guilds
        .iter_mut()
        .map(|g| {
            g.iter_mut()
                .map(|a| {
                    must(a.drain());
                    a.log.len()
                })
                .collect()
        })
        .collect();
    must(out.drain());
    let omark = out.log.len();
    clock.set(d, h, m, 10);
    must(out.wait_ticks(30));
    assert_eq!(
        gc_states(&mut out, omark),
        vec![0],
        "OPEN_STATE to everybody"
    );
    let p = must(siege::panel(&mut out));
    assert_eq!(p.state_code, 0);
    let ok = text(&out, "TID_GAME_GUILDCOMBAT_JOIN_OK", &[]);
    let no = text(&out, "TID_GAME_GUILDCOMBAT_JOIN_CANCLE", &[]);
    for (i, g) in guilds.iter_mut().enumerate() {
        let want = if i < gc.max_guilds {
            vec![ok.clone()]
        } else if i == ninth {
            vec![no.clone()]
        } else {
            Vec::new()
        };
        assert_eq!(gc_diags(&mut g[0], marks[i][0]), want, "master of Guild{i}");
        let admitted = p
            .bidders
            .iter()
            .find(|b| b.guild.id == ids[i].0)
            .is_some_and(|b| b.admitted);
        assert_eq!(admitted, i < gc.max_guilds, "Guild{i} admitted");
    }
    assert_eq!(
        gc_diags(&mut guilds[0][1], marks[0][1]),
        vec![ok.clone()],
        "a kingpin is told"
    );
    assert!(
        gc_diags(&mut guilds[0][2], marks[0][2]).is_empty(),
        "a rookie is not"
    );
    assert!(gc_diags(&mut out, omark).is_empty());

    // ---- what an open siege refuses ----
    let end = text(&out, "TID_GAME_GUILDCOMBAT_REQUESTEND", &[]);
    let raise = fees[ninth] + 100_000_000;
    set_gold(&mut guilds[ninth][0], 100_000_000);
    refused_line(&mut guilds[ninth][0], 2, &end, |a| siege::bid(a, raise));
    let not_use = text(&out, "TID_GAME_GUILDCOMBAT_NOT_USE", &[]);
    refused_line(&mut guilds[0][0], 1, &not_use, siege::cancel);
    // retail checks `bRequest` before the state: a guild without an active bid gets NOTAPP even while it runs
    let notapp = text(&out, "TID_GAME_GUILDCOMBAT_NOTAPP", &[]);
    refused_line(&mut guilds[last][0], 1, &notapp, siege::cancel);
    let locked = tid(&out, "TID_GAME_GUILDCOMBAT_NOT_INVITATION_GUILD");
    for i in [0, ninth] {
        let master = &mut guilds[i][0];
        let mark = master.log.len();
        must(out.drain());
        let omark = out.log.len();
        must(guild::invite(master, out.obj_id));
        assert!(
            tids(master, mark).contains(&locked),
            "Guild{i}: an active bid locks invites"
        );
        must(out.drain());
        assert!(
            !out.log[omark..]
                .iter()
                .any(|e| matches!(&e.msg, Msg::GuildInviteNtf(_))),
            "no invite reached Outis"
        );
    }
    // leaving or kicking while the siege runs: upstream's server rule (retail's client, `WndGuildTabMember.cpp:647`)
    let no_leave = tid(&out, "TID_GAME_GUILDCOMBAT_NOT_LEAVE_GUILD");
    let rookie = guilds[0][2].character.0;
    let mark = guilds[0][0].log.len();
    must(guild::remove(&mut guilds[0][0], rookie));
    assert!(
        tids(&guilds[0][0], mark).contains(&no_leave),
        "no kick while it runs"
    );
    let mark = guilds[0][2].log.len();
    must(guild::remove(&mut guilds[0][2], rookie));
    assert!(
        tids(&guilds[0][2], mark).contains(&no_leave),
        "no leaving while it runs"
    );
    assert_eq!(guild_of(&mut out, rookie), Some(ids[0]), "still a member");
    // the control: the guild that cancelled may invite
    let omark = out.log.len();
    must(guild::invite(&mut guilds[last][0], out.obj_id));
    must(out.drain());
    assert!(
        out.log[omark..]
            .iter()
            .any(|e| matches!(&e.msg, Msg::GuildInviteNtf(_))),
        "a guild without an active bid invites"
    );

    // ---- nobody enters: the siege closes early, with no result and so no refund mails (B124) ----
    let mut closed = false;
    for _ in 0..150 {
        must(out.skip(60 * 15));
        clock.refreeze(60);
        must(out.wait_ticks(3));
        if must(siege::panel(&mut out)).state_code == 1 {
            closed = true;
            break;
        }
    }
    assert!(closed, "the siege closed again within 150 minutes");
    must(out.wait_ticks(30));
    // retail: the early close leaves `m_nStopWar` at 200, and `GuildCombatCloseTeleport` sends the result only `if(
    // m_nStopWar != 200 )`: no result, so the not-admitted bid is NOT refunded either (B124: kept, the user's
    // decision 2026-12-18, #27)
    assert!(
        mailed_gold(&mut guilds[ninth][0]).is_empty(),
        "the 9th: no result, no refund (retail)"
    );
    for (i, g) in guilds.iter_mut().enumerate().take(gc.max_guilds) {
        assert!(
            mailed_gold(&mut g[0]).is_empty(),
            "Guild{i}, admitted, no win: nothing back"
        );
    }
    assert_eq!(
        mailed_gold(&mut guilds[last][0]),
        vec![cancel_refund],
        "the cancelled guild: only its 80 %"
    );
    // closed again: the kick goes through
    must(guild::remove(&mut guilds[0][0], rookie));
    assert_eq!(
        guild_of(&mut out, rookie),
        None,
        "control: kicked once closed"
    );
}
