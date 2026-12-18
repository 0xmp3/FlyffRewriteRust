//! Death and revival (test coverage plan, item 15): the EXP a death costs by level and the three ways back, against
//! retail V15's C++ (VS19 `Source`), never upstream's port.
//!
//! Retail:
//! - **Lodestar** (`WORLDSERVER/DPSrvr.cpp` `OnRevivalLodestar`): `float fRate = pUser->SubDieDecExp();` then
//!   (`__S_9_ADD`) `fRate = 0.2f;` and `SetPointParam( DST_HP, (int)(pUser->GetMaxHitPoint() * fRate) )`, and MP / FP
//!   SET to `(int)(max * fRate)` (`//if( pUser->GetManaPoint() < nVal )` commented out: lowered too).
//!   `CreateExpBox` returns NULL (`__VER >= 9`).
//! - **`SubDieDecExp`** (`_Common/Mover.cpp:7157`): `GetDieDecExp` reads `DiePenalty.inc` `DECEXP_PENALTY` (the
//!   first row whose level is >= the player's; value / 10000), then `bLvDown = FALSE; // 사망 시 경험치 하락으로 인한 레벨
//!   하락 막기`, `GetDieDecExpRate` (`dwDestParam != 0`: `fDecExp = fDecExp - (fDecExp * (100 - dwDestParam) /
//!   100)`), and `DecExperiencePercent` (`MoverParam.cpp:1536`): `nDecExp = (EXPINTEGER)(nExp1[level+1] *
//!   fPercent)` (an int64 times a float: float), `m_nExp1 -= nDecExp`, below 0 -> 0 (no level down).
//! - **Resurrection scroll** (`OnRevival`): with `II_SYS_SYS_SCR_RESURRECTION` in the bag, a non-chaotic player loses
//!   NO EXP (`SubDieDecExp` only `if( pUser->IsChaotic() )`); `fRate = 0.2f`; HP set to `(int)(max * 0.2)`, MP and
//!   FP raised to `(int)(max * 0.2)` only if lower; the scroll is used up (`RemoveItem( .., 1 )`).
//! - **Resurrection skill** (`OnResurrectionOK`): `ApplyParam` of the caster's skill, then `if(
//!   pData->pAddSkillProp->dwDestParam2 == DST_RECOVERY_EXP ) pUser->SubDieDecExp(TRUE, nAdjParamVal2)`: the loss is
//!   `nAdjParamVal2` % of the lodestar's (`propSkillAdd.csv` `SI_ASS_HEAL_RESURRECTION`: 100 at level 1 ... 60 at 20).
//! - **Dungeons:** no penalty of their own in V15's C++ (`OnRevivalLodestar` only special-cases the guild war and
//!   1:1 guild combat worlds, full HP); not tested here.
//!
//! `DiePenalty.inc` and `propSkillAdd.csv` are read from the Resource by this test, not from the server's tables.
//! EXP is put in the bar by real kills of `MI_SKELWOLF` (level 121: no level-gap cut); a second server with
//! `rates.monster_exp` 100 does it for the high levels (the rate multiplies after the per-kill cap). Stand-ins:
//! `/lv`, `/ok`, `/kill <self>` (the death), `/ci` (scroll, cheer stick), `/skilllevelAll` (the Assist).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^death_revival::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, items, stats};
use ours_testkit::TestServer;

/// The monster killed to put EXP in the bar.
const EXP_MONSTER: &str = "MI_SKELWOLF";

/// Coverage, pinned: lodestar deaths at rate 1 and at rate 100 (one band each), the clamp case included.
const LODESTAR_LOW: usize = 8;
const LODESTAR_HIGH: usize = 5;

/// A Resource file as text (EUC-KR / ASCII here: the rows read are ASCII), `/* */` comments removed.
fn resource_text(file: &str) -> String {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join(file)).unwrap();
    let s = String::from_utf8_lossy(&b).into_owned();
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = rest[i..].find("*/").map_or("", |j| &rest[i + j + 2..]);
    }
    out.push_str(rest);
    out
}

/// `DiePenalty.inc`'s block `name`: `(level, value)` rows.
fn penalty_block(name: &str) -> Vec<(u32, i64)> {
    let text = resource_text("DiePenalty.inc");
    // the file first shows each block as a usage sample ("사용법" / "예)" lines): the real one is the last
    let start = text
        .rfind(&format!("\n{name}"))
        .unwrap_or_else(|| panic!("no {name}"));
    let body = &text[start..];
    let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
    body.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w.first() == Some(&"ADDPENALTY"))
                .then(|| (w[1].parse().unwrap(), w[2].parse().unwrap()))
        })
        .collect()
}

/// `GetDieDecExp`'s lookup: the first row whose level is >= `level`, else the last; value / 10000 as a float.
fn dec_exp_rate(level: u32) -> f32 {
    let rows = penalty_block("DECEXP_PENALTY");
    let v = rows
        .iter()
        .find(|(l, _)| level <= *l)
        .or(rows.last())
        .unwrap()
        .1;
    v as f32 / 10000.0
}

/// `nExp1` of `expTable.inc`'s `expCharacter` row `level` (rows `EXP PXP GP LimEXP // level`), read here, not from
/// the server's loaded table (review of item 15).
fn exp1_of(level: u32) -> i64 {
    let text = resource_text("expTable.inc");
    let start = text.find("expCharacter").expect("no expCharacter");
    let body = &text[start..];
    let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
    body.lines()
        .find_map(|l| {
            let (vals, lv) = l.split_once("//")?;
            let lv: u32 = lv.split_whitespace().next()?.parse().ok()?;
            let first: i64 = vals.split_whitespace().next()?.parse().ok()?;
            (lv == level).then_some(first)
        })
        .unwrap_or_else(|| panic!("no expCharacter row {level}"))
}

/// `DecExperiencePercent`: `(EXPINTEGER)(nExp1[level+1] * fPercent)`.
fn dec_exp(_a: &Actor<'_>, level: u32, percent: f32) -> i64 {
    let need = exp1_of(level + 1);
    ((need as f32) * percent) as i64
}

/// Kills `EXP_MONSTER` until the bar holds at least `want` (or `max` kills); returns the kills.
fn charge(a: &mut Actor<'_>, want: i64, max: u32) -> u32 {
    let mut n = 0;
    while n < max && stats::progress(a).exp < want {
        must(combat::hunt(a, EXP_MONSTER, 1));
        n += 1;
    }
    n
}

/// What a revival is checked against: the state just before the death.
struct Before {
    level: u32,
    exp: i64,
    mp: u32,
    fp: u32,
}

fn before(a: &mut Actor<'_>) -> Before {
    let d = must(a.detail());
    let p = stats::progress(a);
    Before {
        level: p.level,
        exp: p.exp,
        mp: d.mp,
        fp: d.fp,
    }
}

/// Dies, then settles a few ticks so the death's messages are in.
fn die(a: &mut Actor<'_>) {
    must(combat::die(a));
    assert_eq!(must(a.detail()).hp, 0, "not dead after /kill");
}

/// After a revival: the EXP lost, HP / MP / FP; returns a line for the report.
fn check_after(a: &mut Actor<'_>, what: &str, b: &Before, lost: i64, raise_mp_fp: bool) -> String {
    must(a.wait_ticks(5));
    let d = must(a.detail());
    let p = stats::progress(a);
    let want_exp = (b.exp - lost).max(0);
    let hp = (d.hp_max as f32 * 0.2) as u32;
    let (mp20, fp20) = (
        (d.mp_max as f32 * 0.2) as u32,
        (d.fp_max as f32 * 0.2) as u32,
    );
    // the scroll raises MP / FP to 20 % only if lower; the lodestar SETS them (its `if` is commented out)
    let (mp, fp) = if raise_mp_fp {
        (b.mp.max(mp20), b.fp.max(fp20))
    } else {
        (mp20, fp20)
    };
    let line = format!(
        "{what} at level {}: EXP {} -> {} (retail {want_exp}, lost {lost}), HP {} / {} (retail {hp}), MP {} (retail {mp}), FP {} (retail {fp})",
        b.level, b.exp, p.exp, d.hp, d.hp_max, d.mp, d.fp
    );
    eprintln!("{line}");
    assert_eq!(
        p.level, b.level,
        "{line}: the level changed (retail never levels down on death)"
    );
    assert_eq!(p.exp, want_exp, "{line}: EXP");
    assert_eq!(d.hp, hp, "{line}: HP");
    assert_eq!((d.mp, d.fp), (mp, fp), "{line}: MP / FP");
    line
}

/// One lodestar death at `lv_line` (a `/lv` line giving `level`), with `kills` at most to charge the bar to 1.3x
/// the loss (`clamp`: one kill only, so the bar holds less than the loss and ends at 0).
fn lodestar_case(
    server: &TestServer,
    name: &str,
    lv_line: &str,
    level: u32,
    clamp: bool,
) -> String {
    let mut a = must(Actor::spawn(server, name));
    must(gm::line(&mut a, lv_line));
    assert_eq!(stats::progress(&a).level, level, "{lv_line}");
    must(gm::line(&mut a, "/ok"));
    let rate = dec_exp_rate(level);
    let lost = dec_exp(&a, level, rate);
    let kills = if clamp {
        charge(&mut a, 1, 1)
    } else {
        charge(&mut a, lost + lost / 3 + 1, 60)
    };
    let b = before(&mut a);
    assert_eq!(b.level, level, "{name}: the charge levelled up");
    if clamp {
        assert!(
            b.exp > 0 && b.exp < lost,
            "{name}: the clamp case needs 0 < {} < {lost}",
            b.exp
        );
    } else if lost > 0 {
        assert!(
            b.exp > lost,
            "{name}: {kills} kills left {} in the bar, the loss is {lost}",
            b.exp
        );
    }
    die(&mut a);
    must(combat::revive_lodestar(&mut a));
    format!(
        "{} ({kills} kills; DECEXP {rate})",
        check_after(&mut a, "lodestar", &b, lost, false)
    )
}

#[test]
fn lodestar_penalty_by_level() {
    let Some(server) = common::start() else {
        return;
    };
    // (/lv line, level, clamp): every DECEXP band reachable at rate 1 (<= 20 is 0 %)
    let cases = [
        ("/lv vagrant 10", 10, false),
        ("/lv mercenary 20", 20, false),
        ("/lv mercenary 25", 25, false),
        ("/lv mercenary 29", 29, false),
        ("/lv mercenary 45", 45, false),
        ("/lv mercenary 59", 59, false),
        ("/lv knight 65", 65, false),
        ("/lv knight 115", 115, true),
    ];
    assert_eq!(cases.len(), LODESTAR_LOW);
    for (i, (line, lv, clamp)) in cases.iter().enumerate() {
        lodestar_case(&server, &format!("DieLo{i}"), line, *lv, *clamp);
    }
}

#[test]
fn lodestar_penalty_high_levels() {
    let Some(server) = common::start_with(&[("rates.monster_exp", toml::Value::Float(100.0))])
    else {
        return;
    };
    let cases = [
        ("/lv knight 89", 89),
        ("/lv knight 95", 95),
        ("/lv knight 105", 105),
        ("/lv knight 115", 115),
        ("/lv knight 125 2", 125),
    ];
    assert_eq!(cases.len(), LODESTAR_HIGH);
    for (i, (line, lv)) in cases.iter().enumerate() {
        lodestar_case(&server, &format!("DieHi{i}"), line, *lv, false);
    }
}

#[test]
fn scroll_and_resurrection_skill() {
    let Some(server) = common::start() else {
        return;
    };
    let level = 45;
    let rate = dec_exp_rate(level);

    // the scroll: no EXP lost, HP 20 %, MP / FP raised to 20 % only if lower, the scroll used up
    let mut a = must(Actor::spawn(&server, "DieScroll"));
    must(gm::line(&mut a, "/lv mercenary 45"));
    must(gm::line(&mut a, "/ok"));
    let lost = dec_exp(&a, level, rate);
    charge(&mut a, lost + lost / 3 + 1, 60);
    must(gm::line(&mut a, "/ci II_SYS_SYS_SCR_RESURRECTION 2"));
    must(a.wait_ticks(2));
    let scroll = must(a.define("II_SYS_SYS_SCR_RESURRECTION"));
    let count = |a: &Actor<'_>| -> i64 {
        items::held(a)
            .iter()
            .filter(|h| h.item_id == scroll)
            .map(|h| i64::from(h.num))
            .sum()
    };
    assert_eq!(count(&a), 2, "the scrolls were not created");
    let b = before(&mut a);
    die(&mut a);
    must(combat::revive_scroll(&mut a));
    check_after(&mut a, "scroll", &b, 0, true);
    assert_eq!(
        count(&a),
        1,
        "the scroll was not used up (retail RemoveItem 1)"
    );
    // without a scroll the request does nothing (retail: `Error( .. Not Inventory RevivalItem )`)
    let mut c = must(Actor::spawn(&server, "DieNoScroll"));
    die(&mut c);
    assert!(
        combat::revive_scroll(&mut c).is_err(),
        "revived without a scroll"
    );

    // the resurrection skill at its max level: the loss is nAdjParamVal2 % of the lodestar's
    let mut v = must(Actor::spawn(&server, "DieRes"));
    must(gm::line(&mut v, "/lv mercenary 45"));
    must(gm::line(&mut v, "/ok"));
    charge(&mut v, lost + lost / 3 + 1, 60);
    let mut h = must(Actor::spawn(&server, "DieHealer"));
    must(gm::line(&mut h, "/lv assist 60"));
    must(gm::line(&mut h, "/ci II_WEA_CHEE_PLIM 1"));
    must(h.wait_ticks(2));
    let stick = must(h.define("II_WEA_CHEE_PLIM"));
    let held = items::held(&h)
        .into_iter()
        .find(|x| x.item_id == stick)
        .unwrap();
    must(items::equip(&mut h, held.obj_id));
    must(gm::line(&mut h, "/skilllevelAll"));
    let res = must(h.define("SI_ASS_HEAL_RESURRECTION"));
    let lv = must(h.detail())
        .skills
        .iter()
        .find(|s| s.skill == res)
        .map(|s| s.level)
        .expect("the Assist has no Resurrection");
    // `propSkillAdd.csv` row of that level: dwDestParam2, nAdjParamVal2 (columns 14 and 16)
    let text = resource_text("propSkillAdd.csv");
    let row: Vec<String> = text
        .lines()
        .map(|l| {
            l.split(',')
                .map(str::trim)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .find(|c| c.len() > 16 && c[1] == "SI_ASS_HEAL_RESURRECTION" && c[2] == lv.to_string())
        .unwrap_or_else(|| panic!("no propSkillAdd row for Resurrection level {lv}"));
    assert_eq!(row[13], "DST_RECOVERY_EXP");
    let val: f32 = row[15].parse().unwrap();
    // `GetDieDecExpRate`: `fDecExp = fDecExp - (fDecExp * ((100 - dwDestParam) / 100))`
    let add = (100.0 - val) / 100.0;
    let res_rate = rate - (rate * add);
    let res_lost = dec_exp(&v, level, res_rate);
    let b = before(&mut v);
    assert!(b.exp > res_lost && res_lost > 0, "{} / {res_lost}", b.exp);
    die(&mut v);
    let mark = v.log.len();
    let target = v.obj_id;
    must(combat::cast(&mut h, res, target, 60));
    must(v.drain());
    must(combat::accept_resurrection(&mut v, mark));
    // the HP is the skill's `ApplyParam`, not checked here: only EXP (and alive)
    must(v.wait_ticks(5));
    let d = must(v.detail());
    let p = stats::progress(&v);
    eprintln!(
        "resurrection level {lv} (val {val}): EXP {} -> {} (retail {}, lost {res_lost} of the lodestar's {lost}), HP {}",
        b.exp,
        p.exp,
        b.exp - res_lost,
        d.hp
    );
    assert!(d.hp > 0, "not alive after the resurrection");
    assert_eq!(p.level, b.level);
    assert_eq!(p.exp, b.exp - res_lost, "resurrection EXP");
}
