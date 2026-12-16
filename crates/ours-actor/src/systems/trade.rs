//! Trade between two players (`notes\actor-messages.md` section 6). Ids are **object ids** here.
//!
//! Each verb is one actor's action settled on its own messages:
//! request (silent for the requester on success: "sent" unless refused) -> accept (`TradeNtf`) -> put items / gold
//! (`TradePutNtf` / `TradePutGoldNtf`) -> OK each (`TradeOkNtf`, the second gets `TradeLastConfirm`) -> confirm each
//! (`TradeLastConfirmOk`, the second gets `TradeConsent` = done). Any change to either inventory cancels a running
//! trade (upstream's per-tick check): set up the bags first.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;
use flyff_proto::pb::server_msg::Msg;
use serde_json::Value;

/// Ticks a request that answers nothing on success waits for a refusal.
const QUIET: u32 = 6;

/// The hard refusals of a trade step (its own messages). Texts are not among them: an unrelated text must not turn
/// a success into a refusal; they are the reason given when the success does not come.
fn refusal(e: &crate::Event) -> Option<String> {
    match &e.msg {
        Msg::TradeCancelNtf(c) => Some(format!("refused: TradeCancelNtf mode {}", c.mode)),
        Msg::ConfirmTradeCancelNtf(_) => Some("refused: declined".to_owned()),
        Msg::TradePutError(_) => Some("refused: TradePutError".to_owned()),
        _ => None,
    }
}

/// Sends `msg` and settles on `done` (a success event) or a hard refusal. `quiet_ok`: success shows only on the
/// other side (the request): the step waits a fixed [`QUIET`] ticks for a refusal (any text counts as one here,
/// nothing else is expected) and then reports "sent (unconfirmed)": a silent refusal (a busy or duelling target)
/// looks the same, so check the other side's log (`ConfirmTradeNtf`).
fn step(
    a: &mut Actor<'_>,
    verb: &'static str,
    msg: Out,
    quiet_ok: bool,
    done: impl Fn(&crate::Event) -> Option<String> + 'static,
) -> Result<Report, Failure> {
    a.run(verb, move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(msg)?;
        if quiet_ok {
            let s = a.settle(mark, QUIET, None, |_, ev| {
                ev.iter().find_map(|e| {
                    refusal(e).or_else(|| match &e.msg {
                        Msg::DefinedText(t) => Some(format!("refused: tid {}", t.tid)),
                        _ => None,
                    })
                })
            })?;
            if let Outcome::Done(why) = s.outcome {
                return Err(a.failure(verb, why));
            }
            return Ok(Settled::new(
                Outcome::Done("sent (unconfirmed)".to_owned()),
                s.ticks,
                start,
            ));
        }
        let s = a.settle(mark, 30, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| done(e).or_else(|| refusal(e)))
        })?;
        match &s.outcome {
            Outcome::Done(w) if !w.starts_with("refused") => {
                Ok(Settled::new(s.outcome, s.ticks, start))
            }
            o => {
                let texts = a.texts_since(mark);
                Err(a.failure(verb, format!("{o:?}; texts {texts:?}")))
            }
        }
    })
}

/// Asks the player `target` (object id) to trade.
pub fn request(a: &mut Actor<'_>, target: u32) -> Result<Report, Failure> {
    step(
        a,
        "trade.request",
        Out::ConfirmTradeReq(pb::ConfirmTradeReq { target }),
        true,
        |_| None,
    )
}

/// Accepts the trade request of `requester` (object id); settles on `TradeNtf`.
pub fn accept(a: &mut Actor<'_>, requester: u32) -> Result<Report, Failure> {
    step(
        a,
        "trade.accept",
        Out::TradeReq(pb::TradeReq { requester }),
        false,
        |e| matches!(e.msg, Msg::TradeNtf(_)).then(|| "trading".to_owned()),
    )
}

/// Puts `num` of the held item `obj_id` (storage id) into trade slot `slot` (0..24).
pub fn put(a: &mut Actor<'_>, slot: u32, obj_id: u32, num: i32) -> Result<Report, Failure> {
    let me = a.obj_id;
    let msg = Out::TradePutReq(pb::TradePutReq {
        slot,
        item_type: 0,
        obj_id,
        num,
    });
    step(a, "trade.put", msg, false, move |e| {
        matches!(&e.msg, Msg::TradePutNtf(p) if e.obj_id == me && p.slot == slot)
            .then(|| "put".to_owned())
    })
}

/// Adds `gold` to the actor's side.
pub fn put_gold(a: &mut Actor<'_>, gold: u32) -> Result<Report, Failure> {
    let me = a.obj_id;
    step(
        a,
        "trade.gold",
        Out::TradePutGoldReq(pb::TradePutGoldReq { gold }),
        false,
        move |e| {
            matches!(e.msg, Msg::TradePutGoldNtf(_) if e.obj_id == me)
                .then(|| "gold put".to_owned())
        },
    )
}

/// Presses OK (the first OK: `TradeOkNtf`; the second: `TradeLastConfirm`).
pub fn ok(a: &mut Actor<'_>) -> Result<Report, Failure> {
    step(
        a,
        "trade.ok",
        Out::TradeOkReq(pb::TradeOkReq {}),
        false,
        |e| match e.msg {
            Msg::TradeOkNtf(_) => Some("ok".to_owned()),
            Msg::TradeLastConfirm(_) => Some("both ok".to_owned()),
            _ => None,
        },
    )
}

/// Confirms (the first: `TradeLastConfirmOk`; the second commits: `TradeConsent`).
pub fn confirm(a: &mut Actor<'_>) -> Result<Report, Failure> {
    step(
        a,
        "trade.confirm",
        Out::TradeConfirm(pb::TradeConfirm {}),
        false,
        |e| match e.msg {
            Msg::TradeConsent(_) => Some("done".to_owned()),
            Msg::TradeLastConfirmOk(_) => Some("confirmed".to_owned()),
            _ => None,
        },
    )
}

/// Cancels the running trade; settles on `TradeCancelNtf`.
pub fn cancel(a: &mut Actor<'_>) -> Result<Report, Failure> {
    a.run("trade.cancel", move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(Out::TradeCancelReq(pb::TradeCancelReq { mode: 0 }))?;
        let s = a.settle(mark, 30, Some(QUIET), |_, ev| {
            ev.iter()
                .any(|e| matches!(e.msg, Msg::TradeCancelNtf(_)))
                .then(|| "cancelled".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure(
                "trade.cancel",
                "no TradeCancelNtf (no trade running?)".to_owned(),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start))
    })
}

fn verb_request(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = args::target(a, v, "trade.request", "target")?;
    request(a, t)
}

fn verb_accept(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let r = if v.get("requester").is_some_and(|x| !x.is_null()) {
        args::target(a, v, "trade.accept", "requester")?
    } else {
        // only a request still open: none once a trade opened or a request was cancelled after it, none older
        // than the request's life (`gameplay.invite_ttl_s`)
        let oldest = a
            .now()
            .saturating_sub(crate::systems::party::INVITE_TTL_TICKS);
        a.log
            .iter()
            .rev()
            .find_map(|e| match e.msg {
                Msg::TradeNtf(_) | Msg::TradeCancelNtf(_) | Msg::ConfirmTradeCancelNtf(_) => {
                    Some(None)
                }
                Msg::ConfirmTradeNtf(_) => Some((e.tick >= oldest).then_some(e.obj_id)),
                _ => None,
            })
            .flatten()
            .ok_or_else(|| {
                a.failure(
                    "trade.accept",
                    "no trade request received (and no requester given)".to_owned(),
                )
            })?
    };
    accept(a, r)
}

fn verb_put(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let item = args::str(a, v, "trade.put", "item")?.to_owned();
    let h = crate::systems::items::find(a, &item, Some(false))?;
    let num = i32::try_from(args::u32_or(v, "num", 1)).unwrap_or(1);
    put(a, args::u32_or(v, "slot", 0), h.obj_id, num)
}

fn verb_gold(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let g = args::u32(a, v, "trade.gold", "gold")?;
    put_gold(a, g)
}

fn verb_ok(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    ok(a)
}

fn verb_confirm(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    confirm(a)
}

fn verb_cancel(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    cancel(a)
}

/// Registers the trade steps.
pub fn register(r: &mut Registry) {
    let none: &[Arg] = &[];
    r.register(Verb {
        name: "trade.request",
        help: "ask a player to trade",
        args: const {
            &[Arg::req(
                "target",
                Kind::Target,
                "the other player: object id or name",
            )]
        },
        run: verb_request,
    });
    r.register(Verb {
        name: "trade.accept",
        help: "accept a trade request",
        args: const {
            &[Arg::opt(
                "requester",
                Kind::Target,
                "the requesting player: object id or name (default: the last request received)",
            )]
        },
        run: verb_accept,
    });
    r.register(Verb {
        name: "trade.put",
        help: "put a held item into the trade",
        args: const {
            &[
                Arg::req("item", Kind::Str, "a define"),
                Arg::opt("num", Kind::Num, "how many (default 1)"),
                Arg::opt("slot", Kind::Num, "trade slot 0..24 (default 0)"),
            ]
        },
        run: verb_put,
    });
    r.register(Verb {
        name: "trade.gold",
        help: "put gold into the trade",
        args: const { &[Arg::req("gold", Kind::Num, "how much")] },
        run: verb_gold,
    });
    r.register(Verb {
        name: "trade.ok",
        help: "press OK",
        args: none,
        run: verb_ok,
    });
    r.register(Verb {
        name: "trade.confirm",
        help: "confirm (the second confirm completes)",
        args: none,
        run: verb_confirm,
    });
    r.register(Verb {
        name: "trade.cancel",
        help: "cancel the running trade",
        args: none,
        run: verb_cancel,
    });
}
