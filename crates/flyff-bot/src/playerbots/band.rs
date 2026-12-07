//! Level bands for the hunters (`Documents/Flyff/notes/playerbots-town.md`, "Step 0"; agreed with the user, 2026-12-07): a fixed
//! population of bots only grows older (with EXP x10 the level 1-9 bots outgrew the Aibatts within minutes; a live server stayed
//! full at every level because new players kept coming). So each hunter keeps a **home level** and gains no EXP above a
//! **ceiling** [`HostConfig::band`] levels over it (the server's EXP ceiling, the admin edit `exp_ceiling`; v6 has no
//! `MODE_EXPUP_STOP`). Its hunting ground follows its level as before, so every ground keeps its levels.
//!
//! In a real player's party the invite rules decide ([`answer`]):
//! 1. a bot below the player jumps to the player's level when it joins;
//! 2. one bot up to [`HELPER_ABOVE`] levels above the player may join (one such helper per party, [`Helpers`]);
//! 3. a bot more than that above declines;
//! 4. a bot of [`SECOND_JOB_LEVEL`] or more declines a player below it (the second job).
//!
//! While in the party its ceiling follows the player's level ([`party_ceiling`]: one above it, a helper's five); when it leaves,
//! the level it reached is its new home.
//!
//! The v6 party EXP rule (v5 `Mover.cpp` `GetPartyMemberFind`, `AddExperienceLevelReduce`; checked in session 42): members 20 or more
//! levels below the highest member in range earn nothing, and the kill's EXP is cut by how far the monster is below the highest
//! member (0.8, 0.6, 0.35, 0.2, 0.12 at 1-5 levels). A helper 5 above keeps the player's share, but monsters of the player's level
//! then pay the party 12 %.
//!
//! [`HostConfig::band`]: super::HostConfig::band
//! [`SECOND_JOB_LEVEL`]: super::jobs::SECOND_JOB_LEVEL

use std::collections::HashMap;
use std::sync::Mutex;

/// `bots.level_band`'s default: the ceiling lies this many levels above the home level.
pub const DEFAULT_BAND: u32 = 3;
/// A helper may be at most this many levels above the player (rule 2).
pub const HELPER_ABOVE: u32 = 5;
/// The last level.
pub const MAX_LEVEL: u32 = 120;

/// Why a bot declines an invitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// More than [`HELPER_ABOVE`] levels above the player (rule 3).
    TooHigh,
    /// Above the player, and the party has its helper already (rule 2).
    HelperTaken,
    /// At the second job level or above, the player below it (rule 4).
    SecondJob,
}

/// The bot's answer to an invitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It joins; `jump_to`: first raised to the player's level (rule 1); `helper`: the one bot above the player (rule 2).
    Join {
        /// The level it is raised to.
        jump_to: Option<u32>,
        /// It is the party's helper.
        helper: bool,
    },
    /// It declines.
    Decline(Why),
}

/// The answer of a bot of level `bot` to a player of level `player`; `helper_free`: no other bot above the player is in that
/// party.
pub fn answer(bot: u32, player: u32, helper_free: bool) -> Answer {
    let second = super::jobs::SECOND_JOB_LEVEL;
    if bot >= second && player < second {
        return Answer::Decline(Why::SecondJob);
    }
    if bot > player + HELPER_ABOVE {
        return Answer::Decline(Why::TooHigh);
    }
    if bot > player {
        return if helper_free {
            Answer::Join {
                jump_to: None,
                helper: true,
            }
        } else {
            Answer::Decline(Why::HelperTaken)
        };
    }
    Answer::Join {
        jump_to: (bot < player).then_some(player),
        helper: false,
    }
}

/// An era-style chat line for a decline (the bot's index picks one of a few).
pub fn decline_line(why: Why, seed: u32) -> &'static str {
    let lines: &[&str] = match why {
        Why::TooHigh => &[
            "sry ur too low lvl for me, no exp for u",
            "nah lvl gap too big >.<",
            "too low lvl sry, cant party",
        ],
        Why::HelperTaken => &[
            "u already got a high lvl with u ^^",
            "party already has a helper, gl tho",
        ],
        Why::SecondJob => &["sry i only party 60+", "need 2nd job lvl for my party sry"],
    };
    lines[seed as usize % lines.len()]
}

/// The ceiling of a bot living at `home` (`None` with a band of 0: no ceiling).
pub fn ceiling(home: u32, band: u32) -> Option<u32> {
    (band > 0).then(|| (home.max(1) + band).min(MAX_LEVEL))
}

/// A bot in a party may run this far ahead of the player: it shares the kills and levels with the player (a ceiling at the
/// player's level would stop a bot of the same level at once), but never gets more than a level ahead.
pub const PARTY_AHEAD: u32 = 1;

/// The ceiling of a bot in the party of a player of level `player`: [`PARTY_AHEAD`] above the player's level, a helper's
/// [`HELPER_ABOVE`] above it (it levels with the player and never runs further ahead).
pub fn party_ceiling(player: u32, helper: bool) -> u32 {
    (player + if helper { HELPER_ABOVE } else { PARTY_AHEAD }).clamp(1, MAX_LEVEL)
}

/// A bot's home level: the one it has (`known`, 0: none yet), but never below its start level (`bots.min_level` and the spread,
/// which raise it at login); without one its start level, or its level when it is already above the start level's band
/// (a world of before the bands keeps what it has: `bots.reset` spreads it again).
pub fn home_level(known: u32, start: u32, level: u32, band: u32) -> u32 {
    if known > 0 {
        return known.max(start);
    }
    if start > 0 && level <= start + band {
        start
    } else {
        level.max(start).max(1)
    }
}

/// The helpers of the parties: the one bot above the player's level in each, by leader (rule 2).
#[derive(Debug, Default)]
pub struct Helpers(Mutex<HashMap<u32, u32>>);

impl Helpers {
    /// Bot `bot` becomes the helper of `leader`'s party; `false` when another bot is it.
    pub fn claim(&self, leader: u32, bot: u32) -> bool {
        let Ok(mut m) = self.0.lock() else {
            return false;
        };
        match m.get(&leader) {
            Some(b) => *b == bot,
            None => {
                m.insert(leader, bot);
                true
            }
        }
    }

    /// Bot `bot` is nobody's helper any more.
    pub fn release(&self, bot: u32) {
        if let Ok(mut m) = self.0.lock() {
            m.retain(|_, b| *b != bot);
        }
    }

    /// Bot `bot` is a helper.
    pub fn is_helper(&self, bot: u32) -> bool {
        self.0.lock().is_ok_and(|m| m.values().any(|b| *b == bot))
    }
}

/// What the brain needs to answer invitations by the rules: the helpers, and the bot's own number.
#[derive(Debug, Clone, Copy)]
pub struct PartyRules<'a> {
    /// The helpers of all parties.
    pub helpers: &'a Helpers,
    /// The bot's index.
    pub index: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invite_rules() {
        // 1: below the player: joins and jumps
        assert_eq!(
            answer(3, 20, true),
            Answer::Join {
                jump_to: Some(20),
                helper: false
            }
        );
        // the same level: joins, no jump
        assert_eq!(
            answer(20, 20, false),
            Answer::Join {
                jump_to: None,
                helper: false
            }
        );
        // 2: up to 5 above: the first is the helper, a second declines
        assert_eq!(
            answer(25, 20, true),
            Answer::Join {
                jump_to: None,
                helper: true
            }
        );
        assert_eq!(answer(21, 20, false), Answer::Decline(Why::HelperTaken));
        // 3: more than 5 above
        assert_eq!(answer(26, 20, true), Answer::Decline(Why::TooHigh));
        // 4: 60+ never with a player below 60, even 1 level apart; a player at 60 is fine
        assert_eq!(answer(60, 59, true), Answer::Decline(Why::SecondJob));
        assert_eq!(answer(61, 59, true), Answer::Decline(Why::SecondJob));
        assert_eq!(
            answer(62, 60, true),
            Answer::Join {
                jump_to: None,
                helper: true
            }
        );
        // a bot below 60 jumps past the second job level with the player
        assert_eq!(
            answer(50, 70, true),
            Answer::Join {
                jump_to: Some(70),
                helper: false
            }
        );
        // the decline lines exist for each reason
        for w in [Why::TooHigh, Why::HelperTaken, Why::SecondJob] {
            assert!(!decline_line(w, 7).is_empty());
        }
    }

    #[test]
    fn ceilings_and_homes() {
        assert_eq!(ceiling(1, 3), Some(4));
        assert_eq!(ceiling(119, 3), Some(120));
        assert_eq!(ceiling(10, 0), None);
        assert_eq!(party_ceiling(20, false), 21);
        assert_eq!(party_ceiling(20, true), 25);
        assert_eq!(party_ceiling(118, true), 120);
        // the start level is the first home; a bot already above its start level's band keeps its level
        assert_eq!(home_level(0, 3, 1, 3), 3);
        assert_eq!(home_level(0, 3, 6, 3), 3);
        assert_eq!(home_level(0, 3, 11, 3), 11);
        // no start level (no spread, no min_level): its level
        assert_eq!(home_level(0, 0, 7, 3), 7);
        // a known home stays, raised by a higher start level
        assert_eq!(home_level(30, 0, 33, 3), 30);
        assert_eq!(home_level(30, 40, 30, 3), 40);
    }

    #[test]
    fn one_helper_a_party() {
        let h = Helpers::default();
        assert!(h.claim(100, 1));
        assert!(h.claim(100, 1));
        assert!(!h.claim(100, 2));
        assert!(h.claim(200, 2));
        assert!(h.is_helper(1));
        h.release(1);
        assert!(!h.is_helper(1));
        assert!(h.claim(100, 2));
    }
}
