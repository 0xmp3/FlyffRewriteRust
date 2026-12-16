//! Presets and kits (`content/presets.toml`, crate `ours-presets`): one GM line, `/preset <name>` or `/kit <name>`,
//! which the server applies in one command (one tick) with upstream's own commands and the equip code. The same
//! lines the user types in game.

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::gm;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use serde_json::Value;

/// Sets the actor to preset `name` (job, level, stats, skills, gold, kits, worn gear, quests, place).
pub fn apply(a: &mut Actor<'_>, name: &str) -> Result<Report, Failure> {
    gm::line(a, &format!("/preset {name}"))
}

/// Gives the actor kit `name`.
pub fn kit(a: &mut Actor<'_>, name: &str) -> Result<Report, Failure> {
    gm::line(a, &format!("/kit {name}"))
}

/// The preset names in the compiled-in file.
pub fn names() -> Vec<String> {
    ours_presets::builtin()
        .map(|p| p.preset.keys().cloned().collect())
        .unwrap_or_default()
}

fn verb_apply(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let n = args::str(a, v, "preset.apply", "name")?.to_owned();
    apply(a, &n)
}

fn verb_kit(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let n = args::str(a, v, "preset.kit", "name")?.to_owned();
    kit(a, &n)
}

/// Registers `preset.apply` and `preset.kit`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "preset.apply",
        help: "set the actor to a preset from content/presets.toml in one tick",
        args: const { &[Arg::req("name", Kind::Str, "merc30, merc30field, vagrant15, assist30, smith, field, fresh (GM /preset lists them)")] },
        run: verb_apply,
    });
    r.register(Verb {
        name: "preset.kit",
        help: "give the actor a kit (a set of items) from content/presets.toml",
        args: const {
            &[Arg::req(
                "name",
                Kind::Str,
                "potions, refine (GM /kit lists them)",
            )]
        },
        run: verb_kit,
    });
}
