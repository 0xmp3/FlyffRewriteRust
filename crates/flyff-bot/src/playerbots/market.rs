//! What the shop bots sell and for how much (steps 3-4 of `notes/playerbots-town.md`; the user's decisions of 2026-12-09 in
//! `notes/decisions.md`, "town bots and buff sellers" and "shop stock and prices").
//!
//! Every shop has a **kind** and a **level band**, fixed by its account number, so it is the same shop at every visit:
//! - [`ShopKind::Gear`]: the NPC armour and weapons of its band, some upgraded;
//! - [`ShopKind::Drops`]: the drop-only gear of its band (the "greens"), the rares among it (`dwItemRare` 200) dearer, upgraded
//!   more often;
//! - [`ShopKind::Materials`]: Power Dice, element cards, piercing cards;
//! - [`ShopKind::Cash`]: cash-shop pets, fashion and masks (from 25m) and cash-shop consumables (1-5m);
//! - [`ShopKind::Supplies`]: food, potions, refreshers, pills, arrows, Blinkwings, boards.
//!
//! Flaris has every band and most of the shops, Saint Morning from 15, Darkon from 45, so a level 30 and a level 120 both find
//! their row of stalls. Prices are tuned for the user's x10 penya (`rates.penya`) and scale with it ([`rate_scale`]); goods an
//! NPC sells cost the NPC's price times the shop's [`ShopSpec::greed`] (the NPC prices do not follow the rate).

use super::names::mix;
use crate::bot::assets::ItemRow;
use flyff_common::defs::itemkind::{
    IK1_ARMOR, IK1_CHARGED, IK1_WEAPON, IK2_BLINKWING, IK2_CLOTHETC, IK2_FOOD, IK2_POTION,
    IK2_REFRESHER, IK3_ARROW, IK3_BOARD, IK3_DICE, IK3_ELECARD, IK3_PET, IK3_PIERDICE, IK3_PILL,
    IK3_SOCKETCARD,
};
use std::collections::BTreeSet;

/// What a shop sells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShopKind {
    /// NPC gear of the band.
    Gear,
    /// Drop-only gear of the band, rares included.
    Drops,
    /// Dice and cards.
    Materials,
    /// Cash-shop goods.
    Cash,
    /// Consumables.
    Supplies,
}

/// A shop: its kind, its band and its owner's greed (fixed by its account number).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShopSpec {
    /// The kind.
    pub kind: ShopKind,
    /// The levels of its goods (gear and drops; the rest ignores it).
    pub band: (u32, u32),
    /// Its price factor: 0.7 (cheap) to 1.5 (greedy).
    pub greed: f32,
    /// The draws of its goods.
    pub seed: u64,
}

/// The width of a band.
pub const BAND: u32 = 15;

/// The lowest band start of a town's shops (Flaris 1, Saint Morning 15, Darkon 45).
pub fn town_min_level(key: &str) -> u32 {
    match key {
        "darkon" => 45,
        "saintmorning" => 15,
        _ => 1,
    }
}

/// The kinds of a town's shops by their rank in the town, a pattern of ten: gear and drops the most, as the user's stills show.
const KINDS: [ShopKind; 10] = [
    ShopKind::Gear,
    // the second shop of every town sells cash-shop goods (the user, 2026-12-10: "cs items are still too rare ... you have to
    // just try darkon or saintmorning"; private shops are the only way to them single-player); under the price cap a drops or
    // materials shop instead ([`stock`])
    ShopKind::Cash,
    ShopKind::Gear,
    ShopKind::Supplies,
    ShopKind::Drops,
    ShopKind::Materials,
    ShopKind::Gear,
    ShopKind::Drops,
    ShopKind::Cash,
    ShopKind::Drops,
];

/// The shop of rank `rank` in the town `key`, account number `number`.
pub fn spec(key: &str, rank: u32, number: u32) -> ShopSpec {
    let seed = mix(0x5409 ^ u64::from(number));
    let kind = KINDS[rank as usize % KINDS.len()];
    // the band starts of the town, spread by the golden-ratio sequence of the rank (every band comes up early)
    let lo_min = town_min_level(key);
    let starts: Vec<u32> = (0..8)
        .map(|k| if k == 0 { 1 } else { k * BAND })
        .filter(|s| *s + BAND > lo_min)
        .collect();
    const PHI: f64 = 0.618_033_988_749_894_8;
    let f = (f64::from(rank) * PHI + 0.25).fract();
    let lo = starts
        .get(((f * starts.len() as f64) as usize).min(starts.len().saturating_sub(1)))
        .copied()
        .unwrap_or(1)
        .max(lo_min);
    let greed = 0.7 + (seed % 81) as f32 / 100.0;
    ShopSpec {
        kind,
        band: (lo, (lo + BAND - 1).min(120)),
        greed,
        seed,
    }
}

/// The owner's level: a few above the band (a level-34 bot sells level-30 gear; `notes/playerbots.md`, "The living world");
/// the shops without a band have owners of 20 to 120.
pub fn owner_level(s: &ShopSpec) -> u32 {
    match s.kind {
        ShopKind::Gear | ShopKind::Drops => (s.band.1 + (s.seed >> 8) as u32 % 6).clamp(1, 120),
        _ => 20 + (s.seed >> 8) as u32 % 101,
    }
}

/// The price factor of the server's penya rate: prices are tuned at x10 (the user's), x1 is a tenth.
pub fn rate_scale(penya_rate: f32) -> f64 {
    (f64::from(penya_rate) / 10.0).clamp(0.05, 10.0)
}

/// The value of a drop-only piece of `level` at x10 penya, before the upgrade and the rarity: 30 about 250k, 60 about 1m, 90
/// about 3m, 120 about 8m (the user's curve, 2026-12-09).
pub fn drop_value(level: u32) -> f64 {
    let l = f64::from(level.max(1));
    280.0 * l * l * (1.0 + (l - 75.0).max(0.0) / 45.0)
}

/// The price factor of `+n` (`+3` x3, `+6` x12, `+10` x50).
pub fn upgrade_factor(n: u8) -> f64 {
    const F: [f64; 11] = [1.0, 1.3, 1.8, 3.0, 4.5, 7.0, 12.0, 18.0, 26.0, 36.0, 50.0];
    F.get(usize::from(n)).copied().unwrap_or(50.0)
}

/// One good of a shop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ware {
    /// The item.
    pub item: u32,
    /// How many (a stack's count; 1 for gear).
    pub count: u32,
    /// `+N` (gear).
    pub upgrade: u8,
    /// The unit price in penya.
    pub price: u64,
}

/// A shop's goods and title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stock {
    /// The stall's title (6 to 32 bytes, the server's `NameKind::VendorTitle`).
    pub title: String,
    /// The goods (at most 30, `MAX_VENDITEM`; fewer: the shops of the stills had a dozen or two).
    pub wares: Vec<Ware>,
}

/// The goods of a stall at most.
pub const MAX_WARES: usize = 18;

/// The cash-shop consumables of the January 2006 data a player could sell on (by name): food and drinks, the stones and the
/// scrolls people traded. The PK penalty items, the bank and shout tickets and the other account services are left out.
const CASH_CONSUMABLES: &[&str] = &[
    "Refresher Hold",
    "Vitaldrink X",
    "Bull Hamstern",
    "Grilled Eel",
    "RemantisLaccotte",
    "Activition",
    "Areaket",
    "Upcut Stone",
    "Tineined Stone",
    "Scroll of Blessing",
    "Scroll of Resurrection",
    "Scroll of Velocity",
    "Rocket Cracker",
    "Twister Cracker",
    "Wing of Angel",
    "CupidWing",
];

/// Rounds a price the way players wrote them: two significant digits (`240k`, `1.3m`), at least 1.
fn round_price(p: f64) -> u64 {
    if !p.is_finite() || p < 1.0 {
        return 1;
    }
    let mag = 10f64.powi((p.log10().floor() as i32 - 1).max(0));
    ((p / mag).round() * mag) as u64
}

/// A draw in `0..n` from `seed` and `salt`.
fn roll(seed: u64, salt: u64, n: u64) -> u64 {
    mix(seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)) % n.max(1)
}

/// Picks up to `n` of `pool` by the shop's seed (the same picks at every call).
fn pick<'a>(pool: &[&'a ItemRow], n: usize, seed: u64) -> Vec<&'a ItemRow> {
    let mut keyed: Vec<(u64, &ItemRow)> = pool
        .iter()
        .map(|r| (mix(seed ^ u64::from(r.id)), *r))
        .collect();
    keyed.sort_by_key(|(k, r)| (*k, r.id));
    keyed.into_iter().take(n).map(|(_, r)| r).collect()
}

/// A shop's goods from the item table `items` (`npc_sold`: the items an NPC shop sells; `fashion`: the costume and mask ids the
/// bots wear, [`super::fashion`]), at the server's `penya_rate`.
pub fn stock(
    s: &ShopSpec,
    items: &[&ItemRow],
    npc_sold: &BTreeSet<u32>,
    fashion: &BTreeSet<u32>,
    penya_rate: f32,
    price_cap: bool,
) -> Stock {
    // before v8 a stall price is at most 1000 x the NPC price (`flyff_rules::early::vendor_price_allowed`): the cash-shop goods
    // (4 penya in the 2006 data) cannot be sold for millions, so such a shop sells dice and cards; `gameplay.vendor_price_cap =
    // false` lifts the cap (the user, 2026-12-09)
    let spec = ShopSpec {
        kind: if price_cap && s.kind == ShopKind::Cash {
            if s.seed.is_multiple_of(2) {
                ShopKind::Materials
            } else {
                ShopKind::Drops
            }
        } else {
            s.kind
        },
        ..*s
    };
    let s = &spec;
    let rate = rate_scale(penya_rate);
    let priced = |r: &&ItemRow| r.cost != 0 && r.cost != u32::MAX;
    let in_band = |r: &&ItemRow| {
        r.limit_level
            .is_some_and(|l| (s.band.0..=s.band.1).contains(&l))
    };
    let gear = |r: &&ItemRow| {
        (r.kind1 == IK1_WEAPON || r.kind1 == IK1_ARMOR)
            && r.kind2 != IK2_CLOTHETC
            && r.parts.is_some()
    };
    let mut wares = Vec::new();
    match s.kind {
        ShopKind::Gear => {
            let mut pool: Vec<&ItemRow> = items
                .iter()
                .copied()
                .filter(|r| gear(r) && in_band(r) && priced(r) && npc_sold.contains(&r.id))
                .collect();
            // the NPCs sell no gear past about 70: a gear shop of a high band fills up with the drop-only sets of its band (the
            // user's test of 2026-12-09: the gear shops of 75+ opened with nothing)
            if pool.len() < 8 {
                pool.extend(
                    items.iter().copied().filter(|r| {
                        gear(r) && in_band(r) && priced(r) && !npc_sold.contains(&r.id)
                    }),
                );
            }
            for (k, r) in pick(&pool, 14, s.seed).into_iter().enumerate() {
                // half plain, most of the rest +1..+3, a few +4 or +5
                let up = match roll(s.seed, 10 + k as u64, 20) {
                    0..=9 => 0,
                    10..=17 => 1 + roll(s.seed, 40 + k as u64, 3) as u8,
                    _ => 4 + roll(s.seed, 70 + k as u64, 2) as u8,
                };
                let level = r.limit_level.unwrap_or(1);
                let base = if npc_sold.contains(&r.id) {
                    f64::from(r.cost) * f64::from(s.greed)
                } else {
                    // a drop-only piece: the drop curve, a little below a drop shop's
                    drop_value(level) * 0.7 * f64::from(s.greed) * rate
                };
                // the upgrade is priced on the drop curve (the work of the dice, not the NPC price)
                let extra = drop_value(level) * (upgrade_factor(up) - 1.0) * 0.5 * rate;
                wares.push(Ware {
                    item: r.id,
                    count: 1,
                    upgrade: up,
                    price: round_price(base + extra),
                });
            }
        }
        ShopKind::Drops => {
            let pool: Vec<&ItemRow> = items
                .iter()
                .copied()
                .filter(|r| gear(r) && in_band(r) && priced(r) && !npc_sold.contains(&r.id))
                .collect();
            for (k, r) in pick(&pool, 14, s.seed).into_iter().enumerate() {
                let level = r.limit_level.unwrap_or(1);
                let up = match roll(s.seed, 10 + k as u64, 20) {
                    0..=7 => 0,
                    8..=15 => 1 + roll(s.seed, 40 + k as u64, 3) as u8,
                    16..=18 => 4 + roll(s.seed, 70 + k as u64, 3) as u8,
                    _ if level >= 60 => 7 + roll(s.seed, 90 + k as u64, 4) as u8,
                    _ => 4,
                };
                let rare = if r.rare == 200 {
                    3.0 + roll(s.seed, 120 + k as u64, 4) as f64
                } else {
                    1.0
                };
                let p = drop_value(level) * rare * upgrade_factor(up) * f64::from(s.greed) * rate;
                wares.push(Ware {
                    item: r.id,
                    count: 1,
                    upgrade: up,
                    price: round_price(p),
                });
            }
        }
        ShopKind::Materials => {
            // the tiers by the order of the data (ids): dice 4 .. 20, cards low .. high of each element
            let tiered = |kinds: &[u32]| -> Vec<&ItemRow> {
                let mut v: Vec<&ItemRow> = items
                    .iter()
                    .copied()
                    .filter(|r| kinds.contains(&r.kind3))
                    .collect();
                v.sort_by_key(|r| r.id);
                v
            };
            let dice = tiered(&[IK3_DICE, IK3_PIERDICE]);
            let dice_price = |r: &ItemRow| -> f64 {
                let n: u32 = r
                    .name
                    .rsplit(' ')
                    .next()
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(4);
                match n {
                    0..=4 => 40_000.0,
                    5..=6 => 120_000.0,
                    7..=8 => 300_000.0,
                    9..=10 => 800_000.0,
                    11..=12 => 2_000_000.0,
                    _ => 8_000_000.0,
                }
            };
            let ele = tiered(&[IK3_ELECARD]);
            let sock = tiered(&[IK3_SOCKETCARD]);
            let mut chosen: Vec<(&ItemRow, f64)> = Vec::new();
            for r in pick(&dice, 4, s.seed) {
                chosen.push((r, dice_price(r)));
            }
            // element cards come in pairs per element (low, high); piercing cards in threes
            for (k, r) in ele.iter().enumerate() {
                if roll(s.seed, 200 + k as u64, 2) == 0 {
                    chosen.push((r, if k % 2 == 0 { 100_000.0 } else { 600_000.0 }));
                }
            }
            for (k, r) in sock.iter().enumerate() {
                if roll(s.seed, 300 + k as u64, 3) == 0 {
                    chosen.push((r, [200_000.0, 1_000_000.0, 4_000_000.0][k % 3]));
                }
            }
            for (k, (r, p)) in chosen.into_iter().take(MAX_WARES).enumerate() {
                wares.push(Ware {
                    item: r.id,
                    count: (3 + roll(s.seed, 400 + k as u64, 12) as u32).min(r.pack_max.max(1)),
                    upgrade: 0,
                    price: round_price(p * f64::from(s.greed) * rate),
                });
            }
        }
        ShopKind::Cash => {
            let mut chosen: Vec<(&ItemRow, f64, u32)> = Vec::new();
            let pets: Vec<&ItemRow> = items
                .iter()
                .copied()
                .filter(|r| r.kind3 == IK3_PET)
                .collect();
            for r in pick(&pets, 2, s.seed) {
                chosen.push((
                    r,
                    30_000_000.0 + 10_000_000.0 * roll(s.seed, u64::from(r.id), 4) as f64,
                    1,
                ));
            }
            let looks: Vec<&ItemRow> = items
                .iter()
                .copied()
                .filter(|r| fashion.contains(&r.id))
                .collect();
            for r in pick(&looks, 6, s.seed ^ 1) {
                chosen.push((
                    r,
                    25_000_000.0 + 5_000_000.0 * roll(s.seed, u64::from(r.id), 4) as f64,
                    1,
                ));
            }
            let cons: Vec<&ItemRow> = items
                .iter()
                .copied()
                .filter(|r| r.kind1 == IK1_CHARGED && CASH_CONSUMABLES.contains(&r.name.as_str()))
                .collect();
            for r in pick(&cons, 6, s.seed ^ 2) {
                chosen.push((
                    r,
                    1_000_000.0 + 1_000_000.0 * roll(s.seed, u64::from(r.id), 5) as f64,
                    (1 + roll(s.seed, 7 + u64::from(r.id), 5) as u32).min(r.pack_max.max(1)),
                ));
            }
            for (r, p, count) in chosen.into_iter().take(MAX_WARES) {
                wares.push(Ware {
                    item: r.id,
                    count,
                    upgrade: 0,
                    price: round_price(p * f64::from(s.greed) * rate),
                });
            }
        }
        ShopKind::Supplies => {
            let pool: Vec<&ItemRow> = items
                .iter()
                .copied()
                .filter(|r| {
                    priced(r)
                        && npc_sold.contains(&r.id)
                        && r.kind1 != IK1_CHARGED
                        && (matches!(
                            r.kind2,
                            IK2_FOOD | IK2_POTION | IK2_REFRESHER | IK2_BLINKWING
                        ) || matches!(r.kind3, IK3_PILL | IK3_ARROW | IK3_BOARD))
                })
                .collect();
            for (k, r) in pick(&pool, 12, s.seed).into_iter().enumerate() {
                let stack = r.pack_max.max(1);
                let count = if stack == 1 {
                    1
                } else {
                    (stack / 4).max(1)
                        + roll(s.seed, 500 + k as u64, u64::from(stack / 2).max(1)) as u32
                };
                // a convenience: at or a bit above the NPC price (the cheap ones below it)
                let p = f64::from(r.cost) * (f64::from(s.greed) + 0.2);
                wares.push(Ware {
                    item: r.id,
                    count: count.min(stack),
                    upgrade: 0,
                    price: round_price(p),
                });
            }
        }
    }
    // without the cap, a few cash-shop goods beside the others (the user, 2026-12-10): a gear shop a piece of fashion or a pet, a
    // supply shop some cash-shop consumables
    if !price_cap {
        let extra = |k: u64| roll(s.seed, 600 + k, 2) as usize;
        match s.kind {
            ShopKind::Gear => {
                let pets: Vec<&ItemRow> = items
                    .iter()
                    .copied()
                    .filter(|r| r.kind3 == IK3_PET)
                    .collect();
                let looks: Vec<&ItemRow> = items
                    .iter()
                    .copied()
                    .filter(|r| fashion.contains(&r.id))
                    .collect();
                for r in pick(&looks, 1 + extra(1), s.seed ^ 11) {
                    wares.push(Ware {
                        item: r.id,
                        count: 1,
                        upgrade: 0,
                        price: round_price(
                            (25_000_000.0 + 5_000_000.0 * roll(s.seed, u64::from(r.id), 4) as f64)
                                * f64::from(s.greed)
                                * rate,
                        ),
                    });
                }
                if roll(s.seed, 610, 3) == 0 {
                    for r in pick(&pets, 1, s.seed ^ 12) {
                        wares.push(Ware {
                            item: r.id,
                            count: 1,
                            upgrade: 0,
                            price: round_price(
                                (30_000_000.0
                                    + 10_000_000.0 * roll(s.seed, u64::from(r.id), 4) as f64)
                                    * f64::from(s.greed)
                                    * rate,
                            ),
                        });
                    }
                }
            }
            ShopKind::Supplies => {
                let cons: Vec<&ItemRow> = items
                    .iter()
                    .copied()
                    .filter(|r| {
                        r.kind1 == IK1_CHARGED && CASH_CONSUMABLES.contains(&r.name.as_str())
                    })
                    .collect();
                for r in pick(&cons, 2 + extra(2), s.seed ^ 13) {
                    wares.push(Ware {
                        item: r.id,
                        count: (1 + roll(s.seed, 7 + u64::from(r.id), 5) as u32)
                            .min(r.pack_max.max(1)),
                        upgrade: 0,
                        price: round_price(
                            (1_000_000.0 + 1_000_000.0 * roll(s.seed, u64::from(r.id), 5) as f64)
                                * f64::from(s.greed)
                                * rate,
                        ),
                    });
                }
            }
            _ => {}
        }
    }
    wares.truncate(MAX_WARES);
    if price_cap {
        for w in &mut wares {
            let cap = items
                .iter()
                .find(|r| r.id == w.item)
                .map_or(u64::MAX, |r| u64::from(r.cost).saturating_mul(1000));
            w.price = w.price.min(cap).max(1);
        }
    }
    let title = title(s, &wares, items);
    Stock { title, wares }
}

/// A title of the era, from the shop's kind, band and greed ("S> lv30 GREENS CHEAP", "BOARDS 20k EA", "DICE n CARDS").
pub fn title(s: &ShopSpec, wares: &[Ware], items: &[&ItemRow]) -> String {
    let cheap = s.greed < 0.9;
    let pick_of = |opts: &[&str]| -> String {
        opts.get(roll(s.seed, 900, opts.len() as u64) as usize)
            .copied()
            .unwrap_or("")
            .to_owned()
    };
    let (lo, hi) = s.band;
    let t = match s.kind {
        ShopKind::Gear => {
            let base = pick_of(&[
                &format!("lv{lo}-{hi} gear"),
                &format!("S> lv{lo}-{hi} weapons armor"),
                &format!("{lo}-{hi} SETS + UPGRADED"),
                &format!("gear for lv {lo}+"),
            ]);
            if cheap { format!("{base} CHEAP") } else { base }
        }
        ShopKind::Drops => {
            let base = pick_of(&[
                &format!("S> lv{lo} GREENS"),
                &format!("RARES lv{lo}-{hi}"),
                &format!("lv{hi} drops +upgraded"),
                &format!("S> {lo}-{hi} greens n rares"),
            ]);
            if cheap {
                format!("{base} VERY CHEAP")
            } else {
                base
            }
        }
        ShopKind::Materials => pick_of(&[
            "DICE n CARDS",
            "S> power dice n ele cards",
            "piercing cards + dice",
            "UPGRADE STUFF HERE",
        ]),
        ShopKind::Cash => pick_of(&[
            "CS ITEMS - pets fashion",
            "S> CS PETS",
            "cash shop stuff",
            "FASHION n PETS",
        ]),
        ShopKind::Supplies => {
            // "BOARDS 20k EA" when it has a board
            let board = wares.iter().find_map(|w| {
                items
                    .iter()
                    .find(|r| r.id == w.item && r.kind3 == IK3_BOARD)
                    .map(|_| w.price)
            });
            match board {
                Some(p) if roll(s.seed, 901, 2) == 0 => format!("BOARDS {}k EA", (p / 1000).max(1)),
                _ => pick_of(&[
                    "POTS FOOD WINGS",
                    "S> pots cheap",
                    "food + pills",
                    "everything u need lol",
                ]),
            }
        }
    };
    // the server's name rule refuses some signs in a title (session 50: a "~" or "&" kept the stall shut)
    let mut t: String = t
        .chars()
        .map(|c| match c {
            '~' => '-',
            '&' => '+',
            c => c,
        })
        .collect();
    // a title is 6 to 32 bytes (`NameKind::VendorTitle`): the price word goes first, then the end
    for tail in [" VERY CHEAP", " CHEAP"] {
        if t.len() > 32 && t.ends_with(tail) {
            t.truncate(t.len() - tail.len());
        }
    }
    while t.len() > 32 {
        t.pop();
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_hits_the_users_marks() {
        let k = |l| drop_value(l) / 1000.0;
        assert!((200.0..300.0).contains(&k(30)), "{}", k(30));
        assert!((900.0..1_200.0).contains(&k(60)), "{}", k(60));
        assert!((2_500.0..3_500.0).contains(&k(90)), "{}", k(90));
        assert!((7_000.0..9_000.0).contains(&k(120)), "{}", k(120));
        assert_eq!(upgrade_factor(3), 3.0);
        assert_eq!(upgrade_factor(6), 12.0);
        assert_eq!(upgrade_factor(10), 50.0);
        assert_eq!(round_price(243_456.0), 240_000);
        assert_eq!(round_price(1_349_000.0), 1_300_000);
        assert_eq!(rate_scale(1.0), 0.1);
    }

    #[test]
    fn titles_fit_the_servers_rule() {
        for key in ["flaris", "saintmorning", "darkon"] {
            for r in 0..60 {
                let s = spec(key, r, 8000 + r);
                let t = title(&s, &[], &[]);
                assert!((6..=32).contains(&t.len()), "{t:?}");
                assert!(!t.contains('~') && !t.contains('&'), "{t:?}");
            }
        }
    }

    #[test]
    fn towns_get_their_bands_and_kinds() {
        for key in ["flaris", "saintmorning", "darkon"] {
            let specs: Vec<ShopSpec> = (0..40).map(|r| spec(key, r, 8000 + r)).collect();
            assert!(specs.iter().all(|s| s.band.1 >= town_min_level(key)));
            assert!(specs.iter().all(|s| (0.7..=1.5).contains(&s.greed)));
            let lows: BTreeSet<u32> = specs.iter().map(|s| s.band.0).collect();
            assert!(lows.len() >= 3, "{key}: {lows:?}");
            assert!(specs.iter().any(|s| s.kind == ShopKind::Cash));
            for s in &specs {
                let l = owner_level(s);
                assert!((1..=120).contains(&l));
            }
        }
        // Flaris has low bands, Darkon none
        assert!((0..40).any(|r| spec("flaris", r, 8000 + r).band.0 == 1));
        assert!((0..40).all(|r| spec("darkon", r, 8000 + r).band.0 >= 45));
    }
}
