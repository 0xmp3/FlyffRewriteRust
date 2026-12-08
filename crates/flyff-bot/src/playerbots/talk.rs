//! Commands by chat (session 47; the user's design of session 46, `notes/playerbots.md`, "Session 46", item 3): plain words in
//! party chat reach every bot of the party, a whisper (`/w`) or a messenger line (`/say`, which every player may send without
//! adding the bot as a friend) reaches that one bot, and the bot answers in a short line of the era ("k", "omw").
//!
//! The words: follow, stay / stop, attack, heal, buff (me / all), come, rez, leave / go home, and `inv` (from anyone, in a party
//! or not). A party line may name one bot first ("Kirawing stay"). Long lines are chatter, never commands (at most
//! [`MAX_WORDS`] words after the fillers "pls", "now"...).
//!
//! This module only reads and words; the brain acts ([`super::brain`]) and party mode keeps the standing orders
//! ([`super::party::PartyMind`]).

use crate::bot::Bot;
use crate::bot::chat::{Channel, Line};

/// A line with more words than this (fillers dropped) is chatter.
pub const MAX_WORDS: usize = 3;

/// What was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Follow the leader (ends a [`Cmd::Stay`]).
    Follow,
    /// Stand here: no following, no joining fights (fighting back stays).
    Stay,
    /// Fight now: the speaker's monster, else the nearest one by the speaker (the bots pull on this order only).
    Attack,
    /// Heal the speaker.
    Heal,
    /// Buff the speaker, or (`all`) every member.
    Buff {
        /// Every member.
        all: bool,
    },
    /// Come to the speaker.
    Come,
    /// Revive the speaker.
    Rez,
    /// Leave the party (and go back to its own hunting).
    Leave,
    /// Invite the speaker into a party.
    Invite,
}

/// How a command reached the bot: the answer goes back the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// Party chat (`/p`).
    Party,
    /// A whisper (`/w`).
    Whisper,
    /// A messenger line (`/say`).
    Im,
}

/// A command said to the bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    /// What.
    pub cmd: Cmd,
    /// The speaker's name.
    pub from: String,
    /// The speaker's character id (0: not sent with the line, party chat).
    pub from_id: u32,
    /// The speaker's object for party chat (0 otherwise).
    pub from_obj: u32,
    /// How it came.
    pub via: Via,
    /// The fight log's sequence number of the line.
    pub seq: u64,
}

/// Words that change nothing ("heal pls", "follow me now").
const FILLERS: &[&str] = &[
    "pls", "plz", "please", "plx", "now", "asap", "thx", "ty", "thanks", "bot", "bots", "guys",
    "ya", "yo", "hey",
];

/// The command of `words` (lowercase, fillers dropped).
fn command_of(words: &[&str]) -> Option<Cmd> {
    use Cmd::*;
    Some(match words {
        ["follow"] | ["follow", "me"] | ["flw"] | ["folow"] | ["follow", "us"] => Follow,
        ["stay"]
        | ["stop"]
        | ["wait"]
        | ["hold"]
        | ["stay", "here"]
        | ["wait", "here"]
        | ["stop", "attacking"]
        | ["hold", "on"] => Stay,
        ["attack"]
        | ["atk"]
        | ["kill"]
        | ["pull"]
        | ["attack", "that"]
        | ["kill", "it"]
        | ["kill", "that"]
        | ["go"]
        | ["fight"] => Attack,
        ["heal"] | ["heal", "me"] | ["heals"] | ["hp"] | ["need", "heal"] | ["heal", "plz"] => Heal,
        ["buff"]
        | ["buff", "me"]
        | ["buffs"]
        | ["need", "buffs"]
        | ["buff", "me", "up"]
        | ["bufs"] => Buff { all: false },
        ["buff", "all"]
        | ["buff", "us"]
        | ["buff", "party"]
        | ["buff", "everyone"]
        | ["buff", "pt"]
        | ["buffs", "all"] => Buff { all: true },
        ["come"]
        | ["come", "here"]
        | ["come", "to", "me"]
        | ["here"]
        | ["over", "here"]
        | ["c", "here"] => Come,
        ["rez"]
        | ["res"]
        | ["ress"]
        | ["rez", "me"]
        | ["res", "me"]
        | ["ress", "me"]
        | ["revive"]
        | ["revive", "me"] => Rez,
        ["leave"] | ["leave", "party"] | ["go", "home"] | ["dismiss"] | ["leave", "pt"] => Leave,
        ["inv"]
        | ["invite"]
        | ["inv", "me"]
        | ["invite", "me"]
        | ["party"]
        | ["pt"]
        | ["pt", "me"]
        | ["party", "me"]
        | ["pt", "pls"] => Invite,
        _ => return None,
    })
}

/// The command in `text` and the name it is addressed to, if one leads it ("Kirawing stay"). `None`: no command.
pub fn parse(text: &str) -> Option<(Option<String>, Cmd)> {
    // words of letters and digits; the name keeps its case
    let raw: Vec<String> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '!' | '?' | '.' | ':' | ';'))
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '_')
                .to_owned()
        })
        .filter(|w| !w.is_empty())
        .collect();
    let lower: Vec<String> = raw.iter().map(|w| w.to_lowercase()).collect();
    let kept: Vec<usize> = (0..raw.len())
        .filter(|&i| !FILLERS.contains(&lower[i].as_str()))
        .collect();
    if kept.is_empty() || kept.len() > MAX_WORDS + 1 {
        return None;
    }
    let words =
        |from: usize| -> Vec<&str> { kept[from..].iter().map(|&i| lower[i].as_str()).collect() };
    if kept.len() <= MAX_WORDS
        && let Some(c) = command_of(&words(0))
    {
        return Some((None, c));
    }
    // a leading name
    if kept.len() >= 2 {
        let name = raw[kept[0]].clone();
        if let Some(c) = command_of(&words(1)) {
            return Some((Some(name), c));
        }
    }
    None
}

/// The command in `l` when it is said to the bot named `me`: a party line of someone else (to all, or naming it), a whisper or
/// a `/say` to it.
pub fn to_me(l: &Line, me: &str) -> Option<(Via, Cmd)> {
    if l.from.is_empty() || l.from.eq_ignore_ascii_case(me) {
        return None;
    }
    let via = match l.channel {
        Channel::Party => Via::Party,
        Channel::Whisper if l.to.eq_ignore_ascii_case(me) => Via::Whisper,
        // `Say.search` set: the server's answer to a whisper to someone offline, not a line of a player
        Channel::Say if l.to.eq_ignore_ascii_case(me) && l.flag == 0 => Via::Im,
        _ => return None,
    };
    let (name, cmd) = parse(&l.text)?;
    // a party line that names a bot reaches that bot only; a whisper may name it too
    if name.is_some_and(|n| !n.eq_ignore_ascii_case(me)) {
        return None;
    }
    Some((via, cmd))
}

/// The commands said to the bot after sequence number `after`, oldest first; of each speaker only the last one (a player who says
/// "stay" and then "follow" means follow).
pub fn heard(b: &Bot, after: u64) -> Vec<Heard> {
    let me = b.me().name.clone();
    let mut out: Vec<Heard> = Vec::new();
    for l in b.chat_log().lines.iter().filter(|l| l.seq > after) {
        let Some((via, cmd)) = to_me(l, &me) else {
            continue;
        };
        out.retain(|h| !h.from.eq_ignore_ascii_case(&l.from));
        out.push(Heard {
            cmd,
            from: l.from.clone(),
            from_id: l.id_from,
            from_obj: if via == Via::Party { l.obj } else { 0 },
            via,
            seq: l.seq,
        });
    }
    out
}

/// What the bot says back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Will do.
    Ok(Cmd),
    /// It has no Heal.
    NoHeal,
    /// It has no buffs to give.
    NoBuffs,
    /// Out of MP.
    Oom,
    /// It has no Resurrection.
    NoRez,
    /// The speaker is not dead.
    NotDead,
    /// The speaker is not in view.
    CantSee,
    /// A party order from outside its party.
    NotInParty,
    /// `inv` while it is in a party.
    InParty,
    /// `inv` refused: the speaker is in a party (it should invite the bot).
    YouInParty,
    /// A support bot asked to fight.
    Support,
    /// `leave` outside a party.
    NoParty,
    /// "attack", and no monster by the speaker.
    NoTarget,
    /// "buff", and the speaker has every buff it gives.
    HasBuffs,
}

/// Picks one of `lines` by `seed`.
fn pick(lines: &'static [&'static str], seed: u32) -> &'static str {
    lines[seed as usize % lines.len()]
}

/// The line of `a` (2006 chat: short, lower case).
pub fn line(a: Answer, seed: u32) -> &'static str {
    match a {
        Answer::Ok(c) => match c {
            Cmd::Follow => pick(&["k", "ok", "following", "kk"], seed),
            Cmd::Stay => pick(&["k", "ok waiting", "kk", "ok"], seed),
            Cmd::Attack => pick(&["k", "on it", "kk", "ok"], seed),
            Cmd::Heal => pick(&["k", "healin", "ok"], seed),
            Cmd::Buff { .. } => pick(&["k", "buffin", "ok sec", "kk"], seed),
            Cmd::Come => pick(&["omw", "coming", "k omw", "ok"], seed),
            Cmd::Rez => pick(&["rezzing", "k", "sec"], seed),
            Cmd::Leave => pick(&["k cya", "bye all", "cya", "ok bye"], seed),
            Cmd::Invite => pick(&["k", "sent", "ok", "kk"], seed),
        },
        Answer::NoHeal => pick(
            &["i cant heal lol", "no heal sry", "im not an assist"],
            seed,
        ),
        Answer::NoBuffs => pick(&["got no buffs", "no buffs sry", "i dont have buffs"], seed),
        Answer::Oom => pick(&["oom", "no mp", "oom sec"], seed),
        Answer::NoRez => pick(&["no rez sry", "cant rez", "i dont have rez"], seed),
        Answer::NotDead => pick(&["ur not dead lol", "?", "ur alive"], seed),
        Answer::CantSee => pick(&["where r u", "cant see u", "where?"], seed),
        Answer::NotInParty => pick(
            &["inv me first", "we r not in a party", "pt me first"],
            seed,
        ),
        Answer::InParty => pick(
            &["already in a party", "im in a pt sry", "busy in a party"],
            seed,
        ),
        Answer::YouInParty => pick(
            &["ur in a party, inv me", "u inv me", "invite me then"],
            seed,
        ),
        Answer::Support => pick(
            &[
                "im support, i heal",
                "i only heal and buff",
                "im the healer lol",
            ],
            seed,
        ),
        Answer::NoParty => pick(&["im not in a party", "?", "not in a pt"], seed),
        Answer::NoTarget => pick(&["attack what?", "nothing here", "?"], seed),
        Answer::HasBuffs => pick(
            &["u have all my buffs", "already buffed u", "ur buffed"],
            seed,
        ),
    }
}

/// Says `text` back the way `h` came.
pub async fn reply(b: &mut Bot, h: &Heard, text: &str) -> Result<(), crate::bot::BotError> {
    let line = match h.via {
        Via::Party => format!("/p {text}"),
        Via::Whisper => format!("/w {} {text}", h.from),
        Via::Im => format!("/say {} {text}", h.from),
    };
    b.say_line(&line).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_of(channel: Channel, from: &str, to: &str, text: &str) -> Line {
        Line {
            seq: 1,
            frame: 1,
            channel,
            from: from.into(),
            to: to.into(),
            text: text.into(),
            obj: 0,
            flag: 0,
            id_from: 7,
        }
    }

    #[test]
    fn plain_words_are_commands() {
        assert_eq!(parse("follow"), Some((None, Cmd::Follow)));
        assert_eq!(parse("Follow me pls!"), Some((None, Cmd::Follow)));
        assert_eq!(parse("stop"), Some((None, Cmd::Stay)));
        assert_eq!(parse("heal me plz"), Some((None, Cmd::Heal)));
        assert_eq!(parse("buff all"), Some((None, Cmd::Buff { all: true })));
        assert_eq!(parse("buff"), Some((None, Cmd::Buff { all: false })));
        assert_eq!(parse("go home"), Some((None, Cmd::Leave)));
        assert_eq!(parse("inv"), Some((None, Cmd::Invite)));
        assert_eq!(parse("rez me"), Some((None, Cmd::Rez)));
        assert_eq!(parse("come here"), Some((None, Cmd::Come)));
    }

    #[test]
    fn chatter_is_no_command() {
        assert_eq!(parse("k"), None);
        assert_eq!(parse("brb pots"), None);
        assert_eq!(parse("i will follow you anywhere my friend"), None);
        assert_eq!(parse("lol"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn a_leading_name_picks_one_bot() {
        assert_eq!(
            parse("Kirawing32 stay"),
            Some((Some("Kirawing32".into()), Cmd::Stay))
        );
        let l = line_of(Channel::Party, "Neo", "", "kirawing32 stay");
        assert_eq!(to_me(&l, "Kirawing32"), Some((Via::Party, Cmd::Stay)));
        assert_eq!(to_me(&l, "Other"), None);
    }

    #[test]
    fn only_lines_to_the_bot_count() {
        let w = line_of(Channel::Whisper, "Neo", "Bot1", "inv");
        assert_eq!(to_me(&w, "Bot1"), Some((Via::Whisper, Cmd::Invite)));
        assert_eq!(to_me(&w, "Bot2"), None);
        let im = line_of(Channel::Say, "Neo", "bot1", "follow");
        assert_eq!(to_me(&im, "Bot1"), Some((Via::Im, Cmd::Follow)));
        // its own party line, a shout
        assert_eq!(
            to_me(&line_of(Channel::Party, "Bot1", "", "follow"), "Bot1"),
            None
        );
        assert_eq!(
            to_me(&line_of(Channel::Shout, "Neo", "", "follow"), "Bot1"),
            None
        );
        // the offline answer of a whisper
        let mut off = im.clone();
        off.flag = 1;
        assert_eq!(to_me(&off, "Bot1"), None);
    }
}
