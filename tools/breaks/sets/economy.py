"""Break sets for crates/ours-actor/tests/economy.rs (format: ../README.md)."""
from paths import G, R

SETS = {
    # item 11, economy (economy.rs)
    "econ_bank": ("economy", "bank_pin_store_withdraw", [
        ("bank anywhere", G + "econ/bank/handlers.rs",
         "        .close_npc(MMI_BANKING, m.core.world, m.core.layer, m.core.pos)\n        .is_some()\n}",
         "        .close_npc(MMI_BANKING, m.core.world, m.core.layer, m.core.pos)\n        .is_some()\n        || true\n}"),
        ("any PIN", G + "econ/bank/handlers.rs", "    if !right {\n        let locked = svc",
         "    if false && !right {\n        let locked = svc"),
        ("no PIN needed", G + "econ/bank/handlers.rs", "    s.pin_confirmed.then_some(s)", "    Some(s)"),
        ("out unclamped", G + "econ/bank/handlers.rs", "            (want.min(bank.gold), wallet)",
         "            (want, wallet)"),
    ]),
    "econ_mail": ("economy", "mail_postage_fee_and_expiry", [
        ("postage 400", G + "econ/mail/mod.rs", "pub const POSTAGE: i64 = 500;", "pub const POSTAGE: i64 = 400;"),
        ("mail to oneself", G + "econ/mail/handlers.rs",
         "    if receiver == sender {\n        diag(&mut fx, env.data(), TID_GAME_MSGSELFSENDERROR);",
         "    if false {\n        diag(&mut fx, env.data(), TID_GAME_MSGSELFSENDERROR);"),
        ("post anywhere", G + "econ/mail/handlers.rs",
         "            .close_npc(MMI_POST, m.core.world, m.core.layer, m.core.pos)\n            .is_none()",
         "            .close_npc(MMI_POST, m.core.world, m.core.layer, m.core.pos)\n            .is_none()\n            && false"),
        ("fee in part days", R + "item/price.rs", "    let days = (elapsed / 86_400.0).floor();",
         "    let days = elapsed / 86_400.0;"),
        ("kept 16 days", G + "econ/mail/mod.rs", "pub const MAX_KEEP_MAX_DAY: i64 = 15;",
         "pub const MAX_KEEP_MAX_DAY: i64 = 16;"),
        ("kept 10 days", G + "econ/mail/mod.rs", "pub const MAX_KEEP_MAX_DAY: i64 = 15;",
         "pub const MAX_KEEP_MAX_DAY: i64 = 10;"),
    ]),
    "econ_stall": ("economy", "a_stall_and_a_buyer", [
        ("stall by an NPC", G + "econ/vendor/handlers.rs",
         "        .any_menu_npc_within_xz(m.core.world, m.core.layer, m.core.pos, radius)\n    {",
         "        .any_menu_npc_within_xz(m.core.world, m.core.layer, m.core.pos, radius)\n        && false\n    {"),
        ("short buyer buys", G + "econ/vendor/purchase.rs",
         "    if price > 0 && i64::from(bp.items.gold) < total {\n        return Verdict::Text(TID_GAME_LACKMONEY);",
         "    if false {\n        return Verdict::Text(TID_GAME_LACKMONEY);"),
        ("seller unpaid", G + "econ/vendor/purchase.rs", "        (i64::from(gold[1]) + total) as i32,",
         "        (i64::from(gold[1])) as i32,"),
    ]),
    "econ_trade": ("economy", "trade_full_bag_and_gold_cap", [
        ("full bag accepted", G + "econ/trade/commit.rs",
         "        if p.items.inventory.empty_count() < session.side[1 - i].offered() {", "        if false {"),
        ("gold overflow accepted", G + "econ/trade/commit.rs",
         "        if give < 0 || give > have || !(0..=GOLD_MAX).contains(&after) {",
         "        if give < 0 || give > have {"),
    ]),
    # from the tier-2 wider review (#70, issue #111); was `r70_mail` in its scratch driver
    "econ_mail_fee": ("economy", "mail_postage_fee_and_expiry", [
        ("fee threshold 100 h", R + "item/price.rs",
         "    if 360_u32.saturating_sub(keep_h) > 168 {", "    if 360_u32.saturating_sub(keep_h) > 100 {"),
        ("fee one eighth short", R + "item/price.rs",
         "        let custody = (8_i32.wrapping_sub(n_day)) as f32 / 8.0_f32;",
         "        let custody = (7_i32.wrapping_sub(n_day)) as f32 / 8.0_f32;"),
    ]),
}
