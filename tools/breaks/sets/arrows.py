"""Break sets for crates/ours-actor/tests/arrows.rs (format: ../README.md)."""
from paths import G

H = G + "combat/hooks.rs"
A = G + "item/ours_arrows.rs"
PUSH = "        fx.skill_jobs.push(SkillJob::ArrowDown { player }); // ours: B182, it was empty\n"
EMPTY = ("no arrow is used up", H, PUSH, "        let _ = (fx, player);\n")
ONE = "count.saturating_sub(1)"
TWO = ("two arrows are used up", A, ONE, "count.saturating_sub(2)")
FIND = "p.items.inventory.find(item_id)"

SETS = {
    "arrows_shot": ("arrows", "a_shot_uses_one_arrow", [EMPTY, TWO]),
    "arrows_skill": ("arrows", "a_bow_skill_uses_one_arrow", [EMPTY, TWO]),
    "arrows_next": ("arrows", "the_next_stack_of_arrows_is_put_on", [
        EMPTY,
        ("no other stack is put on", A, "            if left == 0 {", "            if false {"),
        ("not put on during the shot", A, "    if m.sim.act.state.is_die()\n",
         "    if m.sim.act.state.is_die() || m.sim.act.state.is_act_attack()\n"),
        ("the last stack of the bag", A, FIND,
         "p.items.inventory.iter().filter(|(_, it)| it.item_id == item_id).last()"),
    ]),
    "arrows_last": ("arrows", "the_last_arrow_leaves_the_slot_empty", [
        EMPTY,
        ("the last arrow stays", A, ONE, "count.saturating_sub(1).max(1)"),
    ]),
    "arrows_switch": ("arrows", "no_arrows_poster_keeps_the_arrows", [
        ("a shot ignores the switch", G + "combat/action.rs",
         "    if is_player && !cx.act.no_arrows_poster {", "    if is_player {"),
        ("a skill ignores the switch", G + "skill/use_skill.rs",
         "        && !act.no_arrows_poster\n", ""),
    ]),
}
