//! The lord system (test coverage plan, item 23; v12 `__LORD`, compiled in V15 by `#if __VER >= 12 // __LORD`): the
//! election on its wall-clock calendar (candidacy, vote, the lord, refunds and the lord items by mail), the lord
//! events and the lord skills with their cooldowns. Every expectation is written from retail V15's C++ (VS19
//! `Source`, quoted below) and from Resource files this test reads itself (`election.inc`, `lordevent.inc`,
//! `lordskill.txt`), never from upstream's port (`flyff-game/src/event/lord/*`); upstream's admin lord panel is read
//! as the SUBJECT.
//!
//! Retail:
//! - **The calendar** (`_Common/lord.cpp` `GetNextBegin`, `GetPropertyState`; `databaseserver/tlord.cpp`
//!   `CTElection::OnTimer`, run once a minute: `CreateDbHandler( MIN( 1 ) )`): the first candidacy begins at the next
//!   `nDayOfWeek` (1 = Sunday) at `nHour`:00 after now; candidacy `[begin, begin + tCandidacy)`, vote until `+ tVote`;
//!   at the end the next begin is `begin + nDays`. The timer steps Ready -> Candidacy -> Vote -> end when the state
//!   differs from the calendar's.
//! - **Deposits** (`WORLDSERVER/slord.cpp` `election::AddDepositRequirements`): not a master or hero -> `E001`; a
//!   total under `nMinDeposit` (100,000,000) -> `E002`; not in the candidacy -> `E004`; not above the own deposit ->
//!   `E003`; a raise under 10,000,000 -> `E005`; else the difference leaves the purse.
//! - **Pledges** (`SetPledgeRequirements`): no candidate -> `SET_PLEDGE_E001`; not in the vote -> `E003`; the first
//!   pledge is free, a second costs `nSetPledgeCost` (1,000,000).
//! - **Votes** (`IncVoteRequirements`): no such candidate -> `INC_VOTE_E001`; not in the vote -> `E002`; level under
//!   `nLevelRequirements` (60) -> `E003`; voted already in this election -> `E004`.
//! - **The end** (`IElection::EndVote`, `VoteCompare`: more votes first, equal votes the earlier candidacy): the
//!   first is the lord (`IsValid`: votes `>= m_nRequirement`); every candidate is mailed `deposit / 100 * ( rate * 100
//!   )` by rank (`election.inc` `rate`, `PostDeposit`), split in perins (`PERIN_VALUE` 100,000,000, `define.h:263`)
//!   and penya; the lord gets the items of his sex (`election.inc` `item`) by mail, kept 14 days (`PostLordItems`).
//! - **Lord events** (`lordevent::CreateRequirements`): not the lord -> `L_EVENT_CREATE_E001`; one running already ->
//!   `E002`; cost 0 (both rows 0) -> `E004`; cost above the purse -> `E003`; the cost is the two rows' costs
//!   (`ILordEvent::GetCost`, `lordevent.inc`); it runs `eTick` (60) timer minutes; the EXP / drop factors add up
//!   (`GetEFactor`: `1 + sum`).
//! - **Lord skills** (`_Common/lordskill.cpp` `IsExecutable`; `databaseserver/lordskillexecutable.cpp`): not the lord
//!   -> `LORD_SKILL_USE_E001`; a passive skill -> `E003`; a target farther than the skill's range -> `E008`; a
//!   cooldown left -> `E005`; the cooldown is `lordskill.txt`'s minutes, one less each timer minute
//!   (`CTLordSkill::OnTimer`). `LT_ITEMBUF` applies the skill's item to the target; `LT_TELEPORT` moves the lord to
//!   the target.
//!
//! Upstream's kept choices (not retail, accepted): the deposit, the vote and the lord event need the lord's aide near
//! (`MMI_LORD_TENDER` / `_VOTE` / `_EVENT`; retail's `OnElection*` check no NPC); the vote requirement stays 0
//! (KQ-25: retail took it from a stored procedure over statistics that never ran).
//!
//! Stand-ins, named: `/lv knight 70 1` (masters, `TextCmd_Level` legend 1), `/gg`, `Actor::skip` (the calendar), `fast_forward`
//! (the timer minutes), `/content lord off|next` (the second test's lord: the GM's forward steps run the same phase
//! functions). Not covered: `DepositCompare`'s tie-break by candidacy time (candidates enter in candidacy order, so equal deposits
//! never show it; its break stays green), the 11th candidate's 0.98 refund, the first begin's weekday in another zone than the
//! server's, female lord items, the vote requirement, `CHEERING`'s x1.1 EXP and the factors' effect on kills, RAGE /
//! SHOUT / SUMMON, what persists over a server restart (the test server cannot restart on its home).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^lord::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_game::admin::queries::content::lord::LordPanel;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{lord, mail, presets, travel};

/// Ticks in one second, minute, hour, day.
const SEC: u64 = 15;
const MINUTE: u64 = 60 * SEC;
/// `PERIN_VALUE` (`define.h:263`).
const PERIN: i64 = 100_000_000;
/// `ILordEvent::eTick` (`_Common/lord.h:205`): the timer minutes a lord event runs.
const E_TICK: u64 = 60;
/// The lord's aide (`MaFl_KINGAIDE`: `MMI_LORD_TENDER`, `_VOTE`, `_EVENT`).
const AIDE: &str = "MaFl_KINGAIDE";

fn resource() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19"))
}

fn text(file: &str) -> String {
    String::from_utf8_lossy(&std::fs::read(resource().join(file)).unwrap()).into_owned()
}

/// `election.inc`: the property numbers, the refund rates, the item names per sex.
struct Election {
    day_of_week: i64,
    hour: i64,
    candidacy_s: i64,
    vote_s: i64,
    days: i64,
    rates: Vec<f32>,
    items_male: Vec<String>,
}

fn block(s: &str, from: usize) -> &str {
    let open = s[from..].find('{').unwrap() + from;
    let close = s[open..].find('}').unwrap() + open;
    &s[open + 1..close]
}

fn tokens(b: &str) -> Vec<String> {
    b.lines()
        .map(|l| l.split("//").next().unwrap())
        .flat_map(|l| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

fn election_inc() -> Election {
    let s = text("election.inc");
    let prop = tokens(block(&s, s.find("property").unwrap()));
    let num = |k: &str| -> i64 {
        let i = prop.iter().position(|t| t == k).unwrap();
        prop[i + 1].parse().unwrap()
    };
    let rates = tokens(block(&s, s.find("rate").unwrap()))
        .iter()
        .map(|t| t.parse().unwrap())
        .collect();
    let male = s.find("item\t0").or_else(|| s.find("item 0")).unwrap();
    Election {
        day_of_week: num("nDayOfWeek"),
        hour: num("nHour"),
        candidacy_s: num("tCandidacy"),
        vote_s: num("tVote"),
        days: num("nDays"),
        rates,
        items_male: tokens(block(&s, male)),
    }
}

/// `lordevent.inc` `exp` and `item`: rows of (factor, cost).
/// One `lordevent.inc` row: (factor, cost).
type Row = (f32, i64);

fn lord_events() -> (Vec<Row>, Vec<Row>) {
    let s = text("lordevent.inc");
    let rows = |key: &str| -> Vec<Row> {
        tokens(block(&s, s.find(key).unwrap()))
            .chunks(2)
            .map(|c| (c[0].parse().unwrap(), c[1].parse().unwrap()))
            .collect()
    };
    (rows("exp"), rows("item"))
}

/// `lordskill.txt` row `id`: (target type, item, cooltime minutes, passive, range).
fn lord_skill(id: &str) -> (String, String, i32, bool, f32) {
    let s = text("lordskill.txt");
    let r: Vec<&str> = s
        .lines()
        .map(|l| {
            l.split('\t')
                .filter(|c| !c.trim().is_empty())
                .collect::<Vec<_>>()
        })
        .find(|r| r.first().is_some_and(|c| c.trim() == id))
        .unwrap_or_else(|| panic!("no {id}"));
    (
        r[4].trim().to_owned(),
        r[5].trim().to_owned(),
        r[6].trim().parse().unwrap(),
        r[8].trim() == "1",
        r[11].trim().parse().unwrap(),
    )
}

/// Day of week of a `YYYY-MM-DD` date, 1 = Sunday (Sakamoto).
fn day_of_week(date: &str) -> i64 {
    let p: Vec<i64> = date.split('-').map(|x| x.parse().unwrap()).collect();
    let (mut y, m, d) = (p[0], p[1], p[2]);
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    if m < 3 {
        y -= 1;
    }
    (y + y / 4 - y / 100 + y / 400 + t[usize::try_from(m - 1).unwrap()] + d) % 7 + 1
}

fn tids(a: &Actor<'_>, mark: usize) -> Vec<u32> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some(t.tid as u32),
            _ => None,
        })
        .collect()
}

fn tid(a: &Actor<'_>, name: &str) -> u32 {
    must(a.define(name))
}

fn gold(a: &mut Actor<'_>) -> u64 {
    must(a.inventory()).gold
}

fn set_gold(a: &mut Actor<'_>, n: u64) {
    let have = gold(a);
    let delta = i64::try_from(n).unwrap() - i64::try_from(have).unwrap();
    if delta != 0 {
        must(a.gm(&format!("/gg {delta}")));
    }
    assert_eq!(gold(a), n, "setup: {} has {n} penya", a.name);
}

/// Makes `a` a level-70 Knight master (asserted: the job and the level).
fn master(a: &mut Actor<'_>) {
    let lines = must(a.gm("/lv knight 70 1")); // TextCmd_Level legend 1: the master
    let d = must(a.detail());
    let want = must(a.define("JOB_KNIGHT_MASTER"));
    assert_eq!(
        (d.job, d.level),
        (want, 70),
        "setup: {} a master: {lines:?}",
        a.name
    );
}

fn panel(a: &mut Actor<'_>) -> LordPanel {
    must(lord::panel(a))
}

/// Runs `n` timer minutes (the lord timer is once a minute: the steps, the event minutes, the skill cooldowns).
fn minutes(a: &mut Actor<'_>, n: u64) {
    let mut left = n * MINUTE + 2;
    while left > 0 {
        let step = left.min(6_000);
        must(a.fast_forward(u32::try_from(step).unwrap()));
        left -= step;
    }
}

/// Seconds until the next election step, from the GM status line (`lord: Ready, 12345 s left, ...`).
fn secs_left(a: &mut Actor<'_>) -> i64 {
    let lines = must(a.gm("/content lord"));
    let line = lines
        .iter()
        .find(|l| l.contains("lord:"))
        .unwrap_or_else(|| panic!("{lines:?}"));
    let i = line.find(" s left").unwrap_or_else(|| panic!("{line}"));
    let start = line[..i].rfind(' ').unwrap() + 1;
    line[start..i].parse().unwrap()
}

/// Expects `want` from `a`'s request since `mark` and that the purse did not move.
fn refused(a: &mut Actor<'_>, mark: usize, before: u64, want: &str) {
    let t = tids(a, mark);
    assert!(t.contains(&tid(a, want)), "{want}: {t:?}");
    assert_eq!(gold(a), before, "{want}: nothing taken");
}

#[test]
fn election_on_the_calendar() {
    let Some(server) = common::start() else {
        return;
    };
    let el = election_inc();
    eprintln!(
        "election.inc: day {} hour {} candidacy {} s vote {} s every {} days, rates {:?}",
        el.day_of_week, el.hour, el.candidacy_s, el.vote_s, el.days, el.rates
    );
    let mut ace = must(Actor::spawn(&server, "Ace"));
    let mut bea = must(Actor::spawn(&server, "Bea"));
    let mut cal = must(Actor::spawn(&server, "Cal"));
    let mut vot = must(Actor::spawn(&server, "Vot"));
    let mut vo2 = must(Actor::spawn(&server, "Vo2"));
    let mut low = must(Actor::spawn(&server, "Low"));
    for a in [&mut ace, &mut bea, &mut cal] {
        master(a);
    }
    for a in [&mut vot, &mut vo2] {
        must(a.gm("/lv mercenary 60"));
    }
    must(low.gm("/lv mercenary 59"));
    assert_eq!(must(low.detail()).level, 59, "setup: Low at 59");
    assert_eq!(must(vot.detail()).level, 60, "setup: Vot at 60");
    for a in [&mut ace, &mut bea, &mut cal, &mut vot, &mut vo2, &mut low] {
        must(travel::to_npc(a, AIDE));
    }

    // ---- the calendar: the first begin, then Ready until it ----
    minutes(&mut ace, 1);
    let p = panel(&mut ace);
    assert!(p.process && p.scheduled, "the process runs: {p:?}");
    assert_eq!(p.election.state, "Ready");
    let begin = p.election.begin_at.clone().expect("a first begin");
    eprintln!("first begin {begin:?}");
    let (date, time) = begin.local.split_once(' ').unwrap();
    assert_eq!(time, format!("{:02}:00:00", el.hour), "nHour:00 local");
    assert_eq!(day_of_week(date), el.day_of_week, "nDayOfWeek");
    let left = secs_left(&mut ace);
    assert!((1..=7 * 86_400).contains(&left), "within a week: {left}");

    // ---- before the candidacy: E004 ----
    set_gold(&mut ace, 200_000_000);
    let mark = ace.log.len();
    must(lord::deposit(&mut ace, 100_000_000));
    refused(
        &mut ace,
        mark,
        200_000_000,
        "TID_GAME_ELECTION_ADD_DEPOSIT_E004",
    );

    // ---- the candidacy ----
    must(ace.skip(u64::try_from(left).unwrap() * SEC + 30 * SEC));
    minutes(&mut ace, 1);
    assert_eq!(panel(&mut ace).election.state, "Candidacy");
    set_gold(&mut vot, 200_000_000);
    let mark = vot.log.len();
    must(lord::deposit(&mut vot, 100_000_000));
    refused(
        &mut vot,
        mark,
        200_000_000,
        "TID_GAME_ELECTION_ADD_DEPOSIT_E001",
    );
    let mark = ace.log.len();
    must(lord::deposit(&mut ace, 99_999_999));
    refused(
        &mut ace,
        mark,
        200_000_000,
        "TID_GAME_ELECTION_ADD_DEPOSIT_E002",
    );
    must(lord::deposit(&mut ace, 100_000_000));
    assert_eq!(gold(&mut ace), 100_000_000, "the deposit leaves the purse");
    let mark = ace.log.len();
    must(lord::deposit(&mut ace, 100_000_000));
    refused(
        &mut ace,
        mark,
        100_000_000,
        "TID_GAME_ELECTION_ADD_DEPOSIT_E003",
    );
    let mark = ace.log.len();
    must(lord::deposit(&mut ace, 105_000_000));
    refused(
        &mut ace,
        mark,
        100_000_000,
        "TID_GAME_ELECTION_ADD_DEPOSIT_E005",
    );
    must(lord::deposit(&mut ace, 110_000_000));
    assert_eq!(gold(&mut ace), 90_000_000, "only the raise leaves");
    // a short purse: E002 (`GetGold() < iDeposit`); then Bea outbids Ace LATER (deposit order and candidacy order
    // disagree: the vote's tie-break must use the candidacy time); a few seconds between the candidacies (the test
    // clock moves only by skips)
    must(ace.skip(5 * SEC));
    set_gold(&mut bea, 99_999_999);
    let mark = bea.log.len();
    must(lord::deposit(&mut bea, 100_000_000));
    refused(
        &mut bea,
        mark,
        99_999_999,
        "TID_GAME_ELECTION_ADD_DEPOSIT_E002",
    );
    set_gold(&mut bea, 120_000_000);
    must(lord::deposit(&mut bea, 120_000_000));
    assert_eq!(gold(&mut bea), 0);
    must(ace.skip(5 * SEC));
    set_gold(&mut cal, 100_000_000);
    must(lord::deposit(&mut cal, 100_000_000));
    assert_eq!(gold(&mut cal), 0);
    let c: Vec<(u32, i64)> = panel(&mut ace)
        .election
        .candidates
        .iter()
        .map(|c| (c.character.id, c.deposit))
        .collect();
    assert_eq!(
        c,
        vec![
            (bea.character.0, 120_000_000),
            (ace.character.0, 110_000_000),
            (cal.character.0, 100_000_000)
        ],
        "by deposit (DepositCompare)"
    );
    let mark = ace.log.len();
    must(lord::pledge(&mut ace, "Peace"));
    refused(
        &mut ace,
        mark,
        90_000_000,
        "TID_GAME_ELECTION_SET_PLEDGE_E003",
    );
    let pl = panel(&mut ace);
    let c = pl
        .election
        .candidates
        .iter()
        .find(|c| c.character.id == ace.character.0);
    assert_eq!(c.unwrap().pledge, "", "no pledge stored");
    let mark = vot.log.len();
    must(lord::vote(&mut vot, cal.character.0));
    refused(
        &mut vot,
        mark,
        200_000_000,
        "TID_GAME_ELECTION_INC_VOTE_E002",
    );
    assert_eq!(panel(&mut ace).election.voters, 0, "no vote counted");

    // ---- the vote ----
    must(ace.skip(u64::try_from(el.candidacy_s).unwrap() * SEC));
    minutes(&mut ace, 1);
    assert_eq!(panel(&mut ace).election.state, "Vote");
    let mark = vot.log.len();
    must(lord::pledge(&mut vot, "Me"));
    refused(
        &mut vot,
        mark,
        200_000_000,
        "TID_GAME_ELECTION_SET_PLEDGE_E001",
    );
    must(lord::pledge(&mut ace, "Peace"));
    assert_eq!(gold(&mut ace), 90_000_000, "the first pledge is free");
    set_gold(&mut ace, 999_999);
    let mark = ace.log.len();
    must(lord::pledge(&mut ace, "War"));
    refused(&mut ace, mark, 999_999, "TID_GAME_ELECTION_SET_PLEDGE_E002");
    set_gold(&mut ace, 90_000_000);
    must(lord::pledge(&mut ace, "War"));
    assert_eq!(gold(&mut ace), 89_000_000, "a second costs nSetPledgeCost");
    let mark = low.log.len();
    must(lord::vote(&mut low, cal.character.0));
    assert!(tids(&low, mark).contains(&tid(&low, "TID_GAME_ELECTION_INC_VOTE_E003")));
    let mark = vot.log.len();
    must(lord::vote(&mut vot, low.character.0));
    assert!(tids(&vot, mark).contains(&tid(&vot, "TID_GAME_ELECTION_INC_VOTE_E001")));
    assert_eq!(
        panel(&mut ace).election.voters,
        0,
        "E003, E001: no vote counted"
    );
    must(lord::vote(&mut vot, cal.character.0));
    must(lord::vote(&mut vo2, cal.character.0));
    let mark = vot.log.len();
    must(lord::vote(&mut vot, cal.character.0));
    assert!(tids(&vot, mark).contains(&tid(&vot, "TID_GAME_ELECTION_INC_VOTE_E004")));
    let p = panel(&mut ace);
    let votes: Vec<(u32, i32)> = p
        .election
        .candidates
        .iter()
        .map(|c| (c.character.id, c.votes))
        .collect();
    eprintln!("votes {votes:?}, voters {}", p.election.voters);
    assert_eq!(p.election.voters, 2);
    assert!(votes.contains(&(cal.character.0, 2)) && votes.contains(&(ace.character.0, 0)));
    let pledge = p
        .election
        .candidates
        .iter()
        .find(|c| c.character.id == ace.character.0);
    assert_eq!(pledge.unwrap().pledge, "War");

    // ---- the end: the most votes wins; refunds by rank; the lord's items ----
    must(ace.skip(u64::try_from(el.vote_s).unwrap() * SEC));
    minutes(&mut ace, 1);
    let p = panel(&mut ace);
    eprintln!("after the vote: lord {:?}, {:?}", p.lord, p.election.state);
    assert_eq!(
        p.lord.as_ref().map(|l| l.id),
        Some(cal.character.0),
        "the lord"
    );
    assert_eq!(p.election.state, "Ready");
    assert!(
        p.election.candidates.is_empty(),
        "PrepareNext clears the candidates"
    );
    let next = p.election.begin_at.clone().unwrap();
    assert_eq!(
        next.unix_ms - begin.unix_ms,
        el.days * 86_400_000,
        "the next begin: begin + nDays"
    );
    // ranks after the vote: Cal (2 votes), then Ace and Bea (0 votes: Ace's candidacy first, although Bea's
    // deposit is higher)
    let perin = must(cal.define("II_SYS_SYS_SCR_PERIN"));
    for (who, deposit, rank) in [
        (&mut cal, 100_000_000_i64, 0_usize),
        (&mut ace, 110_000_000, 1),
        (&mut bea, 120_000_000, 2),
    ] {
        let rate = el.rates[rank];
        let back = (deposit / 100) as f32 * (rate * 100.0);
        let back = back as i64;
        must(travel::to_npc(who, "MaFl_Postbox"));
        must(mail::mailbox(who));
        let mails = mail::last_box(who).unwrap_or_default();
        let paid: i64 = mails
            .iter()
            .map(|m| {
                i64::from(m.gold)
                    + m.item
                        .as_ref()
                        .filter(|i| i.item_id == perin)
                        .map_or(0, |i| i64::from(i.num) * PERIN)
            })
            .sum();
        eprintln!(
            "{}: rank {} rate {rate} refund {paid} ({} mails)",
            who.name,
            rank + 1,
            mails.len()
        );
        assert_eq!(paid, back, "{}: deposit / 100 * ( rate * 100 )", who.name);
        if rank == 0 {
            let mut ids: Vec<u32> = mails
                .iter()
                .filter_map(|m| m.item.as_ref())
                .filter(|i| i.item_id != perin)
                .map(|i| i.item_id)
                .collect();
            ids.sort_unstable();
            let mut want: Vec<u32> = el.items_male.iter().map(|n| must(who.define(n))).collect();
            want.sort_unstable();
            assert_eq!(ids, want, "the lord's items (male list)");
            for m in mails
                .iter()
                .filter(|m| m.item.as_ref().is_some_and(|i| i.item_id != perin))
            {
                let keep = m.item.as_ref().unwrap().keep_time_at - m.created_at;
                assert!((keep - 1_209_600).abs() < 60, "kept 14 days: {keep} s");
            }
        }
    }
    let _ = server;
}

#[test]
fn lord_events_and_skills() {
    let Some(server) = common::start() else {
        return;
    };
    let mut kim = must(Actor::spawn(&server, "Kim"));
    let mut sub = must(Actor::spawn(&server, "Sub"));
    let mut far = must(Actor::spawn(&server, "Far"));
    master(&mut kim);
    for a in [&mut sub, &mut far] {
        must(presets::apply(a, "merc30"));
    }
    for a in [&mut kim, &mut sub] {
        must(travel::to_npc(a, AIDE));
    }
    // a lord by the GM's forward steps (the calendar is the first test's)
    must(kim.gm("/content lord off"));
    must(kim.gm("/content lord next"));
    set_gold(&mut kim, 100_000_000);
    must(lord::deposit(&mut kim, 100_000_000));
    must(kim.gm("/content lord next"));
    must(kim.gm("/content lord next"));
    assert_eq!(
        panel(&mut kim).lord.map(|l| l.id),
        Some(kim.character.0),
        "setup: Kim is lord"
    );

    // ---- lord events ----
    let (exp, item) = lord_events();
    let cost = exp[1].1 + item[1].1;
    set_gold(&mut sub, u64::try_from(cost).unwrap());
    let mark = sub.log.len();
    must(lord::event(&mut sub, 1, 1));
    refused(
        &mut sub,
        mark,
        u64::try_from(cost).unwrap(),
        "TID_GAME_L_EVENT_CREATE_E001",
    );
    set_gold(&mut kim, u64::try_from(cost - 1).unwrap());
    let mark = kim.log.len();
    must(lord::event(&mut kim, 0, 0));
    refused(
        &mut kim,
        mark,
        u64::try_from(cost - 1).unwrap(),
        "TID_GAME_L_EVENT_CREATE_E004",
    );
    let mark = kim.log.len();
    must(lord::event(&mut kim, 1, 1));
    refused(
        &mut kim,
        mark,
        u64::try_from(cost - 1).unwrap(),
        "TID_GAME_L_EVENT_CREATE_E003",
    );
    set_gold(&mut kim, u64::try_from(cost).unwrap());
    must(lord::event(&mut kim, 1, 1));
    assert_eq!(gold(&mut kim), 0, "GetCost = the two rows' costs");
    let p = panel(&mut kim);
    eprintln!(
        "event: {:?}, factors {} {}",
        p.events, p.exp_factor, p.item_factor
    );
    assert_eq!(p.events.len(), 1);
    assert!(
        (p.events[0].exp_factor - exp[1].0).abs() < 1e-6
            && (p.events[0].item_factor - item[1].0).abs() < 1e-6
    );
    assert!((p.exp_factor - (1.0 + exp[1].0)).abs() < 1e-6, "1 + sum");
    set_gold(&mut kim, u64::try_from(cost).unwrap());
    let mark = kim.log.len();
    must(lord::event(&mut kim, 1, 1));
    refused(
        &mut kim,
        mark,
        u64::try_from(cost).unwrap(),
        "TID_GAME_L_EVENT_CREATE_E002",
    );

    // ---- lord skills ----
    let cheering = i32::try_from(must(kim.define("LI_CHEERING"))).unwrap();
    let (_, cheer_item, cheer_cool, _, cheer_range) = lord_skill("LI_CHEERING");
    let cheer_buff = must(kim.define(&cheer_item));
    let (_, _, _, passive, _) = lord_skill("LI_PARTY");
    assert!(passive);
    let party = i32::try_from(must(kim.define("LI_PARTY"))).unwrap();
    let teleport = i32::try_from(must(kim.define("LI_TELEPORT"))).unwrap();
    let has_cheer = |a: &mut Actor<'_>| {
        must(a.wait_ticks(2));
        must(a.detail()).buffs.iter().any(|b| b.buff == cheer_buff)
    };
    let mark = sub.log.len();
    must(lord::skill(&mut sub, cheering, "Kim"));
    assert!(tids(&sub, mark).contains(&tid(&sub, "TID_GAME_LORD_SKILL_USE_E001")));
    assert!(!has_cheer(&mut kim), "nothing applied");
    let mark = kim.log.len();
    must(lord::skill(&mut kim, party, ""));
    assert!(tids(&kim, mark).contains(&tid(&kim, "TID_GAME_LORD_SKILL_USE_E003")));
    must(far.gm("/teleport 1 6925 2995"));
    let (kd, fd) = (must(kim.detail()), must(far.detail()));
    assert!(
        ((kd.x - fd.x).powi(2) + (kd.z - fd.z).powi(2)).sqrt() > cheer_range,
        "setup: Far is out of range"
    );
    let mark = kim.log.len();
    must(lord::skill(&mut kim, cheering, "Far"));
    assert!(tids(&kim, mark).contains(&tid(&kim, "TID_GAME_LORD_SKILL_USE_E008")));
    assert!(!has_cheer(&mut far));
    must(lord::skill(&mut kim, cheering, "Sub"));
    assert!(
        has_cheer(&mut sub),
        "LT_ITEMBUF: the skill's item on the target"
    );
    let p = panel(&mut kim);
    let cd = p
        .skills
        .iter()
        .find(|s| s.skill == u32::try_from(cheering).unwrap())
        .unwrap();
    assert_eq!(
        (cd.cooltime, cd.minutes_left),
        (cheer_cool, cheer_cool),
        "lordskill.txt's minutes"
    );
    let mark = kim.log.len();
    must(lord::skill(&mut kim, cheering, "Sub"));
    assert!(tids(&kim, mark).contains(&tid(&kim, "TID_GAME_LORD_SKILL_USE_E005")));
    must(lord::skill(&mut kim, teleport, "Far"));
    must(kim.wait_ticks(5));
    let kd = must(kim.detail());
    assert!(
        ((kd.x - fd.x).powi(2) + (kd.z - fd.z).powi(2)).sqrt() < 3.0,
        "LT_TELEPORT: the lord at the target"
    );

    // ---- the timer minutes, one pass at a time: the event loses one a pass and ends after eTick passes, the
    // cooldown likewise after its minutes (both 60 in VS19) ----
    assert_eq!(
        u64::try_from(cheer_cool).unwrap(),
        E_TICK,
        "the two clocks end together"
    );
    let skill_id = u32::try_from(cheering).unwrap();
    let state = |p: &LordPanel| -> (Option<i32>, i32) {
        let ev = p.events.first().map(|e| e.minutes_left);
        let cd = p
            .skills
            .iter()
            .find(|s| s.skill == skill_id)
            .unwrap()
            .minutes_left;
        (ev, cd)
    };
    let (mut ev, mut cd) = state(&panel(&mut kim));
    assert_eq!(
        ev,
        Some(i32::try_from(E_TICK).unwrap()),
        "a new event: eTick minutes"
    );
    let (mut ev_passes, mut cd_passes) = (0, 0);
    let mut last_pass: Option<u64> = None;
    for _ in 0..(E_TICK + 10) {
        // one timer pass (P4 every 900 ticks): run until either clock moves
        let mut moved = false;
        for _ in 0..(MINUTE + 1) {
            must(kim.fast_forward(1));
            let now = state(&panel(&mut kim));
            if now != (ev, cd) {
                if now.0 != ev {
                    ev_passes += 1;
                    assert!(
                        now.0 == ev.map(|m| m - 1).filter(|m| *m > 0),
                        "the event loses one minute a pass, gone after its last: {ev:?} -> {:?}",
                        now.0
                    );
                }
                if now.1 != cd {
                    cd_passes += 1;
                    assert_eq!(now.1, cd - 1, "the cooldown loses one minute a pass");
                }
                let t = kim.now();
                if let Some(l) = last_pass {
                    assert_eq!(
                        t - l,
                        MINUTE,
                        "one timer pass a minute (CreateDbHandler( MIN( 1 ) ))"
                    );
                }
                last_pass = Some(t);
                (ev, cd) = now;
                moved = true;
                break;
            }
        }
        if !moved || (ev.is_none() && cd == 0) {
            break;
        }
    }
    assert_eq!((ev, cd), (None, 0), "both ran out");
    assert_eq!(ev_passes, E_TICK, "the event ran eTick timer minutes");
    assert_eq!(
        cd_passes,
        u64::try_from(cheer_cool).unwrap(),
        "the cooldown ran its minutes"
    );
    assert!(
        (panel(&mut kim).exp_factor - 1.0).abs() < 1e-6,
        "no factor without an event"
    );
    must(travel::to_npc(&mut kim, AIDE));
    let mark = kim.log.len();
    must(lord::skill(&mut kim, cheering, "Sub"));
    assert!(
        !tids(&kim, mark).contains(&tid(&kim, "TID_GAME_LORD_SKILL_USE_E005")),
        "ready again"
    );
    assert_eq!(
        state(&panel(&mut kim)).1,
        cheer_cool,
        "used again: the cooldown restarts"
    );

    // ---- a new lord is set: every cooldown is reset (`EndVote`: `m_pLord->ResetSkill()`) ----
    must(kim.gm("/content lord next"));
    set_gold(&mut kim, 100_000_000);
    must(lord::deposit(&mut kim, 100_000_000));
    must(kim.gm("/content lord next"));
    must(kim.gm("/content lord next"));
    let p = panel(&mut kim);
    assert_eq!(
        p.lord.as_ref().map(|l| l.id),
        Some(kim.character.0),
        "setup: Kim lord again"
    );
    assert_eq!(state(&p).1, 0, "ResetSkill");
    let _ = server;
}
