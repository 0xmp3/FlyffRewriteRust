//! Town bots (`notes/playerbots-town.md`; the user, 2026-12-07 and 2026-12-09): besides the hunters, **idlers** that stand around
//! the towns and **buff sellers** (Full Assists and Ringmasters of level 45-105) that wander between Flaris, Saint Morning and
//! Darkon and sell their buffs by trade, and **shop bots** that stand behind a private stall ([`super::stall`]; parked network
//! bots: once the stall is open they only drain their socket).
//!
//! One host runs every role. A bot's slot (its index in the host) maps to an account number: the hunters keep `0..hunters`, so
//! their accounts, personalities and places stay as they were; the idlers start at [`IDLER_FIRST`], the buff sellers at
//! [`BUFFER_FIRST`], the shop bots at [`SHOP_FIRST`] (`bots.count` stays below them). All are `account_prefix` and four digits, so `bots.reset`, the GM's `/bot`
//! and the Playerbots window see them as bots.
//!
//! This module holds the rules: roles, numbers, which town, which level, which class, where in town. Where the towns are comes
//! from the server's data (`flyff_server::playerbots::towns`: the revival points named `flaris`, `saintmorning`, `darkon`).

use super::names::{Archetype, mix};
use crate::bot::{Bot, BotError};
use flyff_sim::num::Vec3;
use std::sync::atomic::{AtomicBool, Ordering};

/// The account number of the first idler (`bots.count` is at most 5000).
pub const IDLER_FIRST: u32 = 6000;
/// The account number of the first buff seller.
pub const BUFFER_FIRST: u32 = 7000;
/// The account number of the first shop bot.
pub const SHOP_FIRST: u32 = 8000;
/// The most bots of each town role (account numbers `FIRST..FIRST + MAX`).
pub const ROLE_MAX: u32 = 1000;

/// The lowest level of a buff seller (the user: "level 45 assists charge you like 100k").
pub const BUFFER_MIN_LEVEL: u32 = 45;
/// The highest.
pub const BUFFER_MAX_LEVEL: u32 = 105;

/// What a bot does with its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Levels on hunting grounds (sessions 29-49).
    Hunter,
    /// Stands, sits and walks around a town.
    Idler,
    /// A Full Assist or Ringmaster that sells its buffs, wandering between the towns.
    Buffer,
    /// Stands behind a private stall ([`super::stall`]).
    Shop,
}

impl Role {
    /// Lives in a town rather than on a hunting ground.
    pub fn in_town(self) -> bool {
        self != Role::Hunter
    }
}

/// How many bots of each role (`bots.count`, `bots.town_idlers`, `bots.town_buffers`, `bots.town_shops`). Slots
/// `0..hunters` are the hunters, then the idlers, the buff sellers and the shop bots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    /// Hunters.
    pub hunters: u32,
    /// Idlers.
    pub idlers: u32,
    /// Buff sellers.
    pub buffers: u32,
    /// Shop bots.
    pub shops: u32,
}

impl Roster {
    /// Only hunters (the host as it was before the town bots).
    pub fn hunters(n: u32) -> Roster {
        Roster {
            hunters: n,
            ..Roster::default()
        }
    }

    /// Every slot.
    pub fn len(&self) -> u32 {
        self.hunters
            + self.idlers.min(ROLE_MAX)
            + self.buffers.min(ROLE_MAX)
            + self.shops.min(ROLE_MAX)
    }

    /// No bots at all.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The role of `slot`.
    pub fn role(&self, slot: u32) -> Role {
        if slot < self.hunters {
            Role::Hunter
        } else if slot < self.hunters + self.idlers.min(ROLE_MAX) {
            Role::Idler
        } else if slot < self.hunters + self.idlers.min(ROLE_MAX) + self.buffers.min(ROLE_MAX) {
            Role::Buffer
        } else {
            Role::Shop
        }
    }

    /// The place of `slot` among the bots of its role (0 = the first).
    pub fn rank(&self, slot: u32) -> u32 {
        match self.role(slot) {
            Role::Hunter => slot,
            Role::Idler => slot - self.hunters,
            Role::Buffer => slot - self.hunters - self.idlers.min(ROLE_MAX),
            Role::Shop => {
                slot - self.hunters - self.idlers.min(ROLE_MAX) - self.buffers.min(ROLE_MAX)
            }
        }
    }

    /// The account number of `slot` (the four digits after the prefix).
    pub fn number(&self, slot: u32) -> u32 {
        match self.role(slot) {
            Role::Hunter => slot,
            Role::Idler => IDLER_FIRST + self.rank(slot),
            Role::Buffer => BUFFER_FIRST + self.rank(slot),
            Role::Shop => SHOP_FIRST + self.rank(slot),
        }
    }

    /// The account name of `slot`.
    pub fn account(&self, prefix: &str, slot: u32) -> String {
        format!("{prefix}{:04}", self.number(slot))
    }

    /// Every account name, by slot.
    pub fn accounts(&self, prefix: &str) -> Vec<String> {
        (0..self.len()).map(|s| self.account(prefix, s)).collect()
    }

    /// The class a bot of `slot` must have (`None`: dealt by the class shares). Buff sellers are Full Assists, every third a
    /// Ringmaster (the user: "full assists/rms").
    pub fn fixed_archetype(&self, slot: u32) -> Option<Archetype> {
        match self.role(slot) {
            Role::Buffer if self.rank(slot) % 3 == 2 => Some(Archetype::Ringmaster),
            Role::Buffer => Some(Archetype::FullAssist),
            _ => None,
        }
    }
}

/// A town the town bots live in.
#[derive(Clone, Debug, PartialEq)]
pub struct Town {
    /// Its revival key (`flaris`, `saintmorning`, `darkon`).
    pub key: String,
    /// The world (Madrigal).
    pub world: u32,
    /// Its lodestar: the revival point (with the ground's height).
    pub anchor: Vec3,
    /// Its share of the idlers (a weight).
    pub weight: u32,
    /// The levels of its idlers.
    pub levels: (u32, u32),
    /// Its spots ([`super::layout`]; empty: a ring around the lodestar).
    pub layout: super::layout::TownLayout,
}

impl Town {
    /// A town with the defaults of its key: Flaris gets the most idlers and every level, Saint Morning from 20, Darkon from 45
    /// (Claude's numbers, 2026-12-09; the user: "10-20 idlers" in Flaris). Unknown keys: none (weight 0).
    pub fn of(key: &str, world: u32, anchor: Vec3) -> Town {
        let (weight, levels) = match key {
            "flaris" => (6, (5, 120)),
            "saintmorning" => (3, (20, 120)),
            "darkon" => (2, (45, 120)),
            _ => (0, (1, 120)),
        };
        Town {
            key: key.to_owned(),
            world,
            anchor,
            weight,
            levels,
            layout: super::layout::TownLayout::default(),
        }
    }
}

/// The town of `slot` (an index into `towns`; `None` for a hunter, or with no town). Idlers are dealt by the towns' weights,
/// each to the town furthest below its share; buff sellers start in the towns by turns (they wander later).
pub fn town_of(roster: &Roster, towns: &[Town], slot: u32) -> Option<usize> {
    let lived: Vec<usize> = (0..towns.len())
        .filter(|t| towns.get(*t).is_some_and(|t| t.weight > 0))
        .collect();
    if lived.is_empty() {
        return None;
    }
    match roster.role(slot) {
        Role::Hunter => None,
        Role::Shop => stall_of(roster, towns, slot).map(|(t, _)| t),
        Role::Buffer => lived.get(roster.rank(slot) as usize % lived.len()).copied(),
        Role::Idler => {
            let total: i64 = lived
                .iter()
                .filter_map(|t| towns.get(*t))
                .map(|t| i64::from(t.weight))
                .sum();
            let mut counts = vec![0i64; lived.len()];
            let mut last = 0;
            for n in 0..=i64::from(roster.rank(slot)) {
                // the town furthest below its share of the first n + 1 idlers (the first town on a tie)
                let mut best = (0usize, i64::MIN);
                for (k, t) in lived.iter().enumerate() {
                    let Some(t) = towns.get(*t) else { continue };
                    let behind =
                        i64::from(t.weight) * (n + 1) - total * counts.get(k).copied().unwrap_or(0);
                    if behind > best.1 {
                        best = (k, behind);
                    }
                }
                if let Some(c) = counts.get_mut(best.0) {
                    *c += 1;
                }
                last = best.0;
            }
            lived.get(last).copied()
        }
    }
}

/// The level `slot` lives at (0 for a hunter: its own rules). Buff sellers: spread evenly from [`BUFFER_MIN_LEVEL`] to
/// [`BUFFER_MAX_LEVEL`]; idlers: a draw in their town's levels.
pub fn level_of(roster: &Roster, towns: &[Town], slot: u32) -> u32 {
    match roster.role(slot) {
        Role::Hunter => 0,
        Role::Shop => shop_spec(roster, towns, slot).map_or(1, |s| super::market::owner_level(&s)),
        Role::Buffer => {
            let n = roster.buffers.clamp(1, ROLE_MAX);
            let k = roster.rank(slot);
            if n == 1 {
                return BUFFER_MIN_LEVEL;
            }
            BUFFER_MIN_LEVEL + (BUFFER_MAX_LEVEL - BUFFER_MIN_LEVEL) * k / (n - 1)
        }
        Role::Idler if super::idle::life_of(roster, slot) == Some(super::idle::Life::Hanger) => {
            super::idle::hanger_level(roster.number(slot))
        }
        Role::Idler => {
            let (lo, hi) = town_of(roster, towns, slot)
                .and_then(|t| towns.get(t))
                .map_or((1, 120), |t| t.levels);
            let span = u64::from(hi.saturating_sub(lo)) + 1;
            lo + (mix(0x1D1E ^ u64::from(roster.number(slot))) % span) as u32
        }
    }
}

/// The stall of shop bot `slot`: its town (an index into `towns`) and the stall's index in the town's layout. The shop bots are
/// dealt to the towns by their stalls (Flaris has the most), each to the town furthest below its share that still has a free
/// stall; `None` when every stall is taken (more shop bots than stalls) or for another role.
pub fn stall_of(roster: &Roster, towns: &[Town], slot: u32) -> Option<(usize, usize)> {
    if roster.role(slot) != Role::Shop {
        return None;
    }
    let caps: Vec<i64> = towns
        .iter()
        .map(|t| i64::try_from(t.layout.stalls.len()).unwrap_or(0))
        .collect();
    let total: i64 = caps.iter().sum();
    if total == 0 {
        return None;
    }
    let mut counts = vec![0i64; towns.len()];
    let mut last = None;
    for n in 0..=i64::from(roster.rank(slot)) {
        let mut best: Option<(usize, i64)> = None;
        for (k, cap) in caps.iter().enumerate() {
            let have = counts.get(k).copied().unwrap_or(0);
            if have >= *cap {
                continue;
            }
            let behind = cap * (n + 1) - total * have;
            if best.is_none_or(|b| behind > b.1) {
                best = Some((k, behind));
            }
        }
        let (k, _) = best?;
        let stall = counts.get(k).copied().unwrap_or(0);
        if let Some(c) = counts.get_mut(k) {
            *c += 1;
        }
        last = Some((k, usize::try_from(stall).unwrap_or(0)));
    }
    last
}

/// What shop bot `slot` sells ([`super::market::spec`] of its town and its stall's index).
pub fn shop_spec(roster: &Roster, towns: &[Town], slot: u32) -> Option<super::market::ShopSpec> {
    let (t, k) = stall_of(roster, towns, slot)?;
    let town = towns.get(t)?;
    Some(super::market::spec(
        &town.key,
        u32::try_from(k).unwrap_or(0),
        roster.number(slot),
    ))
}

/// How long a buff seller stays in one town before it moves on ([`buffer_town`]): 20 minutes.
pub const WANDER_S: u64 = 20 * 60;

/// The town a buff seller is in at `now_s` (Unix seconds): it goes round the towns (the user, 2026-12-09: "wander around towns a
/// bit ... flaris, saintmorning, darkon"), [`WANDER_S`] in each, every seller at its own phase so that each town has about a third
/// of them at any time and they never move together. One schedule for the online seller (it flies off when its town changes,
/// [`super::seller`]) and the gated-out one (the director moves its place, so it wakes where it is now).
pub fn buffer_town(roster: &Roster, towns: &[Town], slot: u32, now_s: u64) -> Option<usize> {
    if roster.role(slot) != Role::Buffer {
        return None;
    }
    let lived: Vec<usize> = (0..towns.len())
        .filter(|t| towns.get(*t).is_some_and(|t| t.weight > 0))
        .collect();
    let n = lived.len() as u64;
    if n == 0 {
        return None;
    }
    let first = u64::from(roster.rank(slot)) % n;
    let phase = mix(0xB0FF ^ u64::from(roster.number(slot))) % (WANDER_S * n);
    let step = (now_s + phase) / WANDER_S;
    lived.get(((first + step) % n) as usize).copied() // BOUNDS: below n
}

/// Where in `town` bot number `number` stands at first: an idle spot of the town's layout ([`super::layout`]), the bots spread
/// over them by number; without a layout on a ring 5-15 m around the lodestar, each at its own angle.
pub fn spot_in(town: &Town, number: u32) -> Vec3 {
    let idle = &town.layout.idle;
    if !idle.is_empty() {
        // by rank, each role from its own offset: bots of one town rarely share a spot (a draw put two on one, session 50)
        let k = ((number % 1000) as usize * 7 + (number / 1000) as usize * 13) % idle.len();
        if let Some(p) = idle.get(k) {
            return p.pos();
        }
    }
    let r = mix(0x5907 ^ u64::from(number));
    let angle = (r % 3600) as f32 / 3600.0 * std::f32::consts::TAU;
    let dist = 5.0 + ((r >> 16) % 1000) as f32 / 100.0;
    Vec3::new(
        town.anchor.x + angle.cos() * dist,
        town.anchor.y,
        town.anchor.z + angle.sin() * dist,
    )
}

/// The town bots' settings beside the hunters' ([`super::HostConfig::town`]; all empty: no town bots).
#[derive(Clone, Debug, Default)]
pub struct TownBots {
    /// `bots.town_idlers`.
    pub idlers: u32,
    /// `bots.town_buffers`.
    pub buffers: u32,
    /// `bots.town_shops`.
    pub shops: u32,
    /// The server's penya rate (`rates.penya`; 0 counts as 1): the shop prices follow it ([`super::market::rate_scale`]).
    pub penya_rate: f32,
    /// The pre-v8 stall price cap applies (`gameplay.game_version` below 8): at most 1000 x the NPC price.
    pub price_cap: bool,
    /// The buff sellers go round the towns ([`buffer_town`]); off (the tests): each stays in the town it was dealt.
    pub wander: bool,
    /// The towns (`flyff_server::playerbots::towns`); empty: the town bots stay where they log in.
    pub towns: Vec<Town>,
}

/// The ground's height at `(x, z)` in `world` as the towns know it: a layout spot within 1 m, else the lodestar of the nearest town
/// (`None`: no town in that world).
pub fn height_near(towns: &[Town], world: u32, x: f32, z: f32) -> Option<f32> {
    let spot = towns
        .iter()
        .filter(|t| t.world == world)
        .flat_map(|t| t.layout.idle.iter().chain(&t.layout.stalls))
        .find(|p| (p.x - x).hypot(p.z - z) <= 1.0);
    if let Some(p) = spot {
        return Some(p.y);
    }
    towns
        .iter()
        .filter(|t| t.world == world)
        .min_by(|a, b| {
            let d = |t: &Town| (t.anchor.x - x).hypot(t.anchor.z - z);
            d(a).total_cmp(&d(b))
        })
        .map(|t| t.anchor.y)
}

/// A town bot's life once it stands in its town: for now it stands there and plays its frames until it is gated out (step 1 of
/// `notes/playerbots-town.md`; the idlers' and buff sellers' behaviour comes in steps 5 and 6).
pub async fn live(b: &mut Bot, stop: &AtomicBool) -> Result<(), BotError> {
    while !stop.load(Ordering::Relaxed) {
        b.run_frames(30).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn towns() -> Vec<Town> {
        vec![
            Town::of("flaris", 1, Vec3::new(6968.0, 100.0, 3328.0)),
            Town::of("saintmorning", 1, Vec3::new(8470.0, 100.0, 3635.0)),
            Town::of("darkon", 1, Vec3::new(3808.0, 59.0, 4455.0)),
            Town::of("dokdo", 1, Vec3::new(6231.0, 59.0, 6527.0)),
        ]
    }

    #[test]
    fn slots_map_to_accounts_by_role() {
        let r = Roster {
            hunters: 3,
            idlers: 2,
            buffers: 2,
            shops: 0,
        };
        assert_eq!(r.len(), 7);
        assert_eq!(
            r.accounts("pbot"),
            [
                "pbot0000", "pbot0001", "pbot0002", "pbot6000", "pbot6001", "pbot7000", "pbot7001"
            ]
        );
        assert_eq!(r.role(2), Role::Hunter);
        assert_eq!((r.role(3), r.rank(3)), (Role::Idler, 0));
        assert_eq!((r.role(6), r.rank(6)), (Role::Buffer, 1));
        // the hunters keep their accounts whatever the town counts are
        assert_eq!(Roster::hunters(3).accounts("pbot"), r.accounts("pbot")[..3]);
    }

    #[test]
    fn buff_sellers_go_round_the_towns_a_third_in_each() {
        let r = Roster {
            hunters: 0,
            idlers: 0,
            buffers: 30,
            shops: 0,
        };
        let t = towns();
        let lived = 3;
        for now in [
            1_765_000_000u64,
            1_765_000_000 + 7 * 60,
            1_765_000_000 + 3 * 3600,
        ] {
            let mut counts = [0u32; 3];
            for slot in 0..30 {
                let k = buffer_town(&r, &t, slot, now).unwrap();
                assert!(k < lived, "dokdo has no weight");
                counts[k] += 1;
            }
            assert!(
                counts.iter().all(|c| (5..=15).contains(c)),
                "{counts:?} at {now}"
            );
        }
        // each seller moves on after its stay, to the next town, and comes round again
        let at = |slot: u32, now: u64| buffer_town(&r, &t, slot, now).unwrap();
        for slot in 0..30 {
            let towns_seen: std::collections::BTreeSet<usize> = (0..6)
                .map(|k| at(slot, 1_765_000_000 + k * WANDER_S))
                .collect();
            assert_eq!(towns_seen.len(), 3, "slot {slot}");
        }
        // they do not all move at once
        let moved = (0..30)
            .filter(|s| at(*s, 1_765_000_000) != at(*s, 1_765_000_000 + 60))
            .count();
        assert!(moved <= 5, "{moved} moved within a minute");
        assert!(buffer_town(&r, &t, 0, 0).is_some());
        assert_eq!(buffer_town(&Roster::hunters(3), &t, 0, 0), None);
    }

    #[test]
    fn buff_sellers_are_assists_from_45_to_105() {
        let r = Roster {
            hunters: 0,
            idlers: 0,
            buffers: 7,
            shops: 0,
        };
        let t = towns();
        let levels: Vec<u32> = (0..7).map(|s| level_of(&r, &t, s)).collect();
        assert_eq!(levels, [45, 55, 65, 75, 85, 95, 105]);
        let classes: Vec<Archetype> = (0..7).filter_map(|s| r.fixed_archetype(s)).collect();
        assert_eq!(classes.len(), 7);
        assert_eq!(
            classes
                .iter()
                .filter(|a| **a == Archetype::Ringmaster)
                .count(),
            2
        );
        // by turns over the three towns, never Dokdo
        let homes: Vec<usize> = (0..7).filter_map(|s| town_of(&r, &t, s)).collect();
        assert_eq!(homes, [0, 1, 2, 0, 1, 2, 0]);
    }

    #[test]
    fn idlers_follow_the_town_weights_and_levels() {
        let r = Roster {
            hunters: 10,
            idlers: 22,
            buffers: 0,
            shops: 0,
        };
        let t = towns();
        let mut per = [0u32; 4];
        for s in 10..32 {
            let k = town_of(&r, &t, s).unwrap();
            per[k] += 1;
            let l = level_of(&r, &t, s);
            assert!((t[k].levels.0..=t[k].levels.1).contains(&l), "{l} in {k}");
        }
        assert_eq!(per, [12, 6, 4, 0]);
        assert_eq!(town_of(&r, &t, 0), None);
        assert_eq!(r.fixed_archetype(12), None);
    }

    #[test]
    fn spots_ring_the_lodestar() {
        let t = &towns()[0];
        for n in 6000..6050 {
            let p = spot_in(t, n);
            let d = (p.x - t.anchor.x).hypot(p.z - t.anchor.z);
            assert!((5.0..=15.0).contains(&d), "{d}");
            assert_eq!(p.y, t.anchor.y);
        }
        assert_ne!(spot_in(t, 6000), spot_in(t, 6001));
    }
}
