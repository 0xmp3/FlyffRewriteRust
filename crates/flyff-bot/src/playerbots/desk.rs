//! The GM's `/bot` (session 49; `Documents/Flyff/notes/playerbots.md`, "Session 49"). The game server cannot tell a bot from
//! a player, but the host runs in its process: the GM command puts the line on the server's request channel, the server hands
//! it to this desk ([`GmLine`]), and the desk answers the GM with `[System]` lines ([`Desk::tell`]).
//!
//! | words | what |
//! |---|---|
//! | `list [near\|online\|all]` | the bots near the GM (default), every online bot, or a summary of all of them |
//! | `info <name>` | one bot: class, kind, levels, where, party, its fights |
//! | `summon <name>` | the bot comes to the GM (logged in first when out of sight) and waits there ([`gate::SUMMON_HOLD`]) |
//! | `<name\|near\|all> <words>` | the words reach the bots as a whisper of the GM: the orders of [`super::talk`] (follow, stay, attack, buff, inv...) |
//!
//! A name is a bot's character name, whole or the start of it when only one bot has that start (any case).

use super::gate::{self, Gate, Seen, Spot, Summon};
use super::{HostConfig, HostStats, RosterEntry};
use flyff_proto::pb;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// One `/bot` line of a GM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmLine {
    /// The GM's character id.
    pub gm: u32,
    /// The GM's character name.
    pub gm_name: String,
    /// The words after `/bot`.
    pub line: String,
}

/// A request of the Playerbots window (`BotListReq`, `BotOrderReq`; any player while `features.bot_window` is on).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowReq {
    /// The player's character id.
    pub who: u32,
    /// The player's character name.
    pub name: String,
    /// The list: [`SCOPE_NEAR`], [`SCOPE_ONLINE`], [`SCOPE_FRIENDS`], [`SCOPE_PARTY`].
    pub scope: u32,
    /// An order first: the bots by name and the words ("summon", or a whisper order).
    pub order: Option<(Vec<String>, String)>,
}

/// What reaches the desk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeskReq {
    /// A GM's `/bot` line.
    Line(GmLine),
    /// The Playerbots window.
    Window(WindowReq),
}

/// The window's lists.
pub const SCOPE_NEAR: u32 = 0;
/// Every online bot.
pub const SCOPE_ONLINE: u32 = 1;
/// The player's bot friends, online or not.
pub const SCOPE_FRIENDS: u32 = 2;
/// The bots in the player's party.
pub const SCOPE_PARTY: u32 = 3;
/// The most rows of a window list.
pub const MAX_WINDOW_ROWS: usize = 60;

/// Sends the window's list to a player (`flyff_server`: the admin command `BotWindow`).
pub type ShowFn = dyn Fn(u32, pb::BotListNtf) -> futures_util::future::BoxFuture<'static, ()>
    + Send
    + Sync
    + 'static;

/// Sends a GM its answer: one `[System]` line each (`flyff_server` `NotifyCharacter`).
pub type TellFn = dyn Fn(u32, Vec<String>) -> futures_util::future::BoxFuture<'static, ()>
    + Send
    + Sync
    + 'static;

/// The host's end of the `/bot` channel.
#[derive(Clone)]
pub struct Desk {
    /// The GMs' lines and the window's requests.
    pub rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<DeskReq>>>,
    /// The answer to a line.
    pub tell: Arc<TellFn>,
    /// The answer to the window.
    pub show: Arc<ShowFn>,
}

impl std::fmt::Debug for Desk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Desk")
    }
}

/// A desk and the sender the server puts the GMs' lines and the window's requests on.
pub fn channel(
    tell: Arc<TellFn>,
    show: Arc<ShowFn>,
) -> (tokio::sync::mpsc::UnboundedSender<DeskReq>, Desk) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (
        tx,
        Desk {
            rx: Arc::new(tokio::sync::Mutex::new(rx)),
            tell,
            show,
        },
    )
}

/// The most rows one answer lists.
pub const MAX_ROWS: usize = 25;

/// "Near" without gating's radius (a test, gating off): this far.
const NEAR_M: f32 = 100.0;

/// The usage line.
pub const USAGE: &str =
    "usage: /bot list [near|online|all] | info <name> | summon <name> | <name|near|all> <order>";

/// Answers the GMs' lines until the host stops.
pub async fn serve(
    desk: Desk,
    cfg: Arc<HostConfig>,
    stats: Arc<HostStats>,
    gates: Arc<Vec<Gate>>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Relaxed) {
        let line = {
            let mut rx = desk.rx.lock().await;
            match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
                Ok(Some(l)) => l,
                Ok(None) => return,
                Err(_) => continue,
            }
        };
        let seen = match &cfg.watch {
            Some(w) => (w.0)().await,
            None => Vec::new(),
        };
        let view = View {
            cfg: &cfg,
            roster: stats.roster().into_iter().collect(),
            gates: &gates,
            seen: &seen,
            tally: stats
                .brain
                .tally
                .lock()
                .map(|t| t.clone())
                .unwrap_or_default(),
        };
        match line {
            DeskReq::Line(line) => {
                let answer = view.answer(&line);
                tracing::info!(target: "playerbots", "/bot {} (by {}): {}", line.line, line.gm_name, answer.first().map_or("", String::as_str));
                (desk.tell)(line.gm, answer).await;
            }
            DeskReq::Window(w) => {
                let ntf = view.window(&w);
                (desk.show)(w.who, ntf).await;
            }
        }
    }
}

/// What one answer reads.
struct View<'a> {
    cfg: &'a HostConfig,
    roster: BTreeMap<u32, RosterEntry>,
    gates: &'a [Gate],
    seen: &'a [Seen],
    tally: BTreeMap<u32, super::brain::Tally>,
}

/// A bot picked by name.
enum Found {
    One(u32),
    None,
    Many(Vec<String>),
}

impl View<'_> {
    fn answer(&self, l: &GmLine) -> Vec<String> {
        let mut words = l.line.split_whitespace();
        let first = words.next().unwrap_or("").to_ascii_lowercase();
        let rest: Vec<&str> = words.collect();
        match first.as_str() {
            "" | "help" | "?" => vec![USAGE.to_owned()],
            "list" => self.list(l.gm, rest.first().copied().unwrap_or("near")),
            "info" => match rest.first() {
                Some(n) => self.with_one(n, |i| self.info(i, l.gm)),
                None => vec![USAGE.to_owned()],
            },
            "summon" => match rest.first() {
                Some(n) => self.with_one(n, |i| self.summon(i, l)),
                None => vec![USAGE.to_owned()],
            },
            _ if rest.is_empty() => vec![USAGE.to_owned()],
            _ => self.order(&first, &rest.join(" "), l),
        }
    }

    /// The window's answer: the order first (its outcome in the note), then the list of `w.scope`.
    fn window(&self, w: &WindowReq) -> pb::BotListNtf {
        let as_line = GmLine {
            gm: w.who,
            gm_name: w.name.clone(),
            line: String::new(),
        };
        let mut note = String::new();
        if let Some((bots, words)) = &w.order {
            let words = words.trim();
            let mut said: Vec<String> = Vec::new();
            for name in bots {
                let lines = if words.eq_ignore_ascii_case("summon") {
                    self.with_one(name, |i| self.summon(i, &as_line))
                } else if words.is_empty() {
                    Vec::new()
                } else {
                    self.order(name, words, &as_line)
                };
                said.extend(lines.into_iter().take(1));
            }
            note = said.join("; ");
            tracing::info!(target: "playerbots", "window order {words:?} to {bots:?} (by {}): {note}", w.name);
        }
        let at = self.where_is(w.who).map(|s| s.spot);
        let memory_of = |i: u32| {
            self.gate(i)
                .and_then(|g| g.memory.lock().ok().and_then(|m| m.get(&w.who).cloned()))
        };
        let mut idx: Vec<u32> = match w.scope {
            SCOPE_NEAR => self.near(w.who),
            SCOPE_FRIENDS => self
                .roster
                .keys()
                .copied()
                .filter(|i| memory_of(*i).is_some_and(|m| m.friend))
                .collect(),
            SCOPE_PARTY => self
                .roster
                .keys()
                .copied()
                .filter(|i| {
                    self.gate(*i)
                        .is_some_and(|g| g.party_leader.load(Ordering::Relaxed) == w.who)
                })
                .collect(),
            _ => self
                .roster
                .keys()
                .copied()
                .filter(|i| self.online(*i))
                .collect(),
        };
        let dist = |i: u32| {
            at.and_then(|a| self.spot_of(i).and_then(|s| s.dist(&a)))
                .filter(|_| self.online(i))
        };
        idx.sort_by(|a, b| {
            dist(*a)
                .unwrap_or(f32::MAX)
                .total_cmp(&dist(*b).unwrap_or(f32::MAX))
                .then_with(|| self.name(*a).cmp(self.name(*b)))
        });
        idx.truncate(MAX_WINDOW_ROWS);
        let rows = idx
            .iter()
            .filter_map(|&i| {
                let e = self.roster.get(&i)?;
                let g = self.gate(i)?;
                let p = self
                    .cfg
                    .personalities
                    .get(i as usize)
                    .copied()
                    .unwrap_or_else(|| super::names::personality(i));
                let in_party = g.party_leader.load(Ordering::Relaxed) != 0;
                let place = if in_party {
                    "in a party".to_owned()
                } else if g.summoned().is_some() {
                    "summoned".to_owned()
                } else {
                    e.ground.clone().unwrap_or_else(|| "-".to_owned())
                };
                let m = memory_of(i);
                Some(pb::BotRow {
                    name: e.name.clone(),
                    level: e.level,
                    class_name: format!("{:?}", p.archetype),
                    kind: format!("{:?}", p.kind),
                    online: e.online,
                    place,
                    in_party,
                    friend: m.as_ref().is_some_and(|m| m.friend),
                    party_min: m.map_or(0, |m| (m.party_s / 60) as u32),
                    distance: dist(i).unwrap_or(-1.0),
                })
            })
            .collect();
        pb::BotListNtf {
            scope: w.scope,
            rows,
            note,
        }
    }

    fn gate(&self, i: u32) -> Option<&Gate> {
        self.gates.get(i as usize)
    }

    fn online(&self, i: u32) -> bool {
        self.roster.get(&i).is_some_and(|e| e.online)
    }

    fn name(&self, i: u32) -> &str {
        self.roster.get(&i).map_or("?", |e| e.name.as_str())
    }

    /// Where `character` is now.
    fn where_is(&self, character: u32) -> Option<Seen> {
        self.seen.iter().find(|s| s.character == character).copied()
    }

    /// A bot's place now: where the server sees it, else its gate's last place.
    fn spot_of(&self, i: u32) -> Option<Spot> {
        let g = self.gate(i)?;
        let c = g.character.load(Ordering::Relaxed);
        self.where_is(c).map(|s| s.spot).or_else(|| g.spot())
    }

    fn find(&self, name: &str) -> Found {
        let n = name.to_ascii_lowercase();
        if let Some((i, _)) = self
            .roster
            .iter()
            .find(|(_, e)| e.name.eq_ignore_ascii_case(&n))
        {
            return Found::One(*i);
        }
        let starts: Vec<(u32, &str)> = self
            .roster
            .iter()
            .filter(|(_, e)| e.name.to_ascii_lowercase().starts_with(&n))
            .map(|(i, e)| (*i, e.name.as_str()))
            .collect();
        match starts.as_slice() {
            [] => Found::None,
            [(i, _)] => Found::One(*i),
            many => Found::Many(many.iter().take(8).map(|(_, n)| (*n).to_owned()).collect()),
        }
    }

    fn with_one(&self, name: &str, f: impl FnOnce(u32) -> Vec<String>) -> Vec<String> {
        match self.find(name) {
            Found::One(i) => f(i),
            Found::None => vec![format!("no bot named {name}")],
            Found::Many(names) => vec![format!("{name}: which one? {}", names.join(", "))],
        }
    }

    /// The bots within reach of the GM (gating's radius, else [`NEAR_M`]); without the server's view (gating off), every
    /// online bot.
    fn near(&self, gm: u32) -> Vec<u32> {
        let radius = if self.cfg.gating.radius > 0.0 {
            self.cfg.gating.radius
        } else {
            NEAR_M
        };
        let at = self.where_is(gm).map(|s| s.spot);
        self.roster
            .keys()
            .copied()
            .filter(|i| self.online(*i))
            .filter(|i| match at {
                Some(at) => self
                    .spot_of(*i)
                    .and_then(|s| s.dist(&at))
                    .is_some_and(|d| d <= radius),
                None => true,
            })
            .collect()
    }

    fn row(&self, i: u32) -> String {
        let Some(e) = self.roster.get(&i) else {
            return format!("#{i} ?");
        };
        let class = self.archetype(i);
        let mut s = format!("{} Lv{} {class:?}", e.name, e.level);
        if let Some(g) = self.gate(i) {
            if g.party_leader.load(Ordering::Relaxed) != 0 {
                s.push_str(" [party]");
            } else if g.summoned().is_some() {
                s.push_str(" [summoned]");
            } else if let Some(ground) = &e.ground {
                s.push_str(" - ");
                s.push_str(ground);
            }
        }
        if !e.online {
            s.push_str(" (out of sight)");
        }
        s
    }

    fn archetype(&self, i: u32) -> super::names::Archetype {
        self.cfg
            .personalities
            .get(i as usize)
            .copied()
            .unwrap_or_else(|| super::names::personality(i))
            .archetype
    }

    fn rows(&self, title: String, idx: &[u32]) -> Vec<String> {
        let mut out = vec![title];
        out.extend(idx.iter().take(MAX_ROWS).map(|i| self.row(*i)));
        if idx.len() > MAX_ROWS {
            out.push(format!("... and {} more", idx.len() - MAX_ROWS));
        }
        out
    }

    fn list(&self, gm: u32, which: &str) -> Vec<String> {
        match which.to_ascii_lowercase().as_str() {
            "near" => {
                let idx = self.near(gm);
                self.rows(format!("{} bots near you", idx.len()), &idx)
            }
            "online" => {
                let idx: Vec<u32> = self
                    .roster
                    .keys()
                    .copied()
                    .filter(|i| self.online(*i))
                    .collect();
                self.rows(format!("{} bots online", idx.len()), &idx)
            }
            "all" => self.summary(),
            _ => vec![USAGE.to_owned()],
        }
    }

    /// All bots in a few lines: how many are online and out of sight, by class and by ten levels.
    fn summary(&self) -> Vec<String> {
        let total = self.cfg.roster().len();
        let online = self.roster.keys().filter(|i| self.online(**i)).count();
        let homeless = self
            .gates
            .iter()
            .filter(|g| g.homeless.load(Ordering::Relaxed))
            .count();
        let mut classes: BTreeMap<String, u32> = BTreeMap::new();
        let mut bands: BTreeMap<u32, u32> = BTreeMap::new();
        for i in 0..total {
            *classes
                .entry(format!("{:?}", self.archetype(i)))
                .or_default() += 1;
            let level = self
                .roster
                .get(&i)
                .map(|e| e.level)
                .or_else(|| self.gate(i).map(|g| g.level.load(Ordering::Relaxed)))
                .unwrap_or(0);
            if level > 0 {
                *bands.entry(level / 10 * 10).or_default() += 1;
            }
        }
        let join = |m: Vec<String>| m.join(", ");
        vec![
            format!(
                "{total} bots: {online} online, {} out of sight ({homeless} without a ground of their level)",
                total as usize - online
            ),
            format!(
                "classes: {}",
                join(classes.iter().map(|(c, n)| format!("{c} {n}")).collect())
            ),
            format!(
                "levels: {}",
                join(
                    bands
                        .iter()
                        .map(|(b, n)| format!("{}-{} {n}", (*b).max(1), b + 9))
                        .collect()
                )
            ),
        ]
    }

    fn info(&self, i: u32, gm: u32) -> Vec<String> {
        let Some(e) = self.roster.get(&i) else {
            return vec!["?".to_owned()];
        };
        let p = self
            .cfg
            .personalities
            .get(i as usize)
            .copied()
            .unwrap_or_else(|| super::names::personality(i));
        let mut out = vec![format!(
            "{} ({}): Lv{} {:?}, a {:?} player",
            e.name, e.account, e.level, p.archetype, p.kind
        )];
        if let Some(g) = self.gate(i) {
            let home = g.home_level.load(Ordering::Relaxed);
            let ceiling = g.ceiling.load(Ordering::Relaxed);
            if home > 0 {
                out.push(format!(
                    "home level {home}{}",
                    if ceiling > 0 {
                        format!(", EXP stops at {ceiling}")
                    } else {
                        String::new()
                    }
                ));
            }
            let state = if e.online {
                "online"
            } else if g.homeless.load(Ordering::Relaxed) {
                "out of sight, no ground of its level has room"
            } else {
                "out of sight"
            };
            let place = self
                .spot_of(i)
                .map(|s| format!(" at world {} ({:.0}, {:.0})", s.world, s.x, s.z))
                .unwrap_or_default();
            out.push(format!("{state}{place}"));
            let leader = g.party_leader.load(Ordering::Relaxed);
            if leader != 0 {
                out.push(format!("in a party (leader #{leader})"));
            } else if let Some(s) = g.summoned() {
                out.push(format!("summoned by {}", s.gm_name));
            } else if let Some(ground) = &e.ground {
                out.push(format!(
                    "hunts {ground}{}",
                    e.region
                        .as_ref()
                        .map(|r| format!(" ({r})"))
                        .unwrap_or_default()
                ));
            }
        }
        if let Some(g) = self.gate(i)
            && let Ok(book) = g.memory.lock()
        {
            match book.get(&gm) {
                Some(m) => out.push(format!(
                    "knows you: {}{} min in a party, {} kills, {} gifts, {} duels ({} won)",
                    if m.friend { "friend, " } else { "" },
                    m.party_s / 60,
                    m.kills,
                    m.gifts,
                    m.duels,
                    m.duels_won
                )),
                None => out.push("does not know you".to_owned()),
            }
            if book.len() > 1 || (book.len() == 1 && !book.contains_key(&gm)) {
                out.push(format!(
                    "remembers {} players, {} friends",
                    book.len(),
                    book.values().filter(|m| m.friend).count()
                ));
            }
        }
        if let Some(t) = self.tally.get(&i) {
            out.push(format!(
                "this run: {} kills, {} deaths, {} failed fights",
                t.kills, t.deaths, t.failed
            ));
        }
        out
    }

    fn summon(&self, i: u32, l: &GmLine) -> Vec<String> {
        let Some(at) = self.where_is(l.gm) else {
            return vec![
                "summon: where you stand is not known yet (try again in a moment)".to_owned(),
            ];
        };
        let Some(g) = self.gate(i) else {
            return vec!["?".to_owned()];
        };
        if g.party_leader.load(Ordering::Relaxed) != 0 {
            return vec![format!("{} is in a party: ask its leader", self.name(i))];
        }
        if let Ok(mut s) = g.summon.lock() {
            *s = Some(Summon {
                world: at.spot.world,
                pos: [at.spot.x, at.y, at.spot.z],
                gm_name: l.gm_name.clone(),
                placed: None,
            });
        }
        // out of sight: it logs in where the GM stands (the director keeps it awake while the summon holds)
        g.homeless.store(false, Ordering::Relaxed);
        g.home_pending.store(false, Ordering::Relaxed);
        g.set_spot(at.spot);
        g.want.store(true, Ordering::Relaxed);
        g.poke.store(true, Ordering::Relaxed);
        let how = if self.online(i) {
            "on its way"
        } else {
            "logging in"
        };
        vec![format!(
            "{} is {how}; it waits by you for {} min (invite it, or give it orders)",
            self.name(i),
            gate::SUMMON_HOLD.as_secs() / 60
        )]
    }

    fn order(&self, target: &str, words: &str, l: &GmLine) -> Vec<String> {
        let idx: Vec<u32> = match target {
            "near" => self.near(l.gm),
            "all" => self
                .roster
                .keys()
                .copied()
                .filter(|i| self.online(*i))
                .collect(),
            name => match self.find(name) {
                Found::One(i) => vec![i],
                Found::None => return vec![format!("no bot named {name}")],
                Found::Many(names) => {
                    return vec![format!("{name}: which one? {}", names.join(", "))];
                }
            },
        };
        let (on, off): (Vec<u32>, Vec<u32>) = idx.into_iter().partition(|i| self.online(*i));
        for i in &on {
            if let Some(g) = self.gate(*i)
                && let Ok(mut inbox) = g.inbox.lock()
            {
                inbox.push(pb::Whisper {
                    from: l.gm_name.clone(),
                    to: self.name(*i).to_owned(),
                    text: words.to_owned(),
                    id_from: l.gm,
                    ..Default::default()
                });
            }
        }
        let mut out = vec![match on.len() {
            0 => "no bot got it".to_owned(),
            1 => format!("told {}: {words}", self.name(on[0])),
            n => format!("told {n} bots: {words}"),
        }];
        if !off.is_empty() && target != "all" {
            let names: Vec<&str> = off.iter().take(8).map(|i| self.name(*i)).collect();
            out.push(format!(
                "out of sight (use /bot summon <name>): {}",
                names.join(", ")
            ));
        }
        out
    }
}
