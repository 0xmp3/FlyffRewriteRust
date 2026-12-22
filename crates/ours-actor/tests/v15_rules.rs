//! V15's smaller rules (test coverage plan, item 31), against retail V15's C++ (VS19 `Source`): the restate
//! scrolls, the hero's level 129, and equipment binding.
//!
//! - **Restate** (`_Common/MoverSkill.cpp` ~1892, `_Common/Mover.cpp` `ReState` ~1952 / `ReStateOne` ~1988):
//!   `II_CHR_SYS_SCR_RESTATE` puts STR / STA / DEX / INT back to 15 and rebuilds the points:
//!   `for( i = 1; i < nLevelFor; i++ ) { m_nRemainGP += m_aExpCharacter[ i + 1 ].dwLPPoint; if( ( IsMaster() ||
//!   IsHero() ) && i > 59 ) m_nRemainGP++; if( IsHero() && i == MAX_LEVEL ) m_nRemainGP += 12; }`, then HP / MP / FP
//!   to their maxima; at 15 / 15 / 15 / 15 it is refused (`TID_GAME_DONOTUSE_RESTATE`, the scroll kept).
//!   `nLevelFor` is the level, or `m_nDeathLevel` when that is higher (`if( m_nLevel < m_nDeathLevel )`). In V15 no
//!   death takes a level any more (`SubDieDecExp`, `Mover.cpp:7189`: `bLvDown = FALSE`), so only a character saved
//!   with a lost level has a higher one: the test writes it into the saved character (a stand-in).
//!   `II_CHR_SYS_SCR_RESTATE_STR` / `_STA` / `_DEX` / `_INT` (`__S_ADD_RESTATE`, `ReStateOne( 0..3 )`): `nAdd = m_nStr
//!   - 15; m_nStr = 15;` that stat's points back, the other three kept.
//! - **Hero level 129** (`__HERO129_VER15`, `MAX_LEGEND_LEVEL`): `AddExperience` stops a hero at 129, one EXP
//!   short of the next level.
//! - **Equipment binding** (`__EQUIP_BIND`, v14): an item with `IP_FLAG_EQUIP_BIND` (0x04) binds when worn
//!   (`MoverEquip.cpp` ~1778: `pItemElem->SetFlag( CItemElem::binds )`), and a bound item cannot be traded
//!   (`CVTInfo::TradeSetItem2`: `if( IsBinds() ) return TID_GAME_CANNOTTRADE_ITEM`).
//!
//! The level table (`expTable.inc`'s `GP` column) is read by this test.
//!
//! Not covered (the plan's list, other items): wings, the teleporter, ticket worlds, NPC buffs, item transy, vis pets
//! (16), awakening protection (10), the second password (11), the master / hero item level rule (the item sweep, 6).
//! #109's later points: the one-stat scrolls' refusal at 15 (`TID_GAME_DONOTUSE_RESTATE`) and the `_LOW` scrolls; a
//! bound item in the mail, the bank and a stall (#105); the EXP stop of a non-hero and a master at 120, and a hero's
//! level-up from 128 to 129 by EXP.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^v15_rules::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_db::DbConfig;
use flyff_proto::pb;
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, items, stats, trade};
use ours_testkit::TestServer;

/// `expTable.inc` `expCharacter` row `level`: `(EXP, GP)`.
fn exp_row(level: u32) -> (i64, i32) {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("expTable.inc")).unwrap();
    let text = String::from_utf8_lossy(&b);
    let start = text.find("expCharacter").unwrap();
    let body = &text[start..];
    let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
    body.lines()
        .find_map(|l| {
            let (vals, lv) = l.split_once("//")?;
            let lv: u32 = lv.split_whitespace().next()?.parse().ok()?;
            let v: Vec<i64> = vals
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect();
            (lv == level && v.len() >= 3).then(|| (v[0], v[2] as i32))
        })
        .unwrap_or_else(|| panic!("no expCharacter row {level}"))
}

/// `ReState`'s points for `level` (`legend`: master or hero; `hero`).
fn restate_gp(level: u32, legend: bool, hero: bool) -> i32 {
    let mut gp = 0;
    for i in 1..level {
        gp += exp_row(i + 1).1;
        if legend && i > 59 {
            gp += 1;
        }
        if hero && i == 120 {
            gp += 12;
        }
    }
    gp
}

/// Gives one of `item` and uses it; returns the use's `Result` (a refusal is an `Err`).
fn use_new(a: &mut Actor<'_>, item: &str) -> Result<ours_actor::Report, ours_actor::Failure> {
    must(gm::line(a, &format!("/ci {item} 1")));
    must(a.wait_ticks(2));
    let id = must(a.define(item));
    let h = items::held(a)
        .into_iter()
        .find(|h| h.item_id == id)
        .unwrap();
    items::use_item(a, h.obj_id)
}

fn held(a: &Actor<'_>, item: u32) -> i32 {
    items::held(a)
        .iter()
        .filter(|h| h.item_id == item)
        .map(|h| h.num)
        .sum()
}

#[test]
fn restate_scrolls() {
    let Some(server) = common::start() else {
        return;
    };
    // nothing to reset: refused, the scroll kept
    let mut z = must(Actor::spawn(&server, "Restate15"));
    must(gm::line(&mut z, "/lv knight 60"));
    let tid = must(z.define("TID_GAME_DONOTUSE_RESTATE"));
    let e = use_new(&mut z, "II_CHR_SYS_SCR_RESTATE").unwrap_err();
    assert!(e.why.contains(&format!("tid {tid} ")), "{e}");
    assert_eq!(
        held(&z, must(z.define("II_CHR_SYS_SCR_RESTATE"))),
        1,
        "the scroll was used up"
    );

    // a Knight 60, a master 100 (+1 a level above 59, no +12) and a hero 125: all four back to 15, the points
    // rebuilt, the pools full again (FP lowered first by a Blazing Sword: a refill is seen)
    for (name, line, level, legend, hero) in [
        ("RestateKn", "/lv knight 60", 60, false, false),
        ("RestateMa", "/lv knight 100 1", 100, true, false),
        ("RestateHe", "/lv knight 125 2", 125, true, true),
    ] {
        let mut a = must(Actor::spawn(&server, name));
        must(gm::line(&mut a, line));
        must(stats::spend(&mut a, [5, 4, 3, 2]));
        must(gm::line(&mut a, "/skilllevelAll"));
        let blaze = must(a.define("SI_MER_SUP_BLAZINGSWORD"));
        let me = a.obj_id;
        must(combat::cast(&mut a, blaze, me, 60));
        let low = must(a.detail());
        assert!(low.fp < low.fp_max, "{line}: FP not lowered");
        must(use_new(&mut a, "II_CHR_SYS_SCR_RESTATE"));
        must(a.wait_ticks(3));
        let d = must(a.detail());
        let want = restate_gp(level, legend, hero);
        eprintln!(
            "{line}: restate -> stats {:?}, GP {} (retail {want})",
            [d.str, d.sta, d.dex, d.int],
            d.stat_points
        );
        assert_eq!([d.str, d.sta, d.dex, d.int], [15; 4], "{line}");
        assert_eq!(d.stat_points as i32, want, "{line}: ReState's points");
        assert_eq!(
            (d.hp, d.mp, d.fp),
            (d.hp_max, d.mp_max, d.fp_max),
            "{line}: the pools"
        );
    }

    // one stat each: that stat back to 15, its points back, the other three untouched
    let spent = [7, 3, 2, 4];
    for (k, stat) in ["STR", "STA", "DEX", "INT"].into_iter().enumerate() {
        let scroll = format!("II_CHR_SYS_SCR_RESTATE_{stat}");
        let mut s = must(Actor::spawn(&server, &format!("Restate{stat}")));
        must(gm::line(&mut s, "/lv knight 60"));
        must(stats::spend(&mut s, spent));
        let b = must(s.detail());
        let mut want = [b.str, b.sta, b.dex, b.int];
        assert_eq!(want, spent.map(|n| 15 + n as u32), "{scroll}: the setup");
        want[k] = 15;
        must(use_new(&mut s, &scroll));
        must(s.wait_ticks(3));
        let d = must(s.detail());
        assert_eq!([d.str, d.sta, d.dex, d.int], want, "{scroll}: the stats");
        assert_eq!(
            d.stat_points,
            b.stat_points + spent[k] as u32,
            "{scroll}: the points"
        );
        assert_eq!(
            held(&s, must(s.define(&scroll))),
            0,
            "{scroll} was not used up"
        );
    }

    // a character below its death level: the points of the higher level (`nLevelFor`)
    const LEVEL: u32 = 60;
    const DEATH_LEVEL: u32 = 63;
    let mut l = must(Actor::spawn(&server, "RestateLost"));
    must(gm::line(&mut l, &format!("/lv knight {LEVEL}")));
    must(stats::spend(&mut l, [5, 4, 3, 2]));
    must(l.leave());
    drop(l);
    set_death_level(&server, "RestateLost", DEATH_LEVEL);
    let mut l = must(Actor::spawn(&server, "RestateLost"));
    let joined = l.log[0..]
        .iter()
        .find_map(|e| match &e.msg {
            pb::server_msg::Msg::SpawnSelf(s) => s.self_.as_ref().map(|p| p.death_level),
            _ => None,
        })
        .expect("no SpawnSelf");
    let d = must(l.detail());
    assert_eq!(
        (d.level, joined as u32, [d.str, d.sta, d.dex, d.int]),
        (LEVEL, DEATH_LEVEL, [20, 19, 18, 17]),
        "the setup: a level 60 that was {DEATH_LEVEL}"
    );
    must(use_new(&mut l, "II_CHR_SYS_SCR_RESTATE"));
    must(l.wait_ticks(3));
    let d = must(l.detail());
    let (want, by_level) = (
        restate_gp(DEATH_LEVEL, false, false),
        restate_gp(LEVEL, false, false),
    );
    assert!(want > by_level, "the two levels give the same points");
    assert_eq!(
        [d.str, d.sta, d.dex, d.int],
        [15; 4],
        "below the death level"
    );
    assert_eq!(
        d.stat_points as i32, want,
        "retail counts to the death level {DEATH_LEVEL} (level {LEVEL} alone: {by_level})"
    );
}

/// Writes `death_level` into the saved character `name` (nobody online): the state V15 itself no longer makes.
fn set_death_level(server: &TestServer, name: &str, death_level: u32) {
    let cfg = DbConfig::default();
    let db = flyff_db::conn::open_writer(&server.home().join(&cfg.path), &cfg).unwrap();
    let rows = db
        .conn
        .execute(
            &format!("UPDATE characters SET death_level = {death_level} WHERE name = '{name}'"),
            [],
        )
        .unwrap();
    assert_eq!(rows, 1, "no saved character {name}");
}

#[test]
fn hero_stops_at_129() {
    // the level-121 monster is 8 below a 129 (retail x0.1) and a hero gets half: a rate of a million fills the bar
    let Some(server) =
        common::start_with(&[("rates.monster_exp", toml::Value::Float(1_000_000.0))])
    else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "Hero129"));
    must(gm::line(&mut a, "/lv knight 129 2"));
    must(gm::line(&mut a, "/ok"));
    for _ in 0..3 {
        must(combat::hunt(&mut a, "MI_SKELWOLF", 1));
    }
    must(a.wait_ticks(3));
    let p = stats::progress(&a);
    let need = exp_row(130).0;
    assert_eq!(
        (p.level, p.exp),
        (129, need - 1),
        "retail stops a hero at 129, one EXP short"
    );
}

#[test]
fn a_bound_item_cannot_be_traded() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "BindHero"));
    let mut b = must(Actor::spawn(&server, "BindMate"));
    must(gm::line(&mut a, "/lv knight 125 2"));
    let item = "II_ARM_M_KIN_BOOTS_SET_34";
    let id = must(a.define(item));
    let flag = server.handle().data().item(id).unwrap().flag;
    assert!(flag & 0x04 != 0, "{item} has no IP_FLAG_EQUIP_BIND");
    must(gm::line(&mut a, &format!("/ci {item} 1")));
    must(gm::line(&mut a, &format!("/ci {item} 1")));
    must(a.wait_ticks(2));
    let copies: Vec<u32> = items::held(&a)
        .iter()
        .filter(|h| h.item_id == id)
        .map(|h| h.obj_id)
        .collect();
    assert_eq!(copies.len(), 2);
    // wear one (it binds), take it off
    must(items::equip(&mut a, copies[0]));
    must(items::unequip(&mut a, copies[0]));
    // a trade: the bound one is refused, the unworn one goes in
    let (ao, bo) = (a.obj_id, b.obj_id);
    must(trade::request(&mut a, bo));
    must(b.drain());
    must(trade::accept(&mut b, ao));
    must(a.drain());
    let tid = must(a.define("TID_GAME_CANNOTTRADE_ITEM"));
    let e = trade::put(&mut a, 0, copies[0], 1).unwrap_err();
    // refused with retail's own text (the verb reports a text refusal with the text)
    assert!(
        e.why.contains(&format!("tid {tid} ")),
        "the worn (bound) boots: {e} (retail TID_GAME_CANNOTTRADE_ITEM {tid})"
    );
    must(trade::put(&mut a, 1, copies[1], 1));
    must(trade::cancel(&mut a));
}
