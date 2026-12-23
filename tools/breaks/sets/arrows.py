"""Break sets for crates/ours-actor/tests/arrows.rs (format: ../README.md)."""
from paths import G

H = G + "combat/hooks.rs"
A = G + "item/ours_arrows.rs"
PUSH = "        fx.skill_jobs.push(SkillJob::ArrowDown { player }); // ours: B182, it was empty\n"
EMPTY = ("no arrow is used up", H, PUSH, "        let _ = (fx, player);\n")
ONE = "count.saturating_sub(1)"
TWO = ("two arrows are used up", A, ONE, "count.saturating_sub(2)")
FIND = "all.find(|(_, it)| it.item_id == item_id && it.is_usable())"
OFF = ("the used-up stack is not taken off into the bag", G + "stats/equip.rs",
       "(m.player_mut()).is_some_and(|p| p.items.inventory.un_equip(part))", "true")

SETS = {
    "arrows_shot": ("arrows", "a_shot_uses_one_arrow", [EMPTY, TWO]),
    "arrows_skill": ("arrows", "a_bow_skill_uses_one_arrow", [EMPTY, TWO]),
    "arrows_next": ("arrows", "the_next_stack_of_arrows_is_put_on", [
        EMPTY,
        ("no other stack is put on", A, "                put_on_next(m, &env, item_id, &facts, &mut fx);\n", "                let _ = (item_id, &facts);\n"),
        ("not put on during the shot", A, "    if m.sim.act.state.is_die()",
         "    if m.sim.act.state.is_act_attack() || m.sim.act.state.is_die()"),
        ("the last stack of the bag", A, FIND,
         "all.filter(|(_, it)| it.item_id == item_id && it.is_usable()).last()"),
    ]),
    "arrows_last": ("arrows", "the_last_arrow_leaves_the_slot_empty", [
        EMPTY,
        ("the last arrow stays", A, ONE, "count.saturating_sub(1).max(1)"),
    ]),
    "arrows_bag": ("arrows", "it_runs_out_without_another_stack", [
        OFF,
        ("the last arrow deals damage", G + "combat/action.rs", "let Some(arrow) = arrow else { return };",
         "let Some(arrow) = arrow.or_else(|| core.data.item(2028)) else { return };"),
    ]),
    "arrows_bag_next": ("arrows", "it_runs_out_with_another_stack", [OFF]),
    "arrows_hit": ("arrows", "a_bow_skill_hits_with_the_last_arrow", [EMPTY]),
    "arrows_trade": ("arrows", "a_stack_in_a_trade_is_passed_over", [
        ("a reserved stack is put on", A, FIND, "all.find(|(_, it)| it.item_id == item_id)"),
        ("a reserved stack ends the search", A, FIND,
         "all.find(|(_, it)| it.item_id == item_id).filter(|(_, it)| it.is_usable())"),
    ]),
    "arrows_queue": ("arrows", "a_shot_that_waits_uses_its_arrow_when_it_starts", [EMPTY]),
    "arrows_one": ("arrows", "one_arrow_is_one_shot", [EMPTY]),
    "arrows_switch": ("arrows", "no_arrows_poster_keeps_the_arrows", [
        ("a shot ignores the switch", G + "combat/action.rs",
         "    if is_player && !cx.act.no_arrows_poster {", "    if is_player {"),
        ("a skill ignores the switch", G + "skill/use_skill.rs",
         "        && !act.no_arrows_poster\n", ""),
    ]),
}
