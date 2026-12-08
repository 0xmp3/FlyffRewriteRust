//! A shop bot's stall (step 3 of `notes/playerbots-town.md`): once it stands on its stall spot ([`super::layout`]), it gets its
//! goods ([`super::market::stock`]) granted when a restock is due, registers them, opens the stall with its title and **parks**
//! ([`Bot::park`]): no sim, no decoding, only the socket drained until it is gated out (which closes the stall, as a logout does).
//!
//! Persistent: the goods come from the shop's fixed spec, so it sells the same things at every visit; what players bought stays
//! gone until the next restock, at most every [`RESTOCK_S`] (the time is stored with the bot's place, `store::Known::restocked`).
//! The penya it earns stays with it.
//!
//! Why network bots and not avatars inside the server (the plan said the latter): a parked bot costs the server what an in-server
//! avatar costs (the game encodes its view for the session either way) plus one loopback socket, and reuses the accounts, the
//! lobby, the gating and the tested private-shop protocol (session 50; `step 7` measures it).

use super::market::{self, ShopSpec, Stock};
use crate::bot::Bot;
use crate::bot::BotError;
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// A sold-out good comes back after this (2 hours of real time).
pub const RESTOCK_S: u64 = 2 * 3600;

/// What a stall needs from the host.
pub struct StallCx<'a> {
    /// The server (loopback).
    pub addr: SocketAddr,
    /// The admin token (the grants).
    pub token: &'a str,
    /// The bot's character id.
    pub character: u32,
    /// Its name (the grant's confirmation).
    pub name: &'a str,
    /// What it sells.
    pub spec: ShopSpec,
    /// The items an NPC shop sells.
    pub npc_sold: &'a BTreeSet<u32>,
    /// `rates.penya` (0 counts as 1).
    pub penya_rate: f32,
    /// Its last restock (Unix seconds).
    pub restocked: &'a AtomicU64,
    /// The pre-v8 stall price cap applies (`gameplay.game_version` below 8; [`market::stock`]).
    pub price_cap: bool,
}

/// How a stall went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opened {
    /// The title.
    pub title: String,
    /// Goods registered.
    pub goods: usize,
    /// Goods the server refused (an item that cannot be sold).
    pub refused: usize,
    /// Goods granted by this visit's restock.
    pub granted: usize,
}

/// The costume and mask ids of the bots' fashion ([`super::fashion`]): the cash shop's fashion.
pub fn fashion_ids() -> BTreeSet<u32> {
    super::fashion::SETS
        .iter()
        .flat_map(|s| s.pieces.iter().copied().chain([s.cloak]))
        .chain(super::fashion::MASKS.iter().copied())
        .filter(|id| *id != 0)
        .collect()
}

/// The shop's goods as the bot's data has them.
pub fn stock_of(b: &Bot, cx: &StallCx<'_>) -> Stock {
    let items: Vec<&crate::bot::assets::ItemRow> = b.shared.items().collect();
    let rate = if cx.penya_rate > 0.0 {
        cx.penya_rate
    } else {
        1.0
    };
    market::stock(
        &cx.spec,
        &items,
        cx.npc_sold,
        &fashion_ids(),
        rate,
        cx.price_cap,
    )
}

/// Bag entries `(obj id, item, upgrade, count)`.
fn bag(b: &Bot) -> Vec<(u32, u32, u8, i32)> {
    b.items()
        .bag()
        .into_iter()
        .map(|(_, it)| {
            (
                it.obj_id(),
                it.item_id(),
                u8::try_from(it.elem.ability_option.clamp(0, 255)).unwrap_or(0),
                it.num(),
            )
        })
        .collect()
}

/// What of `stock` the bag lacks: gear pieces (item, upgrade) and stacks (item, count).
/// What a bag lacks of a stock: gear pieces `(item, upgrade)` and stacks `(item, count)`.
type Lack = (Vec<(u32, u8)>, Vec<(u32, u32)>);

fn missing(b: &Bot, stock: &Stock) -> Lack {
    let mut have: BTreeMap<(u32, u8), i64> = BTreeMap::new();
    for (_, item, up, n) in bag(b) {
        *have.entry((item, up)).or_default() += i64::from(n);
    }
    let (mut pieces, mut stacks) = (Vec::new(), Vec::new());
    for w in &stock.wares {
        let key = (w.item, w.upgrade);
        let h = have.get(&key).copied().unwrap_or(0);
        let want = i64::from(w.count);
        if h >= want {
            have.insert(key, h - want);
            continue;
        }
        have.insert(key, 0);
        let lack = u32::try_from(want - h).unwrap_or(0);
        if w.count == 1 && b.shared.item(w.item).is_some_and(|r| r.pack_max <= 1) {
            pieces.push((w.item, w.upgrade));
        } else if lack > 0 {
            stacks.push((w.item, lack));
        }
    }
    (pieces, stacks)
}

/// Restocks when due, registers the goods, opens the stall. The caller parks the bot afterwards.
pub async fn open(b: &mut Bot, cx: &StallCx<'_>) -> Result<Opened, BotError> {
    let stock = stock_of(b, cx);
    let mut out = Opened {
        title: stock.title.clone(),
        ..Opened::default()
    };
    let now = super::friends::now_s();
    let last = cx.restocked.load(Ordering::Relaxed);
    if last == 0 || now.saturating_sub(last) >= RESTOCK_S {
        let (pieces, stacks) = missing(b, &stock);
        out.granted = pieces.len() + stacks.len();
        if out.granted > 0 {
            let pieces: Vec<super::kit::Piece> = pieces
                .iter()
                .map(|(item, up)| super::kit::Piece {
                    item: *item,
                    part: 0,
                    upgrade: *up,
                    element: None,
                    piercing: Vec::new(),
                })
                .collect();
            match super::kit::grant_as(
                cx.addr,
                cx.token,
                cx.character,
                cx.name,
                &pieces,
                &stacks,
                0,
                "stall",
                "playerbot: a shop bot's goods (notes/playerbots-town.md)",
            )
            .await
            {
                Ok(()) => {
                    // the goods arrive as created items
                    let _ = b
                        .wait_until(Duration::from_secs(10), |b| {
                            let (p, s) = missing(b, &stock);
                            p.is_empty() && s.is_empty()
                        })
                        .await;
                }
                Err(e) => {
                    tracing::warn!(target: "playerbots", "{}: no goods for the stall: {e:#}", cx.name)
                }
            }
        }
        cx.restocked.store(now, Ordering::Relaxed);
    }
    // register what the bag holds of each good (a sold-out one is left out until the restock)
    let mut used: BTreeSet<u32> = BTreeSet::new();
    let mut slot = 0u32;
    for w in &stock.wares {
        let entry = bag(b).into_iter().find(|(obj, item, up, n)| {
            *item == w.item && *up == w.upgrade && *n > 0 && !used.contains(obj)
        });
        let Some((obj, _, _, n)) = entry else {
            continue;
        };
        let num = n.min(i32::try_from(w.count).unwrap_or(i32::MAX));
        let price = i32::try_from(w.price).unwrap_or(i32::MAX);
        if b.vendor_register(slot, obj, num, price).await? {
            used.insert(obj);
            slot += 1;
            out.goods += 1;
        } else {
            out.refused += 1;
        }
    }
    if out.goods == 0 {
        tracing::warn!(target: "playerbots", "{}: nothing to sell ({:?})", cx.name, cx.spec.kind);
        return Ok(out);
    }
    if !b.vendor_open(&stock.title).await? {
        tracing::warn!(target: "playerbots", "{}: the stall {:?} did not open", cx.name, stock.title);
        out.goods = 0;
    }
    Ok(out)
}

/// The whole life of a shop bot in the world: the stall, then parked until `stop`.
pub async fn run(b: &mut Bot, cx: &StallCx<'_>, stop: &AtomicBool) -> Result<(), BotError> {
    let o = open(b, cx).await?;
    tracing::info!(target: "playerbots", "{}: stall {:?} ({:?} lv{}-{}), {} goods, {} refused, {} restocked", cx.name, o.title, cx.spec.kind, cx.spec.band.0, cx.spec.band.1, o.goods, o.refused, o.granted);
    b.park(stop).await
}
