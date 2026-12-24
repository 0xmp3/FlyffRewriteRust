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
//!   `AddBuff` (`buff.cpp:720`) sends `AddSetSkillState` with the NEW level and time in every one of these cases, the
//!   ignored one too: that message proves the cast reached the buff manager.
//! - A buff ends on the buff pass once `tmCurrent - GetInst() >= GetTotal()` (`IBuff::Timeover`).
//!
//! The buff: the Mercenary's Blazing Sword on itself (the starter sword is worn), `dwSkillTime` read from
//! `propSkillAdd.csv` by the test (column 32). Time moves by `Actor::skip` (both clocks jump; a buff is a deadline).
//!
//! `max( tmTotal, GetRemain() )` against "the new time": the time left must be LONGER than the new one, at the same
//! level. **No item buff can show it** (#119 asked for one): `ApplySkill` (`Ctrl.cpp`) gives an item buff its own
//! `dwSkillTime` every time, so what is left is never more; the three ids that add up (`CBuffItem::AddTotal`) ask for
//! `tmTotal + GetRemain()`, never less than what is left. A player meets it with an NPC's buff: `MaFl_Helper_ver12`
//! gives Haste 7 for an hour (`SetBuffSkill`, `OnNPCBuff` puts its time in `dwSkillTime`), and an Assist who then
//! casts the own Haste 7 (about five minutes) on itself keeps the hour.
//!
//! Not covered (#119's later points): the exact moment of the end (`>=`; the window here is 30 s); item buffs and the
//! ids whose time adds up (`CBuffItem::AddTotal`); the 28-buff cap and which buff goes (`GetFirstBS`); debuffs;
//! `CBuffItem2`'s absolute expiry; `IsInvalid` (buffs tied to a weapon type); saving and loading (`Serialize`'s time
//! left, the load cap of 60 minutes, a re-join keeping the timer; `persistence.rs` has one buff); learning the skill as
//! a player does (`/lv`, `/skilllevelAll`, `/skilllevel` stand in).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^buff_rules::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb;
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, items, travel};

/// Ticks per second.
const TPS: u64 = 15;
/// `BUFF_SKILL` in the legacy buff key `(kind << 16) | id`.
const BUFF_SKILL: u32 = 1;

/// `dwSkillTime` of `skill` at `level`, from `propSkillAdd.csv` (column 32).
fn skill_time_of(skill: &str, level: u32) -> i64 {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("propSkillAdd.csv")).unwrap();
    String::from_utf8_lossy(&b)
        .lines()
        .map(|l| l.split(',').map(str::trim).collect::<Vec<_>>())
        .find(|c| c.len() > 32 && c[1] == skill && c[2] == level.to_string())
        .map(|c| c[31].parse().unwrap())
        .unwrap_or_else(|| panic!("no {skill} row {level}"))
}

/// `(level, ms)` of `skill` in `npc`'s block of `character.inc` (UTF-16): `SetBuffSkill( skill, level, min level, max
/// level, ms )`.
fn npc_buff_row(npc: &str, skill: &str) -> (u32, i64) {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("character.inc")).unwrap();
    assert!(b.starts_with(&[0xff, 0xfe]), "character.inc is not UTF-16");
    let u: Vec<u16> = b[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&u)
        .lines()
        .map(str::trim)
        .skip_while(|l| *l != npc)
        .find_map(|l| {
            let args = l.strip_prefix("SetBuffSkill(")?.split(')').next()?;
            let c: Vec<&str> = args.split(',').map(str::trim).collect();
            (c[0] == skill).then(|| (c[1].parse().unwrap(), c[4].parse().unwrap()))
        })
        .unwrap_or_else(|| panic!("{npc} gives no {skill}"))
}

/// Blazing Sword's `dwSkillTime` at `level`.
fn skill_time(level: u32) -> i64 {
    skill_time_of("SI_MER_SUP_BLAZINGSWORD", level)
}

/// The `SetSkillState`s for the actor's own buff `skill` since `mark`, as `(level, total ms)`.
fn told(a: &Actor<'_>, mark: usize, skill: u32) -> Vec<(u32, i64)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            pb::server_msg::Msg::SetSkillState(s)
                if s.target == a.obj_id && s.buff_type == BUFF_SKILL && s.buff_id == skill =>
            {
                Some((s.level as u32, i64::from(s.total_ms)))
            }
            _ => None,
        })
        .collect()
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
    let mark = a.log.len();
    let c3 = cast_at(&mut a, skill, 3);
    let (lv, left) = buff(&mut a, key).unwrap();
    assert_eq!(
        told(&a, mark, skill),
        [(3, t3)],
        "the level-3 cast did not reach the buff manager (retail sends its level and time)"
    );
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

/// `max( tmTotal, GetRemain() )`: a shorter buff of the same level does not cut the longer one (see the header).
#[test]
fn a_shorter_recast_keeps_the_longer_time() {
    const NPC: &str = "MaFl_Helper_ver12";
    const HASTE: &str = "SI_ASS_CHEER_HASTE";
    let Some(server) = common::start() else {
        return;
    };
    let (npc_level, npc_ms) = npc_buff_row(NPC, HASTE);
    let mut a = must(Actor::spawn(&server, "BuffLonger"));
    must(gm::line(&mut a, "/lv assist 60"));
    must(gm::line(&mut a, "/skilllevelAll"));
    must(gm::line(&mut a, "/ci II_WEA_CHEE_PLIM 1"));
    let stick = must(items::find(&a, "II_WEA_CHEE_PLIM", Some(false)));
    must(items::equip(&mut a, stick.obj_id));
    let skill = must(a.define(HASTE));
    let key = (BUFF_SKILL << 16) | skill;

    must(travel::to_npc(&mut a, NPC));
    must(a.send(pb::client_envelope::Msg::NpcBuff(pb::NpcBuff {
        character_key: NPC.to_owned(),
    })));
    must(a.wait_ticks(4));
    let (lv, before) = buff(&mut a, key).expect("no Haste from the NPC");
    assert_eq!(lv, npc_level);
    assert!(
        before <= npc_ms && before > npc_ms - 2_000,
        "the NPC's Haste: {before} ms, retail {npc_ms}"
    );

    // the own Haste at the same level: the cast arrives with its own, much shorter time
    let mark = a.log.len();
    let c = cast_at(&mut a, skill, npc_level);
    let (lv, left) = buff(&mut a, key).unwrap();
    let own = told(&a, mark, skill);
    assert_eq!(own.len(), 1, "one Haste cast: {own:?}");
    let base = skill_time_of(HASTE, npc_level);
    assert_eq!(own[0].0, npc_level);
    assert!(
        own[0].1 >= base && own[0].1 < before / 2,
        "the cast's time {} ms is not the skill's ({base} and the INT bonus) or not shorter than {before}",
        own[0].1
    );
    assert_eq!(lv, npc_level);
    assert!(
        left <= before && left >= before - ran(&a, c) - 1_500,
        "the shorter cast changed the time: {before} -> {left} ms (retail: max( tmTotal, GetRemain() ))"
    );
    eprintln!(
        "NPC's Haste {before} ms, own cast {} ms -> {left} ms",
        own[0].1
    );
}

/// The `SetSkillState`s and `RemoveSkillInfluence`s of `subject`'s buff `skill` that `viewer` was told since `mark`.
fn seen(viewer: &Actor<'_>, mark: usize, subject: u32, skill: u32) -> (usize, usize) {
    let of = |f: &dyn Fn(u32, &pb::server_msg::Msg) -> bool| {
        let all = viewer.log[mark..].iter();
        all.filter(|e| f(e.obj_id, &e.msg)).count()
    };
    let on = of(&|_, m| {
        matches!(m, pb::server_msg::Msg::SetSkillState(s)
            if s.target == subject && s.buff_type == BUFF_SKILL && s.buff_id == skill)
    });
    let off = of(&|id, m| {
        id == subject
            && matches!(m, pb::server_msg::Msg::RemoveSkillInfluence(s)
                if s.buff_type == BUFF_SKILL && s.buff_id == skill)
    });
    (on, off)
}

/// The time left of `subject`'s buff `skill` as `viewer` was told it at first sight (`SpawnPlayer`).
fn at_sight(viewer: &Actor<'_>, subject: u32, skill: u32) -> Option<u32> {
    let buffs = viewer.log.iter().find_map(|e| match &e.msg {
        pb::server_msg::Msg::SpawnPlayer(s) if e.obj_id == subject => Some(&s.buffs),
        _ => None,
    });
    let buffs = buffs.expect("the player never came into view");
    let mut buffs = buffs.iter();
    buffs
        .find(|b| b.r#type == BUFF_SKILL && b.id == skill)
        .map(|b| b.remain_ms)
}

/// Another player is told of a buff when it is cast and when it ends (`CUserMng::AddSetSkillState`,
/// `AddRemoveSkillInfluence`: `FOR_VISIBILITYRANGE`), and one who comes later at first sight (`CMover::Serialize`:
/// `m_buffs.Serialize`). Retail's client draws them under the target's gauge (`CWndWorld::RenderMoverBuff`).
#[test]
fn others_are_told_of_a_buff() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "BuffShown"));
    let mut near = must(Actor::spawn(&server, "BuffNear"));
    must(gm::line(&mut a, "/lv mercenary 60"));
    must(gm::line(&mut a, "/skilllevelAll"));
    let skill = must(a.define("SI_MER_SUP_BLAZINGSWORD"));
    let me = a.obj_id;
    must(near.drain());
    assert_eq!(at_sight(&near, me, skill), None, "a buff before the cast");
    let mark = near.log.len();
    cast_at(&mut a, skill, 5);
    must(near.wait_ticks(2));
    assert_eq!(seen(&near, mark, me, skill), (1, 0), "after the cast");

    let mut late = must(Actor::spawn(&server, "BuffLate"));
    must(late.wait_ticks(5));
    let left = at_sight(&late, me, skill).expect("no buff at first sight");
    let full = skill_time(5);
    assert!(
        i64::from(left) <= full + 500 && i64::from(left) > full - 30_000,
        "{left} ms at first sight, retail {full}"
    );

    let mark = near.log.len();
    must(a.skip(u64::from(left) * TPS / 1000 + TPS));
    must(near.wait_ticks(2 * TPS as u32));
    assert_eq!(seen(&near, mark, me, skill), (0, 1), "after its end");
}
