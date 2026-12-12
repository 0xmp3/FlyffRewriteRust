//! The v6 systems: the rules of the 2006 game that can run on any game version, each behind its own switch
//! (`gameplay.v6_*`; the user's plan of 2026-12-12, `Documents/Flyff/notes/v6-on-v15-plan.md`).
//!
//! A system is on when its switch is on **or** the game version is below the version that removed it, so the v6
//! profile (`game_version = 6`) keeps every one of them without a switch, and V15 (all switches off by default) does
//! not change. Code that differs by one of these systems asks [`V6Systems`], never `game_version` directly.

use crate::early::{V8, V9};
use crate::skill_exp::V7;

/// The v6 systems in force (resolved once from the configuration).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct V6Systems {
    /// Power-dice upgrades, element upgrades and piercing (`flyff_rules::item::dice`; removed by v8's sunstones).
    pub dice: bool,
    /// The death penalty by level, the EXP box, the Resurrection scroll's rates (`early::die_dec_exp`; v8 / v9).
    pub death: bool,
    /// After a death and below 30 % HP: more kill EXP and critical chance (`early::critical_bonus`; v9).
    pub comeback_bonus: bool,
    /// A skill buff cast again only renews its time (v8's `__CSC_VER8_3` replaced it).
    pub buff_recast: bool,
    /// The monster AI before `__AI_0509`, the full monster walk speed, summons in groups (v9 / v12).
    pub monster_ai: bool,
    /// Fly-by on 30 % of criticals, attack mode 5 s and only by attacking, no regeneration cut (v9's `__RECOVERY10`).
    pub combat: bool,
    /// The purse dropped on the ground (`DropGold`; gone from v8).
    pub penya_drop: bool,
    /// v5's weather timer (`CEnvironment::Worker`; v7 replaced it).
    pub weather: bool,
    /// A quest item leaves a bank compartment only into its own character's bag (v5 `__S050504_QUESTITEM`).
    pub bank_quest_items: bool,
    /// Skills level up with use, PXP, no skill points (`flyff_rules::skill_exp`; v7 brought the skill points).
    pub skill_exp: bool,
    /// Weapons and armour wear and are repaired (`flyff_rules::durability`; v7 is the first version without it here,
    /// V15's code removed it with v11).
    pub durability: bool,
    /// The 2006 collecting: catchers, the four collectors, supplements (`__XCOLLECT0705`; v7 removed it, v11 brought
    /// another). It runs beside V15's own collecting.
    pub collecting: bool,
}

impl V6Systems {
    /// Every system on (the v6 profile).
    pub const ALL: V6Systems = V6Systems {
        dice: true,
        death: true,
        comeback_bonus: true,
        buff_recast: true,
        monster_ai: true,
        combat: true,
        penya_drop: true,
        weather: true,
        bank_quest_items: true,
        skill_exp: true,
        durability: true,
        collecting: true,
    };

    /// The systems of `game_version` alone, every switch off.
    pub fn of_version(game_version: u32) -> V6Systems {
        V6Systems::default().with_version(game_version)
    }

    /// `self` (the switches) plus what `game_version` has by itself.
    pub fn with_version(self, v: u32) -> V6Systems {
        V6Systems {
            dice: self.dice || v < V8,
            death: self.death || v < V8,
            comeback_bonus: self.comeback_bonus || v < V9,
            buff_recast: self.buff_recast || v < V8,
            monster_ai: self.monster_ai || v < V9,
            combat: self.combat || v < V9,
            penya_drop: self.penya_drop || v < V8,
            weather: self.weather || v < V7,
            bank_quest_items: self.bank_quest_items || v < V7,
            skill_exp: self.skill_exp || v < V7,
            durability: self.durability || v < V7,
            collecting: self.collecting || v < V7,
        }
    }

    /// The systems of a server configuration (`gameplay.v6_*` and `gameplay.game_version`).
    pub fn from_config(cfg: &flyff_common::config::RulesConfig) -> V6Systems {
        let g = &cfg.gameplay;
        V6Systems {
            dice: g.v6_dice,
            death: g.v6_death,
            comeback_bonus: g.v6_comeback_bonus,
            buff_recast: g.v6_buff_recast,
            monster_ai: g.v6_monster_ai,
            combat: g.v6_combat,
            penya_drop: g.v6_penya_drop,
            weather: g.v6_weather,
            bank_quest_items: g.v6_bank_quest_items,
            skill_exp: g.v6_skill_exp,
            durability: g.v6_durability,
            collecting: g.v6_collecting,
        }
        .with_version(g.game_version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v6_has_every_system_and_v15_none() {
        assert_eq!(V6Systems::of_version(6), V6Systems::ALL);
        assert_eq!(V6Systems::of_version(15), V6Systems::default());
    }

    #[test]
    fn a_switch_turns_one_system_on_in_v15() {
        let s = V6Systems {
            dice: true,
            ..V6Systems::default()
        }
        .with_version(15);
        assert_eq!(
            s,
            V6Systems {
                dice: true,
                ..V6Systems::default()
            }
        );
    }

    /// `flyff_data::DataOptions::v6_dice_drops` (the data crate cannot see this module) says the same as `dice`.
    #[test]
    fn the_data_options_agree_on_the_dice() {
        for version in 1..=15 {
            for switch in [false, true] {
                let mut cfg = flyff_common::config::RulesConfig::default();
                cfg.gameplay.game_version = version;
                cfg.gameplay.v6_dice = switch;
                assert_eq!(
                    flyff_data::options::DataOptions::from_rules(&cfg).v6_dice_drops,
                    V6Systems::from_config(&cfg).dice,
                    "version {version}, switch {switch}"
                );
            }
        }
    }

    /// `flyff_data::DataOptions::v6_durability` says the same as `durability`.
    #[test]
    fn the_data_options_agree_on_durability() {
        for version in 1..=15 {
            for switch in [false, true] {
                let mut cfg = flyff_common::config::RulesConfig::default();
                cfg.gameplay.game_version = version;
                cfg.gameplay.v6_durability = switch;
                assert_eq!(
                    flyff_data::options::DataOptions::from_rules(&cfg).v6_durability,
                    V6Systems::from_config(&cfg).durability,
                    "version {version}, switch {switch}"
                );
            }
        }
    }

    /// `flyff_data::DataOptions::v6_collecting` says the same as `collecting`.
    #[test]
    fn the_data_options_agree_on_collecting() {
        for version in 1..=15 {
            for switch in [false, true] {
                let mut cfg = flyff_common::config::RulesConfig::default();
                cfg.gameplay.game_version = version;
                cfg.gameplay.v6_collecting = switch;
                assert_eq!(
                    flyff_data::options::DataOptions::from_rules(&cfg).v6_collecting,
                    V6Systems::from_config(&cfg).collecting,
                    "version {version}, switch {switch}"
                );
            }
        }
    }

    #[test]
    fn the_versions_between_keep_what_they_had() {
        // v8: the v9 rules are still there, the v8 ones are gone
        let s = V6Systems::of_version(8);
        assert!(s.monster_ai && s.combat && s.comeback_bonus);
        assert!(!s.dice && !s.death && !s.weather);
    }
}
