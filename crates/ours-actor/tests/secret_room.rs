//! The Secret Room (test coverage plan, item 28a; issue #85): the bid, the cancel, the ranking, the weekly opening,
//! the line-up, the entry, the run with its waves, failures, mid-boss, boss and win, the time running out, the refunds
//! and results. V15 compiles it in (`#if __VER >= 12 // __SECRET_ROOM`, `__VER 15` in VS19's
//! `WORLDSERVER/VersionCommon.h:4`; the commented-out define in `VersionCommon.h` is a leftover label). Every
//! expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and from `SecretRoom.lua` read here
//! (`common::secret_room::Script`), never from upstream's port (`flyff-game/src/event/secret_room/*`); upstream's
//! admin panel and its stored tender rows are read as the SUBJECT. The tax the winner sets: `tax.rs`.
//!
//! Retail (`_Common/SecretRoom.cpp`, `CSecretRoomMng` / `CSecretRoomContinent`; the requests `WORLDSERVER/DPSrvr.cpp`
//! `:11215-11350`):
//! - **The bid** (`SetTender`, `:390`; `SetContTender`, `:785`): `nPenya <= 0` is dropped (`OnSecretRoomTender`); not
//!   `SRMNG_CLOSE` -> `TID_GAME_SECRETROOM_NOTENDER`; not the master -> `ISNOTGUILDMASTER`; guild level below
//!   `MinGuildLevel` -> `LOWGUILDLEVEL`; a bid on the other side -> `ISOTHERCONT`; below `MinPenya` -> `TRYMOREPENYA`;
//!   a first bid the purse cannot pay -> `NOTENOUGHPENYA`; a raise not above the old bid -> `TRYMOREPENYA`, one whose
//!   DIFFERENCE the purse cannot pay -> `NOTENOUGHPENYA`; else only the difference leaves the purse,
//!   `TENDERCOMPLETE`, and `SortTenderGuild` (a bubble sort with `<`: equal bids keep their order). The window
//!   (`SetTenderOpenWnd`) answers `MinPenya` and the own bid, after the same first three refusals.
//! - **The ranking** (`GetTenderView`): not `CLOSE` -> `NOTENDERVIEW`; anybody: own bid, rank (1-based, 0 none), the
//!   seconds to `OpenTime` (`LuaFunc/SecretRoomFunc.lua` `GetNextOpenTime`), the guilds in rank order.
//! - **The cancel** (`SetTenderCancelReturn`; `SetContTenderCancelReturn`, `:865`): not `CLOSE` -> `NOTENDERCANCEL`;
//!   not the master -> `ISNOTGUILDMASTER`; no bid on this side -> `NOTENDERGUILD` (`"\"%s\""`, the side's name);
//!   `(int)( nPenya - ( nPenya * (float)( CancelReturnRate / 100.0f ) ) )` single precision; `GetGold() + nPenya <
//!   0` (an int overflow) -> `TID_GAME_LACKSPACE`; else into the purse, `CANCELRETURN( "%d" )`, the row `'C'`.
//! - **The opening** (`Process` `SRMNG_CLOSE`: `CheckOpenTime`, `OpenTime` of the Lua, to the second, checked closed
//!   one second before and open one second after; `SecretRoomOpen`,
//!   `:335`): per side with at least `MinGuildNum` bids the caption `CONTOPEN( side )` and `SecretRoomContOpen`
//!   (`:952`): the ranks past `MaxGuildNum` get `DropoutReturnRate`'s refund by mail
//!   (`RETURNPENYA_POST_TITLE` / `_SUBSTANCE`, which retail loses: see upstream's choices below),
//!   `TENDERFAILED` when online, the row `'F'`; none open -> the caption `NOTOPEN`. One second later `SRMNG_LINEUP`
//!   for `LineUpTime`, told to every online master of an admitted guild (`SendNowState( 3, remain )`). While not
//!   `CLOSE` a bidding guild may not invite (`CDPSrvr::IsInviteAbleGuild`, `DPSrvr.cpp:9898`:
//!   `TID_GAME_SECRETROOM_NOT_INVITATION_GUILD`).
//! - **The line-up** (`OnSecretRoomLineUpMember`: more than `MaxGuildMemberNum` ids, an unknown player or one twice ->
//!   dropped, no answer; `SetLineUp`, `SetContLineUp`, `:906`): not `LINEUP` -> `NOLINEUP`; not the master ->
//!   `ISNOTGUILDMASTER`; the side not `SRCONT_OPEN` -> `NOTOPENCONT( side )`; no bid -> nothing; a size outside
//!   `MinGuildMemberNum..MaxGuildMemberNum` -> `LINEUPMINMAX`; a member offline or below `MinGuildMemberLevel` ->
//!   `LOWMEMBERLEVEL( "%d" )`; no guild master listed -> `NOGUILDMASTER`; else the list replaces the old one,
//!   `LINEUPCOMPLETE`. The window (`SetLineUpOpenWnd`): `NOTENDERGUILD( side )` without a bid.
//! - **Entrance and war** (`Process`): `LINEUP` -> `ENTRANCE` (`SetSecretRoomWorld`: room `WI_DUNGEON_SECRET_1 + rank
//!   + MaxGuildNum * side`, each master told `SRCONT_CLOSE` 101; then every online line-up member the state) ->
//!   `WARWAIT` -> `WAR` (`SendNowStateAllMember`); each side `SRCONT_OPEN` -> `WAR` the next second (the guild list,
//!   `SendNowStateAllMember( side, 103, WarTime )`). The entry (`SetTeleportSecretRoom`, `SetTeleportSecretRoomCont`,
//!   `:1003`): not `ENTRANCE` / `WARWAIT` / `WAR` -> `NOENTRANCE`; the side `CLOSE` -> `NOTOPENCONT( side )`; no bid
//!   on this side -> nothing; not in the line-up -> `NOLINEUPMEMBER`; the guild failed -> `ISLOSTGUILD`; else the room
//!   at (295, 530) or, fighting the boss, (600, 310), each `+ xRandom( 4 ) - 2`, `RemoveCommonBuffs`, the party left.
//! - **The run** (`CSecretRoomContinent::Process` `SRCONT_WAR`): `ProcessInGuildMaster` fails a guild whose master is
//!   not in its room; `CreateMonster` (`:1050`) puts `min( MonsterGenNum, the first row's rest )` of the first
//!   `AddMonster` row a second into each room, in its rectangle. A kill in a room by a player
//!   (`CMover::DoDie`, `_Common/Mover.cpp:5394`) counts when the monster is one of the guild's current kind
//!   (`IsSecretRoomMonster`): `KILLCOUNT` to the line-ups; the kind's total (`m_mapMonsterNum`) moves the guild on
//!   (`SetSecretRoomContKill`, `:1120`): `WARSTATE` 2 (mid-boss), 3 (boss: the line-up inside goes to the boss spot),
//!   4 (win: `WINNER( side, guild )`, `SetContCloseWait`). A dead master fails his guild (`SetFailGuild`);
//!   `SetContFailGuild` (`:1310`): `WARSTATE` 0, the line-up thrown out to `GetRevivalPos( side )`
//!   (`_Common/Continent.cpp`: East (6959, 3217), West (3824, 4456)), told `SRCONT_CLOSE`, the room emptied.
//!   `WarTime` passed, or every guild failed -> `NOWINNER( side )`, `SetContCloseWait`: `CloseWaitTime` (104), the
//!   rooms emptied, the rows `'W'` / `'L'`; the winner's master gets the tax window (`CTax::SendSetTaxRateOpenWnd`).
//!   Then `SetContClose`: everybody out, `ALLCLOSE`, a new round. A death in a room revives in Madrigal
//!   (`OnRevivalToLodestar`, `DPSrvr.cpp:1139`); a logout in one saves there (`User.cpp:4095`); no blinkwing inside
//!   (`MoverSkill.cpp:1760`: `TID_GAME_SECRETROOM_USEBRINKITEM`). The login (`GetAllInfo`): the state, and during
//!   the war the guild list.
//!
//! Upstream's choices kept (not retail, accepted as fixes; each asserted so a change shows): a request needs its NPC
//! near (VR-012; retail checks none); the way out works only in the rooms and the hunting ground (VR-062; retail
//! teleports from anywhere); a line-up with a non-member is dropped silently (VR-065; retail checked the levels and
//! that SOME guild's master was listed); each guild spawns from its own queue (PL-102; retail's `nCount` shrank for
//! every later guild once one guild's row ran low: equal while the guilds keep pace, as here); the drop-out mail
//! keeps its title cut to 31 bytes and its text (FIX of an original bug: the world server sends the 37-byte
//! `RETURNPENYA_POST_TITLE` whole, the database server's `ar.ReadString( m_szTitle, MAX_MAILTITLE )`
//! (`_Database/DbManager.cpp:6083`, `MAX_MAILTITLE` 32, `_Common/post.h:10`) meets a string longer than its buffer:
//! `CAr::ReadString` (`_Network/Misc/Src/ar.cpp:109`) zero-fills it and skips to the end of the archive, so the
//! text read next is empty too: retail's mail carries only the penya).
//!
//! Stand-ins, named: `/gg` (purses), `/bq` + `/eq QUEST_CREGUILD`, `/ci` (guilds), `/lv mercenary 29` (below the
//! line-up level), `/lv mercenary 120` + `/ok` + `/ud` (the killer: one-hit kills of level-100+ monsters), `/cn` (a
//! monster not on the list), `/teleport` (away from the NPC), `Actor::skip` (the script's times), `Actor::leave`
//! (logouts), the wall clock set by hand (`server.timezone` UTC standing in for retail's local `os.date`; frozen,
//! running for the fights). Not covered: who hears a rival guild's kills (the hundred runs after the rivals failed), a login during the
//! line-up or the entrance (`GetAllInfo`'s other branches), the aggressiveness of the boss rows (`bRed`), a tender
//! kept over a server restart, the GM commands `/sropen`, `/srnext`, `/srclose`, the bid of a guild that is gone.
//!
//! Breaks (`tools/breaks.py` sets `sr_bids`, `sr_lineup`, `sr_run`): 69 / 69 red at their check (19 + 29 + 21).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor -E
//! 'test(/^secret_room::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::{gm, gold, level_to, party_of, set_gold, tid, tids};
use common::must;
use common::secret_room::{
    BOSS_SPOT, CONT_EAST, CONT_WEST, EAST, FIRST_ROOM, NORMAL_SPOT, REVIVAL_EAST, REVIVAL_WEST,
    Row, Script, WEST, alive, assert_at, assert_spot, bid, captions, clear, count, cross, defined,
    enter, ids, infos, kill_counts, leave_state, line_up, mark, panel, place, ranking, refund,
    refused, row, run, side, silent, slay, state_pairs, stored, trio, war_states,
};
use common::siege::{Clock, TPS, guild_at, mailed_gold, spawn, start, text};
use flyff_common::GuildId;
use flyff_db::SecretRoomTenderState as Stored;
use flyff_proto::pb::secret_room_info::Sub;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{combat, guild, items, mail, party, secret_room, travel};

/// The bid window's answer: (minimum, own bid).
fn window(a: &mut Actor<'_>) -> (i32, i32) {
    let m = mark(a);
    must(secret_room::tender_window(a));
    a.log[m..]
        .iter()
        .find_map(|e| match &e.msg {
            Msg::SecretRoomTenderOpenWndNtf(n) => Some((n.min_penya, n.my_tender)),
            _ => None,
        })
        .expect("a SecretRoomTenderOpenWndNtf")
}

/// The ranking window's answer: (own bid, own rank, seconds to the opening, guild ids).
fn view(a: &mut Actor<'_>) -> (i32, i32, i32, Vec<u32>) {
    let m = mark(a);
    must(secret_room::tender_view(a));
    a.log[m..]
        .iter()
        .find_map(|e| match &e.msg {
            Msg::SecretRoomTenderViewNtf(n) => {
                Some((n.my_penya, n.my_rank, n.remain_s, n.guilds.clone()))
            }
            _ => None,
        })
        .expect("a SecretRoomTenderViewNtf")
}

/// The line-up window's answer: (minimum, maximum, stored ids).
fn lineup_window(a: &mut Actor<'_>) -> (i32, i32, Vec<u32>) {
    let m = mark(a);
    must(secret_room::lineup_window(a));
    a.log[m..]
        .iter()
        .find_map(|e| match &e.msg {
            Msg::SecretRoomLineUpOpenWndNtf(n) => {
                Some((n.min_members, n.max_members, n.ids.clone()))
            }
            _ => None,
        })
        .expect("a SecretRoomLineUpOpenWndNtf")
}

/// `GetContinentName( CONT_EAST / CONT_WEST )` in the quotes of the refusals' `"\"%s\""`.
fn quoted(a: &Actor<'_>, cont: &str) -> String {
    format!("\"{}\"", text(a, cont, &[]))
}

/// Seconds as ticks.
fn secs(n: u64) -> u32 {
    u32::try_from(n * TPS).unwrap()
}

/// Seconds as the wire's milliseconds.
fn ms(n: u64) -> u32 {
    u32::try_from(n * 1000).unwrap()
}

/// The bid and every refusal, the raise, the ranking with ties, one side only, the cancel's refund, and an opening
/// nobody bid for.
#[test]
fn bids_ranking_cancel() {
    let Some(server) = start() else { return };
    let sr = Script::read();
    let mut clock = Clock::freeze(&server);
    let mut ravens = trio(&server, "Rav");
    let mut wolves = trio(&server, "Wol");
    let mut bears = trio(&server, "Bea");
    let mut out = spawn(&server, "Outis");
    let lv = sr.min_guild_level;
    let rg = guild_at(&mut ravens, "Ravens", lv);
    let wg = guild_at(&mut wolves, "Wolves", lv);
    let bg = guild_at(&mut bears, "Bears", lv - 1);
    let [rex, ria, _] = &mut ravens[..] else {
        panic!()
    };
    let wes = &mut wolves[0];
    let cal = &mut bears[0];
    let base = sr.min_penya;
    for a in [&mut *rex, &mut *ria, &mut *wes, &mut *cal, &mut out] {
        must(travel::to_npc(a, EAST));
    }
    let not_master = "TID_GAME_SECRETROOM_ISNOTGUILDMASTER";
    let low = "TID_GAME_SECRETROOM_LOWGUILDLEVEL";
    let more = "TID_GAME_SECRETROOM_TRYMOREPENYA";
    let short = "TID_GAME_SECRETROOM_NOTENOUGHPENYA";

    // ---- the window ----
    refused(ria, not_master, &[], secret_room::tender_window);
    refused(&mut out, not_master, &[], secret_room::tender_window);
    refused(cal, low, &[], secret_room::tender_window);
    assert_eq!(window(rex), (base, 0), "the minimum, no bid yet");

    // ---- the bid's refusals, each with the purse to pay it unless the purse is the point ----
    let rich = u64::try_from(base).unwrap() + 100_000_000;
    for a in [&mut *ria, &mut out, &mut *cal, &mut *rex] {
        set_gold(a, rich);
    }
    refused(ria, not_master, &[], |a| secret_room::tender(a, base));
    refused(&mut out, not_master, &[], |a| secret_room::tender(a, base));
    refused(cal, low, &[], |a| secret_room::tender(a, base));
    silent(rex, "a bid of 0", |a| secret_room::tender(a, 0));
    silent(rex, "a negative bid", |a| secret_room::tender(a, -base));
    refused(rex, more, &[], |a| secret_room::tender(a, base - 1));
    // upstream's choice (VR-012): the NPC must be near; retail's `OnSecretRoomTender` checks none
    must(rex.gm("/teleport 1 6925 2995"));
    silent(rex, "a bid away from the NPC", |a| {
        secret_room::tender(a, base)
    });
    must(travel::to_npc(rex, EAST));
    set_gold(rex, u64::try_from(base).unwrap() - 1);
    refused(rex, short, &[], |a| secret_room::tender(a, base));
    assert!(ranking(rex, CONT_EAST).is_empty(), "no bid yet");

    // ---- Bears, now at the level, bid FIRST though founded last (the higher id) ----
    assert!(rg.0 < bg.0, "setup: a tie by id would put Ravens first");
    level_to(cal, bg, lv);
    let high = base + 23_456_789;
    set_gold(cal, u64::try_from(high).unwrap());
    must(travel::to_npc(cal, EAST));
    bid(cal, high, high);

    // ---- the raise: above the old bid, only the difference ----
    set_gold(rex, u64::try_from(base).unwrap());
    bid(rex, base, base);
    assert_eq!(window(rex), (base, base), "the window shows the bid");
    assert_eq!(ranking(rex, CONT_EAST), vec![(bg.0, high), (rg.0, base)]);
    set_gold(rex, 23_456_788);
    refused(rex, more, &[], |a| secret_room::tender(a, base));
    refused(rex, short, &[], |a| secret_room::tender(a, high));
    // a purse larger than the difference: only the difference leaves it
    set_gold(rex, 33_456_789);
    bid(rex, high, 23_456_789);
    assert_eq!(
        ranking(rex, CONT_EAST),
        vec![(bg.0, high), (rg.0, high)],
        "equal bids: the earlier entry stays first (a bubble sort with `<`)"
    );

    // ---- the ranking window: anybody; the seconds to OpenTime ----
    let (d, h, m) = sr.open;
    let week = 7 * 86_400;
    // 1970-01-04 00:00 UTC was a Sunday
    let in_week = (clock.ms / 1000 - 3 * 86_400).rem_euclid(week);
    let open_s = ((d - 1) * 24 + h) * 3600 + m * 60;
    let left = i32::try_from((open_s - in_week).rem_euclid(week)).unwrap();
    assert_eq!(view(cal), (high, 1, left, vec![bg.0, rg.0]), "Bears' view");
    assert_eq!(view(ria), (high, 2, left, vec![bg.0, rg.0]), "a member's");
    assert_eq!(view(&mut out), (0, 0, left, vec![bg.0, rg.0]), "outside");
    set_gold(rex, 1_000);
    bid(rex, high + 1, 1);
    assert_eq!(
        view(rex),
        (high + 1, 1, left, vec![rg.0, bg.0]),
        "one penya more"
    );

    // ---- one side only ----
    must(travel::to_npc(wes, WEST));
    must(travel::to_npc(rex, WEST));
    set_gold(wes, u64::try_from(base).unwrap());
    bid(wes, base, base);
    set_gold(rex, rich);
    refused(rex, "TID_GAME_SECRETROOM_ISOTHERCONT", &[], |a| {
        secret_room::tender(a, base)
    });
    assert_eq!(ranking(rex, CONT_WEST), vec![(wg.0, base)]);
    assert_eq!(view(rex), (0, 0, left, vec![wg.0]), "Darkon's own ranking");

    // ---- the cancel ----
    let none = "TID_GAME_SECRETROOM_NOTENDERGUILD";
    let west = quoted(rex, "TID_GAME_CONT_WEST");
    let east = quoted(rex, "TID_GAME_CONT_EAST");
    refused(ria, not_master, &[], secret_room::cancel);
    refused(rex, none, &[&west], secret_room::cancel);
    must(travel::to_npc(rex, EAST));
    let back = refund(high + 1, sr.cancel_rate);
    // `(pUser->GetGold() + nPenya) < 0`: an int overflow
    let full = 2_147_483_647 - u64::try_from(back).unwrap();
    set_gold(rex, full + 1);
    refused(rex, "TID_GAME_LACKSPACE", &[], secret_room::cancel);
    assert_eq!(ranking(rex, CONT_EAST).len(), 2, "still bidding");
    set_gold(rex, full);
    let mk = mark(rex);
    must(secret_room::cancel(rex));
    assert_eq!(
        defined(rex, mk),
        vec![(
            tid(rex, "TID_GAME_SECRETROOM_CANCELRETURN"),
            vec![back.to_string()]
        )]
    );
    assert_eq!(gold(rex), 2_147_483_647, "the refund into the purse");
    assert_eq!(ranking(rex, CONT_EAST), vec![(bg.0, high)]);
    let round = panel(rex).round;
    assert_eq!(stored(rex, round, CONT_EAST, rg), Stored::Cancelled);
    refused(rex, none, &[&east], secret_room::cancel);
    // an odd bid where single precision and exact arithmetic differ
    let exact = i64::from(high) * i64::from(100 - sr.cancel_rate) / 100;
    let single = refund(high, sr.cancel_rate);
    assert_ne!(i64::from(single), exact, "setup: {high} shows the float");
    set_gold(cal, 0);
    must(secret_room::cancel(cal));
    assert_eq!(
        gold(cal),
        u64::try_from(single).unwrap(),
        "single precision"
    );
    // free again: Ravens may bid on the other side now
    must(travel::to_npc(rex, WEST));
    set_gold(rex, u64::try_from(base).unwrap());
    bid(rex, base, base);
    assert_eq!(
        ranking(rex, CONT_WEST),
        vec![(wg.0, base), (rg.0, base)],
        "Ravens in Darkon, behind the equal earlier bid"
    );
    must(secret_room::cancel(rex));
    must(secret_room::cancel(wes));
    assert!(ranking(rex, CONT_WEST).is_empty());

    // ---- the opening nobody bid for; VS22's `Sun 18:00` is not retail's ----
    let mk = mark(&mut out);
    cross(&mut clock, &mut out, (1, 18, 0));
    assert!(
        captions(&mut out, mk).is_empty(),
        "Sunday 18:00 opens nothing"
    );
    // the next day
    let mk = mark(&mut out);
    cross(&mut clock, &mut out, sr.open);
    let not_open = text(&out, "TID_GAME_SECRETROOM_NOTOPEN", &[]);
    assert!(captions(&mut out, mk).contains(&not_open), "nobody bid");
    must(out.wait_ticks(secs(2)));
    let p = panel(&mut out);
    assert_eq!(
        (p.state.as_str(), p.round),
        ("Close", round),
        "stays closed"
    );
}

/// Ten guilds: nine in Flaris (the ninth is dropped and refunded), one in Darkon. What a running Secret Room locks, the
/// line-up, the entry, the guilds that never enter, and the war's time running out with no winner.
#[test]
fn dropout_lineup_entry_timeout() {
    let Some(server) = start() else { return };
    let sr = Script::read();
    let mut clock = Clock::freeze(&server);
    let n = sr.max_guilds + 2;
    let max = usize::try_from(sr.max_members).unwrap();
    let mut guilds: Vec<Vec<Actor<'_>>> = (0..n)
        .map(|i| {
            // guild 0: one member too many for the line-up, and one below the level
            let k = if i == 0 { max + 2 } else { 3 };
            (0..k)
                .map(|j| spawn(&server, &format!("G{i}m{j}")))
                .collect()
        })
        .collect();
    let gids: Vec<GuildId> = guilds
        .iter_mut()
        .enumerate()
        .map(|(i, g)| guild_at(g, &format!("Guild{i}"), sr.min_guild_level))
        .collect();
    let mut out = spawn(&server, "Outis");
    let (ninth, west) = (sr.max_guilds, sr.max_guilds + 1);
    // the bids: ranks 1..8 downwards, the ninth an amount where single precision shows
    let bids: Vec<i32> = (0..sr.max_guilds)
        .map(|i| 200_000_000 - 5_000_000 * i32::try_from(i).unwrap())
        .chain([123_456_789, sr.min_penya])
        .collect();
    for (i, g) in guilds.iter_mut().enumerate() {
        must(travel::to_npc(
            &mut g[0],
            if i == west { WEST } else { EAST },
        ));
        set_gold(&mut g[0], u64::try_from(bids[i]).unwrap());
        bid(&mut g[0], bids[i], bids[i]);
    }
    let round = panel(&mut out).round;

    // ---- the opening ----
    let marks: Vec<[usize; 2]> = guilds
        .iter_mut()
        .map(|g| [mark(&mut g[0]), mark(&mut g[1])])
        .collect();
    let omark = mark(&mut out);
    cross(&mut clock, &mut out, sr.open);
    let names = [
        text(&out, "TID_GAME_CONT_EAST", &[]),
        text(&out, "TID_GAME_CONT_WEST", &[]),
    ];
    let opened: Vec<String> = names
        .iter()
        .map(|c| text(&out, "TID_GAME_SECRETROOM_CONTOPEN", &[c]))
        .collect();
    let got = captions(&mut out, omark);
    assert!(
        got.windows(2).any(|w| w == opened),
        "East then West open: {got:?}"
    );
    let want: Vec<(u32, i32)> = (0..sr.max_guilds).map(|i| (gids[i].0, bids[i])).collect();
    assert_eq!(ranking(&mut out, CONT_EAST), want, "the first eight stay");
    assert_eq!(
        ranking(&mut out, CONT_WEST),
        vec![(gids[west].0, bids[west])]
    );

    // ---- the ninth: 98 % by mail, a text ----
    let back = refund(bids[ninth], sr.dropout_rate);
    let exact = i64::from(bids[ninth]) * i64::from(100 - sr.dropout_rate) / 100;
    assert_ne!(i64::from(back), exact, "setup: the bid shows the float");
    let failed = (tid(&out, "TID_GAME_SECRETROOM_TENDERFAILED"), vec![]);
    let (title, body) = (
        text(&out, "TID_GAME_SECRETROOM_RETURNPENYA_POST_TITLE", &[]),
        text(&out, "TID_GAME_SECRETROOM_RETURNPENYA_POST_SUBSTANCE", &[]),
    );
    assert!(defined(&mut guilds[ninth][0], marks[ninth][0]).contains(&failed));
    assert!(!defined(&mut guilds[0][0], marks[0][0]).contains(&failed));
    assert_eq!(
        mailed_gold(&mut guilds[ninth][0]),
        vec![u32::try_from(back).unwrap()]
    );
    let bx = mail::last_box(&guilds[ninth][0]).unwrap();
    let m = bx.iter().find(|m| m.gold > 0).unwrap();
    // upstream's FIX: the title cut to 31 bytes and the text kept; retail's database server reads the 37-byte title
    // into `MAX_MAILTITLE` 32 with `CAr::ReadString`, which zero-fills both title and text (see the header)
    let cut: String = title.chars().take(31).collect();
    assert_eq!(
        (m.title.as_str(), m.text.trim()),
        (cut.as_str(), body.trim()),
        "upstream's FIX: retail's mail has an empty title and text"
    );
    assert!(
        title.len() > 31,
        "setup: the title is longer than MAX_MAILTITLE - 1"
    );
    assert_eq!(stored(&out, round, CONT_EAST, gids[ninth]), Stored::Failed);
    assert_eq!(stored(&out, round, CONT_EAST, gids[0]), Stored::Tendered);

    // ---- LineUp: told to the online masters of the admitted guilds, nobody else ----
    must(out.wait_ticks(20));
    assert_eq!(panel(&mut out).state, "LineUp");
    for (i, g) in guilds.iter_mut().enumerate() {
        let want = if i == ninth {
            vec![]
        } else {
            vec![(3, ms(sr.line_up))]
        };
        assert_eq!(state_pairs(&mut g[0], marks[i][0]), want, "master of {i}");
        assert!(
            state_pairs(&mut g[1], marks[i][1]).is_empty(),
            "a member of {i}"
        );
    }

    // ---- what a running Secret Room refuses ----
    let not_master = "TID_GAME_SECRETROOM_ISNOTGUILDMASTER";
    let g1 = &mut guilds[1][0];
    set_gold(g1, 2_000_000_000);
    let no_tender = "TID_GAME_SECRETROOM_NOTENDER";
    refused(g1, no_tender, &[], secret_room::tender_window);
    refused(g1, no_tender, &[], |a| secret_room::tender(a, 300_000_000));
    let no_cancel = "TID_GAME_SECRETROOM_NOTENDERCANCEL";
    refused(g1, no_cancel, &[], secret_room::cancel);
    let no_view = "TID_GAME_SECRETROOM_NOTENDERVIEW";
    refused(g1, no_view, &[], secret_room::tender_view);
    let no_entrance = "TID_GAME_SECRETROOM_NOENTRANCE";
    refused(g1, no_entrance, &[], secret_room::enter);
    let locked = tid(&out, "TID_GAME_SECRETROOM_NOT_INVITATION_GUILD");
    for (i, told) in [(1, true), (west, true), (ninth, false)] {
        let mk = mark(&mut guilds[i][0]);
        let om = mark(&mut out);
        must(guild::invite(&mut guilds[i][0], out.obj_id));
        assert_eq!(
            tids(&guilds[i][0], mk).contains(&locked),
            told,
            "Guild{i}: a bidder may not invite, the dropped one may"
        );
        must(out.drain());
        let came = out.log[om..]
            .iter()
            .any(|e| matches!(&e.msg, Msg::GuildInviteNtf(_)));
        assert_eq!(came, !told, "Guild{i}'s invite");
    }

    // ---- the line-up ----
    let east_q = quoted(&out, "TID_GAME_CONT_EAST");
    let none = "TID_GAME_SECRETROOM_NOTENDERGUILD";
    must(travel::to_npc(&mut guilds[0][1], EAST));
    let window = secret_room::lineup_window;
    refused(&mut guilds[0][1], not_master, &[], window);
    refused(&mut guilds[ninth][0], none, &[&east_q], window);
    let dropped = ids(&guilds[ninth]);
    silent(&mut guilds[ninth][0], "a line-up without a bid", |a| {
        secret_room::lineup(a, &dropped)
    });
    let all = ids(&guilds[0]);
    let young = max + 1;
    let below = sr.min_member_level - 1;
    gm(&mut guilds[0][young], &format!("/lv mercenary {below}"));
    assert_eq!(must(guilds[0][young].detail()).level, below);
    let two = all[..2].to_vec();
    refused(&mut guilds[0][1], not_master, &[], |a| {
        secret_room::lineup(a, &two)
    });
    let g0 = &mut guilds[0][0];
    assert_eq!(
        lineup_window(g0),
        (sr.min_members, sr.max_members, vec![]),
        "nobody yet"
    );
    refused(g0, "TID_GAME_SECRETROOM_LINEUPMINMAX", &[], |a| {
        secret_room::lineup(a, &[])
    });
    silent(g0, "one too many", |a| secret_room::lineup(a, &all[..=max]));
    silent(g0, "the same member twice", |a| {
        secret_room::lineup(a, &[all[0], all[1], all[1]])
    });
    silent(g0, "an unknown player", |a| {
        secret_room::lineup(a, &[all[0], 9_999_999])
    });
    let level = sr.min_member_level.to_string();
    let too_low = "TID_GAME_SECRETROOM_LOWMEMBERLEVEL";
    refused(g0, too_low, &[&level], |a| {
        secret_room::lineup(a, &[all[0], all[young]])
    });
    // upstream's choice (VR-065): a non-member drops the list; retail's `SetContLineUp` checks levels and that a
    // guild master is listed (any guild's), not membership
    let other = guilds[1][1].character.0;
    let g0 = &mut guilds[0][0];
    silent(g0, "a member of another guild", |a| {
        secret_room::lineup(a, &[all[0], other])
    });
    refused(g0, "TID_GAME_SECRETROOM_NOGUILDMASTER", &[], |a| {
        secret_room::lineup(a, &all[1..3])
    });
    assert!(lineup_window(g0).2.is_empty(), "nothing stored by refusals");
    line_up(g0, &all[..max]);
    assert_eq!(lineup_window(g0).2, all[..max].to_vec(), "the maximum");
    // again: the whole list is replaced (members 3 and on are out)
    line_up(g0, &all[..3]);
    assert_eq!(lineup_window(g0).2, all[..3].to_vec(), "replaced");
    let second = ids(&guilds[1]);
    line_up(&mut guilds[1][0], &second);
    let darkon = ids(&guilds[west]);
    line_up(&mut guilds[west][0], &darkon);
    // an offline member counts as too low (`!IsValidObj( pUserTemp )`)
    let third = ids(&guilds[2]);
    let mut gone = guilds[2].pop().unwrap();
    must(gone.leave());
    refused(&mut guilds[2][0], too_low, &[&level], |a| {
        secret_room::lineup(a, &third)
    });

    // ---- Entrance and WarWait: the rooms, 152 + rank in the East, MaxGuildNum further on in the West ----
    let m0 = mark(&mut guilds[0][0]);
    let m1 = mark(&mut guilds[0][1]);
    let m3 = mark(&mut guilds[0][3]);
    let m4 = mark(&mut guilds[4][0]);
    let next = leave_state(&mut clock, &mut out, "LineUp", sr.line_up);
    assert_eq!(next, "Entrance");
    let next = leave_state(&mut clock, &mut out, "Entrance", sr.entrance);
    assert_eq!(next, "WarWait");
    let began = out.now();
    // `SetSecretRoomWorld` tells each master `SRCONT_CLOSE` (101), then `SendNowStateAllMember` the line-ups
    let members = vec![(4, ms(sr.entrance)), (5, ms(sr.war_wait))];
    let mut master = vec![(101, 0)];
    master.extend(&members);
    assert_eq!(state_pairs(&mut guilds[0][0], m0), master, "the master");
    assert_eq!(state_pairs(&mut guilds[0][1], m1), members, "a member");
    assert!(
        state_pairs(&mut guilds[0][3], m3).is_empty(),
        "not in the line-up"
    );
    assert_eq!(
        state_pairs(&mut guilds[4][0], m4),
        vec![(101, 0)],
        "a master without a line-up"
    );
    for (i, g) in gids.iter().enumerate().take(sr.max_guilds) {
        let want = FIRST_ROOM + u32::try_from(i).unwrap();
        assert_eq!(row(&mut out, CONT_EAST, *g).room, Some(want));
    }
    let west_room = FIRST_ROOM + u32::try_from(sr.max_guilds).unwrap();
    assert_eq!(row(&mut out, CONT_WEST, gids[west]).room, Some(west_room));
    let no_lineup = "TID_GAME_SECRETROOM_NOLINEUP";
    refused(&mut guilds[0][0], no_lineup, &[], window);
    refused(&mut guilds[0][0], no_lineup, &[], |a| {
        secret_room::lineup(a, &two)
    });

    // ---- the entry ----
    must(travel::to_npc(&mut guilds[0][3], EAST));
    let no_member = "TID_GAME_SECRETROOM_NOLINEUPMEMBER";
    refused(&mut guilds[0][3], no_member, &[], secret_room::enter);
    silent(
        &mut guilds[ninth][0],
        "the dropped guild enters",
        secret_room::enter,
    );
    must(travel::to_npc(&mut guilds[1][0], WEST));
    silent(&mut guilds[1][0], "no bid on this side", secret_room::enter);
    // a party and a skill buff end at the door
    {
        let [a, b, ..] = &mut guilds[0][..] else {
            panic!()
        };
        party_of(a, &mut [b]);
        must(a.wait_ticks(2));
        assert!(party::view(a).in_party && party::view(b).in_party);
        let blaze = must(b.define("SI_MER_SUP_BLAZINGSWORD"));
        let me = b.obj_id;
        let r = must(combat::cast(b, blaze, me, 60));
        assert!(
            r.settled.data["cast_seen"] == true,
            "setup: {}",
            r.to_json()
        );
        must(b.wait_ticks(5));
        // the buff key carries the kind in its high bits: any buff at all, before and after
        let buffed = |x: &mut Actor<'_>| !must(x.detail()).buffs.is_empty();
        assert!(!buffed(a), "setup: the master has none");
        assert!(buffed(b), "setup: a skill buff");
        enter(b, EAST, FIRST_ROOM, NORMAL_SPOT);
        must(b.wait_ticks(5));
        assert!(!buffed(b), "RemoveCommonBuffs");
        assert!(!party::view(b).in_party, "SendGCRemoveParty");
        enter(a, EAST, FIRST_ROOM, NORMAL_SPOT);
    }
    enter(&mut guilds[west][0], WEST, west_room, NORMAL_SPOT);

    // ---- the war: guilds whose master is not in the room fail at once ----
    let m0 = mark(&mut guilds[0][0]);
    let mb = mark(&mut guilds[1][1]);
    let next = leave_state(&mut clock, &mut out, "WarWait", sr.war_wait);
    assert_eq!(next, "War");
    let took = out.now() - began;
    assert!(
        (sr.war_wait * TPS..=(sr.war_wait + 2) * TPS).contains(&took),
        "WarWait took {took} ticks"
    );
    must(out.wait_ticks(secs(3)));
    assert_eq!(
        state_pairs(&mut guilds[0][0], m0),
        vec![(6, 0), (103, ms(sr.war))],
        "the war, then the side's"
    );
    let (st, rows) = side(&mut out, CONT_EAST);
    assert_eq!(st, "War");
    for (i, r) in rows.iter().enumerate() {
        let want = if i == 0 { "Normal" } else { "Failed" };
        assert_eq!(r.war, want, "Guild{i}");
    }
    let want: Vec<(i32, i32)> = (1..i32::try_from(sr.max_guilds).unwrap())
        .map(|i| (i, 0))
        .collect();
    assert_eq!(
        war_states(&mut guilds[0][0], m0),
        want,
        "the others' failures, in rank order"
    );
    // a line-up member of a failed guild: its own failure, then SRCONT_CLOSE (nothing more)
    assert_eq!(war_states(&mut guilds[1][1], mb), want[..1].to_vec());
    assert_eq!(
        state_pairs(&mut guilds[1][1], mb),
        vec![(6, 0), (103, ms(sr.war)), (101, 0)]
    );
    must(travel::to_npc(&mut guilds[1][1], EAST));
    let lost_guild = "TID_GAME_SECRETROOM_ISLOSTGUILD";
    refused(&mut guilds[1][1], lost_guild, &[], secret_room::enter);

    // ---- the time runs out ----
    let remain = panel(&mut out)
        .sides
        .iter()
        .map(|s| u64::from(s.remain_ms) / 1000)
        .min()
        .unwrap();
    assert!(
        remain + 5 >= sr.war && remain <= sr.war,
        "{remain} s left of {}",
        sr.war
    );
    let omark = mark(&mut out);
    clock.skip(&mut out, (remain - 2) * TPS);
    assert_eq!(side(&mut out, CONT_EAST).0, "War", "two seconds before");
    assert!(captions(&mut out, omark).is_empty());
    let m0 = mark(&mut guilds[0][0]);
    let mb = mark(&mut guilds[1][1]);
    must(out.wait_ticks(secs(4)));
    let lost: Vec<String> = names
        .iter()
        .map(|c| text(&out, "TID_GAME_SECRETROOM_NOWINNER", &[c]))
        .collect();
    assert_eq!(captions(&mut out, omark), lost, "no winner, both sides");
    assert_eq!(
        state_pairs(&mut guilds[0][0], m0),
        vec![(104, ms(sr.close_wait))],
        "CloseWait"
    );
    assert!(
        state_pairs(&mut guilds[1][1], mb).is_empty(),
        "a failed guild hears no more"
    );
    for w in [FIRST_ROOM, west_room] {
        for r in sr.rows("NORMAL") {
            assert_eq!(count(&mut out, w, &r.id), 0, "room {w} is cleared");
        }
    }
    let g0 = &mut guilds[0][0];
    assert_spot(g0, FIRST_ROOM, NORMAL_SPOT, "waits in the room");

    // ---- CloseWaitTime later everybody is out and the week is over ----
    clock.skip(&mut out, (sr.close_wait - 8) * TPS);
    assert_eq!(side(&mut out, CONT_EAST).0, "CloseWait", "not yet");
    let omark = mark(&mut out);
    must(out.wait_ticks(secs(10)));
    assert_eq!(
        captions(&mut out, omark),
        vec![text(&out, "TID_GAME_SECRETROOM_ALLCLOSE", &[])]
    );
    let p = panel(&mut out);
    assert_eq!((p.state.as_str(), p.round), ("Close", round + 1));
    assert!(p.sides.iter().all(|s| s.tenders.is_empty()));
    assert_at(&mut guilds[0][0], 1, REVIVAL_EAST, 1.0, "sent out, East");
    assert_at(&mut guilds[0][1], 1, REVIVAL_EAST, 1.0, "a member too");
    let darkon = &mut guilds[west][0];
    assert_at(darkon, 1, REVIVAL_WEST, 1.0, "sent out, West");
    assert_eq!(
        state_pairs(&mut guilds[0][0], m0),
        vec![(104, ms(sr.close_wait)), (101, 0)]
    );
    // the result: every admitted guild lost, nothing comes back, nobody owns a side next week
    for i in (0..n).filter(|i| *i != ninth) {
        let cont = if i == west { CONT_WEST } else { CONT_EAST };
        assert_eq!(stored(&out, round, cont, gids[i]), Stored::Lost, "Guild{i}");
        assert!(
            mailed_gold(&mut guilds[i][0]).is_empty(),
            "Guild{i}: a lost bid stays lost"
        );
    }
    let tax = must(secret_room::tax_panel(&mut out));
    assert!(tax.entries.iter().all(|e| e.next_owner.is_none()));
    // closed: a bidder of last week invites and bids again
    let om = mark(&mut out);
    must(guild::invite(&mut guilds[0][0], out.obj_id));
    must(out.drain());
    assert!(
        out.log[om..]
            .iter()
            .any(|e| matches!(&e.msg, Msg::GuildInviteNtf(_)))
    );
    let g0 = &mut guilds[0][0];
    must(travel::to_npc(g0, EAST));
    set_gold(g0, u64::try_from(sr.min_penya).unwrap());
    bid(g0, sr.min_penya, sr.min_penya);
}

/// `CreateMonster`'s rest for one guild after each second: `min( MonsterGenNum, the first row's rest )` fewer.
fn pending_after(rows: &[Row], gen_num: i32) -> Vec<i32> {
    let mut left = rows.iter().map(|r| r.num).sum::<i32>();
    let mut v = vec![left];
    for r in rows {
        let mut n = r.num;
        while n > 0 {
            let k = n.min(gen_num);
            n -= k;
            left -= k;
            v.push(left);
        }
    }
    v
}

/// Four guilds in Flaris on retail's monsters: one master dies, one gives up, one logs out, one kills its way through
/// the hundred, the mid-boss and the boss. Then a week in which every guild fails.
#[test]
fn the_run() {
    let Some(server) = start() else { return };
    let sr = Script::read();
    let mut clock = Clock::freeze(&server);
    let mut wins = trio(&server, "Win");
    let mut dies = trio(&server, "Die");
    let mut quits = trio(&server, "Qui");
    let mut logs = trio(&server, "Log");
    let mut out = spawn(&server, "Outis");
    let lv = sr.min_guild_level;
    let wg = guild_at(&mut wins, "Winners", lv);
    let dg = guild_at(&mut dies, "Diers", lv);
    let qg = guild_at(&mut quits, "Quitters", lv);
    let lg = guild_at(&mut logs, "Loggers", lv);
    // Winners rank LAST, so a room or index taken from the first rank shows
    for (v, over) in [
        (&mut dies, 40),
        (&mut quits, 30),
        (&mut logs, 20),
        (&mut wins, 10),
    ] {
        let b = sr.min_penya + over;
        must(travel::to_npc(&mut v[0], EAST));
        set_gold(&mut v[0], u64::try_from(b).unwrap());
        bid(&mut v[0], b, b);
    }
    let (droom, qroom, lroom, wroom) = (FIRST_ROOM, FIRST_ROOM + 1, FIRST_ROOM + 2, FIRST_ROOM + 3);
    let windex = 3;
    let round = panel(&mut out).round;
    let omark = mark(&mut out);
    cross(&mut clock, &mut out, sr.open);
    let east = text(&out, "TID_GAME_CONT_EAST", &[]);
    // the same jump crosses Monday 00:00, the tax change's caption
    let tax_line = text(&out, "TID_GAME_TAX_CHANGENEXT", &[]);
    let mut lines = captions(&mut out, omark);
    lines.retain(|c| *c != tax_line);
    assert_eq!(
        lines,
        vec![text(&out, "TID_GAME_SECRETROOM_CONTOPEN", &[&east])],
        "only the side with a bid opens"
    );
    must(out.wait_ticks(20));

    // ---- the side without a bid is not open ----
    let west_q = quoted(&out, "TID_GAME_CONT_WEST");
    let not_cont = "TID_GAME_SECRETROOM_NOTOPENCONT";
    let w_ids = ids(&wins);
    must(travel::to_npc(&mut wins[0], WEST));
    let window = secret_room::lineup_window;
    refused(&mut wins[0], not_cont, &[&west_q], window);
    refused(&mut wins[0], not_cont, &[&west_q], |a| {
        secret_room::lineup(a, &w_ids)
    });
    must(travel::to_npc(&mut wins[0], EAST));
    for v in [&mut wins, &mut dies, &mut quits, &mut logs] {
        let i = ids(v);
        line_up(&mut v[0], &i);
    }
    leave_state(&mut clock, &mut out, "LineUp", sr.line_up);
    leave_state(&mut clock, &mut out, "Entrance", sr.entrance);
    must(travel::to_npc(&mut wins[1], WEST));
    refused(&mut wins[1], not_cont, &[&west_q], secret_room::enter);
    // Winc stays outside until the boss
    for (v, room, k) in [
        (&mut wins, wroom, 2),
        (&mut dies, droom, 3),
        (&mut quits, qroom, 2),
        (&mut logs, lroom, 2),
    ] {
        for a in v.iter_mut().take(k) {
            enter(a, EAST, room, NORMAL_SPOT);
        }
    }

    // ---- the war: the waves ----
    let wm = mark(&mut wins[0]);
    let wcm = mark(&mut wins[2]);
    let next = leave_state(&mut clock, &mut out, "WarWait", sr.war_wait);
    assert_eq!(next, "War");
    let normal = sr.rows("NORMAL");
    let want = pending_after(&normal, sr.gen_num);
    let mut seen = vec![row(&mut out, CONT_EAST, wg).pending];
    let mut at = vec![out.now()];
    let waves = 8;
    while seen.len() < waves {
        must(out.wait_ticks(1));
        let p = row(&mut out, CONT_EAST, wg).pending;
        if Some(&p) != seen.last() {
            seen.push(p);
            at.push(out.now());
        }
        assert!(out.now() < at[0] + 20 * TPS, "the waves: {seen:?}");
    }
    assert_eq!(seen, want[..waves].to_vec(), "MonsterGenNum a second");
    for w in at.windows(2).skip(1) {
        // a panel read takes a tick of its own
        assert!(w[1] - w[0] >= TPS - 2 && w[1] - w[0] <= TPS + 2, "{at:?}");
    }
    // every monster of the first row in its rectangle (it may have wandered a few metres)
    let first = &normal[0];
    let mobs = alive(&mut wins[0], wroom, &first.id);
    let n = want[0] - want[waves - 1];
    assert_eq!(i32::try_from(count(&mut out, wroom, &first.id)).unwrap(), n);
    assert_eq!(
        count(&mut out, droom, &first.id),
        count(&mut out, wroom, &first.id),
        "every room alike"
    );
    let [x1, z1, x2, z2] = first.rect.map(|v| v as f32);
    for t in &mobs {
        let d = must(wins[0].inspect_object(*t));
        assert!(
            (x1 - 12.0..=x2 + 12.0).contains(&d.x) && (z1 - 12.0..=z2 + 12.0).contains(&d.z),
            "{} at {} {}: {:?}",
            first.id,
            d.x,
            d.z,
            first.rect
        );
    }

    // ---- the guild list ----
    let list = |a: &mut Actor<'_>, m: usize| {
        infos(a, m)
            .into_iter()
            .find_map(|(c, s)| match s {
                Sub::GuildList(l) => Some((c, l)),
                _ => None,
            })
            .expect("SECRETROOM_GUILDLIST")
    };
    let (cont, l) = list(&mut wins[0], wm);
    assert_eq!(cont, CONT_EAST);
    let got: Vec<(u32, i32, i32, Vec<u32>)> = l
        .guilds
        .iter()
        .map(|g| (g.id_guild, g.war_state, g.kill_count, g.lineup.clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (dg.0, 1, 0, vec![]),
            (qg.0, 1, 0, vec![]),
            (lg.0, 1, 0, vec![]),
            (wg.0, 1, 0, w_ids.clone())
        ],
        "in rank order, the line-up of one's own guild only"
    );
    let totals: Vec<(i32, i32)> = l
        .monster_totals
        .iter()
        .map(|t| (t.war_state, t.total))
        .collect();
    assert_eq!(
        totals,
        vec![
            (1, sr.total("NORMAL")),
            (2, sr.total("MIDBOSS")),
            (3, sr.total("BOSS"))
        ],
        "m_mapMonsterNum"
    );
    assert_eq!(
        list(&mut wins[2], wcm).1.guilds.len(),
        4,
        "a line-up member outside is told too"
    );
    run(&clock); // fights need a running clock

    // ---- inside: no blinkwing ----
    let wing = "II_SYS_BLI_TWO_TOWNBLINKWING";
    gm(&mut wins[1], &format!("/ci {wing} 1"));
    let h = must(items::find(&wins[1], wing, None));
    let mk = mark(&mut wins[1]);
    // the wing has a cast time (`StateModeNtf`): the refusal comes when it ends
    let _ = items::use_item(&mut wins[1], h.obj_id);
    let no_wing = tid(&wins[1], "TID_GAME_SECRETROOM_USEBRINKITEM");
    for _ in 0..20 {
        if tids(&wins[1], mk).contains(&no_wing) {
            break;
        }
        must(wins[1].wait_ticks(secs(1)));
    }
    assert!(
        tids(&wins[1], mk).contains(&no_wing),
        "a blinkwing in the room: {:?}",
        wins[1].texts_since(mk)
    );
    assert!(items::find(&wins[1], wing, None).is_ok(), "not used up");

    // ---- a member's death costs nothing; he revives in Flaris and comes back ----
    let wm = mark(&mut wins[0]);
    must(combat::die(&mut dies[2]));
    must(dies[2].wait_ticks(secs(2)));
    assert_eq!(row(&mut out, CONT_EAST, dg).war, "Normal", "a member died");
    must(combat::revive_lodestar(&mut dies[2]));
    must(dies[2].wait_ticks(5));
    assert_at(&mut dies[2], 1, REVIVAL_EAST, 1.0, "revived in Madrigal");
    enter(&mut dies[2], EAST, droom, NORMAL_SPOT);

    // ---- the master's death fails the guild ----
    assert!(
        count(&mut out, droom, &first.id) > 0,
        "setup: monsters in Diers' room"
    );
    let (d0, d1) = (mark(&mut dies[0]), mark(&mut dies[1]));
    must(combat::die(&mut dies[0]));
    must(dies[0].wait_ticks(5));
    assert_eq!(row(&mut out, CONT_EAST, dg).war, "Failed");
    for (i, m) in [(0, d0), (1, d1)] {
        assert_eq!(war_states(&mut dies[i], m), vec![(0, 0)], "Diers {i}");
        assert_eq!(state_pairs(&mut dies[i], m), vec![(101, 0)], "Diers {i}");
        assert_at(&mut dies[i], 1, REVIVAL_EAST, 1.0, "thrown out");
    }
    assert!(
        count(&mut out, droom, &first.id) == 0,
        "RemoveAllSecretRoomObj"
    );
    must(travel::to_npc(&mut dies[1], EAST));
    let lost_guild = "TID_GAME_SECRETROOM_ISLOSTGUILD";
    refused(&mut dies[1], lost_guild, &[], secret_room::enter);

    // ---- upstream's choice (VR-062): the way out works only inside; retail's `OnSecretRoomTeleportToNPC` teleports
    // from anywhere ----
    must(travel::to_npc(&mut out, WEST));
    let before = place(&mut out);
    silent(&mut out, "the way out in Darkon", secret_room::leave_room);
    assert_eq!(place(&mut out), before);

    // ---- the master walks out: the guild gives up ----
    assert!(count(&mut out, qroom, &first.id) > 0);
    must(secret_room::leave_room(&mut quits[0]));
    must(quits[0].wait_ticks(secs(2)));
    assert_at(&mut quits[0], 1, REVIVAL_EAST, 1.0, "walked out");
    assert_eq!(row(&mut out, CONT_EAST, qg).war, "Failed");
    assert_at(&mut quits[1], 1, REVIVAL_EAST, 1.0, "his member thrown out");
    assert_eq!(count(&mut out, qroom, &first.id), 0);

    // ---- the master logs out ----
    let mut master = logs.remove(0);
    let name = master.name.clone();
    must(master.leave());
    drop(master);
    must(out.wait_ticks(secs(2)));
    assert_eq!(row(&mut out, CONT_EAST, lg).war, "Failed");
    let mut back = must(Actor::spawn(&server, &name));
    assert!(back.rejoined);
    assert_at(&mut back, 1, REVIVAL_EAST, 1.0, "saved outside");
    assert_eq!(
        state_pairs(&mut back, 0),
        vec![(101, 0)],
        "a failed guild's member at the login"
    );
    assert_eq!(
        war_states(&mut wins[0], wm),
        vec![(0, 0), (1, 0), (2, 0)],
        "Winners heard the three failures, each once"
    );

    // ---- a member's logout costs nothing; the login tells him the war ----
    let mut b = wins.remove(1);
    let name = b.name.clone();
    must(b.leave());
    drop(b);
    must(out.wait_ticks(secs(2)));
    assert_eq!(row(&mut out, CONT_EAST, wg).war, "Normal");
    let mut b = must(Actor::spawn(&server, &name));
    let st = state_pairs(&mut b, 0);
    assert!(
        st.len() == 1 && st[0].0 == 103 && st[0].1 > 0,
        "the side's war and its time: {st:?}"
    );
    assert_eq!(list(&mut b, 0).1.guilds.len(), 4, "and the guild list");
    wins.insert(1, b);

    // ---- the hundred ----
    gm(&mut wins[0], "/lv mercenary 120");
    gm(&mut wins[0], "/ok");
    gm(&mut wins[0], "/ud");
    let km = mark(&mut wins[2]);
    assert!(sr.monsters.iter().all(|r| r.id != "MI_AIBATT1"));
    let (stray, _) = must(combat::spawn(&mut wins[0], "MI_AIBATT1", 1, false));
    assert!(slay(&mut wins[0], stray[0]));
    must(wins[0].wait_ticks(5));
    assert_eq!(
        row(&mut out, CONT_EAST, wg).kills,
        0,
        "a monster not on the list does not count"
    );
    let total = sr.total("NORMAL");
    clear(&mut wins[0], wroom, &normal, total - 1);
    must(wins[0].wait_ticks(5));
    let r = row(&mut out, CONT_EAST, wg);
    assert_eq!(
        (r.kills, r.pending, r.war.as_str()),
        (total - 1, 0, "Normal"),
        "one short"
    );
    clear(&mut wins[0], wroom, &normal, 1);
    must(wins[0].wait_ticks(5));
    let counts: Vec<(i32, i32)> = (1..=total).map(|k| (windex, k)).collect();
    assert_eq!(
        kill_counts(&mut wins[2], km),
        counts,
        "every kill to the line-up, outside too"
    );
    let r = row(&mut out, CONT_EAST, wg);
    assert_eq!((r.kills, r.war.as_str()), (0, "MidBoss"));

    // ---- the mid-boss; the earlier monsters no longer count ----
    let (stray, _) = must(combat::spawn(&mut wins[0], &first.id, 1, false));
    assert!(slay(&mut wins[0], stray[0]));
    must(wins[0].wait_ticks(5));
    let r = row(&mut out, CONT_EAST, wg);
    assert_eq!((r.kills, r.war.as_str()), (0, "MidBoss"), "{}", first.id);
    enter(&mut wins[1], EAST, wroom, NORMAL_SPOT);
    let mid = sr.rows("MIDBOSS");
    clear(&mut wins[0], wroom, &mid, sr.total("MIDBOSS"));
    must(wins[0].wait_ticks(5));

    // ---- the boss: the line-up inside goes to the boss spot, later entrants too ----
    assert_eq!(row(&mut out, CONT_EAST, wg).war, "Boss");
    assert_spot(&mut wins[0], wroom, BOSS_SPOT, "to the boss");
    assert_spot(&mut wins[1], wroom, BOSS_SPOT, "to the boss");
    assert_ne!(must(wins[2].detail()).world, wroom, "Winc still outside");
    enter(&mut wins[2], EAST, wroom, BOSS_SPOT);
    let boss = sr.rows("BOSS");
    let omark = mark(&mut out);
    let marks: Vec<usize> = wins.iter_mut().map(mark).collect();
    clear(&mut wins[0], wroom, &boss, sr.total("BOSS"));
    must(wins[0].wait_ticks(5));

    // ---- the win ----
    assert_eq!(
        war_states(&mut wins[2], km),
        vec![(windex, 2), (windex, 3), (windex, 4)],
        "mid-boss, boss, win"
    );
    assert_eq!(
        captions(&mut out, omark),
        vec![text(
            &out,
            "TID_GAME_SECRETROOM_WINNER",
            &[&east, "Winners"]
        )]
    );
    for (a, m) in wins.iter_mut().zip(&marks) {
        assert_eq!(
            state_pairs(a, *m),
            vec![(104, ms(sr.close_wait))],
            "{}",
            a.name
        );
    }
    // the winner's master is asked for the tax rates, nobody else (the rates themselves: tax.rs)
    let asked = |a: &mut Actor<'_>, m: usize| -> Vec<u32> {
        must(a.drain());
        a.log[m..]
            .iter()
            .filter_map(|e| match &e.msg {
                Msg::TaxSetTaxRateOpenWnd(w) => Some(w.continent),
                _ => None,
            })
            .collect()
    };
    assert_eq!(asked(&mut wins[0], marks[0]), vec![CONT_EAST]);
    assert!(asked(&mut wins[1], marks[1]).is_empty());
    assert!(asked(&mut dies[0], d0).is_empty());

    // ---- sent out, the results ----
    clock.skip(&mut out, (sr.close_wait - 4) * TPS);
    assert_eq!(side(&mut out, CONT_EAST).0, "CloseWait");
    must(out.wait_ticks(secs(7)));
    for a in &mut wins {
        assert_at(a, 1, REVIVAL_EAST, 1.0, "sent out");
    }
    let p = panel(&mut out);
    assert_eq!((p.state.as_str(), p.round), ("Close", round + 1));
    assert_eq!(stored(&out, round, CONT_EAST, wg), Stored::Won);
    for g in [dg, qg, lg] {
        assert_eq!(stored(&out, round, CONT_EAST, g), Stored::Lost);
    }
    for a in [&mut wins[0], &mut dies[0], &mut quits[0], &mut back] {
        assert!(mailed_gold(a).is_empty(), "{}: no penya back", a.name);
    }

    // ---- next week: every guild fails, the side ends without waiting for WarTime ----
    let b = sr.min_penya;
    must(travel::to_npc(&mut wins[0], EAST));
    set_gold(&mut wins[0], u64::try_from(b).unwrap());
    bid(&mut wins[0], b, b);
    cross(&mut clock, &mut out, sr.open);
    must(out.wait_ticks(20));
    line_up(&mut wins[0], &w_ids);
    leave_state(&mut clock, &mut out, "LineUp", sr.line_up);
    leave_state(&mut clock, &mut out, "Entrance", sr.entrance);
    leave_state(&mut clock, &mut out, "WarWait", sr.war_wait);
    let omark = mark(&mut out);
    must(out.wait_ticks(secs(5)));
    assert_eq!(
        captions(&mut out, omark),
        vec![text(&out, "TID_GAME_SECRETROOM_NOWINNER", &[&east])],
        "m_nFailedGuild >= the guilds"
    );
    assert_eq!(side(&mut out, CONT_EAST).0, "CloseWait");
}
