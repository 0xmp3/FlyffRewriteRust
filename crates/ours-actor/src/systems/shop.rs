//! NPC shops (`notes\actor-messages.md` section 5): open (`OpenShopWndReq` -> `OpenShopWndNtf` with the stock tabs,
//! header obj_id = the NPC), buy from the open window (`BuyItem` -> `CreateItem` + gold), sell (`SellItem` -> gold +
//! `UpdateItem`), close (`CloseShopWnd`, no answer). An open window blocks item use, trades and upgrades: close it.
//! Refusals are mostly silent; `TID_GAME_LACKMONEY` / `TID_GAME_LACKSPACE` are texts.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// Ticks of silence that count as a silent refusal.
const QUIET: u32 = 8;
/// `SetPointParam.dst` of gold.
const DST_GOLD: i32 = 10000;

/// One entry of the open window: tab, its id in the tab, item id, count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ware {
    /// Tab 0..3.
    pub tab: i32,
    /// The entry's id in the tab (what `BuyItem` names).
    pub obj_id: u32,
    /// Item id.
    pub item_id: u32,
    /// Stock count.
    pub num: i32,
}

/// The module's state: the wares of the open window (`None` = no window open). Kept here, not as a log index:
/// the log is a ring and drops old events.
#[derive(Default)]
struct ShopState {
    window: Option<Vec<Ware>>,
    /// The tick of the last penya purchase sent.
    last_buy: Option<u64>,
}

/// Ticks between two penya purchases: retail drops one within 500 ms of the last (`__PERIN_BUY_BUG`, B107); 8 ticks
/// at 15 a second are 533 ms.
pub const BUY_TICKS: u64 = 8;

/// The wares of the window the actor has open now (empty when none: closed, or the last open failed).
pub fn wares(a: &Actor<'_>) -> Vec<Ware> {
    a.ext_ref::<ShopState>()
        .and_then(|s| s.window.clone())
        .unwrap_or_default()
}

/// The wares of one `OpenShopWndNtf`.
fn wares_of(w: &pb::OpenShopWndNtf) -> Vec<Ware> {
    w.tabs
        .iter()
        .enumerate()
        .flat_map(|(t, c)| {
            c.items.iter().map(move |i| Ware {
                tab: i32::try_from(t).unwrap_or(0),
                obj_id: i.obj_id,
                item_id: i.item_id,
                num: i.num,
            })
        })
        .collect()
}

/// Success or a failure that gives the texts seen as its reason (texts never end a settle here: an unrelated text
/// must not turn a success into a refusal; `TID_GAME_LACKMONEY` etc. show up as the reason).
fn finish(
    a: &mut Actor<'_>,
    verb: &str,
    s: Settled,
    start: u64,
    mark: usize,
) -> Result<Settled, Failure> {
    if s.done() {
        return Ok(Settled::new(s.outcome, s.ticks, start));
    }
    let texts = a.texts_since(mark);
    let why = if texts.is_empty() {
        "refused silently (nothing came back)".to_owned()
    } else {
        format!("refused: texts {texts:?}")
    };
    Err(a.failure(verb, format!("{why} ({:?})", s.outcome)))
}

/// Opens the shop of NPC `npc` (object id; stand near it first: `travel::to_npc`).
pub fn open(a: &mut Actor<'_>, npc: u32) -> Result<Report, Failure> {
    a.run("shop.open", move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::OpenShopWndReq(
            pb::OpenShopWndReq { npc_obj_id: npc },
        ))?;
        a.ext::<ShopState>().window = None;
        let s = a.settle(mark, 20, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::OpenShopWndNtf(_) if e.obj_id == npc => Some("open".to_owned()),
                _ => None,
            })
        })?;
        let s = finish(a, "shop.open", s, start, mark)?;
        let at = a.log[mark..].iter().find_map(|e| match &e.msg {
            Msg::OpenShopWndNtf(w) if e.obj_id == npc => Some(wares_of(w)),
            _ => None,
        });
        a.ext::<ShopState>().window = at;
        let n = wares(a).len();
        Ok(s.with(json!({"npc": npc, "wares": n})))
    })
}

/// Buys `num` of item `item_id` from the open window (a penya shop: `BuyItem`).
pub fn buy(a: &mut Actor<'_>, item_id: u32, num: i32) -> Result<Report, Failure> {
    buy_as(a, item_id, num, false)
}

/// Buys `num` of item `item_id` from the open window of a Red Chip shop (`BuyChipItem`: the chips pay).
pub fn buy_chip(a: &mut Actor<'_>, item_id: u32, num: i32) -> Result<Report, Failure> {
    buy_as(a, item_id, num, true)
}

fn buy_as(a: &mut Actor<'_>, item_id: u32, num: i32, chips: bool) -> Result<Report, Failure> {
    let verb = if chips { "shop.buy_chip" } else { "shop.buy" };
    let Some(w) = wares(a).into_iter().find(|w| w.item_id == item_id) else {
        return Err(a.failure(
            verb,
            format!("item {item_id} is not in the open window (is one open?)"),
        ));
    };
    a.run(verb, move |a| {
        // retail drops a penya purchase within 500 ms of the last one (`__PERIN_BUY_BUG`, B107): wait it out like a
        // player's second click
        if !chips && let Some(last) = a.ext::<ShopState>().last_buy {
            while a.now() < last + BUY_TICKS {
                a.tick()?;
            }
        }
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        if !chips {
            a.ext::<ShopState>().last_buy = Some(a.now());
        }
        let msg = if chips {
            pb::client_envelope::Msg::BuyChipItem(pb::BuyChipItem {
                tab: w.tab,
                obj_id: w.obj_id,
                num,
                item_id,
            })
        } else {
            pb::client_envelope::Msg::BuyItem(pb::BuyItem {
                tab: w.tab,
                obj_id: w.obj_id,
                num,
                item_id,
            })
        };
        a.send(msg)?;
        let s = a.settle(mark, 20, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::CreateItem(_) if e.obj_id == 0 || e.obj_id == me => Some("bought".to_owned()),
                _ => None,
            })
        })?;
        Ok(finish(a, verb, s, start, mark)?.with(json!({"item": item_id, "num": num})))
    })
}

/// Sells `num` of the held item `obj_id` (storage id) to the open window.
pub fn sell(a: &mut Actor<'_>, obj_id: u32, num: i32) -> Result<Report, Failure> {
    a.run("shop.sell", move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::SellItem(pb::SellItem {
            obj_id,
            num,
        }))?;
        let me = a.obj_id;
        let s = a.settle(mark, 20, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::SetPointParam(p) if p.dst == DST_GOLD && e.obj_id == me => {
                    Some("sold".to_owned())
                }
                _ => None,
            })
        })?;
        Ok(finish(a, "shop.sell", s, start, mark)?.with(json!({"obj_id": obj_id, "num": num})))
    })
}

/// Closes the shop window (the server answers nothing).
pub fn close(a: &mut Actor<'_>) -> Result<Report, Failure> {
    a.run("shop.close", move |a| {
        let start = a.now();
        a.send(pb::client_envelope::Msg::CloseShopWnd(pb::CloseShopWnd {}))?;
        a.ext::<ShopState>().window = None;
        a.tick()?;
        Ok(Settled::new(Outcome::Done("closed".to_owned()), 1, start))
    })
}

fn verb_open(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let n = args::target(a, v, "shop.open", "npc")?;
    open(a, n)
}

fn verb_buy(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let item = args::str(a, v, "shop.buy", "item")?.to_owned();
    let id = a.define(&item)?;
    buy(a, id, i32::try_from(args::u32_or(v, "num", 1)).unwrap_or(1))
}

fn verb_sell(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let item = args::str(a, v, "shop.sell", "item")?.to_owned();
    let h = crate::systems::items::find(a, &item, Some(false))?;
    sell(
        a,
        h.obj_id,
        i32::try_from(args::u32_or(v, "num", 1)).unwrap_or(1),
    )
}

fn verb_close(a: &mut Actor<'_>, _: &Value) -> Result<Report, Failure> {
    close(a)
}

/// Registers `shop.open`, `shop.buy`, `shop.sell`, `shop.close`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "shop.open",
        help: "open an NPC's shop (stand near it)",
        args: const {
            &[Arg::req(
                "npc",
                Kind::Target,
                "object id, or its character.inc key / name (the nearest)",
            )]
        },
        run: verb_open,
    });
    r.register(Verb {
        name: "shop.buy",
        help: "buy from the open shop window",
        args: const {
            &[
                Arg::req("item", Kind::Str, "a define"),
                Arg::opt("num", Kind::Num, "how many (default 1)"),
            ]
        },
        run: verb_buy,
    });
    r.register(Verb {
        name: "shop.sell",
        help: "sell a held item to the open shop window",
        args: const {
            &[
                Arg::req("item", Kind::Str, "a define"),
                Arg::opt("num", Kind::Num, "how many (default 1)"),
            ]
        },
        run: verb_sell,
    });
    r.register(Verb {
        name: "shop.close",
        help: "close the shop window",
        args: &[],
        run: verb_close,
    });
}
