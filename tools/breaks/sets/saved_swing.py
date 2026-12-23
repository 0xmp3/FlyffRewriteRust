"""Break sets for crates/ours-actor/tests/saved_swing.rs (format: ../README.md)."""
from paths import G

C = G + "mover/construct.rs"

SETS = {
    "saved_swing": ("saved_swing", "a_character_that_left_in_a_swing_walks_and_fights_again", [
        ("the saved swing goes on", C, "        sim.act.state = ObjState(row.act_state & !OBJSTA_ATK_ALL);\n", ""),
    ]),
}
