"""Break sets for crates/ours-actor/tests/persistence.rs (format: ../README.md)."""
from paths import G

SETS = {
    # from the tier-2 wider review (#70, issue #111); was `r70_persist` in its scratch driver
    "persist_state": ("persistence", "a_full_state_survives_leave_and_rejoin", [
        ("quests dropped", G + "persist/snapshot.rs",
         "        quests: p.quests.doc.clone(),", "        quests: Default::default(),"),
        ("stat points dropped", G + "persist/snapshot.rs",
         "    row.stat_points = p.progression.stat_points;", "    row.stat_points = 0;"),
        ("hp saved as 1", G + "persist/snapshot.rs",
         "    row.hp = m.mv.hp;", "    row.hp = 1;"),
        ("pk value dropped", G + "persist/snapshot.rs",
         "    row.pk_value = p.pk.value;", "    row.pk_value = 0;"),
        ("death level dropped", G + "persist/snapshot.rs",
         "    row.death_level = p.progression.death_level;", "    row.death_level = 0;"),
        ("honor title dropped", G + "persist/snapshot.rs",
         "    row.honor_title_id = p.social.honor.and_then(|h| u16::try_from(h).ok());",
         "    row.honor_title_id = None;"),
        ("marking world dropped", G + "persist/snapshot.rs",
         "    row.marking_world_id = p.misc.marking_world.0;", "    row.marking_world_id = 0;"),
        ("mode flags dropped", G + "persist/snapshot.rs",
         "    row.mode_flags = persisted_mode(m.mv.mode);", "    row.mode_flags = 0;"),
    ]),
}
