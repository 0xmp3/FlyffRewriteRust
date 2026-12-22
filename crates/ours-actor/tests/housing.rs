//! Housing (test coverage plan, item 25): listing furniture, the own room, installing and removing it (one per kind,
//! the item's effect on the owner while installed), visits by an allowed friend, being sent out, and expiry. Every
//! expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and `propItem.txt` read from the
//! Resource by this test, never from upstream's port (`flyff-game/src/event/housing/*`).
//!
//! Retail (`__VER >= 13 // __HOUSING`, `_Common/Housing.cpp`, `databaseserver/HousingDBCtrl.cpp`):
//! - **Listing** (`IK2_FURNITURE` use -> `ReqSetFurnitureList`; `IsListUpAble`, `Housing.cpp:223`): 99 listed ->
//!   `TID_GAME_HOUSING_OVERMAX`, the same item already listed -> `TID_GAME_HOUSING_ADDITION_FAIL` (the item is kept);
//!   else the database adds it with `tKeepTime = now + dwAbilityMin minutes` (`Housing.h:26`; each piece its own: 7
//!   days for the first bed here, 12 hours for the second) and the owner gets the list entry
//!   (`AddHousingSetFurnitureList( info, TRUE )`).
//! - **Installing** (`IsSetupAble`, `:246`): only in world `WI_WORLD_MINIROOM` on the owner's own layer (else silent);
//!   an installed piece of the same `dwItemKind3` -> `TID_GAME_HOUSING_INSTALL_FAIL02` (the `IK3_PROPS` case "max 2"
//!   falls through to "max 1": KQ-18); then `AddHousingSetupFurniture`, a ctrl in the room and `SetBuff`
//!   (`Housing.cpp:394`, `ApplySkill` of the item: its DST on the owner, `dwDestParam1` by `nAdjParamVal1`); removing
//!   deletes the ctrl and `RemoveBuff( BUFF_ITEM, id )`. That only MARKS the buff, the next buff pass deletes it
//!   (`buff.cpp:740`, `:808`). A piece set up again before that pass only refreshes the marked buff (`Overwrite`) and
//!   loses its effect with it: retail's own quirk, kept; [`setup`] waits the pass out.
//! - **Visits** (`SetVisitRoom`, `:555`): a player who is not a GM must be allowed (the owner always) and stand at an
//!   `MMI_VISIT_FRIEND` NPC; then `REPLACE` to the room's layer at (253, 105, 243). Allowing needs a messenger friend
//!   (`ReqSetAllowVisit`, `:507`); taking it back sends a visitor inside out (`GoOut`: Madrigal 6985, 3234).
//! - **Expiry** (`ProcessExpiredFurniture`, `:422`, the database's timer): a piece past `tKeepTime` is deleted
//!   (installed or only listed; installed ones lose their ctrl and buff), the owner gets the list entry removed.
//!
//! Stand-ins, named: `/ci` (the furniture), `Actor::skip` (the keep times). The effect is read as the `SetDestParam` /
//! `ResetDestParam` the server tells the owner, not from a fight (retail tells the client of the buff at a setup and
//! sends `ResetDestParam` when it goes, `buff.cpp:229`; the `SetDestParam` is upstream's message). Not covered (with the later points of #96):
//! - wall / floor papers, the 99-piece limit, the visitable list, the GM's remove-all;
//! - pieces of two different kinds installed together; the `IK3_PROPS` branch (no `II_HOU*` row has that kind);
//! - an allowed friend who is not at the `MMI_VISIT_FRIEND` NPC;
//! - `db_wait` waits in real time, at most 3 s: a refusal that is silent is only "nothing within 3 s";
//! - a relog: the installed pieces and their effect, the allowance, pieces that ran out while offline (deleted at
//!   load), a visitor sent out when the owner logs out;
//! - a friendship that ends (the allowance), a failed database write (the item comes back), "remove buffs" on the
//!   furniture effect, shops and blinkwings blocked in the room;
//! - upstream also checks the position a piece is set up at.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^housing::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{friends, gm, items, movement, presets, travel};

/// `WI_WORLD_MINIROOM`.
const MINIROOM: u32 = 209;
/// Two beds (`IK3_BED`): the first gives STR +5 for 7 days, the second attack +200 for 12 hours.
const BED_A: &str = "II_HOU_FUR_BED_MODERN01";
const BED_B: &str = "II_HOU_FUR_BED_MUSIC01";

/// `propItem.txt`'s columns `cols` of `item`.
fn prop_item<const N: usize>(item: &str, cols: [&str; N]) -> [String; N] {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("propItem.txt")).unwrap();
    let s = String::from_utf8_lossy(&b).into_owned();
    let header: Vec<&str> = s
        .lines()
        .find(|l| l.contains("dwAbilityMin"))
        .unwrap()
        .split('\t')
        .collect();
    let row: Vec<&str> = s
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|r| r.get(1).is_some_and(|n| n.trim() == item))
        .unwrap_or_else(|| panic!("no {item}"));
    cols.map(|name| {
        let i = header.iter().position(|h| h.trim() == name);
        row[i.unwrap_or_else(|| panic!("no {name}"))]
            .trim()
            .to_owned()
    })
}

/// The furniture `item`: its keep time in seconds (`dwAbilityMin` minutes), its kind, and the effect
/// `(dwDestParam1, nAdjParamVal1)`.
fn furniture(item: &str) -> (i64, String, (String, i32)) {
    let [min, kind3, dst, adj] = prop_item(
        item,
        [
            "dwAbilityMin",
            "dwItemKind3",
            "dwDestParam1",
            "nAdjParamVal1",
        ],
    );
    let secs = min.parse::<i64>().unwrap() * 60;
    (secs, kind3, (dst, adj.parse().unwrap()))
}

/// The defined texts since `mark`.
fn tids(a: &Actor<'_>, mark: usize) -> Vec<u32> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some(t.tid as u32),
            _ => None,
        })
        .collect()
}

/// Uses the held `item` and lets the answer come (the list-up waits for the database).
fn use_item(a: &mut Actor<'_>, item: &str) -> usize {
    let h = must(items::find(a, item, Some(false)));
    let mark = a.log.len();
    let _ = items::use_item(a, h.obj_id);
    db_wait(a, mark, |e| {
        matches!(e.msg, Msg::HousingFurnitureList(_) | Msg::DefinedText(_))
    });
    mark
}

/// Waits in REAL time (database work: ticks are ~1 ms apart on a test host) until an event since `mark` matches, at
/// most 3 s, then a few more ticks.
fn db_wait(a: &mut Actor<'_>, mark: usize, done: impl Fn(&ours_actor::Event) -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < until && !a.log[mark..].iter().any(&done) {
        must(a.wait_ticks(1));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    must(a.wait_ticks(3));
}

/// The list entries `(item id, add, expire_at)` told since `mark`.
fn list_msgs(a: &Actor<'_>, mark: usize) -> Vec<(u32, bool, i64)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::HousingFurnitureList(l) => {
                l.info.as_ref().map(|i| (i.item_id, l.add, i.expire_at))
            }
            _ => None,
        })
        .collect()
}

/// Sends `HousingSetupFurnitureReq` for `item` and returns the `HousingSetupFurnitureNtf` setups told. After a piece
/// is taken down, one buff pass (every 16 ticks) runs before this returns, so its marked buff is really gone.
fn setup(a: &mut Actor<'_>, item: u32, on: bool) -> (usize, Vec<bool>) {
    let mark = a.log.len();
    must(a.send(pb::client_envelope::Msg::HousingSetupFurnitureReq(
        pb::HousingSetupFurnitureReq {
            info: Some(pb::HousingInfo {
                item_id: item,
                expire_at: 0,
                setup: on,
                pos: Some(pb::Vec3 {
                    x: 255.0,
                    y: 105.0,
                    z: 250.0,
                }),
                angle: 0.0,
            }),
        },
    )));
    db_wait(a, mark, |e| {
        matches!(
            e.msg,
            Msg::HousingSetupFurnitureNtf(_) | Msg::DefinedText(_)
        )
    });
    if !on {
        must(a.wait_ticks(17));
    }
    let told = a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::HousingSetupFurnitureNtf(n) => n
                .info
                .as_ref()
                .filter(|i| i.item_id == item)
                .map(|i| i.setup),
            _ => None,
        })
        .collect();
    (mark, told)
}

/// Whether `a` has the item buff of `item` (key = item id).
fn has_buff(a: &mut Actor<'_>, item: u32) -> bool {
    must(a.wait_ticks(2));
    must(a.detail()).buffs.iter().any(|b| b.buff == item)
}

/// The net `dst` the server told `a` since `mark` (`SetDestParam` minus `ResetDestParam`).
fn told(a: &mut Actor<'_>, mark: usize, dst: &str) -> i32 {
    must(a.wait_ticks(2));
    let dst = i32::try_from(must(a.define(dst))).unwrap();
    let me = a.obj_id;
    a.log[mark..]
        .iter()
        .filter(|e| e.obj_id == 0 || e.obj_id == me)
        .map(|e| match &e.msg {
            Msg::SetDestParam(p) if p.dst == dst => p.adj,
            Msg::ResetDestParam(p) if p.dst == dst => -p.adj,
            _ => 0,
        })
        .sum()
}

/// The world and layer `a` is in.
fn place(a: &mut Actor<'_>) -> (u32, i32) {
    let d = must(a.detail());
    (d.world, d.layer)
}

/// Goes to an `MMI_VISIT_FRIEND` NPC and asks to visit `owner`'s room.
fn visit(a: &mut Actor<'_>, npc_key: &str, owner: u32) {
    must(travel::to_npc(a, npc_key));
    must(a.send(pb::client_envelope::Msg::HousingVisitRoom(
        pb::HousingVisitRoom { owner },
    )));
    must(a.wait_ticks(10));
}

#[test]
fn furniture_rooms_visits_and_expiry() {
    let Some(server) = common::start_with(&[]) else {
        return;
    };
    let mut owner = must(Actor::spawn(&server, "Homey"));
    let mut guest = must(Actor::spawn(&server, "Guest"));
    for a in [&mut owner, &mut guest] {
        must(presets::apply(a, "merc30"));
    }
    let (oid, gid) = (owner.character.0, guest.character.0);
    let (bed_a, bed_b) = (must(owner.define(BED_A)), must(owner.define(BED_B)));
    let (keep_a, kind_a, (dst_a, adj_a)) = furniture(BED_A);
    let (keep_b, kind_b, (dst_b, adj_b)) = furniture(BED_B);
    assert_eq!(kind_a, kind_b, "two beds of one kind");
    assert_eq!((dst_a.as_str(), adj_a), ("DST_STR", 5), "A's effect");
    assert_eq!((dst_b.as_str(), adj_b), ("DST_ATKPOWER", 200), "B's effect");
    assert!(keep_b + 86_400 < keep_a, "B ends more than a day before A");
    let tid = |a: &Actor<'_>, n: &str| must(a.define(n));
    let (add_fail, install_fail) = (
        tid(&owner, "TID_GAME_HOUSING_ADDITION_FAIL"),
        tid(&owner, "TID_GAME_HOUSING_INSTALL_FAIL02"),
    );
    let data = owner.host().data();
    let visit_friend = flyff_common::defs::neuz::MMI_VISIT_FRIEND;
    let mut keys: Vec<String> = data
        .npcs
        .by_key
        .iter()
        .filter(|(_, d)| d.menus.contains(&visit_friend))
        .map(|(k, _)| k.clone())
        .collect();
    keys.sort();
    let npc_key = keys.first().expect("an MMI_VISIT_FRIEND NPC").clone();
    let mut checks = 0_u32;

    // 1. listing: the item is used up, the entry told with dwAbilityMin minutes; the same bed again: ADDITION_FAIL,
    //    kept
    for item in [BED_A, BED_A, BED_B] {
        must(gm::line(&mut owner, &format!("/ci {item} 1")));
    }
    must(owner.wait_ticks(2));
    // lists `name` and checks its one list entry: its own keep time from now
    let list = |a: &mut Actor<'_>, name: &str, id: u32, keep: i64| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let m = use_item(a, name);
        let l = list_msgs(a, m);
        assert_eq!(l.len(), 1, "one list entry: {l:?}");
        let (item, add, expire) = l[0];
        assert!(item == id && add, "listed {name}: {l:?}");
        // the wire carries the time left (`Serialize`: `tKeepTime - time_null()`) or the end: either way the keep time
        let left = if expire > 1_000_000_000 {
            expire - now
        } else {
            expire
        };
        assert!(
            (keep - 5..=keep + 5).contains(&left),
            "{name}: keep time {left} s, dwAbilityMin says {keep} s"
        );
    };
    list(&mut owner, BED_A, bed_a, keep_a);
    let count =
        |a: &Actor<'_>, item: u32| items::held(a).iter().filter(|h| h.item_id == item).count();
    assert_eq!(count(&owner, bed_a), 1, "one of the two beds used up");
    let m = use_item(&mut owner, BED_A);
    assert!(
        tids(&owner, m).contains(&add_fail),
        "ADDITION_FAIL: {:?}",
        tids(&owner, m)
    );
    assert!(list_msgs(&owner, m).is_empty(), "nothing listed twice");
    assert_eq!(count(&owner, bed_a), 1, "the refused bed is kept");
    list(&mut owner, BED_B, bed_b, keep_b);
    checks += 6;

    // 2. installing outside the room: silent
    let (m, seen) = setup(&mut owner, bed_a, true);
    assert!(
        seen.is_empty() && tids(&owner, m).is_empty(),
        "installed outside the room"
    );
    assert!(!has_buff(&mut owner, bed_a), "no effect outside the room");
    checks += 1;

    // 3. the own room: at the NPC, layer = own id
    visit(&mut owner, &npc_key, oid);
    assert_eq!(place(&mut owner), (MINIROOM, oid as i32), "in the own room");
    checks += 1;

    // 4. install A: told, its effect on the owner; B of the same kind: INSTALL_FAIL02; A off: effect gone; B on
    let (m, seen) = setup(&mut owner, bed_a, true);
    assert_eq!(seen, vec![true], "A installed");
    assert!(has_buff(&mut owner, bed_a), "A's effect while installed");
    assert_eq!(told(&mut owner, m, &dst_a), adj_a, "A installed: its STR");
    let (m, seen) = setup(&mut owner, bed_b, true);
    assert!(
        seen.is_empty() && tids(&owner, m).contains(&install_fail),
        "INSTALL_FAIL02: {:?}",
        tids(&owner, m)
    );
    let (m, seen) = setup(&mut owner, bed_a, false);
    assert_eq!(seen, vec![false], "A removed");
    assert!(!has_buff(&mut owner, bed_a), "A's effect gone");
    assert_eq!(
        told(&mut owner, m, &dst_a),
        -adj_a,
        "A removed: its STR gone"
    );
    let (m, seen) = setup(&mut owner, bed_b, true);
    assert_eq!(seen, vec![true], "B installed once A is off");
    assert_eq!(
        (told(&mut owner, m, &dst_b), told(&mut owner, m, &dst_a)),
        (adj_b, 0),
        "B installed: its own effect, not A's"
    );
    let (m, seen) = setup(&mut owner, bed_a, true);
    assert!(
        seen.is_empty() && tids(&owner, m).contains(&install_fail),
        "A refused again with B in: INSTALL_FAIL02"
    );
    let (_, seen) = setup(&mut owner, bed_b, false);
    let (_, seen2) = setup(&mut owner, bed_a, true);
    assert!(seen == vec![false] && seen2 == vec![true], "A back in");
    checks += 10;

    // 5. visits: not allowed -> stays out; friends + allowed -> inside; allowance taken back -> sent out
    visit(&mut guest, &npc_key, oid);
    assert_ne!(place(&mut guest).0, MINIROOM, "a stranger got in");
    must(friends::request(&mut owner, gid));
    must(guest.drain());
    must(friends::accept(&mut guest, oid));
    must(owner.drain());
    let m = owner.log.len();
    must(
        owner.send(pb::client_envelope::Msg::HousingSetVisitAllowReq(
            pb::HousingSetVisitAllowReq {
                target: gid,
                allow: true,
            },
        )),
    );
    db_wait(&mut owner, m, |e| {
        matches!(e.msg, Msg::HousingSetVisitAllowNtf(_))
    });
    assert!(
        owner.log[m..].iter().any(
            |e| matches!(&e.msg, Msg::HousingSetVisitAllowNtf(n) if n.target == gid && n.allow)
        ),
        "the allowance told to the owner"
    );
    visit(&mut guest, &npc_key, oid);
    assert_eq!(
        place(&mut guest),
        (MINIROOM, oid as i32),
        "the friend is in the room"
    );
    must(
        owner.send(pb::client_envelope::Msg::HousingSetVisitAllowReq(
            pb::HousingSetVisitAllowReq {
                target: gid,
                allow: false,
            },
        )),
    );
    let m = owner.log.len() - 1;
    db_wait(
        &mut owner,
        m,
        |e| matches!(&e.msg, Msg::HousingSetVisitAllowNtf(n) if !n.allow),
    );
    must(guest.wait_ticks(5));
    assert_eq!(place(&mut guest), (1, 0), "sent out to Madrigal");
    let pos = must(movement::position(&mut guest));
    assert!(
        (pos[0] - 6985.0).abs() < 1.0 && (pos[2] - 3234.0).abs() < 1.0,
        "GoOut's spot: {pos:?}"
    );
    checks += 4;

    // 6. expiry: each piece goes when its own dwAbilityMin minutes are over, an installed one with its effect, and is
    //    still there just before (its own buff time does not end it first). The wall clock moves with `skip` only; the
    //    expiry runs on a pass once a minute (counted, not a deadline), so 70 s of ticks after a skip hold one.
    let ticks = |secs: i64| u64::try_from(secs * 15).unwrap();
    let pass = 15 * 70;
    let near = 180;
    let removed = |a: &Actor<'_>, mark: usize| -> Vec<u32> {
        let l = list_msgs(a, mark);
        l.iter().filter(|e| !e.1).map(|e| e.0).collect()
    };
    // B, three minutes before its end: nothing gone, and it can still be installed (A off for it)
    let m = owner.log.len();
    must(owner.skip(ticks(keep_b - near)));
    must(owner.fast_forward(pass));
    assert_eq!(removed(&owner, m), [0_u32; 0], "gone before B's end");
    let (_, off) = setup(&mut owner, bed_a, false);
    let (_, on) = setup(&mut owner, bed_b, true);
    assert!(off == vec![false] && on == vec![true], "B still listed");
    assert!(has_buff(&mut owner, bed_b), "B's effect before its end");
    let (_, off) = setup(&mut owner, bed_b, false);
    let (_, on) = setup(&mut owner, bed_a, true);
    assert!(off == vec![false] && on == vec![true], "A back in");
    // a minute after B's end: B gone though it was only listed, and it alone; A stays with its effect
    let m = owner.log.len();
    must(owner.skip(ticks(near + 60)));
    must(owner.fast_forward(pass));
    assert_eq!(removed(&owner, m), [bed_b], "B gone at its own end, alone");
    assert!(has_buff(&mut owner, bed_a), "A's effect after B's end");
    checks += 6;
    // A, installed: three minutes before its end and a minute after
    let m = owner.log.len();
    must(owner.skip(ticks(keep_a - (keep_b + 60) - near)));
    must(owner.fast_forward(pass));
    assert_eq!(removed(&owner, m), [0_u32; 0], "gone before A's end");
    assert!(has_buff(&mut owner, bed_a), "A's effect before its end");
    let m = owner.log.len();
    must(owner.skip(ticks(near + 60)));
    must(owner.fast_forward(pass));
    assert_eq!(removed(&owner, m), [bed_a], "A gone at its own end");
    assert!(!has_buff(&mut owner, bed_a), "A's effect gone with it");
    assert_eq!(told(&mut owner, m, &dst_a), -adj_a, "A's STR gone");
    checks += 5;
    assert_eq!(checks, 33, "checks made");
}
