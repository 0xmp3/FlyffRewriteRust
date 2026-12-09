//! Playerbots: bots that play next to the player, on both profiles (`Documents/Flyff/notes/playerbots.md`).
//!
//! The server starts a [`Host`] when `bots.count` is above 0. Each bot is an ordinary account (`<prefix>0000`, `<prefix>0001`...) with
//! one character; the host creates both the first time and logs them in again at every start, so levels and items persist like a
//! player's. The name follows from the bot's index ([`names`]); the personality is drawn once and stored ([`store`]). The bots run on their own thread pool and reach the server
//! over loopback with the protocol of the web client: they obey every rule a player does.

pub mod band;
pub mod brain;
pub mod desk;
pub mod fashion;
pub mod friends;
pub mod gate;
pub mod gear;
pub mod hunting;
pub mod idle;
pub mod jobs;
pub mod kit;
pub mod layout;
pub mod lines;
pub mod market;
pub mod names;
pub mod obey;
pub mod party;
pub mod path;
pub mod roads;
pub mod seller;
pub mod shop;
pub mod skills;
pub mod stall;
pub mod store;
pub mod talk;
pub mod town;
pub mod travel;

use crate::bot::assets::BotShared;
use crate::bot::{Bot, BotConfig, BotErrorKind, CharSpec, LeaveMode, session};
use brain::{BrainStats, Claims, GrindEnd, HuntingMap, Status, Wits};
use hunting::{GroundUse, HuntingTable};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// What the host needs.
#[derive(Clone, Debug)]
pub struct HostConfig {
    /// The server's own address (loopback).
    pub addr: SocketAddr,
    /// The admin token (`data/admin.token`): creates the accounts.
    pub admin_token: String,
    /// How many hunters (`bots.count`; the town bots: [`HostConfig::town`]).
    pub count: u32,
    /// Account names: this prefix and four digits.
    pub account_prefix: String,
    /// The lean client sim ([`flyff_sim::client::ClientSim::set_lean`]).
    pub lean: bool,
    /// The time between two logins at start.
    pub login_every: Duration,
    /// Worker threads of the bots' runtime.
    pub threads: usize,
    /// Where which monsters live (`flyff_server::playerbots::hunting_table`); empty: the bots find grounds by what they see.
    pub table: Arc<HuntingTable>,
    /// Each bot's personality, by index ([`store::load_or_draw`]); a bot beyond the list gets the drawn one.
    pub personalities: Vec<names::Personality>,
    /// The shopkeepers (`flyff_server::playerbots::shop_table`); empty: no shop visits.
    pub shops: Arc<shop::ShopTable>,
    /// `bots.min_level`: a bot below this level is raised to it when it logs in (0: never). A testing aid ([`raise`]).
    pub min_level: u32,
    /// `bots.level_spread`: each bot's own start level, spread from 1 to this ([`spread_level`]; 0: off); the higher of it and
    /// `min_level` is the bot's [`HostConfig::start_level`].
    pub level_spread: u32,
    /// `bots.level_band`: a bot gains no EXP beyond this many levels above its home level ([`band`]; 0: no bands, the bots level
    /// freely).
    pub band: u32,
    /// `bots.kit_level`: from this level a bot is granted the gear of its level, upgraded, pierced and with an element ([`kit`];
    /// 0: never; session 44, the user's "gear by grant").
    pub kit_level: u32,
    /// `bots.fashion`: bots wear cash-shop costumes, granted ([`fashion`]; a custom addition, session 45).
    pub fashion: bool,
    /// `bots.party_chatter`: the canned party lines' rate in percent ([`lines`]; 0: off).
    pub party_chatter: u32,
    /// `bots.start_gold`: a bot with less penya at login is topped up to it (0: never; the user, 2026-12-06: "spawn with like a mill
    /// in penya, just so they can get all their gear").
    pub start_gold: u64,
    /// Activity gating (`bots.active_radius`, `bots.logout_after_s`; [`gate`]): off with a radius of 0 or without [`HostConfig::watch`].
    pub gating: gate::Gating,
    /// Where every online character is (the server's `ListOnline`); `None`: no gating.
    pub watch: Option<gate::Watch>,
    /// The catch-up's EXP an hour by level, before the EXP rate (`flyff_server::playerbots::catch_up_exp`); empty: no catch-up ([`gate::catch_up_progress`]).
    pub catch_up: Arc<Vec<u64>>,
    /// The EXP from each level to the next (index = level; `flyff_server::playerbots::exp_next`): the catch-up counts the levels
    /// a bot gains while away ([`gate::catch_up_progress`]); empty: the catch-up's EXP is added as one sum.
    pub exp_next: Arc<Vec<i64>>,
    /// The server's EXP rate (`rates.monster_exp`, 1 when unset).
    pub exp_rate: f32,
    /// Each bot's character, last place and level, by index, as stored ([`store::load_spots`]).
    pub spots: Vec<Option<store::Known>>,
    /// The store to write the places back to (`None`: not kept).
    pub store_path: Option<std::path::PathBuf>,
    /// The GMs' `/bot` lines ([`desk`]; `None`: no `/bot`).
    pub desk: Option<desk::Desk>,
    /// `bots.friend_presence` ([`friends::Presence`]).
    pub friend_presence: friends::Presence,
    /// The town bots ([`town`]): idlers and buff sellers, after the hunters.
    pub town: town::TownBots,
}

/// Bot `i`'s level in a spread over `1..=top` ("Next round" item 7, the user's bots at every level at once, as AzerothCore
/// does it): the golden-ratio sequence of the index, so any first `n` bots cover the levels evenly and the levels do not follow
/// the classes (dealt by index too, [`names::deal`]). 0 when `top` is 0.
pub fn spread_level(i: u32, top: u32) -> u32 {
    if top == 0 {
        return 0;
    }
    const PHI: f64 = 0.618_033_988_749_894_8;
    let f = (f64::from(i) * PHI + 0.5).fract();
    1 + ((f * f64::from(top)) as u32).min(top - 1)
}

impl HostConfig {
    /// The level bot `i` starts at: the higher of `min_level` and its [`spread_level`] (0: none, it levels itself); a town bot's
    /// level is its town's ([`town::level_of`]).
    pub fn start_level(&self, i: u32) -> u32 {
        if self.role(i).in_town() {
            return town::level_of(&self.roster(), &self.town.towns, i);
        }
        self.min_level.max(spread_level(i, self.level_spread))
    }

    /// Every bot by role: the hunters, then the town bots.
    pub fn roster(&self) -> town::Roster {
        town::Roster {
            hunters: self.count,
            idlers: self.town.idlers,
            buffers: self.town.buffers,
            shops: self.town.shops,
        }
    }

    /// The role of bot `i`.
    pub fn role(&self, i: u32) -> town::Role {
        self.roster().role(i)
    }

    /// The account name of bot `i`.
    pub fn account(&self, i: u32) -> String {
        self.roster().account(&self.account_prefix, i)
    }

    /// Where town bot `i` lives at first (`None`: a hunter, or no towns known).
    pub fn town_spot(&self, i: u32) -> Option<(u32, flyff_sim::num::Vec3)> {
        if let Some((t, k)) = town::stall_of(&self.roster(), &self.town.towns, i) {
            let t = self.town.towns.get(t)?;
            return Some((t.world, t.layout.stalls.get(k)?.pos()));
        }
        let t = self
            .town
            .wander
            .then(|| town::buffer_town(&self.roster(), &self.town.towns, i, friends::now_s()))
            .flatten()
            .or_else(|| town::town_of(&self.roster(), &self.town.towns, i))?;
        let t = self.town.towns.get(t)?;
        Some((t.world, town::spot_in(t, self.roster().number(i))))
    }
}

/// What all bots of the host have done.
#[derive(Default)]
pub struct HostStats {
    /// Bots in the world now.
    pub online: AtomicU64,
    /// Sessions that ended in an error (each is retried).
    pub failures: AtomicU64,
    /// The last failures' messages (at most 20; the tests print them).
    pub failure_log: std::sync::Mutex<Vec<String>>,
    /// The brains' counters.
    pub brain: BrainStats,
    /// The shared hunting map.
    pub map: HuntingMap,
    /// Which bot goes for which monster.
    pub claims: Claims,
    /// How many bots hunt on each ground of the table.
    pub crowd: GroundUse,
    /// Every bot that has had a character: by index.
    pub roster: std::sync::Mutex<BTreeMap<u32, RosterEntry>>,
    /// The one bot above the player's level in each party ([`band`], rule 2).
    pub parties: band::PartyBook,
}

/// One bot as the host last saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterEntry {
    /// The account.
    pub account: String,
    /// The character.
    pub name: String,
    /// Its level.
    pub level: u32,
    /// In the world now.
    pub online: bool,
    /// Its kind of player.
    pub kind: names::Kind,
    /// The continent it was on when it last picked a ground.
    pub region: Option<String>,
    /// Its hunting ground: the monster and its level.
    pub ground: Option<String>,
}

impl HostStats {
    fn set(&self, i: u32, f: impl FnOnce(&mut RosterEntry)) {
        if let Ok(mut r) = self.roster.lock()
            && let Some(e) = r.get_mut(&i)
        {
            f(e);
        }
    }

    /// The roster now.
    pub fn roster(&self) -> Vec<(u32, RosterEntry)> {
        self.roster
            .lock()
            .map(|r| r.iter().map(|(i, e)| (*i, e.clone())).collect())
            .unwrap_or_default()
    }
}

/// The running bots. Dropping it does not stop them; call [`Host::stop`].
pub struct Host {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Counters.
    pub stats: Arc<HostStats>,
    gates: Arc<Vec<gate::Gate>>,
}

impl Host {
    /// Starts the bots on a thread of their own.
    pub fn start(cfg: HostConfig) -> std::io::Result<Host> {
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(HostStats::default());
        let gates = Arc::new(gates_of(&cfg, &stats.crowd));
        let (stop2, stats2, gates2) = (Arc::clone(&stop), Arc::clone(&stats), Arc::clone(&gates));
        let thread = std::thread::Builder::new()
            .name("playerbots".to_owned())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(cfg.threads.max(1))
                    .thread_name("playerbot")
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        tracing::error!(target: "playerbots", "no runtime for the bots: {e}");
                        return;
                    }
                };
                rt.block_on(run(cfg, stop2, stats2, gates2));
                rt.shutdown_timeout(Duration::from_secs(5));
            })?;
        Ok(Host {
            stop,
            thread: Some(thread),
            stats,
            gates,
        })
    }

    /// Bot `i`'s last known place (activity gating; `None` before it was seen, or while no ground has room for it).
    pub fn spot(&self, i: u32) -> Option<gate::Spot> {
        self.gates.get(i as usize).and_then(gate::Gate::spot)
    }

    /// Bot `i`'s home level ([`band`]; 0 before its first login).
    pub fn home_level(&self, i: u32) -> u32 {
        self.gates
            .get(i as usize)
            .map_or(0, |g| g.home_level.load(Ordering::Relaxed))
    }

    /// Bot `i`'s summon by a GM in force ([`desk`]), as text (empty: none).
    pub fn summoned(&self, i: u32) -> String {
        self.gates
            .get(i as usize)
            .and_then(gate::Gate::summoned)
            .map(|s| format!("{s:?}"))
            .unwrap_or_default()
    }

    /// What bot `i` remembers of the players it met ([`friends`]).
    pub fn memory(&self, i: u32) -> friends::Book {
        self.gates
            .get(i as usize)
            .and_then(|g| g.memory.lock().ok().map(|m| m.clone()))
            .unwrap_or_default()
    }

    /// Bot `i` is online for a friend away from it ([`friends`]).
    pub fn for_friend(&self, i: u32) -> bool {
        self.gates
            .get(i as usize)
            .is_some_and(|g| g.for_friend.load(Ordering::Relaxed))
    }

    /// Bot `i`'s EXP ceiling as last set (0: none).
    pub fn ceiling(&self, i: u32) -> u32 {
        self.gates
            .get(i as usize)
            .map_or(0, |g| g.ceiling.load(Ordering::Relaxed))
    }

    /// Bot `i`'s character id (0 before its first login).
    pub fn character(&self, i: u32) -> u32 {
        self.gates
            .get(i as usize)
            .map_or(0, |g| g.character.load(Ordering::Relaxed))
    }

    /// The bots out of sight for want of a ground with room ([`gate::home_for`]).
    pub fn homeless(&self) -> usize {
        self.gates
            .iter()
            .filter(|g| g.homeless.load(Ordering::Relaxed))
            .count()
    }

    /// Logs every bot out and waits for the host's thread.
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Each bot's gate: its stored character, place and level; wanted online at once when gating is off. With gating, a bot never seen
/// gets a home ground of its start level with room ([`gate::home_for`]) instead of a login to learn its place, after the known bots
/// have taken their room; with no room it stays out of sight ([`gate::Gate::homeless`]).
fn gates_of(cfg: &HostConfig, crowd: &GroundUse) -> Vec<gate::Gate> {
    let gating = cfg.gating.on() && cfg.watch.is_some();
    let mut memory = cfg
        .store_path
        .as_ref()
        .map(|p| store::load_memory_of(p, &cfg.roster().accounts(&cfg.account_prefix)))
        .unwrap_or_default()
        .into_iter();
    let gates: Vec<gate::Gate> = (0..cfg.roster().len())
        .map(|i| {
            let g = gate::Gate::default();
            if let (Ok(mut m), Some(book)) = (g.memory.lock(), memory.next()) {
                *m = book;
            }
            g.play_times.store(
                cfg.friend_presence == friends::Presence::Schedule,
                Ordering::Relaxed,
            );
            if let Some(Some(k)) = cfg.spots.get(i as usize) {
                g.character.store(k.character, Ordering::Relaxed);
                g.set_spot(k.spot);
                g.level.store(k.level, Ordering::Relaxed);
                g.home_level.store(k.home, Ordering::Relaxed);
                g.restocked.store(k.restocked, Ordering::Relaxed);
                if let Some(at) = cfg.table.ground_at(k.spot.world, k.spot.x, k.spot.z) {
                    crowd.claim(at);
                }
            }
            g.want.store(!gating, Ordering::Relaxed);
            // a shop bot stands on its stall, wherever it was saved (the layout may have moved it: session 50, the user's test);
            // a town bot never seen: its town, where it is put at its first login
            if (g.spot().is_none() || cfg.role(i) == town::Role::Shop)
                && let Some((world, p)) = cfg.town_spot(i)
            {
                g.set_spot(gate::Spot {
                    world,
                    x: p.x,
                    z: p.z,
                });
                g.home_pending.store(true, Ordering::Relaxed);
            }
            g
        })
        .collect();
    if cfg.table.is_empty() {
        return gates;
    }
    for (i, g) in gates.iter().enumerate() {
        if g.spot().is_some() || cfg.role(i as u32).in_town() {
            continue;
        }
        let level = cfg.start_level(i as u32).max(1);
        if gating {
            rehome(&cfg.table, crowd, g, i as u32, level);
        } else if cfg.level_spread > 0
            && let Some(h) = gate::home_for(&cfg.table, crowd, level, i as u32)
            && let Some(home) = gate::spot_of(&cfg.table, h)
        {
            // all online, but spread: a level-90 bot starts on a ground of its level, not on a trip from Flaris
            crowd.claim(h);
            g.set_spot(home);
            g.level.store(level, Ordering::Relaxed);
            g.home_pending.store(true, Ordering::Relaxed);
        }
    }
    gates
}

/// Gives bot `i` (out of sight) a home ground for `level` with room, and claims it; with none it becomes homeless. Returns whether
/// it has a home.
fn rehome(table: &HuntingTable, crowd: &GroundUse, g: &gate::Gate, i: u32, level: u32) -> bool {
    g.level.store(level, Ordering::Relaxed);
    match gate::home_for(table, crowd, level, i).and_then(|h| Some((h, gate::spot_of(table, h)?))) {
        Some((h, home)) => {
            crowd.claim(h);
            g.set_spot(home);
            g.home_pending.store(true, Ordering::Relaxed);
            g.homeless.store(false, Ordering::Relaxed);
            true
        }
        None => {
            g.clear_spot();
            g.home_pending.store(false, Ordering::Relaxed);
            g.homeless.store(true, Ordering::Relaxed);
            false
        }
    }
}

async fn run(
    cfg: HostConfig,
    stop: Arc<AtomicBool>,
    stats: Arc<HostStats>,
    gates: Arc<Vec<gate::Gate>>,
) {
    let shared = loop {
        match BotShared::load(cfg.addr).await {
            Ok(s) => break s,
            Err(e) => {
                tracing::warn!(target: "playerbots", "the bots wait for the server's data: {e:#}");
                tokio::time::sleep(Duration::from_secs(5)).await;
                if stop.load(Ordering::Relaxed) {
                    return;
                }
            }
        }
    };
    tracing::info!(target: "playerbots", "{} playerbots log in ({} hunters, {} town idlers, {} buff sellers in {} towns), one every {:?}; {} hunting grounds, {} boss areas known", cfg.roster().len(), cfg.count, cfg.town.idlers, cfg.town.buffers, cfg.town.towns.len(), cfg.login_every, cfg.table.grounds.len(), cfg.table.bosses.len());
    let gating = cfg.gating.on() && cfg.watch.is_some();
    if gating {
        tracing::info!(target: "playerbots", "activity gating: a bot is online only within {:.0} m of a player (bots.active_radius); {} places known", cfg.gating.radius, gates.iter().filter(|g| g.spot().is_some()).count());
    }
    let cfg = Arc::new(cfg);
    let pacer = Arc::new(gate::Pacer::new(cfg.login_every));
    let mut tasks = Vec::new();
    for i in 0..cfg.roster().len() {
        let (c, shared, stats, stop, gates, pacer) = (
            Arc::clone(&cfg),
            Arc::clone(&shared),
            Arc::clone(&stats),
            Arc::clone(&stop),
            Arc::clone(&gates),
            Arc::clone(&pacer),
        );
        tasks.push(tokio::spawn(async move {
            if let Some(g) = gates.get(i as usize) {
                life(i, &c, &shared, &stats, &stop, g, &pacer).await;
            }
        }));
    }
    if let Some(d) = cfg.desk.clone() {
        tasks.push(tokio::spawn(desk::serve(
            d,
            Arc::clone(&cfg),
            Arc::clone(&stats),
            Arc::clone(&gates),
            Arc::clone(&stop),
        )));
    }
    let mut saved = tokio::time::Instant::now();
    let mut round = 0u64;
    while !stop.load(Ordering::Relaxed) {
        if saved.elapsed() > Duration::from_secs(60) {
            save_spots(&cfg, &gates);
            saved = tokio::time::Instant::now();
        }
        if gating {
            direct(&cfg, &gates, &stats.crowd, round).await;
            round += 1;
            sleep_unless(Duration::from_secs(2), &stop).await;
        } else {
            // every bot online; a friend that logged off at the end of its play time comes back at its next session
            let now_s = friends::now_s();
            for g in gates.iter() {
                if !g.want.load(Ordering::Relaxed) && !g.off(now_s) {
                    g.want.store(true, Ordering::Relaxed);
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    for g in gates.iter() {
        g.stop.store(true, Ordering::Relaxed);
    }
    save_spots(&cfg, &gates);
    // every bot logs out at once; one that hangs does not hold the others
    let _ = tokio::time::timeout(
        Duration::from_secs(15),
        futures_util::future::join_all(tasks),
    )
    .await;
}

/// Sleeps `d`, waking early when the host stops.
async fn sleep_unless(d: Duration, stop: &AtomicBool) {
    let until = tokio::time::Instant::now() + d;
    while tokio::time::Instant::now() < until && !stop.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// A gated bot that logs in farther than this from its place is moved there first ([`session_once`]).
const PLACE_M: f32 = 100.0;

/// The homeless bots look for a home every this many rounds of the director (30 s).
const HOMELESS_EVERY: u64 = 15;

/// One round of the gating director ([`gate`]): where everyone is, the online bots' places, the room on the grounds ([`house`]),
/// each bot's switch.
async fn direct(cfg: &HostConfig, gates: &[gate::Gate], crowd: &GroundUse, round: u64) {
    let Some(watch) = &cfg.watch else { return };
    let seen = (watch.0)().await;
    let mine: BTreeMap<u32, usize> = gates
        .iter()
        .enumerate()
        .filter_map(|(i, g)| {
            let c = g.character.load(Ordering::Relaxed);
            (c != 0).then_some((c, i))
        })
        .collect();
    let mut players = Vec::new();
    for s in &seen {
        match mine.get(&s.character).and_then(|i| gates.get(*i)) {
            // a bot on its way to its home ground keeps the home as its place (it stands in the start town until it is put there)
            Some(g) if g.home_pending.load(Ordering::Relaxed) => {}
            // where a bot lives: where it stands while it follows a party; else its hunting ground, wherever its errands take
            // it (a shop trip moves it to a shopkeeper, often in another town: the user's test of 2026-12-07); before its first
            // pick the place it woke for; where it stands only when it has none
            // a GM's summon: it lives where the GM called it while the summon holds ([`desk`])
            Some(g) if g.summoned().is_some() => {
                if let Some(s) = g.summoned() {
                    g.set_spot(s.spot());
                }
            }
            // a town bot lives where it stands (a buff seller wanders between the towns)
            Some(g)
                if mine
                    .get(&s.character)
                    .is_some_and(|i| cfg.role(*i as u32).in_town()) =>
            {
                g.set_spot(s.spot);
            }
            Some(g) => {
                let ground = g.ground().and_then(|i| gate::spot_of(&cfg.table, i));
                if g.following.load(Ordering::Relaxed) || (ground.is_none() && g.spot().is_none()) {
                    g.set_spot(s.spot);
                } else if let Some(home) = ground {
                    g.set_spot(home);
                }
            }
            None => players.push(s.spot),
        }
    }
    if !cfg.table.is_empty() {
        house(
            cfg,
            gates,
            crowd,
            &players,
            round.is_multiple_of(HOMELESS_EVERY),
        );
    }
    friends_online(cfg, gates, &seen, &mine);
    wander(cfg, gates);
    let now = std::time::Instant::now();
    for g in gates {
        g.update(&cfg.gating, &players, now);
    }
}

/// Friend presence ([`friends`]): a bot that is a friend of an online real player stays online wherever it is while it is in its
/// play time (`bots.friend_presence = "always"`: whenever the player is), the best-liked first, at most
/// [`friends::MAX_FRIENDS_AWAY`]; one logged off at the end of its play time ([`gate::Gate::off_until`]) waits for its next.
fn friends_online(
    cfg: &HostConfig,
    gates: &[gate::Gate],
    seen: &[gate::Seen],
    mine: &BTreeMap<u32, usize>,
) {
    let players: std::collections::BTreeSet<u32> = seen
        .iter()
        .map(|s| s.character)
        .filter(|c| !mine.contains_key(c))
        .collect();
    let now_s = friends::now_s();
    let mut wanted: Vec<(f32, usize)> = gates
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.off(now_s))
        .filter_map(|(i, g)| {
            let affinity = g.friend_among(&players)?;
            let kind = cfg
                .personalities
                .get(i)
                .copied()
                .unwrap_or_else(|| names::personality(i as u32))
                .kind;
            let playing = cfg.friend_presence == friends::Presence::Always
                || friends::playing(i as u32, kind, now_s);
            playing.then_some((affinity, i))
        })
        .collect();
    wanted.sort_by(|a, b| b.0.total_cmp(&a.0));
    wanted.truncate(friends::MAX_FRIENDS_AWAY);
    let keep: std::collections::BTreeSet<usize> = wanted.into_iter().map(|(_, i)| i).collect();
    for (i, g) in gates.iter().enumerate() {
        g.for_friend.store(keep.contains(&i), Ordering::Relaxed);
    }
}

/// The buff sellers out of sight move on with their schedule ([`town::buffer_town`]): a gated-out seller's place becomes its
/// current town, so that it wakes there (and a player in Flaris keeps meeting the sellers whose turn Flaris is).
fn wander(cfg: &HostConfig, gates: &[gate::Gate]) {
    for (i, g) in gates.iter().enumerate() {
        let i = i as u32;
        if !cfg.town.wander || cfg.role(i) != town::Role::Buffer || g.online.load(Ordering::Relaxed)
        {
            continue;
        }
        let Some((world, p)) = cfg.town_spot(i) else {
            continue;
        };
        let to = gate::Spot {
            world,
            x: p.x,
            z: p.z,
        };
        if g.spot()
            .and_then(|s| s.dist(&to))
            .is_none_or(|d| d > PLACE_M)
        {
            g.set_spot(to);
            g.home_pending.store(true, Ordering::Relaxed);
        }
    }
}

/// The room on the grounds (the user's thinner grounds, `notes/playerbots-scale.md`, "Plan for session 41"): counts the bots
/// living on each ground out of sight and the real players there ([`hunting::PLAYER_WEIGHT`] each) for the brains' picks
/// ([`GroundUse::set_outside`]); moves the bots out of sight off a ground over its capacity (the highest numbers first; a bot
/// already waking stays), so that a player's arrival never wakes more than the ground holds; and with `homeless`, gives the homeless
/// bots a home where room has come free.
fn house(
    cfg: &HostConfig,
    gates: &[gate::Gate],
    crowd: &GroundUse,
    players: &[gate::Spot],
    homeless: bool,
) {
    let t = &cfg.table;
    let mut outside: std::collections::HashMap<usize, u32> = std::collections::HashMap::new();
    let mut residents: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, g) in gates.iter().enumerate() {
        if g.online.load(Ordering::Relaxed) || cfg.role(i as u32).in_town() {
            continue;
        }
        let Some(s) = g.spot() else { continue };
        match t.ground_at(s.world, s.x, s.z) {
            Some(at) => {
                *outside.entry(at).or_default() += 1;
                residents.entry(at).or_default().push(i);
            }
            // out of sight in a town (saved on a shop trip, before the ground was its place): a home of its level, so that it
            // wakes where it hunts and the towns stay for the players (and, later, the shop bots)
            None if !g.want.load(Ordering::Relaxed) => {
                let level = match g.level.load(Ordering::Relaxed) {
                    0 => cfg.start_level(i as u32).max(1),
                    l => l,
                };
                rehome(t, crowd, g, i as u32, level);
            }
            None => {}
        }
    }
    for p in players {
        if let Some(at) = t.ground_at(p.world, p.x, p.z) {
            *outside.entry(at).or_default() += hunting::PLAYER_WEIGHT;
        }
    }
    crowd.set_outside(outside);
    for (at, mut idx) in residents {
        let Some(ground) = t.grounds.get(at) else {
            continue;
        };
        let mut over = crowd.load(at).saturating_sub(ground.capacity);
        while over > 0 {
            let Some(i) = idx.pop() else { break };
            let Some(g) = gates.get(i) else { continue };
            if g.want.load(Ordering::Relaxed) {
                continue;
            }
            crowd.unclaim(at);
            let level = match g.level.load(Ordering::Relaxed) {
                0 => ground.level,
                l => l,
            };
            rehome(t, crowd, g, i as u32, level);
            over -= 1;
        }
    }
    if homeless {
        for (i, g) in gates.iter().enumerate() {
            if g.homeless.load(Ordering::Relaxed) && !cfg.role(i as u32).in_town() {
                let level = g.level.load(Ordering::Relaxed).max(1);
                rehome(t, crowd, g, i as u32, level);
            }
        }
    }
}

/// Writes every known place to the store (a failure only costs the places: the bots log in once to learn them again).
fn save_spots(cfg: &HostConfig, gates: &[gate::Gate]) {
    let Some(path) = &cfg.store_path else { return };
    let spots: Vec<Option<store::Known>> = gates
        .iter()
        .map(|g| {
            let c = g.character.load(Ordering::Relaxed);
            g.spot().filter(|_| c != 0).map(|spot| store::Known {
                character: c,
                spot,
                level: g.level.load(Ordering::Relaxed),
                home: g.home_level.load(Ordering::Relaxed),
                restocked: g.restocked.load(Ordering::Relaxed),
            })
        })
        .collect();
    let memory: Vec<friends::Book> = gates
        .iter()
        .map(|g| g.memory.lock().map(|m| m.clone()).unwrap_or_default())
        .collect();
    let accounts = cfg.roster().accounts(&cfg.account_prefix);
    if let Err(e) = store::save_state_of(path, &accounts, &spots, &memory) {
        tracing::warn!(target: "playerbots", "the bots' places and memories were not saved: {e}");
    }
}

/// The password of a bot's account: derived from the admin token, so it survives restarts and is not guessable from outside.
fn password_of(token: &str, account: &str) -> String {
    let h = flyff_db::password::legacy_pwhash(token, account);
    h.get(..16).unwrap_or(&h).to_owned()
}

/// One bot for the whole run: waits until the director wants it online ([`gate`]), logs in, plays until it is gated out or the host
/// stops, and after a failure logs in again (with a growing pause).
async fn life(
    i: u32,
    cfg: &HostConfig,
    shared: &Arc<BotShared>,
    stats: &HostStats,
    stop: &AtomicBool,
    g: &gate::Gate,
    pacer: &gate::Pacer,
) {
    let account = cfg.account(i);
    let password = password_of(&cfg.admin_token, &account);
    let p = cfg
        .personalities
        .get(i as usize)
        .copied()
        .unwrap_or_else(|| names::personality(i));
    let mut account_ready = false;
    let mut attempt = 0u32;
    let mut pause = Duration::from_secs(5);
    while !stop.load(Ordering::Relaxed) {
        if !g.want.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        }
        if outgrown(cfg, &stats.crowd, g, i) {
            // a new home for the level it reached while away: the director decides again from there
            g.want.store(false, Ordering::Relaxed);
            continue;
        }
        g.stop.store(false, Ordering::Relaxed);
        pacer.turn().await;
        if !account_ready {
            match session::create_account(shared, cfg.addr, &cfg.admin_token, &account, &password)
                .await
            {
                Ok(_) => account_ready = true,
                Err(e) => tracing::warn!(target: "playerbots", "{account}: no account: {e:#}"),
            }
        }
        if account_ready {
            match session_once(
                i,
                cfg,
                shared,
                stats,
                g,
                &account,
                &password,
                p,
                &mut attempt,
            )
            .await
            {
                Ok(()) => {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    // gated out: it is away from now on (its catch-up counts from here)
                    g.mark_away();
                    pause = Duration::from_secs(5);
                    continue;
                }
                Err(e) => {
                    stats.failures.fetch_add(1, Ordering::Relaxed);
                    tracing::warn!(target: "playerbots", "{account}: {e}");
                    if let Ok(mut l) = stats.failure_log.lock() {
                        if l.len() >= 20 {
                            l.remove(0);
                        }
                        l.push(format!("{account}: {e}"));
                    }
                }
            }
        }
        sleep_unless(pause, stop).await;
        pause = (pause * 2).min(Duration::from_secs(120));
    }
}

/// A bot about to wake that outgrew its home while away (its catch-up, [`gate::catch_up_progress`], takes it beyond the levels of
/// the ground it lives on): it gets a home for the new level before it appears, so that it does not log in beside the player only
/// to fly off. Returns whether it was moved (or left homeless).
fn outgrown(cfg: &HostConfig, crowd: &GroundUse, g: &gate::Gate, i: u32) -> bool {
    let level = g.level.load(Ordering::Relaxed);
    if cfg.table.is_empty()
        || level == 0
        || g.home_pending.load(Ordering::Relaxed)
        || cfg.role(i).in_town()
    {
        return false;
    }
    let Some(away) = g.away() else { return false };
    let Some(s) = g.spot() else { return false };
    let Some(at) = cfg.table.ground_at(s.world, s.x, s.z) else {
        return false;
    };
    let from = gate::Progress {
        level,
        exp: g.exp.load(Ordering::Relaxed),
    };
    let cap = band::ceiling(
        band::home_level(
            g.home_level.load(Ordering::Relaxed),
            cfg.start_level(i),
            level,
            cfg.band,
        ),
        cfg.band,
    );
    let (to, _) =
        gate::catch_up_progress(&cfg.catch_up, &cfg.exp_next, cfg.exp_rate, from, away, cap);
    if to.level <= level || gate::home_fits(&cfg.table, at, to.level) {
        return false;
    }
    crowd.unclaim(at);
    rehome(&cfg.table, crowd, g, i, to.level);
    true
}

#[allow(clippy::too_many_arguments)]
async fn session_once(
    i: u32,
    cfg: &HostConfig,
    shared: &Arc<BotShared>,
    stats: &HostStats,
    g: &gate::Gate,
    account: &str,
    password: &str,
    p: names::Personality,
    attempt: &mut u32,
) -> Result<(), crate::bot::BotError> {
    let stop = &g.stop;
    // its place as the director knew it before this login (the director may take its real place once it is in)
    let place = g.spot();
    let mut c = BotConfig::new(
        &format!("http://{}", cfg.addr),
        account,
        password,
        &names::name(cfg.roster().number(i), *attempt),
    );
    c.shared = Some(Arc::clone(shared));
    c.lean = cfg.lean;
    // a bot gated out a moment ago may still count as connected in the lobby (409, code 103): the bot cuts its own old session,
    // as a player answers the client's "cut the connection?" (one task per bot, so nothing else is ever cut)
    c.force_login = true;
    c.seed = u64::from(i) + 1;
    c.character.sex = p.sex;
    let mut b = Bot::connect(c).await?;
    loop {
        match b.ensure_character().await {
            Ok(_) => break,
            // the name is refused or taken: the next one
            Err(e) if matches!(e.kind, BotErrorKind::Lobby { .. }) && *attempt < 20 => {
                *attempt += 1;
                b.set_character(CharSpec {
                    name: names::name(cfg.roster().number(i), *attempt),
                    sex: p.sex,
                    ..CharSpec::new("")
                });
            }
            Err(e) => return Err(e),
        }
    }
    let slot = b.ensure_character().await?;
    g.character.store(slot.id_player, Ordering::Relaxed);
    b.enter_world().await?;
    // its level band ([`band`]): the home level, and the ceiling its EXP stops at (the catch-up stops there too)
    g.party_leader.store(0, Ordering::Relaxed);
    let start = cfg.start_level(i);
    let home = band::home_level(
        g.home_level.load(Ordering::Relaxed),
        start,
        b.fight().vitals.level,
        cfg.band,
    );
    g.home_level.store(home, Ordering::Relaxed);
    // a town bot does not hunt: no band, no catch-up (it keeps the level of its town role, [`town::level_of`])
    let in_town = cfg.role(i).in_town();
    let cap = if in_town {
        None
    } else {
        band::ceiling(home, cfg.band)
    };
    // the catch-up of the time it was gated out ([`gate::catch_up_progress`]); the time the server was down does not count
    if let Some(away) = g.take_away().filter(|_| !in_town) {
        let from = gate::Progress {
            level: b.fight().vitals.level,
            exp: b.fight().vitals.exp,
        };
        let (to, gained) =
            gate::catch_up_progress(&cfg.catch_up, &cfg.exp_next, cfg.exp_rate, from, away, cap);
        if gained > 0 {
            match catch_up(cfg, &mut b, slot.id_player, &slot.name, &p, to, gained).await {
                Ok(()) => stats.brain.catch_ups.fetch_add(1, Ordering::Relaxed),
                Err(e) => {
                    tracing::warn!(target: "playerbots", "{account}: no catch-up: {e:#}");
                    0
                }
            };
        }
    }
    if start > b.fight().vitals.level {
        let from = b.fight().vitals.level;
        match raise(cfg, &mut b, slot.id_player, &slot.name, &p, start).await {
            Ok(()) => {
                stats.brain.raised.fetch_add(1, Ordering::Relaxed);
                tracing::info!(target: "playerbots", "{account} ({}): raised from level {from} to {start} (bots.min_level / level_spread)", slot.name)
            }
            Err(e) => {
                stats.brain.raise_failed.fetch_add(1, Ordering::Relaxed);
                tracing::warn!(target: "playerbots", "{account}: not raised to level {start}: {e:#}")
            }
        }
    }
    g.ceiling.store(0, Ordering::Relaxed);
    if let Some(c) = cap {
        match jobs::set_exp_ceiling(cfg.addr, &cfg.admin_token, slot.id_player, c).await {
            Ok(()) => g.ceiling.store(c, Ordering::Relaxed),
            Err(e) => tracing::warn!(target: "playerbots", "{account}: no level band: {e:#}"),
        }
    }
    let gold = u64::try_from(b.items().gold()).unwrap_or(0);
    if cfg.start_gold > gold {
        match jobs::grant_gold(
            cfg.addr,
            &cfg.admin_token,
            slot.id_player,
            &slot.name,
            cfg.start_gold - gold,
        )
        .await
        {
            Ok(()) => {
                tracing::info!(target: "playerbots", "{account} ({}): penya topped up to {} (bots.start_gold)", slot.name, cfg.start_gold)
            }
            Err(e) => tracing::warn!(target: "playerbots", "{account}: no penya: {e:#}"),
        }
    }
    // a bot given a home ground ([`gate::home_for`]) starts there, and so does a gated bot whose character was saved away from its
    // place (on a shop trip in town: the user's test of 2026-12-07): dropped from high above, as the brain's teleports to grounds
    let gating = cfg.gating.on() && cfg.watch.is_some();
    let away_from_place = gating
        && place.is_some_and(|p| {
            b.pos().is_none_or(|here| {
                p.dist(&gate::Spot {
                    world: b.world().world.as_ref().map_or(0, |w| w.id),
                    x: here.x,
                    z: here.z,
                })
                .is_none_or(|d| d > PLACE_M)
            })
        });
    if (g.home_pending.load(Ordering::Relaxed) || away_from_place)
        && let Some(home) = if g.home_pending.load(Ordering::Relaxed) {
            g.spot()
        } else {
            place
        }
    {
        let access = shop::ShopAccess {
            addr: cfg.addr,
            token: cfg.admin_token.clone(),
            table: Arc::clone(&cfg.shops),
        };
        let here = b
            .pos()
            .unwrap_or(flyff_sim::num::Vec3::new(home.x, 0.0, home.z));
        // where its monsters spawn, else high above (session 43: the drop from above landed on the roof of covered grounds); a town
        // bot at the height of its town's lodestar
        let above = flyff_sim::num::Vec3::new(home.x, here.y.max(0.0) + 150.0, home.z);
        let to = match town::height_near(&cfg.town.towns, home.world, home.x, home.z) {
            Some(y) if in_town => flyff_sim::num::Vec3::new(home.x, y + 1.0, home.z),
            _ => cfg
                .table
                .ground_at(home.world, home.x, home.z)
                .and_then(|i| cfg.table.grounds.get(i))
                .map_or(above, |g| g.put_down(above)),
        };
        match shop::go(&mut b, &access, home.world, to).await {
            Ok(true) => {
                g.home_pending.store(false, Ordering::Relaxed);
                stats.brain.homes_placed.fetch_add(1, Ordering::Relaxed);
            }
            Ok(false) => {
                tracing::warn!(target: "playerbots", "{account}: not placed on its home ground")
            }
            Err(e) => return Err(e),
        }
    }
    if let Ok(mut r) = stats.roster.lock() {
        r.insert(
            i,
            RosterEntry {
                account: account.to_owned(),
                name: slot.name.clone(),
                level: b.fight().vitals.level,
                online: true,
                kind: p.kind,
                region: None,
                ground: None,
            },
        );
    }
    stats.online.fetch_add(1, Ordering::Relaxed);
    g.online.store(true, Ordering::Relaxed);
    g.online_since.store(friends::now_s(), Ordering::Relaxed);
    // it no longer lives on its home out of sight: its brain's pick counts it from now on (else the director's last count would
    // make its own home look full to it until the next round)
    if let Some(s) = g.spot()
        && let Some(at) = cfg.table.ground_at(s.world, s.x, s.z)
    {
        stats.crowd.unclaim(at);
    }
    g.level.store(b.fight().vitals.level, Ordering::Relaxed);
    let shops = (!cfg.shops.vendors.is_empty()).then(|| shop::ShopAccess {
        addr: cfg.addr,
        token: cfg.admin_token.clone(),
        table: Arc::clone(&cfg.shops),
    });
    // each job change is tried once a session: a refusal leaves the bot in its job until the next login (the job it was tried from)
    let mut job_tried: Option<i32> = None;
    let shop = (cfg.role(i) == town::Role::Shop)
        .then(|| town::shop_spec(&cfg.roster(), &cfg.town.towns, i))
        .flatten();
    // a town bot dresses like a player of its level ([`idle::dress`]; the user: "right now they all look the same")
    let visit = g.visits.fetch_add(1, Ordering::Relaxed);
    // a town bot saved in flight (a cycler logs out as it flies off) comes back on its ride: it lands first, else every walk of
    // its visit fails and it hovers in one place (the user's test of 2026-12-09: `ashneko` on its board by a stall for minutes)
    if in_town && b.flying() {
        match b.land().await {
            Ok(()) => {
                stats.brain.town_landings.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
                tracing::warn!(target: "playerbots", "{account}: did not land at login")
            }
            Err(e) => return Err(e),
        }
    }
    if in_town {
        let cx = idle::DressCx {
            addr: cfg.addr,
            token: &cfg.admin_token,
        };
        match idle::dress(&mut b, &cx, &p).await {
            Ok((gear, look)) => {
                stats.brain.equipped.fetch_add(gear, Ordering::Relaxed);
                stats.brain.fashion_worn.fetch_add(look, Ordering::Relaxed);
                tracing::debug!(target: "playerbots", "{account}: dressed, {gear} pieces of gear and {look} of fashion put on");
            }
            Err(e) => tracing::warn!(target: "playerbots", "{account}: not dressed: {e}"),
        }
    }
    let town_of =
        town::town_of(&cfg.roster(), &cfg.town.towns, i).and_then(|t| cfg.town.towns.get(t));
    let life = idle::life_of(&cfg.roster(), i);
    let r = if let Some(spec) = shop {
        let npc_sold: std::collections::BTreeSet<u32> = cfg
            .shops
            .vendors
            .iter()
            .flat_map(|v| v.items.iter().copied())
            .collect();
        let cx = stall::StallCx {
            addr: cfg.addr,
            token: &cfg.admin_token,
            character: slot.id_player,
            name: &slot.name,
            spec,
            npc_sold: &npc_sold,
            penya_rate: cfg.town.penya_rate,
            restocked: &g.restocked,
            price_cap: cfg.town.price_cap,
        };
        stall::run(&mut b, &cx, stop).await
    } else if cfg.role(i) == town::Role::Buffer {
        let cx = seller::SellCx {
            access: shop::ShopAccess {
                addr: cfg.addr,
                token: cfg.admin_token.clone(),
                table: Arc::clone(&cfg.shops),
            },
            personality: &p,
            towns: &cfg.town.towns,
            roster: cfg.roster(),
            slot: i,
            penya_rate: cfg.town.penya_rate,
            wander: cfg.town.wander,
            sales: &stats.brain.buff_sales,
        };
        seller::run(&mut b, &cx, stop).await
    } else if let (Some(t), Some(idle::Life::Hanger)) = (town_of, life) {
        idle::hang(&mut b, t, stop).await
    } else if let (Some(t), Some(idle::Life::Stroller)) = (town_of, life) {
        idle::stroll(&mut b, t, stop).await
    } else if let (Some(t), Some(idle::Life::Cycler)) = (town_of, life) {
        let stage = idle::first_stage(cfg.roster().number(i), visit == 0);
        idle::cycle(&mut b, t, g, stage, stop).await
    } else if in_town {
        town::live(&mut b, stop).await
    } else {
        loop {
            let wits = Wits {
                map: &stats.map,
                claims: &stats.claims,
                stats: &stats.brain,
                table: &cfg.table,
                crowd: &stats.crowd,
                job_changes: job_tried != Some(b.skills().job),
                shops: shops.as_ref(),
                kit_level: cfg.kit_level,
                fashion: cfg.fashion,
                party_chatter: cfg.party_chatter,
                gate: Some(g),
                party_rules: (cfg.band > 0).then_some(band::PartyRules {
                    parties: &stats.parties,
                    index: i,
                }),
            };
            let r = brain::grind(&mut b, i, p, &wits, stop, &|st: &Status| {
                g.level.store(st.level, Ordering::Relaxed);
                g.set_ground(st.ground_index);
                g.following.store(st.following, Ordering::Relaxed);
                follow_band(cfg, stats, g, i, slot.id_player, st);
                stats.set(i, |e| {
                    e.level = st.level;
                    e.region.clone_from(&st.region);
                    e.ground.clone_from(&st.ground);
                });
            })
            .await;
            match r {
                Ok(GrindEnd::JobChange) => {
                    let from = b.skills().job;
                    job_tried = Some(from);
                    let second = jobs::is_expert(u32::try_from(from).unwrap_or(0));
                    let (job, r) = if second {
                        let r = jobs::change_second(
                            cfg.addr,
                            &cfg.admin_token,
                            slot.id_player,
                            &slot.name,
                            p.archetype,
                        )
                        .await;
                        // the new job's skills on its level (else only at the next level up)
                        let r = match r {
                            Ok(()) => {
                                jobs::unlock_skills(cfg.addr, &cfg.admin_token, slot.id_player)
                                    .await
                            }
                            e => e,
                        };
                        (p.archetype.second_job(), r)
                    } else {
                        let extra = jobs::extra_for(&b.shared, p.archetype);
                        let r = jobs::change(
                            cfg.addr,
                            &cfg.admin_token,
                            slot.id_player,
                            &slot.name,
                            p.archetype,
                            &extra,
                        )
                        .await;
                        (jobs::job_for(&p), r)
                    };
                    match r {
                        Ok(()) => {
                            stats.brain.job_changes.fetch_add(1, Ordering::Relaxed);
                            tracing::info!(target: "playerbots", "{account} ({}): job {job}, {:?}", slot.name, p.archetype);
                        }
                        Err(e) => {
                            tracing::warn!(target: "playerbots", "{account}: no job change: {e:#}")
                        }
                    }
                    // the JobChanged message and the reward reach the bot while it plays on
                }
                Ok(GrindEnd::Jump(to)) => {
                    let from = b.fight().vitals.level;
                    match raise(cfg, &mut b, slot.id_player, &slot.name, &p, to).await {
                        Ok(()) => {
                            stats.brain.party_jumps.fetch_add(1, Ordering::Relaxed);
                            tracing::info!(target: "playerbots", "{account} ({}): joined a party of level {to}, raised from {from}", slot.name);
                        }
                        Err(e) => {
                            tracing::warn!(target: "playerbots", "{account}: not raised to its party's level {to}: {e:#}")
                        }
                    }
                }
                Ok(GrindEnd::Stopped) => break Ok(()),
                Err(e) => break Err(e),
            }
        }
    };
    stats.online.fetch_sub(1, Ordering::Relaxed);
    stats.parties.release(i);
    stats.set(i, |e| e.online = false);
    g.online.store(false, Ordering::Relaxed);
    g.online_since.store(0, Ordering::Relaxed);
    g.level.store(b.fight().vitals.level, Ordering::Relaxed);
    g.exp.store(b.fight().vitals.exp, Ordering::Relaxed);
    r?;
    let _ = b.leave(LeaveMode::Quit).await;
    Ok(())
}

/// The level band of bot `i` follows its party ([`band`]): while a player leads it, its ceiling is one above the player's level (a
/// helper's 5 above); when it leaves, the level it reached is its new home and its ceiling lies the band above it. The admin edit runs on
/// its own task (the brain does not wait for it); nothing is sent while the ceiling stays the same.
fn follow_band(
    cfg: &HostConfig,
    stats: &HostStats,
    g: &gate::Gate,
    i: u32,
    character: u32,
    st: &Status,
) {
    // the leader is kept with bands or without (`/bot` and the Playerbots window read it)
    let lead = st.leader.unwrap_or(0);
    let was = g.party_leader.swap(lead, Ordering::Relaxed);
    if cfg.band == 0 {
        return;
    }
    if was != 0 && lead == 0 {
        g.home_level.store(st.level.max(1), Ordering::Relaxed);
        stats.parties.release(i);
        tracing::info!(target: "playerbots", "bot {i} left its party at level {}: its new home level", st.level);
    }
    let want = if lead != 0 {
        st.leader_level
            .map(|l| band::party_ceiling(l, stats.parties.is_helper(i)))
    } else {
        band::ceiling(g.home_level.load(Ordering::Relaxed), cfg.band)
    };
    let Some(c) = want else { return };
    if g.ceiling.swap(c, Ordering::Relaxed) == c {
        return;
    }
    let (addr, token) = (cfg.addr, cfg.admin_token.clone());
    tokio::spawn(async move {
        if let Err(e) = jobs::set_exp_ceiling(addr, &token, character, c).await {
            tracing::warn!(target: "playerbots", "bot {i}: its level band was not moved to {c}: {e:#}");
        }
    });
}

/// The penya a bot raised to `level` gets: about what a player has picked up by then (`level`² x 100: 40 000 at 20), so that it can
/// pay its food, gear and wings.
pub fn gold_for_level(level: u32) -> u64 {
    u64::from(level) * u64::from(level) * 100
}

/// `bots.min_level` (a testing aid, the user, 2026-12-06) and `bots.level_spread`: raises the bot to `target` through the admin API. Above the first job
/// level a vagrant first gets its job as at 15 (the same change, reset and reward as [`jobs::change`]), above 60 an expert its
/// second job as at 60 ([`jobs::change_second`]); then the level, its penya
/// ([`gold_for_level`]), and the bot spends its stat points and goes shopping for food and gear as it plays.
async fn raise(
    cfg: &HostConfig,
    b: &mut Bot,
    character: u32,
    name: &str,
    p: &names::Personality,
    target: u32,
) -> anyhow::Result<()> {
    let from = b.fight().vitals.level;
    climb(cfg, b, character, name, p, target).await?;
    jobs::grant_gold(
        cfg.addr,
        &cfg.admin_token,
        character,
        name,
        gold_for_level(target).saturating_sub(gold_for_level(from)),
    )
    .await?;
    // the new level and the points reach the bot
    let _ = b
        .wait_until(Duration::from_secs(10), |b| {
            b.fight().vitals.level >= target
        })
        .await;
    Ok(())
}

/// The level the bot's job keeps it under: a vagrant's levels end at the first job level, an expert's at the second (the tier cap
/// of `AddExperience`: EXP beyond it is lost), a pro's at none.
pub fn job_cap(job: u32) -> Option<u32> {
    if job == 0 {
        Some(jobs::FIRST_JOB_LEVEL)
    } else if jobs::is_expert(job) {
        Some(jobs::SECOND_JOB_LEVEL)
    } else {
        None
    }
}

/// The catch-up of a bot that gained `gained` EXP while away and reached `to` ([`gate::catch_up_progress`]). Within its job's
/// levels the game's own grant (`add_exp`, level-ups included); past them ([`job_cap`]) the way `bots.min_level` raises a bot
/// ([`climb`]: the job changes on the way, then the level) and the EXP within the last level: the tier cap would drop the rest
/// (`notes/playerbots-scale.md`, review gap 3).
async fn catch_up(
    cfg: &HostConfig,
    b: &mut Bot,
    character: u32,
    name: &str,
    p: &names::Personality,
    to: gate::Progress,
    gained: i64,
) -> anyhow::Result<()> {
    let job = u32::try_from(b.skills().job).unwrap_or(0);
    if !job_cap(job).is_some_and(|c| to.level > c) {
        return jobs::add_exp(cfg.addr, &cfg.admin_token, character, gained).await;
    }
    climb(cfg, b, character, name, p, to.level).await?;
    let _ = b
        .wait_until(Duration::from_secs(10), |b| {
            b.fight().vitals.level >= to.level
        })
        .await;
    if to.exp > 0 {
        jobs::add_exp(cfg.addr, &cfg.admin_token, character, to.exp).await?;
    }
    tracing::info!(target: "playerbots", "{name}: caught up past its job's levels to {} (job {job} changed on the way)", to.level);
    Ok(())
}

/// Takes the bot to level `target` through the admin API, the job changes on the way included (above the first job level a
/// vagrant first gets its job as at 15, above 60 an expert its second job as at 60), then the level. Nothing else (no penya).
async fn climb(
    cfg: &HostConfig,
    b: &mut Bot,
    character: u32,
    name: &str,
    p: &names::Personality,
    target: u32,
) -> anyhow::Result<()> {
    let from = b.fight().vitals.level;
    let mut job = u32::try_from(b.skills().job).unwrap_or(0);
    if target > jobs::FIRST_JOB_LEVEL && job == 0 {
        if from < jobs::FIRST_JOB_LEVEL {
            jobs::set_level(cfg.addr, &cfg.admin_token, character, jobs::FIRST_JOB_LEVEL).await?;
        }
        let extra = jobs::extra_for(&b.shared, p.archetype);
        jobs::change(
            cfg.addr,
            &cfg.admin_token,
            character,
            name,
            p.archetype,
            &extra,
        )
        .await?;
        job = p.archetype.job();
    }
    // above 60 the second job first: an expert's levels end there (the level edit refuses 61 for it)
    if target > jobs::SECOND_JOB_LEVEL && jobs::is_expert(job) {
        if from < jobs::SECOND_JOB_LEVEL {
            jobs::set_level(
                cfg.addr,
                &cfg.admin_token,
                character,
                jobs::SECOND_JOB_LEVEL,
            )
            .await?;
        }
        jobs::change_second(cfg.addr, &cfg.admin_token, character, name, p.archetype).await?;
    }
    jobs::set_level(cfg.addr, &cfg.admin_token, character, target).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spread_covers_every_level_evenly() {
        assert_eq!(spread_level(5, 0), 0);
        let mut seen = [0u32; 121];
        for i in 0..1200 {
            let l = spread_level(i, 120);
            assert!((1..=120).contains(&l), "{l}");
            seen[l as usize] += 1;
        }
        // 1,200 bots over 120 levels: about 10 each, none empty
        assert!(seen[1..].iter().all(|n| (8..=12).contains(n)), "{seen:?}");
        // the first 120 already cover most levels
        let first: std::collections::BTreeSet<u32> =
            (0..120).map(|i| spread_level(i, 120)).collect();
        assert!(first.len() >= 100, "{}", first.len());
        // the classes are dealt by index (one in nine): each class gets low and high levels
        let knights: Vec<u32> = (0..900).step_by(9).map(|i| spread_level(i, 120)).collect();
        assert!(knights.iter().any(|l| *l < 20) && knights.iter().any(|l| *l > 100));
    }
}
