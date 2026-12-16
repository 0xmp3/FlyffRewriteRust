//! Chat (`notes\actor-messages.md` section 7): everything is `ChatReq{text}`; a line starting with `/` is a command.
//! Each verb settles on the sender's own echo: say (`ChatNtf` from itself), whisper (`Whisper`), party chat
//! (`PartyChat`), shout (`Shout`); refusals: `ReturnSay` (unknown name, yourself), `ErrorParty` (no party), a text
//! (spam, blocked). The receivers' side is read from their own logs.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// Upstream's flood rule (`chat/ingress/spam.rs`): lines closer than 700 ms warn (`TID_GAME_ERROR_CHATTING_*`) and
/// are dropped. 700 ms is 10.5 ticks: the module waits 11 ticks after the previous line, counted from the tick that
/// handled it (the one after the send), like a player who does not type faster than that.
pub const PACE_TICKS: u64 = 12;

#[derive(Default)]
struct ChatState {
    last: Option<u64>,
}

/// Sends `line` and settles on the echo `echo` picks, or a refusal.
fn chat(
    a: &mut Actor<'_>,
    verb: &'static str,
    line: String,
    echo: impl Fn(&crate::Event, u32) -> bool + 'static,
) -> Result<Report, Failure> {
    a.run(verb, move |a| {
        if let Some(last) = a.ext::<ChatState>().last {
            while a.now() < last + PACE_TICKS {
                a.tick()?;
            }
        }
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.ext::<ChatState>().last = Some(start);
        a.send(pb::client_envelope::Msg::ChatReq(pb::ChatReq {
            text: line.clone(),
            shortcut: false,
        }))?;
        let s = a.settle(mark, 20, Some(8), |_, ev| {
            ev.iter().find_map(|e| {
                if echo(e, me) {
                    return Some("sent".to_owned());
                }
                match &e.msg {
                    Msg::ReturnSay(r) => {
                        Some(format!("refused: ReturnSay {} {:?}", r.flag, r.text))
                    }
                    Msg::ErrorParty(p) => Some(format!("refused: ErrorParty {p:?}")),
                    Msg::DefinedText(t) => Some(format!("refused: tid {}", t.tid)),
                    Msg::Say(s) if s.search == 1 => Some("refused: offline".to_owned()),
                    _ => None,
                }
            })
        })?;
        match &s.outcome {
            Outcome::Done(w) if w == "sent" => {}
            o => return Err(a.failure(verb, format!("{line:?}: {o:?}"))),
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"line": line})))
    })
}

/// Says `text` to the players around.
pub fn say(a: &mut Actor<'_>, text: &str) -> Result<Report, Failure> {
    let t = text.to_owned();
    chat(a, "chat.say", t.clone(), move |e, me| {
        e.obj_id == me && matches!(&e.msg, Msg::ChatNtf(c) if c.text.contains(&t))
    })
}

/// Whispers `text` to the character named `to`.
pub fn whisper(a: &mut Actor<'_>, to: &str, text: &str) -> Result<Report, Failure> {
    let t = text.to_owned();
    chat(
        a,
        "chat.whisper",
        format!("/w {to} {text}"),
        move |e, _| matches!(&e.msg, Msg::Whisper(w) if w.text == t),
    )
}

/// Says `text` in party chat.
pub fn party(a: &mut Actor<'_>, text: &str) -> Result<Report, Failure> {
    let t = text.to_owned();
    chat(
        a,
        "chat.party",
        format!("/p {text}"),
        move |e, _| matches!(&e.msg, Msg::PartyChat(p) if p.text == t),
    )
}

/// Shouts `text` (everyone within 255 m).
pub fn shout(a: &mut Actor<'_>, text: &str) -> Result<Report, Failure> {
    let t = text.to_owned();
    chat(
        a,
        "chat.shout",
        format!("/s {text}"),
        move |e, _| matches!(&e.msg, Msg::Shout(s) if s.text.contains(&t)),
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
        args: "text",
        run: verb_say,
    });
    r.register(Verb {
        name: "chat.whisper",
        help: "whisper to a character",
        args: "to: the character name; text",
        run: verb_whisper,
    });
    r.register(Verb {
        name: "chat.party",
        help: "say something in party chat",
        args: "text",
        run: verb_party,
    });
    r.register(Verb {
        name: "chat.shout",
        help: "shout (255 m)",
        args: "text",
        run: verb_shout,
    });
}
