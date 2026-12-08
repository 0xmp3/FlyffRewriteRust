//! Activity gating (`Documents/Flyff/notes/playerbots-scale.md`, the user's "coarse bots OK" of 2026-12-07): a bot is online only
//! while a real player is near it. Out of sight it is logged out and costs nothing; at its next login it catches up the EXP of the
//! time it was away ([`catch_up_progress`]). AzerothCore keeps such bots logged in and throttles them; logging them out is cheaper still,
//! and the login, play and save paths stay the ones every bot already uses.
//!
//! The director ([`super::run`]) asks the server where everyone is ([`Watch`]: every online character, bots included, so one call
//! gives the real players and the online bots' places), keeps each bot's last place, and sets each bot's [`Gate`]:
//! - online when a real player is within [`Gating::radius`] of its last place, in the same world, or when its place is unknown (a
//!   bot never seen logs in once to learn it);
//! - logged out after [`Gating::logout_after`] with no real player within 1.5 x the radius (the wider ring keeps a bot at the edge
//!   from flickering).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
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
    /// Its height (the GM's `/bot summon` puts the bot there).
    pub y: f32,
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

/// How far a home may lie from the bot's level beyond the first ring: grounds one, two, three levels away
/// (`notes/playerbots-scale.md`, "Plan for session 41", step 3).
pub const HOME_RINGS: u32 = 3;

/// A home for a bot of `level` (number `index`): a hunting ground with room ([`GroundUse::load`] below its
/// [`Ground::capacity`]: the bots hunting there, those living there out of sight, the players). First the grounds within one
/// level (else those of the nearest level that has any), then one, two levels further out ([`HOME_RINGS`] in all); within a ring
/// the one with the most room, the bot's index breaking ties, so the bots fill the grounds evenly. `None` when no ground of those
/// levels has room (the bot stays out of sight; the director tries again) or without grounds. The caller claims the home
/// ([`GroundUse::claim`]).
///
/// The user's thinner grounds (2026-12-07, `decisions.md`): about ten bots a ground instead of every bot of a level on the same
/// few (a player at the busiest level-60 home woke 555 bots, session 40).
///
/// [`GroundUse::load`]: super::hunting::GroundUse::load
/// [`GroundUse::claim`]: super::hunting::GroundUse::claim
/// [`Ground::capacity`]: super::hunting::Ground::capacity
pub fn home_for(
    table: &super::hunting::HuntingTable,
    crowd: &super::hunting::GroundUse,
    level: u32,
    index: u32,
) -> Option<usize> {
    // Madrigal only: the brain knows its continents and wings, and a bot homed in another world (v6: world 2's Criminal Glaphans)
    // revived in Flaris and stayed outlevelled there (the level sweep, session 41); dungeon grounds are a later step
    let madrigal = |g: &&super::hunting::Ground| g.world == super::hunting::MADRIGAL;
    let grounds = &table.grounds;
    let nearest = grounds
        .iter()
        .filter(madrigal)
        .map(|g| g.level.abs_diff(level))
        .min()?;
    let first = nearest.max(1);
    (first..first + HOME_RINGS).find_map(|reach| {
        grounds
            .iter()
            .enumerate()
            .filter(|(_, g)| {
                g.world == super::hunting::MADRIGAL && g.level.abs_diff(level) <= reach
            })
            .filter_map(|(i, g)| {
                let room = g.capacity.saturating_sub(crowd.load(i));
                (room > 0).then_some((i, room))
            })
            .max_by_key(|(i, room)| {
                (
                    *room,
                    super::names::mix(0x40AE ^ u64::from(index) ^ ((*i as u64) << 32)),
                )
            })
            .map(|(i, _)| i)
    })
}

/// The middle of ground `i`, as a place.
pub fn spot_of(table: &super::hunting::HuntingTable, i: usize) -> Option<Spot> {
    let g = table.grounds.get(i)?;
    let c = g.area.centre();
    Some(Spot {
        world: g.world,
        x: c.x,
        z: c.z,
    })
}

/// Ground `i` still fits a bot of `level`: it lies in the widest ring [`home_for`] looks in.
pub fn home_fits(table: &super::hunting::HuntingTable, i: usize, level: u32) -> bool {
    let Some(nearest) = table
        .grounds
        .iter()
        .filter(|g| g.world == super::hunting::MADRIGAL)
        .map(|g| g.level.abs_diff(level))
        .min()
    else {
        return false;
    };
    table
        .grounds
        .get(i)
        .is_some_and(|g| g.level.abs_diff(level) < nearest.max(1) + HOME_RINGS)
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
    /// Its place is a home given by [`home_for`], not seen: at its next login the host puts it there (a new character stands in
    /// the start town, and the director would log it out again before it walked to the player).
    pub home_pending: AtomicBool,
    /// No ground of its level has room ([`home_for`]): it stays out of sight, with no place, until the director finds it one.
    pub homeless: AtomicBool,
    /// In the world now (logged in and past its setup).
    pub online: AtomicBool,
    /// Its level as last known (stored, seen at its last session, or the level its home was given for).
    pub level: AtomicU32,
    /// Its EXP within the level at its last logout (this run only; the catch-up's start).
    pub exp: AtomicI64,
    /// The hunting ground it hunts on (index in the table; `None`: none, or following a party): while it has one, that ground is
    /// its place, not the town it stands in on a shop trip (the user's test of 2026-12-07: bots logged out at the general store
    /// all woke there when the player came to Flaris).
    pub ground: Mutex<Option<usize>>,
    /// It follows a party's leader: its place is where it stands.
    pub following: AtomicBool,
    /// Its home level ([`super::band`]; 0: not known yet).
    pub home_level: AtomicU32,
    /// The EXP ceiling the server has for it this session (0: none).
    pub ceiling: AtomicU32,
    /// The leader of the party it is in (0: none).
    pub party_leader: AtomicU32,
    /// Whispers put in by the host (the GM's `/bot <name> <words>`, [`super::desk`]): the bot hears them as if the GM had
    /// whispered them ([`crate::bot::Bot::set_inbox`]).
    pub inbox: crate::bot::chat::Inbox,
    /// A GM's `/bot summon`: the bot comes to the GM and waits there ([`Summon`]).
    pub summon: Mutex<Option<Summon>>,
    /// Ends the bot's walk or fight at once (set with a summon; the brain clears it).
    pub poke: std::sync::Arc<AtomicBool>,
    /// What it remembers of the players it met ([`super::friends`]).
    pub memory: Mutex<super::friends::Book>,
    /// It keeps play times (`bots.friend_presence = "schedule"`; [`super::friends::playing`]).
    pub play_times: AtomicBool,
    /// Logged off until then (Unix seconds; 0: not): a friend that left a party at the end of its play time stays away until its
    /// next session, even near a player.
    pub off_until: std::sync::atomic::AtomicU64,
    /// Online for a friend of an online player, wherever it is ([`super::friends::MAX_FRIENDS_AWAY`]).
    pub for_friend: AtomicBool,
    /// When its current session began (Unix seconds; 0: offline): a friend leaves at the end of its play time only after a full
    /// session of its own ([`super::friends::leaves_now`]).
    pub online_since: std::sync::atomic::AtomicU64,
    /// A shop bot's last restock (Unix seconds; 0: never; [`super::stall`]).
    pub restocked: std::sync::atomic::AtomicU64,
    /// Its logins since the host started (a town cycler's first visit starts at a stage of its own, [`super::idle::first_stage`]).
    pub visits: std::sync::atomic::AtomicU64,
}

/// How long a summoned bot waits by the GM ([`Gate::summon`]) unless it joins a party: 10 minutes.
pub const SUMMON_HOLD: Duration = Duration::from_secs(600);

/// A GM's `/bot summon` ([`super::desk`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Summon {
    /// The GM's world.
    pub world: u32,
    /// The GM's position.
    pub pos: [f32; 3],
    /// The GM's character name (the bot whispers "here").
    pub gm_name: String,
    /// When the bot stood there (`None`: on its way).
    pub placed: Option<Instant>,
}

impl Summon {
    /// The place as a [`Spot`].
    pub fn spot(&self) -> Spot {
        Spot {
            world: self.world,
            x: self.pos[0],
            z: self.pos[2],
        }
    }

    /// Still waiting (or on its way).
    pub fn holds(&self) -> bool {
        self.placed.is_none_or(|t| t.elapsed() < SUMMON_HOLD)
    }
}

impl Gate {
    /// Its last place.
    pub fn spot(&self) -> Option<Spot> {
        self.spot.lock().ok().and_then(|s| *s)
    }

    /// The GM's summon in force (on its way, or waiting).
    pub fn summoned(&self) -> Option<Summon> {
        self.summon
            .lock()
            .ok()
            .and_then(|s| s.clone())
            .filter(Summon::holds)
    }

    /// It is logged off until its next play session ([`Gate::off_until`]).
    pub fn off(&self, now_s: u64) -> bool {
        self.off_until.load(Ordering::Relaxed) > now_s
    }

    /// The best-liked friend of `players` (online real players' character ids) it remembers: its affinity.
    pub fn friend_among(&self, players: &std::collections::BTreeSet<u32>) -> Option<f32> {
        let book = self.memory.lock().ok()?;
        book.iter()
            .filter(|(id, m)| m.friend && players.contains(id))
            .map(|(_, m)| m.affinity())
            .reduce(f32::max)
    }

    /// Ends a summon (its time is up, or the bot joined a party).
    pub fn end_summon(&self) {
        if let Ok(mut s) = self.summon.lock() {
            *s = None;
        }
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

    /// The ground it hunts on.
    pub fn ground(&self) -> Option<usize> {
        self.ground.lock().ok().and_then(|g| *g)
    }

    /// Sets the ground it hunts on.
    pub fn set_ground(&self, i: Option<usize>) {
        if let Ok(mut g) = self.ground.lock() {
            *g = i;
        }
    }

    /// Forgets its place: no ground has room for it ([`Self::homeless`]).
    pub fn clear_spot(&self) {
        if let Ok(mut g) = self.spot.lock() {
            *g = None;
        }
    }

    /// The time it is away so far, without taking it (`None`: not away in this run).
    pub fn away(&self) -> Option<Duration> {
        self.away_since
            .lock()
            .ok()
            .and_then(|a| *a)
            .map(|t| t.elapsed())
    }

    /// The director's step for this bot; returns `true` when it was just gated out.
    pub fn update(&self, g: &Gating, players: &[Spot], now: Instant) -> bool {
        let was = self.want.load(Ordering::Relaxed);
        let last = self.last_near.lock().ok().and_then(|l| *l);
        let (want, last) = if self.off(super::friends::now_s()) {
            (false, last)
        } else if self.homeless.load(Ordering::Relaxed) {
            (self.for_friend.load(Ordering::Relaxed), last)
        } else {
            let (near, last) = decide(g, self.spot(), players, was, last, now);
            (near || self.for_friend.load(Ordering::Relaxed), last)
        };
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

/// A level and the EXP within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// The level.
    pub level: u32,
    /// The EXP within the level.
    pub exp: i64,
}

/// Where a bot at `from` gets to in `away` (at most [`CATCH_UP_MAX`]): level by level, each at the table's EXP an hour of that level
/// ([`HostConfig::catch_up`]) times `exp_rate`, `exp_next[level]` the EXP from `level` to the next (`GetMaxExp1`; a level beyond
/// it is the last). No job caps: the host changes the job on the way ([`super::catch_up`]). `cap`: the level band's ceiling
/// ([`super::band`]): the catch-up ends on reaching it, as the game's EXP does. Returns the end and the EXP gained.
///
/// [`HostConfig::catch_up`]: super::HostConfig::catch_up
pub fn catch_up_progress(
    table: &[u64],
    exp_next: &[i64],
    exp_rate: f32,
    from: Progress,
    away: Duration,
    cap: Option<u32>,
) -> (Progress, i64) {
    let mut at = from;
    let mut gained = 0i64;
    let mut hours = away.min(CATCH_UP_MAX).as_secs_f64() / 3600.0;
    while hours > 0.0 && cap.is_none_or(|c| at.level < c) {
        let per_hour = table.get(at.level as usize).copied().unwrap_or(0) as f64
            * f64::from(exp_rate.max(0.0));
        if per_hour <= 0.0 {
            break;
        }
        let Some(need) = exp_next
            .get(at.level as usize)
            .filter(|n| **n > 0 && **n < i64::MAX)
            .map(|n| (*n - at.exp).max(0) as f64)
        else {
            // no next level known (the last level, or no table): the rest within this level, as the game's grant adds it
            let add = (per_hour * hours) as i64;
            gained += add;
            at.exp += add;
            break;
        };
        if need <= per_hour * hours {
            hours -= need / per_hour;
            gained += need as i64;
            at = Progress {
                level: at.level + 1,
                exp: 0,
            };
        } else {
            let add = (per_hour * hours) as i64;
            gained += add;
            at.exp += add;
            hours = 0.0;
        }
    }
    (at, gained)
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

    fn ground(x: f32, level: u32, capacity: u32) -> crate::playerbots::hunting::Ground {
        crate::playerbots::hunting::Ground {
            world: 1,
            area: crate::playerbots::hunting::Area([x, 0.0, x + 10.0, 10.0]),
            prop: 1,
            name: format!("g{x}"),
            level,
            count: 8,
            aggressive: false,
            region: 0,
            supply: 6.0 * capacity as f32,
            capacity,
            drop: None,
            drop_count: 0,
        }
    }

    #[test]
    fn homes_fill_the_grounds_up_to_their_capacity_then_the_next_levels() {
        use crate::playerbots::hunting::{GroundUse, HuntingTable};
        let table = HuntingTable {
            grounds: vec![
                ground(0.0, 59, 3),
                ground(100.0, 60, 10),
                ground(200.0, 61, 3),
                ground(300.0, 62, 4),
                ground(400.0, 64, 5),
                ground(500.0, 20, 50),
            ],
            ..HuntingTable::default()
        };
        let crowd = GroundUse::default();
        let mut homes = std::collections::BTreeMap::<usize, u32>::new();
        let mut none = 0;
        for i in 0..40 {
            match home_for(&table, &crowd, 60, i) {
                Some(h) => {
                    crowd.claim(h);
                    *homes.entry(h).or_default() += 1;
                }
                None => none += 1,
            }
        }
        // within one level first (16 places), then two (62: 4), then three (none at 63; 64 is four away: never)
        assert_eq!(homes.get(&0), Some(&3), "{homes:?}");
        assert_eq!(homes.get(&1), Some(&10), "{homes:?}");
        assert_eq!(homes.get(&2), Some(&3), "{homes:?}");
        assert_eq!(homes.get(&3), Some(&4), "{homes:?}");
        assert_eq!(homes.get(&4), None, "{homes:?}");
        assert_eq!(none, 20);
        // the big ground fills evenly with the others, not first: after 6 homes each ground of the first ring has some
        let crowd = GroundUse::default();
        for i in 0..6 {
            crowd.claim(home_for(&table, &crowd, 60, i).unwrap());
        }
        assert!(crowd.load(0) + crowd.load(2) <= 1 && crowd.load(1) >= 5);
        // what is out there counts (bots out of sight, players): the last place of the first ring, then the next ring
        let crowd = GroundUse::default();
        crowd.set_outside(std::collections::HashMap::from([(0, 3), (1, 9), (2, 3)]));
        assert_eq!(home_for(&table, &crowd, 60, 0), Some(1));
        crowd.claim(1);
        assert_eq!(home_for(&table, &crowd, 60, 0), Some(3));
        // a level with no grounds near takes the nearest level that has some
        assert_eq!(home_for(&table, &GroundUse::default(), 25, 0), Some(5));
        assert!(home_for(&HuntingTable::default(), &GroundUse::default(), 60, 0).is_none());
        // fits: within the rings of its level
        assert!(home_fits(&table, 3, 60) && !home_fits(&table, 4, 60) && home_fits(&table, 4, 63));
    }

    #[test]
    fn catch_up_climbs_the_levels_and_stops_at_the_cap() {
        let table = vec![0, 3600, 7200, 7200];
        let next = vec![0, 1000, 10_000];
        let at = |level, exp| Progress { level, exp };
        // an hour at level 1 (3,600 an hour): 1,000 to level 2, then 2,600 / 3,600 of an hour at 7,200 an hour
        let (to, gained) = catch_up_progress(
            &table,
            &next,
            1.0,
            at(1, 0),
            Duration::from_secs(3600),
            None,
        );
        assert_eq!(to.level, 2);
        assert!((5199..=5201).contains(&to.exp), "{to:?}");
        assert_eq!(gained, 1000 + to.exp);
        // the EXP already in the level counts
        let (to, _) = catch_up_progress(
            &table,
            &next,
            1.0,
            at(1, 900),
            Duration::from_secs(100),
            None,
        );
        assert_eq!(to.level, 2);
        // the rate
        let (to, gained) = catch_up_progress(
            &table,
            &next,
            10.0,
            at(2, 0),
            Duration::from_secs(360),
            None,
        );
        assert_eq!((to.level, gained), (2, 7200));
        // past the last level of the table: the rest stays in that level
        let (to, gained) = catch_up_progress(
            &table,
            &next,
            10.0,
            at(2, 0),
            Duration::from_secs(600),
            None,
        );
        assert!(
            to.level == 3 && (11_999..=12_000).contains(&gained),
            "{to:?} {gained}"
        );
        // the cap: at most two hours
        let (_, a) = catch_up_progress(
            &table,
            &[],
            1.0,
            at(1, 0),
            Duration::from_secs(2 * 3600),
            None,
        );
        let (_, b) = catch_up_progress(
            &table,
            &[],
            1.0,
            at(1, 0),
            Duration::from_secs(24 * 3600),
            None,
        );
        assert_eq!((a, b), (7200, 7200));
        // no EXP table: one sum within the level; a level without a rate: nothing
        let (to, _) =
            catch_up_progress(&table, &[], 1.0, at(1, 0), Duration::from_secs(1800), None);
        assert_eq!(to, at(1, 1800));
        assert_eq!(
            catch_up_progress(
                &table,
                &next,
                1.0,
                at(99, 0),
                Duration::from_secs(3600),
                None
            )
            .1,
            0
        );
        // the level band's ceiling: the hour that took it to level 2 and on stops on reaching 2 (EXP stops there in the game)
        let (to, gained) = catch_up_progress(
            &table,
            &next,
            1.0,
            at(1, 0),
            Duration::from_secs(3600),
            Some(2),
        );
        assert_eq!((to, gained), (at(2, 0), 1000));
        // a bot at its ceiling gains nothing
        assert_eq!(
            catch_up_progress(
                &table,
                &next,
                1.0,
                at(2, 0),
                Duration::from_secs(3600),
                Some(2)
            )
            .1,
            0
        );
    }
}
