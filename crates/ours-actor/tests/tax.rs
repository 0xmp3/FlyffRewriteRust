//! Tax (test coverage plan, item 24): the weekly tax change without a continent owner, and what shops charge then,
//! against retail V15's C++ (VS19 `Source`, `__TAX`, `__VER >= 12`).
//!
//! A continent's rates come from the Secret Room's winning guild (items 13 / 28, M). A new entry starts set
//! (`__TAXINFO()`: `bSetTaxRate = TRUE;`, `Tax.h:75`; an empty DB stores just that, `LoadTaxInfo` ~742), and only
//! `CTax::SetNextSecretRoomGuild` with a real winner clears it (`Tax.cpp:333`; its only caller is the Secret Room's
//! `MONSTER_WIN` branch, `SecretRoom.cpp:1236`, so its `NULL_ID` branch is never reached in V15; brief review,
//! 2026-12-17). `SetChangeNextTax` (`:231`) then gives a SET entry its next rates, zero without a winner (`nTaxRate =
//! nNextTaxRate`); `MinTaxRate` (5, `Tax.lua`) only goes to a winner who set nothing. So with no winner, retail's
//! change leaves both rates at 0 and shops untaxed (`GetPurchaseTaxRate` = `nTaxRate * 0.1f * 0.1f` = 0). Upstream
//! reaches the same state by another path (`event/tax/mod.rs`: `rate_set = guild.is_none()`).
//!
//! Checked: the change runs (GM `/TaxApplyNow`, retail's `SetApplyTaxRateNow`: the round moves on), East and West
//! stay 0 / 0 and set, and a Flaris vendor's buy and sell prices are the same before and after (weak on its own:
//! the rates were 0 before too; the state line is the real check). The taxed prices
//! (`nCost + (int)( nCost * rate )` on a buy, `cost / 4 - (int)( .. * rate )` on a sale) need a winner: with item 28.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^tax::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use ours_actor::Actor;
use ours_actor::systems::{gm, items, shop, travel};

/// Buys one of `item` and sells it back: `(paid, got)`.
fn buy_and_sell(a: &mut Actor<'_>, item: u32) -> (i64, i64) {
    let r = must(shop::buy(a, item, 1));
    let (g0, g1) = r.diff.value("gold").expect("no gold paid");
    let bought = items::held(a)
        .into_iter()
        .rfind(|h| h.item_id == item)
        .unwrap();
    let r = must(shop::sell(a, bought.obj_id, 1));
    let (s0, s1) = r.diff.value("gold").expect("no gold back");
    (g0 - g1, s1 - s0)
}

/// The tax state line (`/content tax`).
fn state(a: &mut Actor<'_>) -> String {
    let r = must(gm::line(a, "/content tax"));
    r.settled.data["lines"][0].as_str().unwrap_or("").to_owned()
}

#[test]
fn the_change_without_an_owner_leaves_shops_untaxed() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "TaxPayer"));
    must(gm::line(&mut a, "/gg 5000000"));
    let data = server.handle().data();
    let mut vendors: Vec<_> = data
        .npcs
        .by_key
        .iter()
        .filter(|(k, n)| {
            k.to_ascii_lowercase().starts_with("mafl_")
                && n.vendor.tabs.iter().any(|t| !t.stock.is_empty())
        })
        .map(|(k, _)| k.clone())
        .collect();
    vendors.sort();
    let key = vendors.first().expect("a Flaris vendor").clone();
    let npc = travel::npc_of(&must(travel::to_npc(&mut a, &key)));
    must(shop::open(&mut a, npc));
    // the dearest ware in stock: even 1 % would show on it
    let ware = *shop::wares(&a)
        .iter()
        .filter(|w| w.num > 0)
        .max_by_key(|w| data.item(w.item_id).map_or(0, |p| p.cost))
        .expect("a ware in stock");

    let s0 = state(&mut a);
    let (p0, g0) = buy_and_sell(&mut a, ware.item_id);
    assert!(p0 >= 100, "the ware is too cheap to show a rate: {p0}");
    must(gm::line(&mut a, "/TaxApplyNow"));
    must(a.wait_ticks(3));
    let s1 = state(&mut a);
    let (p1, g1) = buy_and_sell(&mut a, ware.item_id);
    eprintln!(
        "{s0}\n{s1}\n{key} ware {}: buy {p0} -> {p1}, sell {g0} -> {g1}",
        ware.item_id
    );
    // the change ran: the round moved on
    let round = |s: &str| {
        s.split("round ")
            .nth(1)
            .and_then(|r| r.split(',').next())
            .and_then(|r| r.trim().parse::<u32>().ok())
            .unwrap_or_else(|| panic!("no round in {s:?}"))
    };
    assert_eq!(round(&s1), round(&s0) + 1, "the change did not run");
    for cont in ["East", "West"] {
        // a fresh server starts set, ownerless, 0 / 0 (else the check after the change proves less)
        assert!(
            s0.contains(&format!("{cont} none 0/0 next none set")),
            "{cont} at the start: {s0}"
        );
        assert!(
            s1.contains(&format!("{cont} none 0/0 next none set")),
            "{cont} after the change without a winner: {s1} (retail: 0 / 0, set)"
        );
    }
    assert_eq!((p1, g1), (p0, g0), "shops taxed without a continent owner");
}
