//! Chat (`notes\actor-messages.md` section 7): everything is `ChatReq{text}`; a line starting with `/` is a command.
//! Each verb settles on the sender's own echo: say (`ChatNtf` from itself), whisper (`Whisper`), party chat
//! (`PartyChat`), shout (`Shout`), each matched on the speaker; refusals: `ReturnSay` (unknown name, yourself),
//! `ErrorParty` (no party), else no echo (the texts seen are the reason). The receivers' side: every chat and system
//! line an actor receives is folded into its chat log as it arrives ([`fold`]) and read with [`read`] /
//! `chat.read` (since the last read, filtered, optionally waiting for an answer).

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// Upstream's flood rule (`chat/ingress/spam.rs`, retail's `WndManager.cpp`): a say or shout closer than 700 ms to the
/// previous one is dropped with a warning; one 700..1000 ms after it is sent but counts a warning, and two such
/// warnings ban the speaker for 180 s; the same text again within 2000 ms is dropped. So the module waits at least
/// 1000 ms between lines (15 ticks from the tick that handled the previous one, i.e. 17 from its send, one spare)
/// and 2000 ms (31, i.e. 32 from the send) before repeating a text. Whispers and party chat skip the check; they
/// are paced the same, which costs nothing in a test.
pub const PACE_TICKS: u64 = 17;
/// The wait before the same text again.
pub const SAME_TEXT_TICKS: u64 = 32;

#[derive(Default)]
struct ChatState {
    last: Option<(u64, String)>,
}

/// Sends `line` and settles on the sender's own echo (`echo(event, my obj id, my name)`: matched on the speaker,
/// not the text, which the server may cut or filter), or a hard refusal (`ReturnSay`, `ErrorParty`, offline).
/// Texts (`DefinedText`) never end the settle: an unrelated text must not turn a success into a refusal; when no
/// echo comes, the texts seen are the reason given.
fn chat(
    a: &mut Actor<'_>,
    verb: &'static str,
    line: String,
    echo: impl Fn(&crate::Event, u32, &str) -> bool + 'static,
) -> Result<Report, Failure> {
    a.run(verb, move |a| {
        if let Some((last, text)) = a.ext::<ChatState>().last.clone() {
            let wait = if text == line {
                SAME_TEXT_TICKS
            } else {
                PACE_TICKS
            };
            while a.now() < last + wait {
                a.tick()?;
            }
        }
        let start = a.now();
        let mark = a.log.len();
        let (me, name) = (a.obj_id, a.name.clone());
        a.ext::<ChatState>().last = Some((start, line.clone()));
        a.send(pb::client_envelope::Msg::ChatReq(pb::ChatReq {
            text: line.clone(),
            shortcut: false,
        }))?;
        let s = a.settle(mark, 20, Some(8), |_, ev| {
            ev.iter().find_map(|e| {
                if echo(e, me, &name) {
                    return Some("sent".to_owned());
                }
                match &e.msg {
                    Msg::ReturnSay(r) => {
                        Some(format!("refused: ReturnSay {} {:?}", r.flag, r.text))
                    }
                    Msg::ErrorParty(p) => Some(format!("refused: ErrorParty {p:?}")),
                    Msg::Say(s) if s.search == 1 => Some("refused: offline".to_owned()),
                    _ => None,
                }
            })
        })?;
        match &s.outcome {
            Outcome::Done(w) if w == "sent" => {}
            o => {
                let texts = a.texts_since(mark);
                return Err(a.failure(verb, format!("{line:?}: {o:?}; texts {texts:?}")));
            }
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"line": line})))
    })
}

/// Says `text` to the players around (the echo is our own `ChatNtf`).
pub fn say(a: &mut Actor<'_>, text: &str) -> Result<Report, Failure> {
    chat(a, "chat.say", text.to_owned(), |e, me, _| {
        e.obj_id == me && matches!(e.msg, Msg::ChatNtf(_))
    })
}

/// Whispers `text` to the character named `to` (the echo is a `Whisper` from us).
pub fn whisper(a: &mut Actor<'_>, to: &str, text: &str) -> Result<Report, Failure> {
    chat(
        a,
        "chat.whisper",
        format!("/w {to} {text}"),
        |e, _, name| matches!(&e.msg, Msg::Whisper(w) if w.from == name),
    )
}

/// Says `text` in party chat (the echo is a `PartyChat` from us).
pub fn party(a: &mut Actor<'_>, text: &str) -> Result<Report, Failure> {
    chat(
        a,
        "chat.party",
        format!("/p {text}"),
        |e, me, _| matches!(&e.msg, Msg::PartyChat(p) if p.obj_id == me),
    )
}

/// Shouts `text`, everyone within 255 m (the echo is a `Shout` from us).
pub fn shout(a: &mut Actor<'_>, text: &str) -> Result<Report, Failure> {
    chat(
        a,
        "chat.shout",
        format!("/s {text}"),
        |e, me, _| matches!(&e.msg, Msg::Shout(s) if s.obj_id == me),
    )
}

/// How many received lines an actor keeps (oldest dropped first; `chat.read` says when lines were lost).
pub const KEEP_LINES: usize = 500;
/// Live ticks per second (`chat.read`'s `wait_s`).
const TICKS_PER_S: u32 = 15;
/// The longest `chat.read` wait: the actor's thread is busy for it (a tool call cannot be cancelled).
pub const MAX_WAIT_S: u32 = 300;

/// One line the actor received: chat (say, whisper, party, shout, message) or a system line (the server's texts,
/// notices, captions), folded as it arrives so it outlives the event log's ring.
#[derive(Clone, Debug)]
pub struct Line {
    /// Its number (1, 2, ...): `chat.read {since}` takes the last one seen.
    pub seq: u64,
    /// The tick it arrived in.
    pub tick: u64,
    /// `say`, `whisper`, `party`, `shout`, `message`, `system`, `notice`, `caption`.
    pub kind: &'static str,
    /// The speaker (empty for system lines).
    pub from: String,
    /// Whisper / message: the addressee.
    pub to: String,
    /// The text as sent; a server text (`DefinedText`) is filled in when read.
    pub text: String,
    /// A server text's id and arguments (`DefinedText`).
    pub tid: Option<(i32, Vec<String>)>,
    /// The actor's own line (its echo).
    pub mine: bool,
}

#[derive(Default)]
struct ChatLog {
    lines: std::collections::VecDeque<Line>,
    /// The last seq given out.
    last: u64,
    /// The last seq `chat.read` returned (the default `since`).
    read: u64,
}

/// Folds a received chat or system line into the actor's chat log (`systems::observe`).
pub(crate) fn fold(a: &mut Actor<'_>, e: &crate::Event) {
    let me = a.obj_id;
    let line = |kind, from: &str, to: &str, text: &str| {
        (kind, from.to_owned(), to.to_owned(), text.to_owned(), None)
    };
    // a server text by its define, filled in when read (the TID numbers are the loaded data's)
    let data = a.host().data();
    let text_of = |name: &str, args: Vec<String>| {
        let tid = data.defines.get(name).unwrap_or(-1);
        (
            "system",
            String::new(),
            String::new(),
            String::new(),
            Some((tid, args)),
        )
    };
    let (kind, from, to, text, tid) = match &e.msg {
        Msg::ChatNtf(c) => {
            let from = if e.obj_id == me {
                a.name.clone()
            } else {
                crate::systems::world::name_of(a, e.obj_id)
                    .unwrap_or_else(|| format!("#{}", e.obj_id))
            };
            // a leading `/` or `!` is a speech balloon or an emoticon (NPCs, monsters), not a chat-log line
            let kind = if c.text.starts_with(['/', '!']) {
                "balloon"
            } else {
                "say"
            };
            line(kind, &from, "", &c.text)
        }
        Msg::Whisper(w) => line("whisper", &w.from, &w.to, &w.text),
        Msg::PartyChat(p) => line("party", &p.name, "", &p.text),
        Msg::GuildChat(g) => line("guild", &g.name, "", &g.text),
        Msg::Shout(s) => line("shout", &s.name, "", &s.text),
        // `search` set: the whisper's / message's target is not online (the server's answer, no text)
        Msg::Say(s) if s.search != 0 => line("system", "", &s.to, "the player is not online"),
        Msg::Say(s) => line("message", &s.from, &s.to, &s.text),
        Msg::ReturnSay(r) => match r.flag {
            1 => line("system", "", "", &r.text),
            2 => text_of("TID_GAME_MSGNOTTRANSELF", Vec::new()),
            _ => text_of("TID_GAME_MSGNOTEXIST", vec![r.text.clone()]),
        },
        // a request refused by the other player (`chat.proto` BlockNtf: whisper, messenger, trade ...)
        Msg::BlockNtf(b) => {
            let name = match b.gu {
                1 => "TID_GAME_MSGCHATDENY",
                2 => "TID_GAME_MSGDENY",
                3 => "TID_GAME_TRADEDENY",
                4 => "TID_GAME_REPAIR_NOTTRADE",
                5 => "TID_GAME_YETTRADE",
                6 => "TID_GAME_YETFRIEND",
                7 => "TID_GAME_YETPARTY",
                8 => "TID_GAME_TRADELIMITPC",
                _ => "",
            };
            text_of(name, vec![b.name.clone()])
        }
        Msg::DefinedText(t) => (
            "system",
            String::new(),
            String::new(),
            String::new(),
            Some((t.tid, t.args.clone())),
        ),
        Msg::Text(t) => line("system", "", "", &t.text),
        Msg::SystemNotice(n) => line("notice", "", "", &n.text),
        Msg::WorldMsg(w) => line("notice", "", "", &w.text),
        Msg::EventMessage(m) => line("notice", "", "", &m.text),
        Msg::Caption(c) => line("caption", "", "", &c.text),
        _ => return,
    };
    let mine = kind != "system"
        && kind != "notice"
        && kind != "caption"
        && (from.eq_ignore_ascii_case(&a.name) || (kind == "say" && e.obj_id == me));
    let tick = e.tick;
    let log = a.ext::<ChatLog>();
    log.last += 1;
    log.lines.push_back(Line {
        seq: log.last,
        tick,
        kind,
        from,
        to,
        text,
        tid,
        mine,
    });
    while log.lines.len() > KEEP_LINES {
        log.lines.pop_front();
    }
}

/// The length of a conversion at the start of `s` (just after a `%`), as the client's `formatTemplate` matches it
/// (`web/src/features/common/text.ts`: `%(?:%|[-+ #0]*\d*(?:\.\d+)?(?:I64|ll|l|h)?[sducfxXi])`), or `None` when
/// the `%` starts no conversion (the client then leaves it as text: "50% off").
fn conversion_len(s: &[u8]) -> Option<usize> {
    let mut i = 0;
    while s.get(i).is_some_and(|c| b"-+ #0".contains(c)) {
        i += 1;
    }
    while s.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if s.get(i) == Some(&b'.') && s.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    for len in [&b"I64"[..], b"ll", b"l", b"h"] {
        if s[i..].starts_with(len) {
            i += len.len();
            break;
        }
    }
    s.get(i)
        .is_some_and(|c| b"sducfxXi".contains(c))
        .then_some(i + 1)
}

/// `GETTEXT` with its `%s` / `%d` ... filled by `args` in order, exactly as the client's `formatTemplate` does
/// (`%%` is `%`; a missing argument is empty; a `%` that starts no conversion stays).
fn fill(template: &str, args: &[String]) -> String {
    let b = template.as_bytes();
    let mut out = String::new();
    let mut args = args.iter();
    let (mut i, mut from) = (0, 0);
    while i < b.len() {
        if b[i] != b'%' {
            i += 1;
            continue;
        }
        let rest = &b[i + 1..];
        let (n, with) = if rest.first() == Some(&b'%') {
            (1, "%")
        } else if let Some(n) = conversion_len(rest) {
            (n, args.next().map_or("", String::as_str))
        } else {
            i += 1;
            continue;
        };
        // `%` and the conversion are ASCII: the slices stay on char boundaries
        out.push_str(&template[from..i]);
        out.push_str(with);
        i += 1 + n;
        from = i;
    }
    out.push_str(&template[from..]);
    out
}

/// What [`read`] asks for.
#[derive(Clone, Debug, Default)]
pub struct ReadQuery {
    /// Lines after this seq; `None` = after the last `read` (0 at first: everything kept).
    pub since: Option<u64>,
    /// Only these kinds (empty = all).
    pub kinds: Vec<String>,
    /// Only lines from this speaker (no case).
    pub from: Option<String>,
    /// When nothing matching from SOMEONE ELSE is there yet, wait up to this many ticks for it.
    pub wait_ticks: u32,
}

impl ReadQuery {
    fn wants(&self, since: u64, l: &Line) -> bool {
        l.seq > since
            && (self.kinds.is_empty() || self.kinds.iter().any(|k| k.eq_ignore_ascii_case(l.kind)))
            && self
                .from
                .as_deref()
                .is_none_or(|f| f.eq_ignore_ascii_case(&l.from))
    }
}

/// The lines received since `q.since` (or the last read) that match, oldest first, as JSON, waiting up to
/// `q.wait_ticks` for one from someone else when none is there. An unfiltered read moves the read mark to the
/// newest line; a read by kind or speaker leaves it (the lines it skipped stay unread for the next plain read).
pub fn read(a: &mut Actor<'_>, q: &ReadQuery) -> Result<Value, Failure> {
    a.drain()?;
    let since = q
        .since
        .unwrap_or_else(|| a.ext_ref::<ChatLog>().map_or(0, |l| l.read));
    let heard = |a: &Actor<'_>| {
        a.ext_ref::<ChatLog>()
            .is_some_and(|l| l.lines.iter().any(|l| !l.mine && q.wants(since, l)))
    };
    // the wait reads the folded chat log, not the event log: a long wait on a busy map outlives the event ring
    let start = a.now();
    let end = start + u64::from(q.wait_ticks.min(MAX_WAIT_S * TICKS_PER_S));
    while !heard(a) && a.now() < end {
        a.tick()?;
    }
    let waited = a.now() - start;
    let data = a.host().data();
    let log = a.ext::<ChatLog>();
    let oldest = log.lines.front().map_or(log.last + 1, |l| l.seq);
    let lines: Vec<Value> = log
        .lines
        .iter()
        .filter(|l| q.wants(since, l))
        .map(|l| {
            let mut j = json!({"seq": l.seq, "tick": l.tick, "kind": l.kind, "from": l.from, "text": l.text});
            if !l.to.is_empty() {
                j["to"] = json!(l.to);
            }
            if l.mine {
                j["mine"] = json!(true);
            }
            if let Some((tid, args)) = &l.tid {
                let template = u32::try_from(*tid).map_or("error", |t| data.texts.get(t));
                j["text"] = json!(fill(template, args));
                j["tid"] = json!(tid);
                if let Some(n) = data.defines.name_of("TID_", *tid) {
                    j["tid_name"] = json!(n);
                }
                if !args.is_empty() {
                    j["args"] = json!(args);
                }
            }
            j
        })
        .collect();
    if q.kinds.is_empty() && q.from.is_none() {
        log.read = log.read.max(log.last);
    }
    Ok(json!({
        "lines": lines,
        "next": log.last,
        "lost": since + 1 < oldest && since < log.last,
        "waited_ticks": waited,
    }))
}

fn verb_read(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let start = a.now();
    let list = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(|s| {
                s.split(',')
                    .map(|x| x.trim().to_owned())
                    .filter(|x| !x.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };
    let q = ReadQuery {
        // numbers may come as floats from a JSON client (`2.0`, `0.5`)
        since: v
            .get("since")
            .and_then(Value::as_f64)
            .map(|s| s.max(0.0) as u64),
        kinds: list("kinds"),
        from: v.get("from").and_then(Value::as_str).map(str::to_owned),
        wait_ticks: v.get("wait_s").and_then(Value::as_f64).map_or(0, |s| {
            (s.clamp(0.0, f64::from(MAX_WAIT_S)) * f64::from(TICKS_PER_S)).ceil() as u32
        }),
    };
    let r = read(a, &q)?;
    let n = r["lines"].as_array().map_or(0, Vec::len);
    Ok(Report::new(
        "chat.read",
        Settled::new(Outcome::Done(format!("{n} lines")), 0, start).with(r),
        crate::diff::Diff::default(),
    ))
}

fn text_arg(a: &Actor<'_>, v: &Value, verb: &str) -> Result<String, Failure> {
    args::str(a, v, verb, "text").map(str::to_owned)
}

fn verb_say(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = text_arg(a, v, "chat.say")?;
    say(a, &t)
}

fn verb_whisper(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let to = args::str(a, v, "chat.whisper", "to")?.to_owned();
    let t = text_arg(a, v, "chat.whisper")?;
    whisper(a, &to, &t)
}

fn verb_party(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = text_arg(a, v, "chat.party")?;
    party(a, &t)
}

fn verb_shout(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = text_arg(a, v, "chat.shout")?;
    shout(a, &t)
}

/// Registers `chat.say`, `chat.whisper`, `chat.party`, `chat.shout`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "chat.say",
        help: "say something to the players around",
        args: const { &[Arg::req("text", Kind::Str, "what to say")] },
        run: verb_say,
    });
    r.register(Verb {
        name: "chat.whisper",
        help: "whisper to a character",
        args: const {
            &[
                Arg::req("to", Kind::Str, "the character name"),
                Arg::req("text", Kind::Str, "what to say"),
            ]
        },
        run: verb_whisper,
    });
    r.register(Verb {
        name: "chat.party",
        help: "say something in party chat",
        args: const { &[Arg::req("text", Kind::Str, "what to say")] },
        run: verb_party,
    });
    r.register(Verb {
        name: "chat.shout",
        help: "shout (255 m)",
        args: const { &[Arg::req("text", Kind::Str, "what to say")] },
        run: verb_shout,
    });
    r.register(Verb {
        name: "chat.read",
        help: "what the actor has received since the last read: chat (say, whisper, party, shout, message) and \
               system lines (server texts filled in, notices); its own lines marked mine. Optionally wait for a \
               line from someone else",
        args: const {
            &[
                Arg::opt("since", Kind::Num, "lines after this seq (default: since the last read)"),
                Arg::opt("kinds", Kind::Str, "only these kinds, comma-separated (say,whisper,party,shout,message,system,notice,caption)"),
                Arg::opt("from", Kind::Str, "only lines from this speaker"),
                Arg::opt("wait_s", Kind::Num, "if nothing matching from someone else is there yet, wait up to this many seconds"),
            ]
        },
        run: verb_read,
    });
}

#[cfg(test)]
mod tests {
    use super::fill;

    #[test]
    fn fill_puts_the_args_in_order() {
        let a = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(fill("%s hits %d", &a(&["Buddy", "5"])), "Buddy hits 5");
        assert_eq!(fill("%-3d%% of %.1f", &a(&["7", "2.5"])), "7% of 2.5");
        assert_eq!(fill("missing %s", &[]), "missing ");
        assert_eq!(fill("ends with %", &[]), "ends with %");
        // as the client: a `%` that starts no conversion stays text and takes no argument
        assert_eq!(fill("50% off for %s", &a(&["you"])), "50% off for you");
        assert_eq!(fill("100%.", &a(&["x"])), "100%.");
        assert_eq!(fill("%I64d gold, %lld", &a(&["5", "6"])), "5 gold, 6");
        assert_eq!(fill("%#x", &a(&["ff"])), "ff");
        assert_eq!(fill("Ünïcode %s ✓", &a(&["ok"])), "Ünïcode ok ✓");
    }
}
