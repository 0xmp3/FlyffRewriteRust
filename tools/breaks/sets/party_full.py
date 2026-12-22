"""Break sets for crates/ours-actor/tests/party_full.rs (format: ../README.md)."""
from paths import G

SETS = {
    # from the tier-2 wider review (#71, issue #106); was `social_a` in its scratch driver
    "social_share": ("party_full", "item_share_modes", [
        ("share: any world counts", G + "social/party/share.rs", "                    && m.world == pc.world\n", "                    && true\n"),
    ]),
    # #91: retail's IsValidArea is strict
    "social_share_range": ("party_full", "item_share_range_is_strict", [
        ("share: range x2", G + "social/party/share.rs", "(m.pos - pc.pos).length_squared() < r2", "(m.pos - pc.pos).length_squared() < r2 * 4.0"),
        ("share: 32.0 m counts", G + "social/party/share.rs", "(m.pos - pc.pos).length_squared() < r2", "(m.pos - pc.pos).length_squared() <= r2"),
    ]),
}
