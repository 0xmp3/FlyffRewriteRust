//! Honor titles and messenger friends (test coverage plan, item 30), against retail V15's C++ (VS19 `Source`).
//!
//! **Honor** (`__HONORABLE_TITLE`, v13): `CDPSrvr::OnModifyStatus` spends the points, then `CheckHonorStat()` (the
//! `HS_STR` counter mirrors the base STR: `SetHonorCount( nIdx, m_nStr )`, `_Common/Mover.cpp` ~11430) and
//! `AddHonorListAck()` (the counters to the player). `OnHonorChangeReq` (`DPSrvr.cpp:10631`): a title `n` is taken
//! only `if( pUser->GetHonorTitle(nChange) >= nNeed )`, then `AddHonorTitleChange` to everybody around; `-1` clears
//! it (`m_nHonor = -1`, told the same way), so a player who comes near later does not get the title either
//! (`m_nHonor` in `CMover::Serialize`, `_Common/ObjSerializeOpt.cpp:184`). `honorList.txt` (read by this test): title 6,
//! `HI_COUNT_CHECK HS_STR 253`. A level-120 Knight has 238 points: 237 into STR make 252 (refused), one more 253
//! (taken).
//!
//! **Friends** (the messenger): a request (`AddFriendRequestReq`) reaches the target (`AddFriendRequestNtf`), its
//! acceptance (`AddFriendReq`) makes both friends (`AddFriendNtf` to each); a friend who leaves is told offline to the
//! other (`AddFriendLogout`) and online again on the re-join (`AddFriendJoin`).
//!
//! Not covered (the "Later" points of #103 included):
//! - collecting (a collector, a collecting region and a 105-pass round);
//! - the counted titles (kills, items, PvP points), the STA / DEX / INT titles (rows 7-9), the job titles
//!   (`HI_EARN_TITLE`);
//! - a selected title dropped when its counter falls below the need (`Mover.cpp:11497`), the id bounds of
//!   `OnHonorChangeReq` (`DPSrvr.cpp:10638`);
//! - where `/lv knight 120` puts the stat points it gives (the test only uses them);
//! - the friend request refusals (`DPSrvr.cpp:1494`: a duel, a guild war world, already friends, a target in attack
//!   mode), which `friends.request` would read as "sent (unconfirmed)";
//! - the friend request by name, the limit of 200 friends, cancelling a request, removing a friend, the friend list
//!   after a re-login;
//! - the state in an `AddFriendJoin` (the actor does not read it: a join told as offline would count as online), a
//!   friend's block state;
//! - chat blocking: the list is the client's (`__YS_CHATTING_BLOCKING_SYSTEM`), but retail relays a block through the
//!   server to the blocked player (`DPSrvr.cpp:4969`); upstream's `BlockNtf` refusal of a friend request has no
//!   retail equivalent.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^honor_friends::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{friends, gm, stats};

/// `honorList.txt` row `id`: `(need, kind, group)`.
fn honor_row(id: u32) -> (i32, String, String) {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("honorList.txt")).unwrap();
    let text = if b.starts_with(&[0xff, 0xfe]) {
        let u: Vec<u16> = b[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(&b).into_owned()
    };
    text.lines()
        .map(|l| l.split('\t').map(str::trim).collect::<Vec<_>>())
        .find(|c| c.len() > 3 && c[0] == id.to_string())
        .map(|c| (c[3].parse().unwrap(), c[1].to_owned(), c[2].to_owned()))
        .unwrap_or_else(|| panic!("no honorList row {id}"))
}

/// The title of `subject` as `viewer` was told it when it came into view (`SpawnPlayer`).
fn title_at_sight(viewer: &Actor<'_>, subject: u32) -> Option<i32> {
    viewer.log[0..].iter().find_map(|e| match &e.msg {
        Msg::SpawnPlayer(s) if e.obj_id == subject => s.player.as_ref().map(|p| p.honor),
        _ => None,
    })
}

#[test]
fn the_str_title_by_its_counter() {
    let Some(server) = common::start() else {
        return;
    };
    let (need, kind, group) = honor_row(6);
    assert_eq!(
        (kind.as_str(), group.as_str()),
        ("HI_COUNT_CHECK", "HS_STR")
    );
    let mut a = must(Actor::spawn(&server, "HonorStr"));
    let mut b = must(Actor::spawn(&server, "HonorSeer"));
    must(gm::line(&mut a, "/lv knight 120"));
    let d = must(a.detail());
    let short = need - 1 - d.str as i32;
    assert!(short > 0 && short < d.stat_points as i32, "{d:?}");
    // one short of the need: the counter says so, the title is refused
    must(stats::spend(&mut a, [short, 0, 0, 0]));
    must(a.wait_ticks(2));
    assert_eq!(
        friends::view(&a).honor.get(6),
        Some(&(need - 1)),
        "the STR counter"
    );
    let e = friends::select_title(&mut a, 6).unwrap_err();
    assert!(e.why.contains("ignored"), "{e}");
    // a late acceptance of the refused title would satisfy the next selection: none may come (review of item 30)
    must(a.wait_ticks(15));
    let me = a.obj_id;
    assert!(
        !friends::view(&a).titles.contains(&(me, 6)),
        "the title was taken one short, late"
    );
    // the need reached: taken, and seen by a player near by
    must(stats::spend(&mut a, [1, 0, 0, 0]));
    must(a.wait_ticks(2));
    assert_eq!(friends::view(&a).honor.get(6), Some(&need));
    let mb = b.log.len();
    must(friends::select_title(&mut a, 6));
    must(b.drain());
    assert!(
        b.log[mb..]
            .iter()
            .any(|e| e.obj_id == me && matches!(&e.msg, Msg::HonorChangeAck(h) if h.id == 6)),
        "the player near by was not told the title"
    );
    // the control for the clear below: a player who comes now sees the title
    let mut early = must(Actor::spawn(&server, "HonorEarly"));
    must(early.wait_ticks(5));
    assert_eq!(
        title_at_sight(&early, me),
        Some(6),
        "the title at first sight, while it is selected"
    );
    // -1 clears it: told to the player near by, and gone for a player who comes later
    must(b.drain());
    let mb = b.log.len();
    must(friends::select_title(&mut a, -1));
    must(b.drain());
    let told: Vec<i32> = b.log[mb..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::HonorChangeAck(h) if e.obj_id == me => Some(h.id),
            _ => None,
        })
        .collect();
    assert_eq!(told, [-1], "the clear, as told to the player near by");
    let mut late = must(Actor::spawn(&server, "HonorLate"));
    must(late.wait_ticks(5));
    assert_eq!(
        title_at_sight(&late, me),
        Some(-1),
        "the title at first sight, after the clear"
    );
    eprintln!(
        "STR {} -> title 6 (need {need}) taken at {need}, refused at {}",
        d.str,
        need - 1
    );
}

#[test]
fn friends_request_accept_and_presence() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "FriendA"));
    let mut b = must(Actor::spawn(&server, "FriendB"));
    let (ca, cb) = (a.character.0, b.character.0);
    must(friends::request(&mut a, cb));
    must(b.drain());
    assert_eq!(friends::view(&b).requests.first(), Some(&ca), "no request");
    must(friends::accept(&mut b, ca));
    must(a.drain());
    assert!(friends::view(&a).friends.contains(&cb), "a was not told");
    assert!(friends::view(&b).friends.contains(&ca));
    // a leaves: b sees a offline; a comes back: online
    must(a.leave());
    drop(a);
    must(b.wait_ticks(5));
    assert!(
        friends::view(&b).presence.contains(&(ca, false)),
        "{:?}",
        friends::view(&b)
    );
    let _a = must(Actor::spawn(&server, "FriendA"));
    must(b.wait_ticks(5));
    assert!(
        friends::view(&b).presence.contains(&(ca, true)),
        "{:?}",
        friends::view(&b)
    );
}
