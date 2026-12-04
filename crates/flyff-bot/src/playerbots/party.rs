//! Party mode (`Documents/Flyff/notes/playerbots.md`, "The user's thoughts on session 34"): a playerbot that a player invites joins
//! and plays **with** the player instead of on its own. The solo brain keeps what every player does anyway (fighting back,
//! looting, eating, resting, stat points, gear); party mode replaces the rest:
//!
//! * an Assist heals a member in view whose HP fell below [`HEAL_BELOW`] of the most it was seen with (before anything else);
//! * the bot attacks what the leader attacks, or what attacks the leader;
//! * else it follows the leader to a spot of its own around it ([`slot`]: followers do not stand on each other);
//! * no ground of its own, no shop trips.
//!
//! When the leader is out of view the bot walks to where it saw the leader last; after [`LOST_FRAMES`] without a sight it plays on
//! alone (still in the party) until the leader comes into view again. A bot that became the leader (the player left a party of
//! bots) leaves the party.
//!
//! Invitations: the bot accepts one when it is not in a party (only players invite today; the bots never do).

use crate::bot::Bot;
use crate::bot::actions::combat::{MonsterView, dist};
use flyff_sim::num::Vec3;

/// The bot follows when the leader is farther than this.
pub const FOLLOW_M: f32 = 6.0;
/// A hit by or on the leader within this marks the leader's fight (5 s).
pub const LEAD_FIGHT_FRAMES: u64 = 300;
/// An Assist heals a member below this share of its most seen HP.
pub const HEAL_BELOW: f32 = 0.6;
/// A member's HP is believed for this long (20 s).
const HP_FRESH_FRAMES: u64 = 1200;
/// Without a sight of the leader for this long the bot plays alone (2 minutes).
pub const LOST_FRAMES: u64 = 60 * 120;
/// Monsters farther than this from the leader are not its fight (a stale record).
const LEAD_RANGE_M: f32 = 30.0;

/// A follower stands this far from the leader, each on its own spot ([`slot`]).
pub const SLOT_M: f32 = 2.5;

/// The spot of the follower at place `i` (1 = the first member after the leader) around the leader at `lead`: spread around a
/// circle by the golden angle, so any number of followers stand apart (the user saw them stand on each other, 2026-12-05).
pub fn slot(lead: Vec3, i: usize) -> Vec3 {
    let a = i as f32 * 2.399_963; // the golden angle, radians
    let r = SLOT_M + 0.6 * (i / 4) as f32;
    Vec3::new(lead.x + a.cos() * r, lead.y, lead.z + a.sin() * r)
}

/// What the bot remembers about its party between rounds.
#[derive(Debug, Default)]
pub struct PartyMind {
    /// Invitations already answered (`PartyMirror::invites` index).
    answered: usize,
    /// Where and when the leader was seen last.
    last_seen: Option<(Vec3, u64)>,
}

/// What party mode wants the bot to do now.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Accept the invitation of this leader (character id).
    Accept(u32),
    /// Leave the party (the bot became its leader).
    Leave,
    /// Cast this heal on this member (object id).
    Heal {
        /// The skill.
        skill: u32,
        /// The member's object.
        target: u32,
    },
    /// Fight this monster with the leader.
    Assist(MonsterView),
    /// Walk towards the leader (or where it was seen last).
    Follow(Vec3),
    /// Stand by the leader.
    Wait,
}

/// The object and place of a player in view by character id.
fn player_obj(b: &Bot, id_player: u32) -> Option<(u32, Vec3)> {
    b.players_in_view()
        .into_iter()
        .find(|p| p.id_player == id_player)
        .and_then(|p| b.world().pos_of(p.obj).map(|pos| (p.obj, pos)))
}

/// The monster the leader `lead` fights: the one it hit last, or the one that hit it last, within [`LEAD_FIGHT_FRAMES`].
fn leader_target(b: &Bot, lead: u32, lead_pos: Vec3, seen: &[MonsterView]) -> Option<MonsterView> {
    let now = b.frame();
    let f = &b.fight().others;
    let recent = |at: u64| at + LEAD_FIGHT_FRAMES > now;
    let hit_by_lead = f
        .iter()
        .filter(|(_, (a, at))| *a == lead && recent(*at))
        .max_by_key(|(_, (_, at))| *at)
        .map(|(m, _)| *m);
    let hit_lead = f.get(&lead).filter(|(_, at)| recent(*at)).map(|(m, _)| *m);
    [hit_by_lead, hit_lead]
        .into_iter()
        .flatten()
        .find_map(|id| {
            seen.iter()
                .find(|m| m.id == id && dist(m.pos, lead_pos) < LEAD_RANGE_M)
        })
        .copied()
}

/// The member in view that needs a heal most: below [`HEAL_BELOW`] of its most seen HP, the lowest share first.
fn member_to_heal(b: &Bot, members: &[u32]) -> Option<u32> {
    let now = b.frame();
    let me = b.character_id();
    b.players_in_view()
        .into_iter()
        .filter(|p| p.id_player != me && members.contains(&p.id_player))
        .filter_map(|p| {
            let (hp, most, at) = *b.fight().others_hp.get(&p.obj)?;
            let share = hp as f32 / most.max(1) as f32;
            (hp > 0 && at + HP_FRESH_FRAMES > now && share < HEAL_BELOW).then_some((p.obj, share))
        })
        .min_by(|a, c| a.1.total_cmp(&c.1))
        .map(|(o, _)| o)
}

impl PartyMind {
    /// The leader of an invitation not yet answered, while the bot is in no party. The brain answers it first thing in a round
    /// and ends a rest for it (the user waited two minutes for an accept, 2026-12-05: the bot sat resting).
    pub fn invitation(&mut self, b: &Bot) -> Option<u32> {
        let invites = &b.party().invites;
        if b.party()
            .party
            .as_ref()
            .is_some_and(|p| !p.members.is_empty())
        {
            self.answered = invites.len();
            return None;
        }
        if invites.len() <= self.answered {
            return None;
        }
        self.answered = invites.len();
        invites.last().map(|i| i.leader_id)
    }

    /// Where the bot saw its leader last (`None` outside a party or before the first sight).
    pub fn last_seen(&self) -> Option<Vec3> {
        self.last_seen.map(|(p, _)| p)
    }

    /// An invitation came that the bot has not answered (no state change: for ending a rest).
    pub fn invited(&self, b: &Bot) -> bool {
        b.party().invites.len() > self.answered && !in_party(b)
    }

    /// What to do now: `None` outside a party, or when the leader is lost (the solo brain plays). `heal` is the bot's heal skill, if
    /// it has one that may be cast now.
    pub fn order(&mut self, b: &Bot, seen: &[MonsterView], heal: Option<u32>) -> Option<Order> {
        let invites = &b.party().invites;
        let Some(party) = b.party().party.as_ref().filter(|p| !p.members.is_empty()) else {
            self.last_seen = None;
            // the newest invitation not yet answered
            if invites.len() > self.answered {
                self.answered = invites.len();
                return invites.last().map(|i| Order::Accept(i.leader_id));
            }
            return None;
        };
        self.answered = invites.len();
        let me = b.character_id();
        let lead_id = party.leader()?;
        if lead_id == me {
            return Some(Order::Leave);
        }
        if let Some(skill) = heal
            && let Some(target) = member_to_heal(b, &party.members)
        {
            return Some(Order::Heal { skill, target });
        }
        let now = b.frame();
        let Some((lead, lead_pos)) = player_obj(b, lead_id) else {
            // out of view: where it was seen last, for a while
            return match self.last_seen {
                Some((at, when)) if now < when + LOST_FRAMES => {
                    // a moment out of sight is no reason to go hunting alone: walk there, or wait there (the user saw bots
                    // run off for ten seconds and come back, 2026-12-05)
                    let here = b.pos()?;
                    Some(if dist(here, at) > FOLLOW_M {
                        Order::Follow(at)
                    } else {
                        Order::Wait
                    })
                }
                _ => None,
            };
        };
        self.last_seen = Some((lead_pos, now));
        if let Some(m) = leader_target(b, lead, lead_pos, seen) {
            return Some(Order::Assist(m));
        }
        let here = b.pos()?;
        let place = party
            .members
            .iter()
            .position(|m| *m == me)
            .unwrap_or(1)
            .max(1);
        let spot = slot(lead_pos, place);
        // far from the leader, or off its own spot by more than a step
        if dist(here, lead_pos) > FOLLOW_M || dist(here, spot) > SLOT_M {
            return Some(Order::Follow(spot));
        }
        Some(Order::Wait)
    }
}

/// The bot is in a party (with someone else).
pub fn in_party(b: &Bot) -> bool {
    b.party()
        .party
        .as_ref()
        .is_some_and(|p| p.members.len() > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn followers_stand_apart() {
        let lead = Vec3::new(100.0, 0.0, 100.0);
        let spots: Vec<Vec3> = (1..=8).map(|i| slot(lead, i)).collect();
        for (i, a) in spots.iter().enumerate() {
            let d = dist(*a, lead);
            assert!(
                (SLOT_M - 0.01..FOLLOW_M).contains(&d),
                "spot {i} is {d} m from the leader"
            );
            for c in spots.iter().skip(i + 1) {
                assert!(dist(*a, *c) > 1.4, "two spots {} m apart", dist(*a, *c));
            }
        }
    }
}
