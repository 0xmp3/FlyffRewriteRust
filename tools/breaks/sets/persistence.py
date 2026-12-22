"""Break sets for crates/ours-actor/tests/persistence.rs (format: ../README.md)."""
from paths import ROOT, G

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
        ("item: element dropped (#108)", G + "item/model.rs",
         "            element: self.element as u8,", "            element: 0,"),
        ("item: element level dropped (#108)", G + "item/model.rs",
         "            element_level: self.element_level,", "            element_level: 0,"),
        ("item: sockets dropped (#108)", G + "item/model.rs",
         "            piercing_cards: self.piercing.cards.clone(),", "            piercing_cards: Vec::new(),"),
        ("item: random option dropped (#108)", G + "item/model.rs",
         "            random_option: self.random_option.0,", "            random_option: 0,"),
        ("item: bound flag dropped (#108)", G + "item/model.rs",
         "            flags: self.flags.0,", "            flags: 0,"),
        ("item: keep time dropped (#108)", G + "item/model.rs",
         "            keep_until: self.keep_until,", "            keep_until: 0,"),
    ]),
    # #108: the cold load
    "persist_restart": ("persistence", "a_full_state_survives_a_server_restart", [
        ("the restart does nothing", ROOT + "crates/ours-testkit/src/lib.rs",
         "        let Some(h) = self.handle.take() else {\n            return Err(StartupError::Setup(\"restart",
         "        if true {\n            return Ok(());\n        }\n        let Some(h) = self.handle.take() else {\n            return Err(StartupError::Setup(\"restart"),
        ("marking position not loaded", G + "mover/construct.rs",
         "            marking_world: WorldId(row.marking_world_id),", "            marking_world: WorldId(0),"),
    ]),
}
