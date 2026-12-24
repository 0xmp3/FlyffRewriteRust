"""Break sets for crates/ours-actor/tests/worn_removed.rs (format: ../README.md)."""
from paths import G

E = G + "stats/equip.rs"
# upstream's rule before B183
OFF = ("a worn item goes from the equipment slot", E,
       "(m.player_mut()).is_some_and(|p| p.items.inventory.un_equip(part))", "true")
STAYS = ("a cloak goes with a full bag too", G + "item/cloak.rs", "if worn && !room {", "if worn && !room && false {")

SETS = {
    "worn_leaves": ("worn_removed", "a_cloak_goes_when_its_owner_leaves", [OFF, STAYS]),
    "worn_kicked": ("worn_removed", "a_cloak_goes_when_its_owner_is_kicked", [OFF, STAYS]),
    "worn_disbanded": ("worn_removed", "a_cloak_goes_with_the_guild", [OFF, STAYS]),
    "worn_clear": ("worn_removed", "inven_clear_with_free_slots", [OFF]),
    "worn_clear_full": ("worn_removed", "inven_clear_with_a_full_bag", [OFF]),
    "worn_left": ("worn_removed", "the_left_weapon_takes_over", [
        OFF,
        ("the left weapon never moves over", E, "    if swap && moved {", "    if swap && moved && false {"),
    ]),
    "worn_left_full": ("worn_removed", "the_left_weapon_stays_with_a_full_bag", [
        ("the left weapon moves over with a full bag", E, "    if swap && moved {", "    if swap {"),
    ]),
}
