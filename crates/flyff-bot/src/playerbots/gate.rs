//! Activity gating (`Documents/Flyff/notes/playerbots-scale.md`, the user's "coarse bots OK" of 2026-12-07): a bot is online only
//! while a real player is near it. Out of sight it is logged out and costs nothing; at its next login it catches up the EXP of the
//! time it was away ([`catch_up_exp`]). AzerothCore keeps such bots logged in and throttles them; logging them out is cheaper still,
//! and the login, play and save paths stay the ones every bot already uses.
//!
//! The director ([`super::run`]) asks the server where everyone is ([`Watch`]: every online character, bots included, so one call
//! gives the real players and the online bots' places), keeps each bot's last place, and sets each bot's [`Gate`]:
//! - online when a real player is within [`Gating::radius`] of its last place, in the same world, or when its place is unknown (a
//!   bot never seen logs in once to learn it);
//! - logged out after [`Gating::logout_after`] with no real player within 1.5 x the radius (the wider ring keeps a bot at the edge
//!   from flickering).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// A place: the world and the ground position.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Spot {
    /// The world id.
    pub world: u32,
    /// East.
    pub x: f32,
    /// South.
    pub z: f32,
}

impl Spot {
    /// The ground distance to `o` (`None` in another world).
    pub fn dist(&self, o: &Spot) -> Option<f32> {
        (self.world == o.world).then(|| ((self.x - o.x).powi(2) + (self.z - o.z).powi(2)).sqrt())
    }
}

/// One online character as the server reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// The character id.
    pub character: u32,
    /// Where it is.
    pub spot: Spot,
}

/// Where everyone online is (the server's `ListOnline`, in `flyff_server::cli`).
pub type WatchFn =
    dyn Fn() -> futures_util::future::BoxFuture<'static, Vec<Seen>> + Send + Sync + 'static;

/// [`WatchFn`] for the host's config.
#[derive(Clone)]
pub struct Watch(pub std::sync::Arc<WatchFn>);

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watch")
    }
}

/// `bots.active_radius` and `bots.logout_after_s`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gating {
    /// Metres; 0: every bot always online (no gating).
    pub radius: f32,
    /// How long a bot stays with nobody within 1.5 x `radius`.
    pub logout_after: Duration,
}

impl Gating {
    /// Gating is on.
    pub fn on(&self) -> bool {
        self.radius > 0.0
    }
}

/// The director's decision for one bot: whether it should be online, and when a real player was last within the outer ring.
/// `spot` is its last place (`None`: never seen), `players` the real players' places, `was` the decision so far.
pub fn decide(
    g: &Gating,
    spot: Option<Spot>,
    players: &[Spot],
    was: bool,
    last_near: Option<Instant>,
    now: Instant,
) -> (bool, Option<Instant>) {
    let Some(spot) = spot else {
        return (true, Some(now));
    };
    let within = |r: f32| players.iter().any(|p| spot.dist(p).is_some_and(|d| d <= r));
    let last_near = if within(g.radius * 1.5) {
        Some(now)
    } else {
        last_near
    };
    if within(g.radius) {
        return (true, last_near);
    }
    let fresh = last_near.is_some_and(|t| now.saturating_duration_since(t) < g.logout_after);
    (was && fresh, last_near)
}

/// A home for a bot that was never seen (a new world, or after `bots.reset`): a hunting ground for its start `level`, so that it
/// needs no login to learn its place (session 40: 600 bots after a reset all logged in at once and lagged the server). The grounds
/// within one level of it (else those of the nearest level that has any), picked by a draw from the bot's index weighted by the
/// ground's monster count, so the bots spread like the crowd logic spreads them. `None` without grounds (an empty table).
pub fn home_spot(table: &super::hunting::HuntingTable, level: u32, index: u32) -> Option<Spot> {
    let grounds = &table.grounds;
    let nearest = grounds.iter().map(|g| g.level.abs_diff(level)).min()?;
    let reach = nearest.max(1);
    let near: Vec<&super::hunting::Ground> = grounds
        .iter()
        .filter(|g| g.level.abs_diff(level) <= reach)
        .collect();
    let total: u64 = near.iter().map(|g| u64::from(g.count.max(1))).sum();
    let mut draw = super::names::mix(0x40AE ^ u64::from(index)) % total.max(1);
    for g in near {
        let w = u64::from(g.count.max(1));
        if draw < w {
            let c = g.area.centre();
            return Some(Spot {
                world: g.world,
                x: c.x,
                z: c.z,
            });
        }
        draw -= w;
    }
    None
}

/// One bot's switch, shared by the director and the bot's task.
#[derive(Debug, Default)]
pub struct Gate {
    /// The director wants it online.
    pub want: AtomicBool,
    /// Its session should end (gated out, or the host stops): the brain's stop flag.
    pub stop: AtomicBool,
    /// Its character id (0: not known yet).
    pub character: AtomicU32,
    /// Its last place.
    pub spot: Mutex<Option<Spot>>,
    /// When a real player was last within the outer ring.
    pub last_near: Mutex<Option<Instant>>,
    /// Since when it is gated out in this run (`None` at start: the time the server was down does not count).
    pub away_since: Mutex<Option<Instant>>,
    /// Its place is a home given by [`home_spot`], not seen: at its first login the host puts it there (a new character stands in
    /// the start town, and the director would log it out again before it walked to the player).
    pub home_pending: AtomicBool,
}

impl Gate {
    /// Its last place.
    pub fn spot(&self) -> Option<Spot> {
        self.spot.lock().ok().and_then(|s| *s)
    }

    /// Sets its last place.
    pub fn set_spot(&self, s: Spot) {
        if let Ok(mut g) = self.spot.lock() {
            *g = Some(s);
        }
    }

    /// The time it was away, once (the catch-up takes it).
    pub fn take_away(&self) -> Option<Duration> {
        self.away_since
            .lock()
            .ok()
            .and_then(|mut a| a.take())
            .map(|t| t.elapsed())
    }

    /// It was just gated out.
    pub fn mark_away(&self) {
        if let Ok(mut a) = self.away_since.lock() {
            *a = Some(Instant::now());
        }
    }

    /// The director's step for this bot; returns `true` when it was just gated out.
    pub fn update(&self, g: &Gating, players: &[Spot], now: Instant) -> bool {
        let was = self.want.load(Ordering::Relaxed);
        let last = self.last_near.lock().ok().and_then(|l| *l);
        let (want, last) = decide(g, self.spot(), players, was, last, now);
        if let Ok(mut l) = self.last_near.lock() {
            *l = last;
        }
        self.want.store(want, Ordering::Relaxed);
        if was && !want {
            self.stop.store(true, Ordering::Relaxed);
            return true;
        }
        false
    }
}

/// The longest time a catch-up counts (a bot away for a day is not handed a day of EXP at once; it catches up again next time).
pub const CATCH_UP_MAX: Duration = Duration::from_secs(2 * 3600);

/// The EXP a bot of `level` earned while away for `away`: the table's hour at its level ([`HostConfig::catch_up`]) times the
/// server's EXP rate, for at most [`CATCH_UP_MAX`].
///
/// [`HostConfig::catch_up`]: super::HostConfig::catch_up
pub fn catch_up_exp(table: &[u64], exp_rate: f32, level: u32, away: Duration) -> i64 {
    let hour = table.get(level as usize).copied().unwrap_or(0) as f64;
    let hours = away.min(CATCH_UP_MAX).as_secs_f64() / 3600.0;
    (hour * f64::from(exp_rate.max(0.0)) * hours) as i64
}

/// Spaces the logins: a player arriving at a crowded ground would otherwise log dozens of bots in at the same moment.
#[derive(Debug)]
pub struct Pacer {
    next: tokio::sync::Mutex<tokio::time::Instant>,
    every: Duration,
}

impl Pacer {
    /// One login every `every`.
    pub fn new(every: Duration) -> Pacer {
        Pacer {
            next: tokio::sync::Mutex::new(tokio::time::Instant::now()),
            every,
        }
    }

    /// Waits for this bot's turn.
    pub async fn turn(&self) {
        let at = {
            let mut n = self.next.lock().await;
            let now = tokio::time::Instant::now();
            let at = (*n).max(now);
            *n = at + self.every;
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(world: u32, x: f32, z: f32) -> Spot {
        Spot { world, x, z }
    }

    #[test]
    fn near_players_wake_bots_and_far_ones_let_them_go() {
        let g = Gating {
            radius: 300.0,
            logout_after: Duration::from_secs(60),
        };
        let t0 = Instant::now();
        let bot = Some(s(1, 1000.0, 1000.0));
        // nobody near: stays off
        assert!(!decide(&g, bot, &[s(1, 5000.0, 5000.0)], false, None, t0).0);
        // a player within the radius: on
        let (on, near) = decide(&g, bot, &[s(1, 1200.0, 1000.0)], false, None, t0);
        assert!(on && near == Some(t0));
        // the player steps into the outer ring (300-450 m): stays on, and the ring counts as near
        let t1 = t0 + Duration::from_secs(30);
        let (on, near) = decide(&g, bot, &[s(1, 1400.0, 1000.0)], true, near, t1);
        assert!(on && near == Some(t1));
        // beyond the ring: on until the minute is over
        let t2 = t1 + Duration::from_secs(59);
        assert!(decide(&g, bot, &[s(1, 2000.0, 1000.0)], true, near, t2).0);
        let t3 = t1 + Duration::from_secs(61);
        assert!(!decide(&g, bot, &[s(1, 2000.0, 1000.0)], true, near, t3).0);
        // another world never counts
        assert!(!decide(&g, bot, &[s(2, 1000.0, 1000.0)], false, None, t0).0);
        // a bot never seen logs in once
        assert!(decide(&g, None, &[], false, None, t0).0);
        // the ring keeps an off bot off (only the radius wakes it)
        assert!(!decide(&g, bot, &[s(1, 1400.0, 1000.0)], false, None, t0).0);
    }

    #[test]
    fn new_bots_get_homes_spread_over_the_grounds_of_their_level() {
        use crate::playerbots::hunting::{Area, Ground, HuntingTable};
        let g = |x: f32, level: u32, count: u32| Ground {
            world: 1,
            area: Area([x, 0.0, x + 10.0, 10.0]),
            prop: 1,
            name: format!("g{x}"),
            level,
            count,
            aggressive: false,
            region: 0,
        };
        let table = HuntingTable {
            grounds: vec![
                g(0.0, 59, 10),
                g(100.0, 60, 30),
                g(200.0, 61, 10),
                g(300.0, 20, 50),
            ],
            ..HuntingTable::default()
        };
        let mut seen = std::collections::BTreeMap::new();
        for i in 0..1000 {
            let s = home_spot(&table, 60, i).unwrap();
            *seen.entry(s.x as i32).or_insert(0) += 1;
        }
        // only the grounds within one level, each used, the bigger one most
        assert!(!seen.contains_key(&305), "{seen:?}");
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert!(seen[&105] > seen[&5] && seen[&105] > seen[&205], "{seen:?}");
        // a level with no grounds near takes the nearest level that has some
        assert_eq!(home_spot(&table, 25, 0).unwrap().x, 305.0);
        assert!(home_spot(&HuntingTable::default(), 60, 0).is_none());
    }

    #[test]
    fn catch_up_scales_with_time_and_rate_and_stops_at_the_cap() {
        let table = vec![0, 3600, 7200];
        assert_eq!(
            catch_up_exp(&table, 1.0, 1, Duration::from_secs(1800)),
            1800
        );
        assert_eq!(
            catch_up_exp(&table, 10.0, 2, Duration::from_secs(3600)),
            72_000
        );
        assert_eq!(
            catch_up_exp(&table, 1.0, 1, Duration::from_secs(24 * 3600)),
            7200
        );
        assert_eq!(catch_up_exp(&table, 1.0, 99, Duration::from_secs(3600)), 0);
    }
}
