"""Break sets for crates/ours-actor/tests/stun.rs (format: ../README.md)."""
from paths import G, ROOT

M = G + "movement/player.rs"
S = G + "buff/status.rs"
T = G + "combat/target.rs"
D = ROOT + "crates/flyff-sim/src/act/damage.rs"
A = ROOT + "crates/flyff-sim/src/act/state_ground.rs"
DEAD = "        OBJSTA_DEAD => {\n            if m.motion.clock.lp != ANILOOP_CONT {\n                m.motion.clock.lp = ANILOOP_CONT;\n            }\n            m.mvrf.remove(MVRF_NOACTION);\n"
END = ("the end leaves the lock", A,
       "                m.stun_cnt = 0;\n                m.mvrf.remove(MVRF_NOACTION);\n", "                m.stun_cnt = 0;\n")
REPORT = ("a report ends the stun", M,
          "    upd.state = with_server_stun(m.sim.act.state, upd.state); // ours: B192\n", "")
CLICK = ("a click ends the stun", M,
         "    s.state = with_server_stun(m.sim.act.state, s.state);\n", "")


def case(test, *breaks):
    return ("stun", test, list(breaks))


SETS = {
    "stun_report": case("a_report_during_a_stun_does_not_freeze", REPORT,
        ("the report counts for nothing", M, "    ObjState(rest | (server.bits() & OBJSTA_ACTION_ALL))\n", "    server\n")),
    "stun_click_ground": case("a_click_on_the_ground_during_a_stun_does_not_freeze", CLICK,
        ("the stun does not hold", S, "        fx: SimFx::Stun,", "        fx: SimFx::ResetAttack,")),
    "stun_click_player": case("a_click_on_a_player_during_a_stun_does_not_freeze", CLICK),
    "stun_renewed": case("a_renewed_stun_ends_once", REPORT),
    "stun_death": case("death_ends_a_stun",
        ("the dead keep the lock", A, DEAD, DEAD.replace("            m.mvrf.remove(MVRF_NOACTION);\n", ""))),
    "stun_ends": case("a_stun_ends", END),
    "stun_jump": case("a_stun_in_a_jump_ends", END),
    "stun_drawing_hit": case("a_hit_in_the_cast_of_drawing_does_not_freeze",
        ("a hit ends the stun with the cast", D, "        if stunned {\n", "        if false {\n")),
    "stun_drawing_let_go": case("letting_go_in_the_cast_of_drawing_does_not_freeze",
        ("letting go ends the stun with the cast", T, "            if stunned {\n", "            if false {\n")),
    "stun_client": case("the_client_holds_its_own_character",
        ("the client's stun holds nothing", ROOT + "crates/flyff-sim/src/act/msg_ground.rs",
         "            m.set_state(cx, OBJSTA_ACTION_ALL, OBJSTA_STUN);\n            m.mvrf.add(MVRF_NOACTION);\n", "")),
    "stun_late": case("a_late_report_does_not_free_a_collector",
        ("a late report stuns again", M, "    if !stunned(server) && !stunned(reported) {\n", "    if !stunned(server) {\n"),
        ("a late report ends the collecting", M, "    ObjState(rest | (server.bits() & OBJSTA_ACTION_ALL))\n",
         "    ObjState(rest | (server.bits() & OBJSTA_STUN))\n")),
}
