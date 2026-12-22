"""Break sets for crates/ours-actor/tests/job_chains.rs (format: ../README.md)."""
from paths import G, R

SETS = {
    "prog_job": ("job_chains", "knight", [
        ("grant +1 at the cap", R + "skill_points.rs", "        return cap.wrapping_sub(total);", "        return cap.wrapping_sub(total) + 1;"),
        ("knight cap 880", R + "skill_points.rs", "pub const SP_CAP_KNIGHT_BLADE: i32 = 870;", "pub const SP_CAP_KNIGHT_BLADE: i32 = 880;"),
        ("observer list one short", G + "stats/jobs.rs", "        (3, 20)\n", "        (3, 19)\n"),
        ("master's observer list from slot 19", G + "stats/jobs.rs", "        (20, 21)\n", "        (19, 21)\n"),
        ("job not set", G + "stats/jobs.rs", "    m.mv.job = job;\n    true\n}", "    true\n}"),
    ]),
}
