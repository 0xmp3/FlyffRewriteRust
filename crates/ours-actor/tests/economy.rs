//! The economy (test coverage plan, item 11): the bank (PIN, store, withdraw, penya), mail (postage, attachments,
//! the storage fee, the 15-day expiry), a player stall bought from by a second actor, and a trade's two edges (a
//! full bag, the penya cap).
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
//!   kept: the test checks upstream's refusal).
//! - **Mail** (`OnQueryPostMail` `:7208`): postage 500 (non-KOR), a mail to oneself -> `TID_GAME_MSGSELFSENDERROR`,
//!   only at a post box (`MMI_POST`); the item and `postage + gold` leave the sender. `OnQueryGetMailItem`: after
//!   `MAX_KEEP_BASIC_DAY` (7) days a fee `(int)( GetCost() * (float)( 15 - 7 - nDay ) / 8 )` with `nDay = 16 -
//!   ts.GetTotalDays()` (whole days, `post.cpp:61`); `GetCost()` of an item without `+N` is `dwCost`. Mails older
//!   than `MAX_KEEP_MAX_DAY` (15) days are deleted (`CPost::Process`). (Retail measures the span from the day of
//!   the month, `post.cpp:72`, a bug across months; upstream uses full timestamps, PL-073.)
//! - **Stall** (`OnRegisterPVendorItem`, `OnPVendorOpen`, `OnBuyPVendorItem`, `CVTInfo::VendorSellItem`): near an
//!   NPC -> `TID_GAME_NPC_RADIUS`; a buyer short of `num * cost` -> `TID_GAME_LACKMONEY`; else the buyer pays
//!   `cost * num` to the owner and gets the items, the stall's count falls.
//! - **Trade** (`CVTInfo::TradeLastConfirm`, `MoverItem.cpp:351`): a side whose free slots are fewer than the other
//!   side's items, or whose penya would overflow (`CheckTradeGold`), cancels the trade for both
//!   (`AddTradeCancel`); nothing moves.
//!
//! Stand-ins, named: `/ci`, `/gg`, `/teleport` (to the stall's field), `Actor::skip` (the mail's days). Not
//! covered: the comm bank, the instant-bank item, the PIN lockout (upstream's own), guild banks, mail to an
//! offline player, the mailbox's 50-mail cap, unregistering stall goods, a stall's close on death.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^economy::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{bank, gm, items, mail, travel, vendor};
use ours_actor::{Actor, Report};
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

#[test]
fn trade_full_bag_and_gold_cap() {
    use ours_actor::systems::trade;
    let Some(server) = common::start() else {
        return;
    };
    let mut a = spawn(&server, "EcoTradeA");
    let mut b = spawn(&server, "EcoTradeB");
    // two axes (`/ci` of a weapon makes one a line)
    for _ in 0..2 {
        must(gm::line(&mut a, &format!("/ci {AXE} 1")));
    }
    assert_eq!(count(&a, AXE), 2);
    must(gm::line(&mut a, "/gg 10000"));
    let axe = obj(&a, AXE);
    let consented = |a: &Actor<'_>, m: usize| {
        a.log[m..]
            .iter()
            .any(|e| matches!(e.msg, Msg::TradeConsent(_)))
    };
    let run = |a: &mut Actor<'_>, b: &mut Actor<'_>, put: &dyn Fn(&mut Actor<'_>)| {
        must(trade::request(a, b.obj_id));
        must(b.drain());
        must(trade::accept(b, a.obj_id));
        put(a);
        must(trade::ok(a));
        must(trade::ok(b));
        must(trade::confirm(a));
        let m = a.log.len();
        let _ = trade::confirm(b);
        must(a.drain());
        a.log[m..]
            .iter()
            .any(|e| matches!(e.msg, Msg::TradeCancelNtf(_)))
    };
    // the control: an axe and 1,000 penya to a b with room and penya to spare go through
    let m = a.log.len();
    let cancelled = run(&mut a, &mut b, &|a: &mut Actor<'_>| {
        must(trade::put(a, 0, axe, 1));
        must(trade::put_gold(a, 1_000));
    });
    assert!(
        !cancelled && consented(&a, m),
        "the control trade did not go through"
    );
    assert_eq!(
        (count(&a, AXE), count(&b, AXE)),
        (1, 1),
        "the axe did not move"
    );

    // b's penya at the cap (bag roomy): a's 1,000 would overflow it
    let bg = gold(&mut b);
    must(gm::line(&mut b, &format!("/gg {}", 2_147_483_000 - bg)));
    let bg = gold(&mut b);
    assert!(bg > 2_147_483_647 - 1_000, "b's penya {bg}");
    let ag = gold(&mut a);
    let cancelled = run(&mut a, &mut b, &|a: &mut Actor<'_>| {
        must(trade::put_gold(a, 1_000));
    });
    assert!(cancelled, "an overflowing trade was not cancelled");
    assert_eq!((gold(&mut a), gold(&mut b)), (ag, bg), "penya moved");

    // b's bag full: the trade is cancelled at the last confirm, nothing moves (upstream checks twice: the slot
    // rule of `commit.rs` step 4 and the move itself, so breaking one of them alone still cancels)
    let inv = must(b.inventory());
    let free = inv.capacity as usize - inv.items.len();
    for _ in 0..free {
        must(gm::line(&mut b, "/ci II_WEA_SWO_WOODEN 1"));
    }
    let inv = must(b.inventory());
    assert_eq!(inv.items.len(), inv.capacity as usize, "b's bag not full");
    let axe = obj(&a, AXE);
    let cancelled = run(&mut a, &mut b, &|a: &mut Actor<'_>| {
        must(trade::put(a, 0, axe, 1));
    });
    assert!(cancelled, "a full bag did not cancel the trade");
    assert_eq!((count(&a, AXE), count(&b, AXE)), (1, 1), "the axe moved");
}
