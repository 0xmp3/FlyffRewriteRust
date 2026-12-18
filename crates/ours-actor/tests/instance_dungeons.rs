//! Instance dungeons (test coverage plan, item 27; v14 `__INSTANCE_DUNGEON`, v15 `__15TH_INSTANCE_DUNGEON`, compiled
//! in V15 by `#if __VER >= 14` / `>= 15`, issue #18). Every expectation is written from retail V15's C++ (VS19
//! `Source`, quoted below) and from Resource files this test reads itself (`PartyDungeon.lua` with
//! `LuaFunc/InstanceDungeonBase.lua`, `World/WdMadrigal/WdMadrigal.rgn`, the dungeons' own `.rgn`), never from
//! upstream's port (`flyff-game/src/event/instance/*`); upstream's admin instance panel is read as the SUBJECT.
//!
//! Retail:
//! - **Entry** has no request: `CMover::ProcessRegion` (`_Common/Mover.cpp:2876-2888`) sees a walking (not flying)
//!   player in a portal region whose tele world is a dungeon world and calls `CInstanceDungeonHelper::
//!   EnteranceDungeon` (`_Common/InstanceDungeonBase.cpp:977-994`); a refusal pushes the player 0.5 back out.
//! - **The refusals, in order** (the order pinned where two causes meet: class before level, level before the
//!   disguise; the cooldown and the cap after them are not pinned): no party -> `TID_GAME_INSTANCE_PARTY` (`InstanceDungeonParty.cpp:38-46`); the class
//!   bit (`GetLegendChar`: normal 1, master 2, hero 4) not in `SetClass` -> `TID_GAME_INSTANCE_CLASS`, else a level
//!   outside `SetLevel` -> `TID_GAME_INSTANCE_LEVEL "%d %d"` (`CheckClassLevel`, `:508-537`); an `IK3_TEXT_DISGUISE`
//!   buff -> `TID_GAME_INSTANCE_DISGUISE02` (`TeleportToDungeon`, `:629-633`); a cooldown of THIS world bound to
//!   another dungeon id with time left -> `TID_GAME_INSTANCE_COOLTIME "%d %d"` (minutes, seconds; `:640-654`); more
//!   dungeons than `nMaxInstanceDungeon` -> `TID_GAME_INSTANCE_MAX` (`:693-699`).
//! - **The copy** is keyed by the party id (the dungeon id = the layer, `EnteranceDungeon` passes `m_idparty`): every
//!   member enters the same layer, another party its own. The player lands at the stage's `SetTeleportPos`, else the
//!   portal's tele position, plus `xRandom(4) - 2` on x and z (`:666-686`), and the counter goes up.
//! - **The cooldown** (`COOLTIME_INFO` per player and world, `SetDungeonCoolTimeInfo` `:301-323`): set on an entry
//!   when the player has none for that world or one of another dungeon id (`:683-684`: re-entering the live copy of
//!   the same party does not renew it); `GetCoolTime` = `SetCoolTime` (Ominous 30 min). Checked only against another
//!   dungeon id, so a member always gets back into his party's live copy. When a copy is destroyed its cooldowns lose
//!   their dungeon id (`ResetDungeonCoolTimeInfo`, `:325-335`) and then bind the same party too.
//! - **Leaving** (`CMover::Replace`, `Mover.cpp:2278-2286`): any replace from a dungeon world to a world that is none
//!   is a leave; `DecreasePlayerCount` (`:552-588`) destroys the copy at zero unless another member of the party
//!   stands in it.
//!
//! Stand-ins, named: `/lv <job> <n>` (levels, `/lv knight 70 1` a master), `/teleport 1 x z` near a portal and `/goto
//! x z` onto it (a step the region pass sees), `Actor::skip` (the cooldown's clock), `/ci` (the disguise item).
//!
//! - **Stages** (`SetInstanceDungeonKill`, `SetNextState`, `CreateMonster`): see `stages_to_the_boss`.
//! - **A party deleted** (fewer than two members): `CPartyMng::DeleteParty` destroys its copies
//!   (`DestroyAllDungeonByDungeonID`), the occupants are driven out: see `a_dissolved_party_loses_its_copy`.
//!   Upstream kept the copy (B123, fixed in `event/instance/leave.rs` `on_party_deleted`, `ours:` lines).
//!
//! - **The other ways out, the cap, every dungeon, the continents:** `ways_out` (a logout inside, a party leaver's
//!   three minutes, a death), `the_dungeon_cap`, `every_dungeon_entry`, `the_continents_spawn` (their own notes).
//!
//! Not covered: the channel refusal (`TID_GAME_INSTANCE_CHANNEL`: one channel here); retail's create round trip
//! (the first entry only asks the core server for the copy and moves the player on a later region pass: upstream's
//! `fidelity.instance_enter_immediate`, default on, enters at once); the push-back distance of a refusal; a flying
//! player on a portal; the delete of a party whose last online member logs out (the second `ours:` call,
//! `social/party/mod.rs` `on_logout`, written from `DPCoreClient.cpp:1040-1095`, not driven by a test); a second
//! removal re-arming the leaver's three minutes; the cooldown expiry purge (`UpdateDungeonCoolTimeInfo`, every 10th
//! update: not observable by a player); the boss skills (`MonsterSkill.lua`) and the dungeon monsters' aggro range
//! (`AIMonster.cpp`); what persists over a server restart (nothing in retail: the core server's memory; the test
//! server cannot restart on its home); the continents' own rules (`GetContinentIndex` and friends: names, revival).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^instance_dungeons::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_game::admin::queries::content::instances::{InstanceRow, InstancesPanel};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{combat, instance, items, party, world};

/// Ticks in one second, minute.
const SEC: u64 = 15;
const MINUTE: u64 = 60 * SEC;
/// `WI_WORLD_MADRIGAL`.
const MADRIGAL: u32 = 1;

fn resource() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19"))
}

/// A Resource file as text: UTF-16 LE when it starts with `ff fe`, else bytes as Latin-1-ish UTF-8 (the Lua is
/// EUC-KR with ASCII code).
fn text(file: &str) -> String {
    let b = std::fs::read(resource().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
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

/// Lua without its comments (`--[[ ... ]]` blocks and `--` lines).
fn lua_code(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("--") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        if after.starts_with("[[") {
            rest = after.find("]]").map_or("", |j| &after[j + 2..]);
        } else {
            rest = after.find('\n').map_or("", |j| &after[j..]);
        }
    }
    out.push_str(rest);
    out
}

/// One `AddDungeon` of `PartyDungeon.lua`, with `InstanceDungeonBase.lua`'s defaults.
#[derive(Debug, Clone)]
struct Dungeon {
    world_name: String,
    class: u32,
    min_level: u32,
    max_level: u32,
    cool_ms: u64,
    /// (state 0 / 1 / 2, `MI_*`, x, z)
    monsters: Vec<(u32, String, f32, f32)>,
}

/// `nMaxInstanceDungeon` and the dungeons.
fn dungeons() -> (u32, Vec<Dungeon>) {
    let base = lua_code(&text("LuaFunc/InstanceDungeonBase.lua"));
    let max = base
        .lines()
        .find_map(|l| l.trim().strip_prefix("nMaxInstanceDungeon"))
        .map(|r| r.trim().trim_start_matches('=').trim().parse().unwrap())
        .expect("nMaxInstanceDungeon");
    let code = lua_code(&text("PartyDungeon.lua"));
    let args = |line: &str| -> Vec<String> {
        let o = line.find('(').unwrap();
        let c = line.rfind(')').unwrap();
        line[o + 1..c]
            .split(',')
            .map(|t| t.trim().trim_matches('"').to_owned())
            .collect()
    };
    let num = |t: &str| -> u64 {
        // MIN(n) / SEC(n) / n
        if let Some(n) = t.strip_prefix("MIN(") {
            n.trim_end_matches(')').trim().parse::<u64>().unwrap() * 60_000
        } else if let Some(n) = t.strip_prefix("SEC(") {
            n.trim_end_matches(')').trim().parse::<u64>().unwrap() * 1000
        } else {
            t.parse().unwrap()
        }
    };
    let mut v: Vec<Dungeon> = Vec::new();
    for l in code.lines().map(str::trim) {
        if l.starts_with("AddDungeon") {
            v.push(Dungeon {
                world_name: args(l)[0].clone(),
                class: 65535,
                min_level: 1,
                max_level: 120,
                cool_ms: 30 * 60_000,
                monsters: Vec::new(),
            });
        } else if let Some(d) = v.last_mut() {
            if l.starts_with("SetClass") {
                d.class = args(l)
                    .iter()
                    .map(|c| match c.as_str() {
                        "CLASS_NORMAL" => 1,
                        "CLASS_MASTER" => 2,
                        "CLASS_HERO" => 4,
                        o => panic!("class {o}"),
                    })
                    .sum();
            } else if l.starts_with("SetLevel") {
                let a = args(l);
                d.min_level = a[0].parse().unwrap();
                d.max_level = a[1].parse().unwrap();
            } else if l.starts_with("SetCoolTime") {
                d.cool_ms = num(&args(l)[0].replace(' ', ""));
            } else if l.starts_with("SetMonster") {
                let a = args(l);
                let state = match a[0].as_str() {
                    "ID_NORMAL" => 0,
                    "ID_MIDBOSS" => 1,
                    "ID_BOSS" => 2,
                    o => panic!("state {o}"),
                };
                d.monsters.push((
                    state,
                    a[1].clone(),
                    a[3].parse().unwrap(),
                    a[5].parse().unwrap(),
                ));
            } else if l.starts_with("SetTeleportPos") {
                panic!(
                    "a SetTeleportPos is live in PartyDungeon.lua: this test assumes the portal's position"
                );
            }
        }
    }
    (max, v)
}

/// A `region3` portal of a `.rgn`: its rectangle and where it sends.
#[derive(Debug, Clone, Copy)]
struct Portal {
    rect: [f32; 4],
    tele_world: u32,
    tele: [f32; 3],
}

impl Portal {
    fn centre(&self) -> (f32, f32) {
        (
            (self.rect[0] + self.rect[2]) / 2.0,
            (self.rect[1] + self.rect[3]) / 2.0,
        )
    }
}

/// The `region3` lines with a tele world (`.rgn` fields: 11 the world, 12-14 its position, 15-18 the rectangle
/// left / top / right / bottom).
fn portals(rgn: &str) -> Vec<Portal> {
    text(rgn)
        .lines()
        .filter(|l| l.trim_start().starts_with("region3"))
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            let f = |i: usize| -> f32 { t[i].parse().unwrap() };
            let world: u32 = t[11].parse().unwrap();
            (world != 0).then(|| Portal {
                rect: [f(15), f(16), f(17), f(18)],
                tele_world: world,
                tele: [f(12), f(13), f(14)],
            })
        })
        .collect()
}

fn tid(a: &Actor<'_>, name: &str) -> i32 {
    i32::try_from(must(a.define(name))).unwrap()
}

/// The `DefinedText`s `a` got since `mark`: (tid, args).
fn texts(a: &Actor<'_>, mark: usize) -> Vec<(i32, Vec<String>)> {
    a.log[mark..]
        .iter()
        .filter(|e| e.obj_id == 0 || e.obj_id == a.obj_id)
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some((t.tid, t.args.clone())),
            _ => None,
        })
        .collect()
}

fn panel(a: &mut Actor<'_>) -> InstancesPanel {
    must(instance::panel(a))
}

fn row(p: &InstancesPanel, world: u32, party: u32) -> Option<InstanceRow> {
    p.rows
        .iter()
        .find(|r| r.world == world && r.party == party)
        .cloned()
}

/// (world, layer, party) of `a` now.
fn place(a: &mut Actor<'_>) -> (u32, i32, u32) {
    let d = must(a.detail());
    (d.world, d.layer, d.party_id)
}

/// Puts `a` a few metres south of `portal` in Madrigal (outside its rectangle).
fn near(a: &mut Actor<'_>, portal: &Portal) {
    let (x, _) = portal.centre();
    let z = portal.rect[1] - 8.0;
    must(a.gm(&format!("/teleport {MADRIGAL} {x} {z}")));
    let (w, _, _) = place(a);
    assert_eq!(w, MADRIGAL, "setup: {} in Madrigal", a.name);
}

/// Steps `a` onto `portal`: the world it ended in and the texts it got.
fn step(a: &mut Actor<'_>, portal: &Portal) -> (u32, Vec<(i32, Vec<String>)>) {
    let mark = a.log.len();
    let (x, z) = portal.centre();
    must(instance::step_on(a, x, z));
    must(a.wait_ticks(2));
    (place(a).0, texts(a, mark))
}

/// Expects `want` (with `args` when given) and that `a` stayed in Madrigal on layer 0.
fn refused(a: &mut Actor<'_>, portal: &Portal, want: &str, args: Option<&[String]>) {
    near(a, portal);
    let (world, t) = step(a, portal);
    let id = tid(a, want);
    let hit = t.iter().find(|(x, _)| *x == id);
    assert!(hit.is_some(), "{}: {want} expected, got {t:?}", a.name);
    if let Some(args) = args {
        assert_eq!(hit.unwrap().1, args, "{want}'s arguments");
    }
    assert_eq!(
        (world, place(a).1),
        (MADRIGAL, 0),
        "{}: refused by {want}, stays out",
        a.name
    );
}

/// Expects `want` and NOT `not` (a second cause that is checked later): the order of two refusals.
fn refused_first(a: &mut Actor<'_>, portal: &Portal, want: &str, not: &str) {
    near(a, portal);
    let (world, t) = step(a, portal);
    let (w, n) = (tid(a, want), tid(a, not));
    assert!(
        t.iter().any(|(x, _)| *x == w) && !t.iter().any(|(x, _)| *x == n),
        "{}: {want} before {not}, got {t:?}",
        a.name
    );
    assert_eq!(world, MADRIGAL, "{}: stays out", a.name);
}

/// Expects `a` to enter `portal`'s dungeon on its party's layer, near the portal's tele position.
fn enters(a: &mut Actor<'_>, portal: &Portal) {
    near(a, portal);
    let (world, t) = step(a, portal);
    let (w, layer, party) = place(a);
    assert_eq!(
        (world, w),
        (portal.tele_world, portal.tele_world),
        "{} enters {}: texts {t:?}",
        a.name,
        portal.tele_world
    );
    assert_eq!(
        i64::from(layer),
        i64::from(party),
        "{}: the layer is the party id",
        a.name
    );
    let d = must(a.detail());
    // xRandom(4) - 2: -2..=1 on each axis
    assert!(
        (d.x - portal.tele[0]).abs() <= 2.01 && (d.z - portal.tele[2]).abs() <= 2.01,
        "{} lands at the portal's tele position +-2: ({}, {}) vs {:?}",
        a.name,
        d.x,
        d.z,
        portal.tele
    );
}

/// Leaves the dungeon `a` stands in by its exit portal back to Madrigal.
fn leaves(a: &mut Actor<'_>, exit: &Portal) {
    let (world, t) = step(a, exit);
    assert_eq!(
        (world, place(a).1),
        (exit.tele_world, 0),
        "{} leaves by the exit portal: {t:?}",
        a.name
    );
}

/// Makes `members[1..]` join `members[0]`'s party (asserted).
fn party_of(members: &mut [&mut Actor<'_>]) -> u32 {
    let lead = members[0].character.0;
    for i in 1..members.len() {
        let c = members[i].character.0;
        must(party::invite(members[0], c));
        must(members[i].drain());
        must(party::accept(members[i], lead));
    }
    let id = place(members[0]).2;
    assert!(id > 0, "setup: a party");
    for m in members.iter_mut() {
        assert_eq!(place(m).2, id, "setup: {} in party {id}", m.name);
    }
    id
}

fn level(a: &mut Actor<'_>, line: &str, want: u32) {
    must(a.gm(line));
    assert_eq!(must(a.detail()).level, want, "setup: {} {line}", a.name);
}

#[test]
fn entry_rules_and_cooldown() {
    let Some(server) = common::start() else {
        return;
    };
    let (max, list) = dungeons();
    eprintln!("nMaxInstanceDungeon {max}; {} dungeons", list.len());
    for d in &list {
        eprintln!("  {d:?}");
    }
    let ominous = list
        .iter()
        .find(|d| d.world_name == "WI_INSTANCE_OMINOUS")
        .unwrap()
        .clone();
    let rustia = list
        .iter()
        .find(|d| d.world_name == "WI_INSTANCE_RUSTIA")
        .unwrap()
        .clone();
    assert_eq!(ominous.class, 1, "Ominous: CLASS_NORMAL only");
    assert!(rustia.max_level < 130, "Rustia has a level cap to test");

    let mut ann = must(Actor::spawn(&server, "Ann"));
    let w_ominous = must(ann.define("WI_INSTANCE_OMINOUS"));
    let w_rustia = must(ann.define("WI_INSTANCE_RUSTIA"));
    let madrigal = portals("World/WdMadrigal/WdMadrigal.rgn");
    let to = |w: u32| *madrigal.iter().find(|p| p.tele_world == w).unwrap();
    let (p_ominous, p_rustia) = (to(w_ominous), to(w_rustia));
    let exit = *portals("World/DuOminous/DuOminous.rgn")
        .iter()
        .find(|p| p.tele_world == MADRIGAL)
        .expect("Ominous's exit portal");
    eprintln!("portals: ominous {p_ominous:?}, rustia {p_rustia:?}, exit {exit:?}");

    let mut ben = must(Actor::spawn(&server, "Ben"));
    let mut sol = must(Actor::spawn(&server, "Sol"));
    let mut mas = must(Actor::spawn(&server, "Mas"));
    let mut old = must(Actor::spawn(&server, "Old"));
    let mut dis = must(Actor::spawn(&server, "Dis"));
    let mut cid = must(Actor::spawn(&server, "Cid"));
    let mut dee = must(Actor::spawn(&server, "Dee"));
    let mut mhi = must(Actor::spawn(&server, "Mhi"));
    for a in [&mut ann, &mut ben, &mut sol, &mut dis, &mut cid, &mut dee] {
        level(a, "/lv mercenary 60", 60);
    }
    // a second job (a first job stops at 60), still CLASS_NORMAL
    level(
        &mut old,
        &format!("/lv knight {}", rustia.max_level + 1),
        rustia.max_level + 1,
    );
    must(mas.gm("/lv knight 70 1")); // TextCmd_Level legend 1: the master
    assert_eq!(
        must(mas.detail()).job,
        must(mas.define("JOB_KNIGHT_MASTER")),
        "setup: Mas a master"
    );
    // a master ABOVE Rustia's maximum: two causes, for the order of `CheckClassLevel`
    must(mhi.gm(&format!("/lv knight {} 1", rustia.max_level + 1)));
    let d = must(mhi.detail());
    assert_eq!(
        (d.job, d.level),
        (must(mhi.define("JOB_KNIGHT_MASTER")), rustia.max_level + 1),
        "setup: Mhi a master above Rustia's maximum"
    );

    // ---- no party: TID_GAME_INSTANCE_PARTY ----
    assert_eq!(place(&mut sol).2, 0, "setup: Sol in no party");
    refused(&mut sol, &p_ominous, "TID_GAME_INSTANCE_PARTY", None);
    assert!(
        panel(&mut sol).rows.is_empty(),
        "no copy made for a refusal"
    );

    // one party for every other refusal, so each has one cause
    let p1 = party_of(&mut [&mut ann, &mut ben, &mut mas, &mut old, &mut dis, &mut mhi]);

    // ---- the class bit: a master at a CLASS_NORMAL dungeon ----
    refused(&mut mas, &p_ominous, "TID_GAME_INSTANCE_CLASS", None);
    // ---- the level: one above Rustia's maximum, with the range as arguments ----
    refused(
        &mut old,
        &p_rustia,
        "TID_GAME_INSTANCE_LEVEL",
        Some(&[rustia.min_level.to_string(), rustia.max_level.to_string()]),
    );
    // ---- a disguise buff (IK3_TEXT_DISGUISE) ----
    must(dis.gm("/ci II_SYS_SYS_GM_DIS_AIBATT1 1"));
    let item = must(items::find(&dis, "II_SYS_SYS_GM_DIS_AIBATT1", None));
    must(items::use_item(&mut dis, item.obj_id));
    must(dis.wait_ticks(2));
    refused(&mut dis, &p_ominous, "TID_GAME_INSTANCE_DISGUISE02", None);

    // ---- the order, where two causes meet (`CheckClassLevel` class first, then level; `TeleportToDungeon` the
    // disguise after `CheckClassLevel`) ----
    refused_first(
        &mut mhi,
        &p_rustia,
        "TID_GAME_INSTANCE_CLASS",
        "TID_GAME_INSTANCE_LEVEL",
    );
    must(old.gm("/ci II_SYS_SYS_GM_DIS_AIBATT1 1"));
    let item = must(items::find(&old, "II_SYS_SYS_GM_DIS_AIBATT1", None));
    must(items::use_item(&mut old, item.obj_id));
    must(old.wait_ticks(2));
    refused_first(
        &mut old,
        &p_rustia,
        "TID_GAME_INSTANCE_LEVEL",
        "TID_GAME_INSTANCE_DISGUISE02",
    );
    assert!(
        panel(&mut ann).rows.is_empty(),
        "no copy made for the refusals"
    );

    // ---- the control: a member enters, then a second one the same copy ----
    enters(&mut ann, &p_ominous);
    let r = row(&panel(&mut ann), w_ominous, p1).expect("P1's copy of Ominous");
    assert_eq!(
        (r.state, r.player_count, r.kill_count),
        ("normal", 1, 0),
        "a fresh copy: {r:?}"
    );
    enters(&mut ben, &p_ominous);
    assert_eq!(place(&mut ben).1, place(&mut ann).1, "the same layer");
    assert_eq!(
        row(&panel(&mut ann), w_ominous, p1).unwrap().player_count,
        2,
        "two counted"
    );

    // ---- another party: its own copy ----
    let p2 = party_of(&mut [&mut cid, &mut dee]);
    enters(&mut cid, &p_ominous);
    assert_ne!(
        place(&mut cid).1,
        place(&mut ann).1,
        "another party, another layer"
    );
    let p = panel(&mut ann);
    assert!(
        row(&p, w_ominous, p1).is_some() && row(&p, w_ominous, p2).is_some(),
        "two copies: {p:?}"
    );

    // ---- leaving: the counter goes down, the copy stays while a member is inside ----
    // time between Ben's first entry and his re-entry: a re-entry that renewed the cooldown would show below
    must(ben.skip(5 * MINUTE));
    leaves(&mut ben, &exit);
    let r = row(&panel(&mut ann), w_ominous, p1).expect("kept while Ann is inside");
    assert_eq!(r.player_count, 1, "Ben's leave counted: {r:?}");
    // his cooldown runs, but it is bound to his party's copy, which still stands: back in
    enters(&mut ben, &p_ominous);
    assert_eq!(place(&mut ben).1, place(&mut ann).1, "the same copy again");
    assert_eq!(
        row(&panel(&mut ann), w_ominous, p1).unwrap().player_count,
        2,
        "counted again"
    );

    // ---- the last one out destroys the copy ----
    leaves(&mut ben, &exit);
    assert!(
        row(&panel(&mut ann), w_ominous, p1).is_some(),
        "Ann is still inside"
    );
    leaves(&mut ann, &exit);
    must(ann.wait_ticks(2));
    assert!(
        row(&panel(&mut ann), w_ominous, p1).is_none(),
        "destroyed with nobody inside"
    );

    // ---- now the cooldown binds the same party too, counted from Ben's FIRST entry ----
    must(ben.skip(10 * MINUTE));
    near(&mut ben, &p_ominous);
    let (world, t) = step(&mut ben, &p_ominous);
    assert_eq!(world, MADRIGAL, "Ben refused: {t:?}");
    let cool = tid(&ben, "TID_GAME_INSTANCE_COOLTIME");
    let args = &t
        .iter()
        .find(|(x, _)| *x == cool)
        .unwrap_or_else(|| panic!("COOLTIME expected: {t:?}"))
        .1;
    let (m, s): (u64, u64) = (args[0].parse().unwrap(), args[1].parse().unwrap());
    // 15 minutes and a few seconds of steps since the first entry: 14 min and most of a minute left (a renewed
    // cooldown would leave 19)
    let total = ominous.cool_ms / 60_000;
    assert_eq!(
        (m, (30..60).contains(&s)),
        (total - 16, true),
        "the time left from the first entry: {args:?}"
    );
    refused(&mut ann, &p_ominous, "TID_GAME_INSTANCE_COOLTIME", None);

    // ---- a cooldown of another party's copy: refused even at a live copy of the new party ----
    must(party::leave(&mut ben));
    assert_eq!(place(&mut ben).2, 0, "setup: Ben left P1");
    let ben_c = ben.character.0;
    must(party::invite(&mut cid, ben_c));
    must(ben.drain());
    must(party::accept(&mut ben, cid.character.0));
    assert_eq!(place(&mut ben).2, p2, "setup: Ben in P2");
    refused(&mut ben, &p_ominous, "TID_GAME_INSTANCE_COOLTIME", None);
    // the control: P2's member without a cooldown gets into P2's copy
    enters(&mut dee, &p_ominous);
    assert_eq!(place(&mut dee).1, place(&mut cid).1, "P2's copy");

    // ---- the cooldown over: both in again; P1 gets a fresh copy ----
    must(ben.skip(16 * MINUTE));
    enters(&mut ben, &p_ominous);
    assert_eq!(place(&mut ben).1, place(&mut cid).1, "Ben into P2's copy");
    enters(&mut ann, &p_ominous);
    let r = row(&panel(&mut ann), w_ominous, p1).expect("a new copy for P1");
    assert_eq!(
        (r.state, r.player_count, r.kill_count),
        ("normal", 1, 0),
        "fresh: {r:?}"
    );
    let _ = max;
}

/// The objects of prop `mover` in `a`'s view, nearest `(x, z)` first.
fn seen_of(a: &mut Actor<'_>, mover: &str, x: f32, z: f32) -> Vec<(u32, f32)> {
    let prop = must(a.define(mover));
    let mut v: Vec<(u32, f32)> = world::in_view(a)
        .into_iter()
        .filter(|(_, s)| s.kind == "npc" && s.prop == prop)
        .map(|(id, s)| (id, ((s.x - x).powi(2) + (s.z - z).powi(2)).sqrt()))
        .collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

/// Goes to `(x, z)` inside the dungeon (`/goto`, same world and layer) and returns the `mover` standing there
/// (within 5 m of the script's position: the stage's own spawn).
fn stage_monster(a: &mut Actor<'_>, mover: &str, x: f32, z: f32) -> u32 {
    must(a.gm(&format!("/goto {x} {z}")));
    must(a.wait_ticks(3));
    let v = seen_of(a, mover, x, z);
    match v.first() {
        Some(&(id, d)) if d < 5.0 => id,
        _ => panic!(
            "{mover} not spawned at ({x}, {z}): {v:?}; near: {:?}",
            world::near_names(a, (x, z), 8)
        ),
    }
}

fn state_name(s: u32) -> &'static str {
    ["normal", "mid_boss", "boss"][s as usize]
}

/// The stages (`SetInstanceDungeonKill`, `InstanceDungeonBase.cpp:779-791`; `SetNextState`, `:459-493`;
/// `CreateMonster`, `:590-621`; the first state skips stages without monsters, `CreateDungeonLayer` `:131-135`):
/// a player's kill of a monster of the CURRENT stage counts; at the stage's `SetMonster` count the next stage
/// spawns its monsters (no `SetTeleportPos` in the data: nobody is moved); after the boss nothing more happens
/// (`SetNextState`'s `else`: a log line only, no reward, no kick).
#[test]
fn stages_to_the_boss() {
    let Some(server) = common::start() else {
        return;
    };
    let (_, list) = dungeons();
    let mut ann = must(Actor::spawn(&server, "Ann"));
    let mut ben = must(Actor::spawn(&server, "Ben"));
    for a in [&mut ann, &mut ben] {
        level(a, "/lv mercenary 60", 60);
    }
    let madrigal = portals("World/WdMadrigal/WdMadrigal.rgn");
    let p1 = party_of(&mut [&mut ann, &mut ben]);
    must(ann.gm("/ud"));
    must(ann.gm("/ok")); // one-hit kills: the kills are the player's own swings

    // the first state of each dungeon skips the stages without monsters (Rustia: none at ID_NORMAL)
    for d in &list {
        let first = (0..=2)
            .find(|s| d.monsters.iter().any(|m| m.0 == *s))
            .unwrap();
        eprintln!("{}: first state {}", d.world_name, state_name(first));
    }
    let rustia = list
        .iter()
        .find(|d| d.world_name == "WI_INSTANCE_RUSTIA")
        .unwrap();
    assert!(
        !rustia.monsters.iter().any(|m| m.0 == 0),
        "the data: Rustia has no ID_NORMAL monsters"
    );
    let w_rustia = must(ann.define("WI_INSTANCE_RUSTIA"));
    let p_rustia = *madrigal.iter().find(|p| p.tele_world == w_rustia).unwrap();
    enters(&mut ben, &p_rustia);
    let r = row(&panel(&mut ann), w_rustia, p1).expect("P1's Rustia");
    assert_eq!(
        r.state, "mid_boss",
        "Rustia starts at its first stage with monsters: {r:?}"
    );
    let exit_r = *portals("World/DuRustia/DuRustia.rgn")
        .iter()
        .find(|p| p.tele_world == MADRIGAL)
        .expect("Rustia's exit");
    leaves(&mut ben, &exit_r);

    // ---- Ominous, stage by stage ----
    let ominous = list
        .iter()
        .find(|d| d.world_name == "WI_INSTANCE_OMINOUS")
        .unwrap()
        .clone();
    let w = must(ann.define("WI_INSTANCE_OMINOUS"));
    let p_ominous = *madrigal.iter().find(|p| p.tele_world == w).unwrap();
    enters(&mut ann, &p_ominous);
    let layer = place(&mut ann).1;

    // a kill of a monster of no stage counts nothing (`IsNowStateMonster`): an Aibatt spawned in the copy
    let stage_props: Vec<u32> = ominous
        .monsters
        .iter()
        .map(|m| must(ann.define(&m.1)))
        .collect();
    let other_name = "MI_AIBATT1";
    assert!(
        !stage_props.contains(&must(ann.define(other_name))),
        "setup: no stage monster"
    );
    let (ids, _) = must(combat::spawn(&mut ann, other_name, 1, false));
    must(combat::kill(&mut ann, ids[0]));
    let r = row(&panel(&mut ann), w, p1).unwrap();
    assert_eq!(
        (r.state, r.kill_count),
        ("normal", 0),
        "{other_name} is no stage monster: {r:?}"
    );

    // the log mark before the boss's kill and the boss's id: what spawns from its death on is checked after
    let mut boss: Option<(usize, u32)> = None;
    for stage in 0..=2u32 {
        let mons: Vec<_> = ominous
            .monsters
            .iter()
            .filter(|m| m.0 == stage)
            .cloned()
            .collect();
        assert!(!mons.is_empty(), "Ominous has every stage");
        for (i, (_, mover, x, z)) in mons.iter().enumerate() {
            let r = row(&panel(&mut ann), w, p1).unwrap();
            assert_eq!(
                (r.state, r.kill_count),
                (state_name(stage), u32::try_from(i).unwrap()),
                "before {mover}: {r:?}"
            );
            let id = stage_monster(&mut ann, mover, *x, *z);
            if stage == 2 {
                boss = Some((ann.log.len(), id));
            }
            must(combat::kill(&mut ann, id));
            must(ann.wait_ticks(2));
        }
        let (wd, l, _) = place(&mut ann);
        assert_eq!((wd, l), (w, layer), "nobody moved at a stage change");
        let r = row(&panel(&mut ann), w, p1).expect("the copy stays");
        if stage < 2 {
            assert_eq!(
                (r.state, r.kill_count),
                (state_name(stage + 1), 0),
                "after the {} stage: {r:?}",
                state_name(stage)
            );
            // the next stage's monsters stand at their script positions (checked when the loop reaches them)
        } else {
            eprintln!("after the boss: {r:?}");
        }
    }
    // ---- after the boss: nothing more spawns, nobody is moved, the copy stays ----
    let (mark, boss_id) = boss.expect("the boss was killed");
    must(ann.wait_ticks(30));
    let spawned: Vec<u32> = ann.log[mark..]
        .iter()
        .filter(|e| e.obj_id != boss_id)
        .filter_map(|e| match &e.msg {
            Msg::SpawnNpc(s) => s.obj.as_ref().map(|o| o.index),
            _ => None,
        })
        .filter(|p| stage_props.contains(p))
        .collect();
    assert!(
        spawned.is_empty(),
        "no stage monster after the boss: {spawned:?}"
    );
    assert_eq!(place(&mut ann).0, w, "no kick after the boss");
    assert!(row(&panel(&mut ann), w, p1).is_some(), "the copy stays");
}

/// B123: a party that dissolves while a member stands in its copy. Retail `CDPCoreClient::OnRemovePartyMember`
/// (`WORLDSERVER/DPCoreClient.cpp:933-956`): fewer than two members -> `CPartyMng::DeleteParty` ->
/// `CInstanceDungeonParty::DestroyAllDungeonByDungeonID( uPartyId )` (`_Common/party.cpp:950-954`) ->
/// `DestroyDungeon` (the layer invalidated, `ResetDungeonCoolTimeInfo`) -> the layer's `DriveOut` -> `GoOut` (the
/// marking position, `InstanceDungeonBase.cpp:1009-1012`).
#[test]
fn a_dissolved_party_loses_its_copy() {
    let Some(server) = common::start() else {
        return;
    };
    let mut ann = must(Actor::spawn(&server, "Ann"));
    let mut ben = must(Actor::spawn(&server, "Ben"));
    for a in [&mut ann, &mut ben] {
        level(a, "/lv mercenary 60", 60);
    }
    let w = must(ann.define("WI_INSTANCE_OMINOUS"));
    let madrigal = portals("World/WdMadrigal/WdMadrigal.rgn");
    let p_ominous = *madrigal.iter().find(|p| p.tele_world == w).unwrap();
    let exit = *portals("World/DuOminous/DuOminous.rgn")
        .iter()
        .find(|p| p.tele_world == MADRIGAL)
        .unwrap();
    let p1 = party_of(&mut [&mut ann, &mut ben]);
    enters(&mut ann, &p_ominous);
    assert!(row(&panel(&mut ann), w, p1).is_some(), "setup: the copy");

    // Ben (outside) leaves: two members become one, the party is deleted
    must(party::leave(&mut ben));
    must(ann.drain());
    assert_eq!(place(&mut ann).2, 0, "setup: the party is gone for Ann too");
    must(ann.wait_ticks(5));
    assert!(
        row(&panel(&mut ann), w, p1).is_none(),
        "the dissolved party's copy is destroyed: {:?}",
        panel(&mut ann)
    );
    // the layer drives its occupants out to their marking position (the exit portal's target)
    let mut out = false;
    for _ in 0..60 {
        must(ann.wait_ticks(1));
        if place(&mut ann).0 == exit.tele_world {
            out = true;
            break;
        }
    }
    let d = must(ann.detail());
    assert!(
        out && (d.x - exit.tele[0]).abs() < 1.0 && (d.z - exit.tele[2]).abs() < 1.0,
        "Ann driven out to the exit's target {:?}: world {} ({}, {})",
        exit.tele,
        d.world,
        d.x,
        d.z
    );

    // the destroy is audited like any other (`DestroyDungeonLayer` logs each destroyed layer), here by Ben, the
    // member whose leave dissolved the party
    let dir = server.home().join("logs/audit");
    assert!(
        flyff_db::audit::sync_dir(&dir, std::time::Duration::from_secs(5)),
        "the audit writer answered"
    );
    let lines: Vec<serde_json::Value> = flyff_db::audit::read_lines(&dir)
        .iter()
        .filter_map(|l| serde_json::from_str(l).ok())
        .filter(|v: &serde_json::Value| {
            v["ev"] == "instance.destroy" && v["data"]["party"] == serde_json::json!(p1)
        })
        .collect();
    assert_eq!(
        lines.len(),
        1,
        "one instance.destroy for P1's copy: {lines:?}"
    );
    assert_eq!(
        lines[0]["chr"],
        serde_json::json!(ben.character.0),
        "by Ben: {:?}",
        lines[0]
    );

    // the destroy keeps the cooldowns (`ResetDungeonCoolTimeInfo` only unbinds them from the party): Ann's binds her
    // next party. The unbinding itself cannot be seen here: it matters only to the same party, and a deleted party's
    // id never comes back (the party counter only goes up); `entry_rules_and_cooldown` sees it after a last leave.
    let p2 = party_of(&mut [&mut ann, &mut ben]);
    assert_ne!(p2, p1, "setup: a new party");
    refused(&mut ann, &p_ominous, "TID_GAME_INSTANCE_COOLTIME", None);
    // the control: Ben never entered, no cooldown
    enters(&mut ben, &p_ominous);
}

/// The rectangle of the `.rgn` `region3` whose key (field 19) is `key` (a revival region: `"harmonin"`).
fn region_rect(rgn: &str, key: &str) -> [f32; 4] {
    let want = format!("\"{key}\"");
    text(rgn)
        .lines()
        .filter(|l| l.trim_start().starts_with("region3"))
        .find_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            (t[19] == want).then(|| {
                let f = |i: usize| -> f32 { t[i].parse().unwrap() };
                [f(15), f(16), f(17), f(18)]
            })
        })
        .unwrap_or_else(|| panic!("no region {key} in {rgn}"))
}

/// The other ways out:
/// - **A logout inside** (`CUserMng::DestroyPlayer`, `WORLDSERVER/User.cpp:4143-4159`: `GoOut`, which leaves the
///   copy; `CDPDatabaseClient::OnJoin`, `DPDatabaseClient.cpp:989-1008, 1235-1241`: never placed in a dungeon world,
///   `GoOut` to the marking position): the copy counts one less; the re-join is outside at the marking position, the
///   exit portal's target nearest the entry (`SetLeaveMarkingPos`, `InstanceDungeonBase.cpp:715-738`).
/// - **A member leaving the party inside** (`CParty::DeleteMember` -> `SetPartyLeaveTime`, three minutes;
///   `CInstanceDungeonParty::Process`, `InstanceDungeonParty.cpp:74-97`: when due and the layer is not his party's,
///   `GoOut`): out after three minutes, not before; the members stay.
/// - **A death** (no dungeon code: the lodestar revival goes to the world's `revival` key, `"harmonin"` in
///   `DuOminous.wld`, a region of Madrigal; that replace out of a dungeon world is a leave, `Mover.cpp:2278-2286`).
#[test]
fn ways_out() {
    let Some(server) = common::start() else {
        return;
    };
    let mut ann = must(Actor::spawn(&server, "Ann"));
    let mut ben = must(Actor::spawn(&server, "Ben"));
    let mut cal = must(Actor::spawn(&server, "Cal"));
    for a in [&mut ann, &mut ben, &mut cal] {
        level(a, "/lv mercenary 60", 60);
    }
    let w = must(ann.define("WI_INSTANCE_OMINOUS"));
    let madrigal = portals("World/WdMadrigal/WdMadrigal.rgn");
    let p_ominous = *madrigal.iter().find(|p| p.tele_world == w).unwrap();
    let exit = *portals("World/DuOminous/DuOminous.rgn")
        .iter()
        .find(|p| p.tele_world == MADRIGAL)
        .unwrap();
    let wld = text("World/DuOminous/DuOminous.wld");
    assert!(
        wld.lines().any(|l| l.trim() == "revival 1 \"harmonin\""),
        "the data: DuOminous revives at \"harmonin\""
    );
    let harmonin = region_rect("World/WdMadrigal/WdMadrigal.rgn", "harmonin");
    let p1 = party_of(&mut [&mut ann, &mut ben, &mut cal]);
    for a in [&mut ann, &mut ben, &mut cal] {
        enters(a, &p_ominous);
    }
    assert_eq!(row(&panel(&mut ann), w, p1).unwrap().player_count, 3);

    // ---- a logout inside: counted out; the re-join is outside at the marking position ----
    must(ann.leave());
    drop(ann);
    must(ben.wait_ticks(2));
    assert_eq!(
        row(&panel(&mut ben), w, p1).unwrap().player_count,
        2,
        "the logout counted as a leave"
    );
    let mut ann = must(Actor::spawn(&server, "Ann"));
    assert!(ann.rejoined, "setup: Ann re-joined");
    must(ann.wait_ticks(5));
    let d = must(ann.detail());
    assert_eq!(
        (d.world, d.layer),
        (exit.tele_world, 0),
        "re-joined outside, not in the dungeon"
    );
    assert!(
        (d.x - exit.tele[0]).abs() < 1.0 && (d.z - exit.tele[2]).abs() < 1.0,
        "at the marking position {:?}: ({}, {})",
        exit.tele,
        d.x,
        d.z
    );

    // ---- a member leaves the party inside: three minutes, then out; the others stay ----
    must(party::leave(&mut ben));
    assert_eq!(place(&mut ben).2, 0, "setup: Ben left the party");
    assert_eq!(place(&mut cal).2, p1, "setup: the party stays (Ann, Cal)");
    must(ben.skip(170 * SEC));
    must(ben.wait_ticks(2 * u32::try_from(SEC).unwrap()));
    assert_eq!(
        place(&mut ben).0,
        w,
        "Ben still inside before three minutes"
    );
    must(ben.skip(15 * SEC));
    must(ben.wait_ticks(2 * u32::try_from(SEC).unwrap()));
    let d = must(ben.detail());
    assert_eq!(
        (d.world, d.layer),
        (exit.tele_world, 0),
        "Ben out after three minutes"
    );
    assert!(
        (d.x - exit.tele[0]).abs() < 1.0 && (d.z - exit.tele[2]).abs() < 1.0,
        "to his marking position: ({}, {})",
        d.x,
        d.z
    );
    assert_eq!(place(&mut cal).0, w, "Cal, still a member, stays");
    assert_eq!(
        row(&panel(&mut cal), w, p1).unwrap().player_count,
        1,
        "Ben's kick counted"
    );

    // ---- a death: the lodestar revival goes to Madrigal's harmonin region, a leave (the last: destroyed) ----
    must(combat::die(&mut cal));
    must(combat::revive_lodestar(&mut cal));
    must(cal.wait_ticks(3));
    let d = must(cal.detail());
    assert_eq!(
        (d.world, d.layer),
        (MADRIGAL, 0),
        "revived out of the dungeon"
    );
    assert!(
        d.x >= harmonin[0] - 1.0
            && d.x <= harmonin[2] + 1.0
            && d.z >= harmonin[1] - 1.0
            && d.z <= harmonin[3] + 1.0,
        "in the harmonin region {harmonin:?}: ({}, {})",
        d.x,
        d.z
    );
    assert!(
        row(&panel(&mut cal), w, p1).is_none(),
        "the last one out: the copy destroyed"
    );
}

/// The cap (`TeleportToDungeon`, `InstanceDungeonBase.cpp:688-699`): a copy that does not exist yet is made only
/// while the copies of EVERY dungeon number less than `nMaxInstanceDungeon` (`m_nIDLayerNum`, one per created layer,
/// `CreateDungeonLayer` / `DestroyDungeonLayer`), else `TID_GAME_INSTANCE_MAX`; a member of a party whose copy
/// exists still gets in; a destroyed copy frees a place.
#[test]
fn the_dungeon_cap() {
    let Some(server) = common::start() else {
        return;
    };
    let (max, _) = dungeons();
    let first = must(Actor::spawn(&server, "CapProbe"));
    let w = must(first.define("WI_INSTANCE_OMINOUS"));
    let w_rustia = must(first.define("WI_INSTANCE_RUSTIA"));
    drop(first);
    let madrigal = portals("World/WdMadrigal/WdMadrigal.rgn");
    let p_ominous = *madrigal.iter().find(|p| p.tele_world == w).unwrap();
    let p_rustia = *madrigal.iter().find(|p| p.tele_world == w_rustia).unwrap();
    let exit = *portals("World/DuOminous/DuOminous.rgn")
        .iter()
        .find(|p| p.tele_world == MADRIGAL)
        .unwrap();
    // max parties of two; the first half into Ominous, the rest into Rustia (the cap counts every dungeon)
    let mut v: Vec<(Actor<'_>, Actor<'_>)> = Vec::new();
    for i in 0..=max {
        let mut a = must(Actor::spawn(&server, &format!("Cap{i}a")));
        let mut b = must(Actor::spawn(&server, &format!("Cap{i}b")));
        level(&mut a, "/lv mercenary 60", 60);
        party_of(&mut [&mut a, &mut b]);
        v.push((a, b));
    }
    for (i, (a, _)) in v.iter_mut().enumerate().take(max as usize) {
        let p = if i % 2 == 0 { &p_ominous } else { &p_rustia };
        enters(a, p);
    }
    assert_eq!(
        panel(&mut v[0].0).rows.len(),
        max as usize,
        "{max} copies standing"
    );
    // one more party: refused at either dungeon
    let (last, _) = v.last_mut().unwrap();
    refused(last, &p_ominous, "TID_GAME_INSTANCE_MAX", None);
    refused(last, &p_rustia, "TID_GAME_INSTANCE_MAX", None);
    // a member of a party whose copy stands still gets in (no new copy)
    enters(&mut v[0].1, &p_ominous);
    // a destroyed copy frees a place
    leaves(&mut v[0].1, &exit);
    leaves(&mut v[0].0, &exit);
    must(v[0].0.wait_ticks(2));
    assert_eq!(
        panel(&mut v[0].0).rows.len(),
        max as usize - 1,
        "one destroyed"
    );
    let (last, _) = v.last_mut().unwrap();
    enters(last, &p_ominous);
    assert_eq!(panel(last).rows.len(), max as usize, "full again");
}

/// The polygon (x, z) of the continent `name` in `World/WdMadrigal/WdMadrigal.wld.cnt`.
fn continent(name: &str) -> Vec<(f32, f32)> {
    let s = text("World/WdMadrigal/WdMadrigal.wld.cnt");
    let mut cur: Option<String> = None;
    let mut v = Vec::new();
    for l in s.lines().map(str::trim) {
        if let Some(n) = l.strip_prefix("C_name ") {
            cur = Some(n.trim().to_owned());
        } else if l == "Continent END" {
            if cur.as_deref() == Some(name) {
                return v;
            }
            cur = None;
            v.clear();
        } else if let Some(r) = l.strip_prefix("VERTEX ")
            && cur.as_deref() == Some(name)
        {
            let t: Vec<f32> = r.split_whitespace().map(|x| x.parse().unwrap()).collect();
            v.push((t[0], t[2]));
        }
    }
    panic!("no continent {name}")
}

fn inside(poly: &[(f32, f32)], x: f32, z: f32) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (xi, zi) = poly[i];
        let (xj, zj) = poly[(i + n - 1) % n];
        if (zi > z) != (zj > z) && x < (xj - xi) * (z - zi) / (zj - zi) + xi {
            c = !c;
        }
    }
    c
}

/// The continents of v14 / v15 (`__NEW_CONTINENT` Harmonin, `__NEW_CONTINENT15` Estia): areas of Madrigal
/// (`ContinentDef.h`: `CONT_HARMONIN` 243, `CONT_ESTIA` 4; their polygons in `WdMadrigal.wld.cnt`, loaded by
/// `CContinent::Init`), not worlds of their own. What a player meets there is the world's own `.rgn` respawns: every
/// mover respawn (`respawn* 5 <mover>`) of `WdMadrigal.rgn` whose spot lies inside the polygon, one check per kind
/// of monster: the actor goes to the respawn's area and a monster of that kind stands there (the world spawns it,
/// no `/cn`). With `events.pk` on as VS19's `WorldServer.ini` lists it (B112, the user's home): the guards
/// (`MI_MAFL_PATROL`, `RANK_GUARD`) of these regions spawn only on a PK server (non-KOR rule, upstream's
/// `world/respawn.rs`).
#[test]
fn the_continents_spawn() {
    let Some(server) = common::start_with(&[("events.pk", toml::Value::Boolean(true))]) else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "Walker"));
    must(a.gm("/ud"));
    let rgn = text("World/WdMadrigal/WdMadrigal.rgn");
    for name in ["Harmonin", "Estia"] {
        let poly = continent(name);
        // (prop, centre x, centre z, rect) of the mover respawns inside
        let mut seen_props: Vec<u32> = Vec::new();
        let mut spots: Vec<(u32, [f32; 4])> = Vec::new();
        for l in rgn.lines().map(str::trim) {
            let t: Vec<&str> = l.split_whitespace().collect();
            if !t.first().is_some_and(|k| k.starts_with("respawn")) || t[1] != "5" {
                continue;
            }
            let f = |i: usize| -> f32 { t[i].parse().unwrap() };
            let (prop, x, z) = (t[2].parse::<u32>().unwrap(), f(3), f(5));
            if inside(&poly, x, z) && !seen_props.contains(&prop) {
                seen_props.push(prop);
                spots.push((prop, [f(9), f(10), f(11), f(12)]));
            }
        }
        eprintln!("{name}: {} kinds of monster respawn inside", spots.len());
        assert!(!spots.is_empty(), "the data: {name} has respawns");
        let mut missing = Vec::new();
        for (prop, r) in &spots {
            // the respawn's area on a 40 m grid (a single monster may stand anywhere in it)
            let grid = |lo: f32, hi: f32| -> Vec<f32> {
                let mut v = vec![lo + (hi - lo).min(40.0) / 2.0];
                while *v.last().unwrap() + 40.0 < hi {
                    v.push(v.last().unwrap() + 40.0);
                }
                v
            };
            let mut found = false;
            'area: for x in grid(r[0], r[2]) {
                for z in grid(r[1], r[3]) {
                    must(a.gm(&format!("/teleport {MADRIGAL} {x} {z}")));
                    must(a.wait_ticks(u32::try_from(SEC).unwrap()));
                    if world::in_view(&a)
                        .iter()
                        .any(|(_, s)| s.kind == "npc" && s.prop == *prop)
                    {
                        found = true;
                        break 'area;
                    }
                }
            }
            if !found {
                let c = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
                missing.push((*prop, *r, world::near_names(&a, c, 6)));
            }
        }
        assert!(
            missing.is_empty(),
            "{name}: not met where they respawn: {missing:?}"
        );
    }
}

/// Every dungeon of `PartyDungeon.lua` by its Madrigal portal: a party member of the first class bit the dungeon
/// allows (normal: a Mercenary 60; master: `/lv knight 70 1`; hero: `/lv knight 125 2`), at a level in its range,
/// enters its party's copy, which starts at the first stage with monsters (`CreateDungeonLayer`,
/// `InstanceDungeonBase.cpp:131-135`); the copy's state is upstream's panel's.
#[test]
fn every_dungeon_entry() {
    let Some(server) = common::start() else {
        return;
    };
    let (_, list) = dungeons();
    let madrigal = portals("World/WdMadrigal/WdMadrigal.rgn");
    assert_eq!(list.len(), 5, "the data: five dungeons");
    for (i, d) in list.iter().enumerate() {
        let mut a = must(Actor::spawn(&server, &format!("Dun{i}a")));
        let mut b = must(Actor::spawn(&server, &format!("Dun{i}b")));
        let (line, job, lv) = if d.class & 1 != 0 {
            ("/lv mercenary 60", "JOB_MERCENARY", 60)
        } else if d.class & 2 != 0 {
            ("/lv knight 70 1", "JOB_KNIGHT_MASTER", 70)
        } else {
            ("/lv knight 125 2", "JOB_KNIGHT_HERO", 125)
        };
        must(a.gm(line));
        let det = must(a.detail());
        assert_eq!(
            (det.job, det.level),
            (must(a.define(job)), lv),
            "setup: {line}"
        );
        assert!(
            (d.min_level..=d.max_level).contains(&lv),
            "setup: {lv} in {}'s range",
            d.world_name
        );
        let party = party_of(&mut [&mut a, &mut b]);
        let w = must(a.define(&d.world_name));
        let p = *madrigal
            .iter()
            .find(|p| p.tele_world == w)
            .unwrap_or_else(|| panic!("no Madrigal portal into {}", d.world_name));
        enters(&mut a, &p);
        let first = (0..=2)
            .find(|s| d.monsters.iter().any(|m| m.0 == *s))
            .unwrap();
        let r = row(&panel(&mut a), w, party).expect("the copy");
        assert_eq!(
            (r.state, r.player_count),
            (state_name(first), 1),
            "{}: {r:?}",
            d.world_name
        );
        eprintln!("{} entered by {job} {lv}: {}", d.world_name, r.state);
    }
}
