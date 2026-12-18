//! Buffs and timers (test coverage plan, item 18): the same buff cast again, at the same, a lower and a higher
//! level, and its time across time skips, against retail V15's C++ (VS19 `Source`). Every skill's own buff time and
//! end is the skill sweep's (item 7); this is the overwrite rule.
//!
//! Retail `CBuffMgr::Overwrite` (`_Common/buff.cpp:659`), for a buff of the same type and id:
//! - `if( pOld->GetLevel() == pBuff->GetLevel() ) pOld->AddTotal( pBuff->GetTotal() )`: `IBuff::AddTotal` ->
//!   `SetTotal`: `m_tmTotal = max( tmTotal, GetRemain() )` and `SetInst( ::timeGetTime() )`: the time left becomes
//!   the full time again (never less than what was left);
//! - `else if( pOld->GetLevel() < pBuff->GetLevel() ) RemoveBuff( pOld, FALSE )`: the new one replaces it;
//! - `else // if( pOld->GetLevel() > pBuff->GetLevel() ) // ignore`: the lower cast changes nothing on the server.
//! - A buff ends on the buff pass once `tmCurrent - GetInst() >= GetTotal()` (`IBuff::Timeover`).
//!
//! The buff: the Mercenary's Blazing Sword on itself (the starter sword is worn), `dwSkillTime` read from
//! `propSkillAdd.csv` by the test (column 32). Time moves by `Actor::skip` (both clocks jump; a buff is a deadline).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^buff_rules::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use ours_actor::Actor;
use ours_actor::systems::{combat, gm};

/// Ticks per second.
const TPS: u64 = 15;
/// `BUFF_SKILL` in the legacy buff key `(kind << 16) | id`.
const BUFF_SKILL: u32 = 1;

/// `dwSkillTime` of Blazing Sword at `level`, from `propSkillAdd.csv` (column 32).
fn skill_time(level: u32) -> i64 {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("propSkillAdd.csv")).unwrap();
    String::from_utf8_lossy(&b)
        .lines()
        .map(|l| l.split(',').map(str::trim).collect::<Vec<_>>())
        .find(|c| c.len() > 32 && c[1] == "SI_MER_SUP_BLAZINGSWORD" && c[2] == level.to_string())
        .map(|c| c[31].parse().unwrap())
        .unwrap_or_else(|| panic!("no Blazing Sword row {level}"))
}

/// The buff's `(level, ms left)`, if any.
fn buff(a: &mut Actor<'_>, key: u32) -> Option<(u32, i64)> {
    must(a.wait_ticks(2));
    must(a.detail())
        .buffs
        .iter()
        .find(|b| b.buff == key)
        .map(|b| (b.level, i64::from(b.remaining_ms)))
}

/// Sets the skill to `level` and casts it on the actor itself; returns the tick of the cast.
fn cast_at(a: &mut Actor<'_>, skill: u32, level: u32) -> u64 {
    must(gm::line(a, &format!("/skilllevel {skill} {level}")));
    let me = a.obj_id;
    let t = a.now();
    let r = must(combat::cast(a, skill, me, 60));
    // `cast` reports a refusal as an outcome: a refused cast would test nothing
    assert!(
        r.settled.done() && r.settled.data["cast_seen"] == true,
        "the level-{level} cast was refused: {}",
        r.to_json()
    );
    t
}

/// The ms that ran since tick `t`.
fn ran(a: &Actor<'_>, t: u64) -> i64 {
    i64::try_from((a.now() - t) * 1000 / TPS).unwrap()
}

#[test]
fn overwrite_by_level_and_time() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "BuffRules"));
    must(gm::line(&mut a, "/lv mercenary 60"));
    // the prerequisites at their maximum (Blazing Sword needs another skill's level: "SkillLevel1" otherwise)
    must(gm::line(&mut a, "/skilllevelAll"));
    let skill = must(a.define("SI_MER_SUP_BLAZINGSWORD"));
    let key = (BUFF_SKILL << 16) | skill;
    let (t3, t5, t8) = (skill_time(3), skill_time(5), skill_time(8));
    assert!(t3 < t5 && t5 < t8, "{t3} {t5} {t8}");
    // the window a check allows: the ticks since the cast, and half a second over
    let near = |left: i64, full: i64, ran: i64| left <= full + 500 && left >= full - ran - 1_500;

    // 1. level 5: the full time
    let c1 = cast_at(&mut a, skill, 5);
    let (lv, left) = buff(&mut a, key).expect("no buff after the first cast");
    assert_eq!(lv, 5);
    assert!(
        near(left, t5, ran(&a, c1)),
        "level 5: {left} ms, retail {t5}"
    );

    // 2. a minute later the same level again: back to the full time (`max( tmTotal, GetRemain() )`)
    must(a.skip(60 * TPS));
    let (_, mid) = buff(&mut a, key).unwrap();
    assert!(
        mid < t5 - 55_000,
        "the skip did not run the buff: {mid} ms left"
    );
    let c2 = cast_at(&mut a, skill, 5);
    let (lv, left) = buff(&mut a, key).unwrap();
    assert_eq!(lv, 5);
    assert!(
        near(left, t5, ran(&a, c2)),
        "the same level again: {left} ms, retail {t5} (was {mid})"
    );

    // 3. a lower level: ignored, the level-5 buff runs on
    must(a.skip(30 * TPS));
    let (_, before) = buff(&mut a, key).unwrap();
    let c3 = cast_at(&mut a, skill, 3);
    let (lv, left) = buff(&mut a, key).unwrap();
    assert_eq!(lv, 5, "a lower level replaced the buff");
    assert!(
        left <= before && left >= before - ran(&a, c3) - 1_500,
        "a lower level changed the time: {before} -> {left} ms (retail: ignored)"
    );

    // 4. a higher level: replaces it with its own full time
    let c4 = cast_at(&mut a, skill, 8);
    let (lv, left) = buff(&mut a, key).unwrap();
    assert_eq!(lv, 8, "a higher level did not replace the buff");
    assert!(
        near(left, t8, ran(&a, c4)),
        "level 8: {left} ms, retail {t8}"
    );

    // 5. still there 30 s before its end (not dropped early), then past its time it ends (on the buff pass)
    let early = u64::try_from(left - 30_000).unwrap();
    must(a.skip(early * TPS / 1000));
    let (lv, near_end) =
        buff(&mut a, key).expect("the buff ended early (retail: Timeover is now - inst >= total)");
    assert_eq!(lv, 8);
    assert!(
        (25_000..=31_000).contains(&near_end),
        "30 s before the end: {near_end} ms left"
    );
    must(a.skip(u64::try_from(near_end).unwrap() * TPS / 1000 + TPS));
    must(a.wait_ticks(2 * TPS as u32));
    assert!(buff(&mut a, key).is_none(), "the buff outlived its time");
    eprintln!("Blazing Sword times: level 3 {t3}, 5 {t5}, 8 {t8} ms; every overwrite as retail");
}
