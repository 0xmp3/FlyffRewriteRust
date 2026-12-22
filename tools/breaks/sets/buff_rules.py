"""Break sets for crates/ours-actor/tests/buff_rules.rs (format: ../README.md)."""
from paths import G

SETS = {
    # tier-2 wider review of progression (#69): sets the brief reviews never kept in this driver
    "prog_buff": ("buff_rules", "overwrite_by_level_and_time", [
        ("lower level replaces", G + "buff/set.rs", "std::cmp::Ordering::Greater => return AddPlan::IgnoreLower,",
         "std::cmp::Ordering::Greater => replace = Some(req.key),"),
        ("higher level ignored", G + "buff/set.rs", "std::cmp::Ordering::Less => replace = Some(req.key),",
         "std::cmp::Ordering::Less => return AddPlan::IgnoreLower,"),
        ("refresh does not restart", G + "buff/set.rs", "        e.inst = Some(now);\n    }\n\n    /// Inserts",
         "    }\n\n    /// Inserts"),
        ("an ignored lower level tells nobody", G + "buff/core.rs",
         "        AddPlan::IgnoreLower => {\n            send_state(m, cx, key, level, total_ms, fx);",
         "        AddPlan::IgnoreLower => {"),
    ]),
    # moved out of prog_buff with #119: only a longer buff of the same level shows it, a test of its own
    "prog_buff_longer": ("buff_rules", "a_shorter_recast_keeps_the_longer_time", [
        ("refresh sets total, no max(remain)", G + "buff/set.rs", "e.total_ms = wanted.max(remain);",
         "e.total_ms = wanted;"),
    ]),
}
