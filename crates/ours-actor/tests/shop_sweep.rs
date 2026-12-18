//! Every shop (test coverage plan, item 4).
//!
//! For each vendor NPC of the loaded `character.inc` files that the world places, an actor travels to it, opens its
//! shop and checks, against rules written in this file from retail V15's C++ (VS19 `Source`):
//! - **stock**: the window's four tabs are exactly what `CMover::ProcessRegenItem` / `GenerateVendorItem`
//!   (`_Common/Mover.cpp`) and `CProject::OnAfterLoadPropItem` (`_Common/Project.cpp`) build from the vendor's rules:
//!   items of each rule's IK3 and rarity range, in the kind list's order (ascending id, then retail's exchange sort by
//!   rarity), minus `dwShopAble == -1` and other jobs, at most 100, sorted by (kind1, rarity), each a full stack
//!   (`dwPackMax`); a Red Chip shop's explicit items with a chip price of at least 1;
//! - **buy**: every ware, one piece, at `OnBuyItem`'s price: `(int)(m_fShopCost * (int)dwCost)`, the Perin at
//!   `PERIN_VALUE`, at least 1 (no tax: nobody owns a continent here); a chip shop takes `dwReferValue1` Red Chips
//!   (`OnBuyChipItem`);
//! - **sell**: the piece back at `OnSellItem`'s price, `max((int)dwCost / 4, 1)`; quest and event items, the Perin,
//!   the character seal and Vagrant rides are refused (silently);
//! - **stack cap**: per shop, one ware with a stack above 1 bought with `num` above the stack gives one stack
//!   (`nNum > m_nItemNum` caps it), and sells back as a whole.
//!
//! Findings are sorted by hand in [`SORTED`]; any other fails the test, and a sorted one that no longer happens is
//! stale. Report: `target/shop-report/sweep.json`. VS19 data; BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^shop_sweep::/)'`. `SHOP_KEYS=a,b` runs only
//! those vendors.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::defs::item::{II_CHP_RED, II_SYS_SYS_SCR_PERIN, II_SYS_SYS_SCR_SEALCHARACTER};
use flyff_common::defs::itemkind::{IK3_EVENTMAIN, IK3_QUEST};
use flyff_common::defs::neuz::{MMI_TRADE, PARTS_RIDE};
use flyff_data::GameData;
use flyff_data::character::NpcDef;
use flyff_data::props::item::ItemProp;
use ours_actor::Actor;
use ours_actor::systems::{gm, items, quests, shop, travel};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Findings sorted by hand: `(kind, vendor key, item define or "", verdict)`. A verdict starts with `retail:` (retail
/// V15 does the same), `unreachable:` (no player can open this shop) or `fixed:`, and says why.
const SORTED: &[(&str, &str, &str, &str)] = &[
    (
        "unreachable",
        "mafl_secretroom_east",
        "",
        "unreachable: retail's character.inc has `//AddMenu( MMI_TRADE );` for the east secret-room NPC (its west \
         twin keeps it); retail's OnOpenShopWnd checks no menu, so only a hand-made request opens it",
    ),
    (
        "buy tid 4109",
        "mafl_secretroom_east",
        "II_CHP_RED",
        "retail: Red Chips in the secret-room shop are occupation-shop items (`__OCCUPATION_SHOPITEM`, on in VS19's \
         VersionCommon.h): only the guild that holds the continent buys them, others get \
         TID_GAME_SECRETROOM_STORE_BUY (4109); the owning guild's purchase belongs to items 24 / 28",
    ),
    (
        "buy tid 4109",
        "mada_secretroom_west",
        "II_CHP_RED",
        "retail: as mafl_secretroom_east's Red Chips (occupation-shop item, 4109 for a guildless buyer)",
    ),
];

/// The vendors VS19 places (of 69; 2026-12-17).
const PLACED: usize = 44;
/// `NULL_ID`.
const NULL_ID: u32 = u32::MAX;
/// `MAX_VENDOR_INVENTORY`: slots per tab.
const MAX_SLOTS: usize = 100;
/// `MAX_UNIQUE_SIZE`: rarities per kind in `m_minMaxIdxAry`.
const MAX_UNIQUE: u32 = 400;
/// `PERIN_VALUE`.
const PERIN_VALUE: i64 = 100_000_000;
/// Gold kept on hand: enough for the Perin, far below the 2.1e9 sell cap.
const GOLD_FLOOR: i64 = 300_000_000;
const GOLD_TOPUP: i64 = 900_000_000;

/// One stock slot: item, count.
type Slot = (u32, i64);

/// Retail's kind lists (`m_itemKindAry`, ascending id then the exchange sort by rarity) and `m_minMaxIdxAry`.
struct Kinds {
    lists: BTreeMap<u32, Vec<u32>>,
    min_max: BTreeMap<(u32, u32), (usize, usize)>,
}

fn kinds(data: &GameData) -> Kinds {
    let mut lists: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &id in data.items.ids() {
        let p = data.items.get(id).unwrap();
        if p.item_kind3 != NULL_ID {
            lists.entry(p.item_kind3).or_default().push(id);
        }
    }
    let rare = |id: u32| data.items.get(id).unwrap().item_rare;
    let mut min_max = BTreeMap::new();
    for (k3, list) in &mut lists {
        // `for j { for k > j { if rare[k] < rare[j] swap } }`: not stable, the order is part of the data
        for j in 0..list.len().saturating_sub(1) {
            for k in j + 1..list.len() {
                if rare(list[k]) < rare(list[j]) {
                    list.swap(j, k);
                }
            }
        }
        for (j, &id) in list.iter().enumerate() {
            let r = rare(id);
            if r != NULL_ID {
                min_max
                    .entry((*k3, r))
                    .and_modify(|m: &mut (usize, usize)| m.1 = j)
                    .or_insert((j, j));
            }
        }
    }
    Kinds { lists, min_max }
}

/// `dwPackMax` as retail's `(short)` stack; `None` when `Add` would store nothing.
fn stack(p: &ItemProp) -> Option<Slot> {
    let n = i64::from(p.pack_max as i16);
    (n >= 1).then_some((p.id, n))
}

/// The four tabs retail builds for `def`.
fn expected_stock(def: &NpcDef, data: &GameData, k: &Kinds) -> Vec<Vec<Slot>> {
    def.vendor
        .tabs
        .iter()
        .map(|tab| {
            let mut out = Vec::new();
            if def.vendor.vendor_type == 1 {
                for &id in &tab.chip_items {
                    let Some(p) = data.items.get(id) else {
                        continue;
                    };
                    if (p.refer_value1 as i32) >= 1 && out.len() < MAX_SLOTS {
                        out.extend(stack(p));
                    }
                }
            } else if !tab.rules.is_empty() {
                let mut list: Vec<&ItemProp> = Vec::new();
                for r in &tab.rules {
                    if list.len() >= MAX_SLOTS {
                        continue;
                    }
                    // `GetMinIdx(ik3, j)` for j = min..=max (a DWORD: below 0 or 400+ finds nothing)
                    let rares = (r.uniq_min.max(0) as u32)..=(r.uniq_max.max(-1) as u32);
                    let ik3 = r.ik3 as u32;
                    let lo = rares
                        .clone()
                        .filter(|j| *j < MAX_UNIQUE)
                        .find_map(|j| k.min_max.get(&(ik3, j)).map(|m| m.0));
                    let hi = rares
                        .rev()
                        .filter(|j| *j < MAX_UNIQUE)
                        .find_map(|j| k.min_max.get(&(ik3, j)).map(|m| m.1));
                    let (Some(lo), Some(hi)) = (lo, hi) else {
                        continue;
                    };
                    for &id in &k.lists[&ik3][lo..=hi] {
                        let p = data.items.get(id).unwrap();
                        if p.shop_able == NULL_ID || (r.job != -1 && p.item_job != r.job as u32) {
                            continue;
                        }
                        if list.len() >= MAX_SLOTS {
                            break;
                        }
                        list.push(p);
                    }
                }
                // sort by (dwItemKind1, dwItemRare), the same exchange sort
                for j in 0..list.len().saturating_sub(1) {
                    for i in j + 1..list.len() {
                        let (a, b) = (list[i], list[j]);
                        if a.item_kind1 < b.item_kind1
                            || (a.item_kind1 == b.item_kind1 && a.item_rare < b.item_rare)
                        {
                            list.swap(i, j);
                        }
                    }
                }
                for p in list {
                    if out.len() >= MAX_SLOTS {
                        break;
                    }
                    out.extend(stack(p));
                }
            }
            // repack `AddShopItem` (none in retail data): appended
            for e in &tab.shop_items {
                if let Some(p) = data.items.get(e.item)
                    && out.len() < MAX_SLOTS
                {
                    out.extend(stack(p));
                }
            }
            out
        })
        .collect()
}

/// `OnBuyItem`'s unit price at shop rate `rate` (no tax).
fn buy_price(p: &ItemProp, rate: f32) -> i64 {
    if p.id == II_SYS_SYS_SCR_PERIN {
        return PERIN_VALUE;
    }
    let cost = p.cost as i32; // `(int)GetCost()`: NULL_ID is -1
    i64::from(((rate * cost as f32) as i32).max(1))
}

/// `OnSellItem`'s unit price (no tax, no event factor).
fn sell_price(p: &ItemProp) -> i64 {
    i64::from(((p.cost as i32) / 4).max(1))
}

/// Whether `OnSellItem` takes the item at all.
fn sellable(p: &ItemProp) -> bool {
    !(p.item_kind3 == IK3_EVENTMAIN
        || p.item_kind3 == IK3_QUEST
        || p.id == II_SYS_SYS_SCR_SEALCHARACTER
        || p.id == II_SYS_SYS_SCR_PERIN
        || (p.parts == PARTS_RIDE && p.item_job == flyff_common::defs::job::JOB_VAGRANT))
}

/// Findings: `(kind, vendor, item define, line)`.
#[derive(Default)]
struct Log {
    found: Vec<(String, String, String, String)>,
}

impl Log {
    fn note(&mut self, kind: &str, npc: &str, item: &str, line: String) {
        eprintln!("FINDING {kind}: {line}");
        self.found
            .push((kind.into(), npc.into(), item.into(), line));
    }
}

/// The define name of item `id` (for findings), else the number.
fn item_name(data: &GameData, names: &BTreeMap<u32, String>, id: u32) -> String {
    names.get(&id).cloned().unwrap_or_else(|| {
        data.items
            .get(id)
            .map_or_else(|| id.to_string(), |p| format!("{id} {}", p.name))
    })
}

/// The actor's gold after a report (the diff's after value), else `gold` unchanged.
fn gold_after(r: &ours_actor::Report, gold: i64) -> i64 {
    r.diff.value("gold").map_or(gold, |(_, b)| b)
}

/// Keeps at least [`GOLD_FLOOR`] on hand.
fn top_up(a: &mut Actor<'_>, gold: &mut i64) {
    if *gold < GOLD_FLOOR {
        let r = must(gm::line(a, &format!("/gg {}", GOLD_TOPUP - *gold)));
        *gold = gold_after(&r, *gold);
    }
}

#[test]
fn every_shop() {
    let Some(server) = common::start() else {
        return;
    };
    let t0 = Instant::now();
    let data = server.handle().data();
    let only: Option<BTreeSet<String>> = std::env::var("SHOP_KEYS").ok().map(|s| {
        s.split(',')
            .map(|k| k.trim().to_ascii_lowercase())
            .collect()
    });
    let names: BTreeMap<u32, String> = data
        .defines
        .iter()
        .filter(|(n, _)| n.starts_with("II_"))
        .map(|(n, v)| (v as u32, n.to_owned()))
        .collect();
    let k = kinds(&data);
    let mut vendors: Vec<(String, bool)> = data
        .npcs
        .by_key
        .iter()
        .filter(|(_, d)| d.is_vendor())
        .map(|(key, d)| (key.clone(), d.menus.contains(&MMI_TRADE)))
        .filter(|(key, _)| only.as_ref().is_none_or(|o| o.contains(key)))
        .collect();
    vendors.sort();

    let mut a = must(Actor::spawn(&server, "ShopSweep"));
    let mut log = Log::default();
    let mut rows: Vec<Value> = Vec::new();
    let mut not_placed = Vec::new();
    let mut gold = 0_i64;
    let (mut bought, mut sold) = (0_usize, 0_usize);
    for (key, reachable) in &vendors {
        if !quests::placed(&mut a, key).unwrap_or_else(|f| panic!("{f}")) {
            not_placed.push(key.clone());
            continue;
        }
        let def = data.npc(key).unwrap();
        if !reachable {
            log.note(
                "unreachable",
                key,
                "",
                format!("{key}: a vendor without MMI_TRADE in its menus"),
            );
        }
        let t = Instant::now();
        let npc = match travel::to_npc(&mut a, key) {
            Ok(r) => travel::npc_of(&r),
            Err(f) => {
                log.note("travel", key, "", format!("{key}: {}", f.why));
                continue;
            }
        };
        if let Err(f) = shop::open(&mut a, npc) {
            log.note("open", key, "", format!("{key}: {}", f.why));
            continue;
        }
        // stock: what the window shows against what retail builds
        let want = expected_stock(def, &data, &k);
        let mut wares = shop::wares(&a);
        wares.sort_by_key(|w| (w.tab, w.obj_id));
        for (tab, want_tab) in want.iter().enumerate() {
            let got: Vec<Slot> = wares
                .iter()
                .filter(|w| w.tab == tab as i32)
                .map(|w| (w.item_id, i64::from(w.num)))
                .collect();
            if &got != want_tab {
                let first = got
                    .iter()
                    .zip(want_tab)
                    .position(|(g, w)| g != w)
                    .unwrap_or(got.len().min(want_tab.len()));
                log.note(
                    "stock",
                    key,
                    "",
                    format!(
                        "{key} tab {tab}: {} wares, retail {}; first difference at {first}: {:?} vs {:?}",
                        got.len(),
                        want_tab.len(),
                        got.get(first),
                        want_tab.get(first)
                    ),
                );
            }
        }
        if wares.is_empty() {
            log.note(
                "no stock",
                key,
                "",
                format!("{key}: the shop opens with no wares"),
            );
        }
        let chips = def.vendor.vendor_type == 1;
        let mut seen = BTreeSet::new();
        let mut capped = false;
        for w in &wares {
            if !seen.insert(w.item_id) {
                continue; // the same item in another slot: `shop::buy` names the first
            }
            let p = data.items.get(w.item_id).unwrap();
            let name = item_name(&data, &names, w.item_id);
            top_up(&mut a, &mut gold);
            // buy one
            let r = if chips {
                // one `/ci` makes at most a stack: grant the price in stacks
                let pack = i64::from(data.items.get(II_CHP_RED).unwrap().pack_max.max(1));
                let mut need = i64::from(p.refer_value1 as i32);
                while need > 0 {
                    let n = need.min(pack);
                    must(gm::line(&mut a, &format!("/ci II_CHP_RED {n}")));
                    need -= n;
                }
                shop::buy_chip(&mut a, w.item_id, 1)
            } else {
                shop::buy(&mut a, w.item_id, 1)
            };
            let r = match r {
                Ok(r) => r,
                Err(f) => {
                    // the kind names the text the refusal came with, so a sorted refusal cannot hide another one
                    // (tier-1 review, 2026-12-17: the Red Chips' verdict claimed 4109 without checking it)
                    let tid: String = f
                        .why
                        .split_once("tid ")
                        .map(|(_, t)| t.chars().take_while(char::is_ascii_digit).collect())
                        .unwrap_or_default();
                    let kind = if tid.is_empty() {
                        "buy".to_owned()
                    } else {
                        format!("buy tid {tid}")
                    };
                    log.note(&kind, key, &name, format!("{key} {name}: {}", f.why));
                    continue;
                }
            };
            bought += 1;
            let got = r.diff.items.get(&w.item_id).copied().unwrap_or(0);
            if got != 1 {
                log.note(
                    "buy",
                    key,
                    &name,
                    format!("{key} {name}: got {got} pieces, asked 1"),
                );
            }
            if chips {
                let paid = -r.diff.items.get(&II_CHP_RED).copied().unwrap_or(0);
                let want = i64::from(p.refer_value1 as i32);
                if paid != want {
                    log.note(
                        "price",
                        key,
                        &name,
                        format!("{key} {name}: paid {paid} chips, retail {want}"),
                    );
                }
            } else {
                let paid = r.diff.value("gold").map_or(0, |(a, b)| a - b);
                let want = buy_price(p, 1.0);
                if paid != want {
                    log.note(
                        "price",
                        key,
                        &name,
                        format!(
                            "{key} {name}: paid {paid}, retail {want} (dwCost {})",
                            p.cost as i32
                        ),
                    );
                }
            }
            gold = gold_after(&r, gold);
            // sell it back
            let Some(held) = items::held(&a)
                .into_iter()
                .rfind(|h| h.item_id == w.item_id)
            else {
                log.note(
                    "buy",
                    key,
                    &name,
                    format!("{key} {name}: not in the bag after buying"),
                );
                continue;
            };
            match shop::sell(&mut a, held.obj_id, 1) {
                Ok(r) if sellable(p) => {
                    sold += 1;
                    // retail ends OnSellItem with `RemoveItem( nId, nNum )`: paid AND gone (no dupe)
                    let left = r.diff.items.get(&w.item_id).copied().unwrap_or(0);
                    if left != -1 {
                        log.note(
                            "sell",
                            key,
                            &name,
                            format!(
                                "{key} {name}: sold, but the bag changed by {left:+}, retail -1"
                            ),
                        );
                    }
                    let got = r.diff.value("gold").map_or(0, |(a, b)| b - a);
                    if got != sell_price(p) {
                        log.note(
                            "sell price",
                            key,
                            &name,
                            format!("{key} {name}: got {got}, retail {}", sell_price(p)),
                        );
                    }
                    gold = gold_after(&r, gold);
                }
                Ok(_) => log.note(
                    "sellable",
                    key,
                    &name,
                    format!("{key} {name}: sold, retail refuses it"),
                ),
                Err(f) if sellable(p) => {
                    log.note("sell", key, &name, format!("{key} {name}: {}", f.why))
                }
                // a refused sale keeps the item (tier-1 review: any error passed before)
                Err(_) => {
                    if !items::held(&a).iter().any(|h| h.obj_id == held.obj_id) {
                        log.note(
                            "unsellable",
                            key,
                            &name,
                            format!(
                                "{key} {name}: the sale was refused, but the item left the bag"
                            ),
                        );
                    }
                }
            }
            // the stack cap, once per shop: ask for more than a stack, get one stack, sell it whole
            if !capped
                && !chips
                && w.num > 1
                && sellable(p)
                && buy_price(p, 1.0) * i64::from(w.num) < GOLD_FLOOR
            {
                capped = true;
                top_up(&mut a, &mut gold);
                match shop::buy(&mut a, w.item_id, w.num + 5) {
                    Ok(r) => {
                        let got = r.diff.items.get(&w.item_id).copied().unwrap_or(0);
                        let paid = r.diff.value("gold").map_or(0, |(a, b)| a - b);
                        if got != i64::from(w.num) || paid != buy_price(p, 1.0) * got {
                            log.note("cap", key, &name, format!("{key} {name}: asked {}, got {got} for {paid}; retail one stack of {}", w.num + 5, w.num));
                        }
                        gold = gold_after(&r, gold);
                        let held: Vec<_> = items::held(&a)
                            .into_iter()
                            .filter(|h| h.item_id == w.item_id)
                            .collect();
                        if let Some(h) = held.last() {
                            match shop::sell(&mut a, h.obj_id, i32::try_from(got).unwrap_or(1)) {
                                Ok(r) => {
                                    let gone = r.diff.items.get(&w.item_id).copied().unwrap_or(0);
                                    if gone != -got {
                                        log.note(
                                            "cap",
                                            key,
                                            &name,
                                            format!("{key} {name}: {got} sold, the bag changed by {gone:+}"),
                                        );
                                    }
                                    let back = r.diff.value("gold").map_or(0, |(a, b)| b - a);
                                    if back != sell_price(p) * got {
                                        log.note(
                                            "cap",
                                            key,
                                            &name,
                                            format!(
                                                "{key} {name}: {got} sold for {back}, retail {}",
                                                sell_price(p) * got
                                            ),
                                        );
                                    }
                                    gold = gold_after(&r, gold);
                                }
                                Err(f) => log.note(
                                    "cap",
                                    key,
                                    &name,
                                    format!("{key} {name}: selling {got}: {}", f.why),
                                ),
                            }
                        }
                    }
                    Err(f) => log.note(
                        "cap",
                        key,
                        &name,
                        format!("{key} {name}: buying {}: {}", w.num + 5, f.why),
                    ),
                }
            }
            // what could not be sold piles up: clear the bag now and then (the window stays open)
            if items::held(&a).len() > 30 {
                must(shop::close(&mut a));
                must(gm::line(&mut a, "/InvenClear"));
                must(shop::open(&mut a, npc));
            }
        }
        must(shop::close(&mut a));
        must(gm::line(&mut a, "/InvenClear"));
        rows.push(json!({
            "npc": key,
            "chips": chips,
            "reachable": reachable,
            "wares": wares.len(),
            "items": seen.len(),
            "ms": t.elapsed().as_millis(),
        }));
    }
    let summary = json!({
        "vendors": vendors.len(),
        "placed": rows.len(),
        "not_placed": not_placed,
        "bought": bought,
        "sold": sold,
        "findings": log.found.iter().map(|f| &f.3).collect::<Vec<_>>(),
        "wall_ms": t0.elapsed().as_millis(),
        "shops": rows,
    });
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/shop-report");
    std::fs::create_dir_all(dir).unwrap();
    let file = format!("{dir}/sweep.json");
    std::fs::write(&file, serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    eprintln!(
        "{} vendors, {} placed and opened, {bought} wares bought, {sold} sold back in {} ms; {} findings -> {file}",
        summary["vendors"],
        summary["placed"],
        summary["wall_ms"],
        log.found.len()
    );
    // coverage pinned (review 2026-12-17): a spawn regression would drop shops and stay green
    assert!(
        only.is_some() || rows.len() == PLACED,
        "placed vendors changed: {} opened, pinned {PLACED}; not placed: {not_placed:?}",
        rows.len()
    );

    for (_, _, _, v) in SORTED {
        assert!(
            ["retail:", "unreachable:", "fixed:"]
                .iter()
                .any(|p| v.starts_with(p)),
            "a verdict starts with retail: / unreachable: / fixed: ({v})"
        );
    }
    let unsorted: Vec<&str> = log
        .found
        .iter()
        .filter(|(k, n, i, _)| {
            !SORTED
                .iter()
                .any(|(sk, sn, si, _)| sk == k && sn == n && si == i)
        })
        .map(|f| f.3.as_str())
        .collect();
    let stale: Vec<String> = SORTED
        .iter()
        .filter(|(_, sn, _, _)| only.as_ref().is_none_or(|o| o.contains(*sn)))
        .filter(|(sk, sn, si, _)| {
            !log.found
                .iter()
                .any(|(k, n, i, _)| k == sk && n == sn && i == si)
        })
        .map(|(k, n, i, _)| format!("{k} {n} {i}"))
        .collect();
    assert!(stale.is_empty(), "sorted but no longer found: {stale:?}");
    assert!(
        unsorted.is_empty(),
        "{} unsorted findings:\n{}",
        unsorted.len(),
        unsorted.join("\n")
    );
}

/// The price-changing rules: `rates.shop_cost` scales the buy price (not the sell price), and too little gold is
/// `TID_GAME_LACKMONEY`.
#[test]
fn shop_rate_and_lack_of_money() {
    let Some(server) = common::start_with(&[("rates.shop_cost", toml::Value::Float(0.5))]) else {
        return;
    };
    let data = server.handle().data();
    let mut a = must(Actor::spawn(&server, "ShopRate"));
    // the first placed Flaris penya vendor (by key) with a ware between 100 and 1,000,000 penya
    let mut keys: Vec<&String> = data
        .npcs
        .by_key
        .iter()
        .filter(|(k, d)| k.starts_with("mafl_") && d.is_vendor() && d.vendor.vendor_type == 0)
        .map(|(k, _)| k)
        .collect();
    keys.sort();
    let pick = |p: &ItemProp| p.cost > 100 && p.cost < 1_000_000 && sellable(p);
    let mut ware = None;
    for key in keys {
        if !quests::placed(&mut a, key).unwrap_or(false) {
            continue;
        }
        let npc = travel::npc_of(&must(travel::to_npc(&mut a, key)));
        must(shop::open(&mut a, npc));
        ware = shop::wares(&a)
            .into_iter()
            .find(|w| data.items.get(w.item_id).is_some_and(pick));
        if ware.is_some() {
            break;
        }
        must(shop::close(&mut a));
    }
    let w = ware.expect("a Flaris ware between 100 and 1,000,000 penya");
    let p = data.items.get(w.item_id).unwrap();
    // no gold: refused with the text
    let e = shop::buy(&mut a, w.item_id, 1).unwrap_err();
    assert!(
        e.why.contains("625"),
        "TID_GAME_LACKMONEY (625) expected: {e}"
    );
    must(gm::line(&mut a, "/gg 10000000"));
    let r = must(shop::buy(&mut a, w.item_id, 1));
    let paid = r.diff.value("gold").map(|(a, b)| a - b).unwrap();
    assert_eq!(
        paid,
        buy_price(p, 0.5),
        "half the price at rates.shop_cost 0.5: {}",
        r.to_json()
    );
    assert_ne!(paid, buy_price(p, 1.0), "the rate changed nothing");
    let held = items::held(&a)
        .into_iter()
        .rfind(|h| h.item_id == w.item_id)
        .unwrap();
    let r = must(shop::sell(&mut a, held.obj_id, 1));
    assert_eq!(
        r.diff.items.get(&w.item_id),
        Some(&-1),
        "sold but still in the bag: {}",
        r.to_json()
    );
    let back = r.diff.value("gold").map(|(a, b)| b - a).unwrap();
    assert_eq!(
        back,
        sell_price(p),
        "the shop rate does not touch the sell price (retail OnSellItem)"
    );
}

/// B101: retail V15 has no `__ALL_CS_PRICE` / `__ALL_PET_PRICE` (VS22 repack switches): fashion and pets keep their
/// `propItem.txt` price (VS19: 4 penya for most fashion parts, 5,000 for pets), so they sell back for 1 and 1,250.
#[test]
fn fashion_and_pets_keep_their_retail_price() {
    let Some(server) = common::start() else {
        return;
    };
    let data = server.handle().data();
    let a = must(Actor::spawn(&server, "ShopCs"));
    for (item, cost) in [("II_ARM_M_CLO_SAILOR01HAT", 4), ("II_PET_LAWOLF1", 5000)] {
        let id = must(a.define(item));
        assert_eq!(
            data.items.get(id).unwrap().cost,
            cost,
            "{item}: propItem.txt's dwCost"
        );
    }
    use flyff_common::defs::itemkind::{IK3_CLOTH, IK3_GLOVE, IK3_HAT, IK3_PET, IK3_SHOES};
    let rewritten: Vec<u32> = data
        .items
        .values()
        .filter(|p| {
            [IK3_HAT, IK3_CLOTH, IK3_GLOVE, IK3_SHOES, IK3_PET].contains(&p.item_kind3)
                && p.cost == 25_000_000
        })
        .map(|p| p.id)
        .collect();
    assert!(
        rewritten.is_empty(),
        "fashion / pet items at the repack's 25,000,000: {rewritten:?}"
    );
}

/// B107, retail `__PERIN_BUY_BUG` (VS19 WORLDSERVER `VersionCommon.h:197`, `DPSrvr.cpp:2898`): a penya purchase
/// within 500 ms of the last one is dropped silently, and the dropped one does not restart the 500 ms.
#[test]
fn a_second_purchase_within_500_ms_is_dropped() {
    let Some(server) = common::start() else {
        return;
    };
    let data = server.handle().data();
    let mut a = must(Actor::spawn(&server, "ShopTwice"));
    must(gm::line(&mut a, "/gg 10000000"));
    let mut keys: Vec<&String> = data
        .npcs
        .by_key
        .iter()
        .filter(|(k, d)| k.starts_with("mafl_") && d.is_vendor() && d.vendor.vendor_type == 0)
        .map(|(k, _)| k)
        .collect();
    keys.sort();
    let key = keys
        .into_iter()
        .find(|k| quests::placed(&mut a, k).unwrap_or(false))
        .expect("a placed Flaris penya vendor");
    let npc = travel::npc_of(&must(travel::to_npc(&mut a, key)));
    must(shop::open(&mut a, npc));
    let w = shop::wares(&a)
        .into_iter()
        .find(|w| {
            data.items
                .get(w.item_id)
                .is_some_and(|p| p.cost > 0 && p.cost < 100_000)
        })
        .expect("a ware under 100,000 penya");
    let count = |a: &Actor<'_>| {
        items::held(a)
            .iter()
            .filter(|h| h.item_id == w.item_id)
            .map(|h| i64::from(h.num))
            .sum::<i64>()
    };
    must(shop::buy(&mut a, w.item_id, 1));
    let after_first = count(&a);
    // a second click two ticks (133 ms) later, sent by hand (`shop::buy` waits the 500 ms out)
    must(a.wait_ticks(2));
    must(a.send(flyff_proto::pb::client_envelope::Msg::BuyItem(
        flyff_proto::pb::BuyItem {
            tab: w.tab,
            obj_id: w.obj_id,
            num: 1,
            item_id: w.item_id,
        },
    )));
    must(a.wait_ticks(4));
    assert_eq!(
        count(&a),
        after_first,
        "a purchase 133 ms after the last one was sold (retail drops it)"
    );
    // past the 500 ms of the first purchase (the dropped one did not restart them): sold
    must(shop::buy(&mut a, w.item_id, 1));
    assert_eq!(
        count(&a),
        after_first + 1,
        "a purchase after 500 ms was dropped"
    );
}
