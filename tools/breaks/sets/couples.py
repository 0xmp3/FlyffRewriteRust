"""Break sets for crates/ours-actor/tests/couples.rs (format: ../README.md)."""
from paths import G

SETS = {
    # issue #100: the keep time of the level mails, and which member asks for the EXP
    "couples_mail": ("couples", "propose", [
        ("no keep time", G + "social/couple/exp.rs", "    if ci.life > 0 {", "    if ci.life > 20_160 {"),
        ("items without a keep time expire at once", G + "social/couple/exp.rs", "    if ci.life > 0 {",
         "    if ci.life >= 0 {"),
        ("keep time in seconds", G + "social/couple/exp.rs", ".saturating_add(i64::from(ci.life) * 60);",
         ".saturating_add(i64::from(ci.life));"),
    ]),
    "couples_asker": ("couples", "the_higher_id_asks", [
        ("the lower id asks", G + "social/couple/exp.rs", "    if tick && me > partner && level < COUPLE_MAX_LEVEL {",
         "    if tick && me < partner && level < COUPLE_MAX_LEVEL {"),
        ("the man asks", G + "social/couple/exp.rs", "    if tick && me > partner && level < COUPLE_MAX_LEVEL {",
         "    if tick\n        && ctx.worlds.player(who.0).and_then(|m| m.player()).is_some_and(|p| p.appearance.sex == 0)\n"
         "        && level < COUPLE_MAX_LEVEL\n    {"),
    ]),
    "couples2": ("couples", "propose", [
        # issue #81: the wait for the buffs is bound to two passes after the couple EXP
        ("buffs back passes late", G + "social/couple/exp.rs",
         "    if !has_ik3(ctx, who.0, IK3_COUPLE_BUFF) {\n        let level = svc",
         "    if !has_ik3(ctx, who.0, IK3_COUPLE_BUFF)\n        && ctx.worlds.player(who.0).and_then(|m| m.player()).is_some_and(|p| p.social.couple_counter % 4 == 3)\n    {\n        let level = svc"),
        ("tick every 62", G + "social/couple/exp.rs", "            if p.social.couple_counter >= COUPLE_TICK_STEPS {",
         "            if p.social.couple_counter > COUPLE_TICK_STEPS {"),
        ("no sex filter", G + "social/couple/exp.rs", "        if ci.sex == SEX_SEXLESS || ci.sex == first_sex {",
         "        if true {"),
        ("buffs kept on EXP", G + "social/couple/exp.rs",
         "        if has_ik3(ctx, o.0, IK3_COUPLE_BUFF) {\n            remove_by_ik3(svc, ctx, o.0, IK3_COUPLE_BUFF);\n        }\n        to_one",
         "        to_one"),
    ]),
    "couples": ("couples", "propose", [
        ("same sex allowed", G + "social/couple/flow.rs",
         "    if !ctx.cfg.rules.features.gay_and_lesbian && sex_of(ctx, who) == sex_of(ctx, t) {",
         "    if false && sex_of(ctx, who) == sex_of(ctx, t) {"),
        ("half cooldown", G + "social/couple/flow.rs", "now.0.saturating_add(COUPLE_COOLDOWN_S)",
         "now.0.saturating_add(COUPLE_COOLDOWN_S / 2)"),
        ("refuse texts swapped", G + "social/couple/flow.rs", "        text(ctx, po, TID_GAME_COUPLE_E03);",
         "        text(ctx, po, TID_GAME_COUPLE_E04);"),
        ("both members tick", G + "social/couple/exp.rs", "    if tick && me > partner && level < COUPLE_MAX_LEVEL {",
         "    if tick && me != partner && level < COUPLE_MAX_LEVEL {"),
        ("tick every 31", G + "social/couple/exp.rs", "            if p.social.couple_counter >= COUPLE_TICK_STEPS {",
         "            if p.social.couple_counter >= COUPLE_TICK_STEPS / 2 {"),
        ("level items off by one", G + "social/couple/exp.rs", "    let Some(items) = usize::try_from(level - 1)",
         "    let Some(items) = usize::try_from(level)"),
        ("buffs kept while the partner is offline", G + "social/couple/exp.rs",
         "    if avatar_of(svc, ctx, partner).is_none() {\n        drop_buffs(svc, ctx, who);\n        return;\n    }",
         "    if avatar_of(svc, ctx, partner).is_none() {\n        return;\n    }"),
    ]),
}
