//! NPC shops (`notes\actor-messages.md` section 5): open (`OpenShopWndReq` -> `OpenShopWndNtf` with the stock tabs,
//! header obj_id = the NPC), buy from the open window (`BuyItem` -> `CreateItem` + gold), sell (`SellItem` -> gold +
//! `UpdateItem`), close (`CloseShopWnd`, no answer). An open window blocks item use, trades and upgrades: close it.
//! Refusals are mostly silent; `TID_GAME_LACKMONEY` / `TID_GAME_LACKSPACE` are texts.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Registry, Verb, args};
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

/// The wares of the last shop window the actor opened.
pub fn wares(a: &Actor<'_>) -> Vec<Ware> {
    let Some(tabs) = a.log.iter().rev().find_map(|e| match &e.msg {
        Msg::OpenShopWndNtf(w) => Some(&w.tabs),
        _ => None,
    }) else {
        return Vec::new();
    };
    tabs.iter()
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

fn refusal(e: &crate::Event) -> Option<String> {
    match &e.msg {
        Msg::DefinedText(t) => Some(format!("refused: tid {}", t.tid)),
        _ => None,
    }
}

fn finish(a: &mut Actor<'_>, verb: &str, s: Settled, start: u64) -> Result<Settled, Failure> {
    match &s.outcome {
        Outcome::Done(w) if !w.starts_with("refused") => {
            Ok(Settled::new(s.outcome, s.ticks, start))
        }
        Outcome::Idle | Outcome::Timeout => {
            Err(a.failure(verb, "refused silently (nothing came back)".to_owned()))
        }
        o => Err(a.failure(verb, format!("{o:?}"))),
    }
}

/// Opens the shop of NPC `npc` (object id; stand near it first: `travel::to_npc`).
pub fn open(a: &mut Actor<'_>, npc: u32) -> Result<Report, Failure> {
    a.run("shop.open", move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::OpenShopWndReq(
            pb::OpenShopWndReq { npc_obj_id: npc },
        ))?;
        let s = a.settle(mark, 20, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::OpenShopWndNtf(_) if e.obj_id == npc => Some("open".to_owned()),
                _ => refusal(e),
            })
        })?;
        let s = finish(a, "shop.open", s, start)?;
        let n = wares(a).len();
        Ok(s.with(json!({"npc": npc, "wares": n})))
    })
}

/// Buys `num` of item `item_id` from the open window.
pub fn buy(a: &mut Actor<'_>, item_id: u32, num: i32) -> Result<Report, Failure> {
    let Some(w) = wares(a).into_iter().find(|w| w.item_id == item_id) else {
        return Err(a.failure(
            "shop.buy",
            format!("item {item_id} is not in the open window"),
        ));
    };
    a.run("shop.buy", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::BuyItem(pb::BuyItem {
            tab: w.tab,
            obj_id: w.obj_id,
            num,
            item_id,
        }))?;
        let s = a.settle(mark, 20, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::CreateItem(_) if e.obj_id == 0 || e.obj_id == me => Some("bought".to_owned()),
                _ => refusal(e),
            })
        })?;
        Ok(finish(a, "shop.buy", s, start)?.with(json!({"item": item_id, "num": num})))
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
        let s = a.settle(mark, 20, Some(QUIET), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::SetPointParam(p) if p.dst == DST_GOLD => Some("sold".to_owned()),
                _ => refusal(e),
            })
        })?;
        Ok(finish(a, "shop.sell", s, start)?.with(json!({"obj_id": obj_id, "num": num})))
    })
}

/// Closes the shop window (the server answers nothing).
pub fn close(a: &mut Actor<'_>) -> Result<Report, Failure> {
    a.run("shop.close", move |a| {
        let start = a.now();
        a.send(pb::client_envelope::Msg::CloseShopWnd(pb::CloseShopWnd {}))?;
        a.tick()?;
        Ok(Settled::new(Outcome::Done("closed".to_owned()), 1, start))
    })
}

fn verb_open(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let n = args::u32(a, v, "shop.open", "npc")?;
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
        args: "npc: object id",
        run: verb_open,
    });
    r.register(Verb {
        name: "shop.buy",
        help: "buy from the open shop window",
        args: "item: a define; num (default 1)",
        run: verb_buy,
    });
    r.register(Verb {
        name: "shop.sell",
        help: "sell a held item to the open shop window",
        args: "item: a define; num (default 1)",
        run: verb_sell,
    });
    r.register(Verb {
        name: "shop.close",
        help: "close the shop window",
        args: "",
        run: verb_close,
    });
}
