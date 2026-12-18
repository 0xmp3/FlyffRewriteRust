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
//! - **The refusals, in order:** no party -> `TID_GAME_INSTANCE_PARTY` (`InstanceDungeonParty.cpp:38-46`); the class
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
//! Not covered (yet; issue #18 is M): the stages and the boss (`SetInstanceDungeonKill`, `SetNextState`), the
//! dungeon cap of 40 (`TID_GAME_INSTANCE_MAX`), the logout / re-login inside, a party's dissolution (B123), the
//! 3-minute kick of a party leaver, the death and its revival out, the other four dungeons' entries, the continents
//! Harmonin and Estia, the channel refusal (`TID_GAME_INSTANCE_CHANNEL`: one channel here), retail's create round
//! trip (the first entry only asks the core server for the copy and moves the player on a later region pass:
//! upstream's `fidelity.instance_enter_immediate`, default on, enters at once), the push-back distance.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! --test instance_dungeons`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use common::must;
use flyff_game::admin::queries::content::instances::{InstanceRow, InstancesPanel};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{instance, items, party};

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
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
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
    /// (state 0 / 1 / 2, `MI_*`)
    monsters: Vec<(u32, String)>,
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
                d.monsters.push((state, a[1].clone()));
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

    // ---- no party: TID_GAME_INSTANCE_PARTY ----
    assert_eq!(place(&mut sol).2, 0, "setup: Sol in no party");
    refused(&mut sol, &p_ominous, "TID_GAME_INSTANCE_PARTY", None);
    assert!(
        panel(&mut sol).rows.is_empty(),
        "no copy made for a refusal"
    );

    // one party for every other refusal, so each has one cause
    let p1 = party_of(&mut [&mut ann, &mut ben, &mut mas, &mut old, &mut dis]);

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
        (m, s >= 30 && s < 60),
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
