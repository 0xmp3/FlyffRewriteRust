"""Break sets for crates/ours-actor/tests/campus.rs (format: ../README.md)."""
from paths import G

SETS = {
    # from the tier-2 wider review (#71, issue #106); was `social_c` in its scratch driver
    "campus_rewards": ("campus", "master_pupil_rewards_and_graduation", [
        ("graduation at 76", G + "social/campus/points.rs", "    if level == CAMPUS_GRADUATION_LEVEL {", "    if level == CAMPUS_GRADUATION_LEVEL + 1 {"),
        ("reward for any lower row", G + "social/campus/points.rs", "cfg.rewards.iter().find(|r| r.level == level)", "cfg.rewards.iter().find(|r| r.level <= level)"),
    ]),
}
