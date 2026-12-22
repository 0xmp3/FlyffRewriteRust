"""Break sets for crates/ours-actor/tests/v15_rules.rs (format: ../README.md)."""
from paths import G, R

SETS = {
    # from the tier-2 wider review (#70, issue #111); was `r70_rules` in its scratch driver
    "rules_restate": ("v15_rules", "restate_scrolls", [
        ("hero +12 is 11", R + "progression.rs", "gp = gp.wrapping_add(12);", "gp = gp.wrapping_add(11);"),
        ("master +1 from 60", R + "progression.rs", "if legend && i > 59 {", "if legend && i > 60 {"),
        ("death level ignored", R + "progression.rs", "let top = level.max(death_level);", "let top = level;"),
        ("STA scroll takes DEX", G + "item/usage/system.rs",
         "II_CHR_SYS_SCR_RESTATE_STA => restat(m, c, 1, false, fx),",
         "II_CHR_SYS_SCR_RESTATE_STA => restat(m, c, 2, false, fx),"),
        ("DEX scroll takes INT", G + "item/usage/system.rs",
         "II_CHR_SYS_SCR_RESTATE_DEX => restat(m, c, 2, false, fx),",
         "II_CHR_SYS_SCR_RESTATE_DEX => restat(m, c, 3, false, fx),"),
        ("INT scroll takes nothing", G + "item/usage/system.rs",
         "II_CHR_SYS_SCR_RESTATE_INT => restat(m, c, 3, false, fx),",
         "II_CHR_SYS_SCR_RESTATE_INT => restat(m, c, 7, false, fx),"),
    ]),
    # from the tier-2 wider review (#70, issue #111); was `r70_hero` in its scratch driver
    "rules_hero": ("v15_rules", "hero_stops_at_129", [
        ("cap 130", R + "consts.rs",
         "pub const MAX_LEGEND_LEVEL: i32 = defs::job::MAX_LEGEND_LEVEL as i32;",
         "pub const MAX_LEGEND_LEVEL: i32 = defs::job::MAX_LEGEND_LEVEL as i32 + 1;"),
    ]),
    # from the tier-2 wider review (#70, issue #111); was `r70_bind` in its scratch driver
    "rules_bind": ("v15_rules", "a_bound_item_cannot_be_traded", [
        ("equip never binds", G + "item/handlers.rs",
         "    let bind = prop.flag & IP_FLAG_EQUIP_BIND != 0;", "    let bind = false;"),
    ]),
}
