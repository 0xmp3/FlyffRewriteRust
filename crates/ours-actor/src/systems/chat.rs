//! Chat (`notes\actor-messages.md` section 7): everything is `ChatReq{text}`; a line starting with `/` is a command.
//! Each verb settles on the sender's own echo: say (`ChatNtf` from itself), whisper (`Whisper`), party chat
//! (`PartyChat`), shout (`Shout`), each matched on the speaker; refusals: `ReturnSay` (unknown name, yourself),
//! `ErrorParty` (no party), else no echo (the texts seen are the reason). The receivers' side is read from their logs.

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
}
