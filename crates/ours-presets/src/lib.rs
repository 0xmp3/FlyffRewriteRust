//! `ours-presets`: presets (character states) and kits (item sets) for the test actor and the GM commands
//! `/preset` and `/kit` (`Documents\Flyff\notes\harness-basics-plan.md`, step 3).
//!
//! The file is the repo's `content/presets.toml`, compiled in ([`builtin`]): always there, in tests and in every
//! home. A preset becomes ordered [`Step`]s; names stay the data's defines (`II_...`, `QUEST_...`) and are resolved by
//! the server against the data it loaded, so the same file serves VS19 and VS22 where the defines exist.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The repo's presets file, as compiled in.
pub const BUILTIN: &str = include_str!("../../../content/presets.toml");

/// Base stats (each optional).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Stats {
    /// Strength.
    pub str: Option<u32>,
    /// Stamina.
    pub sta: Option<u32>,
    /// Dexterity.
    pub dex: Option<u32>,
    /// Intelligence.
    pub int: Option<u32>,
}

/// Quests to begin and to end (defines).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Quests {
    /// Begun (`/BeginQuest`).
    #[serde(default)]
    pub begin: Vec<String>,
    /// Ended (`/EndQuest`).
    #[serde(default)]
    pub end: Vec<String>,
}

/// Where the character goes last: a point, or a region key of the world.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// World id.
    pub world: u32,
    /// X.
    pub x: Option<f32>,
    /// Z.
    pub z: Option<f32>,
    /// A region key (`/teleport <world> <regionKey>`).
    pub region: Option<String>,
}

/// One preset: a character state (every field optional).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    /// One line for `/preset` without a name.
    #[serde(default)]
    pub help: String,
    /// Empty the bag first (worn gear included: `/InvenClear` clears all).
    #[serde(default)]
    pub clear_bag: bool,
    /// The new-character starter kit, as a fresh character gets it: the starter gear for the character's sex,
    /// worn, and the starter bag items (upstream's new-character template, resolved by the server).
    #[serde(default)]
    pub starter: bool,
    /// The job (`/level` names: vagrant, mercenary ...); needs `level`.
    pub job: Option<String>,
    /// The level; with `job`.
    pub level: Option<u32>,
    /// Base stats.
    pub stats: Option<Stats>,
    /// `"all"`: every skill at its maximum.
    pub skills: Option<String>,
    /// Gold to add.
    pub gold: Option<u64>,
    /// Kits to give.
    #[serde(default)]
    pub kits: Vec<String>,
    /// Items created and worn.
    #[serde(default)]
    pub wear: Vec<String>,
    /// Quests.
    pub quests: Option<Quests>,
    /// The place, last.
    pub place: Option<Place>,
}

/// One kit: items.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Kit {
    /// One line for `/kit` without a name.
    #[serde(default)]
    pub help: String,
    /// `[item define, count]`.
    pub items: Vec<(String, u32)>,
}

/// The whole file.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Presets {
    /// Presets by name.
    #[serde(default)]
    pub preset: BTreeMap<String, Preset>,
    /// Kits by name.
    #[serde(default)]
    pub kit: BTreeMap<String, Kit>,
}

/// One step of a preset or kit, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A GM line run as it is (no defines in it).
    Line(String),
    /// `/createitem` of an item define (resolved to the id by the server).
    Item {
        /// The define.
        item: String,
        /// Count.
        count: u32,
    },
    /// Create the item and wear it.
    Wear(String),
    /// `/BeginQuest` of a quest define.
    BeginQuest(String),
    /// `/EndQuest` of a quest define.
    EndQuest(String),
    /// The new-character starter kit (gear worn for the character's sex, and the bag items).
    Starter,
}

impl Presets {
    /// Parses a presets file and checks it ([`Presets::check`]).
    pub fn parse(text: &str) -> Result<Presets, String> {
        let p: Presets = toml::from_str(text).map_err(|e| format!("presets: {e}"))?;
        p.check()?;
        Ok(p)
    }

    /// Every kit a preset names exists; `job` and `level` come together; `skills` is `"all"`; a place has a point or
    /// a region.
    pub fn check(&self) -> Result<(), String> {
        for (name, p) in &self.preset {
            for k in &p.kits {
                if !self.kit.contains_key(k) {
                    return Err(format!("preset {name}: no kit {k}"));
                }
            }
            if p.job.is_some() != p.level.is_some() {
                return Err(format!(
                    "preset {name}: job and level go together (/level <job> <level>)"
                ));
            }
            if p.skills.as_deref().is_some_and(|s| s != "all") {
                return Err(format!("preset {name}: skills can only be \"all\""));
            }
            if let Some(pl) = &p.place
                && pl.region.is_none()
                && (pl.x.is_none() || pl.z.is_none())
            {
                return Err(format!("preset {name}: a place needs x and z, or a region"));
            }
        }
        Ok(())
    }

    /// The steps of preset `name`, in order (see the file's head).
    pub fn preset_steps(&self, name: &str) -> Result<Vec<Step>, String> {
        let p = self
            .preset
            .get(name)
            .ok_or_else(|| format!("no preset {name}; known: {}", self.names()))?;
        let mut out = Vec::new();
        if p.clear_bag {
            out.push(Step::Line("/InvenClear".to_owned()));
        }
        if p.starter {
            out.push(Step::Starter);
        }
        if let (Some(job), Some(level)) = (&p.job, p.level) {
            out.push(Step::Line(format!("/level {job} {level}")));
        }
        if let Some(s) = &p.stats {
            for (k, v) in [
                ("str", s.str),
                ("sta", s.sta),
                ("dex", s.dex),
                ("int", s.int),
            ] {
                if let Some(v) = v {
                    out.push(Step::Line(format!("/stat {k} {v}")));
                }
            }
        }
        if p.skills.is_some() {
            out.push(Step::Line("/skilllevelAll".to_owned()));
        }
        if let Some(g) = p.gold {
            out.push(Step::Line(format!("/getgold {g}")));
        }
        for k in &p.kits {
            out.extend(self.kit_steps(k)?);
        }
        out.extend(p.wear.iter().cloned().map(Step::Wear));
        if let Some(q) = &p.quests {
            out.extend(q.begin.iter().cloned().map(Step::BeginQuest));
            out.extend(q.end.iter().cloned().map(Step::EndQuest));
        }
        if let Some(pl) = &p.place {
            out.push(Step::Line(match (&pl.region, pl.x, pl.z) {
                (Some(r), _, _) => format!("/teleport {} {r}", pl.world),
                (None, Some(x), Some(z)) => format!("/teleport {} {x} {z}", pl.world),
                _ => return Err(format!("preset {name}: a place needs x and z, or a region")),
            }));
        }
        Ok(out)
    }

    /// The steps of kit `name`.
    pub fn kit_steps(&self, name: &str) -> Result<Vec<Step>, String> {
        let k = self.kit.get(name).ok_or_else(|| {
            format!(
                "no kit {name}; known: {}",
                self.kit.keys().cloned().collect::<Vec<_>>().join(", ")
            )
        })?;
        Ok(k.items
            .iter()
            .map(|(item, count)| Step::Item {
                item: item.clone(),
                count: *count,
            })
            .collect())
    }

    /// The preset names, comma-separated.
    pub fn names(&self) -> String {
        self.preset.keys().cloned().collect::<Vec<_>>().join(", ")
    }
}

/// The compiled-in presets ([`BUILTIN`]), parsed once. A broken file is an error (caught by this crate's tests
/// before it ships).
pub fn builtin() -> Result<&'static Presets, String> {
    static P: OnceLock<Result<Presets, String>> = OnceLock::new();
    P.get_or_init(|| Presets::parse(BUILTIN))
        .as_ref()
        .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_builtin_file_parses_and_every_preset_has_steps() {
        let p = builtin().unwrap();
        assert!(p.preset.contains_key("merc30"), "{}", p.names());
        for name in p.preset.keys() {
            let steps = p.preset_steps(name).unwrap();
            assert!(!steps.is_empty(), "{name}: no steps");
        }
    }

    #[test]
    fn steps_come_in_the_documented_order() {
        let p = builtin().unwrap();
        let s = p.preset_steps("merc30").unwrap();
        assert_eq!(
            s.first(),
            Some(&Step::Line("/level mercenary 30".to_owned()))
        );
        assert!(matches!(s.last(), Some(Step::Line(l)) if l.starts_with("/teleport 1 ")));
        assert!(s.contains(&Step::Item {
            item: "II_CHR_FOO_COO_REMANTIS".to_owned(),
            count: 20
        }));
    }

    #[test]
    fn mistakes_are_refused() {
        let bad_kit = "[preset.a]\nkits = [\"nope\"]\n";
        assert!(Presets::parse(bad_kit).unwrap_err().contains("no kit nope"));
        let job_alone = "[preset.a]\njob = \"mercenary\"\n";
        assert!(
            Presets::parse(job_alone)
                .unwrap_err()
                .contains("go together")
        );
        let typo = "[preset.a]\nlevle = 3\n";
        assert!(Presets::parse(typo).is_err());
        let p = Presets::parse("").unwrap();
        assert!(p.preset_steps("x").unwrap_err().contains("no preset x"));
    }
}
