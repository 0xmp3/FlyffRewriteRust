"""Break sets for crates/ours-actor/tests/housing.rs (format: ../README.md)."""
from paths import G

SETS = {
    "housing": ("housing", "furniture", [
        ("listed twice", G + "event/housing/requests.rs",
         "    if room.index_of(item.item_id).is_some() {\n        notice::defined(ctx, p, TID_GAME_HOUSING_ADDITION_FAIL",
         "    if false && room.index_of(item.item_id).is_some() {\n        notice::defined(ctx, p, TID_GAME_HOUSING_ADDITION_FAIL"),
        ("keep time halved", G + "event/housing/requests.rs",
         "saturating_add(i64::from(minutes).saturating_mul(60))", "saturating_add(i64::from(minutes).saturating_mul(30))"),
        ("installs outside the room", G + "event/housing/requests.rs",
         "    if !in_own_room {\n        return;\n    }", "    let _ = in_own_room;"),
        ("two of a kind", G + "event/housing/requests.rs",
         "        if (prop.item_kind3 == IK3_PROPS && count >= 2) || count >= 1 {", "        if count >= 2 {"),
        ("no furniture effect", G + "event/housing/room.rs",
         "    if let Some(a) = avatar {\n        apply_buff(svc, ctx, a, entry.item);\n    }\n    obj",
         "    let _ = avatar;\n    obj"),
        ("effect kept when removed", G + "event/housing/room.rs",
         "    if let Some(a) = avatar {\n        crate::buff::api::remove_item(svc, ctx, a, entry.item);\n    }\n}",
         "    let _ = avatar;\n}"),
        ("strangers may visit", G + "event/housing/requests.rs",
         "        if !room.is_allowed(me) || !near {", "        if !near {"),
        ("no drive-out", G + "event/housing/requests.rs",
         "        go_out(ctx, PlayerRef(avatar));\n    }\n}", "        let _ = avatar;\n    }\n}"),
        ("no expiry", G + "event/housing/mod.rs",
         "                .filter(|i| !i.pending && i.keep_until <= now)", "                .filter(|i| !i.pending && i.keep_until <= now && false)"),
    ]),
}
