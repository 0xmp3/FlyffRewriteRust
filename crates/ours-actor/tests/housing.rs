//! Housing (test coverage plan, item 25): listing furniture, the own room, installing and removing it (one per kind,
//! the item's effect on the owner while installed), visits by an allowed friend, being sent out, and expiry. Every
//! expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and `propItem.txt` read from the
//! Resource by this test, never from upstream's port (`flyff-game/src/event/housing/*`).
//!
//! Retail (`__VER >= 13 // __HOUSING`, `_Common/Housing.cpp`, `databaseserver/HousingDBCtrl.cpp`):
//! - **Listing** (`IK2_FURNITURE` use -> `ReqSetFurnitureList`; `IsListUpAble`, `Housing.cpp:223`): 99 listed ->
//!   `TID_GAME_HOUSING_OVERMAX`, the same item already listed -> `TID_GAME_HOUSING_ADDITION_FAIL` (the item is kept);
//!   else the database adds it with `tKeepTime = now + dwAbilityMin minutes` (`Housing.h:26`) and the owner gets the
//!   list entry (`AddHousingSetFurnitureList( info, TRUE )`).
//! - **Installing** (`IsSetupAble`, `:246`): only in world `WI_WORLD_MINIROOM` on the owner's own layer (else silent);
//!   an installed piece of the same `dwItemKind3` -> `TID_GAME_HOUSING_INSTALL_FAIL02` (the `IK3_PROPS` case "max 2"
//!   falls through to "max 1": KQ-18); then `AddHousingSetupFurniture`, a ctrl in the room and `SetBuff`
//!   (`ApplySkill` of the item: its DST on the owner); removing deletes the ctrl and `RemoveBuff( BUFF_ITEM, id )`.
//! - **Visits** (`SetVisitRoom`, `:555`): a player who is not a GM must be allowed (the owner always) and stand at an
//!   `MMI_VISIT_FRIEND` NPC; then `REPLACE` to the room's layer at (253, 105, 243). Allowing needs a messenger friend
//!   (`ReqSetAllowVisit`, `:507`); taking it back sends a visitor inside out (`GoOut`: Madrigal 6985, 3234).
//! - **Expiry** (`ProcessExpiredFurniture`, `:422`, the database's timer): a piece past `tKeepTime` is deleted
//!   (installed ones lose their ctrl and buff), the owner gets the list entry removed.
//!
//! Stand-ins, named: `/ci` (the furniture), `Actor::skip` (the keep time: 7 days for the first bed, 12 hours for the second). Not covered: wall / floor
//! papers, the 99-piece limit, the visitable list, the GM's remove-all.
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
/// Two beds (`IK3_BED`): the first gives STR +5.
const BED_A: &str = "II_HOU_FUR_BED_MODERN01";
const BED_B: &str = "II_HOU_FUR_BED_MUSIC01";

/// `propItem.txt`'s `dwAbilityMin` (the furniture's minutes) and `dwItemKind3` of `item`.
fn prop_item(item: &str) -> (i64, String) {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("propItem.txt")).unwrap();
    let s = String::from_utf8_lossy(&b).into_owned();
    let mut lines = s.lines();
    let header: Vec<&str> = lines
        .by_ref()
        .find(|l| l.contains("dwAbilityMin"))
        .unwrap()
        .split('\t')
        .collect();
    let col = |name: &str| {
        header
            .iter()
            .position(|h| h.trim() == name)
            .unwrap_or_else(|| panic!("no {name}"))
    };
    let (min, kind3) = (col("dwAbilityMin"), col("dwItemKind3"));
    let row: Vec<&str> = s
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|r| r.get(1).is_some_and(|n| n.trim() == item))
        .unwrap_or_else(|| panic!("no {item}"));
    (
        row[min].trim().parse().unwrap(),
        row[kind3].trim().to_owned(),
    )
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

/// Sends `HousingSetupFurnitureReq` for `item` and returns the `HousingSetupFurnitureNtf` setups told.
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
    let (minutes, kind_a) = prop_item(BED_A);
    assert_eq!(kind_a, prop_item(BED_B).1, "two beds of one kind");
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
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let m = use_item(&mut owner, BED_A);
    let l = list_msgs(&owner, m);
    assert_eq!(l.len(), 1, "one list entry: {l:?}");
    let (item, add, expire) = l[0];
    assert!(item == bed_a && add, "listed {BED_A}: {l:?}");
    // the wire carries the time left (`Serialize`: `tKeepTime - time_null()`) or the end: either way minutes * 60
    let left = if expire > 1_000_000_000 {
        expire - now
    } else {
        expire
    };
    assert!(
        (minutes * 60 - 5..=minutes * 60 + 5).contains(&left),
        "keep time {left} s, dwAbilityMin {minutes} min"
    );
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
    let m = use_item(&mut owner, BED_B);
    assert_eq!(list_msgs(&owner, m).len(), 1, "the second bed listed");
    checks += 5;

    // 2. installing outside the room: silent
    let (m, told) = setup(&mut owner, bed_a, true);
    assert!(
        told.is_empty() && tids(&owner, m).is_empty(),
        "installed outside the room"
    );
    assert!(!has_buff(&mut owner, bed_a), "no effect outside the room");
    checks += 1;

    // 3. the own room: at the NPC, layer = own id
    visit(&mut owner, &npc_key, oid);
    assert_eq!(place(&mut owner), (MINIROOM, oid as i32), "in the own room");
    checks += 1;

    // 4. install A: told, its effect on the owner; B of the same kind: INSTALL_FAIL02; A off: effect gone; B on
    let (_, told) = setup(&mut owner, bed_a, true);
    assert_eq!(told, vec![true], "A installed");
    assert!(has_buff(&mut owner, bed_a), "A's effect while installed");
    let (m, told) = setup(&mut owner, bed_b, true);
    assert!(
        told.is_empty() && tids(&owner, m).contains(&install_fail),
        "INSTALL_FAIL02: {:?}",
        tids(&owner, m)
    );
    let (_, told) = setup(&mut owner, bed_a, false);
    assert_eq!(told, vec![false], "A removed");
    assert!(!has_buff(&mut owner, bed_a), "A's effect gone");
    let (_, told) = setup(&mut owner, bed_b, true);
    assert_eq!(told, vec![true], "B installed once A is off");
    let (m, told) = setup(&mut owner, bed_a, true);
    assert!(
        told.is_empty() && tids(&owner, m).contains(&install_fail),
        "A refused again with B in: INSTALL_FAIL02"
    );
    let (_, told) = setup(&mut owner, bed_b, false);
    let (_, told2) = setup(&mut owner, bed_a, true);
    assert!(told == vec![false] && told2 == vec![true], "A back in");
    checks += 7;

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

    // 6. expiry: past dwAbilityMin minutes the pieces go, the installed one with its effect (still there just
    //    before: its own buff time does not end it first)
    let m = owner.log.len();
    must(owner.skip(u64::try_from(minutes * 60 * 15 - 15 * 180).unwrap()));
    // the expiry runs on a pass once a minute (counted, not a deadline): let one run, 1 min 50 s before the end
    must(owner.fast_forward(15 * 70));
    assert!(
        has_buff(&mut owner, bed_a),
        "A's effect under two minutes before its keep time ends, after an expiry pass"
    );
    let minutes = 2;
    must(owner.skip(u64::try_from(minutes * 60 * 15 + 15 * 60).unwrap()));
    must(owner.fast_forward(15 * 70));
    let l = list_msgs(&owner, m);
    assert!(
        l.iter().any(|(i, add, _)| *i == bed_a && !add)
            && l.iter().any(|(i, add, _)| *i == bed_b && !add),
        "both expired: {l:?}"
    );
    assert!(
        !has_buff(&mut owner, bed_a),
        "the expired bed's effect gone"
    );
    checks += 3;
    assert_eq!(checks, 21, "checks made");
}
