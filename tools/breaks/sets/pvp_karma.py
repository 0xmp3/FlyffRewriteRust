"""Break sets for crates/ours-actor/tests/pvp_karma.rs (format: ../README.md)."""
from paths import G

SETS = {
    # from the tier-2 wider review (#71, issue #106); was `social_b` in its scratch driver
    "pvp_pink": ("pvp_karma", "pink_windows_and_a_pk_kill", [
        ("pink windows swapped", G + "combat/pvp/pk.rs", "        env.ready_attack_s\n    } else {\n        env.general_attack_s", "        env.general_attack_s\n    } else {\n        env.ready_attack_s"),
        ("pink window 1 s short", G + "combat/pvp/pk.rs", "let until = GameMs(now.0 + u64::from(secs) * 1000);", "let until = GameMs(now.0 + u64::from(secs) * 1000 - 1000);"),
    ]),
}
