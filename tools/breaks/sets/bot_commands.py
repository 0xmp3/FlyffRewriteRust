"""Break sets for crates/ours-actor/tests/bot_commands.rs (format: ../README.md)."""
from paths import G

CMD = G + "gm/cmd/ours_presets/bot_commands.rs"
TOP = G + "stats/ours_ceiling.rs"
GAIN = "    if ceiling.is_some_and(|top| level >= top) {"
LAND = "    let Some(top) = ceiling.filter(|&top| o.steps.iter().any(|s| s.level >= top)) else {"

SETS = {
    "bot_job": ("bot_commands", "the_job_change_is_the_npcs", [
        ("any level will do", CMD, "    if level < needs {", "    if false {"),
        ("any job will do", CMD, "    if !fast_job_targets(&core.rules, needs, now).contains(&job) {",
         "    if false {"),
        ("the stats stay", CMD, "            m.mv.base.str = RESTAT_BASE;\n", ""),
        ("no stat points", CMD, "                p.progression.stat_points = (level - 1) * 2;\n", ""),
        ("the client is not told the stats", CMD, "            points::emit_state(m, &mut out);\n", ""),
        ("no skill points of the quest", CMD, "        add_skill_points(m, &core, quest);\n", ""),
        ("the client is not told the skill points", CMD, "        emit_experience(m, &mut out);\n", ""),
    ]),
    "bot_second_job": ("bot_commands", "the_second_job_change_is_the_npcs", [
        ("the first job's level will do", CMD, "        MAX_JOB_LEVEL + MAX_EXP_LEVEL\n", "        MAX_JOB_LEVEL\n"),
        ("any level will do", CMD, "    if level < needs {", "    if false {"),
        ("any job will do", CMD, "    if !fast_job_targets(&core.rules, needs, now).contains(&job) {",
         "    if false {"),
        ("the stats go back to 15", CMD, "    if first {\n        // `InitStat`", "    if true {\n        // `InitStat`"),
        ("no skill points of the quest", CMD, "        add_skill_points(m, &core, quest);\n", ""),
        ("the client is not told the skill points", CMD, "        emit_experience(m, &mut out);\n", ""),
    ]),
    "bot_job_speed": ("bot_commands", "the_second_job_swings_at_its_own_speed_at_once", [
        ("the first job's attack speed stays", G + "stats/jobs.rs",
         "        refresh_sim_params(m, &core);\n        emit_job_changed(m, &core, &mut out);\n",
         "        emit_job_changed(m, &core, &mut out);\n"),
    ]),
    "bot_exp": ("bot_commands", "exp_is_given_without_the_rate_and_stops_at_the_ceiling", [
        ("the rate applies", CMD, "ExpGrant::reward(n, false)", "ExpGrant::reward(n, true)"),
        ("a gain goes past the ceiling", TOP, LAND, "    let Some(top) = None::<i32> else {"),
        ("the points past the ceiling stay", TOP, "        st.stat_points = st.stat_points.wrapping_sub(step.gp);\n",
         "        let _ = step;\n"),
        ("the levels past the ceiling count", TOP, "    o.steps.retain(|s| s.level <= top);\n", ""),
        ("off keeps the ceiling", CMD, "        .ours_exp_ceiling = ceiling;",
         "        .ours_exp_ceiling = ceiling.or(Some(19));"),
    ]),
    "bot_relog": ("bot_commands", "a_relog_ends_the_ceiling", [
        ("every login has a ceiling", G + "mover/construct.rs", "            ours_exp_ceiling: None,",
         "            ours_exp_ceiling: Some(1),"),
        ("no ceiling at all", TOP, GAIN, "    if ceiling.is_some_and(|top| level > top) {"),
    ]),
    "bot_dead": ("bot_commands", "a_dead_character_is_refused", [
        ("the NPC serves the dead", CMD, "    let who = living(cx)?;\n    let core",
         "    let who = cx.self_player.ok_or(CmdError::NeedsSelf)?;\n    let core"),
        ("the dead get EXP", CMD, "    let who = living(cx)?;\n    let before",
         "    let who = cx.self_player.ok_or(CmdError::NeedsSelf)?;\n    let before"),
    ]),
    "bot_killer": ("bot_commands", "a_killer_at_its_ceiling_leaves_the_others_their_exp", [
        ("the killer gains at its ceiling", TOP, GAIN, "    if ceiling.is_some_and(|top| level > top) {"),
        ("a killer at its ceiling stops everyone's EXP", G + "stats/exp_share.rs",
         "    if c.exp.exp_stop && killer_mode & EXPUP_STOP_MODE != 0 {",
         "    if ctx.worlds.player(killer).and_then(|k| k.player()).is_some_and(|p| p.progression.ours_exp_ceiling.is_some()) {"),
    ]),
}
