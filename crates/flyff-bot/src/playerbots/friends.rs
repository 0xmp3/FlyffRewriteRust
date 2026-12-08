//! Bots as friends with memory (session 49; the user, 2026-12-09: "adding bots is also something i want to do, larger system,
//! needs remembrance"; `Documents/Flyff/notes/playerbots.md`, "Session 49").
//!
//! - **Memory** ([`Memory`]): what a bot remembers of each real player it met: when, the time in a party together, the kills
//!   there, gifts by trade, duels. Kept on the bot's gate, stored in `data/playerbots.json` ([`super::store`]); the later LLM
//!   voice and the rumours read it.
//! - **Friends:** a player's friend request is accepted by how well the bot knows the player and by its kind ([`accepts`]); a bot
//!   asks a player once after a long party together ([`asks`]). The friend list itself is the game's messenger.
//! - **Play times** ([`playing`]): a bot keeps hours of its own, a few long sessions a day, so a friends list shows friends
//!   coming and going. While a friend of an online player is in its play time it stays online wherever it is (the director, at
//!   most [`MAX_FRIENDS_AWAY`]); in a party it never leaves mid-fight: it says so, finishes the fight, then logs off
//!   ([`LEAVING`]). `bots.friend_presence = "always"` keeps friends online whenever their player is.
//! - **Greetings** ([`greeting`]): a friend who logs in, or a bot logging in while a friend is online, may get a short whisper.

use super::names::Kind;
use std::collections::BTreeMap;

/// What a bot remembers of one player (by character id in [`Book`]).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Memory {
    /// The player's name as last seen.
    #[serde(default)]
    pub name: String,
    /// When they first met (Unix seconds).
    #[serde(default)]
    pub met: u64,
    /// When the bot last saw or heard from them (Unix seconds).
    #[serde(default)]
    pub seen: u64,
    /// Seconds in a party together.
    #[serde(default)]
    pub party_s: u64,
    /// Monsters killed in that party by the bot.
    #[serde(default)]
    pub kills: u32,
    /// Trades in which the player gave the bot something.
    #[serde(default)]
    pub gifts: u32,
    /// Duels fought with the player.
    #[serde(default)]
    pub duels: u32,
    /// ... of those, won by the bot.
    #[serde(default)]
    pub duels_won: u32,
    /// On each other's friends list (the messenger's list is the truth; this follows it).
    #[serde(default)]
    pub friend: bool,
    /// The bot asked the player once ([`asks`]): never again.
    #[serde(default)]
    pub asked: bool,
    /// The last greeting (Unix seconds; [`GREET_EVERY_S`]).
    #[serde(default)]
    pub greeted: u64,
}

/// A bot's memories, by the player's character id.
pub type Book = BTreeMap<u32, Memory>;

impl Memory {
    /// How well the bot knows the player: 1 is about ten minutes in a party; gifts count much, duels a little.
    pub fn affinity(&self) -> f32 {
        self.party_s as f32 / 600.0
            + self.kills as f32 / 40.0
            + self.gifts as f32 * 1.5
            + self.duels as f32 * 0.5
            + if self.friend { 1.0 } else { 0.0 }
    }
}

/// The current Unix time in seconds.
pub fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The entry of `id` in `book` (new: met now), its name and last sight brought up to date.
pub fn note<'a>(book: &'a mut Book, id: u32, name: &str, now: u64) -> &'a mut Memory {
    let m = book.entry(id).or_insert_with(|| Memory {
        met: now,
        ..Memory::default()
    });
    if !name.is_empty() {
        m.name = name.to_owned();
    }
    m.seen = now;
    m
}

/// Whether the bot accepts the friend request of a player it knows as `m` (`None`: a stranger), `roll` in `0..1`: a noob always, a
/// casual player after a couple of minutes in a party (else 75 %), a pro after about five (else 40 %). Eased on the user's test
/// (2026-12-09: "bots rejecting friend requests hahaha"; was 95 %, 40 % / 0.5, 10 % / 1.5).
pub fn accepts(kind: Kind, m: Option<&Memory>, roll: f32) -> bool {
    let a = m.map_or(0.0, Memory::affinity);
    match kind {
        Kind::Noob => true,
        Kind::Casual => a >= 0.2 || roll < 0.75,
        Kind::Pro => a >= 0.5 || roll < 0.4,
    }
}

/// The time in a party after which a bot asks the player to be friends (once).
pub const ASK_AFTER_S: u64 = 20 * 60;

/// Whether the bot asks the player of `m` now (once: [`Memory::asked`]), `roll` in `0..1`: after [`ASK_AFTER_S`] in a party,
/// a noob most often, a pro least.
pub fn asks(kind: Kind, m: &Memory, roll: f32) -> bool {
    if m.friend || m.asked || m.party_s < ASK_AFTER_S {
        return false;
    }
    let chance = match kind {
        Kind::Noob => 0.9,
        Kind::Casual => 0.6,
        Kind::Pro => 0.4,
    };
    roll < chance
}

/// Greetings at most this often per friend (Unix seconds).
pub const GREET_EVERY_S: u64 = 30 * 60;

/// A greeting line for `name`, or `None` (by chance and [`GREET_EVERY_S`]); `chatter` is `bots.party_chatter` in percent.
pub fn greeting(m: &Memory, now: u64, roll: f32, pick: u64, chatter: u32) -> Option<String> {
    if now.saturating_sub(m.greeted) < GREET_EVERY_S || roll >= 0.6 * chatter as f32 / 100.0 {
        return None;
    }
    let n = m.name.to_ascii_lowercase();
    let lines = [
        "yo".to_owned(),
        format!("hey {n}"),
        "sup".to_owned(),
        "hi :)".to_owned(),
        format!("o/ {n}"),
        format!("{n}!!"),
        "heyy".to_owned(),
    ];
    lines.get((pick % lines.len() as u64) as usize).cloned()
}

/// A decline of a friend request.
pub fn decline_line(pick: u64) -> &'static str {
    [
        "maybe later",
        "dont know u lol",
        "lvl with me first",
        "nah sry",
    ][(pick % 4) as usize]
}

/// The answer to an accepted request.
pub fn accept_line(pick: u64) -> &'static str {
    ["added :)", "ok", "sure", "kk added"][(pick % 4) as usize]
}

// ---- play times -------------------------------------------------------------------------------------------------------------

/// Friends kept online away from their player at most at once (in their play time); the rest wait for the player to come near.
pub const MAX_FRIENDS_AWAY: usize = 20;

/// A party bot whose play time ended says so and leaves after the fight: the line.
pub const LEAVING: &str = "gotta go after this one";
/// ... and when it goes.
pub const GONE: &str = "gtg, cya";

/// After [`LEAVING`] (said at frame `said`), a party bot goes when it has not fought for 10 s and at least 30 s have passed, and
/// after 5 minutes whatever happens (a fight that never ends). `last_fight`: the frame of its last hit taken or kill.
pub fn leave_now(said: u64, frame: u64, last_fight: Option<u64>) -> bool {
    let fighting = last_fight.is_some_and(|f| f + 600 > frame);
    (!fighting && frame >= said + 30 * 60) || frame >= said + 5 * 60 * 60
}

/// One play session: start and end in Unix seconds.
pub type Session = (u64, u64);

fn mix(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^ (x >> 33)
}

const DAY_S: u64 = 86_400;
const HOUR_S: u64 = 3_600;

/// The play sessions bot `index` (of `kind`) starts on day `day` (Unix days): a noob 1-2 of 2-4 h, a casual player 1-2 of 2-5 h,
/// a pro 2-3 of 3-6 h, and one bot in ten of the pros plays 8-12 h at a stretch. Different every day, the same on every start.
pub fn sessions_of_day(index: u32, kind: Kind, day: u64) -> Vec<Session> {
    let seed = mix((u64::from(index) * 0x9E37_79B9) ^ day.wrapping_mul(0x85EB_CA6B) ^ 0x0F51_E4D5);
    let roll = |k: u64| mix(seed ^ k);
    let (n, min_h, max_h) = match kind {
        Kind::Noob => (1 + roll(1) % 2, 2, 4),
        Kind::Casual => (1 + roll(1) % 2, 2, 5),
        Kind::Pro if mix(u64::from(index) ^ 0x51_0E7).is_multiple_of(10) => (1, 8, 12),
        Kind::Pro => (2 + roll(1) % 2, 3, 6),
    };
    (0..n)
        .map(|k| {
            let start = day * DAY_S + roll(10 + k) % DAY_S;
            let len = (min_h * HOUR_S) + roll(20 + k) % ((max_h - min_h) * HOUR_S + 1);
            (start, start + len)
        })
        .collect()
}

/// How long bot `index` (of `kind`) plays once it is online, whenever it came: a noob 2-3 h, a casual player 2-4 h, a pro 3-5 h
/// (the same every day). A friend never leaves a party before (the user's play test of 2026-12-09: a Billposter added as a friend
/// after ten minutes in a party said goodbye a minute later, because the schedule alone said its play time was over).
pub fn session_len(index: u32, kind: Kind) -> u64 {
    let (min_h, max_h) = match kind {
        Kind::Noob => (2, 3),
        Kind::Casual => (2, 4),
        Kind::Pro => (3, 5),
    };
    min_h * HOUR_S + mix(u64::from(index) ^ 0x5E55_1011) % ((max_h - min_h) * HOUR_S + 1)
}

/// Whether a friend of `kind` online since `since` (Unix seconds) is done playing at `now`: out of its play times and online for a
/// whole [`session_len`] of its own.
pub fn done_playing(index: u32, kind: Kind, since: u64, now: u64) -> bool {
    since > 0 && now.saturating_sub(since) >= session_len(index, kind) && !playing(index, kind, now)
}

/// Whether bot `index` is in one of its play sessions at `now` (Unix seconds); a session of the day before may run past midnight.
pub fn playing(index: u32, kind: Kind, now: u64) -> bool {
    let day = now / DAY_S;
    [day.saturating_sub(1), day]
        .into_iter()
        .flat_map(|d| sessions_of_day(index, kind, d))
        .any(|(a, b)| a <= now && now < b)
}

/// The start of bot `index`'s next play session after `now`.
pub fn next_session(index: u32, kind: Kind, now: u64) -> u64 {
    let day = now / DAY_S;
    (day..day + 3)
        .flat_map(|d| sessions_of_day(index, kind, d))
        .map(|(a, _)| a)
        .filter(|a| *a > now)
        .min()
        .unwrap_or(now + DAY_S)
}

/// `bots.friend_presence`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    /// Friends keep their own play times.
    #[default]
    Schedule,
    /// Friends are online whenever their player is.
    Always,
}

impl Presence {
    /// From the setting's text (`schedule`, `always`; anything else is the default).
    pub fn parse(s: &str) -> Self {
        if s.eq_ignore_ascii_case("always") {
            Self::Always
        } else {
            Self::Schedule
        }
    }
}

// ---- in the brain ------------------------------------------------------------------------------------------------------------

use super::gate::Gate;
use crate::bot::{Bot, BotError, BotErrorKind};

/// The messenger's friend list as the bot last synced it ([`sync`]).
pub type ListMark = (u32, usize, usize, usize);

/// [`Memory::friend`] follows the game's friend list (the messenger at login, an add, a removal either way); names come with an
/// add. Returns the mark to compare next time (nothing to do while it is unchanged).
pub fn sync(b: &Bot, g: &Gate, mark: ListMark) -> ListMark {
    let m = b.messenger();
    let now = (
        m.game_joins,
        m.added.len(),
        m.removed.len(),
        m.removed_by.len(),
    );
    if now == mark || m.game_joins == 0 {
        return now;
    }
    let t = now_s();
    if let Ok(mut book) = g.memory.lock() {
        for (_, _, id, name) in &m.added {
            note(&mut book, *id, name, t).friend = true;
        }
        for id in m.friends.keys() {
            book.entry(*id)
                .or_insert_with(|| Memory {
                    met: t,
                    ..Memory::default()
                })
                .friend = true;
        }
        for (id, mem) in book.iter_mut() {
            if mem.friend && !m.friends.contains_key(id) {
                mem.friend = false;
            }
        }
    }
    now
}

/// Answers the friend requests that came after sequence number `after` ([`accepts`]; a short whisper either way). Returns the new
/// mark.
pub async fn answer_requests(
    b: &mut Bot,
    g: &Gate,
    kind: Kind,
    after: u64,
    roll: &mut (dyn FnMut() -> (f32, u64) + Send),
) -> Result<u64, BotError> {
    let new: Vec<_> = b
        .messenger()
        .requests
        .iter()
        .filter(|r| r.seq > after)
        .cloned()
        .collect();
    let mut mark = after;
    for r in new {
        mark = mark.max(r.seq);
        let known = g
            .memory
            .lock()
            .ok()
            .and_then(|m| m.get(&r.requester).cloned());
        let (dice, pick) = roll();
        let yes = accepts(kind, known.as_ref(), dice);
        let sent = if yes {
            b.friend_accept(r.requester).await
        } else {
            b.friend_decline(r.requester).await
        };
        match sent {
            Ok(_) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
        if let Ok(mut m) = g.memory.lock() {
            let mem = note(&mut m, r.requester, &r.name, now_s());
            if yes {
                mem.friend = true;
            }
        }
        tracing::info!(target: "playerbots", "{} {} the friend request of {}", b.me().name, if yes { "accepts" } else { "declines" }, r.name);
        let line = if yes {
            accept_line(pick)
        } else {
            decline_line(pick)
        };
        b.say_line(&format!("/w {} {line}", r.name)).await?;
    }
    Ok(mark)
}

/// Greets the friends who came online after `after` (the messenger's joins); at the bot's own login (`login`) the best-liked of
/// the friends online. `chatter` is `bots.party_chatter`. Returns the new mark.
pub async fn greet(
    b: &mut Bot,
    g: &Gate,
    after: u64,
    login: bool,
    chatter: u32,
    roll: &mut (dyn FnMut() -> (f32, u64) + Send),
) -> Result<u64, BotError> {
    let m = b.messenger();
    let mark = m
        .joins
        .iter()
        .map(|j| j.0)
        .max()
        .unwrap_or(after)
        .max(after);
    let mut who: Vec<u32> = m
        .joins
        .iter()
        .filter(|j| j.0 > after)
        .map(|j| j.2)
        .collect();
    if login {
        // the friends online at the bot's login (`FRS_ONLINE` 0), the best-liked one
        let book = g.memory.lock().map(|b| b.clone()).unwrap_or_default();
        if let Some(id) = m
            .friends
            .iter()
            .filter(|(_, f)| f.state == 0)
            .filter_map(|(id, _)| book.get(id).map(|mem| (*id, mem.affinity())))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
        {
            who.push(id);
        }
    }
    for id in who {
        let t = now_s();
        let line = {
            let Ok(book) = g.memory.lock() else { break };
            let Some(mem) = book.get(&id).filter(|m| m.friend && !m.name.is_empty()) else {
                continue;
            };
            let (dice, pick) = roll();
            greeting(mem, t, dice, pick, chatter).map(|l| (mem.name.clone(), l))
        };
        if let Some((name, text)) = line {
            if let Ok(mut book) = g.memory.lock()
                && let Some(mem) = book.get_mut(&id)
            {
                mem.greeted = t;
            }
            b.say_line(&format!("/w {name} {text}")).await?;
        }
    }
    Ok(mark)
}

/// Notes `secs` more in a party with `leader` (and a kill, `killed`), and asks the leader to be friends once it is time
/// ([`asks`]): a real friend request (the player's messenger shows it). Bots are not remembered (`bot`).
pub async fn party_time(
    b: &mut Bot,
    g: &Gate,
    kind: Kind,
    leader: u32,
    secs: u64,
    killed: bool,
    roll: f32,
) -> Result<(), BotError> {
    let name = b
        .players_in_view()
        .into_iter()
        .find(|v| v.id_player == leader)
        .map(|v| v.name)
        .unwrap_or_default();
    let ask = {
        let Ok(mut book) = g.memory.lock() else {
            return Ok(());
        };
        let mem = note(&mut book, leader, &name, now_s());
        mem.party_s += secs;
        if killed {
            mem.kills += 1;
        }
        let ask = asks(kind, mem, roll);
        if mem.party_s >= ASK_AFTER_S && !mem.friend {
            mem.asked = true;
        }
        ask
    };
    if ask {
        tracing::info!(target: "playerbots", "{} asks {name} to be friends", b.me().name);
        match b.friend_request(leader).await {
            Ok(_) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Notes a gift by trade from the player of object `obj`, or a duel with `id_player` (`won` by the bot).
pub fn remember(b: &Bot, g: &Gate, who: Who, what: Deed) {
    let view = b.players_in_view();
    let found = match who {
        Who::Obj(o) => view.into_iter().find(|v| v.obj == o),
        Who::Id(id) => view.into_iter().find(|v| v.id_player == id),
    };
    let Some(v) = found else { return };
    if let Ok(mut book) = g.memory.lock() {
        let mem = note(&mut book, v.id_player, &v.name, now_s());
        match what {
            Deed::Gift => mem.gifts += 1,
            Deed::Duel { won } => {
                mem.duels += 1;
                if won {
                    mem.duels_won += 1;
                }
            }
        }
    }
}

/// Who did it ([`remember`]).
#[derive(Clone, Copy, Debug)]
pub enum Who {
    /// By object id (a trade request).
    Obj(u32),
    /// By character id.
    Id(u32),
}

/// What happened ([`remember`]).
#[derive(Clone, Copy, Debug)]
pub enum Deed {
    /// A trade in which the player gave.
    Gift,
    /// A duel.
    Duel {
        /// The bot won.
        won: bool,
    },
}

/// The leader of the bot's party is a friend it remembers.
pub fn friend_leads(g: &Gate, leader: u32) -> bool {
    g.memory
        .lock()
        .is_ok_and(|m| m.get(&leader).is_some_and(|mem| mem.friend))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_party_makes_friends() {
        let stranger = Memory::default();
        assert!(accepts(Kind::Noob, None, 0.5));
        assert!(!accepts(Kind::Pro, Some(&stranger), 0.5));
        assert!(accepts(Kind::Pro, Some(&stranger), 0.3));
        assert!(accepts(Kind::Casual, None, 0.7));
        let mate = Memory {
            party_s: 1_200,
            kills: 40,
            ..Memory::default()
        };
        assert!(mate.affinity() >= 3.0 - f32::EPSILON);
        assert!(accepts(Kind::Pro, Some(&mate), 0.99));
        assert!(!asks(Kind::Noob, &stranger, 0.0));
        assert!(asks(Kind::Noob, &mate, 0.5));
        let asked = Memory {
            asked: true,
            ..mate.clone()
        };
        assert!(!asks(Kind::Noob, &asked, 0.0));
    }

    /// The user's play test (2026-12-09): a friend made after ten minutes in a party stays for a session, not one more minute.
    #[test]
    fn a_new_friend_plays_on() {
        let day = 20_000u64;
        // a bot out of its play time at `now`, online since ten minutes
        let (i, now) = (0..500u32)
            .flat_map(|i| (0..24).map(move |h| (i, day * DAY_S + h * HOUR_S)))
            .find(|(i, t)| !playing(*i, Kind::Casual, *t))
            .unwrap();
        assert!(!done_playing(i, Kind::Casual, now - 600, now));
        assert!(!done_playing(i, Kind::Casual, now - 2 * HOUR_S + 60, now));
        assert!(
            done_playing(i, Kind::Casual, now - 5 * HOUR_S, now) || playing(i, Kind::Casual, now)
        );
        for k in [Kind::Noob, Kind::Casual, Kind::Pro] {
            let l = session_len(i, k);
            assert!((2 * HOUR_S..=5 * HOUR_S).contains(&l), "{k:?} {l}");
        }
    }

    #[test]
    fn never_mid_fight() {
        // said at frame 0: not before 30 s
        assert!(!leave_now(0, 600, None));
        assert!(leave_now(0, 1_800, None));
        // a fight 5 s ago: it stays; 10 s after the fight it goes
        assert!(!leave_now(0, 3_000, Some(2_700)));
        assert!(leave_now(0, 3_300, Some(2_700)));
        // a fight that goes on and on: 5 minutes at most
        assert!(!leave_now(0, 17_999, Some(17_990)));
        assert!(leave_now(0, 18_000, Some(17_990)));
    }

    #[test]
    fn greetings_wait_half_an_hour() {
        let m = Memory {
            name: "Neo".into(),
            greeted: 1_000,
            ..Memory::default()
        };
        assert_eq!(greeting(&m, 1_000 + 60, 0.0, 1, 100), None);
        assert_eq!(
            greeting(&m, 1_000 + GREET_EVERY_S, 0.0, 1, 100).as_deref(),
            Some("hey neo")
        );
        assert_eq!(greeting(&m, 1_000 + GREET_EVERY_S, 0.0, 1, 0), None);
    }

    /// About a quarter to a third of the bots are in their play time at any hour; ten friends rarely leave a player alone.
    #[test]
    fn play_times_overlap() {
        let kinds = [Kind::Noob, Kind::Casual, Kind::Casual, Kind::Pro];
        let day = 20_000u64;
        let mut share = Vec::new();
        let mut alone = 0;
        for h in 0..24 * 7 {
            let now = day * DAY_S + h * HOUR_S + 1_234;
            let on = (0..400u32)
                .filter(|i| playing(*i, kinds[(*i % 4) as usize], now))
                .count();
            share.push(on as f32 / 400.0);
            // ten friends: bots 0..10
            if (0..10u32).all(|i| !playing(i, kinds[(i % 4) as usize], now)) {
                alone += 1;
            }
        }
        let mean = share.iter().sum::<f32>() / share.len() as f32;
        assert!((0.2..0.45).contains(&mean), "mean online share {mean}");
        assert!(alone < 24 * 7 / 10, "alone {alone} of {} hours", 24 * 7);
        for i in 0..50u32 {
            let now = day * DAY_S + 5_000;
            let next = next_session(i, Kind::Casual, now);
            assert!(next > now && playing(i, Kind::Casual, next));
        }
    }
}
