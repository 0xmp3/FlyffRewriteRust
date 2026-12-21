"""Break sets for crates/ours-actor/tests/buff_rules.rs (format: ../README.md)."""
from paths import G

SETS = {
    # tier-2 wider review of progression (#69): sets the brief reviews never kept in this driver
    "prog_buff": ("buff_rules", "overwrite_by_level_and_time", [
        ("lower level replaces", G + "buff/set.rs", "std::cmp::Ordering::Greater => return AddPlan::IgnoreLower,",
         "std::cmp::Ordering::Greater => replace = Some(req.key),"),
        ("higher level ignored", G + "buff/set.rs", "std::cmp::Ordering::Less => replace = Some(req.key),",
         "std::cmp::Ordering::Less => return AddPlan::IgnoreLower,"),
        ("refresh sets total, no max(remain)", G + "buff/set.rs", "e.total_ms = wanted.max(remain);",
         "e.total_ms = wanted;"),
        ("refresh does not restart", G + "buff/set.rs", "        e.inst = Some(now);\n    }\n\n    /// Inserts",
         "    }\n\n    /// Inserts"),
    ]),
}
