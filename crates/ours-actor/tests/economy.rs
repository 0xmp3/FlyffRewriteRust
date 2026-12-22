//! The economy (test coverage plan, item 11): the bank (PIN, store, withdraw, penya), mail (postage, attachments,
//! the storage fee, the 15-day expiry), a player stall bought from by a second actor, and a trade's two edges (a
//! full bag, the penya cap), both ways.
//!
//! Every expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and `propItem.txt` read by
//! this test, never from upstream's port (`flyff-game/src/econ/*`).
//!
//! Retail:
//! - **Bank** (`DPSrvr.cpp:3198-4040`): `OnOpenBankWnd` at a banker (`MMI_BANKING`) answers the change window
//!   (PIN "0000") or the PIN window; `OnConfirmBank` / `OnChangeBankPass` answer ok or not; `OnPutItemBank` moves
//!   the item (`AddPutItemBank` + `RemoveItem`), `OnGetItemBank` back (`AddGetItemBank`), `OnPutGoldBank` /
//!   `OnGetGoldBank` clamp to what is there and move it (`AddPutGoldBank( slot, gold, bank gold )`). Retail checks
//!   only the NPC's distance for a put / get; upstream also requires the confirmed PIN (a **FIX** of an exploit,
//!   kept: the test checks upstream's refusal). The first PIN: a change from "0000", then retail's client asks for
//!   the PIN without a new open (`DPClient.cpp:3025`). V15's own character create refuses "0000" in the client
//!   (`WndTitle.cpp:2883`), so only a character from elsewhere has it: [`SpawnOptions::unset_bank_pin`].
//! - **Mail** (`OnQueryPostMail` `:7208`): postage 500 (non-KOR), a mail to oneself -> `TID_GAME_MSGSELFSENDERROR`,
//!   only at a post box (`MMI_POST`); the item and `postage + gold` leave the sender. `OnQueryGetMailItem`: after
//!   `MAX_KEEP_BASIC_DAY` (7) days a fee `(int)( GetCost() * (float)( 15 - 7 - nDay ) / 8 )` with `nDay = 16 -
//!   ts.GetTotalDays()` (whole days, `post.cpp:61`); `GetCost()` of an item without `+N` is `dwCost`. Mails older
//!   than `MAX_KEEP_MAX_DAY` (15) days are deleted (`CPost::Process`). (Retail measures the span from the day of
//!   the month, `post.cpp:72`, a bug across months; upstream uses full timestamps, PL-073.) The fee is asked for
//!   only past 168 hours, but the formula is below 0 (clamped) until day 8 and 0 on day 8: the first paid day is
//!   9, and the 168 hours never show in what the server takes (retail's client also opens its fee warning by them,
//!   `WndField.cpp:14776`: not covered).
//! - **Stall** (`OnRegisterPVendorItem`, `OnPVendorOpen`, `OnBuyPVendorItem`, `CVTInfo::VendorSellItem`): near an
//!   NPC -> `TID_GAME_NPC_RADIUS`; a buyer short of `num * cost` -> `TID_GAME_LACKMONEY`; else the buyer pays
//!   `cost * num` to the owner and gets the items, the stall's count falls. More than the entry holds buys the
//!   rest (cut before the purse is asked); an entry at 0 is gone (`m_apItem_VT[i] = NULL`). The count left goes to
//!   the owner and to those who have the stall open; upstream tells everybody near (B169, not covered).
//! - **Trade** (`CVTInfo::TradeLastConfirm`, `MoverItem.cpp:351`): a side whose free slots are fewer than the other
//!   side's items, or whose penya would overflow (`CheckTradeGold`), cancels the trade for both
//!   (`AddTradeCancel`); nothing moves. The free slots are compared with the number of offered items, also for one
//!   that would merge into a stack.
//!
//! Stand-ins, named: `/ci`, `/gg`, `/teleport` (to the stall's field), `Actor::skip` (the mail's days), the unset
//! PIN (written to the database before the join).
//!
//! Not covered:
//! - **Bank:** the comm bank, the instant-bank item, the PIN lockout (upstream's own), guild banks; a put of a worn,
//!   bound, used, quest, `IK3_EVENTMAIN` or `IK3_LINK` item, a guild cloak or a vagrant ride; a full bank, a full
//!   bag on the way out; the count clamps; penya in: the clamp to the purse, 0 and below, a bank or purse at the
//!   cap; a slot of 3 and up; a chaotic player; the PIN typed while trading or vending.
//! - **Mail:** to an offline or unknown player, the mailbox's 50-mail cap; a send with a short purse or over
//!   2,000,000,000 penya, of a worn, quest, bound, charged or used item, a guild cloak or a vagrant ride, while
//!   trading, vending or at the bank, twice within a second; a take with a full bag or a purse below the fee, its
//!   penya with a purse at the cap; whether a mail refused away from a post box reached the receiver.
//! - **Stall:** unregistering goods, closing, the close on death; a buyer with a full bag, a wrong item id, a count
//!   of 0 and below; registering a quest, bound, worn, used or expired item, a guild cloak or a vagrant ride, in a
//!   fight region, the housing or the quiz world, at a price below 1, or while open; a seller at the penya cap.
//! - **Trade:** a bound item (in `v15_rules.rs`).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^economy::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{bank, gm, items, mail, travel, vendor};
use ours_actor::{Actor, Report, SpawnOptions};
use std::path::PathBuf;

const AXE: &str = "II_WEA_AXE_BONEBAR";
const FOOD: &str = "II_CHR_FOO_COO_REMANTIS";
/// 15 ticks a second.
const DAY_TICKS: u64 = 86_400 * 15;

fn prop(item: &str, col: &str) -> String {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(PathBuf::from(dir).join("propItem.txt")).unwrap();
    let s = String::from_utf8_lossy(&b).replace('\r', "");
    let header: Vec<&str> = s
        .lines()
        .find(|l| l.contains("dwAbilityMin"))
        .unwrap()
        .split('\t')
        .collect();
    let c = header
        .iter()
        .position(|h| h.trim().trim_start_matches("//") == col)
        .unwrap_or_else(|| panic!("no column {col}"));
    let row: Vec<&str> = s
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|r| r.get(1).is_some_and(|n| n.trim() == item))
        .unwrap_or_else(|| panic!("no {item}"));
    row[c].trim().to_owned()
}

fn count(a: &Actor<'_>, name: &str) -> i32 {
    let id = must(a.define(name));
    items::held(a)
        .iter()
        .filter(|h| h.item_id == id && !h.worn)
        .map(|h| h.num)
        .sum()
}

fn obj(a: &Actor<'_>, name: &str) -> u32 {
    must(items::find(a, name, Some(false))).obj_id
}

fn gold(a: &mut Actor<'_>) -> i64 {
    must(a.inventory()).gold as i64
}

/// The texts (tids) of a report, and those of any `Text` / diag line by name.
fn said(a: &Actor<'_>, r: &Report, name: &str) -> bool {
    let tid = u64::from(must(a.define(name)));
    r.settled.data["texts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t.as_u64() == Some(tid))
}

/// The newest message since `mark` matching `f`.
fn find<T>(a: &Actor<'_>, mark: usize, f: impl Fn(&Msg) -> Option<T>) -> Option<T> {
    a.log[mark.min(a.log.len())..]
        .iter()
        .rev()
        .find_map(|e| f(&e.msg))
}

fn spawn<'h>(server: &'h ours_testkit::TestServer, name: &str) -> Actor<'h> {
    let mut a = must(Actor::spawn(server, name));
    must(gm::line(&mut a, "/lv mercenary 60"));
    a
}

#[test]
fn bank_pin_store_withdraw() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = spawn(&server, "EcoBank");
    must(gm::line(&mut a, &format!("/ci {AXE} 1")));
    must(gm::line(&mut a, "/gg 1000000"));
    let axe = obj(&a, AXE);

    // away from a banker (a field outside Flaris): nothing
    must(gm::line(&mut a, "/teleport 1 6925 2995"));
    let m = a.log.len();
    must(bank::open(&mut a));
    assert!(
        find(&a, m, |x| matches!(x, Msg::BankWindow(_)).then_some(())).is_none(),
        "a bank window away from a banker"
    );

    // VS19 places Juria (Jeffo has the menu but no spawn)
    must(travel::to_npc(&mut a, "MaFl_Juria"));
    let m = a.log.len();
    must(bank::open(&mut a));
    let w = find(&a, m, |x| match x {
        Msg::BankWindow(w) => Some(w.mode),
        _ => None,
    });
    assert_eq!(w, Some(1), "the PIN window (the PIN is not 0000)");
    // before the PIN: upstream refuses (retail did not check: FIX)
    let r = must(bank::put(&mut a, 0, axe, 1));
    assert_eq!(count(&a, AXE), 1, "put before the PIN: {}", r.to_json());

    let pass = |a: &mut Actor<'_>, pin: &str| {
        let m = a.log.len();
        must(bank::confirm(a, pin));
        find(a, m, |x| match x {
            Msg::ConfirmBankPass(p) => Some(p.ok),
            _ => None,
        })
    };
    assert_eq!(pass(&mut a, "9999"), Some(false), "a wrong PIN");
    assert_eq!(pass(&mut a, "1234"), Some(true), "the right PIN");
    let change = |a: &mut Actor<'_>, old: &str, new: &str| {
        let m = a.log.len();
        must(bank::change_pin(a, old, new));
        find(a, m, |x| match x {
            Msg::ChangeBankPassNtf(p) => Some(p.ok),
            _ => None,
        })
    };
    assert_eq!(
        change(&mut a, "1111", "4321"),
        Some(false),
        "a change with the wrong PIN"
    );
    assert_eq!(change(&mut a, "1234", "4321"), Some(true), "a change");
    // upstream ends the bank session with the change: the window again
    must(bank::open(&mut a));
    assert_eq!(
        pass(&mut a, "1234"),
        Some(false),
        "the old PIN after the change"
    );
    assert_eq!(pass(&mut a, "4321"), Some(true), "the new PIN");

    // the axe in and out
    let m = a.log.len();
    must(bank::put(&mut a, 0, axe, 1));
    let banked = find(&a, m, |x| match x {
        Msg::PutItemBank(p) => p.item.clone(),
        _ => None,
    })
    .expect("no PutItemBank");
    assert_eq!(banked.item_id, must(a.define(AXE)));
    assert_eq!(count(&a, AXE), 0, "the axe still in the bag");
    let m = a.log.len();
    must(bank::get(&mut a, 0, banked.obj_id, 1));
    assert!(
        find(&a, m, |x| matches!(x, Msg::GetItemBank(_)).then_some(())).is_some(),
        "no GetItemBank"
    );
    assert_eq!(count(&a, AXE), 1, "the axe not back");

    // penya: in, out, more out than there is (clamped)
    let g = gold(&mut a);
    let gold_msg = |a: &Actor<'_>, m: usize| {
        find(a, m, |x| match x {
            Msg::PutGoldBank(p) => Some((i64::from(p.gold), i64::from(p.bank_gold))),
            _ => None,
        })
    };
    let m = a.log.len();
    must(bank::put_gold(&mut a, 0, 300_000));
    assert_eq!(gold_msg(&a, m), Some((g - 300_000, 300_000)));
    assert_eq!(gold(&mut a), g - 300_000);
    let m = a.log.len();
    must(bank::get_gold(&mut a, 0, 100_000));
    assert_eq!(gold_msg(&a, m), Some((g - 200_000, 200_000)));
    let m = a.log.len();
    must(bank::get_gold(&mut a, 0, 999_999));
    assert_eq!(gold_msg(&a, m), Some((g, 0)), "more out than there is");
    assert_eq!(gold(&mut a), g);
}

/// A character whose PIN was never set ("0000"): the change window, the first PIN, then the bank.
#[test]
fn bank_first_pin() {
    let Some(server) = common::start() else {
        return;
    };
    let options = SpawnOptions {
        unset_bank_pin: true,
        ..SpawnOptions::default()
    };
    let mut a = must(Actor::spawn_with(&server, "EcoFirstPin", options));
    must(gm::line(&mut a, &format!("/ci {AXE} 1")));
    let axe = obj(&a, AXE);
    must(travel::to_npc(&mut a, "MaFl_Juria"));

    let window = |a: &mut Actor<'_>| {
        let m = a.log.len();
        must(bank::open(a));
        find(a, m, |x| match x {
            Msg::BankWindow(w) => Some(w.mode),
            _ => None,
        })
    };
    let change = |a: &mut Actor<'_>, old: &str, new: &str| {
        let m = a.log.len();
        must(bank::change_pin(a, old, new));
        find(a, m, |x| match x {
            Msg::ChangeBankPassNtf(p) => Some(p.ok),
            _ => None,
        })
    };
    let pass = |a: &mut Actor<'_>, pin: &str| {
        let m = a.log.len();
        must(bank::confirm(a, pin));
        find(a, m, |x| match x {
            Msg::ConfirmBankPass(p) => Some(p.ok),
            _ => None,
        })
    };
    assert_eq!(window(&mut a), Some(0), "the change window (PIN 0000)");
    // the change window alone opens nothing (upstream's FIX: a put needs the confirmed PIN)
    must(bank::put(&mut a, 0, axe, 1));
    assert_eq!(count(&a, AXE), 1, "put before the first PIN");
    // the old PIN is "0000", nothing else; a refused change leaves it unset
    assert_eq!(change(&mut a, "1234", "4321"), Some(false), "a wrong old");
    assert_eq!(window(&mut a), Some(0), "the PIN set by a refused change");
    assert_eq!(change(&mut a, "0000", "4321"), Some(true), "the first PIN");
    // retail's client goes on to the PIN window without a new open (`CDPClient::OnChangeBankPass`)
    assert_eq!(pass(&mut a, "0000"), Some(false), "0000 after the change");
    assert_eq!(pass(&mut a, "4321"), Some(true), "the first PIN typed");
    must(bank::put(&mut a, 0, axe, 1));
    assert_eq!(count(&a, AXE), 0, "the bank is not open");

    // saved: after a new login the PIN window, and the same PIN
    must(a.leave());
    drop(a);
    let mut a = must(Actor::spawn(&server, "EcoFirstPin"));
    assert!(a.rejoined, "not the saved character");
    must(travel::to_npc(&mut a, "MaFl_Juria"));
    assert_eq!(window(&mut a), Some(1), "the PIN window after a login");
    assert_eq!(pass(&mut a, "4321"), Some(true), "the PIN after a login");
}

#[test]
fn mail_postage_fee_and_expiry() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = spawn(&server, "EcoMailA");
    let mut b = spawn(&server, "EcoMailB");
    must(gm::line(&mut a, &format!("/ci {AXE} 1")));
    must(gm::line(&mut a, "/gg 1000000"));
    let to_b = b.name.clone();
    let me = a.name.clone();

    // away from a post box: nothing leaves
    let g = gold(&mut a);
    let r = must(mail::send(&mut a, &to_b, None, 1000, "far"));
    assert_eq!(
        gold(&mut a),
        g,
        "a mail sent away from a post box: {}",
        r.to_json()
    );

    must(travel::to_npc(&mut a, "MaFl_Postbox"));
    // to oneself
    let r = must(mail::send(&mut a, &me, None, 1000, "self"));
    // retail `AddDiagText( prj.GetText( TID_GAME_MSGSELFSENDERROR ) )`: a text line, not a defined text
    let tid = must(a.define("TID_GAME_MSGSELFSENDERROR"));
    let want = a.host().data().texts.get(tid).to_owned();
    assert!(
        !want.is_empty() && r.diff.texts.contains(&want),
        "no TID_GAME_MSGSELFSENDERROR line ({want:?}): {}",
        r.to_json()
    );
    assert_eq!(gold(&mut a), g, "a mail to oneself took penya");

    // the axe and 10,000 penya: the axe, 10,000 and the postage of 500 leave
    let axe = obj(&a, AXE);
    must(mail::send(&mut a, &to_b, Some((axe, 1)), 10_000, "first"));
    assert_eq!(gold(&mut a), g - 10_500, "postage + penya");
    assert_eq!(count(&a, AXE), 0);
    must(b.drain());
    must(mail::mailbox(&mut b));
    let mails = mail::last_box(&b).expect("no mailbox");
    assert_eq!(mails.len(), 1, "{mails:?}");
    let first = mails[0].clone();
    assert_eq!(
        (first.item.as_ref().map(|i| i.item_id), first.gold),
        (Some(must(b.define(AXE))), 10_000)
    );
    let bg = gold(&mut b);
    must(mail::take_gold(&mut b, first.mail_id));
    assert_eq!(gold(&mut b), bg + 10_000, "the mail's penya");
    must(mail::take_item(&mut b, first.mail_id));
    assert_eq!(
        (count(&b, AXE), gold(&mut b)),
        (1, bg + 10_000),
        "a fresh item costs nothing"
    );

    // a second axe, taken after 10.5 days: retail's fee (the axe costs 626,800: b needs the penya)
    must(gm::line(&mut b, "/gg 1000000"));
    must(gm::line(&mut a, &format!("/ci {AXE} 1")));
    let axe = obj(&a, AXE);
    must(mail::send(&mut a, &to_b, Some((axe, 1)), 0, "second"));
    // and a third mail, never taken
    must(mail::send(&mut a, &to_b, None, 1, "third"));
    must(b.drain());
    must(mail::mailbox(&mut b));
    let mails = mail::last_box(&b).unwrap();
    let second = mails.iter().find(|m| m.title == "second").unwrap().mail_id;
    let third = mails.iter().find(|m| m.title == "third").unwrap().mail_id;
    must(b.skip(DAY_TICKS * 21 / 2));
    let cost: i64 = prop(AXE, "dwCost").parse().unwrap();
    // retail: whole days (`GetTotalDays`), nDay = 16 - 10 = 6, (int)( cost * (float)( 8 - 6 ) / 8 )
    let n_day = 16 - 10;
    let fee = (cost as f32 * ((8 - n_day) as f32 / 8.0_f32)) as i64;
    let bg = gold(&mut b);
    must(mail::take_item(&mut b, second));
    assert_eq!(count(&b, AXE), 2, "the second axe");
    assert_eq!(
        bg - gold(&mut b),
        fee,
        "the fee after 10.5 days (cost {cost})"
    );

    // past 15 days: the third mail is gone (the expiry runs every 60 s)
    // still there at 10.5 days, after an expiry pass (every 60 s, counted in passes: fast-forward) ...
    must(b.fast_forward(1_000));
    must(mail::mailbox(&mut b));
    let mails = mail::last_box(&b).unwrap();
    assert!(
        mails.iter().any(|m| m.mail_id == third),
        "the third mail gone at 10.5 days: {mails:?}"
    );
    // ... gone past 15
    must(b.skip(DAY_TICKS * 5));
    must(b.fast_forward(1_000));
    let mark = b.log.len();
    must(mail::mailbox(&mut b));
    let mails = find(&b, mark, |x| match x {
        Msg::QueryMailBoxNtf(n) => Some(n.mails.clone()),
        _ => None,
    })
    .expect("no fresh mailbox");
    assert!(
        mails.iter().all(|m| m.mail_id != third),
        "the third mail outlived 15 days: {mails:?}"
    );
}

/// The storage fee around its first paid day and at a second point (10.5 days: `mail_postage_fee_and_expiry`).
#[test]
fn mail_fee_by_day() {
    const HOUR_TICKS: u64 = 3_600 * 15;
    // (age in half hours, eighths of the cost). Half an hour past each full hour: the clock runs on during the test.
    // nDay = 16 - whole days, the fee (8 - nDay) / 8, below 0 -> 0
    const POINTS: [(u64, i64, &str); 5] = [
        (2 * 168 + 1, 0, "168 h: the last free hour"),
        (2 * 169 + 1, 0, "169 h: (8 - 9) / 8, clamped to 0"),
        (2 * 24 * 9 - 1, 0, "day 8, its last half hour: 0 / 8"),
        (2 * 24 * 9 + 1, 1, "day 9"),
        (2 * 24 * 14 + 1, 6, "day 14"),
    ];
    let Some(server) = common::start() else {
        return;
    };
    let mut a = spawn(&server, "EcoFeeA");
    let mut b = spawn(&server, "EcoFeeB");
    let to_b = b.name.clone();
    must(gm::line(&mut a, "/gg 10000"));
    must(gm::line(&mut b, "/gg 1000000"));
    must(travel::to_npc(&mut a, "MaFl_Postbox"));
    for (i, _) in POINTS.iter().enumerate() {
        must(gm::line(&mut a, &format!("/ci {AXE} 1")));
        let axe = obj(&a, AXE);
        must(mail::send(
            &mut a,
            &to_b,
            Some((axe, 1)),
            0,
            &format!("fee {i}"),
        ));
        assert_eq!(count(&a, AXE), 0, "mail {i} not sent");
    }
    must(b.drain());
    must(mail::mailbox(&mut b));
    let mails = mail::last_box(&b).expect("no mailbox");
    assert_eq!(mails.len(), POINTS.len(), "{mails:?}");

    let cost: i64 = prop(AXE, "dwCost").parse().unwrap();
    let mut age = 0;
    for (i, (half_hours, eighths, what)) in POINTS.into_iter().enumerate() {
        must(b.skip((half_hours - age) * HOUR_TICKS / 2));
        age = half_hours;
        let title = format!("fee {i}");
        let id = mails.iter().find(|m| m.title == title).unwrap().mail_id;
        let had = gold(&mut b);
        must(mail::take_item(&mut b, id));
        assert_eq!(count(&b, AXE), i as i32 + 1, "the axe not taken: {what}");
        assert_eq!(
            had - gold(&mut b),
            cost * eighths / 8,
            "the fee at {what} (cost {cost})"
        );
    }
}

#[test]
fn a_stall_and_a_buyer() {
    let Some(server) = common::start() else {
        return;
    };
    let mut s = spawn(&server, "EcoSeller");
    let mut c = spawn(&server, "EcoBuyer");
    must(gm::line(&mut s, &format!("/ci {FOOD} 5")));
    must(gm::line(&mut c, "/gg 1000"));
    let food = obj(&s, FOOD);

    // near an NPC: refused
    must(travel::to_npc(&mut s, "MaFl_Postbox"));
    let m = s.log.len();
    let r = must(vendor::register_item(&mut s, 0, food, 3, 400));
    assert!(said(&s, &r, "TID_GAME_NPC_RADIUS"), "{}", r.to_json());
    assert!(
        find(&s, m, |x| matches!(x, Msg::RegisterPVendorItemNtf(_))
            .then_some(()))
        .is_none(),
        "registered near an NPC"
    );

    // in the field, both of them
    for x in [&mut s, &mut c] {
        must(gm::line(x, "/teleport 1 6925 2995"));
    }
    let m = s.log.len();
    must(vendor::register_item(&mut s, 0, food, 3, 400));
    assert!(
        find(&s, m, |x| matches!(x, Msg::RegisterPVendorItemNtf(_))
            .then_some(()))
        .is_some(),
        "not registered"
    );
    let m = s.log.len();
    // a title of 6..32 characters: retail's client refuses others with TID_DIAG_0011 (`WndVendor.cpp:352`), and
    // upstream's server does the same
    let r = must(vendor::open(&mut s, "Fresh food"));
    assert!(
        find(&s, m, |x| matches!(x, Msg::PVendorOpenNtf(_)).then_some(())).is_some(),
        "not opened: {}",
        r.to_json()
    );
    let sg = gold(&mut s);

    let m = c.log.len();
    must(vendor::browse(&mut c, s.obj_id));
    let entry = find(&c, m, |x| match x {
        Msg::PVendorItem(p) => p.entries.first().cloned(),
        _ => None,
    })
    .expect("no PVendorItem");
    assert_eq!((entry.count, entry.price), (3, 400));
    let food_id = must(c.define(FOOD));
    // two of three: 800 penya to the seller, two foods to the buyer
    let r = must(vendor::buy(&mut c, s.obj_id, 0, food_id, 2));
    assert_eq!((count(&c, FOOD), gold(&mut c)), (2, 200), "{}", r.to_json());
    must(s.drain());
    assert_eq!(
        (count(&s, FOOD), gold(&mut s)),
        (3, sg + 800),
        "the seller's side"
    );
    // the last one costs more than the buyer has
    let r = must(vendor::buy(&mut c, s.obj_id, 0, food_id, 1));
    assert!(said(&c, &r, "TID_GAME_LACKMONEY"), "{}", r.to_json());
    assert_eq!((count(&c, FOOD), gold(&mut c)), (2, 200));
}

/// The last unit of an entry, and more than an entry holds.
#[test]
fn a_stall_sells_out() {
    const DISH: &str = "II_CHR_FOO_COO_BULLHAMS";
    let Some(server) = common::start() else {
        return;
    };
    let mut s = spawn(&server, "EcoSellOut");
    let mut c = spawn(&server, "EcoBuyOut");
    must(gm::line(&mut s, &format!("/ci {FOOD} 5")));
    must(gm::line(&mut s, &format!("/ci {DISH} 4")));
    must(gm::line(&mut c, "/gg 2000"));
    let (food, dish) = (obj(&s, FOOD), obj(&s, DISH));
    let (food_id, dish_id) = (must(c.define(FOOD)), must(c.define(DISH)));
    for x in [&mut s, &mut c] {
        must(gm::line(x, "/teleport 1 6925 2995"));
    }
    // three of the five foods, and the whole stack of dishes
    must(vendor::register_item(&mut s, 0, food, 3, 400));
    must(vendor::register_item(&mut s, 1, dish, 4, 100));
    must(vendor::open(&mut s, "Fresh food"));
    let (sg, cg) = (gold(&mut s), gold(&mut c));
    // the entries a visitor sees: (stall slot, count). Opens the stall's window anew and leaves it open: retail tells
    // the count left only to the owner and to those who have the stall open (`AddPVendorItemNum`, `User.cpp:5380`)
    let entries = |c: &mut Actor<'_>, seller: u32| -> Vec<(u32, i32)> {
        must(vendor::stop_browsing(c, seller));
        let m = c.log.len();
        must(vendor::browse(c, seller));
        let seen = find(c, m, |x| match x {
            Msg::PVendorItem(p) => Some(p.entries.iter().map(|e| (e.slot, e.count)).collect()),
            _ => None,
        });
        seen.expect("no PVendorItem")
    };
    // what both are told is left: (stall slot, count)
    let left = |x: &Actor<'_>, m: usize| {
        find(x, m, |e| match e {
            Msg::PVendorItemNum(n) => Some((n.slot, n.remaining)),
            _ => None,
        })
    };
    assert_eq!(entries(&mut c, s.obj_id), [(0, 3), (1, 4)], "the stall");

    // two, then the last one: the entry is gone, the seller keeps the two foods that were not for sale
    must(vendor::buy(&mut c, s.obj_id, 0, food_id, 2));
    assert_eq!(entries(&mut c, s.obj_id), [(0, 1), (1, 4)], "after two");
    must(s.drain());
    let (ms, mc) = (s.log.len(), c.log.len());
    must(vendor::buy(&mut c, s.obj_id, 0, food_id, 1));
    must(s.drain());
    assert_eq!((left(&s, ms), left(&c, mc)), (Some((0, 0)), Some((0, 0))));
    assert_eq!((count(&s, FOOD), count(&c, FOOD)), (2, 3), "the last food");
    assert_eq!((gold(&mut s), gold(&mut c)), (sg + 1_200, cg - 1_200));
    assert_eq!(entries(&mut c, s.obj_id), [(1, 4)], "the sold-out entry");
    // the buyer could pay for another one: there is none
    let r = must(vendor::buy(&mut c, s.obj_id, 0, food_id, 1));
    assert_eq!(
        (count(&s, FOOD), count(&c, FOOD), gold(&mut c)),
        (2, 3, cg - 1_200),
        "bought from a sold-out entry: {}",
        r.to_json()
    );

    // 99 of four: the four, for the price of four. The buyer has 800, so 99 (9,900) would be LACKMONEY: the count
    // is cut before the purse is asked
    let (ms, mc) = (s.log.len(), c.log.len());
    let r = must(vendor::buy(&mut c, s.obj_id, 1, dish_id, 99));
    must(s.drain());
    assert_eq!(
        (count(&s, DISH), count(&c, DISH)),
        (0, 4),
        "more than the entry holds: {}",
        r.to_json()
    );
    assert_eq!((gold(&mut s), gold(&mut c)), (sg + 1_600, cg - 1_600));
    assert_eq!((left(&s, ms), left(&c, mc)), (Some((1, 0)), Some((1, 0))));
    assert_eq!(entries(&mut c, s.obj_id), [], "both entries sold out");
}

/// Runs one trade: `a` asks, `b` accepts, `put` fills the sides, both press OK, `a` confirms, `b` confirms last.
/// Returns what each of the two was told by the last confirm: `(consented, cancelled)` of `a`, then of `b`.
fn trade_once<'h>(
    a: &mut Actor<'h>,
    b: &mut Actor<'h>,
    put: &dyn Fn(&mut Actor<'h>, &mut Actor<'h>),
) -> [(bool, bool); 2] {
    use ours_actor::systems::trade;
    must(trade::request(a, b.obj_id));
    must(b.drain());
    must(trade::accept(b, a.obj_id));
    must(a.drain());
    put(a, b);
    must(trade::ok(a));
    must(trade::ok(b));
    must(trade::confirm(a));
    must(b.drain());
    let marks = [a.log.len(), b.log.len()];
    // an error when the trade is cancelled: the logs below say which
    let _ = trade::confirm(b);
    must(a.drain());
    must(b.drain());
    let told = |x: &Actor<'_>, m: usize| {
        (
            find(x, m, |e| matches!(e, Msg::TradeConsent(_)).then_some(())).is_some(),
            find(x, m, |e| matches!(e, Msg::TradeCancelNtf(_)).then_some(())).is_some(),
        )
    };
    [told(a, marks[0]), told(b, marks[1])]
}

const WENT_THROUGH: [(bool, bool); 2] = [(true, false); 2];
const CANCELLED: [(bool, bool); 2] = [(false, true); 2];

#[test]
fn trade_full_bag_and_gold_cap() {
    use ours_actor::systems::trade;
    let Some(server) = common::start() else {
        return;
    };
    let mut a = spawn(&server, "EcoTradeA");
    let mut b = spawn(&server, "EcoTradeB");
    for x in [&mut a, &mut b] {
        // two axes (`/ci` of a weapon makes one a line)
        for _ in 0..2 {
            must(gm::line(x, &format!("/ci {AXE} 1")));
        }
        must(gm::line(x, &format!("/ci {FOOD} 5")));
        must(gm::line(x, "/gg 10000"));
    }
    let state = |x: &mut Actor<'_>| (count(x, AXE), count(x, FOOD), gold(x));
    let (sa, sb) = (state(&mut a), state(&mut b));
    assert_eq!((sa.0, sa.1, sb.0, sb.1), (2, 5, 2, 5), "the setup");

    // the controls, both ways: an axe, a food and 1,000 penya to a side with room for all of it
    let give = |x: &mut Actor<'_>| {
        let (axe, food) = (obj(x, AXE), obj(x, FOOD));
        must(trade::put(x, 0, axe, 1));
        must(trade::put(x, 1, food, 1));
        must(trade::put_gold(x, 1_000));
    };
    let told = trade_once(&mut a, &mut b, &|a, _| give(a));
    assert_eq!(told, WENT_THROUGH, "the control, a gives");
    assert_eq!(state(&mut a), (1, 4, sa.2 - 1_000), "a gave");
    assert_eq!(state(&mut b), (3, 6, sb.2 + 1_000), "b received");
    let told = trade_once(&mut a, &mut b, &|_, b| give(b));
    assert_eq!(told, WENT_THROUGH, "the control, b gives");
    assert_eq!(state(&mut a), sa, "a received");
    assert_eq!(state(&mut b), sb, "b gave");

    // penya at the cap, first b's, then a's too (bags roomy): the other's 1,000 would overflow it. The giver's
    // own purse only falls, so the receiver's is the one cause
    for a_gives in [true, false] {
        let full = if a_gives { &mut b } else { &mut a };
        let have = gold(full);
        must(gm::line(full, &format!("/gg {}", 2_147_483_000 - have)));
        assert_eq!(gold(full), 2_147_483_000, "the purse at the cap");
        let before = (state(&mut a), state(&mut b));
        let told = trade_once(&mut a, &mut b, &|a, b| {
            must(trade::put_gold(if a_gives { a } else { b }, 1_000));
        });
        assert_eq!(told, CANCELLED, "an overflowing purse, a gives: {a_gives}");
        assert_eq!(
            (state(&mut a), state(&mut b)),
            before,
            "an overflowing trade moved something, a gives: {a_gives}"
        );
    }

    // a full bag, first b's, then a's too: the giver receives nothing, so its own bag does not matter. Retail
    // compares the free slots with the number of offered items: a food that would merge into the receiver's stack
    // is refused like the axe (and only that case shows the slot rule: an axe does not fit anyway)
    for a_gives in [true, false] {
        let full = if a_gives { &mut b } else { &mut a };
        let inv = must(full.inventory());
        for _ in 1..inv.capacity as usize - inv.items.len() {
            must(gm::line(full, "/ci II_WEA_SWO_WOODEN 1"));
        }
        // one slot free, one item offered: it fits, and fills the bag
        let had = count(full, AXE);
        let told = trade_once(&mut a, &mut b, &|a, b| {
            let giver = if a_gives { a } else { b };
            let id = obj(giver, AXE);
            must(trade::put(giver, 0, id, 1));
        });
        assert_eq!(told, WENT_THROUGH, "the last free slot, a gives: {a_gives}");
        let full = if a_gives { &mut b } else { &mut a };
        assert_eq!(count(full, AXE), had + 1, "the axe for the last slot");
        let inv = must(full.inventory());
        assert_eq!(inv.items.len(), inv.capacity as usize, "the bag not full");
        assert_eq!(count(full, FOOD), 5, "no food stack to merge into");
        let before = (state(&mut a), state(&mut b));
        for item in [AXE, FOOD] {
            let told = trade_once(&mut a, &mut b, &|a, b| {
                let giver = if a_gives { a } else { b };
                let id = obj(giver, item);
                must(trade::put(giver, 0, id, 1));
            });
            assert_eq!(told, CANCELLED, "{item} to a full bag, a gives: {a_gives}");
            assert_eq!(
                (state(&mut a), state(&mut b)),
                before,
                "{item} to a full bag moved something, a gives: {a_gives}"
            );
        }
    }
}
