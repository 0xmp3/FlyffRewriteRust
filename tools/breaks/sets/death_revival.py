"""Break sets for crates/ours-actor/tests/death_revival.rs (format: ../README.md)."""
from paths import G, R

SETS = {
    "prog_death": ("death_revival", "lodestar_penalty_by_level", [
        ("loss one more", R + "progression.rs", "((next_exp as f32) * dec) as i64", "((next_exp as f32) * dec) as i64 + 1"),
        ("exp floor removed", R + "progression.rs", "exp.wrapping_sub(loss).max(0)", "exp.wrapping_sub(loss).max(1)"),
        ("chaotic x0.8 (not driven)", G + "stats/death_penalty.rs", "dec *= 0.9;", "dec *= 0.8;"),
        ("PK victim loses (not driven)", G + "stats/death_penalty.rs", "if flags.last_pk || flags.guild_combat {",
         "if false && (flags.last_pk || flags.guild_combat) {"),
        ("duel loser loses (not driven)", G + "stats/death_penalty.rs", "    if flags.last_duel_party {",
         "    if false && flags.last_duel_party {"),
    ]),
    "prog_death2": ("death_revival", "scroll_and_resurrection_skill", [
        ("resurrection restores nothing", R + "progression.rs", "    dec - dec * add_dec\n", "    dec\n"),
    ]),
}
