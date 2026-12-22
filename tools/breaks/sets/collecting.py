"""Break sets for crates/ours-actor/tests/collecting.rs (format: ../README.md)."""
from paths import G

C = G + "item/collect/mod.rs"

SETS = {
    "collecting": ("collecting", "collecting_drains_the_battery_and_finds_an_item", [
        ("a new collector is full", G + "item/ops.rs", "            item.collector_battery = Some(if prop.endurance == u32::MAX {",
         "            item.collector_battery = Some(if false {"),
        ("an empty battery does not stop", C, "        if battery == 0 {", "        if false {"),
        ("starts anywhere", C, "    if !is_region_attr(region_attr_of(m), RA_COLLECTING) {",
         "    if false {"),
        ("refused without the text", C, "        fx.text(TID_GAME_COLLECTING_REGION);\n", ""),
        ("refused with another text", C, "        fx.text(TID_GAME_COLLECTING_REGION);",
         "        fx.text(TID_GAME_CANT_USE_BATTERY);"),
        ("refused, but collects", C, "        return StartResult::WrongRegion;\n",
         "        fx.then(Followup::Sim { mover: m.id(), fx: SimFx::StartCollecting });\n"
         "        return StartResult::WrongRegion;\n"),
        ("battery fills to half", C, "    let max = max_battery(&env.data().collecting);",
         "    let max = max_battery(&env.data().collecting) / 2;"),
        ("no drain", C, "            .saturating_sub(1);", "            .saturating_sub(0);"),
        ("two points a pass", C, "            .saturating_sub(1);", "            .saturating_sub(2);"),
        ("a pass every 8 ticks", C, ".is_multiple_of(PERIOD_TICKS);", ".is_multiple_of(PERIOD_TICKS / 2);"),
        ("the item a pass early", C, "    if i64::from(p.items.collect.counter) < i64::from(cool) {",
         "    if i64::from(p.items.collect.counter) + 1 < i64::from(cool) {"),
        ("the item a pass late", C, "    if i64::from(p.items.collect.counter) < i64::from(cool) {",
         "    if i64::from(p.items.collect.counter) <= i64::from(cool) {"),
        ("an item of no table", C, "        .filter(|&i| i != 0)",
         "        .map(|_| II_GEN_TOO_COL_SILVERBATTERY)"),
        ("told one item, made another", C, "        Item::new(item_id, 1),",
         "        Item::new(II_GEN_TOO_COL_SILVERBATTERY, 1),"),
        ("two items", C, "        Item::new(item_id, 1),", "        Item::new(item_id, 2),"),
        ("the item is not told", C, "        fx.out.to_self(pb::RestartCollecting { item_id });\n", ""),
        ("stop says so, but goes on", C, "    stop(m, fx);\n    true\n",
         "    fx.out.near(pb::StopCollecting {});\n    true\n"),
    ]),
}
