//! Party mode (`Documents/Flyff/notes/playerbots.md`, "The user's thoughts on session 34"): a playerbot that a player invites joins
//! and plays **with** the player instead of on its own. The solo brain keeps what every player does anyway (fighting back,
//! looting, eating, resting, stat points, gear); party mode replaces the rest:
//!
//! * an Assist heals a member in view whose HP fell below its [`Role`]'s line of the most it was seen with (before anything
//!   else); Circle Healing when two or more are low;
//! * the bot attacks what the leader attacks, or what attacks the leader or a member: nobody pulls, the leader starts the
//!   fight (the user, 2026-12-08: the Knight too). A Ringmaster or Full Assist with Heal never fights (pure support, the user
//!   2026-12-08): it stays at its spot;
//! * an Assist with Resurrection revives a dead member (the pure support also in a fight);
//! * a Ringmaster or Full Assist buffs the leader, then the other members in reach, then itself, again when a buff wore off,
//!   while its MP is above [`BUFF_MP`]: the pure support also in a fight, the others between fights;
//! * else it follows the leader to a spot of its own around it ([`slot`]: followers do not stand on each other; the ranged, the
//!   casters and the Assists a ring further out);
//! * no ground of its own; shop trips only for what it needs to keep up.
//!
//! The roles are the user's of session 46 (`notes/playerbots.md`, "Session 46"). Casters use no area spells at all yet (their
//! attack lists are single-target), so "area spells only on a pack" holds by itself.
//!
//! When the leader is out of view the bot goes to the leader's newest known place: where it saw it last, or the position the server
//! sends for members out of sight (`PartyMapInfo`, the minimap's arrows): it walks, or beyond [`FAR_M`] it is set back beside the
//! leader as after a death (session 46: the user's bots stopped following out of sight, and started only minutes after a join).
//! Without any known place for [`LOST_FRAMES`] it plays on alone (still in the party) until the leader comes into view again. A bot that became the leader (the player left a party of
//! bots) leaves the party.
//!
//! Invitations: the bot accepts one when it is not in a party. A player may also ask it by chat (`inv`, [`super::talk`]): the bot
//! invites, and once the player joined it hands the lead over ([`Order::HandLead`]).
//!
//! Standing orders by chat (session 47, [`super::talk`]): "stay" / "stop" holds the bot where it stands ([`Stance::Stay`]: no
//! following, only fights within its reach of that spot, fighting back stays); "follow", "come" and "attack" end it; "attack" sends
//! it at a monster even when nobody of the party touched it ([`PartyMind::pull`]: the bots pull on an order only).

use crate::bot::Bot;
use crate::bot::actions::combat::{HealWatch, MonsterView, dist};
use flyff_sim::num::Vec3;

/// The bot follows when the leader is farther than this.
pub const FOLLOW_M: f32 = 8.0;
/// A hit by or on the leader within this marks the leader's fight (5 s).
pub const LEAD_FIGHT_FRAMES: u64 = 300;
/// A fighting bot with Heal (a Billposter) heals a member below this share of its most seen HP.
pub const HEAL_BELOW: f32 = 0.6;
/// A Ringmaster or Full Assist heals below this share of a member's maximum HP.
///
/// Below [`URGENT_HEAL_BELOW`] a heal comes before anything; between the two the leader's missing buffs come first (session 46,
/// the user: a Ringmaster's first buff came 20-30 s after the join; measured, 25 s of heals on a hurt player before any buff).
pub const SUPPORT_HEAL_BELOW: f32 = 0.8;

/// The pure support heals before buffing below this share.
pub const URGENT_HEAL_BELOW: f32 = 0.5;
/// The pure support also heals a member missing this share of one of its Heals, whatever its HP share (session 48: a fixed
/// 80 % left a third of its casts unused, and a member with a large maximum, the user's high-level giants, lost a lot before
/// it fell below 80 %). Below one whole Heal a little of it is spilled; the cast is still worth more than standing.
pub const TOP_UP_SHARE: f32 = 0.9;
/// A party buffer keeps its MP for heals below this share of its most seen MP.
pub const BUFF_MP: f32 = 0.3;
/// Members farther than this from the buffer are not buffed (it would walk off its spot).
pub const BUFF_REACH_M: f32 = 12.0;
/// A fighter casts its party buffs only this close to its leader (a Billposter; the pure support buffs within [`BUFF_REACH_M`]).
pub const FIGHTER_BUFF_M: f32 = 8.0;
/// A buff or Resurrection cast on a member is not cast on it again for this long (a refresh the bot did not see, an offer
/// the member has not answered yet: 20 s).
const RECAST_FRAMES: u64 = 60 * 20;
/// Without a sight of the leader for this long the bot plays alone (2 minutes).
pub const LOST_FRAMES: u64 = 60 * 120;
/// Beyond this the bot does not walk to its leader: it is set back beside it ([`Order::Rejoin`]).
pub const FAR_M: f32 = 150.0;
/// Monsters farther than this from the leader are not its fight (a stale record).
const LEAD_RANGE_M: f32 = 30.0;

/// A follower stands this far from the leader, each on its own spot ([`slot`]).
pub const SLOT_M: f32 = 2.5;
/// The ranged, the casters and the Assists stand this much further out.
pub const BACK_RING_M: f32 = 2.5;

/// What a bot does in a party, by its archetype (the user, session 46).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Knight, Blade, Jester, Billposter: melee on the leader's target.
    Melee,
    /// Ranger, Psykeeper, Elementor: from range on the leader's target.
    Ranged,
    /// Ringmaster and Full Assist: pure support once it has Heal (the user, 2026-12-08: "in a party they resort to there main
    /// role, which is pure support"): heals, revives and buffs, also during fights, and never fights; alone it levels as before.
    Support,
}

impl Role {
    /// The role of archetype `a`.
    pub fn of(a: super::names::Archetype) -> Self {
        use super::names::Archetype as A;
        match a {
            A::Knight | A::Blade | A::Jester | A::Billposter => Self::Melee,
            A::Ranger | A::Psykeeper | A::Elementor => Self::Ranged,
            A::Ringmaster | A::FullAssist => Self::Support,
        }
    }

    /// The share of the most seen HP below which it heals a member.
    pub fn heal_below(self) -> f32 {
        match self {
            Self::Support => SUPPORT_HEAL_BELOW,
            Self::Melee | Self::Ranged => HEAL_BELOW,
        }
    }

    /// Its spot lies this far out from the usual ring.
    fn ring(self) -> f32 {
        match self {
            Self::Melee => 0.0,
            Self::Ranged | Self::Support => BACK_RING_M,
        }
    }
}

/// What the bot can do for its party this round (the brain fills it from its skills, refusals and MP).
#[derive(Clone, Debug)]
pub struct Support {
    /// Its role.
    pub role: Role,
    /// Heal, if it may be cast now.
    pub heal: Option<u32>,
    /// Circle Healing (the party in reach), if it may be cast now.
    pub circle: Option<u32>,
    /// Resurrection, if it may be cast now.
    pub rez: Option<u32>,
    /// The buffs it may cast now, each with "on itself only" ([`super::skills::party_buffs`]); empty below [`BUFF_MP`].
    pub buffs: Vec<(u32, bool)>,
    /// It knows Heal at all (a Full Assist without it still fights: a vagrant, or before level 15).
    pub knows_heal: bool,
    /// The HP one of its Heals restores ([`Bot::heal_size`]): the pure support also heals a member missing this much
    /// ([`TOP_UP_SHARE`]).
    pub heal_size: Option<u32>,
}

impl Support {
    /// Nothing but its role (a bot without support skills).
    pub fn plain(role: Role) -> Self {
        Self {
            role,
            heal: None,
            circle: None,
            rez: None,
            buffs: Vec::new(),
            knows_heal: false,
            heal_size: None,
        }
    }

    /// It stays out of the fights (a Ringmaster or Full Assist with Heal).
    pub fn pacifist(&self) -> bool {
        self.role == Role::Support && self.knows_heal
    }
}

/// The spot of the follower at place `i` (1 = the first member after the leader) around the leader at `lead`, `ring` metres further
/// out than the usual: spread around a circle by the golden angle, so any number of followers stand apart (the user saw them stand
/// on each other, 2026-12-05).
pub fn slot(lead: Vec3, i: usize, ring: f32) -> Vec3 {
    let a = i as f32 * 2.399_963; // the golden angle, radians
    let r = SLOT_M + ring + 0.6 * (i / 4) as f32;
    Vec3::new(lead.x + a.cos() * r, lead.y, lead.z + a.sin() * r)
}

/// A standing order of the party's players ([`super::talk`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Stance {
    /// Follow the leader (the default).
    #[default]
    Follow,
    /// Hold this spot.
    Stay(Vec3),
}

/// A pulled monster is fought for this long at most after the order (it may be out of view at first: 20 s).
const PULL_FRAMES: u64 = 60 * 20;
/// The bot waits this long for the player it invited by chat to join (1 minute).
pub const HAND_LEAD_FRAMES: u64 = 60 * 60;
/// A staying melee bot joins a fight this close to its spot ...
const STAY_MELEE_M: f32 = 4.0;
/// ... a staying ranged or caster bot this close.
const STAY_RANGED_M: f32 = 14.0;

/// What the bot remembers about its party between rounds.
#[derive(Debug, Default)]
pub struct PartyMind {
    /// Invitations already answered (`PartyMirror::invites` index).
    answered: usize,
    /// Where and when the leader was seen last.
    last_seen: Option<(Vec3, u64)>,
    /// `(skill, member object, frame)` of its last casts on members ([`RECAST_FRAMES`]).
    cast: Vec<(u32, u32, u64)>,
    /// The standing order.
    stance: Stance,
    /// `(monster, until frame)`: the monster an "attack" sent it at.
    pull: Option<(u32, u64)>,
    /// `(player, until frame)`: the player it invited by chat, to hand the lead to once it joined.
    hand_lead: Option<(u32, u64)>,
}

/// What party mode wants the bot to do now.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Accept the invitation of this leader (character id).
    Accept(u32),
    /// Leave the party (the bot became its leader).
    Leave,
    /// Cast this heal on this member (object id; its own for itself).
    Heal {
        /// The skill.
        skill: u32,
        /// The member's object.
        target: u32,
    },
    /// Cast Circle Healing (on itself: it reaches the party around it).
    Circle(u32),
    /// Hand the lead to this player (character id): the player asked the bot to invite it.
    HandLead(u32),
    /// Cast Resurrection on this dead member.
    Revive {
        /// The skill.
        skill: u32,
        /// The member's object.
        target: u32,
    },
    /// Cast this buff on this member (its own object for itself).
    Buff {
        /// The skill.
        skill: u32,
        /// The member's object.
        target: u32,
    },
    /// Fight this monster with the leader.
    Assist(MonsterView),
    /// Walk towards the leader (or where it was seen last).
    Follow(Vec3),
    /// Be set back beside the leader's known place (farther than [`FAR_M`]).
    Rejoin(Vec3),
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

/// The monster the party fights: the one the leader `lead` hit last, the one that hit it last, or one that hit another member in
/// view (`mates`, objects) last, within [`LEAD_FIGHT_FRAMES`]. Nobody pulls: a monster nobody of the party touched is left alone.
fn leader_target(
    b: &Bot,
    lead: u32,
    lead_pos: Vec3,
    mates: &[u32],
    seen: &[MonsterView],
) -> Option<MonsterView> {
    let now = b.frame();
    let f = &b.fight().others;
    let recent = |at: u64| at + LEAD_FIGHT_FRAMES > now;
    let hit_by_lead = f
        .iter()
        .filter(|(_, (a, at))| *a == lead && recent(*at))
        .max_by_key(|(_, (_, at))| *at)
        .map(|(m, _)| *m);
    let hit_lead = f.get(&lead).filter(|(_, at)| recent(*at)).map(|(m, _)| *m);
    let hit_mate = mates
        .iter()
        .filter_map(|o| f.get(o).filter(|(_, at)| recent(*at)))
        .max_by_key(|(_, at)| *at)
        .map(|(m, _)| *m);
    [hit_by_lead, hit_lead, hit_mate]
        .into_iter()
        .flatten()
        .find_map(|id| {
            seen.iter()
                .find(|m| m.id == id && dist(m.pos, lead_pos) < LEAD_RANGE_M)
        })
        .copied()
}

/// The party's objects in view other than the bot: `(object, character id)`.
fn mates(b: &Bot, members: &[u32]) -> Vec<(u32, u32)> {
    let me = b.character_id();
    b.players_in_view()
        .into_iter()
        .filter(|p| p.id_player != me && members.contains(&p.id_player))
        .map(|p| (p.obj, p.id_player))
        .collect()
}

/// The HP share of mover `obj` ([`Bot::hp_share_of`]).
fn hp_share(b: &Bot, obj: u32) -> Option<f32> {
    b.hp_share_of(obj)
}

/// What a party's healer (a Ringmaster or Full Assist that knows Heal) watches in a fight: the members in view and itself, below
/// its [`Role::heal_below`]. `None` outside a party or for the other roles.
pub fn heal_watch(b: &Bot, archetype: super::names::Archetype) -> Option<HealWatch> {
    let role = Role::of(archetype);
    if !in_party(b)
        || role != Role::Support
        || b.skills()
            .slot_of(flyff_common::defs::skill::SI_ASS_HEAL_HEALING)
            .is_none()
    {
        return None;
    }
    let members = b.party().party.as_ref()?.members.clone();
    let mut objs = [0u32; 8];
    for (slot, o) in objs
        .iter_mut()
        .zip(std::iter::once(b.me().obj_id).chain(mates(b, &members).into_iter().map(|(o, _)| o)))
    {
        *slot = o;
    }
    Some(HealWatch {
        objs,
        below: role.heal_below(),
    })
}

/// The living members (and the bot itself when `with_self`) below `below` of their maximum HP, or missing at least `top_up` HP,
/// the lowest share first.
fn to_heal(
    b: &Bot,
    mates: &[(u32, u32)],
    below: f32,
    with_self: bool,
    top_up: Option<i32>,
) -> Vec<u32> {
    let me = b.me().obj_id;
    let mut low: Vec<(u32, f32)> = mates
        .iter()
        .map(|(o, _)| *o)
        .chain(with_self.then_some(me))
        .filter_map(|o| b.hp_of(o).map(|(hp, max)| (o, hp, max)))
        .filter(|&(_, hp, max)| {
            hp > 0 && ((hp as f32) < below * max as f32 || top_up.is_some_and(|t| max - hp >= t))
        })
        .map(|(o, hp, max)| (o, hp as f32 / max.max(1) as f32))
        .collect();
    low.sort_by(|a, c| a.1.total_cmp(&c.1));
    low.into_iter().map(|(o, _)| o).collect()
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

    /// What to do now: `None` outside a party, or when the leader is lost (the solo brain plays). `sup`: what it can do for the
    /// party this round.
    pub fn order(&mut self, b: &Bot, seen: &[MonsterView], sup: &Support) -> Option<Order> {
        let invites = &b.party().invites;
        let now = b.frame();
        let Some(party) = b.party().party.as_ref().filter(|p| !p.members.is_empty()) else {
            self.last_seen = None;
            self.stance = Stance::Follow;
            self.pull = None;
            if self.hand_lead.is_some_and(|(_, until)| now > until) {
                self.hand_lead = None;
            }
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
            // the player it invited by chat joined: the player leads
            if let Some((player, _)) = self.hand_lead
                && party.members.contains(&player)
            {
                return Some(Order::HandLead(player));
            }
            if party.members.len() > 1 || self.hand_lead.is_none_or(|(_, until)| now > until) {
                self.hand_lead = None;
                return Some(Order::Leave);
            }
            return None;
        }
        self.hand_lead = None;
        self.cast.retain(|(_, _, at)| *at + RECAST_FRAMES > now);
        let mates = mates(b, &party.members);
        // 1. heals: the healers look after themselves too (a fighter's own HP is the solo brain's business). The pure support
        // heals here only who fell below [`URGENT_HEAL_BELOW`]; the rest waits for the leader's missing buffs (step 4b)
        let healer = sup.role == Role::Support;
        let heal_now = |below: f32, top_up: Option<i32>| -> Option<Order> {
            let skill = sup.heal?;
            let low = to_heal(b, &mates, below, healer, top_up);
            if let Some(circle) = sup.circle
                && low.len() >= 2
            {
                return Some(Order::Circle(circle));
            }
            low.first().map(|&target| Order::Heal { skill, target })
        };
        let first_below = if sup.pacifist() {
            URGENT_HEAL_BELOW
        } else {
            sup.role.heal_below()
        };
        if let Some(o) = heal_now(first_below, None) {
            return Some(o);
        }
        let Some((lead, lead_pos)) = player_obj(b, lead_id) else {
            // out of view: the newest known place, the server's map position (sent while the leader moves) or the last sight
            let seen = self.last_seen.filter(|(_, when)| now < when + LOST_FRAMES);
            let mapped = b.party().map_pos_of(lead_id);
            let known = match (seen, mapped) {
                (Some(s), Some(m)) => Some(if m.1 >= s.1 { m } else { s }),
                (s, m) => s.or(m),
            };
            let (at, _) = known?;
            if let Stance::Stay(spot) = self.stance {
                return Some(self.hold(b, spot));
            }
            // a moment out of sight is no reason to go hunting alone: walk there, or wait there (the user saw bots run off for
            // ten seconds and come back, 2026-12-05)
            let here = b.pos()?;
            let d = dist(here, at);
            return Some(if d > FAR_M {
                Order::Rejoin(at)
            } else if d > FOLLOW_M {
                Order::Follow(at)
            } else {
                Order::Wait
            });
        };
        self.last_seen = Some((lead_pos, now));
        let mate_objs: Vec<u32> = mates.iter().map(|(o, _)| *o).collect();
        let here = b.pos()?;
        // an "attack" order: that monster, while it lives and the order is fresh
        if let Some((id, until)) = self.pull {
            match seen.iter().find(|m| m.id == id) {
                Some(m) if now < until && !sup.pacifist() => return Some(Order::Assist(*m)),
                None if now < until => {}
                _ => self.pull = None,
            }
        }
        let mut fight = leader_target(b, lead, lead_pos, &mate_objs, seen);
        // holding a spot: only what comes within its reach of the spot
        if let Stance::Stay(spot) = self.stance {
            let reach = if sup.role == Role::Melee {
                STAY_MELEE_M
            } else {
                STAY_RANGED_M
            };
            fight = fight.filter(|m| dist(m.pos, spot) < reach);
        }
        // 2. a fight: everyone joins but the Full Assist (it keeps to its spot below)
        if let Some(m) = fight
            && !sup.pacifist()
        {
            return Some(Order::Assist(m));
        }
        // the pure support's other heals: below its mark, or missing a Heal's worth
        let top_up = sup
            .heal_size
            .map(|h| (h as f32 * TOP_UP_SHARE) as i32)
            .filter(|t| *t > 0);
        // in a fight they come before the buffs (session 48: with free casting its MP never ran low, and a member between 50 and 80 %
        // waited for ten buffs: 10.6 s without a heal, down to 0 %); between fights the leader's buffs come first (session 46: the
        // first buff came 25 s after a hurt player's join)
        if sup.pacifist()
            && fight.is_some()
            && let Some(o) = heal_now(sup.role.heal_below(), top_up)
        {
            return Some(o);
        }
        // the pure support revives and buffs in a fight too; the others only between fights
        if fight.is_none() || sup.pacifist() {
            // 3. a dead member: Resurrection (once per offer: the member answers it)
            if let Some(skill) = sup.rez
                && let Some(&(target, _)) = mates
                    .iter()
                    .find(|(o, _)| hp_share(b, *o) == Some(0.0) && !self.cast_lately(skill, *o))
            {
                self.cast.push((skill, target, now));
                return Some(Order::Revive { skill, target });
            }
            // 4. buffs, what wore off: the leader first, then the other members in reach, then itself (the user, 2026-12-08: a
            // Ringmaster's buffs came 20-30 s after the join, itself first). A fighter that buffs (a Billposter, session 49) does
            // so only beside its leader: else it follows first (a Billposter that stood buffing while the player ran to the next
            // monster was off the fight in 11 of 98 samples)
            let me_obj = b.me().obj_id;
            let buff_here = sup.pacifist() || dist(here, lead_pos) < FIGHTER_BUFF_M;
            let mut targets: Vec<u32> = std::iter::once(lead)
                .chain(mates.iter().map(|(o, _)| *o).filter(|o| *o != lead))
                .collect();
            targets.push(me_obj);
            for o in targets.into_iter().filter(|_| buff_here) {
                let mine = o == me_obj;
                if !mine {
                    let near = b
                        .world()
                        .pos_of(o)
                        .is_some_and(|p| dist(here, p) < BUFF_REACH_M);
                    if !near || hp_share(b, o) == Some(0.0) {
                        continue;
                    }
                }
                for &(skill, self_only) in &sup.buffs {
                    if self_only && !mine {
                        continue;
                    }
                    let has = if mine {
                        b.buffs().has(crate::bot::buffs::BUFF_SKILL, skill)
                    } else {
                        b.buffs()
                            .other_has(o, crate::bot::buffs::BUFF_SKILL, skill, now)
                    };
                    if !has && !self.cast_lately(skill, o) {
                        self.cast.push((skill, o, now));
                        return Some(Order::Buff { skill, target: o });
                    }
                }
            }
        }
        // 4b. the same heals between fights, once the buffs are up
        if sup.pacifist()
            && let Some(o) = heal_now(sup.role.heal_below(), top_up)
        {
            return Some(o);
        }
        if let Stance::Stay(spot) = self.stance {
            return Some(self.hold(b, spot));
        }
        let place = party
            .members
            .iter()
            .position(|m| *m == me)
            .unwrap_or(1)
            .max(1);
        let spot = slot(lead_pos, place, sup.role.ring());
        // far from the leader, or off its own spot by more than a step
        if dist(here, lead_pos) > FOLLOW_M || dist(here, spot) > SLOT_M {
            return Some(Order::Follow(spot));
        }
        Some(Order::Wait)
    }

    /// Holding `spot`: back to it when pushed off, else wait.
    fn hold(&self, b: &Bot, spot: Vec3) -> Order {
        match b.pos() {
            Some(here) if dist(here, spot) > SLOT_M => Order::Follow(spot),
            _ => Order::Wait,
        }
    }

    /// The standing order.
    pub fn stance(&self) -> Stance {
        self.stance
    }

    /// "stay": hold `at`; the pull ends.
    pub fn stay(&mut self, at: Vec3) {
        self.stance = Stance::Stay(at);
        self.pull = None;
    }

    /// "follow" (also "come"): the stance ends.
    pub fn follow(&mut self) {
        self.stance = Stance::Follow;
    }

    /// "attack": fight `monster` now (the stance ends).
    pub fn pull(&mut self, monster: u32, now: u64) {
        self.stance = Stance::Follow;
        self.pull = Some((monster, now + PULL_FRAMES));
    }

    /// The pulled monster, while the order is fresh.
    pub fn pulled(&self) -> Option<u32> {
        self.pull.map(|(m, _)| m)
    }

    /// The bot invited `player` by chat: the lead goes to it once it joins (within [`HAND_LEAD_FRAMES`]).
    pub fn hand_lead_to(&mut self, player: u32, now: u64) {
        self.hand_lead = Some((player, now + HAND_LEAD_FRAMES));
    }

    /// The lead was handed over (or refused): no more waiting for it.
    pub fn lead_handed(&mut self) {
        self.hand_lead = None;
    }

    /// The player the bot waits for to hand the lead to.
    pub fn handing_lead(&self) -> Option<u32> {
        self.hand_lead.map(|(p, _)| p)
    }

    /// A buff on `obj` (every member: `None`) may be cast again at once ("buff me" / "buff all").
    pub fn forget_buffs(&mut self, obj: Option<u32>) {
        self.cast.retain(|(_, o, _)| obj.is_some_and(|x| x != *o));
    }

    /// The bot cast `skill` on `obj` within [`RECAST_FRAMES`].
    fn cast_lately(&self, skill: u32, obj: u32) -> bool {
        self.cast.iter().any(|(s, o, _)| *s == skill && *o == obj)
    }

    /// A cast of this round was refused without a word: it may be tried again next round instead of in [`RECAST_FRAMES`].
    pub fn forget_cast(&mut self, skill: u32, obj: u32) {
        self.cast.retain(|(s, o, _)| !(*s == skill && *o == obj));
    }
}

/// The monster the bot's party leader fights now (in view, within [`LEAD_FIGHT_FRAMES`]); `None` outside a party or when the
/// leader fights nothing. A member hit by another monster goes for this one first (session 46: the user's bots "dont really attack
/// the same thing that youre attacking").
pub fn leader_fight(b: &Bot, seen: &[MonsterView]) -> Option<MonsterView> {
    let party = b.party().party.as_ref().filter(|p| p.members.len() > 1)?;
    let lead_id = party.leader().filter(|l| *l != b.character_id())?;
    let (lead, lead_pos) = player_obj(b, lead_id)?;
    leader_target(b, lead, lead_pos, &[], seen)
}

/// The bot is in a party led by someone else, and that leader is farther than twice [`FOLLOW_M`]: in view, or by a map position
/// newer than frame `since` (a resting bot gets up and follows).
pub fn leader_left(b: &Bot, since: u64) -> bool {
    let Some(lead) = b
        .party()
        .party
        .as_ref()
        .filter(|p| p.members.len() > 1)
        .and_then(|p| p.leader())
        .filter(|l| *l != b.character_id())
    else {
        return false;
    };
    let Some(here) = b.pos() else {
        return false;
    };
    match player_obj(b, lead) {
        Some((_, at)) => dist(here, at) > 2.0 * FOLLOW_M,
        None => b.party().map_pos_of(lead).is_some_and(|(_, f)| f > since),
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
        let spots: Vec<Vec3> = (1..=8).map(|i| slot(lead, i, 0.0)).collect();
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
