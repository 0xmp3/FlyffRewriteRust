//! The couple system (test coverage plan, item 22): propose, refuse, the proposal cooldown, accept, the couple's
//! EXP, its levels (the rewards by mail, the couple buffs), a partner going offline and back, decouple. Every
//! expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and `couple.inc` read from the Resource
//! by this test, never from upstream's port (`flyff-game/src/social/couple/*`).
//!
//! Retail (`__VER >= 13`; the `__COUPLE_1117` / `__COUPLE_1202` defines are commented out in `VersionCommon.h`, the
//! code is gated by `#if __VER >= 13 // __COUPLE_1117`):
//! - **Propose** (`WORLDSERVER/couplehelper.cpp:47`): an unknown name -> `TID_GAME_COUPLE_E00` with the name; oneself
//!   or the same sex -> `TID_GAME_COUPLE_E01`; then the database (`databaseserver/couplehelper.cpp:287`): a running
//!   cooldown -> `TID_GAME_COUPLE_M00` (days, hours, minutes left, a plain text), a coupled proposer -> `E06`, a coupled
//!   target -> `E01`; else the cooldown is set to now + 86,400 s, the target gets `ProposeResult` (proposer, name), the
//!   proposer `TID_GAME_COUPLE_S01` with the target's name.
//! - **Refuse** (`:130`): no proposal -> `E02`; else the proposer gets `E03`, the target `E04` with the proposer's
//!   name. **Accept** (`OnCouple`, `:147`): no proposal -> `E02`; else both get `CoupleResult` (partner, name).
//! - **EXP** (`CUser::ProcessCouple`, `User.cpp:3757`, called on the once-a-second pass `m_nCount & 15`): every
//!   61st call, with the partner online, the member with the HIGHER id asks for +1 (`SendQueryAddCoupleExperience(
//!   id, 1 )`); both members hear `AddCoupleExperience` and lose their couple buffs (`couplehelper.cpp:261`); a call
//!   without a couple buff applies the buffs of the level (`ActiveCoupleBuff`: `couple.inc` `SkillLevel`, item
//!   `SkillKind + level - 1`); a partner offline removes them.
//! - **Levels** (`couple.inc` `Level`: the total EXP of each level; the database mails `Item` of the new level to
//!   each member of the item's sex, `PostItem` (`databaseserver/couplehelper.cpp:239`): count, flags, and the keep
//!   time `time_null() + nLife * 60`, 0 without a `nLife`).
//! - **Decouple** (`:195`): not a couple -> `E05`; else both get `DecoupleResult`.
//!
//! The server: `gameplay.couple_rate` = 1 (retail's levels; upstream's default 200 is the VS22 repack's
//! `__COUPLE_RATE`, B104), named here as the one setting. Stand-ins, named: `/ClearPropose` (retail's text command,
//! forgets the cooldowns), `/NextCoupleLevel` (adds the EXP to the next level).
//! Decided (the maintainer, 2026-12-22, #100): a lapsed cooldown ends at once, as upstream has it. Retail keeps it
//! until the database's once-a-minute sweep (`databaseserver/couplehelper.cpp:261`), a proposal in that window gets `M00`.
//!
//! Not covered: the honor titles, a proposal to an offline player in another world, the proposal kept after accept; and
//! from issue #100:
//! - the level mails' title, text and sender; the couple buffs' effects and durations (item ids only); the buff sets of
//!   the levels between the rows (7-10, 12-15, 17-20 keep the row before) and level 16's own row;
//! - `gay_and_lesbian` and `no_couple_cd` are not set here: their defaults (false) are retail's;
//! - accept refused because the proposer (`E06`) or the accepter (`E01`) got coupled meanwhile, the proposal staying; a
//!   newer proposal replacing an older one;
//! - the cooldown before `E06` in the order of the checks, not started by an `E01` / `E06` refusal, its end after 24 h
//!   and the difference decided above;
//! - level 21: the natural +1 stops, the EXP stays 129,600; no couple EXP while the partner is offline; decoupling with
//!   the partner offline; a new couple of the same two starting at level 1 with 0 EXP;
//! - a level reached by the natural +1 (`/NextCoupleLevel` stands in: 2,880 points to level 2).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^couples::/)'`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stderr,
    clippy::panic,
    clippy::type_complexity
)]

use crate::common;

use common::must;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{gm, presets};

/// Passes of a player between two couple ticks: 61 calls of the once-a-second pass (16 ticks).
const TICK_PASSES: u32 = 61 * 16;

/// Ticks between two once-a-second passes of one player.
const PASS: u64 = 16;

/// `couple.inc`: the `Level` totals (index = level - 1), `Item` rows by level `(item define, sex, flags, life, num)`,
/// `SkillKind` defines and `SkillLevel` rows `(level, [kind levels])`.
struct CoupleInc {
    level: Vec<i32>,
    items: Vec<(i32, Vec<(String, u32, u32, u32, u32)>)>,
    kinds: Vec<String>,
    skills: Vec<(i32, Vec<u32>)>,
}

impl CoupleInc {
    fn read() -> CoupleInc {
        let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
        let b = std::fs::read(std::path::Path::new(&dir).join("couple.inc")).unwrap();
        let s = String::from_utf8_lossy(&b).into_owned();
        // words without comments, braces as their own words
        let words: Vec<String> = s
            .lines()
            .map(|l| l.split("//").next().unwrap())
            .flat_map(|l| {
                l.replace('{', " { ")
                    .replace('}', " } ")
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        let block = |name: &str| -> Vec<String> {
            let i = words
                .iter()
                .position(|w| w == name)
                .unwrap_or_else(|| panic!("no {name}"));
            let mut depth = 0;
            let mut out = Vec::new();
            for w in &words[i + 1..] {
                match w.as_str() {
                    "{" => {
                        depth += 1;
                        if depth > 1 {
                            out.push(w.clone());
                        }
                    }
                    "}" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        out.push(w.clone());
                    }
                    _ => out.push(w.clone()),
                }
            }
            out
        };
        let level = block("Level").iter().map(|w| w.parse().unwrap()).collect();
        let mut items = Vec::new();
        let it = block("Item");
        let mut k = 0;
        while k < it.len() {
            let lv: i32 = it[k].parse().unwrap();
            assert_eq!(it[k + 1], "{");
            k += 2;
            let mut rows = Vec::new();
            while it[k] != "}" {
                let sex = match it[k + 1].as_str() {
                    "SEX_MALE" => 0,
                    "SEX_FEMALE" => 1,
                    _ => 2,
                };
                rows.push((
                    it[k].clone(),
                    sex,
                    it[k + 2].parse().unwrap(),
                    it[k + 3].parse().unwrap(),
                    it[k + 4].parse().unwrap(),
                ));
                k += 5;
            }
            k += 1;
            items.push((lv, rows));
        }
        let kinds: Vec<String> = block("SkillKind");
        let sl = block("SkillLevel");
        let skills = sl
            .chunks(kinds.len() + 1)
            .map(|c| {
                (
                    c[0].parse().unwrap(),
                    c[1..].iter().map(|w| w.parse().unwrap()).collect(),
                )
            })
            .collect();
        CoupleInc {
            level,
            items,
            kinds,
            skills,
        }
    }

    /// The couple-buff item defines of `level` (`m_vSkills[level - 1]`, a level without a row keeps the one before).
    fn buffs(&self, level: i32) -> Vec<String> {
        let row = self
            .skills
            .iter()
            .rfind(|(l, _)| *l <= level)
            .map(|(_, r)| r.clone())
            .unwrap_or_default();
        row.iter()
            .zip(&self.kinds)
            .filter(|(n, _)| **n > 0)
            .map(|(n, kind)| format!("{kind}+{}", n - 1))
            .collect()
    }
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

/// Whether `a` got the defined text `tid` (with an argument containing `arg`, if given) since `mark`.
fn got(a: &Actor<'_>, mark: usize, tid: u32, arg: Option<&str>) -> bool {
    texts(a, mark)
        .iter()
        .any(|(t, args)| *t == tid && arg.is_none_or(|x| args.iter().any(|s| s.contains(x))))
}

/// The tick of `a`'s join (its `SpawnSelf`).
fn joined(a: &Actor<'_>) -> u64 {
    a.log
        .iter()
        .find(|e| matches!(e.msg, Msg::SpawnSelf(_)))
        .expect("SpawnSelf")
        .tick
}

/// Sends one request of `a` and lets every actor take what came.
fn send(a: &mut Actor<'_>, msg: pb::client_envelope::Msg, others: &mut [&mut Actor<'_>]) -> usize {
    let mark = a.log.len();
    must(a.send(msg));
    must(a.wait_ticks(3));
    for o in others.iter_mut() {
        must(o.drain());
    }
    mark
}

fn propose(name: &str) -> pb::client_envelope::Msg {
    pb::client_envelope::Msg::Propose(pb::Propose {
        target_name: name.to_owned(),
    })
}

/// The couple-buff item ids `a` wears now (item buffs, key = item id, among `ids`).
fn couple_buffs(a: &mut Actor<'_>, ids: &[u32]) -> Vec<u32> {
    let mut v: Vec<u32> = must(a.detail())
        .buffs
        .iter()
        .map(|b| b.buff)
        .filter(|b| ids.contains(b))
        .collect();
    v.sort_unstable();
    v
}

/// Waits until `a` wears `want`, at most two passes after the last couple EXP it heard. Any couple EXP, the natural
/// +1 too, takes the buffs off, and they come back in two steps (issue #81: a single read can fall in between):
/// `RemoveIk3Buffs` only marks them, the buff pass deletes the marked ones (`IBuff::Process`: `GetRemove()`,
/// `buff.cpp:181`), and the first couple pass after that finds none (`!HasBuffByIk3`) and applies the set. Until then
/// `a` may be bare, but never wears another set.
fn wears(a: &mut Actor<'_>, ids: &[u32], want: &[u32], what: &str) {
    loop {
        let now = couple_buffs(a, ids);
        let exp = a.log[a.log.lost_before()..]
            .iter()
            .rev()
            .find(|e| matches!(e.msg, Msg::AddCoupleExperience(_)))
            .expect("a couple EXP before the buffs")
            .tick;
        if now == want {
            eprintln!("{what}: worn {} ticks after the couple EXP", a.now() - exp);
            return;
        }
        assert!(
            now.is_empty(),
            "{what}: {now:?}, not {want:?}: the old set goes with the EXP"
        );
        assert!(
            a.now() <= exp + 2 * PASS,
            "{what}: none at tick {}, two passes after the couple EXP of tick {exp}",
            a.now()
        );
    }
}

#[test]
fn propose_accept_levels_and_decouple() {
    let Some(server) = common::start_with(&[("gameplay.couple_rate", toml::Value::Integer(1))])
    else {
        return;
    };
    let inc = CoupleInc::read();
    let mut romeo = must(Actor::spawn(&server, "Romeo"));
    let mut juliet = must(Actor::spawn_as(&server, "Juliet", 1));
    let mut mercutio = must(Actor::spawn(&server, "Mercutio"));
    for a in [&mut romeo, &mut juliet, &mut mercutio] {
        must(presets::apply(a, "field"));
    }
    let tid = |name: &str| must(romeo.define(name));
    let (e00, e01, e02, e03, e04, e05, e06, s01) = (
        tid("TID_GAME_COUPLE_E00"),
        tid("TID_GAME_COUPLE_E01"),
        tid("TID_GAME_COUPLE_E02"),
        tid("TID_GAME_COUPLE_E03"),
        tid("TID_GAME_COUPLE_E04"),
        tid("TID_GAME_COUPLE_E05"),
        tid("TID_GAME_COUPLE_E06"),
        tid("TID_GAME_COUPLE_S01"),
    );
    let (rid, jid) = (romeo.character.0, juliet.character.0);
    let mut checks = 0_u32;

    // 1. the world server's refusals: unknown name (E00 + name), oneself and the same sex (E01)
    let m = send(&mut romeo, propose("NobodyHere"), &mut []);
    assert!(
        got(&romeo, m, e00, Some("NobodyHere")),
        "E00: {:?}",
        texts(&romeo, m)
    );
    let m = send(&mut romeo, propose("Romeo"), &mut []);
    assert!(
        got(&romeo, m, e01, None),
        "E01 to oneself: {:?}",
        texts(&romeo, m)
    );
    let m = send(&mut romeo, propose("Mercutio"), &mut [&mut mercutio]);
    assert!(
        got(&romeo, m, e01, None),
        "E01 same sex: {:?}",
        texts(&romeo, m)
    );
    checks += 3;

    // 2. a proposal, refused
    let (mj, mr) = (juliet.log.len(), romeo.log.len());
    send(&mut romeo, propose("Juliet"), &mut [&mut juliet]);
    let pr = juliet.log[mj..].iter().find_map(|e| match &e.msg {
        Msg::ProposeResult(p) => Some(p.clone()),
        _ => None,
    });
    let pr = pr.expect("Juliet got the proposal");
    assert_eq!(
        (pr.proposer, pr.name.as_str()),
        (rid, "Romeo"),
        "ProposeResult"
    );
    assert!(got(&romeo, mr, s01, Some("Juliet")), "S01 to Romeo");
    let mr = romeo.log.len();
    let m = send(
        &mut juliet,
        pb::client_envelope::Msg::Refuse(pb::Refuse {}),
        &mut [&mut romeo],
    );
    assert!(
        got(&juliet, m, e04, Some("Romeo")),
        "E04 to Juliet: {:?}",
        texts(&juliet, m)
    );
    assert!(got(&romeo, mr, e03, None), "E03 to Romeo");
    let m = send(
        &mut juliet,
        pb::client_envelope::Msg::Refuse(pb::Refuse {}),
        &mut [],
    );
    assert!(got(&juliet, m, e02, None), "E02: nothing to refuse");
    let m = send(
        &mut juliet,
        pb::client_envelope::Msg::CoupleReq(pb::CoupleReq {}),
        &mut [],
    );
    assert!(got(&juliet, m, e02, None), "E02: nothing to accept");
    checks += 6;

    // 3. the cooldown: 86,400 s from the first proposal; 1 h 0 min 30 s later TID_GAME_COUPLE_M00 reads 82,770 s
    //    left (`CTimeSpan`: 0 days 22 hours 59 minutes)
    must(romeo.skip(15 * 3630));
    must(juliet.drain());
    let mj = juliet.log.len();
    let m = send(&mut romeo, propose("Juliet"), &mut [&mut juliet]);
    let line = romeo.log[m..].iter().find_map(|e| match &e.msg {
        Msg::Text(t) => Some(t.text.clone()),
        _ => None,
    });
    let line = line.unwrap_or_else(|| panic!("no cooldown text: {:?}", texts(&romeo, m)));
    let nums: Vec<i64> = line
        .split(|c: char| !c.is_ascii_digit())
        .filter(|w| !w.is_empty())
        .map(|w| w.parse().unwrap())
        .collect();
    assert_eq!(nums, vec![0, 22, 59], "cooldown left: {line}");
    assert!(
        !juliet.log[mj..]
            .iter()
            .any(|e| matches!(e.msg, Msg::ProposeResult(_))),
        "no proposal during the cooldown"
    );
    checks += 2;

    // 4. accepted (after /ClearPropose): CoupleResult to both
    must(gm::line(&mut romeo, "/ClearPropose"));
    send(&mut romeo, propose("Juliet"), &mut [&mut juliet]);
    let mr = romeo.log.len();
    let mj = send(
        &mut juliet,
        pb::client_envelope::Msg::CoupleReq(pb::CoupleReq {}),
        &mut [&mut romeo],
    );
    let result = |a: &Actor<'_>, mark: usize| {
        a.log[mark..].iter().find_map(|e| match &e.msg {
            Msg::CoupleResult(c) => Some((c.partner, c.name.clone())),
            _ => None,
        })
    };
    assert_eq!(
        result(&romeo, mr),
        Some((jid, "Juliet".to_owned())),
        "Romeo's CoupleResult"
    );
    assert_eq!(
        result(&juliet, mj),
        Some((rid, "Romeo".to_owned())),
        "Juliet's CoupleResult"
    );
    checks += 2;

    // 5. coupled: a third player's proposal to Juliet (E01), Romeo's to her again (E06)
    let m = send(&mut mercutio, propose("Juliet"), &mut []);
    assert!(got(&mercutio, m, e01, None), "E01: the target is coupled");
    must(gm::line(&mut romeo, "/ClearPropose"));
    let m = send(&mut romeo, propose("Juliet"), &mut []);
    assert!(got(&romeo, m, e06, None), "E06: the proposer is coupled");
    checks += 2;

    // 6. couple EXP: +1 per 61 passes of the higher id only, both told; in 2 x 61 + 1 passes: 2 or 3 ticks
    let (mut gained_r, mut gained_j) = (Vec::new(), Vec::new());
    let mut at: Vec<u64> = Vec::new();
    for _ in 0..(2 * TICK_PASSES + 16) / 160 + 1 {
        let (mr, mj) = (romeo.log.len(), juliet.log.len());
        must(romeo.fast_forward(160));
        must(juliet.drain());
        at.extend(romeo.log[mr..].iter().filter_map(|e| match &e.msg {
            Msg::AddCoupleExperience(_) => Some(e.tick),
            _ => None,
        }));
        for (a, m, v) in [(&romeo, mr, &mut gained_r), (&juliet, mj, &mut gained_j)] {
            v.extend(a.log[m..].iter().filter_map(|e| match &e.msg {
                Msg::AddCoupleExperience(x) => Some(x.exp),
                _ => None,
            }));
        }
    }
    // exactly 61 calls of the once-a-second pass apart (review of item 22: 60 or 62 would pass a count)
    assert!(
        at.windows(2).all(|w| w[1] - w[0] == u64::from(TICK_PASSES)),
        "{TICK_PASSES} ticks between two couple ticks: {at:?}"
    );
    eprintln!(
        "couple EXP in {} passes: Romeo {gained_r:?}, Juliet {gained_j:?}",
        2 * TICK_PASSES + 16
    );
    assert!(
        (2..=3).contains(&gained_r.len()) && gained_r.iter().all(|x| *x == 1),
        "one point per 61 passes, from one member: {gained_r:?}"
    );
    assert_eq!(gained_r, gained_j, "both members told");
    let exp_now = i32::try_from(gained_r.len()).unwrap();
    // every couple EXP from here on is counted, whatever waits come between two levels
    let (mut seen_r, mut seen_j) = (romeo.log.len(), juliet.log.len());
    checks += 2;

    // 7. levels 2..21 (the top): /NextCoupleLevel adds `couple.inc` Level[n] - exp (a natural +1 may come in
    //    between: counted); the couple buffs of a level at the next pass, the old set gone (levels 1, 6, 11, 21)
    let buff_ids: Vec<u32> = (0..inc.kinds.len())
        .flat_map(|k| (0..5).map(move |n| (k, n)))
        .filter_map(|(k, n)| {
            let base = romeo.define(&inc.kinds[k]).ok()?;
            Some(base + n)
        })
        .collect();
    let gdata = server.handle().data();
    let set_of = |level: i32| -> Vec<u32> {
        let mut v: Vec<u32> = inc
            .buffs(level)
            .iter()
            .map(|s| {
                let (kind, n) = s.split_once('+').unwrap();
                gdata.defines.value_u32(kind).unwrap() + n.parse::<u32>().unwrap()
            })
            .collect();
        v.sort_unstable();
        v
    };
    must(romeo.wait_ticks(20));
    assert!(
        couple_buffs(&mut romeo, &buff_ids).is_empty(),
        "level 1 has no couple buff"
    );
    let grants = |a: &Actor<'_>, m: usize| -> Vec<i32> {
        a.log[m..]
            .iter()
            .filter_map(|e| match &e.msg {
                Msg::AddCoupleExperience(x) => Some(x.exp),
                _ => None,
            })
            .collect()
    };
    let mut exp = exp_now;
    let top = 21;
    for level in 2..=top {
        let need = inc.level[usize::try_from(level - 1).unwrap()];
        must(gm::line(&mut romeo, "/NextCoupleLevel"));
        must(romeo.wait_ticks(3));
        must(juliet.drain());
        let (gr, gj) = (grants(&romeo, seen_r), grants(&juliet, seen_j));
        (seen_r, seen_j) = (romeo.log.len(), juliet.log.len());
        assert_eq!(gr, gj, "level {level}: both told the same");
        let mut e = exp;
        let mut jumped = false;
        for x in &gr {
            if *x == need - e && !jumped {
                jumped = true;
                e = need;
            } else {
                assert_eq!(
                    *x, 1,
                    "level {level}: only a natural tick besides the jump: {gr:?}"
                );
                e += 1;
            }
        }
        assert!(
            jumped,
            "level {level}: Level[{level}] {need} - {exp} in {gr:?}"
        );
        exp = e;
        checks += 1;
        if [6, 11, top].contains(&level) {
            let want = set_of(level);
            assert!(!want.is_empty(), "couple.inc gives level {level} a buff");
            for (who, a) in [("Romeo", &mut romeo), ("Juliet", &mut juliet)] {
                wears(a, &buff_ids, &want, &format!("{who}, level {level}"));
            }
            checks += 2;
            if level == 11 {
                // the gap itself, on purpose: the natural +1 of Juliet (the higher id) takes the worn buffs off
                // both, each gets them back within two passes
                let m = juliet.log.len();
                for _ in 0..=TICK_PASSES {
                    if !grants(&juliet, m).is_empty() {
                        break;
                    }
                    must(juliet.wait_ticks(1));
                }
                assert_eq!(grants(&juliet, m), [1], "the natural +1");
                assert!(
                    couple_buffs(&mut juliet, &buff_ids).is_empty(),
                    "the +1 takes Juliet's buffs off"
                );
                must(romeo.drain());
                for (who, a) in [("Romeo", &mut romeo), ("Juliet", &mut juliet)] {
                    wears(a, &buff_ids, &want, &format!("{who}, after the +1"));
                }
                checks += 2;
            }
        }
    }
    assert_ne!(
        set_of(6),
        set_of(11),
        "the set changes between 6 and 11 (old buffs taken off)"
    );
    let want = set_of(top);

    // 8. the level rewards (levels 2..21) by mail: rows of the member's sex or both, with count, flags and the
    //    keep time in minutes (levels 17-21 have one)
    let mut sexed = 0;
    for (who, a) in [("Romeo", &mut romeo), ("Juliet", &mut juliet)] {
        let m = a.log.len();
        must(a.send(pb::client_envelope::Msg::QueryMailBoxReq(
            pb::QueryMailBoxReq {},
        )));
        must(a.wait_ticks(5));
        let mut got: Vec<(u32, u32, u32, u32)> = a.log[m..]
            .iter()
            .filter_map(|e| match &e.msg {
                Msg::QueryMailBoxNtf(n) => Some(n.mails.clone()),
                _ => None,
            })
            .flatten()
            .filter_map(|mail| {
                let created = mail.created_at;
                mail.item.map(|it| {
                    // 0 = no keep time, and only that: a set time is at least a minute away. `PostItem` reads the
                    // clock for the mail first, then for the item: the same second or the next
                    let life = if it.keep_time_at == 0 {
                        0
                    } else {
                        let kept = it.keep_time_at - created;
                        assert!(
                            kept >= 60 && kept % 60 <= 1,
                            "{who}: item {} kept {kept} s, not whole minutes from one up",
                            it.item_id
                        );
                        u32::try_from(kept / 60).unwrap()
                    };
                    (it.item_id, it.num as u32, it.flag, life)
                })
            })
            .collect();
        got.sort_unstable();
        let rows: Vec<_> = inc
            .items
            .iter()
            .filter(|(lv, _)| (2..=top).contains(lv))
            .flat_map(|(_, rows)| rows.clone())
            .collect();
        sexed += rows.iter().filter(|r| r.1 != 2).count();
        let mut want: Vec<(u32, u32, u32, u32)> = rows
            .iter()
            .filter(|r| r.1 == 2 || (r.1 == 0) == (who == "Romeo"))
            .map(|r| (a.define(&r.0).unwrap(), r.4, r.2, r.3))
            .collect();
        want.sort_unstable();
        assert!(
            want.iter().any(|r| r.3 == 0) && want.iter().any(|r| r.3 > 0),
            "couple.inc has items with and without a keep time: {want:?}"
        );
        assert_eq!(
            got, want,
            "{who}'s couple-level mails (item, count, flags, keep minutes)"
        );
        checks += 1;
    }
    assert!(
        sexed > 0,
        "couple.inc has rows for one sex up to level {top}"
    );

    // 9. the partner offline: the buffs go; back online (a re-join): CoupleNtf, the buffs come back
    must(juliet.leave());
    must(romeo.wait_ticks(20));
    assert!(
        couple_buffs(&mut romeo, &buff_ids).is_empty(),
        "no buff with the partner offline"
    );
    let mut juliet = must(Actor::spawn_as(&server, "Juliet", 1));
    let ntf = juliet.log.iter().find_map(|e| match &e.msg {
        Msg::CoupleNtf(n) => n.couple,
        _ => None,
    });
    let ntf = ntf.expect("CoupleNtf in the join");
    assert_eq!(ntf.experience, exp, "the couple's EXP kept");
    must(romeo.wait_ticks(20));
    assert_eq!(
        couple_buffs(&mut romeo, &buff_ids),
        want,
        "the buffs back with the partner"
    );
    checks += 3;

    // 10. decouple: both told, the buffs go; a second decouple: E05
    let mj = juliet.log.len();
    let mr = send(
        &mut romeo,
        pb::client_envelope::Msg::Decouple(pb::Decouple {}),
        &mut [&mut juliet],
    );
    let told = |a: &Actor<'_>, m: usize| {
        a.log[m..]
            .iter()
            .any(|e| matches!(e.msg, Msg::DecoupleResult(_)))
    };
    assert!(
        told(&romeo, mr) && told(&juliet, mj),
        "DecoupleResult to both"
    );
    let m = send(
        &mut juliet,
        pb::client_envelope::Msg::Decouple(pb::Decouple {}),
        &mut [],
    );
    assert!(got(&juliet, m, e05, None), "E05: not a couple");
    must(romeo.wait_ticks(20));
    assert!(
        couple_buffs(&mut romeo, &buff_ids).is_empty(),
        "no buff after decoupling"
    );
    checks += 3;
    assert_eq!(checks, 53, "checks made");
}

/// Which member asks for the couple's EXP (`User.cpp:3771`: `m_idPlayer > pPartner->m_idPlayer`). Each member counts
/// its own passes from its join (`m_cbProcessCouple`, 0 in the constructor), so the tick of a +1 names the member that
/// asked: it comes in that member's 61st, 122nd ... pass. Two couples with the other roles reversed, so that a rule by
/// sex, by who proposed or by who joined last names the wrong member in one of them:
/// - Romeo has the higher id: the man, accepts, joined first (Juliet joins again later);
/// - Beatrice has the higher id: the woman, proposes, joined last.
#[test]
fn the_higher_id_asks_for_the_exp() {
    let Some(server) = common::start_with(&[("gameplay.couple_rate", toml::Value::Integer(1))])
    else {
        return;
    };
    let marry = |proposer: &mut Actor<'_>, target: &mut Actor<'_>| {
        send(proposer, propose(&target.name), &mut [&mut *target]);
        let m = send(
            target,
            pb::client_envelope::Msg::CoupleReq(pb::CoupleReq {}),
            &mut [&mut *proposer],
        );
        assert!(
            target.log[m..]
                .iter()
                .any(|e| matches!(e.msg, Msg::CoupleResult(_))),
            "setup: {} and {} are a couple",
            proposer.name,
            target.name
        );
    };
    let mut juliet = must(Actor::spawn_as(&server, "Juliet", 1));
    let mut romeo = must(Actor::spawn(&server, "Romeo"));
    let mut benedick = must(Actor::spawn(&server, "Benedick"));
    marry(&mut juliet, &mut romeo);

    // the counts of Juliet (from 0 again) and Beatrice start half a period after those of Romeo and Benedick
    must(juliet.leave());
    let half = joined(&romeo) + u64::from(TICK_PASSES) / 2;
    must(romeo.wait_ticks(u32::try_from(half.saturating_sub(romeo.now())).unwrap()));
    let mut juliet = must(Actor::spawn_as(&server, "Juliet", 1));
    assert!(juliet.rejoined, "setup: the same Juliet");
    let mut beatrice = must(Actor::spawn_as(&server, "Beatrice", 1));
    must(benedick.drain());
    marry(&mut beatrice, &mut benedick);
    must(romeo.drain());

    // (the higher id, the lower id)
    let mut couples = [(&mut romeo, &mut juliet), (&mut beatrice, &mut benedick)];
    let period = u64::from(TICK_PASSES);
    for (high, low) in &couples {
        assert!(
            high.character.0 > low.character.0,
            "setup: {} has the higher id",
            high.name
        );
        let apart = joined(high).abs_diff(joined(low)) % period;
        assert!(
            (4 * PASS..period - 4 * PASS).contains(&apart),
            "setup: the counts of {} and {} are {apart} ticks apart, too close to tell",
            high.name,
            low.name
        );
    }

    let mut at: [Vec<u64>; 2] = Default::default();
    for _ in 0..2 * TICK_PASSES / 160 + 1 {
        let marks = [couples[0].0.log.len(), couples[1].0.log.len()];
        must(couples[0].0.fast_forward(160));
        for (k, (high, low)) in couples.iter_mut().enumerate() {
            must(high.drain());
            must(low.drain());
            at[k].extend(high.log[marks[k]..].iter().filter_map(|e| match &e.msg {
                Msg::AddCoupleExperience(_) => Some(e.tick),
                _ => None,
            }));
        }
    }
    for ((high, low), at) in couples.iter().zip(&at) {
        let (jh, jl) = (joined(high), joined(low));
        eprintln!(
            "joined: {} {jh}, {} {jl}; couple EXP at {at:?}",
            high.name, low.name
        );
        assert!(at.len() >= 2, "two couple EXP in two periods: {at:?}");
        for t in at {
            // one pass per 16 ticks, the first within 16 ticks of the join
            let (h, l) = ((t - jh).div_ceil(PASS), (t - jl).div_ceil(PASS));
            assert_eq!(
                h % 61,
                0,
                "the +1 of tick {t} comes in a 61st pass of {}, the higher id (pass {h}; pass {l} of {})",
                high.name,
                low.name
            );
        }
    }
}
