//! The rainbow race (test coverage plan, item 32c, issue #87; V15: `#if __VER >= 13 // __RAINBOW_RACE`, and VS19 builds
//! with `__VER 15`: the commented-out `#define __RAINBOW_RACE` of `VersionCommon.h` is a leftover label). Every
//! expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and from the Resource files this test reads
//! itself (`RainbowRace.lua`, the `.dyo` placement), never from upstream's port (`flyff-game/src/event/rainbow`).
//!
//! Retail (`_Common/RainbowRace.cpp`, `LuaFunc/RainbowRaceFunc.lua`, `WORLDSERVER/MiniGame*.cpp`):
//! - **The switch:** `EVE_RAINBOWRACE` (`WorldServer.ini` `RAINBOWRACE`) gates `Process()` (`ThreadMng.cpp:429`) and the
//!   placement of `MaFl_RainbowStart` (`WorldFile.cpp:1164`).
//! - **Applying** (`SetApplicationUser`): outside `RR_APPLICATION` `TID_GAME_RAINBOWRACE_ISNOTAPPLICATIONTIME`; then
//!   `GetGold() < GetPayPenya()` = `TID_GAME_LACKMONEY`, BEFORE the already-applied test
//!   (`TID_GAME_RAINBOWRACE_ISAPPLICATIONED`); else the fee is taken and `TID_GAME_RAINBOWRACE_APPLICATION_COMPLETE`. The
//!   window is `nStartTime <= HHMM < nEndTime` on the script's weekday (`IsApplicationTime`); a day without a row costs
//!   1,000,000 (`GetPayPenya`).
//! - **The run** (`Process`, once a second): closed -> application (a caption) -> closed; at `nOpenTime` open: nobody
//!   applied = closed again, else wait (a caption, `Wait_Time`) -> ready (two captions, `Ready_Time`) -> the race
//!   (`SetNPC`: the script's eight NPCs, a caption, `Progress_Time`), each after `GetNextTime() < dwTick`.
//!   `BeginRainbowRace`: whoever is offline is out, the others get their state (`CRainbowRace::Serialize`: the game bit,
//!   the completed bits, `GetNextTime() - GetTickCount()`).
//! - **The games:** a packet for another game than the current one = `TID_GAME_RAINBOWRACE_ISNOTNOWMINIGAME`. A finished
//!   game sets its bit and draws the next one (`SetNextMiniGame`: `xRandom( 7 )`, then down past the completed ones, 0
//!   wraps to 6); the seven games are described at [`the_games_by_the_thousand`].
//! - **Finishing** (`SetRanking`): `TID_GAME_RAINBOWRACE_ISNOTALLCOMPLETED`, `TID_GAME_RAINBOWRACE_ISFINISHED`, else the
//!   state goes to zero and `TID_GAME_RAINBOWRACE_FINISH` tells the rank.
//! - **The prizes, by mail:** each finished game `SEC( 15 )` later, or at the end of the race, the script's row of the
//!   weekday and the number of games finished so far (`SetMiniGamePrize`; VS19: Saturday, 4 to 7), bound by its
//!   `byFlag`; at the end rank r of the script's ten rows gets `(int)( fee x rate / 100 x GetApplicantNum() )`
//!   (`SetPrize`), where the applicants are those still in the race (`SetDropOut` and `BeginRainbowRace` erase).
//! - **The end:** the NPCs vanish with `XI_SKILL_MER_ONE_SPECIALHIT02`, two captions (the second names the winner), the
//!   unfinished racers' state goes to zero (`Clear`), the first five are the previous ranking (`GetPrevRanking`).
//! - **Dropping out:** a logout during the race (`User.cpp:4140` `SetDropOut`), not before it; a finished racer keeps the
//!   rank and is told the zero state at the next login (`DPDatabaseClient.cpp:1209`).
//! - **The teleport block** (`IsEntry`: racing and not finished) = `TID_GAME_RAINBOWRACE_NOTELEPORT`: blink wings
//!   (`MoverSkill.cpp:1769`), Hero Return (`:400`), the couple ring, either side (`:3861`), tickets (`User.cpp:3382`), the
//!   friend summon's request, either side (`DPSrvr.cpp:7924`; its answer `OnSummonFriendConfirm` checks nothing), the party summon's leader (`:8142`) and the
//!   answering member (`:8313`).
//!
//! The server runs with `server.timezone = "UTC"`. Stand-ins, named: the wall clock is set by hand (frozen, except where
//! skills are cast), the tick clock jumps over the waits; `/gg` penya, `/ci` items, `/lv`, `/skilllevelAll`; in the full race
//! every racer but the first passes the games with `/rrpass` (retail's own GM line, `SetNowGameComplete`); the
//! teleport test opens its race on a Friday with `/content rr` and `/rrnext`.
//!
//! Upstream FIXes, checked as such: the race's NPC in reach for every request but a game's plays (retail checked no
//! distance); no play before the race starts; an answer before any question, a typing play without its three texts and a
//! card outside the deck are ignored (retail: 0 was a right answer, a read past the vector, `MP_FALSE`); a racer answering a friend
//! summon asked before the race is refused and both are told (retail teleported the racer out of the race: a hole in
//! the race's own block).
//!
//! Not covered: a GM applying while closed (actors are players), the `/lua` reload, what a server restart keeps (the
//! applicants, the previous ranking; `TestServer::restart` can test it), a race that ends on another day than
//! it began, the overflow of the pot (`nPenya < 0`, over 4,000 applicants), an item among the rank prizes (VS19's rows
//! have none), the client's windows (tier 3).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor -E
//! 'test(/^rainbow_race::/)'`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stderr,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use crate::common;

use common::guild::{count_of, gm, gold, party_of, set_gold, tid, tids};
use common::must;
use flyff_common::rng::{GameRng, named_stream};
use flyff_game::admin::map::EntityKind;
use flyff_game::event::rainbow::games::{self, GameRequest, MpState, RaceGame, RaceGameId, Reply};
use flyff_game::tick::WallClockSource;
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::events::{RainbowReq, RainbowSeen, rainbow, rainbow_panel, rainbow_since};
use ours_actor::systems::{combat, friends, items, mail, trade, travel};
use ours_testkit::TestServer;
use std::collections::{BTreeMap, BTreeSet};

/// Ticks in one second (the race is processed once a second).
const SEC: u32 = 15;
const MIN_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MIN_MS;
const START: &str = "MaFl_RainbowStart";

// `__MINIGAME_PACKET::nState`
const MP_OPENWND: i32 = 1;
const MP_TRUE: i32 = 2;
const MP_FALSE: i32 = 3;
const MP_FINISH: i32 = 4;
const MP_FAIL: i32 = 5;

// `RMG_*` as bits
const KAWI: u32 = 1;
const DICE: u32 = 2;
const MATH: u32 = 4;
const WATCH: u32 = 8;
const TYPING: u32 = 16;
const PAIRS: u32 = 32;
const LADDER: u32 = 64;
const ALL: u32 = 0x7f;

// ---- RainbowRace.lua ------------------------------------------------------------------------------------------------

/// What `RainbowRace.lua` says, read by this test.
#[derive(Debug, Default)]
struct Script {
    /// `SetTime`: the weekday, the window, the opening (ms after midnight) and the fee.
    day: String,
    start: i64,
    end: i64,
    open: i64,
    fee: u64,
    wait: u64,
    ready: u64,
    progress: u64,
    /// `SetNPC`: the mover define, the character key, x, y, z.
    npcs: Vec<(String, String, [f32; 3])>,
    /// `SetPrize`: the fee's percent per rank.
    rates: Vec<f64>,
    /// `SetMiniGamePrize`: the count of finished games -> item, number, flag.
    games: BTreeMap<u32, (String, i32, u32)>,
}

fn script() -> Script {
    let path = std::path::PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").unwrap())
        .join("RainbowRace.lua");
    let text = String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();
    let mut s = Script::default();
    for line in text.lines() {
        let line = line.split("--").next().unwrap().trim();
        if let Some((name, v)) = line.split_once('=') {
            let min: u64 = v
                .trim()
                .strip_prefix("MIN(")
                .and_then(|v| v.strip_suffix(')'))
                .unwrap()
                .parse()
                .unwrap();
            let ms = min * 60 * 1000;
            match name.trim() {
                "Wait_Time" => s.wait = ms,
                "Ready_Time" => s.ready = ms,
                "Progress_Time" => s.progress = ms,
                other => panic!("RainbowRace.lua: {other}"),
            }
            continue;
        }
        let Some((call, args)) = line.split_once('(') else {
            continue;
        };
        let args: Vec<&str> = args[..args.rfind(')').unwrap()]
            .split(',')
            .map(|a| a.trim().trim_matches('"').trim())
            .collect();
        let hm = |v: &str| {
            let (h, m) = v.split_once(':').unwrap();
            (h.parse::<i64>().unwrap() * 60 + m.parse::<i64>().unwrap()) * MIN_MS
        };
        match call.trim() {
            "SetTime" => {
                assert!(s.day.is_empty(), "one SetTime row");
                s.day = args[0].to_owned();
                (s.start, s.end, s.open) = (hm(args[1]), hm(args[2]), hm(args[3]));
                s.fee = args[4].parse().unwrap();
            }
            "SetNPC" => s.npcs.push((
                args[0].to_owned(),
                args[1].to_owned(),
                [2, 3, 4].map(|i| args[i].parse().unwrap()),
            )),
            "SetPrize" => {
                assert_eq!((args[0], args[1]), (s.day.as_str(), "NoItem"));
                s.rates.push(args[4].parse().unwrap());
            }
            "SetMiniGamePrize" => {
                assert_eq!(args[0], s.day);
                s.games.insert(
                    args[1].parse().unwrap(),
                    (
                        args[2].to_owned(),
                        args[3].parse().unwrap(),
                        args[4].parse().unwrap(),
                    ),
                );
            }
            "dofile" => {}
            other => panic!("RainbowRace.lua: {other}"),
        }
    }
    assert_eq!(
        (
            s.day.as_str(),
            s.npcs.len(),
            s.rates.len(),
            s.games.keys().copied().collect::<Vec<_>>()
        ),
        ("Sat", 8, 10, vec![4, 5, 6, 7]),
        "VS19's script: {s:?}"
    );
    s
}

// ---- the clocks -----------------------------------------------------------------------------------------------------

fn race_server() -> Option<TestServer> {
    common::start_with(&[
        ("server.timezone", toml::Value::String("UTC".to_owned())),
        ("events.rainbow_race", toml::Value::Boolean(true)),
    ])
}

fn system_ms() -> i64 {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    i64::try_from(d.as_millis()).unwrap()
}

/// 00:00 UTC of the first Saturday at least one whole day ahead (1970-01-01 was a Thursday).
fn saturday() -> i64 {
    let mut day = system_ms() / DAY_MS + 2;
    while day % 7 != 2 {
        day += 1;
    }
    day * DAY_MS
}

/// Freezes the wall clock at `ms` and runs two 1 s slots.
fn at(server: &TestServer, a: &mut Actor<'_>, ms: i64) {
    server
        .handle()
        .wall_clock()
        .set_source(WallClockSource::Fixed(flyff_common::UnixMs(ms)));
    secs(a, 2);
}

/// Runs `n` seconds of ticks: each has exactly one race slot.
fn secs(a: &mut Actor<'_>, n: u32) {
    must(a.fast_forward(n * SEC));
}

/// Jumps the tick clock alone (`TestServer::skip` would move the wall clock back to its own offset).
fn jump(server: &TestServer, a: &mut Actor<'_>, ms: u64) {
    server.handle().ours_skip_ticks(ms * 15 / 1000).unwrap();
    must(a.drain());
}

/// Lets a phase of `ms` (begun at most 2 s ago) end: 4 s before its end nothing was announced, then its captions come
/// in the first slot after its time. Returns the captions.
fn phase(server: &TestServer, a: &mut Actor<'_>, ms: u64, what: &str) -> Vec<String> {
    let m = a.log.len();
    jump(server, a, ms - 6_000);
    secs(a, 1);
    assert_eq!(captions(a, m), Vec::<String>::new(), "{what}: too early");
    for _ in 0..7 {
        secs(a, 1);
        let c = captions(a, m);
        if !c.is_empty() {
            return c;
        }
    }
    panic!("{what}: nothing after its time");
}

// ---- what a player saw ----------------------------------------------------------------------------------------------

/// The race's own captions (`defineText.h`).
const CAPTIONS: [&str; 7] = [
    "APPLICATION",
    "WAIT",
    "READY01",
    "READY02",
    "START",
    "FINISH01",
    "FINISH02",
];

/// The race's captions since `mark` (`SendCaption( text )`: large, every world). Other systems' captions (the tax, the
/// Secret Room) also come when the clock jumps over their hour.
fn captions(a: &Actor<'_>, mark: usize) -> Vec<String> {
    let ours = CAPTIONS.map(|c| text(a, &format!("TID_GAME_RAINBOWRACE_CAPTION_{c}")));
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::Caption(c)
                if ours
                    .iter()
                    .any(|o| c.text.starts_with(o.split('%').next().unwrap())) =>
            {
                assert!(!c.small && c.world_id == 0, "{c:?}");
                Some(c.text.clone())
            }
            _ => None,
        })
        .collect()
}

/// The diag lines since `mark` (`AddDiagText`).
fn diags(a: &Actor<'_>, mark: usize) -> Vec<String> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect()
}

fn text(a: &Actor<'_>, name: &str) -> String {
    let t = a.host().data().texts.get(tid(a, name)).to_owned();
    assert!(!t.is_empty(), "{name} has a text");
    t
}

/// `sprintf( template, arg )`.
fn fill(template: &str, arg: &str) -> String {
    let i = template
        .find("%d")
        .or_else(|| template.find("%s"))
        .unwrap_or_else(|| panic!("no argument in {template}"));
    format!("{}{arg}{}", &template[..i], &template[i + 2..])
}

/// Sends `req`; the race's messages and the defined texts.
fn ask(a: &mut Actor<'_>, req: RainbowReq) -> (Vec<RainbowSeen>, Vec<u32>) {
    let m = a.log.len();
    let seen = must(rainbow(a, req));
    (seen, tids(a, m))
}

/// `(vec![], [tid])`: refused with that text alone.
fn refused(a: &Actor<'_>, name: &str) -> (Vec<RainbowSeen>, Vec<u32>) {
    (vec![], vec![tid(a, name)])
}

const SILENT: (Vec<RainbowSeen>, Vec<u32>) = (vec![], vec![]);

fn applicants(a: &mut Actor<'_>) -> i32 {
    match ask(a, RainbowReq::ApplicationWindow) {
        (s, t) if t.is_empty() && s.len() == 1 => match s[0] {
            RainbowSeen::Applicants(n) => n,
            ref other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn state(a: &mut Actor<'_>) -> String {
    must(rainbow_panel(a)).state
}

/// A player standing at the start NPC with `penya`.
fn at_start<'s>(server: &'s TestServer, name: &str, penya: u64) -> Actor<'s> {
    let mut a = must(Actor::spawn(server, name));
    must(travel::to_npc(&mut a, START));
    set_gold(&mut a, penya);
    a
}

/// The NPCs of `character.inc` key `key` in the world.
fn npcs(a: &mut Actor<'_>, key: &str) -> Vec<u32> {
    must(a.find(key))
        .into_iter()
        .filter(|h| h.kind == EntityKind::Npc)
        .map(|h| h.obj_id)
        .collect()
}

// ---- 1: the switch, the window, the fee --------------------------------------------------------------------------------

#[test]
fn switched_off_there_is_no_race() {
    let Some(server) = common::start_with(&[
        ("server.timezone", toml::Value::String("UTC".to_owned())),
        ("events.rainbow_race", toml::Value::Boolean(false)),
    ]) else {
        return;
    };
    let s = script();
    let mut a = must(Actor::spawn(&server, "RrOff"));
    assert_eq!(npcs(&mut a, START), Vec::<u32>::new(), "no start NPC");
    let m = a.log.len();
    at(&server, &mut a, saturday() + s.start);
    assert_eq!(captions(&a, m), Vec::<String>::new(), "no Process()");
    assert_eq!(state(&mut a), "Closed");
}

#[test]
fn applications_in_the_weekly_window() {
    let Some(server) = race_server() else {
        return;
    };
    let s = script();
    let mut a = at_start(&server, "RrApplyA", s.fee);
    let mut b = at_start(&server, "RrApplyB", s.fee + 5);
    let mut c = at_start(&server, "RrApplyC", s.fee);
    let closed = refused(&a, "TID_GAME_RAINBOWRACE_ISNOTAPPLICATIONTIME");
    let mut worlds: Vec<u32> = must(a.find(START)).iter().map(|h| h.world).collect();
    worlds.sort_unstable();
    // `MaFl_RainbowStart` in `WdMadrigal.dyo` and `WdVolcaneYellow.dyo`
    assert_eq!(worlds, [1, 207], "the start NPC stands");

    // a first Saturday without applicants: the opening leads nowhere, nobody is told
    let sat = saturday();
    let m = a.log.len();
    at(&server, &mut a, sat + s.open - 1_000);
    at(&server, &mut a, sat + s.open);
    assert_eq!(state(&mut a), "Closed", "nobody applied");
    assert_eq!(captions(&a, m), Vec::<String>::new());

    // the Friday after, in the hours of the window: the weekday counts
    let sat = sat + 7 * DAY_MS;
    at(&server, &mut a, sat - DAY_MS + s.start + 30 * MIN_MS);
    assert_eq!(ask(&mut a, RainbowReq::Apply), closed, "Friday");
    assert_eq!(gold(&mut a), s.fee, "no fee taken");

    // Saturday, the second before and the second of nStartTime
    at(&server, &mut a, sat + s.start - 1_000);
    assert_eq!(ask(&mut a, RainbowReq::Apply), closed, "a second early");
    assert_eq!(captions(&a, m), Vec::<String>::new());
    at(&server, &mut a, sat + s.start);
    secs(&mut a, 3);
    let opened = text(&a, "TID_GAME_RAINBOWRACE_CAPTION_APPLICATION");
    assert_eq!(captions(&a, m), vec![opened], "announced once");
    assert_eq!(applicants(&mut a), 0);
    assert_eq!(
        ask(&mut a, RainbowReq::PrevRanking),
        (vec![RainbowSeen::PrevRanking(vec![])], vec![]),
        "no race yet"
    );

    // a penya short, then the fee exactly
    let short = refused(&a, "TID_GAME_LACKMONEY");
    set_gold(&mut a, s.fee - 1);
    assert_eq!(ask(&mut a, RainbowReq::Apply), short, "a penya short");
    assert_eq!((gold(&mut a), applicants(&mut a)), (s.fee - 1, 0));
    set_gold(&mut a, s.fee);
    let complete = refused(&a, "TID_GAME_RAINBOWRACE_APPLICATION_COMPLETE");
    assert_eq!(ask(&mut a, RainbowReq::Apply), complete);
    assert_eq!((gold(&mut a), applicants(&mut a)), (0, 1), "the fee paid");

    // again: the purse is looked at before the list
    assert_eq!(ask(&mut a, RainbowReq::Apply), short, "again, broke");
    set_gold(&mut a, s.fee);
    let twice = refused(&a, "TID_GAME_RAINBOWRACE_ISAPPLICATIONED");
    assert_eq!(ask(&mut a, RainbowReq::Apply), twice, "again, with the fee");
    assert_eq!((gold(&mut a), applicants(&mut a)), (s.fee, 1));

    // an applicant before the race: no finish, and (FIX) no play; a stranger to the race is ignored
    let unfinished = refused(&a, "TID_GAME_RAINBOWRACE_ISNOTALLCOMPLETED");
    assert_eq!(ask(&mut a, RainbowReq::Finish), unfinished);
    for game in (0..7).map(|g| 1 << g) {
        assert_eq!(ask(&mut a, play(game, MP_OPENWND, 0, 0)), SILENT);
    }
    must(b.drain());
    assert_eq!(ask(&mut b, RainbowReq::Finish), SILENT, "not an applicant");

    // FIX: away from the NPC nothing is answered
    let mut far = must(Actor::spawn(&server, "RrFar"));
    must(travel::to_npc(&mut far, "MaFl_Martinyc"));
    set_gold(&mut far, s.fee);
    for r in [
        RainbowReq::ApplicationWindow,
        RainbowReq::PrevRanking,
        RainbowReq::Apply,
        RainbowReq::Finish,
    ] {
        assert_eq!(ask(&mut far, r.clone()), SILENT, "{r:?} from afar");
    }
    assert_eq!(gold(&mut far), s.fee);

    // the last minute of the window, then nEndTime: closed, told to nobody; the applications stay
    let m = a.log.len();
    at(&server, &mut a, sat + s.end - 1_000);
    must(b.drain());
    assert_eq!(ask(&mut b, RainbowReq::Apply), complete, "the last second");
    assert_eq!((gold(&mut b), applicants(&mut b)), (5, 2));
    at(&server, &mut a, sat + s.end);
    must(c.drain());
    assert_eq!(ask(&mut c, RainbowReq::Apply), closed, "nEndTime is out");
    assert_eq!((gold(&mut c), applicants(&mut c)), (s.fee, 2));

    // nOpenTime: the wait is announced
    at(&server, &mut a, sat + s.open - 1_000);
    assert_eq!(state(&mut a), "Closed");
    must(a.drain());
    assert_eq!(captions(&a, m), Vec::<String>::new());
    at(&server, &mut a, sat + s.open);
    let wait = text(&a, "TID_GAME_RAINBOWRACE_CAPTION_WAIT");
    assert_eq!(captions(&a, m), vec![wait]);
    let p = must(rainbow_panel(&mut a));
    assert_eq!(p.state, "Wait");
    let left = i64::from(p.remain_ms) - s.wait as i64;
    assert!((-3_000..=0).contains(&left), "Wait_Time: {p:?}");
    must(c.drain());
    assert_eq!(ask(&mut c, RainbowReq::Apply), closed, "during the wait");
}

// ---- 2: the race ------------------------------------------------------------------------------------------------------

/// A plain game packet.
fn play(game: u32, state: i32, p1: i32, p2: i32) -> RainbowReq {
    RainbowReq::Game {
        game,
        state,
        p1,
        p2,
        data: None,
    }
}

/// An ext game packet (the typing game).
fn typed(game: u32, texts: Vec<String>) -> RainbowReq {
    RainbowReq::Game {
        game,
        state: MP_TRUE,
        p1: 0,
        p2: 0,
        data: Some(texts),
    }
}

/// A game's answer: the state, the two numbers, the texts.
type Answer = (i32, i32, i32, Option<Vec<String>>);

/// Sends a packet of `game`; its answers (all of that game, no texts) and, once it finished, the racer's new state.
fn turn(a: &mut Actor<'_>, g: u32, req: RainbowReq) -> (Vec<Answer>, Option<(u32, u32, u32)>) {
    let (seen, texts) = ask(a, req);
    assert_eq!(texts, Vec::<u32>::new(), "game {g}");
    let mut answers = Vec::new();
    let mut next = None;
    for s in seen {
        match s {
            RainbowSeen::Game {
                game,
                state,
                p1,
                p2,
                data,
            } => {
                assert!(game == g && next.is_none(), "game {g}: the answer first");
                answers.push((state, p1, p2, data));
            }
            RainbowSeen::State {
                now,
                done,
                remain_ms,
            } => next = Some((now, done, remain_ms)),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        next.is_some(),
        answers.iter().any(|x| x.0 == MP_FINISH),
        "a new state exactly with MP_FINISH: {answers:?}"
    );
    (answers, next)
}

/// [`turn`] with exactly one answer.
fn one(a: &mut Actor<'_>, g: u32, req: RainbowReq) -> (Answer, Option<(u32, u32, u32)>) {
    let (mut x, next) = turn(a, g, req);
    assert_eq!(x.len(), 1, "game {g}: one answer: {x:?}");
    (x.remove(0), next)
}

/// The answer of a question `a op b [op c]` (`GetOperatorCh`: + - * /; `*` and `/` bind first, a division is exact).
fn solve(q: &str) -> i64 {
    let t: Vec<&str> = q.split(' ').collect();
    let n = |i: usize| t[i].parse::<i64>().unwrap();
    let calc = |x: i64, op: &str, y: i64| match op {
        "+" => x + y,
        "-" => x - y,
        "*" => x * y,
        "/" => {
            assert_eq!(x % y, 0, "an exact division: {q}");
            x / y
        }
        other => panic!("operator {other}"),
    };
    match t.len() {
        3 => calc(n(0), t[1], n(2)),
        5 if "+-".contains(t[1]) && "*/".contains(t[3]) => calc(n(0), t[1], calc(n(2), t[3], n(4))),
        5 => calc(calc(n(0), t[1], n(2)), t[3], n(4)),
        _ => panic!("a question of two or three numbers: {q}"),
    }
}

fn text_of(x: &Answer) -> String {
    let d = x.3.as_ref().unwrap();
    assert_eq!(d.len(), 1, "{x:?}");
    d[0].clone()
}

/// Plays game `g` at its NPC to the end, the wrong answers included; the state after it.
fn play_through(a: &mut Actor<'_>, g: u32) -> (u32, u32, u32) {
    let open = play(g, MP_OPENWND, 0, 0);
    let go = |p1: i32, p2: i32| play(g, MP_TRUE, p1, p2);
    match g {
        KAWI => {
            assert_eq!(one(a, g, open.clone()).0, (MP_OPENWND, 0, 0, None));
            // a reopened window starts the streak again: reopened at one win until a win right after it is seen
            // (a loss after the reopen would hide a kept streak)
            let (mut wins, mut reopened, mut proved) = (0, false, false);
            // three wins in a row at 33 %: under one in a million takes 400 rounds
            for _ in 0..600 {
                if wins == 1 && !proved && !reopened {
                    reopened = true;
                    wins = 0;
                    assert_eq!(one(a, g, open.clone()).0, (MP_OPENWND, 0, 0, None));
                }
                let (x, next) = one(a, g, go(0, 0));
                wins = match x.0 {
                    MP_TRUE | MP_FINISH => wins + 1,
                    MP_FALSE => wins,
                    MP_FAIL => 0,
                    _ => panic!("{x:?}"),
                };
                assert_eq!((x.1, x.2), (wins, 0), "the winning streak: {x:?}");
                assert_eq!(x.0 == MP_FINISH, wins == 3, "the third win: {x:?}");
                if reopened && x.0 != MP_FALSE {
                    // the first decision after the reopen: a win proves the reset (checked as 1 above)
                    proved |= x.0 == MP_TRUE;
                    reopened = false;
                }
                if let Some(n) = next {
                    assert!(proved, "a win right after a reopen");
                    return n;
                }
            }
        }
        DICE => {
            let x = one(a, g, open).0;
            assert_eq!((x.0, x.2), (MP_OPENWND, 0));
            let mut target = x.1;
            // a new target each miss: 1 in 11 on average
            for _ in 0..300 {
                assert!((2..=12).contains(&target), "{target}");
                let (x, next) = turn(a, g, go(0, 0));
                let (d1, d2) = (x[0].1, x[0].2);
                assert!((1..=6).contains(&d1) && (1..=6).contains(&d2), "{x:?}");
                if d1 + d2 == target {
                    assert_eq!((x[0].0, x.len()), (MP_FINISH, 1));
                    return next.unwrap();
                }
                assert_eq!(x.len(), 2, "the miss, then the new target");
                assert_eq!((x[0].0, x[1].0, x[1].2), (MP_FAIL, MP_FAIL, -1));
                target = x[1].1;
            }
        }
        MATH => {
            // FIX: no question yet (retail: 0 was right)
            assert_eq!(ask(a, go(0, 0)), SILENT, "no question yet");
            let answer = |x: &Answer| i32::try_from(solve(&text_of(x))).unwrap();
            let mut x = one(a, g, open).0;
            assert_eq!((x.0, x.1), (MP_OPENWND, 0));
            let mut want = 0;
            // two right ones, the time runs out (the count stays), a wrong one (it does not), five right ones
            for step in ["ok", "ok", "time", "ok", "wrong", "ok", "ok", "ok", "ok"] {
                let right = answer(&x);
                let (req, state) = match step {
                    "ok" => {
                        want += 1;
                        (go(right, 0), MP_TRUE)
                    }
                    "time" => (play(g, MP_FAIL, 0, 0), MP_FAIL),
                    _ => {
                        want = 0;
                        (go(right + 1, 0), MP_FALSE)
                    }
                };
                x = one(a, g, req).0;
                assert_eq!((x.0, x.1, x.2), (state, want, 0), "{step}");
            }
            let right = answer(&x);
            let (x, next) = one(a, g, go(right, 0));
            assert_eq!(x, (MP_FINISH, 5, 0, Some(vec![])));
            return next.unwrap();
        }
        WATCH => {
            assert_eq!(ask(a, go(0, 0)), SILENT, "no target yet");
            let x = one(a, g, open).0;
            assert_eq!((x.0, x.2), (MP_OPENWND, 0));
            let (early, _) = one(a, g, go(x.1 - 31, 0));
            assert_eq!(early.0, MP_FAIL, "31 ms early");
            let (late, _) = one(a, g, go(early.1 + 31, 0));
            assert_eq!(late.0, MP_FAIL, "31 ms late");
            let (x, next) = one(a, g, go(late.1 + 30, 0));
            assert_eq!(x, (MP_FINISH, 0, 0, None), "30 ms late");
            return next.unwrap();
        }
        TYPING => {
            let x = one(a, g, open).0;
            let words = x.3.unwrap();
            assert_eq!((x.0, words.len()), (MP_OPENWND, 3));
            let mut wrong = words.clone();
            wrong[2].pop();
            assert_eq!(one(a, g, typed(g, wrong)).0, (MP_FAIL, 0, 0, Some(vec![])));
            let two = words[..2].to_vec();
            assert_eq!(ask(a, typed(g, two)), SILENT, "FIX: two of three texts");
            let (x, next) = one(a, g, typed(g, words));
            assert_eq!(x, (MP_FINISH, 0, 0, Some(vec![])), "the same three");
            return next.unwrap();
        }
        PAIRS => {
            let x = one(a, g, open).0;
            assert_eq!((x.0, x.1, x.2), (MP_OPENWND, 0, 0));
            let cards = text_of(&x).into_bytes();
            let mut at: BTreeMap<u8, Vec<i32>> = BTreeMap::new();
            for (i, c) in cards.iter().enumerate() {
                at.entry(*c).or_default().push(i as i32);
            }
            assert_eq!(
                at.keys().copied().collect::<Vec<u8>>(),
                Vec::from_iter(1..=9)
            );
            let (p1, p2) = (&at[&1], &at[&2]);
            let no = (MP_FALSE, 0, 0, None);
            assert_eq!(one(a, g, go(p1[0], p2[0])).0, no, "two kinds");
            assert_eq!(one(a, g, go(p1[0], p1[0])).0, no, "one card twice");
            assert_eq!(ask(a, go(p1[0], 18)), SILENT, "FIX: a nineteenth card");
            for (c, p) in &at {
                let (x, next) = one(a, g, go(p[0], p[1]));
                if *c == 9 {
                    assert_eq!(x, (MP_FINISH, 0, 0, None), "the ninth pair");
                    return next.unwrap();
                }
                assert_eq!(x, (MP_TRUE, 0, 0, None));
                assert_eq!(one(a, g, go(p[0], p[1])).0, no, "taken already");
            }
        }
        LADDER => {
            assert_eq!(one(a, g, open).0, (MP_OPENWND, 0, 0, None));
            // 1 in 10
            for _ in 0..200 {
                let (x, next) = one(a, g, go(0, 0));
                if let Some(n) = next {
                    assert_eq!(x, (MP_FINISH, 0, 0, None));
                    return n;
                }
                assert_eq!(x, (MP_FAIL, 0, 0, None));
            }
        }
        _ => panic!("game {g}"),
    }
    panic!("game {g} never ended");
}

/// Runs single ticks until tick `until`.
fn tick_to(a: &mut Actor<'_>, until: u64) {
    while a.now() < until {
        must(a.tick());
    }
}

/// Waits until everything the game sent to the database is written (a mail is, before its receiver sees it).
fn flush(a: &mut Actor<'_>) {
    let flushed = a
        .host()
        .persist()
        .flush_blocking(std::time::Duration::from_secs(10));
    assert!(flushed.is_ok(), "{flushed:?}");
}

/// The tick of the racer's newest state: the one in which the last game ended.
fn state_tick(a: &Actor<'_>) -> u64 {
    a.log
        .iter()
        .rev()
        .find(|e| matches!(e.msg, Msg::RainbowRaceNowState(_)))
        .unwrap()
        .tick
}

/// A mail as the test compares it: title, text, penya, `(item, number, flag)`.
type Letter = (String, String, u32, Option<(u32, i32, u32)>);

fn letters(a: &mut Actor<'_>) -> Vec<Letter> {
    must(mail::mailbox(a));
    let mut v: Vec<Letter> = mail::last_box(a)
        .unwrap()
        .into_iter()
        .map(|m| {
            assert_eq!(m.id_sender, 0, "from the system");
            let item = m.item.map(|i| (i.item_id, i.num, i.flag));
            (m.title, m.text, m.gold, item)
        })
        .collect();
    v.sort();
    v
}

/// The prize mails of the `counts`-th finished games (`SetMiniGamePrize`).
fn game_prizes(a: &Actor<'_>, s: &Script, counts: std::ops::RangeInclusive<u32>) -> Vec<Letter> {
    let t = text(a, "TID_GAME_RAINBOWRACE_MINIGAMEPRIZE");
    counts
        .filter_map(|n| s.games.get(&n))
        .map(|(item, n, flag)| (t.clone(), t.clone(), 0, Some((tid(a, item), *n, *flag))))
        .collect()
}

/// The mail of rank `rank` with `left` racers in the race at its end (`SetPrize`).
fn rank_prize(a: &Actor<'_>, s: &Script, rank: usize, left: usize) -> Option<Letter> {
    let rate = s.rates.get(rank - 1)?;
    let penya = (s.fee as f64 * (rate / 100.0) * left as f64) as u32;
    let body = fill(
        &text(a, "TID_GAME_RAINBOWRACE_POSTPRIZE_TEXT_RANKING"),
        &rank.to_string(),
    ) + &fill(
        &text(a, "TID_GAME_RAINBOWRACE_POSTPRIZE_TEXT_PENYA"),
        &penya.to_string(),
    );
    Some((
        text(a, "TID_GAME_RAINBOWRACE_POSTPRIZE_TITLE"),
        body,
        penya,
        None,
    ))
}

/// The racer's states since `mark`.
fn states(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, u32, u32)> {
    must(a.drain());
    rainbow_since(a, mark)
        .into_iter()
        .filter_map(|s| match s {
            RainbowSeen::State {
                now,
                done,
                remain_ms,
            } => Some((now, done, remain_ms)),
            _ => None,
        })
        .collect()
}

/// `/rrpass` (`SetNowGameComplete`) `n` times; each state follows from the one before. Returns the last.
fn pass(a: &mut Actor<'_>, n: u32, mut now: (u32, u32)) -> (u32, u32) {
    for _ in 0..n {
        let m = a.log.len();
        gm(a, "/rrpass");
        let st = states(a, m);
        assert_eq!(st.len(), 1, "{}: {st:?}", a.name);
        assert_eq!(st[0].1, now.0 | now.1, "the game's bit is set");
        check_next(st[0]);
        now = (st[0].0, st[0].1);
    }
    now
}

/// The next game is one that is not done; none after the seventh.
fn check_next(st: (u32, u32, u32)) {
    if st.1 == ALL {
        assert_eq!(st.0, 0, "no eighth game");
    } else {
        assert!(st.0.count_ones() == 1 && st.0 < ALL, "{st:?}");
        assert_eq!(st.0 & st.1, 0, "a game not played yet: {st:?}");
    }
    assert!(st.2 > 0, "the race still runs: {st:?}");
}

/// Reports at the start NPC as rank `rank`.
fn finish(a: &mut Actor<'_>, rank: usize) {
    let m = a.log.len();
    let (seen, texts) = ask(a, RainbowReq::Finish);
    assert_eq!(texts, Vec::<u32>::new(), "{}", a.name);
    assert_eq!(
        seen,
        vec![RainbowSeen::State {
            now: 0,
            done: 0,
            remain_ms: 0
        }],
        "SetFinish"
    );
    let line = fill(&text(a, "TID_GAME_RAINBOWRACE_FINISH"), &rank.to_string());
    assert!(diags(a, m).contains(&line), "{line}: {:?}", diags(a, m));
}

/// Finishers: one more than the script has rank prizes.
const FINISHERS: usize = 11;

#[test]
#[allow(clippy::too_many_lines)]
fn a_race_from_the_application_to_the_prizes() {
    let Some(server) = race_server() else {
        return;
    };
    let s = script();
    let sat = saturday();
    // `w[0]` plays every game, the rest pass them; `slow` has four games at the end, `idle` none; `quitter` leaves during
    // the race, `absent` before it
    let mut w: Vec<Actor<'_>> = (0..FINISHERS)
        .map(|i| at_start(&server, &format!("RrRun{i}"), s.fee))
        .collect();
    let mut slow = at_start(&server, "RrSlow", s.fee);
    let mut idle = at_start(&server, "RrIdle", s.fee);
    let mut quitter = at_start(&server, "RrQuit", s.fee);
    let mut absent = at_start(&server, "RrGone", s.fee);
    let mut look = at_start(&server, "RrLook", s.fee);
    at(&server, &mut look, sat + s.start);
    let complete = refused(&look, "TID_GAME_RAINBOWRACE_APPLICATION_COMPLETE");
    for a in w
        .iter_mut()
        .chain([&mut slow, &mut idle, &mut quitter, &mut absent])
    {
        must(a.drain());
        assert_eq!(ask(a, RainbowReq::Apply), complete, "{}", a.name);
    }
    let all = FINISHERS + 4;
    assert_eq!(applicants(&mut look), all as i32);
    at(&server, &mut look, sat + s.end);
    at(&server, &mut look, sat + s.open - 1_000);
    let m = look.log.len();
    at(&server, &mut look, sat + s.open);
    let wait = text(&look, "TID_GAME_RAINBOWRACE_CAPTION_WAIT");
    assert_eq!(captions(&look, m), vec![wait]);

    // during the wait: one leaves and comes back (still in), one leaves for good
    must(idle.leave());
    drop(idle);
    let mut idle = must(Actor::spawn(&server, "RrIdle"));
    assert!(idle.rejoined && states(&mut idle, 0).is_empty());
    must(absent.leave());
    assert_eq!(applicants(&mut look), all as i32, "nobody is out yet");

    // ---- wait -> ready -> the race ----
    let ready = [
        text(&look, "TID_GAME_RAINBOWRACE_CAPTION_READY01"),
        text(&look, "TID_GAME_RAINBOWRACE_CAPTION_READY02"),
    ];
    assert_eq!(phase(&server, &mut look, s.wait, "Wait_Time"), ready);
    for (_, key, _) in &s.npcs {
        assert_eq!(
            npcs(&mut look, key),
            Vec::<u32>::new(),
            "{key} before the race"
        );
    }
    let marks: Vec<usize> = w
        .iter_mut()
        .chain([&mut slow, &mut idle, &mut quitter])
        .map(|a| {
            must(a.drain());
            a.log.len()
        })
        .collect();
    let go = text(&look, "TID_GAME_RAINBOWRACE_CAPTION_START");
    assert_eq!(phase(&server, &mut look, s.ready, "Ready_Time"), vec![go]);
    let mut placed = Vec::new();
    for (mover, key, pos) in &s.npcs {
        let found = npcs(&mut look, key);
        assert_eq!(found.len(), 1, "{key}");
        let d = must(look.inspect_object(found[0]));
        assert_eq!((d.world, d.layer), (1, 0), "{key} in Madrigal");
        assert!(
            (d.x - pos[0]).abs() < 0.01 && (d.z - pos[2]).abs() < 0.01,
            "{key}: {d:?}"
        );
        let hit = must(look.find(key)).remove(0);
        assert_eq!(hit.prop, tid(&look, mover), "{key} is {mover}");
        placed.push(found[0]);
    }

    // every racer present has a first game and the whole Progress_Time; the absent one is out
    let mut first = Vec::new();
    for (a, m) in w
        .iter_mut()
        .chain([&mut slow, &mut idle, &mut quitter])
        .zip(marks)
    {
        let st = states(a, m);
        assert_eq!(st.len(), 1, "{}: {st:?}", a.name);
        assert_eq!((st[0].1, u64::from(st[0].2)), (0, s.progress));
        check_next(st[0]);
        first.push(st[0].0);
    }
    assert!(
        first.iter().collect::<BTreeSet<_>>().len() > 1,
        "not one game for all: {first:?}"
    );
    assert_eq!(applicants(&mut look), all as i32 - 1, "the absent is out");
    let late = refused(&look, "TID_GAME_RAINBOWRACE_ISNOTAPPLICATIONTIME");
    assert_eq!(ask(&mut look, RainbowReq::Apply), late, "during the race");

    // ---- the seven games, played ----
    let wrong = refused(&look, "TID_GAME_RAINBOWRACE_ISNOTNOWMINIGAME");
    let unfinished = refused(&look, "TID_GAME_RAINBOWRACE_ISNOTALLCOMPLETED");
    let a = &mut w[0];
    let (mut now, mut done) = (first[0], 0);
    let mut order = Vec::new();
    while done != ALL {
        let g = now.trailing_zeros();
        order.push(g);
        // FIX: its window opens at its own spirit only
        let other = &s.npcs[(g as usize + 1) % 7].1;
        must(travel::to_npc(a, other));
        assert_eq!(ask(a, play(now, MP_OPENWND, 0, 0)), SILENT, "at {other}");
        must(travel::to_npc(a, &s.npcs[g as usize].1));
        for b in (0..7).map(|b| 1 << b).filter(|b| *b != now) {
            assert_eq!(ask(a, play(b, MP_OPENWND, 0, 0)), wrong, "{b} for {now}");
        }
        let st = play_through(a, now);
        assert_eq!(st.1, done | now, "the game's bit is set");
        check_next(st);
        (now, done) = (st.0, st.1);
        let n = done.count_ones();
        if n == 3 {
            must(travel::to_npc(a, START));
            assert_eq!(ask(a, RainbowReq::Finish), unfinished, "after three");
        }
        if n == 4 {
            // SEC( 15 ) after the fourth game its prize is mailed, not before. The prizes are worked once a second, so
            // real ticks follow the jump: any 15 in a row hold one race slot, wherever it falls.
            let done_at = state_tick(a);
            jump(&server, a, 12_000);
            let early = done_at + 14 * u64::from(SEC);
            assert!(a.now() + u64::from(SEC) <= early, "setup: a slot to come");
            tick_to(a, early);
            flush(a);
            assert_eq!(letters(a), vec![], "too early");
            assert!(
                a.now() < done_at + 15 * u64::from(SEC),
                "setup: still early"
            );
            let want = game_prizes(a, &s, 1..=4);
            assert_eq!(want.len(), 1);
            tick_to(a, done_at + 17 * u64::from(SEC));
            flush(a);
            assert_eq!(letters(a), want, "the fourth game's prize");
            assert!(a.now() < done_at + 18 * u64::from(SEC), "looked at in time");
        }
    }
    eprintln!("played in the order {order:?}");
    must(travel::to_npc(a, START));
    assert_eq!(ask(a, play(KAWI, MP_OPENWND, 0, 0)), wrong, "no game left");
    finish(a, 1);
    let again = refused(a, "TID_GAME_RAINBOWRACE_ISFINISHED");
    assert_eq!(ask(a, RainbowReq::Finish), again);
    assert_eq!(ask(a, play(KAWI, MP_OPENWND, 0, 0)), SILENT, "FIX: done");

    // the winner logs out: no drop-out; a login tells the zero state; out again until the end
    must(w[0].leave());
    w[0] = must(Actor::spawn(&server, "RrRun0"));
    assert!(w[0].rejoined);
    assert_eq!(states(&mut w[0], 0), vec![(0, 0, 0)], "at the login");
    must(w[0].leave());
    assert_eq!(applicants(&mut look), all as i32 - 1, "still a racer");

    // ---- the others: ranks 2 to 10 in another order than they applied ----
    let ranks: Vec<usize> = [0].into_iter().chain((1..FINISHERS).rev()).collect();
    for (i, &r) in ranks.iter().enumerate().take(FINISHERS - 1).skip(1) {
        let last = pass(&mut w[r], 7, (first[r], 0));
        assert_eq!(last, (0, ALL));
        finish(&mut w[r], i + 1);
    }
    let four = pass(&mut slow, 4, (first[FINISHERS], 0));
    assert_eq!(four.1.count_ones(), 4);
    must(travel::to_npc(&mut slow, "MaFl_RainbowRed"));

    // four games, then a logout in the race: out, the games' prizes stay
    pass(&mut quitter, 4, (first[FINISHERS + 2], 0));
    must(quitter.leave());
    let left = all - 2;
    assert_eq!(applicants(&mut look), left as i32, "SetDropOut");
    drop(quitter);
    let mut quitter = must(Actor::spawn(&server, "RrQuit"));
    assert!(quitter.rejoined && states(&mut quitter, 0).is_empty());
    must(travel::to_npc(&mut quitter, START));
    assert_eq!(ask(&mut quitter, RainbowReq::Finish), SILENT, "no racer");
    assert_eq!(ask(&mut quitter, play(KAWI, MP_OPENWND, 0, 0)), SILENT);

    // ---- the end: the eleventh finishes seconds before it, the queued game prizes are still paid ----
    let remain = u64::from(must(rainbow_panel(&mut look)).remain_ms);
    let m = look.log.len();
    jump(&server, &mut look, remain - 9_000);
    let r = ranks[FINISHERS - 1];
    must(w[r].drain());
    pass(&mut w[r], 7, (first[r], 0));
    finish(&mut w[r], FINISHERS);
    let remain = must(rainbow_panel(&mut look)).remain_ms;
    assert!(remain > 1_000, "setup: the race still runs ({remain} ms)");
    assert_eq!(captions(&look, m), Vec::<String>::new(), "not over yet");
    let (m_slow, m_idle, m_rank2) = {
        for a in [&mut slow, &mut idle, &mut w[ranks[1]]] {
            must(a.drain());
        }
        (slow.log.len(), idle.log.len(), w[ranks[1]].log.len())
    };
    secs(&mut look, remain / 1000 + 2);
    let over = [
        text(&look, "TID_GAME_RAINBOWRACE_CAPTION_FINISH01"),
        fill(
            &text(&look, "TID_GAME_RAINBOWRACE_CAPTION_FINISH02"),
            "RrRun0",
        ),
    ];
    assert_eq!(captions(&look, m), over, "over, and the (offline) winner");
    for (_, key, _) in &s.npcs {
        assert_eq!(
            npcs(&mut look, key),
            Vec::<u32>::new(),
            "{key} after the race"
        );
    }
    assert_eq!(states(&mut slow, m_slow), vec![(0, 0, 0)], "Clear");
    assert_eq!(states(&mut idle, m_idle), vec![(0, 0, 0)], "Clear");
    assert_eq!(states(&mut w[ranks[1]], m_rank2), vec![], "a finisher");
    let red = placed[0];
    let sfx = tid(&look, "XI_SKILL_MER_ONE_SPECIALHIT02");
    assert!(
        slow.log[m_slow..]
            .iter()
            .any(|e| e.obj_id == red && matches!(&e.msg, Msg::CreateSfxObj(x) if x.sfx_id == sfx)),
        "the red spirit's effect"
    );
    assert!(
        slow.log[m_slow..]
            .iter()
            .any(|e| e.obj_id == red && matches!(e.msg, Msg::DelObj(_))),
        "the red spirit vanishes"
    );
    assert_eq!(state(&mut look), "Closed");

    // ---- the mails: everything in each box ----
    w[0] = must(Actor::spawn(&server, "RrRun0"));
    let mut pot = Vec::new();
    for (i, &r) in ranks.iter().enumerate() {
        let a = &mut w[r];
        let mut want = game_prizes(a, &s, 1..=7);
        assert_eq!(want.len(), 4);
        let prize = rank_prize(a, &s, i + 1, left);
        assert_eq!(prize.is_some(), i < 10, "ten rank prizes");
        pot.extend(prize.as_ref().map(|p| p.2));
        want.extend(prize);
        want.sort();
        box_is(a, &want);
    }
    eprintln!("{left} racers at the end: {pot:?}");
    // 1,000,000 x 13 x 50 % .. and the last one cut to whole penya (12,187.5)
    assert_eq!((pot[0], pot[9]), (6_500_000, 12_187));
    for (a, n) in [(&mut slow, 4), (&mut quitter, 4), (&mut idle, 0)] {
        let want = game_prizes(a, &s, 1..=n);
        box_is(a, &want);
    }

    // the previous ranking: the first five
    let five: Vec<u32> = ranks[..5].iter().map(|&r| w[r].character.0).collect();
    assert_eq!(
        ask(&mut look, RainbowReq::PrevRanking),
        (vec![RainbowSeen::PrevRanking(five)], vec![])
    );
    assert_eq!(applicants(&mut look), 0, "a new list");

    // the next Saturday: a finisher applies again
    at(&server, &mut look, sat + 7 * DAY_MS + s.start);
    let a = &mut w[ranks[1]];
    must(a.drain());
    set_gold(a, s.fee);
    assert_eq!(ask(a, RainbowReq::Apply), complete, "the next race");
    assert_eq!((gold(a), applicants(a)), (0, 1));
}

/// The box of `a` holds exactly `want` (sorted); every mail is written before it is looked at.
fn box_is(a: &mut Actor<'_>, want: &[Letter]) {
    let mut have = Vec::new();
    flush(a);
    must(a.drain());
    for _ in 0..3 {
        have = letters(a);
        if have == want {
            return;
        }
    }
    assert_eq!(have, want, "{}'s mails", a.name);
}

// ---- 3: the games by the thousand -------------------------------------------------------------------------------------

fn step(g: &mut Box<dyn RaceGame>, rng: &mut dyn GameRng, req: &GameRequest) -> Vec<Answer> {
    assert!(g.accepts(req), "{req:?}");
    g.play(rng, req)
        .replies
        .iter()
        .map(|r| match r {
            Reply::Plain(p) => (p.state, p.param1, p.param2, None),
            Reply::Ext(e) => {
                let p = e.packet.unwrap();
                (p.state, p.param1, p.param2, Some(e.data.clone()))
            }
        })
        .collect()
}

/// `hits` of `n` is `p` within 4 standard deviations, and the sample can tell `p` from `other`.
fn share(what: &str, hits: usize, n: usize, p: f64, other: f64) {
    let sd = (p * (1.0 - p) / n as f64).sqrt();
    assert!((p - other).abs() > 8.0 * sd, "{what}: too few samples");
    let got = hits as f64 / n as f64;
    assert!((got - p).abs() < 4.0 * sd, "{what}: {got:.4}, not {p:.4}");
}

/// The chances and the questions of the seven games, on upstream's game objects with a seeded generator (the race test
/// plays them through the server; a single game there is too few rounds to see a chance):
/// - **Rock-paper-scissors** (`MiniGameGawibawibo.cpp`): win 33, draw 34, loss 33 of 100; three wins in a row.
/// - **Dice** (`MiniGameDiceplay.cpp`): the target `xRandom( 2, 13 )`, so 2 to 12 alike, new after each miss; two dice.
/// - **Arithmetic** (`MiniGameArithmetic.cpp` `MakeQuestion`): numbers `xRandom( 1, 1000 )`, operators alike; three
///   numbers when the third operator is `*` or `/` (half the time); a divisor is replaced by a product of the
///   dividend's prime factors, so every division is exact.
/// - **Stopwatch** (`MiniGameStopwatch.cpp`): `xRandom( 300, 1000 ) * 10` ms, right within 30 ms.
/// - **Typing** (`MiniGameTyping.cpp`): three texts of 20 signs, a third digits, a third a..m, a third n..z.
/// - **Pairs** (`MiniGamePairgame.cpp` `MakeGame`): each card drawn among the KINDS left, so the first two are a pair
///   1 time in 9 (a plain shuffle: 1 in 17).
/// - **Ladder** (`MiniGameLadder.cpp`): `xRandom( 10 ) == 0`.
#[test]
#[allow(clippy::too_many_lines)]
fn the_games_by_the_thousand() {
    let mut rng = named_stream(87, "ours-rainbow");
    let rng: &mut dyn GameRng = &mut rng;
    let open = GameRequest::plain(0, MpState::OpenWnd, 0, 0);
    let go = GameRequest::plain(0, MpState::True, 0, 0);

    // rock-paper-scissors: the window reopened after two wins (a win always counts as one)
    let n = 60_000;
    let mut g = games::new_game(RaceGameId::Gawibawibo, rng);
    let mut hits = [0usize; 6];
    for _ in 0..n {
        let x = step(&mut g, rng, &go).remove(0);
        hits[x.0 as usize] += 1;
        if x.1 == 2 {
            step(&mut g, rng, &open);
        }
    }
    share("win", hits[MP_TRUE as usize], n, 0.33, 0.35);
    share("draw", hits[MP_FALSE as usize], n, 0.34, 0.36);
    share("loss", hits[MP_FAIL as usize], n, 0.33, 0.35);

    // dice: the first target (drawn when the game is made) and the later ones
    let n = 30_000;
    let mut first = BTreeMap::new();
    for _ in 0..n {
        let mut g = games::new_game(RaceGameId::Diceplay, rng);
        *first
            .entry(step(&mut g, rng, &open).remove(0).1)
            .or_insert(0) += 1;
    }
    assert_eq!(
        first.keys().copied().collect::<Vec<i32>>(),
        Vec::from_iter(2..=12)
    );
    for (t, c) in first {
        share(&format!("first target {t}"), c, n, 1.0 / 11.0, 1.0 / 9.0);
    }
    let n = 40_000;
    let mut g = games::new_game(RaceGameId::Diceplay, rng);
    let mut target = step(&mut g, rng, &open).remove(0).1;
    let (mut targets, mut dice, mut misses) = (BTreeMap::new(), BTreeMap::new(), 0);
    for _ in 0..n {
        let x = step(&mut g, rng, &go);
        *dice.entry(x[0].1).or_insert(0) += 1;
        *dice.entry(x[0].2).or_insert(0) += 1;
        if x[0].1 + x[0].2 == target {
            assert_eq!((x[0].0, x.len()), (MP_FINISH, 1));
            g = games::new_game(RaceGameId::Diceplay, rng);
            target = step(&mut g, rng, &open).remove(0).1;
        } else {
            target = x[1].1;
            misses += 1;
            *targets.entry(target).or_insert(0) += 1;
        }
    }
    assert_eq!(
        targets.keys().copied().collect::<Vec<i32>>(),
        Vec::from_iter(2..=12)
    );
    for (t, c) in targets {
        share(&format!("target {t}"), c, misses, 1.0 / 11.0, 1.0 / 9.0);
    }
    assert_eq!(
        dice.keys().copied().collect::<Vec<i32>>(),
        Vec::from_iter(1..=6)
    );
    for (d, c) in dice {
        share(&format!("a {d}"), c, 2 * n, 1.0 / 6.0, 1.0 / 5.0);
    }

    // arithmetic
    let n = 40_000;
    let mut g = games::new_game(RaceGameId::Arithmetic, rng);
    assert!(!g.accepts(&go), "no question yet");
    let mut q = text_of(&step(&mut g, rng, &open).remove(0));
    let (mut long, mut ops, mut numbers) = (0, BTreeMap::new(), BTreeSet::new());
    for i in 0..n {
        let t: Vec<String> = q.split(' ').map(str::to_owned).collect();
        assert!(q.len() < 20, "char szQuestion[20]: {q}");
        long += usize::from(t.len() == 5);
        *ops.entry(t[1].clone()).or_insert(0) += 1;
        numbers.insert(t[0].parse::<i32>().unwrap());
        let right = i32::try_from(solve(&q)).unwrap();
        // four right ones, then a wrong one: the game goes on forever
        let (p1, want) = match i % 5 {
            4 => (right.wrapping_sub(1), (MP_FALSE, 0)),
            k => (right, (MP_TRUE, k + 1)),
        };
        let x = step(&mut g, rng, &GameRequest::plain(0, MpState::True, p1, 0)).remove(0);
        assert_eq!((x.0, x.1 as usize), (want.0, want.1), "{q} = {p1}");
        q = text_of(&x);
    }
    share("three numbers", long, n, 0.5, 0.55);
    assert_eq!(ops.len(), 4);
    for (op, c) in ops {
        share(&format!("operator {op}"), c, n, 0.25, 0.27);
    }
    assert_eq!(
        (numbers.first(), numbers.last(), numbers.len()),
        (Some(&1), Some(&999), 999)
    );

    // the stopwatch
    let mut g = games::new_game(RaceGameId::Stopwatch, rng);
    let mut seen = BTreeSet::new();
    for _ in 0..20_000 {
        let t = step(&mut g, rng, &open).remove(0).1;
        seen.insert(t);
        for (p1, want) in [(t - 30, MP_FINISH), (t + 30, MP_FINISH), (t + 31, MP_FAIL)] {
            let x = step(&mut g, rng, &GameRequest::plain(0, MpState::True, p1, 0)).remove(0);
            assert_eq!(x.0, want, "{p1} for {t}");
        }
    }
    let grid: Vec<i32> = (300..1000).map(|x| x * 10).collect();
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), grid);

    // typing
    let mut g = games::new_game(RaceGameId::Typing, rng);
    let (mut signs, mut kinds) = (BTreeSet::new(), [0usize; 3]);
    let n = 1_000;
    for _ in 0..n {
        let words = step(&mut g, rng, &open).remove(0).3.unwrap();
        assert!(words.len() == 3 && words.iter().all(|t| t.len() == 20));
        for c in words.concat().chars() {
            signs.insert(c);
            kinds[usize::from(c > '9') + usize::from(c > 'm')] += 1;
        }
    }
    assert_eq!(signs, ('0'..='9').chain('a'..='z').collect());
    for (k, c) in kinds.into_iter().enumerate() {
        share(&format!("signs {k}"), c, n * 60, 1.0 / 3.0, 0.36);
    }

    // pairs
    let n = 10_000;
    let mut g = games::new_game(RaceGameId::Pairgame, rng);
    let mut twins = 0;
    for _ in 0..n {
        let mut cards = text_of(&step(&mut g, rng, &open).remove(0)).into_bytes();
        twins += usize::from(cards[0] == cards[1]);
        cards.sort_unstable();
        let deck: Vec<u8> = (1..=9).flat_map(|c| [c, c]).collect();
        assert_eq!(cards, deck, "nine kinds twice");
    }
    share("a pair on top", twins, n, 1.0 / 9.0, 1.0 / 17.0);

    // the ladder
    let n = 40_000;
    let mut g = games::new_game(RaceGameId::Ladder, rng);
    let hits = (0..n)
        .filter(|_| step(&mut g, rng, &go).remove(0).0 == MP_FINISH)
        .count();
    share("the ladder", hits, n, 0.1, 0.115);

    // `SetNextMiniGame`: a draw of seven, then down past the done ones (0 wraps to 6): a game's chance is 1 in 7 plus
    // 1 in 7 per done game directly above it
    let n = 2_000;
    for done in 0..ALL {
        let mut got = [0usize; 7];
        for _ in 0..n {
            let g = games::pick_next(done as u16, rng).unwrap();
            got[g.index() as usize] += 1;
        }
        for (g, hits) in got.into_iter().enumerate() {
            if done & (1 << g) != 0 {
                assert_eq!(hits, 0, "{done:#b}: game {g} is done");
                continue;
            }
            let above = (1..7)
                .take_while(|k| done & (1 << ((g + k) % 7)) != 0)
                .count();
            let p = (above + 1) as f64 / 7.0;
            if above == 6 {
                assert_eq!(hits, n, "{done:#b}: the last game");
            } else {
                // 448 shares: five standard deviations
                let sd = (p * (1.0 - p) / n as f64).sqrt();
                let x = hits as f64 / n as f64;
                assert!((x - p).abs() < 5.0 * sd, "{done:#b}: {g}: {x} not {p}");
            }
        }
    }
    assert_eq!(games::pick_next(ALL as u16, rng), None);
}

// ---- 4: no teleports for racers -----------------------------------------------------------------------------------------

fn place(a: &mut Actor<'_>) -> (u32, f32, f32) {
    let me = a.obj_id;
    let d = must(a.inspect_object(me));
    (d.world, d.x, d.z)
}

fn near(a: (u32, f32, f32), b: (u32, f32, f32)) -> bool {
    a.0 == b.0 && (a.1 - b.1).hypot(a.2 - b.2) < 5.0
}

fn held(a: &Actor<'_>, item: &str) -> u32 {
    let h = items::find(a, item, Some(false));
    must(h).obj_id
}

fn give(a: &mut Actor<'_>, item: &str) {
    gm(a, &format!("/ci {item} 1"));
    must(a.wait_ticks(2));
    assert_eq!(count_of(a, item), 1, "setup: {item}");
}

/// Sends `msg` and waits for its answer (a wing or a ring is cast first): up to 20 s for a text, then 1 s more; the
/// texts.
fn act(a: &mut Actor<'_>, msg: Out) -> Vec<u32> {
    let m = a.log.len();
    must(a.send(msg));
    for _ in 0..20 * SEC {
        must(a.tick());
        if !tids(a, m).is_empty() {
            break;
        }
    }
    must(a.wait_ticks(SEC));
    tids(a, m)
}

fn use_msg(obj: u32) -> Out {
    Out::DoUseItem(pb::DoUseItem {
        data: obj << 16,
        target: u32::MAX,
        part: -1,
    })
}

/// `a` gets a couple ring and carves it with its name; the ring.
fn carve(a: &mut Actor<'_>) -> u32 {
    give(a, RING);
    let r = held(a, RING);
    let carved = vec![tid(a, "TID_GAME_COUPLERING_CARVE")];
    assert_eq!(act(a, use_msg(r)), carved, "setup: carved");
    r
}

/// `from` trades its ring `r` to `to`.
fn hand_over(from: &mut Actor<'_>, to: &mut Actor<'_>, r: u32) {
    let had = (count_of(from, RING), count_of(to, RING));
    must(trade::request(from, to.obj_id));
    must(to.drain());
    must(trade::accept(to, from.obj_id));
    must(trade::put(from, 0, r, 1));
    must(trade::ok(from));
    must(trade::ok(to));
    must(trade::confirm(from));
    must(trade::confirm(to));
    must(from.drain());
    let have = (count_of(from, RING), count_of(to, RING));
    assert_eq!(have, (had.0 - 1, had.1 + 1), "setup: the ring moved");
}

const RING: &str = "II_GEN_WARP_COUPLERING";
const WING: &str = "II_SYS_BLI_BLI_FLARIS";
const FRIEND: &str = "II_SYS_SYS_SCR_FRIENDSUMMON_A";
const PARTY: &str = "II_SYS_SYS_SCR_PARTYSUMMON";
const TICKET: &str = "II_SYS_TICKET_KEBARAS001";

fn befriend(a: &mut Actor<'_>, b: &mut Actor<'_>) {
    must(friends::request(a, b.character.0));
    must(b.drain());
    must(friends::accept(b, a.character.0));
    must(a.drain());
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_racer_cannot_teleport() {
    let Some(server) = race_server() else {
        return;
    };
    // a Friday, the clock running (a frozen one stops the casts); no SetTime row: the fee is GetPayPenya's 1,000,000
    let friday = saturday() - DAY_MS + 12 * 60 * MIN_MS;
    server
        .handle()
        .wall_clock()
        .set_source(WallClockSource::Offset(friday - system_ms()));
    let fee = 1_000_000;
    // `r` races and leads a party with `g`; `m` races and is in the party of `n`
    let mut r = at_start(&server, "RrRacer", fee + 1);
    let mut m = at_start(&server, "RrMember", fee);
    let mut n = at_start(&server, "RrFriend", 0);
    let mut g = at_start(&server, "RrGuest", 0);
    gm(&mut r, "/lv ringmaster 121 2");
    gm(&mut r, "/skilllevelAll");
    for a in [&mut m, &mut n, &mut g] {
        gm(a, "/lv mercenary 60");
    }
    must(r.wait_ticks(5));
    let hero = tid(&r, "SI_RIG_HERO_RETURN");
    party_of(&mut r, &mut [&mut g]);
    party_of(&mut n, &mut [&mut m]);
    befriend(&mut r, &mut n);
    befriend(&mut r, &mut g);
    let (of_r, of_n) = (carve(&mut r), carve(&mut n));
    hand_over(&mut r, &mut n, of_r);
    hand_over(&mut n, &mut r, of_n);
    for i in [WING, TICKET, FRIEND, PARTY] {
        give(&mut r, i);
    }
    for i in [FRIEND, PARTY] {
        give(&mut n, i);
    }
    give(&mut g, FRIEND);

    // the others go elsewhere: a summon or a ring moves visibly
    for (a, key) in [(&mut n, "MaFl_Martinyc"), (&mut g, "MaFl_Boboku")] {
        must(a.drain());
        must(travel::to_npc(a, key));
    }
    // `IsEntry` is the race only: before it an applicant's ring and wing still work
    gm(&mut r, &format!("/ci {WING} 2"));
    must(r.wait_ticks(2));
    let applicant_moves = |r: &mut Actor<'_>, n: &mut Actor<'_>, when: &str| {
        must(travel::to_npc(r, START));
        let home = place(r);
        let ring = held(r, RING);
        let t = act(r, use_msg(ring));
        assert!(
            near(place(r), place(n)),
            "{when}: the ring of an applicant: {t:?}"
        );
        must(travel::to_npc(r, START));
        let wings = count_of(r, WING);
        let wing = held(r, WING);
        let t = act(r, use_msg(wing));
        assert!(
            !near(place(r), home),
            "{when}: the wing of an applicant: {t:?}"
        );
        assert_eq!(count_of(r, WING), wings - 1, "{when}: the wing used");
        must(travel::to_npc(r, START));
    };

    gm(&mut r, "/content rr application");
    let complete = refused(&r, "TID_GAME_RAINBOWRACE_APPLICATION_COMPLETE");
    for a in [&mut r, &mut m] {
        must(a.drain());
        assert_eq!(ask(a, RainbowReq::Apply), complete, "{}", a.name);
    }
    assert_eq!((gold(&mut r), gold(&mut m)), (1, 0), "the fee on a Friday");
    must(n.drain());
    applicant_moves(&mut r, &mut n, "Application");
    gm(&mut r, "/content rr open");
    secs(&mut r, 2);
    gm(&mut r, "/rrnext");
    secs(&mut r, 2);
    assert_eq!(state(&mut r), "Ready");
    must(n.drain());
    applicant_moves(&mut r, &mut n, "Ready");
    assert_eq!(state(&mut r), "Ready");

    // a summon asked before the race, answered in it
    let summon = |a: &Actor<'_>, to: &str| {
        Out::SummonFriend(pb::SummonFriend {
            data: held(a, FRIEND),
            name: to.to_owned(),
        })
    };
    let confirm = tid(&r, "TID_GAME_SUMMONFRIEND_CONFIRM");
    let msg = summon(&n, "RrRacer");
    let before_race = held(&n, FRIEND);
    assert_eq!(act(&mut n, msg), vec![confirm]);
    gm(&mut r, "/rrnext");
    secs(&mut r, 2);
    assert_eq!(state(&mut r), "Progress");

    let no = vec![tid(&r, "TID_GAME_RAINBOWRACE_NOTELEPORT")];
    let (wing, ticket) = (held(&r, WING), held(&r, TICKET));
    let ticket_msg = Out::DoUseItemInput(pb::DoUseItemInput {
        data: ticket << 16,
        input: "0".to_owned(),
    });
    let party_msg = |a: &Actor<'_>| {
        Out::SummonParty(pb::SummonParty {
            data: held(a, PARTY),
        })
    };
    let friend_yes = Out::SummonFriendConfirm(pb::SummonFriendConfirm {
        summoner_obj: n.obj_id,
        data: before_race,
    });
    let party_yes = |leader: &Actor<'_>| {
        Out::SummonPartyConfirm(pb::SummonPartyConfirm {
            leader_obj: leader.obj_id,
            data: held(leader, FRIEND),
        })
    };
    let (rr, rn) = (held(&r, RING), held(&n, RING));
    let start = place(&mut r);

    // ---- racing: each is refused with the race's text, nothing moves, nothing is used up ----
    assert_eq!(act(&mut r, use_msg(wing)), no, "a blink wing");
    assert_eq!(act(&mut r, ticket_msg.clone()), no, "a ticket");
    let me = r.obj_id;
    let x = must(combat::cast(&mut r, hero, me, 5 * SEC));
    assert_eq!(x.settled.data["cast_seen"], false, "Hero Return");
    let want = format!("tid {}", no[0]);
    assert!(
        x.settled.data["texts"].to_string().contains(&want),
        "Hero Return: {}",
        x.settled.data
    );
    let msg = summon(&r, "RrFriend");
    assert_eq!(act(&mut r, msg), no, "a racer summons");
    let msg = summon(&g, "RrRacer");
    must(g.drain());
    assert_eq!(act(&mut g, msg), no, "a racer is summoned");
    must(n.drain());
    let at_n = n.log.len();
    assert_eq!(act(&mut r, friend_yes.clone()), no, "FIX: a racer answers");
    must(n.drain());
    assert_eq!(tids(&n, at_n), no, "FIX: the summoner is told too");
    let msg = party_msg(&r);
    assert_eq!(act(&mut r, msg), no, "a racing leader");
    // the free leader may; the racing member may not answer
    let msg = party_msg(&n);
    assert_eq!(act(&mut n, msg), vec![confirm], "a free leader");
    must(m.drain());
    let yes = party_yes(&n);
    assert_eq!(act(&mut m, yes.clone()), no, "a racing member answers");
    assert_eq!(act(&mut r, use_msg(rr)), no, "a racer's ring");
    must(n.drain());
    assert_eq!(act(&mut n, use_msg(rn)), no, "the ring of a racer");
    assert!(near(place(&mut r), start), "the racer stands still");
    assert!(near(place(&mut m), start), "the member stands still");
    let kept = [WING, TICKET, FRIEND, PARTY, RING].map(|i| count_of(&mut r, i));
    assert_eq!(kept, [1; 5], "nothing used up");

    // ---- both finish: the race still runs, and the same things work ----
    for (a, rank) in [(&mut r, 1), (&mut m, 2)] {
        must(a.drain());
        let last = rainbow_since(a, 0)
            .into_iter()
            .rev()
            .find_map(|s| match s {
                RainbowSeen::State { now, done, .. } => Some((now, done)),
                _ => None,
            })
            .unwrap();
        pass(a, 7, last);
        finish(a, rank);
    }
    assert_eq!(state(&mut r), "Progress");
    let (at_friend, at_guest) = (place(&mut n), place(&mut g));
    must(m.drain());
    let t = act(&mut m, yes);
    assert!(near(place(&mut m), at_friend), "the party summon: {t:?}");
    let t = act(&mut r, friend_yes);
    assert!(near(place(&mut r), at_friend), "the friend summon: {t:?}");
    must(g.drain());
    let msg = summon(&g, "RrRacer");
    assert_eq!(act(&mut g, msg), vec![confirm], "summoned again");
    let msg = summon(&r, "RrFriend");
    must(r.drain());
    assert_eq!(act(&mut r, msg), vec![confirm], "summons again");
    let msg = party_msg(&r);
    assert_eq!(act(&mut r, msg), vec![confirm], "leads again");
    must(travel::to_npc(&mut r, START));
    must(n.drain());
    let t = act(&mut n, use_msg(rn));
    assert!(near(place(&mut n), start), "the ring of the racer: {t:?}");
    gm(&mut n, &format!("/goto {} 100 {}", at_guest.1, at_guest.2));
    must(n.wait_ticks(3));
    let there = place(&mut n);
    assert!(!near(there, start), "setup: away again");
    must(r.drain());
    let t = act(&mut r, use_msg(rr));
    assert!(near(place(&mut r), there), "the racer's ring: {t:?}");
    let x = must(combat::cast(&mut r, hero, me, 5 * SEC));
    assert_eq!(x.settled.data["cast_seen"], true, "{}", x.settled.data);
    must(travel::to_npc(&mut r, START));
    let t = act(&mut r, use_msg(wing));
    assert!(!near(place(&mut r), start), "the wing: {t:?}");
    assert_eq!(count_of(&mut r, WING), 0);
    let t = act(&mut r, ticket_msg);
    let kebaras = tid(&r, "WI_WORLD_KEBARAS");
    assert_eq!(place(&mut r).0, kebaras, "the ticket: {t:?}");

    // a Friday has no prize rows: the race ends without a mail
    gm(&mut n, "/rrnext");
    secs(&mut n, 2);
    assert_eq!(state(&mut n), "Closed");
    must(m.drain());
    box_is(&mut m, &[]);
}
