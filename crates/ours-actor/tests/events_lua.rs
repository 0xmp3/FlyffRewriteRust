//! The Lua event system and attendance (test coverage plan, item 32 first half, issue #38; V15: `__VER >= 9 //
//! __EVENTLUA`, VS19 `WORLDSERVER/VersionCommon.h` defines `__EVENTLUA_GIFT`, `_KEEPCONNECT`, `__EVENT_1101`,
//! `__EVENT_1101_2`, `__MAINSERVER`). Every expectation is written from retail V15's C++ and Lua (VS19 `Source`,
//! `Resource/LuaFunc/EventFunc.lua`, quoted below) and from Resource files this test reads itself (`Event.lua`,
//! `propEvent.inc`'s event 531), never from upstream's port (`flyff-game/src/event/*`); upstream's admin events panel
//! is read as the SUBJECT.
//!
//! Retail:
//! - **The windows** (`EventFunc.lua` `GetEventState`, run once a minute by the database server, which sends the
//!   changes to the world, `DPDatabaseClient.cpp:2938` `OnEventStateLua`): an event runs while `nStart <= now <
//!   nEnd` (`os.date("%Y%m%d%H%M")`, local time): the start minute is in, the end minute is out. Each change is told
//!   to every player (`CUserMng::AddEventLua`: `AddEventLuaDesc( bState, GetDesc(id) )`, 1 started, 0 ended); a
//!   player who logs in gets every running event with state 2 (`CUser::AddEventLuaDesc()`, `User.cpp:3687`).
//! - **The factors** (`EventFunc.lua`): `GetExpFactor`, `GetGoldDropFactor` multiply the running events' factors
//!   from 1; `GetAttackPower` / `GetDefensePower` ADD the running events' powers to **1**, not 0
//!   (`local nAttackPower = 1`): with Event.lua loaded every attack gets +1 ATK and every defence +1 DEF even
//!   when no event runs (`AttackArbiter.cpp:339` `nATK += GetAttackPower()`, `MoverAttack.cpp:520`). A retail quirk,
//!   kept.
//! - **Kill EXP** (`MoverParam.cpp:1094-1099`, V15 `__GUILD_HOUSE` branch): `nExp = (EXPINTEGER)( nExp *
//!   GetExpFactor() )`, where `CMover::GetExpFactor` multiplies the Lua event factor in (`MoverParam.cpp:4222`).
//! - **Level-up gifts** (`MoverParam.cpp:1431-1457`, `EventLua.cpp:513` `SetLevelUpGift`): only for a level reached
//!   for the first time (`m_nDeathLevel < m_nLevel`); `GetLevelUpGift( nLevel, m_playAccount.lpszAccount )` returns
//!   the running events' gifts whose `nLevel` equals the level and whose account is `"all"` or found in the ACCOUNT
//!   NAME (`string.find`); each goes into the bag (`CreateItem`) or by mail, and the player reads
//!   `TID_GAME_EVENT_LEVELUP_GIFT` with `"\"%s\""` of the item name.
//! - **Keep-connect** (`EventLua.cpp:774-874`, `User.cpp:485-500`): once a second per player, `dwTick >
//!   m_dwTickKeepConnect + GetKeepConnectTime()` queues the player and restarts its count; while no such event runs
//!   the count restarts every second. The queue mails each item of `GetKeepConnectItem` with no title and no text
//!   (`SendQueryPostMail( idPlayer, 0, itemElem, 0, "", "" )`).
//! - **Attendance** (`spevent.cpp:507-531`, `User.cpp:7510-7608`, run once a minute, `ThreadMng.cpp:330`): while
//!   event 531 (`propEvent.inc`, "Play For Rewards: Part 2") is on, the day `nBit` = whole days since the window's
//!   begin; every player of level 16 or more whose bit is not set: `m_dwEventElapsed < nBit` restarts the minutes at
//!   1, else `++m_dwEventTime >= 60` (`__MAINSERVER`) sets the bit, sends `CallTheRoll` and mails `II_SYS_SYS_EVE_FUN01`
//!   x2 plus the milestone items of the count of set bits (5: `II_CHR_FOO_COO_REMANTIS` x3 ...), one mail per item,
//!   titled `TID_GAME_EVENT_MAIL_CALLTHEROLL_TITLE`, text `TID_GAME_EVENT_MAIL_CALLTHEROLL` (`%d` the count, `%s` the
//!   item name). `/ctr n` (`TextCmd_CallTheRoll`) clears the flags and counters and sets the bits `62 - i`.
//!
//! The test events are appended to retail's own `Event.lua` (which ships none) in an overrides folder; the server runs
//! with `server.timezone = "UTC"` and its wall clock set by hand (`WallClockSource::Offset`: it runs on from each
//! setting; a frozen clock stops the attack timers). Stand-ins, named: `/lv` (the start levels), `/ok` (one-hit
//! kills: the kills are the means, their EXP the subject), `/le 531 1` (`TextCmd_LocalEvent`: upstream's minute cursor never runs a clock set BACK
//! to 2009, so event 531's own window edge is not what turns it on here), `/ctr 4` (four earlier days).
//!
//! **Open: B126** (#45): upstream calls `GetLevelUpGift` with the decimal account ID, not the account NAME
//! (`event/gifts.rs`, its own note), so a gift addressed to an account pattern never comes; the case below asserts
//! today's behaviour and prints `open: B126`, so a fix turns it red on purpose.
//!
//! Not covered: the gold factor's effect on a kill's penya (random amounts), the ATK / DEF powers' effect on damage
//! (random), the item and piece drop rates, `SetItem` event drops and `SetSpawn`, coupons, the cheer / rain / snow
//! factors, the shop factors, the auto notice, a gift into a full bag (the mail path), a gift for a level regained
//! after a death, event 531's window edges and the bit past 62, what persists over a server restart.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor -E
//! 'test(/^events_lua::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::count_of;
use common::must;
use flyff_game::admin::queries::content::events::EventsPanel;
use flyff_game::tick::WallClockSource;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{combat, events, mail, stats};
use ours_testkit::TestServer;

/// Ticks in one second and one minute (every minute job runs once per [`MINUTE`] ticks).
const SEC: u32 = 15;
const MINUTE: u32 = 60 * SEC;
/// A monster that gives EXP at level 30 (also used by `campus.rs`, `death_revival.rs`).
const EXP_MONSTER: &str = "MI_SKELWOLF";
/// The keep-connect interval of the test event (`MIN(2)`), in seconds.
const KEEP_SECS: u32 = 120;

/// The test events, appended to retail's `Event.lua`. `{acct}` becomes a part of the hunter's account NAME.
const TEST_EVENTS: &str = r#"
-- ours: the test events of ours-actor/tests/events_lua.rs
AddEvent( "OURS RATES" )
	SetTime( "2030-01-01 10:00", "2030-01-01 11:00" )
	SetExpFactor( 2.5 )
	SetGoldDropFactor( 3 )
	SetAttackPower( 150 )
	SetDefensePower( 100 )
	SetLevelUpGift( 31, "all", "II_CHR_FOO_COO_REMANTIS", 3, 0 )
	SetLevelUpGift( 31, "{acct}", "II_SYS_TICKET_KEBARAS001", 1, 0 )
	SetLevelUpGift( 32, "all", "II_SYS_SYS_EVE_FUN01", 1, 0 )
AddEvent( "OURS OVERLAP" )
	SetTime( "2030-01-01 10:30", "2030-01-01 12:00" )
	SetExpFactor( 2 )
	SetAttackPower( 50 )
AddEvent( "OURS KEEP" )
	SetTime( "2030-01-02 10:00", "2030-01-02 11:00" )
	SetKeepConnectEvent( MIN(2), "II_SYS_SYS_EVE_FUN01", 1 )
"#;

/// The part of the hunter's account name the account gift is addressed to (`Actor::spawn` names accounts
/// `a<hex><hex><lowercase name>`, at most 16 characters: "evhunter" fits whole).
const ACCT_PART: &str = "evhunter";

fn resource() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19"))
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's `days_from_civil`).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Unix milliseconds of a UTC date and time.
fn at(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    ((days(y, mo, d) * 24 + h) * 60 + mi) * 60_000 + s * 1000
}

/// A server on retail's data with the test events in an overrides folder (Event.lua = retail's file + [`TEST_EVENTS`]).
fn start_with_events(tag: &str) -> Option<TestServer> {
    // no game data: skip (or fail) before reading any Resource file
    ours_testkit::needs_resource_vs19()?;
    let dir = std::env::temp_dir().join(format!("ours-events-lua-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut lua = std::fs::read(resource().join("Event.lua")).expect("retail Event.lua");
    lua.extend_from_slice(TEST_EVENTS.replace("{acct}", ACCT_PART).as_bytes());
    std::fs::write(dir.join("Event.lua"), lua).unwrap();
    let path = dir.display().to_string().replace('\\', "/");
    common::start_with(&[
        ("server.timezone", toml::Value::String("UTC".to_owned())),
        ("paths.overrides_dir", toml::Value::String(path)),
    ])
}

/// Puts the wall clock at `ms` and lets it RUN from there (`WallClockSource::Offset`, as `TestServer::skip` does): a
/// frozen clock also stops the attack timers (a kill never ends). Each boundary below leaves a minute of slack.
fn set(server: &TestServer, ms: i64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let now = i64::try_from(now).unwrap();
    server
        .handle()
        .wall_clock()
        .set_source(WallClockSource::Offset(ms - now));
}

/// Runs one minute of ticks: every minute job (the Event.lua pass, the attendance roll) runs exactly once.
fn minute(a: &mut Actor<'_>) {
    must(a.fast_forward(MINUTE));
}

/// The start / end messages since `mark` (`EventLuaDesc` state 1 / 0); the state-2 resend of the running events
/// every `SEC_SAVEPLAYER` (90 s, `User.cpp:507-520`) and at login is left out.
fn changes(a: &Actor<'_>, mark: usize) -> Vec<(i32, String)> {
    events::descs_since(a, mark)
        .into_iter()
        .filter(|(state, _)| *state != 2)
        .collect()
}

fn panel(a: &mut Actor<'_>) -> EventsPanel {
    must(events::panel(a))
}

fn running(p: &EventsPanel) -> Vec<String> {
    p.running.iter().map(|r| r.desc.clone()).collect()
}

fn modf(p: &EventsPanel, key: &str) -> f64 {
    p.modifiers[key]
        .as_f64()
        .unwrap_or_else(|| panic!("modifier {key} in {}", p.modifiers))
}

/// `(exp, attack, defense, gold)` of the cached Lua modifiers.
fn rates(p: &EventsPanel) -> (f64, f64, f64, f64) {
    (
        modf(p, "lua_exp"),
        modf(p, "lua_attack"),
        modf(p, "lua_defense"),
        modf(p, "lua_gold"),
    )
}

/// The EXP one kill of [`EXP_MONSTER`] gave (the level must not change).
fn kill_exp(a: &mut Actor<'_>) -> i64 {
    let before = stats::progress(a);
    must(combat::hunt(a, EXP_MONSTER, 1));
    must(a.wait_ticks(3));
    let after = stats::progress(a);
    assert_eq!(after.level, before.level, "setup: one kill kept the level");
    after.exp - before.exp
}

fn tid(a: &Actor<'_>, name: &str) -> u32 {
    must(a.define(name))
}

/// The defined texts since `mark`, `(tid, args)`.
fn texts(a: &Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some((t.tid as u32, t.args.clone())),
            _ => None,
        })
        .collect()
}

fn item_name(a: &Actor<'_>, define: &str) -> String {
    let id = tid(a, define);
    a.host().data().item(id).map(|p| p.name.clone()).unwrap()
}

/// The mails in `a`'s box now.
fn mails(a: &mut Actor<'_>) -> Vec<flyff_proto::pb::Mail> {
    must(mail::mailbox(a));
    mail::last_box(a).unwrap_or_default()
}

/// `(item define id, count)` of each mail with an item.
fn mail_items(m: &[flyff_proto::pb::Mail]) -> Vec<(u32, i32)> {
    m.iter()
        .filter_map(|m| m.item.as_ref().map(|i| (i.item_id, i.num)))
        .collect()
}

#[test]
fn lua_events_follow_their_windows() {
    let Some(server) = start_with_events("windows") else {
        return;
    };
    set(&server, at(2030, 1, 1, 9, 58, 0));
    let mut a = must(Actor::spawn(&server, "Evhunter"));
    must(a.gm("/lv mercenary 30"));
    must(a.gm("/ok"));
    minute(&mut a);

    // retail's Event.lua loaded, the three test events listed, none running; ATK / DEF +1 already (the quirk)
    let p = panel(&mut a);
    assert!(p.events_ready, "Event.lua is ready: {:?}", p.families);
    let titles: Vec<&str> = p.events.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, ["OURS RATES", "OURS OVERLAP", "OURS KEEP"]);
    assert!(
        running(&p).is_empty(),
        "nothing runs at 09:58: {:?}",
        p.running
    );
    assert_eq!(
        rates(&p),
        (1.0, 1.0, 1.0, 1.0),
        "no event: retail's 1 + 0 ATK / DEF"
    );
    let base = kill_exp(&mut a);
    assert!(base > 0, "setup: {EXP_MONSTER} gives EXP at level 30");

    // the last minute before the start is out
    set(&server, at(2030, 1, 1, 9, 59, 0));
    let mark = a.log.len();
    minute(&mut a);
    assert!(changes(&a, mark).is_empty());
    assert!(
        running(&panel(&mut a)).is_empty(),
        "09:59 is before the start"
    );

    // 10:00: OURS RATES starts, the player is told (state 1)
    set(&server, at(2030, 1, 1, 10, 0, 0));
    let mark = a.log.len();
    minute(&mut a);
    assert_eq!(changes(&a, mark), [(1, "OURS RATES".to_owned())]);
    let p = panel(&mut a);
    assert_eq!(running(&p), ["OURS RATES"]);
    assert_eq!(rates(&p), (2.5, 151.0, 101.0, 3.0));

    // a kill: (EXPINTEGER)( nExp * 2.5 )
    let got = kill_exp(&mut a);
    let want = (base as f32 * 2.5_f32) as i64;
    eprintln!("kill EXP: base {base}, in OURS RATES {got} (want {want})");
    assert_eq!(got, want, "the event factor on a kill");

    // level 31 for the first time: the "all" gift into the bag with its text; the level-32 gift does not come
    let remantis = count_of(&mut a, "II_CHR_FOO_COO_REMANTIS");
    let ticket = count_of(&mut a, "II_SYS_TICKET_KEBARAS001");
    let fun = count_of(&mut a, "II_SYS_SYS_EVE_FUN01");
    let mark = a.log.len();
    let mut kills = 0;
    while stats::progress(&a).level < 31 && kills < 400 {
        must(combat::hunt(&mut a, EXP_MONSTER, 1));
        kills += 1;
    }
    must(a.wait_ticks(3));
    assert_eq!(stats::progress(&a).level, 31, "{kills} kills reached 31");
    assert_eq!(count_of(&mut a, "II_CHR_FOO_COO_REMANTIS"), remantis + 3);
    assert_eq!(
        count_of(&mut a, "II_SYS_SYS_EVE_FUN01"),
        fun,
        "no level-32 gift at 31"
    );
    let gift_text = (
        tid(&a, "TID_GAME_EVENT_LEVELUP_GIFT"),
        vec![format!("\"{}\"", item_name(&a, "II_CHR_FOO_COO_REMANTIS"))],
    );
    let said = texts(&a, mark);
    assert!(
        said.contains(&gift_text),
        "the gift text {gift_text:?} in {said:?}"
    );
    // retail: string.find( "<account name>", "evhunter" ) matches, the ticket comes. Upstream passes the account ID
    let tickets = count_of(&mut a, "II_SYS_TICKET_KEBARAS001") - ticket;
    eprintln!("open: B126 account gift by name: {tickets} ticket(s), retail 1");
    assert_eq!(
        tickets, 0,
        "B126 fixed? the account gift came: assert retail's 1 now"
    );

    // 10:30: OURS OVERLAP starts too: factors multiply, powers add to 1
    set(&server, at(2030, 1, 1, 10, 30, 0));
    let mark = a.log.len();
    minute(&mut a);
    assert_eq!(changes(&a, mark), [(1, "OURS OVERLAP".to_owned())]);
    let p = panel(&mut a);
    assert_eq!(running(&p), ["OURS RATES", "OURS OVERLAP"]);
    assert_eq!(rates(&p), (5.0, 201.0, 101.0, 3.0));

    // a player logging in now is told both running events (state 2), in id order
    set(&server, at(2030, 1, 1, 10, 45, 0));
    let mut late = must(Actor::spawn(&server, "Evlate"));
    must(late.wait_ticks(3));
    assert_eq!(
        events::descs_since(&late, 0),
        [(2, "OURS RATES".to_owned()), (2, "OURS OVERLAP".to_owned())]
    );

    // 10:59 is still in, 11:00 (the end minute) is out
    set(&server, at(2030, 1, 1, 10, 59, 0));
    let mark = a.log.len();
    minute(&mut a);
    assert!(changes(&a, mark).is_empty(), "10:59 changes nothing");
    set(&server, at(2030, 1, 1, 11, 0, 0));
    let mark = a.log.len();
    let late_mark = late.log.len();
    minute(&mut a);
    must(late.wait_ticks(1));
    assert_eq!(changes(&a, mark), [(0, "OURS RATES".to_owned())]);
    assert_eq!(
        changes(&late, late_mark),
        [(0, "OURS RATES".to_owned())],
        "every player is told"
    );
    let p = panel(&mut a);
    assert_eq!(running(&p), ["OURS OVERLAP"]);
    assert_eq!(rates(&p), (2.0, 51.0, 1.0, 1.0));
    let overlap = kill_exp(&mut a);

    // 12:00: nothing runs; a kill gives the plain EXP again
    set(&server, at(2030, 1, 1, 12, 0, 0));
    let mark = a.log.len();
    minute(&mut a);
    assert_eq!(changes(&a, mark), [(0, "OURS OVERLAP".to_owned())]);
    let p = panel(&mut a);
    assert!(running(&p).is_empty());
    assert_eq!(rates(&p), (1.0, 1.0, 1.0, 1.0));
    let plain = kill_exp(&mut a);
    eprintln!("kill EXP at 31: in OURS OVERLAP {overlap}, after the events {plain}");
    assert!(plain > 0, "a kill at 31 gives EXP");
    assert_eq!(
        overlap,
        (plain as f32 * 2.0_f32) as i64,
        "OURS OVERLAP's factor alone"
    );

    // level 32 with no event running: OURS RATES' level-32 gift does not come
    let mut kills = 0;
    while stats::progress(&a).level < 32 && kills < 400 {
        must(combat::hunt(&mut a, EXP_MONSTER, 1));
        kills += 1;
    }
    must(a.wait_ticks(3));
    assert_eq!(stats::progress(&a).level, 32, "{kills} kills reached 32");
    assert_eq!(
        count_of(&mut a, "II_SYS_SYS_EVE_FUN01"),
        fun,
        "no gift from an event that ended"
    );
}

#[test]
fn keep_connect_mails_while_its_event_runs() {
    let Some(server) = start_with_events("keep") else {
        return;
    };
    set(&server, at(2030, 1, 2, 9, 59, 0));
    let mut a = must(Actor::spawn(&server, "Evkeeper"));
    minute(&mut a);
    assert!(mails(&mut a).is_empty(), "setup: an empty mailbox");

    // no keep-connect event yet: two minutes online pay nothing
    must(a.fast_forward(KEEP_SECS * SEC + 10 * SEC));
    assert!(mails(&mut a).is_empty(), "nothing before OURS KEEP runs");

    // OURS KEEP starts: the count starts at the start (it restarted every second before)
    set(&server, at(2030, 1, 2, 10, 0, 0));
    let mark = a.log.len();
    let mut t0 = None;
    for _ in 0..MINUTE {
        must(a.tick());
        if !changes(&a, mark).is_empty() {
            t0 = Some(a.now());
            break;
        }
    }
    let t0 = t0.expect("OURS KEEP started within a minute");
    assert_eq!(changes(&a, mark), [(1, "OURS KEEP".to_owned())]);
    let fun = tid(&a, "II_SYS_SYS_EVE_FUN01");
    let run_to = |a: &mut Actor<'_>, secs: u32| {
        let until = t0 + u64::from(secs * SEC);
        let left = until.saturating_sub(a.now());
        must(a.fast_forward(u32::try_from(left).unwrap()));
    };

    // more than 120 s after the start (checked once a second): one mail, the item, no title, no text
    run_to(&mut a, KEEP_SECS - 5);
    assert!(mails(&mut a).is_empty(), "nothing before 120 s");
    run_to(&mut a, KEEP_SECS + 10);
    let m = mails(&mut a);
    assert_eq!(mail_items(&m), [(fun, 1)], "one keep-connect mail: {m:?}");
    assert_eq!(
        (m[0].title.as_str(), m[0].text.as_str(), m[0].gold),
        ("", "", 0)
    );

    // the count restarted at the mail: the second one after another 120 s
    run_to(&mut a, 2 * KEEP_SECS - 5);
    assert_eq!(mails(&mut a).len(), 1, "no second mail before 240 s");
    run_to(&mut a, 2 * KEEP_SECS + 10);
    assert_eq!(mail_items(&mails(&mut a)), [(fun, 1), (fun, 1)]);

    // while it runs, the running event is resent with state 2 on the save timer: every SEC_SAVEPLAYER (90 s)
    let resends: Vec<u64> = a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::EventLuaDesc(d) if d.state == 2 => {
                assert_eq!(d.description, "OURS KEEP");
                Some(e.tick)
            }
            _ => None,
        })
        .collect();
    eprintln!("state-2 resends at ticks {resends:?} (start {t0})");
    assert!(resends.len() >= 2, "resends in 250 s: {resends:?}");
    for w in resends.windows(2) {
        assert_eq!(
            w[1] - w[0],
            u64::from(90 * SEC),
            "the resend cadence: {resends:?}"
        );
    }

    // the event ends at 11:00: no more mails however long the player stays
    set(&server, at(2030, 1, 2, 11, 0, 0));
    let mark = a.log.len();
    minute(&mut a);
    assert_eq!(changes(&a, mark), [(0, "OURS KEEP".to_owned())]);
    must(a.fast_forward(3 * KEEP_SECS * SEC));
    assert_eq!(mails(&mut a).len(), 2, "no mail after the end");
}

/// The `call_the_roll` job's run count (upstream's scheduler, read through the events panel).
fn roll_runs(a: &mut Actor<'_>) -> u64 {
    let p = panel(a);
    p.jobs
        .iter()
        .find(|j| j.name == "call_the_roll")
        .unwrap_or_else(|| panic!("no call_the_roll job in {:?}", p.jobs))
        .runs
}

/// Runs `n` minutes in one step and checks that exactly `n` attendance rolls ran (one a minute).
fn rolls(a: &mut Actor<'_>, n: u32) {
    let before = roll_runs(a);
    let t = std::time::Instant::now();
    must(a.fast_forward(n * MINUTE));
    eprintln!("{n} minutes in {:?}", t.elapsed());
    assert_eq!(roll_runs(a), before + u64::from(n), "one roll a minute");
}

/// `retail's text` with printf's `%d` and `%s` filled in order.
fn printf(template: &str, count: u32, name: &str) -> String {
    template
        .replacen("%d", &count.to_string(), 1)
        .replacen("%s", name, 1)
}

/// Event 531's window in retail's `propEvent.inc` (UTF-16): `[begin, end]` as `[year, month, day, hour]`.
fn attendance_window() -> ([i64; 4], [i64; 4]) {
    let raw = std::fs::read(resource().join("propEvent.inc")).unwrap();
    assert_eq!(&raw[..2], [0xff, 0xfe], "propEvent.inc is UTF-16");
    let units: Vec<u16> = raw[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let text = String::from_utf16_lossy(&units);
    let body = &text[text.find("Event\t531").expect("event 531")..];
    let time = &body[body.find("Time").unwrap()..];
    let nums: Vec<i64> = time[time.find('{').unwrap() + 1..time.find('}').unwrap()]
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    (
        [nums[0], nums[1], nums[2], nums[3]],
        [nums[4], nums[5], nums[6], nums[7]],
    )
}

#[test]
fn attendance_pays_daily_and_on_milestones() {
    let Some(server) =
        common::start_with(&[("server.timezone", toml::Value::String("UTC".to_owned()))])
    else {
        return;
    };
    let (begin, end) = attendance_window();
    eprintln!("event 531: {begin:?} .. {end:?}");
    assert_eq!(
        days(end[0], end[1], end[2]) - days(begin[0], begin[1], begin[2]),
        35,
        "retail's 35 days (the last milestone is the 35th)"
    );
    let day = |n: i64| at(begin[0], begin[1], begin[2] + n, begin[3], 5, 0);
    set(&server, day(0));
    let mut a = must(Actor::spawn(&server, "Rollcall"));
    let mut low = must(Actor::spawn(&server, "Rolllow"));
    must(a.gm("/lv mercenary 16"));
    must(low.gm("/lv vagrant 15"));
    assert_eq!(
        (stats::progress(&a).level, stats::progress(&low).level),
        (16, 15)
    );
    let on = must(a.gm("/le 531 1"));
    eprintln!("/le 531 1: {on:?}");

    let fun = tid(&a, "II_SYS_SYS_EVE_FUN01");
    let remantis = tid(&a, "II_CHR_FOO_COO_REMANTIS");
    let title = a
        .host()
        .data()
        .texts
        .get(tid(&a, "TID_GAME_EVENT_MAIL_CALLTHEROLL_TITLE"))
        .to_owned();
    let body = a
        .host()
        .data()
        .texts
        .get(tid(&a, "TID_GAME_EVENT_MAIL_CALLTHEROLL"))
        .to_owned();

    // day 0: 59 minutes pay nothing, the 60th sets bit 0 and mails FUN01 x2 (count 1); level 15 gets nothing
    let mark = a.log.len();
    rolls(&mut a, 59);
    assert!(
        events::roll_bits_since(&a, mark).is_empty(),
        "59 minutes: no roll yet"
    );
    assert!(mails(&mut a).is_empty());
    rolls(&mut a, 1);
    must(a.wait_ticks(3));
    assert_eq!(events::roll_bits_since(&a, mark), [1_i64]);
    let m = mails(&mut a);
    assert_eq!(mail_items(&m), [(fun, 2)], "day 1's mail: {m:?}");
    assert_eq!(m[0].title, title);
    assert_eq!(
        m[0].text,
        printf(&body, 1, &item_name(&a, "II_SYS_SYS_EVE_FUN01"))
    );
    must(low.wait_ticks(1));
    assert!(
        events::roll_bits_since(&low, 0).is_empty(),
        "level 15 is not rolled"
    );
    assert!(mails(&mut low).is_empty(), "level 15 gets nothing");

    // the same day: no second reward
    rolls(&mut a, 3);
    assert_eq!(events::roll_bits_since(&a, mark).len(), 1);
    assert_eq!(mails(&mut a).len(), 1);

    // four earlier days (/ctr 4: bits 62..59, counters cleared), then day 1: the counter restarts at 1 on the new
    // day, the 60th minute sets bit 1, the count is 5: FUN01 x2 and the milestone REMANTIS x3
    must(a.gm("/ctr 4"));
    set(&server, day(1));
    // with event 531 off the minutes do not count: 30 off, then 59 on still pay nothing
    must(a.gm("/le 531 0"));
    let mark = a.log.len();
    rolls(&mut a, 30);
    assert!(
        events::roll_bits_since(&a, mark).is_empty(),
        "event 531 off"
    );
    must(a.gm("/le 531 1"));
    rolls(&mut a, 59);
    assert!(
        events::roll_bits_since(&a, mark).is_empty(),
        "day 1, 59 minutes"
    );
    rolls(&mut a, 1);
    must(a.wait_ticks(3));
    let want_bits = (0b1111_i64 << 59) | (1 << 1);
    assert_eq!(events::roll_bits_since(&a, mark), [want_bits]);
    let m = mails(&mut a);
    let mut items = mail_items(&m);
    items.sort_unstable();
    let mut want = vec![(fun, 2), (fun, 2), (remantis, 3)];
    want.sort_unstable();
    assert_eq!(items, want, "day 1's mails: {m:?}");
    let remantis_mail = m
        .iter()
        .find(|m| m.item.as_ref().is_some_and(|i| i.item_id == remantis))
        .unwrap();
    assert_eq!(
        remantis_mail.text,
        printf(&body, 5, &item_name(&a, "II_CHR_FOO_COO_REMANTIS"))
    );
}
