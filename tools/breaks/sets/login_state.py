"""Break sets for crates/ours-actor/tests/login_state.rs (format: ../README.md)."""
from paths import G

C = G + "mover/construct.rs"
CLEAR = "    sim.act.state = ObjState(OBJSTA_NONE);\n"
SIT = "        sim.act.flags.remove(OBJSTAF_SIT);\n"
KEPT = ("the saved state goes on", C, CLEAR, "")


def case(test, *breaks):
    return ("login_state", test, [KEPT, *breaks])


SETS = {
    "login_swing": case("it_left_in_a_swing"),
    "login_shot": case("it_left_in_a_bow_shot"),
    "login_wand": case("it_left_in_a_wand_attack"),
    "login_cast": case("it_left_while_it_cast_a_spell"),
    "login_spell": case("it_left_while_its_spell_went_off"),
    "login_dead": case("it_left_dead",
        ("only an attack is dropped", C, CLEAR,
         "    sim.act.state = ObjState(row.act_state & !flyff_sim::types::OBJSTA_ATK_ALL);\n")),
    "login_resurrected": case("it_left_while_it_was_resurrected"),
    "login_sitting": case("it_left_sitting", ("the sitting flag stays", C, SIT, "")),
}
