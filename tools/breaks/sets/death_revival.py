"""Break sets for crates/ours-actor/tests/death_revival.rs (format: ../README.md)."""
from paths import G, R

SETS = {
    "prog_death": ("death_revival", "lodestar_penalty_by_level", [
        ("loss one more", R + "progression.rs", "((next_exp as f32) * dec) as i64", "((next_exp as f32) * dec) as i64 + 1"),
        ("exp floor removed", R + "progression.rs", "exp.wrapping_sub(loss).max(0)", "exp.wrapping_sub(loss).max(1)"),
    ]),
    "prog_death2": ("death_revival", "scroll_and_resurrection_skill", [
        ("resurrection restores nothing", R + "progression.rs", "    dec - dec * add_dec\n", "    dec\n"),
        ("a refused scroll gives HP", G + "combat/death.rs",
         "\"RevivalReq without a Resurrection scroll\");\n        return;",
         "\"RevivalReq without a Resurrection scroll\");\n        if let Some(m) = ctx.worlds.player_mut(who.0) {\n            m.mv.hp = 10;\n        }\n        return;"),
        ("a refused scroll costs EXP", G + "combat/death.rs",
         "\"RevivalReq without a Resurrection scroll\");\n        return;",
         "\"RevivalReq without a Resurrection scroll\");\n        crate::stats::death_penalty::apply_for(s, ctx, who, true, 0, false);\n        return;"),
    ]),
    # who is exempt, and the chaotic x0.9 (#99, before it green in `prog_death`)
    "death_pk": ("death_revival", "a_pk_victim_pays_only_with_pk_cost", [
        ("PK victim loses", G + "stats/death_penalty.rs", "if flags.last_pk || flags.guild_combat {", "if flags.guild_combat {"),
        ("PKCOST ignored", G + "combat/pvp/kill.rs",
         "PvpCase::Pk => !(env.pk_cost && victim.core.world.0 != WI_WORLD_ARENA),", "PvpCase::Pk => true,"),
    ]),
    "death_duel": ("death_revival", "a_party_duel_loser_keeps_the_exp_once", [
        ("duel loser loses", G + "stats/death_penalty.rs", "    if flags.last_duel_party {",
         "    if false && flags.last_duel_party {"),
        ("the duel flag stays", G + "stats/death_penalty.rs", "p.death_flags.last_duel_party = false;",
         "p.death_flags.last_duel_party = true;"),
    ]),
    "death_chaotic": ("death_revival", "a_chaotic_death_costs_nine_tenths_with_a_scroll", [
        ("chaotic x0.8", G + "stats/death_penalty.rs", "dec *= 0.9;", "dec *= 0.8;"),
        ("x0.9 at the lodestar too", G + "stats/death_penalty.rs", "if chaotic && (revival || resurrection) {",
         "if chaotic {"),
    ]),
}
