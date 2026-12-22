"""Break sets for crates/ours-actor/tests/pets.rs (format: ../README.md)."""
from paths import R, P

SETS = {
    "pets": ("pets", "a_system_pet", [
        ("egg cap +100", R + "item/pet.rs", "        MAX_PET_EGG_EXP.saturating_sub(exp)",
         "        (MAX_PET_EGG_EXP + 100).saturating_sub(exp)"),
        ("3 energy a piece", R + "item/pet.rs", "energy.saturating_add(units.saturating_mul(2))",
         "energy.saturating_add(units.saturating_mul(3))"),
        ("hatch life 2", P + "system/exp.rs", "        pet.life = 1;", "        pet.life = 2;"),
        ("energy -2 a pass", P + "system/process.rs", "    let energy = i32::from(pet.energy) - 1;",
         "    let energy = i32::from(pet.energy) - 2;"),
        ("energy every 8", P + "system/process.rs", "pub const PASS_MASK: u32 = 15;",
         "pub const PASS_MASK: u32 = 7;"),
        ("feed cap rounded up", R + "item/pet.rs", "        max_energy.saturating_sub(energy) / 2",
         "        max_energy.saturating_sub(energy).div_ceil(2)"),
        ("exp every 512", P + "system/process.rs", "pub const EXP_MASK: u32 = 1023;",
         "pub const EXP_MASK: u32 = 511;"),
        ("no release penalty", P + "system/summon.rs", "            pet.exp -= lost.min(pet.exp);",
         "            let _ = lost;"),
        ("life spent, energy not refilled", P + "system/process.rs",
         "                p.set_energy(tables, max_energy);", "                p.set_energy(tables, max_energy - 1);"),
    ]),
}
