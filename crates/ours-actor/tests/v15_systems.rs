//! V15's smaller systems (test coverage plan, item 31, the rest; issue #49), against retail V15's C++ (VS19
//! `Source`). Part 1 (restate scrolls, hero 129, equip binding) is `v15_rules.rs`.
//!
//! - **NPC buffs** (`__NPC_BUFF`, `WORLDSERVER/DPSrvr.cpp:11075-11141` `CDPSrvr::OnNPCBuff`): the NPC named by the
//!   request must exist (`prj.GetCharacter( m_szKey )`), and SOME `MMI_NPC_BUFF` NPC must stand within
//!   `MAX_LEN_MOVER_MENU` of the player (`npchecker.cpp:56`: same world, `D3DXVec3LengthSq < 1024`, 3-D), else
//!   nothing. Then per `SetBuffSkill( skill, lv, min, max, ms )` row of THAT NPC (`Project.cpp:3132`): a player
//!   level in `[min, max]` gets the skill at `lv` (when `lv` is inside the skill's `[dwExpertLV, dwExpertMax]`)
//!   with `dwSkillTime = ms` and no refer targets, `DoApplySkill`; outside the range
//!   `TID_GAME_NPCBUFF_LEVELLIMIT "min max \"name\""` per row. An event buff `SI_GEN_EVE_X` on a player who has
//!   the Assist's `SI_ASS_CHEER_X` is refused (`TID_GAME_NPCBUFF_FAILED`), and the other way round in
//!   `_Common/MoverSkill.cpp:376-386` (`DoUseSkill`): a cheer cast on a target with the event buff fails and the
//!   target hears `TID_GAME_NPCBUFF_FAILED`. VS19's `character.inc` (read by this test): `MaFl_Helper` (4 event
//!   buffs, levels 1-30) and `MaFl_Helper_ver12` (9 Assist buffs at level 7, levels 1-60). Only ver12 stands in
//!   the world: `MaFl_Helper` has `SetOutput( false )` and no `SetLang`, so `CWorld::IsUsableDYO2`
//!   (`WorldFile.cpp`, `__CHIPI_DYO`) never spawns it. Retail quirk kept by upstream: the key is the CLIENT's and
//!   `prj.GetCharacter` finds an unplaced NPC too, so near ver12 `MaFl_Helper`'s key gives the event buffs.
//! - **The teleporter** (`#if __VER >= 15 // __TELEPORTER`, `DPSrvr.cpp:12134-12158` `OnTeleporterReq`): the
//!   named NPC must exist, an `MMI_TELEPORTER` NPC must be near (as above), `nIndex` inside its `AddTeleport( x, z )`
//!   list (`Project.cpp:3170`), then `REPLACE( WI_WORLD_MADRIGAL, (x, 0, z), REPLACE_NORMAL, nDefaultLayer )`, free.
//!   In V15 the only teleporter NPCs are guild-house furniture (`IK3_TELEPORTER`, one installed at a time):
//!   `II_GHOU_FUR_NPC_TELEPORTER` (`MaFl_TELEPORTER`, 6 destinations, every new house has it) and
//!   `II_GHOU_FUR_NPC_TELEPORTER03_VAT` (`MaFl_TELEPORTER_3VETERAN`, 14), both forced to
//!   `CGuildHouseSmall::GetTeleporterPos()` (80, 100, 75) (`_Common/GuildHouse.h:212`). Retail reads
//!   `vector[nIndex]` for a negative index (no check: undefined); upstream refuses it (VR-004, a FIX kept). The
//!   same "any key" quirk, both ways: near either teleporter, the other's key gives the other's destinations.
//!
//! - **Item transy** (`__SYS_ITEMTRANSY`, `WORLDSERVER/ItemUpgrade.cpp:1422` `OnItemTransy`, `:1489`
//!   `RunItemTransy`): a target that is not usable is dropped; a worn one answers `TID_GAME_EQUIPPUT` (before the
//!   cash test); `bCash == FALSE` (the NPC menu) does nothing in V15 (`__ITEMTRANSY_PENYA` is commented out);
//!   the scroll must be `II_CHR_SYS_SCR_ITEMTRANSY_A` (target `dwLimitLevel1 <= 60`) or `_B` (`>= 61`); the twin
//!   must be armour of the other sex with the same kinds, job, hands, parts, level, abilities and attack speed
//!   (no set rule); then `ItemElemSend = *target`, the new id, `m_nHitPoint = new dwEndurance`,
//!   `TID_GAME_ITEM_TRANSY_SUCCESS "old" "new"`, the scroll used. Every refusal is silent.
//! - **The `_LOW` restate scrolls** (`__ADD_RESTATE_LOW`, `_Common/MoverSkill.cpp:2763-2808`,
//!   `_Common/Mover.cpp:2035` `ReStateOneLow`): the stat at 15 -> `TID_GAME_DONOTUSE_RESTATE`, the scroll kept;
//!   else `v >= RESTATE_LOW + 15` (65) loses 50, a lower one goes to 15; the points back, HP / MP / FP full.
//! - **Ticket worlds** (`__SYS_TICKET`, `__AZRIA_1023`, `WORLDSERVER/User.cpp:3358-3429` `DoUseItemTicket`, the
//!   16-tick pass `:412-436`): used only through `DoUseItemInput` (the layer text; a plain use does nothing); a
//!   running ticket buff: another ticket -> `TID_GAME_MUST_STOP_OTHER_TICKET`, the same one leaves to Madrigal
//!   (6971.984, 3336.884) layer 0; else on the first use a started ticket of the same world ->
//!   `TID_GAME_LIMITED_USE`, otherwise the keep time starts (`dwAbilityMin` minutes); the layer `atoi` must lie
//!   in `-nExpand ..= 0` (`layer.inc`), then the item buff and the row's spot (`ticket.inc`). The pass throws out
//!   anybody in a ticket world without a running ticket (a GM too). Upstream's FIX kept: the layer is checked
//!   BEFORE the keep time starts (retail started it and then dropped the bad layer).
//! - **Wings** (`#if __VER >= 14 // __WING_ITEM`): every use of the switch is CLIENT code (rendering, motions);
//!   on the server a wing is a plain `PARTS_RIDE` (`IK3_WING`): `IsEquipAble`'s ride rules (`MoverEquip.cpp:1490`):
//!   flight level 1 (player level 20) else `TID_GAME_USEAIRCRAFT`, no job / sex / level of its own, a second ride
//!   refused (`DoEquip`). The refusal comes after the ride's cast: retail's earlier `IsUseItemReadyTime` check is
//!   called only by the client.
//!
//! **Breaks that cannot go red** (named so nobody re-tries them): `ReStateOneLow`'s `>=` as `>` (at 65 both branches
//! give 15 and 50); scroll A taking 61..70 (no VS19 armour has a limit there: 60, then 71); the transy's `dwParts`
//! test alone (no VS19 pair differs only in parts), its unisex (`dwItemSex` not MALE / FEMALE) test alone (no
//! unisex armour has a twin of the same stats) and a `dwLimitLevel1` of "=" on armour (no armour pair has it: the
//! fashion pair's "=" is covered, passing scroll B); the `_LOW` INT scroll's MP refill (its own INT drop clamps MP
//! to the lower maximum either way).
//!
//! **Not covered:** the NPC buff's expert-range skip (no VS19 row is outside its skill's range: asserted, so a data
//! change shows); transy of an item in a trade (`GetExtra()`), an empty target slot, sockets / cards / awakening
//! carried over (only upgrade, element, serial, flags, random option, keep time checked); tickets for a 1:1 guild
//! combat or rainbow race entrant (their own systems), Cisland's tickets (the same code, other rows), a relog
//! inside, the ticket buff's own time, upstream's GM chat line (D-006, an addition); wings in a no-fly world or
//! zone, disguised, with a pet, chaotic (`pvp_karma.rs` covers the broom), sitting, `fFlightSpeed` (the
//! `__HACK_1023` packet check has no field in upstream's protocol).
//!
//! Stand-ins (named): `/lv <job> <n>`, `/ci`, `/skilllevel`, `/stat int` (room in the MP pool), `/kill` (room in
//! the HP pool), and `/content gh give <guild>` (upstream's GM grant of a house: the purchase itself is item 13's).
//!
//! Upstream's `__BUFF_PANG_UPDATE` class buffs (a VS22 repack switch, `features.buff_pang_update`, not in retail
//! V15) are off here: every `[features]` switch is.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^v15_systems::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::{found, gm, prop, tid, tids};
use common::must;
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;
use ours_actor::systems::{combat, exchange, guild, items, presets, stats, travel};
use ours_actor::{Actor, Report};

/// Ticks per second.
const TPS: u64 = 15;
/// `BUFF_SKILL` in the legacy buff key `(kind << 16) | id`.
const BUFF_SKILL: u32 = 1;
/// `WI_WORLD_MADRIGAL`.
const MADRIGAL: u32 = 1;
/// `CGuildHouseSmall::GetTeleporterPos()` (`_Common/GuildHouse.h:212`).
const TELE_POS: (f32, f32, f32) = (80.0, 100.0, 75.0);
/// `GuildHousePacketReq` ops: SETUP, REMOVE.
const GH_SETUP: i32 = 2;
const GH_REMOVE: i32 = 3;

fn resource() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19"))
}

/// A UTF-16 (BOM) or UTF-8 Resource text file.
fn read_text(name: &str) -> String {
    let b = std::fs::read(resource().join(name)).unwrap();
    if b.starts_with(&[0xff, 0xfe]) {
        let u: Vec<u16> = b[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(&b).into_owned()
    }
}

/// The argument lists of `call( ... )` lines (comments dropped) in `character.inc`'s block of `key`.
fn character_calls(key: &str, call: &str) -> Vec<Vec<String>> {
    let text = read_text("character.inc");
    let mut lines = text.lines();
    lines
        .by_ref()
        .find(|l| l.split("//").next().unwrap().trim() == key)
        .unwrap_or_else(|| panic!("no character {key}"));
    let mut out = Vec::new();
    for l in lines {
        let code = l.split("//").next().unwrap();
        // the next character starts at column 0 with a name
        if code.starts_with(|c: char| c.is_ascii_alphabetic()) {
            break;
        }
        let t = code.trim();
        if let Some(rest) = t.strip_prefix(call) {
            let inner = rest.trim().trim_start_matches('(');
            let inner = &inner[..inner.rfind(')').unwrap()];
            out.push(inner.split(',').map(|s| s.trim().to_owned()).collect());
        }
    }
    out
}

/// A `SetBuffSkill` row.
#[derive(Debug, Clone)]
struct BuffRow {
    skill: String,
    level: u32,
    min: u32,
    max: u32,
    ms: i64,
}

fn buff_rows(key: &str) -> Vec<BuffRow> {
    character_calls(key, "SetBuffSkill")
        .into_iter()
        .map(|c| BuffRow {
            skill: c[0].clone(),
            level: c[1].parse().unwrap(),
            min: c[2].parse().unwrap(),
            max: c[3].parse().unwrap(),
            ms: c[4].parse().unwrap(),
        })
        .collect()
}

/// `propSkill.txt`'s `(dwExpertLV, dwExpertMax)` of `skill` (columns 104 / 105; the header names are shifted by
/// one there, so by position).
fn expert_range(skill: &str) -> (u32, u32) {
    let text = read_text("propSkill.txt");
    let row: Vec<&str> = text
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|r| r.len() > 106 && r[1].trim() == skill)
        .unwrap_or_else(|| panic!("no skill {skill}"));
    (
        row[104].trim().parse().unwrap(),
        row[105].trim().parse().unwrap(),
    )
}

fn npc_buff(a: &mut Actor<'_>, key: &str) -> Report {
    must(exchange(
        a,
        "npc.buff",
        Out::NpcBuff(pb::NpcBuff {
            character_key: key.to_owned(),
        }),
        4,
    ))
}

fn teleporter(a: &mut Actor<'_>, key: &str, index: i32) -> Report {
    must(exchange(
        a,
        "npc.teleporter",
        Out::Teleporter(pb::Teleporter {
            character_key: key.to_owned(),
            index,
        }),
        4,
    ))
}

/// The skill buff `skill` as `(level, ms left)`.
fn buff(a: &mut Actor<'_>, skill: &str) -> Option<(u32, i64)> {
    let key = (BUFF_SKILL << 16) | must(a.define(skill));
    must(a.detail())
        .buffs
        .iter()
        .find(|b| b.buff == key)
        .map(|b| (b.level, i64::from(b.remaining_ms)))
}

fn skill_buffs(a: &mut Actor<'_>) -> usize {
    must(a.detail())
        .buffs
        .iter()
        .filter(|b| b.buff >> 16 == BUFF_SKILL)
        .count()
}

/// The `DefinedText`s `a` heard since `mark`, as `(tid, args)`.
fn texts(a: &Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            pb::server_msg::Msg::DefinedText(t) => Some((t.tid as u32, t.args.clone())),
            _ => None,
        })
        .collect()
}

/// Asserts that every row reaches `a` as retail gives it: the buff at the row's level and time.
fn assert_rows_given(a: &mut Actor<'_>, rows: &[BuffRow], what: &str) {
    for r in rows {
        let (lo, hi) = expert_range(&r.skill);
        assert!(
            (lo..=hi).contains(&r.level),
            "{what}: {} level {} outside [{lo}, {hi}] (the data changed: add the silent case)",
            r.skill,
            r.level
        );
        let (lv, left) = buff(a, &r.skill).unwrap_or_else(|| panic!("{what}: no {} buff", r.skill));
        assert_eq!(lv, r.level, "{what}: {} level", r.skill);
        // the NPC's own time, not the skill's (`pAddSkillProp->dwSkillTime = vecNPCBuff[i].dwSkillTime`)
        assert!(
            left <= r.ms && left > r.ms - 2_000,
            "{what}: {} has {left} ms left, the row says {}",
            r.skill,
            r.ms
        );
    }
}

#[test]
fn npc_buffs() {
    let Some(server) = common::start() else {
        return;
    };
    let helper = buff_rows("MaFl_Helper");
    let ver12 = buff_rows("MaFl_Helper_ver12");
    eprintln!("MaFl_Helper: {helper:?}\nMaFl_Helper_ver12: {ver12:?}");
    assert_eq!((helper.len(), ver12.len()), (4, 9), "the data's rows");
    let failed_tid = |a: &Actor<'_>| tid(a, "TID_GAME_NPCBUFF_FAILED");
    let limit_tid = |a: &Actor<'_>| tid(a, "TID_GAME_NPCBUFF_LEVELLIMIT");

    // ---- MaFl_Helper is never placed (`SetOutput( false )`, no `SetLang`: `IsUsableDYO2` FALSE) ----
    let mut nia = must(Actor::spawn(&server, "Nia"));
    let placed: Vec<_> = must(nia.find("MaFl_Helper"))
        .into_iter()
        .filter(|h| h.kind == flyff_game::admin::map::EntityKind::Npc)
        .map(|h| h.name)
        .collect();
    assert!(
        placed.iter().all(|n| n != "MaFl_Helper"),
        "MaFl_Helper is not spawned: {placed:?}"
    );
    // ---- a level-1 Vagrant at MaFl_Helper_ver12, asking with MaFl_Helper's key (the key is the client's,
    // `prj.GetCharacter` finds an unplaced NPC too): the four event buffs, the NPC's time ----
    let r = must(travel::to_npc(&mut nia, "MaFl_Helper_ver12"));
    let npc = must(nia.inspect_object(travel::npc_of(&r)));
    assert_eq!(skill_buffs(&mut nia), 0, "setup: no buffs");
    let mark = nia.log.len();
    npc_buff(&mut nia, "MaFl_Helper");
    must(nia.wait_ticks(2));
    assert_rows_given(&mut nia, &helper, "level 1");
    assert_eq!(skill_buffs(&mut nia), helper.len(), "only the rows");
    assert!(
        texts(&nia, mark).is_empty(),
        "no text: {:?}",
        texts(&nia, mark)
    );

    // ---- the range: 31 m away (3-D) answers, 33 m away does nothing ----
    let mut ivo = must(Actor::spawn(&server, "Ivo"));
    let mut oto = must(Actor::spawn(&server, "Oto"));
    let (x, y, z) = (npc.x as i64, npc.y as i64, npc.z as i64);
    gm(&mut ivo, &format!("/goto {} {y} {z}", x + 31));
    gm(&mut oto, &format!("/goto {} {y} {z}", x + 33));
    must(ivo.wait_ticks(3));
    must(oto.wait_ticks(3));
    let r = npc_buff(&mut oto, "MaFl_Helper");
    assert_eq!(skill_buffs(&mut oto), 0, "33 m: nothing ({})", r.to_json());
    npc_buff(&mut ivo, "MaFl_Helper");
    must(ivo.wait_ticks(2));
    assert_rows_given(&mut ivo, &helper, "31 m");

    // ---- away from every buff NPC: silent ----
    let mut fay = must(Actor::spawn(&server, "Fay"));
    gm(&mut fay, "/teleport 1 6925 2995");
    must(fay.wait_ticks(3));
    let r = npc_buff(&mut fay, "MaFl_Helper");
    assert!(
        !r.settled.done(),
        "away: no answer at all ({})",
        r.to_json()
    );
    assert_eq!(skill_buffs(&mut fay), 0, "away: no buffs");

    // ---- a level past the rows: one LEVELLIMIT per row, nothing given ----
    let mut lev = must(Actor::spawn(&server, "Lev"));
    let top = helper.iter().map(|r| r.max).max().unwrap();
    gm(&mut lev, &format!("/lv mercenary {}", top + 1));
    assert_eq!(must(lev.detail()).level, top + 1, "setup: level");
    must(travel::to_npc(&mut lev, "MaFl_Helper_ver12"));
    let mark = lev.log.len();
    npc_buff(&mut lev, "MaFl_Helper");
    must(lev.wait_ticks(2));
    let t = texts(&lev, mark);
    let limits: Vec<_> = t.iter().filter(|(id, _)| *id == limit_tid(&lev)).collect();
    assert_eq!(limits.len(), helper.len(), "one LEVELLIMIT per row: {t:?}");
    assert!(
        limits[0]
            .1
            .join(" ")
            .starts_with(&format!("{} {}", helper[0].min, helper[0].max)),
        "LEVELLIMIT names the range: {:?}",
        limits[0].1
    );
    assert_eq!(skill_buffs(&mut lev), 0, "over the range: no buffs");
    // the top of the range itself still gets them
    let mut tia = must(Actor::spawn(&server, "Tia"));
    gm(&mut tia, &format!("/lv mercenary {top}"));
    assert_eq!(must(tia.detail()).level, top, "setup: level");
    must(travel::to_npc(&mut tia, "MaFl_Helper_ver12"));
    npc_buff(&mut tia, "MaFl_Helper");
    must(tia.wait_ticks(2));
    assert_rows_given(&mut tia, &helper, "the top level");

    // ---- the cheer conflicts: all four pairs (`SI_GEN_EVE_X` / `SI_ASS_CHEER_X`), both ways ----
    // MaFl_Helper's four rows are exactly the four event buffs of the conflict lists
    let pairs: Vec<(String, String)> = helper
        .iter()
        .map(|r| {
            let x = r
                .skill
                .strip_prefix("SI_GEN_EVE_")
                .unwrap_or_else(|| panic!("{}: not an event buff", r.skill));
            (r.skill.clone(), format!("SI_ASS_CHEER_{x}"))
        })
        .collect();
    let mut cheers: Vec<&str> = pairs.iter().map(|p| p.1.as_str()).collect();
    cheers.sort_unstable();
    assert_eq!(
        cheers,
        [
            "SI_ASS_CHEER_ACCURACY",
            "SI_ASS_CHEER_HASTE",
            "SI_ASS_CHEER_HEAPUP",
            "SI_ASS_CHEER_QUICKSTEP"
        ],
        "retail's four pairs (`OnNPCBuff`, `MoverSkill.cpp:376-386`)"
    );
    let mut asa = must(Actor::spawn(&server, "Asa"));
    gm(&mut asa, "/lv assist 60");
    gm(&mut asa, "/ci II_WEA_CHEE_PLIM 1");
    let stick = must(items::find(&asa, "II_WEA_CHEE_PLIM", Some(false)));
    must(items::equip(&mut asa, stick.obj_id));
    // the prerequisites (`dwReSkill1` / `dwReSkillLevel1`) at their top, then each cheer at 5
    gm(&mut asa, "/skilllevelAll");
    for (_, cheer) in &pairs {
        let id = must(asa.define(cheer));
        gm(&mut asa, &format!("/skilllevel {id} 5"));
    }
    must(travel::to_npc(&mut asa, "MaFl_Helper_ver12"));
    // 1) a cheer on a player who has the event buff: refused, the TARGET hears FAILED (each pair)
    let nia_id = nia.obj_id;
    for (_, cheer) in &pairs {
        let id = must(asa.define(cheer));
        must(nia.drain());
        let nmark = nia.log.len();
        let r = must(combat::cast(&mut asa, id, nia_id, 60));
        must(nia.drain());
        eprintln!("{cheer} on an event buff: {}", r.to_json());
        assert!(buff(&mut nia, cheer).is_none(), "{cheer}: did not take");
        assert!(
            tids(&nia, nmark).contains(&failed_tid(&nia)),
            "{cheer}: the target hears NPCBUFF_FAILED: {:?}",
            texts(&nia, nmark)
        );
    }
    // 2) per pair: the cheer on a player without the event buff takes (the control of 1); then the NPC's event
    // buffs: that pair's row FAILED, the cheer stays, the other three given
    for (k, (eve, cheer)) in pairs.iter().enumerate() {
        let mut bo = must(Actor::spawn(&server, &format!("Bo{k}")));
        gm(&mut bo, "/lv mercenary 20");
        must(travel::to_npc(&mut bo, "MaFl_Helper_ver12"));
        let bo_id = bo.obj_id;
        let id = must(asa.define(cheer));
        let r = must(combat::cast(&mut asa, id, bo_id, 60));
        must(bo.wait_ticks(2));
        assert_eq!(
            buff(&mut bo, cheer).map(|b| b.0),
            Some(5),
            "control: {cheer} takes ({})",
            r.to_json()
        );
        let mark = bo.log.len();
        npc_buff(&mut bo, "MaFl_Helper");
        must(bo.wait_ticks(2));
        let t = texts(&bo, mark);
        assert_eq!(
            t.iter().filter(|(id, _)| *id == failed_tid(&bo)).count(),
            1,
            "{cheer}: one FAILED: {t:?}"
        );
        assert!(buff(&mut bo, eve).is_none(), "{cheer}: no {eve}");
        assert_eq!(
            buff(&mut bo, cheer).map(|b| b.0),
            Some(5),
            "{cheer}: the cheer stays"
        );
        let others: Vec<BuffRow> = helper.iter().filter(|r| &r.skill != eve).cloned().collect();
        assert_rows_given(&mut bo, &others, &format!("beside {cheer}"));
    }

    // ---- MaFl_Helper_ver12: nine Assist buffs up to level 60, LEVELLIMIT at 61 ----
    let mut cal = must(Actor::spawn(&server, "Cal"));
    let top12 = ver12.iter().map(|r| r.max).max().unwrap();
    gm(&mut cal, &format!("/lv mercenary {top12}"));
    assert_eq!(must(cal.detail()).level, top12, "setup: level");
    must(travel::to_npc(&mut cal, "MaFl_Helper_ver12"));
    npc_buff(&mut cal, "MaFl_Helper_ver12");
    must(cal.wait_ticks(2));
    assert_rows_given(&mut cal, &ver12, "ver12 at its top level");
    assert_eq!(skill_buffs(&mut cal), ver12.len());
    let mut dan = must(Actor::spawn(&server, "Dan"));
    // a first job stops at 60: a second job for 61
    gm(&mut dan, &format!("/lv knight {}", top12 + 1));
    assert_eq!(must(dan.detail()).level, top12 + 1, "setup: level");
    must(travel::to_npc(&mut dan, "MaFl_Helper_ver12"));
    let mark = dan.log.len();
    npc_buff(&mut dan, "MaFl_Helper_ver12");
    must(dan.wait_ticks(2));
    let t = texts(&dan, mark);
    assert_eq!(
        t.iter().filter(|(id, _)| *id == limit_tid(&dan)).count(),
        ver12.len(),
        "ver12: one LEVELLIMIT per row: {t:?}"
    );
    assert_eq!(skill_buffs(&mut dan), 0);

    // ---- an unknown key: nothing ----
    let mut uma = must(Actor::spawn(&server, "Uma"));
    must(travel::to_npc(&mut uma, "MaFl_Helper_ver12"));
    npc_buff(&mut uma, "MaFl_NoSuchHelper");
    assert_eq!(skill_buffs(&mut uma), 0, "an unknown key: nothing");

    // ---- the time: still there 30 s before its end, gone after ----
    let ms = helper[0].ms;
    let (_, left) = buff(&mut nia, &helper[0].skill).unwrap();
    must(nia.skip(u64::try_from(left - 30_000).unwrap() * TPS / 1000));
    must(nia.wait_ticks(2 * TPS as u32));
    assert!(
        buff(&mut nia, &helper[0].skill).is_some(),
        "{ms} ms: still there 30 s before the end"
    );
    must(nia.skip(32 * TPS));
    must(nia.wait_ticks(2 * TPS as u32));
    assert_eq!(skill_buffs(&mut nia), 0, "all gone after their hour");
}

#[test]
fn guild_house_teleporter() {
    let Some(server) = common::start() else {
        return;
    };
    let key = prop("II_GHOU_FUR_NPC_TELEPORTER", "szTextFile")
        .trim_matches('"')
        .to_owned();
    assert_eq!(key, "MaFl_TELEPORTER", "the house teleporter's NPC");
    let dest: Vec<(f32, f32)> = character_calls(&key, "AddTeleport")
        .into_iter()
        .map(|c| (c[0].parse().unwrap(), c[1].parse().unwrap()))
        .collect();
    let veteran: Vec<(f32, f32)> = character_calls("MaFl_TELEPORTER_3VETERAN", "AddTeleport")
        .into_iter()
        .map(|c| (c[0].parse().unwrap(), c[1].parse().unwrap()))
        .collect();
    eprintln!("{key}: {dest:?}\nveteran: {veteran:?}");
    assert_eq!((dest.len(), veteran.len()), (6, 14), "the data's lists");

    let mut gus = must(Actor::spawn(&server, "Tgus"));
    let mut hal = must(Actor::spawn(&server, "Thal"));
    let mut ivy = must(Actor::spawn(&server, "Tivy"));
    for a in [&mut gus, &mut hal, &mut ivy] {
        must(presets::apply(a, "merc30"));
    }
    let g = found(&mut gus, &mut hal, &mut ivy, "Porters");
    gm(&mut gus, "/content gh give Porters");
    let gh_world = must(gus.define("WI_GUILDHOUSE_SMALL"));
    let layer = i32::try_from(g.0).unwrap();

    let enter = |a: &mut Actor<'_>| {
        must(travel::to_npc(a, "MaFl_GUILDHOUSESALE"));
        must(guild::house_enter(a));
        must(a.wait_ticks(5));
        let d = must(a.detail());
        assert_eq!(
            (d.world, d.layer),
            (gh_world, layer),
            "setup: inside the house"
        );
        // `GetTeleporterPos()`
        gm(a, "/goto 82 100 75");
        must(a.wait_ticks(3));
    };
    let at = |a: &mut Actor<'_>| {
        must(a.wait_ticks(5));
        let d = must(a.detail());
        let p = must(a.inspect_object(a.obj_id));
        (d.world, d.layer, p.x, p.z)
    };

    // ---- every destination: Madrigal at (x, z), layer 0, free ----
    for (i, &(x, z)) in dest.iter().enumerate() {
        enter(&mut gus);
        let gold = must(gus.inventory()).gold;
        let r = teleporter(&mut gus, &key, i32::try_from(i).unwrap());
        let (w, l, px, pz) = at(&mut gus);
        assert_eq!(
            (w, l),
            (MADRIGAL, 0),
            "destination {i}: Madrigal ({})",
            r.to_json()
        );
        assert!(
            (px - x).abs() < 1.0 && (pz - z).abs() < 1.0,
            "destination {i}: ({px}, {pz}) not ({x}, {z})"
        );
        assert_eq!(must(gus.inventory()).gold, gold, "free");
    }

    // ---- refusals: past the list, a negative index (upstream's FIX), away from the teleporter, unknown key ----
    enter(&mut gus);
    let here = at(&mut gus);
    for (why, k, i) in [
        (
            "past the list",
            key.as_str(),
            i32::try_from(dest.len()).unwrap(),
        ),
        ("negative (FIX: retail read vector[-1])", key.as_str(), -1),
        ("unknown key", "MaFl_NoSuchPorter", 0),
    ] {
        teleporter(&mut gus, k, i);
        assert_eq!(at(&mut gus), here, "{why}: stays");
    }
    // the edge of `MAX_LEN_MOVER_MENU` (32 m, 3-D, `LengthSq < 1024`): 31 m goes, 33 m stays
    let dist = |a: &mut Actor<'_>| {
        let p = must(a.inspect_object(a.obj_id));
        ((p.x - TELE_POS.0).powi(2) + (p.y - TELE_POS.1).powi(2) + (p.z - TELE_POS.2).powi(2))
            .sqrt()
    };
    gm(&mut gus, "/goto 113 100 75");
    let far = at(&mut gus);
    let d = dist(&mut gus);
    assert!((32.5..34.0).contains(&d), "setup: 33 m, is {d}");
    teleporter(&mut gus, &key, 0);
    assert_eq!(at(&mut gus), far, "33 m away: stays");
    gm(&mut gus, "/goto 111 100 75");
    let d = dist(&mut gus);
    assert!((30.0..31.5).contains(&d), "setup: 31 m, is {d}");
    teleporter(&mut gus, &key, 0);
    let (w, l, _, _) = at(&mut gus);
    assert_eq!((w, l), (MADRIGAL, 0), "31 m away: goes");
    // in Madrigal, no teleporter near: stays
    gm(&mut hal, "/teleport 1 6925 2995");
    let out = at(&mut hal);
    teleporter(&mut hal, &key, 0);
    assert_eq!(at(&mut hal), out, "outside the house: stays");

    // ---- the key is the client's: the veteran's last destination from the normal teleporter (retail) ----
    enter(&mut gus);
    let (x, z) = *veteran.last().unwrap();
    teleporter(
        &mut gus,
        "MaFl_TELEPORTER_3VETERAN",
        i32::try_from(veteran.len() - 1).unwrap(),
    );
    let (w, l, px, pz) = at(&mut gus);
    assert_eq!((w, l), (MADRIGAL, 0), "the veteran's key");
    assert!(
        (px - x).abs() < 1.0 && (pz - z).abs() < 1.0,
        "the veteran's key: ({px}, {pz}) not ({x}, {z})"
    );

    // ---- the veteran teleporter furniture: listed by use, the normal one removed, the veteran set up (forced to
    // the teleporter's point, one teleporter at a time: kind3 max 1); then its own 14 destinations ----
    let vet_item = "II_GHOU_FUR_NPC_TELEPORTER03_VAT";
    let vet_key = prop(vet_item, "szTextFile").trim_matches('"').to_owned();
    assert_eq!(
        vet_key, "MaFl_TELEPORTER_3VETERAN",
        "the veteran furniture's NPC"
    );
    assert_eq!(prop(vet_item, "dwItemKind3"), "IK3_TELEPORTER");
    enter(&mut gus);
    gm(&mut gus, &format!("/ci {vet_item} 1"));
    let fur = must(items::find(&gus, vet_item, Some(false)));
    must(items::use_item(&mut gus, fur.obj_id));
    must(gus.wait_ticks(3));
    let house = |a: &mut Actor<'_>| must(guild::detail(a, g)).house.unwrap();
    assert_eq!(house(&mut gus).furniture_listed, 2, "setup: listed");
    let info = |item: &str, a: &mut Actor<'_>| pb::GhFntrInfo {
        item_id: must(a.define(item)),
        setup: true,
        pos: Some(pb::Vec3 {
            x: TELE_POS.0,
            y: TELE_POS.1,
            z: TELE_POS.2,
        }),
        angle: 0.0,
        ..Default::default()
    };
    let normal_info = info("II_GHOU_FUR_NPC_TELEPORTER", &mut gus);
    must(guild::house_packet(&mut gus, GH_REMOVE, 0, normal_info));
    let vet_info = info(vet_item, &mut gus);
    must(guild::house_packet(&mut gus, GH_SETUP, 1, vet_info));
    assert_eq!(
        house(&mut gus).furniture_installed,
        1,
        "setup: the veteran alone"
    );
    for (i, &(x, z)) in veteran.iter().enumerate() {
        enter(&mut gus);
        let r = teleporter(&mut gus, &vet_key, i32::try_from(i).unwrap());
        let (w, l, px, pz) = at(&mut gus);
        assert_eq!(
            (w, l),
            (MADRIGAL, 0),
            "veteran {i}: Madrigal ({})",
            r.to_json()
        );
        assert!(
            (px - x).abs() < 1.0 && (pz - z).abs() < 1.0,
            "veteran {i}: ({px}, {pz}) not ({x}, {z})"
        );
    }
    // past its list, and the any-key quirk the other way: the normal key near the veteran
    enter(&mut gus);
    let here = at(&mut gus);
    teleporter(&mut gus, &vet_key, i32::try_from(veteran.len()).unwrap());
    assert_eq!(at(&mut gus), here, "veteran: past the list stays");
    let (x, z) = dest[0];
    teleporter(&mut gus, &key, 0);
    let (w, _, px, pz) = at(&mut gus);
    assert!(
        w == MADRIGAL && (px - x).abs() < 1.0 && (pz - z).abs() < 1.0,
        "the normal key near the veteran: ({px}, {pz}) not ({x}, {z})"
    );
}

// ================================================================================================================
// Item transy, the `_LOW` restates, ticket worlds, wings
// ================================================================================================================

/// The storage id of the first held `item` (not worn).
fn held_id(a: &Actor<'_>, item: &str) -> u32 {
    must(items::find(a, item, Some(false))).obj_id
}

/// How many of `item` the bag holds (the server's own snapshot, by item id).
fn count(a: &mut Actor<'_>, item: &str) -> i32 {
    let id = must(a.define(item));
    must(a.inventory())
        .items
        .iter()
        .filter(|i| i.item_id == id)
        .map(|i| i.num)
        .sum()
}

/// The snapshot row of the held `item` (by item id).
fn elem(a: &mut Actor<'_>, item: &str) -> Option<pb::ItemElem> {
    let id = must(a.define(item));
    must(a.inventory())
        .items
        .into_iter()
        .find(|i| i.item_id == id)
}

/// `propItem.txt.txt`'s text of `IDS_...` (the item's display name).
fn item_name(item: &str) -> String {
    let ids = prop(item, "szName");
    let text = read_text("propItem.txt.txt");
    text.lines()
        .find_map(|l| {
            let (k, v) = l.split_once('\t')?;
            (k.trim() == ids).then(|| v.trim().to_owned())
        })
        .unwrap_or_else(|| panic!("no text {ids}"))
}

fn transy(a: &mut Actor<'_>, target: u32, scroll: u32, change: u32, cash: bool) -> Report {
    must(exchange(
        a,
        "upgrade.transy",
        Out::ItemTransy(pb::ItemTransy {
            item_obj_id: target,
            scroll_obj_id: scroll,
            change_item_id: change,
            cash,
        }),
        4,
    ))
}

/// The two halves of a transy pair as retail's `RunItemTransy` requires them (`ItemUpgrade.cpp:1491-1507`),
/// asserted from `propItem.txt`: armour, opposite sexes, same kinds / parts / level / abilities.
fn assert_pair(from: &str, to: &str) {
    for col in [
        "dwItemKind1",
        "dwItemKind2",
        "dwItemKind3",
        "dwItemJob",
        "dwHanded",
        "dwParts",
        "dwItemLV",
        "dwAbilityMin",
        "dwAbilityMax",
        "dwAttackSpeed", // retail's `fAttackSpeed` (the header names it so)
    ] {
        assert_eq!(prop(from, col), prop(to, col), "{from} / {to}: {col}");
    }
    let sexes = [prop(from, "dwItemSex"), prop(to, "dwItemSex")];
    assert!(
        sexes == ["SEX_MALE", "SEX_FEMALE"] || sexes == ["SEX_FEMALE", "SEX_MALE"],
        "{from} / {to}: sexes {sexes:?}"
    );
}

fn limit_level(item: &str) -> u32 {
    prop(item, "dwLimitLevel1").parse().unwrap()
}

#[test]
fn item_transy() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "Transy"));
    gm(&mut a, "/lv knight 125 2");
    let done = |a: &Actor<'_>| tid(a, "TID_GAME_ITEM_TRANSY_SUCCESS");
    const A: &str = "II_CHR_SYS_SCR_ITEMTRANSY_A";
    const B: &str = "II_CHR_SYS_SCR_ITEMTRANSY_B";
    // the pairs, checked from the data
    let low = ("II_ARM_M_VAG_BOOTS01", "II_ARM_F_VAG_BOOTS01");
    let edge = ("II_ARM_M_MER_BOOTS_SET_04", "II_ARM_F_MER_BOOTS_SET_04");
    let high = ("II_ARM_M_KIN_BOOTS_SET_08", "II_ARM_F_KIN_BOOTS_SET_08");
    let suit = ("II_ARM_M_ASS_SET01SUIT", "II_ARM_F_ASS_SET01SUIT");
    for (f, t) in [low, edge, high, suit] {
        assert_pair(f, t);
    }
    assert!(limit_level(low.0) <= 60 && limit_level(suit.0) <= 60);
    assert_eq!(limit_level(edge.0), 60, "scroll A's edge");
    assert!(limit_level(high.0) >= 61);
    let end = |i: &str| -> i32 { prop(i, "dwEndurance").parse().unwrap() };
    assert_ne!(
        end(suit.0),
        end(suit.1),
        "the suit pair's endurance differs"
    );

    let fresh = |a: &mut Actor<'_>, item: &str, scroll: &str| -> (u32, u32) {
        gm(a, &format!("/ci {item} 1"));
        gm(a, &format!("/ci {scroll} 1"));
        must(a.wait_ticks(2));
        (held_id(a, item), held_id(a, scroll))
    };
    let clear = |a: &mut Actor<'_>| {
        // drop everything this test made between cases (a fresh bag per case: one cause each)
        for h in items::held(a).into_iter().filter(|h| !h.worn) {
            let _ = items::drop(a, h.obj_id, h.num);
        }
    };

    // ---- 1. scroll A on a level-1 boot: the twin, the scroll used, the text with both names ----
    let (t, s) = fresh(&mut a, low.0, A);
    let mark = a.log.len();
    let change = must(a.define(low.1));
    transy(&mut a, t, s, change, true);
    must(a.wait_ticks(2));
    assert_eq!(
        (count(&mut a, low.0), count(&mut a, low.1)),
        (0, 1),
        "1: swapped"
    );
    assert_eq!(count(&mut a, A), 0, "1: the scroll used");
    let tx = texts(&a, mark);
    assert_eq!(tx.len(), 1, "1: one text: {tx:?}");
    assert_eq!(tx[0].0, done(&a), "1: TRANSY_SUCCESS");
    let joined = tx[0].1.join(" ");
    let (n0, n1) = (item_name(low.0), item_name(low.1));
    let (i0, i1) = (joined.find(&n0), joined.rfind(&n1));
    assert!(
        i0.is_some() && i1.is_some() && i0 < i1,
        "1: \"old\" \"new\": {joined:?} ({n0} / {n1})"
    );
    clear(&mut a);

    // ---- 2. the scroll's level split: B refused on <= 60, A on >= 61; A takes exactly 60, B refuses it ----
    for (item, scroll, ok, why) in [
        (low, B, false, "B on a level-1 boot"),
        (high, A, false, "A on a level-75 boot"),
        (edge, B, false, "B on a level-60 boot"),
        (edge, A, true, "A on a level-60 boot"),
        (high, B, true, "B on a level-75 boot"),
    ] {
        let (t, s) = fresh(&mut a, item.0, scroll);
        let mark = a.log.len();
        let change = must(a.define(item.1));
        transy(&mut a, t, s, change, true);
        must(a.wait_ticks(2));
        let swapped = count(&mut a, item.1) == 1;
        assert_eq!(swapped, ok, "2: {why}");
        assert_eq!(
            count(&mut a, scroll),
            i32::from(!ok),
            "2: {why}: the scroll"
        );
        if !ok {
            assert!(texts(&a, mark).is_empty(), "2: {why}: silent");
        }
        clear(&mut a);
    }

    // ---- 3. everything kept (upgrade, element, serial), the endurance reset to the NEW prop's ----
    gm(&mut a, &format!("/ci {} 1", suit.0));
    must(a.wait_ticks(2));
    let st = held_id(&a, suit.0);
    gm(&mut a, &format!("/ritem {st} 2 5 7"));
    must(a.wait_ticks(2));
    let before = elem(&mut a, suit.0).unwrap();
    assert_eq!(
        (
            before.ability_option,
            before.item_resist,
            before.resist_ability_option
        ),
        (7, 2, 5),
        "3: setup +7, element 2 at 5"
    );
    assert_ne!(before.serial, 0, "3: setup: a serial to keep");
    gm(&mut a, &format!("/ci {A} 1"));
    must(a.wait_ticks(2));
    let s = held_id(&a, A);
    let change = must(a.define(suit.1));
    transy(&mut a, st, s, change, true);
    must(a.wait_ticks(2));
    let after = elem(&mut a, suit.1).expect("3: the twin");
    eprintln!("transy kept: {before:?}\n -> {after:?}");
    assert_eq!(
        (
            after.ability_option,
            after.item_resist,
            after.resist_ability_option,
            after.serial,
            after.flag,
            after.random_opt_item_id,
            after.keep_time_at
        ),
        (
            before.ability_option,
            before.item_resist,
            before.resist_ability_option,
            before.serial,
            before.flag,
            before.random_opt_item_id,
            before.keep_time_at
        ),
        "3: kept"
    );
    assert_eq!(after.hit_point, end(suit.1), "3: the new prop's endurance");
    clear(&mut a);

    // ---- 4. a worn target: EQUIPPUT (before the cash test: also with cash false), nothing used ----
    let (t, s) = fresh(&mut a, low.0, A);
    must(items::equip(&mut a, t));
    let worn = must(items::find(&a, low.0, Some(true))).obj_id;
    for cash in [true, false] {
        let mark = a.log.len();
        let change = must(a.define(low.1));
        transy(&mut a, worn, s, change, cash);
        must(a.wait_ticks(2));
        let tx = texts(&a, mark);
        assert_eq!(
            tx.iter().map(|t| t.0).collect::<Vec<_>>(),
            vec![tid(&a, "TID_GAME_EQUIPPUT")],
            "4: worn, cash {cash}"
        );
        assert_eq!(
            (count(&mut a, low.1), count(&mut a, A)),
            (0, 1),
            "4: nothing changed"
        );
    }
    must(items::unequip(&mut a, worn));
    clear(&mut a);

    // ---- 5. cash false (the NPC menu; `__ITEMTRANSY_PENYA` is off in V15): nothing at all ----
    let (t, s) = fresh(&mut a, low.0, A);
    let gold = must(a.inventory()).gold;
    let mark = a.log.len();
    let change = must(a.define(low.1));
    transy(&mut a, t, s, change, false);
    must(a.wait_ticks(2));
    assert!(texts(&a, mark).is_empty(), "5: silent");
    assert_eq!(
        (count(&mut a, low.1), count(&mut a, A)),
        (0, 1),
        "5: nothing"
    );
    assert_eq!(must(a.inventory()).gold, gold, "5: no penya");
    clear(&mut a);

    // ---- 6. a twin that is not one: silent, nothing used; each case differs from a real twin in ONE thing ----
    let same_sex = ("II_ARM_M_RAG_BOOTS_SET_18", "II_ARM_M_RAG_BOOTS06");
    let level_only = ("II_ARM_M_VAG_BOOTS02", "II_ARM_F_VAG_BOOTS04");
    for col in [
        "dwItemKind3",
        "dwParts",
        "dwItemLV",
        "dwAbilityMin",
        "dwAbilityMax",
    ] {
        assert_eq!(
            prop(same_sex.0, col),
            prop(same_sex.1, col),
            "same sex: {col}"
        );
    }
    assert_eq!(prop(same_sex.0, "dwItemSex"), prop(same_sex.1, "dwItemSex"));
    for col in [
        "dwItemKind3",
        "dwParts",
        "dwAbilityMin",
        "dwAbilityMax",
        "dwItemJob",
    ] {
        assert_eq!(
            prop(level_only.0, col),
            prop(level_only.1, col),
            "level only: {col}"
        );
    }
    assert_ne!(
        prop(level_only.0, "dwItemLV"),
        prop(level_only.1, "dwItemLV")
    );
    assert_ne!(
        prop(level_only.0, "dwItemSex"),
        prop(level_only.1, "dwItemSex")
    );
    // not armour: a fashion pair, a twin in every other field, its `dwLimitLevel1` "=" (NULL_ID) passing scroll B's
    // `< 61` test, so only `IK2_ARMOR / IK2_ARMORETC` refuses it
    let fashion = ("II_ARM_M_CLO_CAT01SUIT", "II_ARM_F_CLO_CAT01SUIT");
    assert_pair(fashion.0, fashion.1);
    assert_eq!(prop(fashion.0, "dwItemKind2"), "IK2_CLOTH");
    assert_eq!(
        (
            prop(fashion.0, "dwLimitLevel1"),
            prop(fashion.1, "dwLimitLevel1")
        ),
        ("=".to_owned(), "=".to_owned())
    );
    for (why, item, scroll, change) in [
        ("not armour", fashion.0, B, fashion.1),
        ("the same sex", same_sex.0, B, same_sex.1),
        ("another item level only", level_only.0, A, level_only.1),
        ("the same id", low.0, A, low.0),
        ("another part", low.0, A, "II_ARM_F_VAG_SUIT01"),
        ("a weapon", low.0, A, "II_WEA_AXE_RODNEY"),
    ] {
        let (t, s) = fresh(&mut a, item, scroll);
        let change = must(a.define(change));
        let mark = a.log.len();
        transy(&mut a, t, s, change, true);
        must(a.wait_ticks(2));
        assert!(texts(&a, mark).is_empty(), "6: {why}: silent");
        assert_eq!(
            (count(&mut a, item), count(&mut a, scroll)),
            (1, 1),
            "6: {why}: nothing"
        );
        clear(&mut a);
    }
    // no such item
    let (t, s) = fresh(&mut a, low.0, A);
    transy(&mut a, t, s, u32::MAX, true);
    must(a.wait_ticks(2));
    assert_eq!(
        (count(&mut a, low.0), count(&mut a, A)),
        (1, 1),
        "6: no such item"
    );
    clear(&mut a);
    // ---- 7. another scroll in the scroll's place: silent ----
    let (t, _) = fresh(&mut a, low.0, A);
    gm(&mut a, "/ci II_CHR_SYS_SCR_RESTATE 1");
    must(a.wait_ticks(2));
    let other = held_id(&a, "II_CHR_SYS_SCR_RESTATE");
    let change = must(a.define(low.1));
    transy(&mut a, t, other, change, true);
    must(a.wait_ticks(2));
    assert_eq!(
        (
            count(&mut a, low.1),
            count(&mut a, "II_CHR_SYS_SCR_RESTATE")
        ),
        (0, 1),
        "7: not a transy scroll"
    );
    clear(&mut a);

    // ---- 8. retail has no set rule: a set boot to the non-set twin of the same stats goes through ----
    let (set_m, plain_f) = ("II_ARM_M_RAG_BOOTS_SET_18", "II_ARM_F_RAG_BOOTS06");
    assert_pair(set_m, plain_f);
    let (t, s) = fresh(&mut a, set_m, B);
    let change = must(a.define(plain_f));
    transy(&mut a, t, s, change, true);
    must(a.wait_ticks(2));
    assert_eq!(count(&mut a, plain_f), 1, "8: set -> non-set");
    clear(&mut a);

    // ---- 9. a stack of two scrolls: one used ----
    gm(&mut a, &format!("/ci {} 1", low.0));
    gm(&mut a, &format!("/ci {A} 2"));
    must(a.wait_ticks(2));
    assert_eq!(count(&mut a, A), 2, "9: setup");
    let (t, s) = (held_id(&a, low.0), held_id(&a, A));
    let change = must(a.define(low.1));
    transy(&mut a, t, s, change, true);
    must(a.wait_ticks(2));
    assert_eq!(
        (count(&mut a, low.1), count(&mut a, A)),
        (1, 1),
        "9: one used"
    );
}

/// `ReStateOneLow` (`_Common/Mover.cpp:2035`): `v >= RESTATE_LOW + 15` loses 50, else back to 15.
fn low_rule(v: u32) -> (u32, u32) {
    if v >= 50 + 15 {
        (v - 50, 50)
    } else {
        (15, v - 15)
    }
}

#[test]
fn restate_low() {
    let Some(server) = common::start() else {
        return;
    };
    let refused = |a: &Actor<'_>| tid(a, "TID_GAME_DONOTUSE_RESTATE");
    // (scroll, index in [str, sta, dex, int]); the ids run STR, DEX, STA, INT
    let scrolls = [
        ("II_CHR_SYS_SCR_RESTATE_STR_LOW", 0usize),
        ("II_CHR_SYS_SCR_RESTATE_STA_LOW", 1),
        ("II_CHR_SYS_SCR_RESTATE_DEX_LOW", 2),
        ("II_CHR_SYS_SCR_RESTATE_INT_LOW", 3),
    ];
    let stats_of = |a: &mut Actor<'_>| {
        let d = must(a.detail());
        ([d.str, d.sta, d.dex, d.int], d.stat_points)
    };
    let use_one = |a: &mut Actor<'_>, scroll: &str| {
        gm(a, &format!("/ci {scroll} 1"));
        must(a.wait_ticks(2));
        let id = held_id(a, scroll);
        let mark = a.log.len();
        let _ = items::use_item(a, id);
        must(a.wait_ticks(3));
        texts(a, mark)
    };
    let mut n = 0;
    for (scroll, i) in scrolls {
        // every boundary of the rule: 16, 64, 65, 66, 95
        for raise in [1u32, 49, 50, 51, 80] {
            n += 1;
            let mut a = must(Actor::spawn(&server, &format!("Low{n}")));
            gm(&mut a, "/lv knight 100");
            let mut add = [0i32; 4];
            add[i] = i32::try_from(raise).unwrap();
            must(stats::spend(&mut a, add));
            // every pool lowered first, so the refill is seen: MP by a higher INT (`/stat` keeps the pools, the
            // maximum grows; not for the INT scroll, whose own drop clamps MP), HP by a death and a Resurrection
            // scroll (20 %), FP by a skill
            if i != 3 {
                let int = must(a.detail()).int;
                gm(&mut a, &format!("/stat int {}", int + 100));
            }
            must(combat::die(&mut a));
            gm(&mut a, "/ci II_SYS_SYS_SCR_RESURRECTION 1");
            must(combat::revive_scroll(&mut a));
            gm(&mut a, "/skilllevelAll");
            let blaze = must(a.define("SI_MER_SUP_BLAZINGSWORD"));
            let me = a.obj_id;
            must(combat::cast(&mut a, blaze, me, 60));
            let (s0, p0) = stats_of(&mut a);
            assert_eq!(s0[i], 15 + raise, "{scroll}: setup");
            let low = must(a.detail());
            assert!(
                low.hp < low.hp_max && low.fp < low.fp_max && (i == 3 || low.mp < low.mp_max),
                "{scroll}: setup: pools not lowered: HP {}/{} MP {}/{} FP {}/{}",
                low.hp,
                low.hp_max,
                low.mp,
                low.mp_max,
                low.fp,
                low.fp_max
            );
            let t = use_one(&mut a, scroll);
            let (s1, p1) = stats_of(&mut a);
            let (want, back) = low_rule(15 + raise);
            let mut expect = s0;
            expect[i] = want;
            assert_eq!(
                s1,
                expect,
                "{scroll} at {}: only its stat moves ({t:?})",
                15 + raise
            );
            assert_eq!(p1, p0 + back, "{scroll} at {}: the points", 15 + raise);
            assert_eq!(count(&mut a, scroll), 0, "{scroll}: used");
            let d = must(a.detail());
            assert_eq!(
                (d.hp, d.mp, d.fp),
                (d.hp_max, d.mp_max, d.fp_max),
                "{scroll}: the pools"
            );
            if raise == 80 {
                // a second one: 45 is under 65, back to 15
                let _ = use_one(&mut a, scroll);
                let (s2, p2) = stats_of(&mut a);
                assert_eq!((s2[i], p2), (15, p1 + 30), "{scroll}: twice");
            }
        }
        // the stat at 15 (another one raised): refused, the scroll kept, nothing moves
        n += 1;
        let mut a = must(Actor::spawn(&server, &format!("Low{n}")));
        gm(&mut a, "/lv knight 60");
        let mut add = [0i32; 4];
        add[(i + 1) % 4] = 10;
        must(stats::spend(&mut a, add));
        let before = stats_of(&mut a);
        let t = use_one(&mut a, scroll);
        assert!(
            t.iter().any(|(id, _)| *id == refused(&a)),
            "{scroll} at 15: DONOTUSE_RESTATE: {t:?}"
        );
        assert_eq!(stats_of(&mut a), before, "{scroll} at 15: nothing moves");
        assert_eq!(count(&mut a, scroll), 1, "{scroll} at 15: kept");
    }
    // beside the normal one-stat scroll: STR 95 -> 15 with 80 back there, 45 with 50 back here
    let mut a = must(Actor::spawn(&server, "LowVsFull"));
    gm(&mut a, "/lv knight 100");
    must(stats::spend(&mut a, [80, 0, 0, 0]));
    let (_, p0) = stats_of(&mut a);
    let _ = use_one(&mut a, "II_CHR_SYS_SCR_RESTATE_STR");
    let (s1, p1) = stats_of(&mut a);
    assert_eq!((s1[0], p1), (15, p0 + 80), "the normal scroll takes it all");
}

/// A ticket row of `ticket.inc`: `(item, world define, x, z)`.
fn ticket_rows() -> Vec<(String, String, f32, f32)> {
    read_text("ticket.inc")
        .lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split("//").next()?.split_whitespace().collect();
            (c.len() == 5).then(|| {
                (
                    c[0].to_owned(),
                    c[1].to_owned(),
                    c[2].parse().unwrap(),
                    c[4].parse().unwrap(),
                )
            })
        })
        .collect()
}

/// `layer.inc`'s `nExpand` of `world`.
fn expand_of(world: &str) -> i32 {
    read_text("layer.inc")
        .lines()
        .find_map(|l| {
            let c: Vec<&str> = l.split("//").next()?.split_whitespace().collect();
            (c.len() == 2 && c[0] == world).then(|| c[1].parse().unwrap())
        })
        .unwrap_or(0)
}

/// `DoUseItemInput{ MAKELONG( ITYPE_ITEM, objid ), text }`: the ticket window's layer.
fn use_input(a: &mut Actor<'_>, obj_id: u32, input: &str) -> Vec<(u32, Vec<String>)> {
    let mark = a.log.len();
    must(a.send(Out::DoUseItemInput(pb::DoUseItemInput {
        data: obj_id << 16,
        input: input.to_owned(),
    })));
    // two passes of 16 ticks: an arrival is checked by the pass too
    must(a.wait_ticks(40));
    texts(a, mark)
}

/// `(world, layer, x, z)`.
fn place(a: &mut Actor<'_>) -> (u32, i32, f32, f32) {
    let d = must(a.detail());
    let p = must(a.inspect_object(a.obj_id));
    (d.world, d.layer, p.x, p.z)
}

/// The item buff of `item` (`BUFF_ITEM` = kind 0).
fn item_buff(a: &mut Actor<'_>, item: &str) -> bool {
    let key = must(a.define(item));
    must(a.detail()).buffs.iter().any(|b| b.buff == key)
}

#[test]
fn ticket_worlds() {
    let Some(server) = common::start() else {
        return;
    };
    let rows = ticket_rows();
    eprintln!("ticket.inc: {rows:?}");
    assert_eq!(rows.len(), 5, "the data's tickets");
    let (k1, kw, kx, kz) = rows
        .iter()
        .find(|r| r.0 == "II_SYS_TICKET_KEBARAS001")
        .cloned()
        .unwrap();
    let kworld = {
        let a = must(Actor::spawn(&server, "TkProbe"));
        must(a.define(&kw))
    };
    assert_eq!(expand_of(&kw), 1, "Kebaras has one more layer");
    let minutes: i64 = prop(&k1, "dwAbilityMin").parse().unwrap();
    // `REPLACE( WI_WORLD_MADRIGAL, ( 6971.984, 100, 3336.884 ), REPLACE_FORCE, nDefaultLayer )`
    let home = (MADRIGAL, 0, 6971.984_f32, 3336.884_f32);
    let near = |p: (u32, i32, f32, f32), w: u32, l: i32, x: f32, z: f32| {
        p.0 == w && p.1 == l && (p.2 - x).abs() < 2.0 && (p.3 - z).abs() < 2.0
    };
    let limited = |a: &Actor<'_>| tid(a, "TID_GAME_LIMITED_USE");
    let must_stop = |a: &Actor<'_>| tid(a, "TID_GAME_MUST_STOP_OTHER_TICKET");

    // ---- T1: layer "0": Kebaras at the row's spot, the item buff, the keep time started, the ticket kept ----
    let mut a = must(Actor::spawn(&server, "Tk1"));
    gm(&mut a, &format!("/ci {k1} 1"));
    must(a.wait_ticks(2));
    let t = held_id(&a, &k1);
    let wall0 = elem(&mut a, &k1).unwrap().keep_time_at;
    assert_eq!(wall0, 0, "setup: a fresh ticket has no keep time");
    // T4 first: a plain use (no layer text) does nothing under `__AZRIA_1023`
    let _ = items::use_item(&mut a, t);
    must(a.wait_ticks(20));
    assert_eq!(place(&mut a).0, MADRIGAL, "T4: a plain use: nothing");
    assert_eq!(
        elem(&mut a, &k1).unwrap().keep_time_at,
        0,
        "T4: no keep time"
    );
    let tx = use_input(&mut a, t, "0");
    let p = place(&mut a);
    assert!(near(p, kworld, 0, kx, kz), "T1: {p:?} ({tx:?})");
    assert!(item_buff(&mut a, &k1), "T1: the ticket's buff");
    let keep = elem(&mut a, &k1).unwrap().keep_time_at;
    assert!(keep > 0, "T1: the keep time started");
    assert_eq!(count(&mut a, &k1), 1, "T1: a ticket is not used up");
    eprintln!("keep_time_at {keep} ({minutes} min)");

    // ---- T5: it stays (the pass finds ticket and buff) ----
    must(a.wait_ticks(100));
    assert_eq!(place(&mut a).0, kworld, "T5: stays");

    // ---- T8: another ticket while one runs: MUST_STOP ----
    let other = rows.iter().find(|r| r.1 != kw).unwrap().0.clone();
    gm(&mut a, &format!("/ci {other} 1"));
    must(a.wait_ticks(2));
    let o = held_id(&a, &other);
    let tx = use_input(&mut a, o, "0");
    assert!(
        tx.iter().any(|x| x.0 == must_stop(&a)),
        "T8: MUST_STOP: {tx:?}"
    );
    assert_eq!(place(&mut a).0, kworld, "T8: no move");

    // ---- T6: the same ticket again: back to Madrigal's spot, layer 0, the keep time unchanged ----
    let _ = use_input(&mut a, t, "0");
    let p = place(&mut a);
    assert!(near(p, home.0, home.1, home.2, home.3), "T6: {p:?}");
    assert!(!item_buff(&mut a, &k1), "T6: the buff gone");
    assert_eq!(
        elem(&mut a, &k1).unwrap().keep_time_at,
        keep,
        "T6: keep time unchanged"
    );

    // ---- T9: a second ticket of the same world while the first is started: LIMITED_USE, nothing started ----
    let same = rows
        .iter()
        .find(|r| r.1 == kw && r.0 != k1)
        .unwrap()
        .0
        .clone();
    gm(&mut a, &format!("/ci {same} 1"));
    must(a.wait_ticks(2));
    let s2 = held_id(&a, &same);
    let tx = use_input(&mut a, s2, "0");
    assert!(
        tx.iter().any(|x| x.0 == limited(&a)),
        "T9: LIMITED_USE: {tx:?}"
    );
    assert_eq!(
        elem(&mut a, &same).unwrap().keep_time_at,
        0,
        "T9: not started"
    );
    assert_eq!(place(&mut a).0, MADRIGAL, "T9: no move");

    // ---- T7: re-enter on the started ticket: Kebaras again, the keep time NOT restarted ----
    must(a.skip(60 * TPS));
    let _ = use_input(&mut a, t, "0");
    assert_eq!(place(&mut a).0, kworld, "T7: in again");
    assert_eq!(
        elem(&mut a, &k1).unwrap().keep_time_at,
        keep,
        "T7: not restarted"
    );

    // ---- T11: the keep time runs out inside: thrown out within a pass, the ticket kept but expired ----
    // the keep time is absolute: skip its whole length past it
    must(a.skip(u64::try_from(minutes).unwrap() * 60 * TPS));
    must(a.wait_ticks(2 * TPS as u32 + 40));
    let p = place(&mut a);
    assert!(
        near(p, home.0, home.1, home.2, home.3),
        "T11: out after expiry: {p:?}"
    );
    assert!(!item_buff(&mut a, &k1), "T11: no buff");
    assert_eq!(count(&mut a, &k1), 1, "T11: the ticket stays");
    let tx = use_input(&mut a, t, "0");
    assert!(
        tx.iter().any(|x| x.0 == tid(&a, "TID_GAME_ITEM_EXPIRED")),
        "T11: ITEM_EXPIRED: {tx:?}"
    );
    assert_eq!(place(&mut a).0, MADRIGAL, "T11: no move");

    // ---- T2 / T3: the layer text: -1 and atoi's forms go in, out of range does nothing ----
    for (n, input, layer) in [
        (2, "-1", Some(-1)),
        (3, " -1", Some(-1)),
        (4, "-1x", Some(-1)),
        (5, "abc", Some(0)),
        (6, "1", None),
        (7, "-2", None),
    ] {
        let mut b = must(Actor::spawn(&server, &format!("Tk{n}")));
        gm(&mut b, &format!("/ci {k1} 1"));
        must(b.wait_ticks(2));
        let id = held_id(&b, &k1);
        let tx = use_input(&mut b, id, input);
        let p = place(&mut b);
        match layer {
            Some(l) => assert!(
                near(p, kworld, l, kx, kz),
                "{input:?}: layer {l}: {p:?} ({tx:?})"
            ),
            None => {
                assert_eq!(p.0, MADRIGAL, "{input:?}: stays ({tx:?})");
                assert!(tx.is_empty(), "{input:?}: silent");
                assert!(!item_buff(&mut b, &k1), "{input:?}: no buff");
                // upstream's FIX (`item/ticket.rs`): the range before the keep time; retail started it here
                assert_eq!(
                    elem(&mut b, &k1).unwrap().keep_time_at,
                    0,
                    "{input:?}: keep time (FIX)"
                );
            }
        }
    }

    // ---- T13: without a ticket (a GM's teleport) the pass throws anybody out ----
    // by the `Replace` messages, never a fixed tick count: the pass runs every 16 ticks and may come at once
    let mut g = must(Actor::spawn(&server, "TkGm"));
    let mark = g.log.len();
    gm(&mut g, &format!("/teleport {kworld} {kx} {kz}"));
    assert!(
        replaced_into(&mut g, mark, kworld, 5 * TPS as u32),
        "T13: setup: the teleport landed in Kebaras"
    );
    let mark = g
        .log
        .iter()
        .rposition(|e| matches!(&e.msg, pb::server_msg::Msg::Replace(r) if r.world_id == kworld))
        .unwrap()
        + 1;
    // within two passes (32 ticks) after the arrival
    assert!(
        replaced_into(&mut g, mark, MADRIGAL, 40),
        "T13: thrown out to Madrigal"
    );
    must(g.wait_ticks(3));
    let p = place(&mut g);
    assert!(
        near(p, home.0, home.1, home.2, home.3),
        "T13: thrown out to the spot: {p:?}"
    );
}

/// Whether a `Replace` of `a` into `world` is in the log since `mark`, waiting up to `max` ticks for it.
fn replaced_into(a: &mut Actor<'_>, mark: usize, world: u32, max: u32) -> bool {
    let me = a.obj_id;
    let s = must(a.settle(mark, max, None, |_, ev| {
        ev.iter()
            .any(|e| {
                (e.obj_id == 0 || e.obj_id == me)
                    && matches!(&e.msg, pb::server_msg::Msg::Replace(r) if r.world_id == world)
            })
            .then(|| "replaced".to_owned())
    }));
    s.done()
}

/// Puts on the ride `item` (`DoEquipReq`): `"worn"` or `"tid N"`, or `"silent"` when nothing came in 20 s. The
/// server casts first and runs `IsEquipAble` when the cast ends (retail's earlier `IsUseItemReadyTime` refusal is
/// the CLIENT's: its only callers are in `Neuz/DPClient.cpp`), so a refusal also comes after the cast.
fn ride(a: &mut Actor<'_>, obj_id: u32) -> String {
    let mark = a.log.len();
    let me = a.obj_id;
    must(a.send(Out::DoEquipReq(pb::DoEquipReq { obj_id, part: -1 })));
    let s = must(a.settle(mark, 20 * TPS as u32, None, |_, ev| {
        ev.iter().find_map(|e| match &e.msg {
            pb::server_msg::Msg::DefinedText(t) => Some(format!("tid {}", t.tid)),
            pb::server_msg::Msg::DoEquipNtf(d) if e.obj_id == me && d.equip => {
                Some("worn".to_owned())
            }
            _ => None,
        })
    }));
    match s.outcome {
        ours_actor::Outcome::Done(w) => w,
        // a refusal after the cast vs a request that never arrived: the cast's `StateModeNtf` ON (flag 0) shows
        // the server took it
        _ if a.log[mark..].iter().any(|e| {
            e.obj_id == me && matches!(&e.msg, pb::server_msg::Msg::StateModeNtf(m) if m.flag == 0)
        }) =>
        {
            "cast, then silent".to_owned()
        }
        _ => "silent".to_owned(),
    }
}

#[test]
fn wings() {
    let Some(server) = common::start() else {
        return;
    };
    // the wing rows (`IK3_WING`): no job, sex or level of their own; `dwFlightLimit` 1
    let text = String::from_utf8_lossy(&std::fs::read(resource().join("propItem.txt")).unwrap())
        .into_owned();
    let wings: Vec<String> = text
        .lines()
        .map(|l| l.split('\t').map(str::trim).collect::<Vec<_>>())
        .filter(|r| r.len() > 8 && r[7] == "IK3_WING")
        .map(|r| r[1].to_owned())
        .collect();
    eprintln!("wings: {wings:?}");
    assert_eq!(wings.len(), 11, "the data's wings");
    for w in &wings {
        for col in ["dwItemJob", "dwItemSex", "dwLimitLevel1"] {
            assert_eq!(prop(w, col), "=", "{w}: {col}");
        }
        assert_eq!(prop(w, "dwFlightLimit"), "1", "{w}: flight level 1");
        assert_eq!(prop(w, "dwParts"), "PARTS_RIDE", "{w}: a ride");
    }
    let aircraft = |a: &Actor<'_>| format!("tid {}", tid(a, "TID_GAME_USEAIRCRAFT"));

    // ---- level 19: no flight level (`GetFlightLv()` is 1 from 20): USEAIRCRAFT; 20: worn ----
    let mut a = must(Actor::spawn(&server, "Wing19"));
    must(presets::apply(&mut a, "merc30field"));
    gm(&mut a, "/lv mercenary 19");
    assert_eq!(must(a.detail()).level, 19, "setup: level 19");
    gm(&mut a, &format!("/ci {} 1", wings[0]));
    must(a.wait_ticks(2));
    let w = held_id(&a, &wings[0]);
    assert_eq!(ride(&mut a, w), aircraft(&a), "level 19");
    assert!(
        items::find(&a, &wings[0], Some(true)).is_err(),
        "level 19: not worn"
    );
    gm(&mut a, "/lv mercenary 20");
    assert_eq!(must(a.detail()).level, 20, "setup: level 20");
    assert_eq!(ride(&mut a, w), "worn", "level 20");

    // ---- a second ride on a worn one: silent, the first stays ----
    gm(&mut a, &format!("/ci {} 1", wings[1]));
    must(a.wait_ticks(2));
    let w2 = held_id(&a, &wings[1]);
    assert_eq!(
        ride(&mut a, w2),
        "cast, then silent",
        "a second ride: cast, then refused"
    );
    assert!(
        items::find(&a, &wings[0], Some(true)).is_ok(),
        "the first stays worn"
    );

    // ---- every wing, a male Mercenary and a female Assist at 20: no job / sex rule ----
    for (name, sex, job) in [("WingM", 0u8, "mercenary"), ("WingF", 1, "assist")] {
        let mut b = must(Actor::spawn_as(&server, name, sex));
        must(presets::apply(&mut b, "merc30field"));
        gm(&mut b, &format!("/lv {job} 20"));
        for w in &wings {
            gm(&mut b, &format!("/ci {w} 1"));
            must(b.wait_ticks(2));
            let id = held_id(&b, w);
            assert_eq!(ride(&mut b, id), "worn", "{name}: {w}");
            let worn = must(items::find(&b, w, Some(true))).obj_id;
            must(items::unequip(&mut b, worn));
            must(b.wait_ticks(5));
        }
    }
}
