//! The playerbots' shop visit (`Documents/Flyff/notes/playerbots.md`, "Review of the plan", items 2 and 3 of the order; the user's
//! "bots need to hoard gear and sell at shops" and "buy food as well").
//!
//! **Simulated trip, real trade** (decided in session 34): the bot does not walk to town. Far from a shop it flies to town with a
//! **Town Blinkwing** when it carries one (the real item, cast and all: the user's choice of 2026-12-06, so players see it leave),
//! then the host moves it next to the shopkeeper (the admin API's teleport, as "return to town" does), the bot opens the shop and
//! sells and buys **through the shop protocol of the web client** (`OpenShopWndReq`, `SellItem`, `BuyItem`), and is moved back to
//! where it stood (no wing leads back to a field). So every price, tax, karma rule and the bag space are the game's own; only the
//! walks are skipped. It keeps one stack of Town Blinkwings ([`WING_LOW`], [`WING_TARGET`]) and buys more on its trips.
//!
//! A trip is due when the bag is nearly full, when the heals run out, or when a shop sells gear the bot may wear that beats what it
//! wears and that it can pay; at most one every [`MIN_GAP_FRAMES`]. It sells the gear it cannot use (and, if the bag is still
//! tight, plain loot), buys food up to [`FOOD_TARGET`] for at most a third of its penya and the best gear its penya buys, weapon
//! first. The brain's gear step puts the new gear on.

use super::gear;
use super::names::Archetype;
use crate::bot::assets::ItemRow;
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_common::defs::itemkind::{
    IK1_ARMOR, IK1_GENERAL, IK1_WEAPON, IK2_BLINKWING, IK2_CLOTH, IK2_CLOTHETC, IK2_FOOD,
    IK2_POTION, IK2_REFRESHER, IK2_RIDING, IK2_SYSTEM, IK3_ARROW, IK3_BOARD, IK3_BOW,
    IK3_CHEERSTICK, IK3_EVENTMAIN, IK3_QUEST, IK3_STICK,
};
use flyff_sim::num::Vec3;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Heals a bot buys up to.
pub const FOOD_TARGET: i64 = 20;
/// A trip for food when the bag holds fewer heals than this.
pub const FOOD_LOW: i64 = 3;
/// A trip to sell when fewer bag slots than this are free.
pub const BAG_LOW: usize = 5;
/// Town Blinkwings a bot tops up to on a trip.
pub const WING_TARGET: i64 = 10;
/// A trip buys town wings when the bag holds fewer than this.
pub const WING_LOW: i64 = 5;
/// Arrows a Ranger with a bow buys up to (an Arrow Box is 1 penya; a stack holds 3,000).
pub const ARROW_TARGET: i64 = 1000;
/// Refreshers (MP) and vital drinks (FP) a bot with a job buys up to, each.
pub const DRINK_TARGET: i64 = 40;
/// Below this many of either, a trip is due.
pub const DRINK_LOW: i64 = 5;
/// A trip for arrows when a Ranger with a bow has fewer than this.
pub const ARROW_LOW: i64 = 150;
/// Posters a Billposter or Ringmaster buys up to (one stack: the v6 data stacks them to 99, 50 penya each).
pub const POSTER_TARGET: i64 = 99;
/// A trip for posters below this many.
pub const POSTER_LOW: i64 = 20;
/// Farther than this from the nearest shop the bot flies to town with a Town Blinkwing (when it has one).
pub const WING_FROM_M: f32 = 120.0;
/// The least time between two trips (5 minutes).
pub const MIN_GAP_FRAMES: u64 = 60 * 60 * 5;
/// A shop item without a price (`dwCost == NULL_ID`).
const NO_PRICE: u32 = u32::MAX;
/// The parts in the order the penya goes: weapon, suit, shield, helmet, gauntlets, boots (`PARTS_*`).
const PART_ORDER: [u32; 6] = [10, 2, 11, 6, 4, 5];

/// One shopkeeper: its character key and the items it sells (penya shops only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vendor {
    /// `character.inc` key (`MaFl_Losha`...).
    pub key: String,
    /// Item ids of its stock, all tabs.
    pub items: Vec<u32>,
}

/// The shopkeepers of the server's data (`flyff_server::playerbots::shop_table`), and where the bots found them.
#[derive(Debug, Default)]
pub struct ShopTable {
    /// Every penya vendor.
    pub vendors: Vec<Vendor>,
    /// `(world, key)` -> place, as the server answered (`QuestHelperReqNpcPos`); `None` there: not in that world.
    places: Mutex<BTreeMap<(u32, String), Option<Vec3>>>,
}

impl ShopTable {
    /// A table of `vendors`.
    pub fn new(vendors: Vec<Vendor>) -> ShopTable {
        ShopTable {
            vendors,
            places: Mutex::default(),
        }
    }
}

/// What a bot needs for a trip: the admin API (the teleport) and the table. The brain also uses it to set a dead party member back
/// beside its leader.
#[derive(Clone, Debug)]
pub struct ShopAccess {
    /// The server.
    pub addr: SocketAddr,
    /// The admin token.
    pub token: String,
    /// The shopkeepers.
    pub table: Arc<ShopTable>,
}

/// Why a trip is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The bag is nearly full.
    Bag,
    /// The heals ran out.
    Food,
    /// A shop sells better gear it can pay.
    Gear,
    /// A Ranger's bow runs out of arrows, a Billposter or Ringmaster out of posters.
    Ammo,
    /// It may fly and has no ride.
    Ride,
    /// The refreshers or vital drinks ran out.
    Drinks,
}

/// Who the bot is, for choosing.
#[derive(Clone, Copy, Debug)]
pub struct Me {
    /// Its level.
    pub level: u32,
    /// 0 male, 1 female.
    pub sex: u32,
    /// Its job.
    pub job: u32,
    /// Its build.
    pub archetype: Archetype,
    /// Its maximum HP.
    pub hp_max: i32,
}

/// The price a shop asks, before tax (`get_cost` of an item without upgrade; the shop rate is 1 on both profiles).
fn price(row: &ItemRow) -> Option<i64> {
    (row.cost != NO_PRICE && row.cost > 0).then_some(i64::from(row.cost))
}

/// Free bag slots.
pub fn free_slots(b: &Bot) -> usize {
    b.items.index_num().saturating_sub(b.items.bag().len())
}

/// Bag slots a shop trip leaves free: taking a ride off needs one (the server refuses an unequip into a full bag, `TID_GAME_LACKSPACE`)
/// and so does a weapon swap (the Billposter's stick). Session 43: bots that bought until the bag was full could not land after a
/// flight (24 of 24 in a run of 30 bots of 78) and the brain then teleported them still on their rides.
pub const BAG_RESERVE: usize = 2;

/// Free bag slots beyond [`BAG_RESERVE`].
pub fn room(b: &Bot) -> usize {
    free_slots(b).saturating_sub(BAG_RESERVE)
}

/// `want` of `item`, cut to what the room beyond the reserve holds (a stack of `pack_max` a slot; what tops up a stack in the bag
/// needs no new slot, so the cut only bounds the worst case).
fn fit(b: &Bot, item: u32, want: i64) -> i64 {
    let pack = i64::from(b.shared.item(item).map_or(1, |r| r.pack_max.max(1)));
    let topped = b
        .items
        .bag()
        .into_iter()
        .filter(|(_, it)| it.item_id() == item)
        .map(|(_, it)| pack - i64::from(it.num()))
        .filter(|f| *f > 0)
        .sum::<i64>();
    want.min(topped + pack * i64::try_from(room(b)).unwrap_or(0))
}

/// The best gear the items `stock` offer that `me` may wear, beats what it wears and the bag holds in that part, and that
/// `budget` pays, weapon first: `(item, price)`.
pub fn gear_buys(b: &Bot, me: Me, stock: &[u32], mut budget: i64) -> Vec<(u32, i64)> {
    // the best each part has now: worn or in the bag
    let mut have: BTreeMap<u32, u64> = BTreeMap::new();
    for part in PART_ORDER {
        if let Some(a) = gear::worn_ability(b, part, me.job, me.archetype) {
            have.insert(part, a);
        }
    }
    for (_, it) in b.items.bag() {
        if let Some(row) = b.shared.item(it.item_id())
            && let Some(part) = gear::wearable(row, me.level, me.sex, me.job, me.archetype)
        {
            let e = have.entry(part).or_insert(0);
            *e = (*e).max(gear::score(row, me.archetype));
        }
    }
    let mut out = Vec::new();
    for part in PART_ORDER {
        let best = stock
            .iter()
            .filter_map(|id| b.shared.item(*id))
            .filter(|row| {
                gear::wearable(row, me.level, me.sex, me.job, me.archetype) == Some(part)
                    && gear::score(row, me.archetype) > have.get(&part).copied().unwrap_or(0)
            })
            .filter_map(|row| price(row).map(|c| (row, c)))
            .filter(|(_, c)| *c <= budget)
            .max_by_key(|(row, c)| (gear::score(row, me.archetype), -*c));
        if let Some((row, c)) = best {
            budget -= c;
            out.push((row.id, c));
        }
    }
    out
}

/// A part worn this many levels below the bot (or none) is behind: [`catch_up_gear`] grants it.
pub const CATCH_UP_GAP: u32 = 10;

/// The gear a bot below the kit level is granted when a part is [`CATCH_UP_GAP`] levels behind it (session 46, the user: "some bots
/// still spawning without good gear (wearing vagrant gear)": a bot raised at login, jumped to a party's level, or short of penya
/// for the suit, Leon95 of 69 in a Cream Suit): for each such part the best that any shop sells and it may wear, no penya. A bot
/// made at a level is equipped as a player who played up to there (the user's thoughts on session 34). `(item, part)`.
pub fn catch_up_gear(b: &Bot, me: Me, table: &ShopTable) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for part in PART_ORDER {
        let worn_level = b
            .items
            .equip_id(part)
            .and_then(|o| b.items.get(o))
            .and_then(|it| b.shared.item(it.item_id()))
            .map(|r| r.limit_level.unwrap_or(0));
        if worn_level.is_some_and(|l| l + CATCH_UP_GAP >= me.level) {
            continue;
        }
        let have = gear::worn_ability(b, part, me.job, me.archetype).unwrap_or(0);
        let best = table
            .vendors
            .iter()
            .flat_map(|v| v.items.iter())
            .filter_map(|id| b.shared.item(*id))
            .filter(|row| {
                gear::wearable(row, me.level, me.sex, me.job, me.archetype) == Some(part)
                    && gear::score(row, me.archetype) > have
            })
            .max_by_key(|row| (gear::score(row, me.archetype), row.id));
        if let Some(row) = best {
            out.push((row.id, part));
        }
    }
    out
}

/// The food of `stock` worth buying: of the heals `me` may use that restore at least a quarter of its HP (else the biggest), the
/// most HP per penya. `(item, price)`.
pub fn food_of(b: &Bot, me: Me, stock: &[u32]) -> Option<(u32, i64)> {
    let heals: Vec<(&ItemRow, i64)> = stock
        .iter()
        .filter_map(|id| b.shared.item(*id))
        .filter(|r| {
            matches!(r.kind2, IK2_FOOD | IK2_POTION)
                && r.hp_recovery > 0
                && !r.limit_level.is_some_and(|l| l > me.level)
        })
        .filter_map(|r| price(r).map(|c| (r, c)))
        .collect();
    let big = heals.iter().map(|(r, _)| r.hp_recovery).max()?;
    let enough = (me.hp_max / 4).min(big);
    heals
        .iter()
        .filter(|(r, _)| r.hp_recovery >= enough)
        .max_by(|(a, ca), (b2, cb)| {
            (a.hp_recovery as f64 / *ca as f64)
                .total_cmp(&(b2.hp_recovery as f64 / *cb as f64))
                .then(ca.cmp(cb).reverse())
        })
        .map(|(r, c)| (r.id, *c))
}

/// The drink of `stock` for `pool` worth buying for a bot with a job: of those `me` may use, the most points per penya (the
/// bigger on a tie). `(item, price)`; `None` for a vagrant (its skills cost little; it buys none).
pub fn drink_of(b: &Bot, me: Me, stock: &[u32], pool: gear::Pool) -> Option<(u32, i64)> {
    if me.job == flyff_common::defs::job::JOB_VAGRANT {
        return None;
    }
    stock
        .iter()
        .filter_map(|id| b.shared.item(*id))
        .filter(|r| {
            matches!(r.kind2, IK2_REFRESHER | IK2_POTION | IK2_FOOD)
                && pool.of(r) > 0
                && !r.limit_level.is_some_and(|l| l > me.level)
        })
        .filter_map(|r| price(r).map(|c| (r, c)))
        .max_by(|(a, ca), (b2, cb)| {
            (f64::from(pool.of(a)) / *ca as f64)
                .total_cmp(&(f64::from(pool.of(b2)) / *cb as f64))
                .then(pool.of(a).cmp(&pool.of(b2)))
        })
        .map(|(r, c)| (r.id, c))
}

/// The ammunition of `stock` the bot buys ([`gear::ammo_kind`]: arrows, Skill or Bless Posters): the cheapest it may use.
/// `(item, price)`; `None` for a bot without ammunition.
pub fn ammo_of(b: &Bot, me: Me, stock: &[u32]) -> Option<(u32, i64)> {
    let kind = gear::ammo_kind(me.job, me.archetype)?;
    stock
        .iter()
        .filter_map(|id| b.shared.item(*id))
        .filter(|r| {
            r.kind3 == kind
                && !r.limit_level.is_some_and(|l| l > me.level)
                && gear::wearable(r, me.level, me.sex, me.job, me.archetype).is_some()
        })
        .filter_map(|r| price(r).map(|c| (r.id, c)))
        .min_by_key(|(_, c)| *c)
}

/// The ammunition the bot has, and the amounts that make a trip due and that it buys up to: `(have, low, target)`; `None` when
/// it needs none now (a Ranger without a bow, a bot without ammunition).
pub fn ammo_need(b: &Bot, me: Me) -> Option<(i64, i64, i64)> {
    let kind = gear::ammo_kind(me.job, me.archetype)?;
    if kind == IK3_ARROW {
        return has_bow(b).then(|| (gear::ammo(b, kind), ARROW_LOW, ARROW_TARGET));
    }
    Some((gear::ammo(b, kind), POSTER_LOW, POSTER_TARGET))
}

/// The ride of `stock` a bot buys when it may fly ([`super::travel::FLIGHT_LEVEL`]) and has none: the cheapest it may use, a broom
/// for the magicians and assists, a board for the rest (a habit, not a rule: both fly alike). `(item, price)`.
pub fn ride_of(b: &Bot, me: Me, stock: &[u32]) -> Option<(u32, i64)> {
    if me.level < super::travel::FLIGHT_LEVEL
        || super::travel::ride_in_bag(b, me.level).is_some()
        || b.flying()
    {
        return None;
    }
    let broom = matches!(
        me.archetype,
        Archetype::Psykeeper | Archetype::Elementor | Archetype::Ringmaster | Archetype::FullAssist
    );
    let rides: Vec<(&ItemRow, i64)> = stock
        .iter()
        .filter_map(|id| b.shared.item(*id))
        .filter(|r| r.kind2 == IK2_RIDING && !r.limit_level.is_some_and(|l| l > me.level))
        .filter_map(|r| price(r).map(|c| (r, c)))
        .collect();
    let liked = if broom { IK3_STICK } else { IK3_BOARD };
    rides
        .iter()
        .filter(|(r, _)| r.kind3 == liked)
        .min_by_key(|(_, c)| *c)
        .or_else(|| rides.iter().min_by_key(|(_, c)| *c))
        .map(|(r, c)| (r.id, *c))
}

/// A Ranger that holds a bow or has one in the bag (and so needs arrows).
pub fn has_bow(b: &Bot) -> bool {
    gear::held_kind3(b) == Some(IK3_BOW)
        || b.items.bag().into_iter().any(|(_, it)| {
            b.shared
                .item(it.item_id())
                .is_some_and(|r| r.kind3 == IK3_BOW)
        })
}

/// What the bot sells: gear it cannot wear now or that is no better than what it wears (costumes kept); when `tight`, also plain
/// loot (not food, potions, refreshers, Blinkwings, system or quest items). `(obj_id, count)`.
pub fn junk(b: &Bot, me: Me, tight: bool) -> Vec<(u32, i32)> {
    let mut out = Vec::new();
    for (_, it) in b.items.bag() {
        let Some(row) = b.shared.item(it.item_id()) else {
            continue;
        };
        if price(row).is_none() || matches!(row.kind3, IK3_QUEST | IK3_EVENTMAIN) {
            continue;
        }
        // ammunition (a Ranger's arrows, the posters) is not loot
        if gear::ammo_kind(me.job, me.archetype) == Some(row.kind3) {
            continue;
        }
        // a Billposter's cheer stick: its cheers need one in hand (`skills::buffs_of`)
        if row.kind3 == IK3_CHEERSTICK && me.archetype == Archetype::Billposter {
            continue;
        }
        let sell = match row.kind1 {
            // costumes, their hats, gloves, shoes and masks (`IK2_CLOTHETC`) are kept: the fashion ([`super::fashion`])
            IK1_WEAPON | IK1_ARMOR if !matches!(row.kind2, IK2_CLOTH | IK2_CLOTHETC) => {
                match gear::wearable(row, me.level, me.sex, me.job, me.archetype) {
                    // an upgrade waiting to be put on is kept
                    Some(part) => {
                        gear::worn_ability(b, part, me.job, me.archetype).is_some_and(|w| {
                            w >= gear::score_up(row, it.elem.ability_option, me.archetype)
                        })
                    }
                    None => true,
                }
            }
            // a jewel waiting to be put on is kept (the kit, session 44)
            IK1_GENERAL if gear::is_jewel(row) => {
                match gear::wearable(row, me.level, me.sex, me.job, me.archetype) {
                    Some(part) => gear::worn_ability(b, part, me.job, me.archetype)
                        .is_some_and(|w| w >= gear::score(row, me.archetype)),
                    None => tight,
                }
            }
            IK1_GENERAL => {
                tight
                    && !matches!(
                        row.kind2,
                        IK2_FOOD | IK2_POTION | IK2_REFRESHER | IK2_BLINKWING | IK2_SYSTEM
                    )
            }
            _ => false,
        };
        if sell {
            out.push((it.obj_id(), it.num()));
        }
    }
    out
}

/// Why a trip is due now, if it is: a nearly full bag, no heals, or better gear for sale. `last` is the frame of the last trip.
/// `in_party`: only what it needs to keep up with the player (gear of its level, food, arrows and posters), not a ride, a full
/// bag or drinks: a bot raised to the player's level as it joined (the level bands) came in a vagrant's clothes (the user's test
/// of 2026-12-07), and the trip takes seconds (it comes back to where it stood).
pub fn due(b: &Bot, me: Me, table: &ShopTable, last: Option<u64>, in_party: bool) -> Option<Why> {
    if table.vendors.is_empty() {
        return None;
    }
    let gold = b.items.gold();
    // a bow without arrows does not shoot, a poster skill without a poster is refused: at once, whenever the last trip was
    let need = ammo_need(b, me);
    let ammo_sold = |low: i64| {
        table
            .vendors
            .iter()
            .filter_map(|v| ammo_of(b, me, &v.items))
            .any(|(_, c)| c * low <= gold)
    };
    if let Some((0, low, _)) = need
        && ammo_sold(low)
    {
        return Some(Why::Ammo);
    }
    if last.is_some_and(|l| b.frame() < l + MIN_GAP_FRAMES) {
        return None;
    }
    if let Some((have, low, _)) = need
        && have < low
        && ammo_sold(low)
    {
        return Some(Why::Ammo);
    }
    if !in_party
        && table
            .vendors
            .iter()
            .filter_map(|v| ride_of(b, me, &v.items))
            .any(|(_, c)| c * 2 <= gold)
    {
        return Some(Why::Ride);
    }
    if !in_party && free_slots(b) < BAG_LOW && !junk(b, me, true).is_empty() {
        return Some(Why::Bag);
    }
    if gear::useful_heal_count(b, me.hp_max) < FOOD_LOW
        && table
            .vendors
            .iter()
            .filter_map(|v| food_of(b, me, &v.items))
            .any(|(_, c)| c * 5 <= gold)
    {
        return Some(Why::Food);
    }
    // gear: what the penya above the food money buys
    let budget = gold - gold / 3;
    if table
        .vendors
        .iter()
        .any(|v| !gear_buys(b, me, &v.items, budget).is_empty())
    {
        return Some(Why::Gear);
    }
    if in_party {
        return None;
    }
    if [gear::Pool::Mp, gear::Pool::Fp].into_iter().any(|pool| {
        gear::drink_count(b, pool) < DRINK_LOW
            && table
                .vendors
                .iter()
                .filter_map(|v| drink_of(b, me, &v.items, pool))
                .any(|(_, c)| c * 10 <= gold)
    }) {
        return Some(Why::Drinks);
    }
    None
}

/// What one trip did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trip {
    /// Shops opened.
    pub shops: u32,
    /// Stacks sold.
    pub sold: u32,
    /// Items bought (pieces).
    pub bought: u32,
    /// Penya after minus before.
    pub gold_delta: i64,
    /// It flew to town with a Town Blinkwing.
    pub winged: bool,
    /// Why it ended early, if it did.
    pub failed: Option<String>,
}

/// Where the vendor `key` stands in the bot's world (asked once per world and key for all bots).
async fn place_of(
    b: &mut Bot,
    table: &ShopTable,
    world: u32,
    key: &str,
) -> Result<Option<Vec3>, BotError> {
    let k = (world, key.to_owned());
    if let Some(p) = table.places.lock().ok().and_then(|m| m.get(&k).copied()) {
        return Ok(p);
    }
    let p = b.locate_npc(key).await?;
    if let Ok(mut m) = table.places.lock() {
        m.insert(k, p);
    }
    Ok(p)
}

/// The admin API's teleport of an online character.
async fn teleport(a: &ShopAccess, character: u32, world: u32, pos: Vec3) -> anyhow::Result<()> {
    let body = serde_json::json!({
        "body": { "to": { "point": { "world": world, "layer": 0, "pos": [pos.x, pos.y, pos.z] } } },
        "reason": { "text": "playerbot: shop visit" },
    });
    super::jobs::admin_post(
        a.addr,
        &a.token,
        &format!("/admin/api/characters/{character}/position"),
        &body,
        &super::jobs::idem("shop", character),
    )
    .await?;
    Ok(())
}

/// Moves the bot to `pos` (the admin teleport) and waits until it stands there with its surroundings loaded. Also the way back
/// to the party after a death ([`super::brain`]).
pub async fn go(b: &mut Bot, a: &ShopAccess, world: u32, pos: Vec3) -> Result<bool, BotError> {
    let character = b.me().id_player;
    // the bot plays on while the call waits: under lockstep the game thread ticks only with it (the tests)
    let call = teleport(a, character, world, pos);
    tokio::pin!(call);
    let mut answer = None;
    for _ in 0..1500 {
        tokio::select! {
            r = &mut call => { answer = Some(r); break; }
            r = b.run_frames(4) => r?,
        }
    }
    match answer {
        Some(Ok(())) => {}
        Some(Err(e)) => {
            tracing::warn!(target: "playerbots", "{}: no teleport: {e:#}", b.me().name);
            return Ok(false);
        }
        None => return Ok(false),
    }
    match b
        .wait_until(Duration::from_secs(15), |b| {
            b.world_ready()
                && b.pos()
                    .is_some_and(|p| (p.x - pos.x).hypot(p.z - pos.z) < 8.0)
        })
        .await
    {
        Ok(_) => Ok(true),
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// One trip: the nearest vendor with the gear to buy (else with food, else any), the food vendor if that is another one; sells the
/// junk at the first; back to where the bot stood.
pub async fn visit(
    b: &mut Bot,
    a: &ShopAccess,
    me: Me,
    town_wing: Option<u32>,
) -> Result<Trip, BotError> {
    let mut trip = Trip::default();
    let (Some(home), Some(world)) = (b.pos(), b.world().world.as_ref().map(|w| w.id)) else {
        trip.failed = Some("no position".to_owned());
        return Ok(trip);
    };
    let gold0 = b.items.gold();
    // the vendors of this world, nearest first
    let mut near: Vec<(f32, Vec3, &Vendor)> = Vec::new();
    for v in &a.table.vendors {
        if let Some(p) = place_of(b, &a.table, world, &v.key).await? {
            near.push(((p.x - home.x).hypot(p.z - home.z), p, v));
        }
    }
    near.sort_by(|x, y| x.0.total_cmp(&y.0));
    if near.is_empty() {
        trip.failed = Some("no shop in this world".to_owned());
        return Ok(trip);
    }
    // far from town: the Town Blinkwing (to the nearest revival point: the town of these shops)
    if let Some(wing) = town_wing
        && near.first().is_some_and(|n| n.0 > WING_FROM_M)
        && b.items.find(wing).is_some()
    {
        trip.winged = super::travel::use_wing(b, wing, |b| {
            b.pos()
                .is_some_and(|p| (p.x - home.x).hypot(p.z - home.z) > 50.0)
        })
        .await?;
    }
    let gold = gold0;
    // the gear: for each part the shop with the best piece in reach (the nearest on a tie), the weapon's shop first (the Ranger's
    // bow before the armour that would take its penya), at most three shops. Not "weapon shops first, two": the vendors of every
    // town are in the list, two weapon shops took both places and no bot bought armour (the user, 2026-12-06)
    let gear_shops: Vec<&(f32, Vec3, &Vendor)> = {
        let mut best: Vec<(u32, u64, usize)> = Vec::new(); // (part, score, index in `near`)
        for (i, n) in near.iter().enumerate() {
            for (id, _) in gear_buys(b, me, &n.2.items, gold - gold / 3) {
                let Some(row) = b.shared.item(id) else {
                    continue;
                };
                let Some(part) = row.parts else { continue };
                let score = gear::score(row, me.archetype);
                match best.iter_mut().find(|(p, _, _)| *p == part) {
                    Some(e) if e.1 < score => *e = (part, score, i),
                    Some(_) => {}
                    None => best.push((part, score, i)),
                }
            }
        }
        best.sort_by_key(|(part, _, _)| {
            PART_ORDER
                .iter()
                .position(|p| p == part)
                .unwrap_or(PART_ORDER.len())
        });
        let mut shops: Vec<&(f32, Vec3, &Vendor)> = Vec::new();
        for (_, _, i) in best {
            if let Some(n) = near.get(i)
                && !shops.iter().any(|s| s.2.key == n.2.key)
            {
                shops.push(n);
            }
        }
        shops.truncate(3);
        shops
    };
    let gear_at = gear_shops.first().copied();
    let gear_more = gear_shops.get(1).copied();
    let gear_last = gear_shops.get(2).copied();
    // the food: the shop with the best heal for the bot (up to a quarter of its HP, as [`food_of`] counts), the nearest of
    // those (session 45: the nearest food shop sold no pills, and bots of 70+ came back with heals of 8 % of their HP)
    let heal_of = |v: &Vendor| {
        food_of(b, me, &v.items)
            .filter(|(_, c)| *c <= gold)
            .and_then(|(id, _)| b.shared.item(id))
            .map(|r| r.hp_recovery.min(me.hp_max / 4))
    };
    let food_at = near
        .iter()
        .filter_map(|n| heal_of(n.2).map(|h| (h, n)))
        // the first (nearest) of the best: `max_by_key` keeps the last of equals, so the order is reversed
        .rev()
        .max_by_key(|(h, _)| *h)
        .map(|(_, n)| n);
    // a Ranger that has or buys a bow: the arrows
    let buys_bow = gear_at.is_some_and(|(_, _, v)| {
        gear_buys(b, me, &v.items, gold - gold / 3)
            .iter()
            .any(|(id, _)| b.shared.item(*id).is_some_and(|r| r.kind3 == IK3_BOW))
    });
    let low_ammo = ammo_need(b, me).is_some_and(|(have, low, _)| have < low)
        || (buys_bow && gear::arrows(b) < ARROW_LOW);
    let arrows_at = low_ammo
        .then(|| {
            near.iter()
                .find(|(_, _, v)| ammo_of(b, me, &v.items).is_some())
        })
        .flatten();
    let ride_at = near
        .iter()
        .find(|(_, _, v)| ride_of(b, me, &v.items).is_some_and(|(_, c)| c * 2 <= gold));
    let drinks_at = [gear::Pool::Mp, gear::Pool::Fp]
        .into_iter()
        .filter(|pool| gear::drink_count(b, *pool) < DRINK_TARGET / 2)
        .find_map(|pool| {
            near.iter()
                .find(|(_, _, v)| drink_of(b, me, &v.items, pool).is_some())
        });
    let mut stops: Vec<(Vec3, &Vendor)> = Vec::new();
    // the town wings run low: the shop that sells them too
    let wing_at = town_wing
        .filter(|w| b.items.count_of(*w) < WING_LOW)
        .and_then(|w| near.iter().find(|(_, _, v)| v.items.contains(&w)));
    for s in [
        ride_at, gear_at, gear_more, gear_last, food_at, drinks_at, arrows_at, wing_at,
    ]
    .into_iter()
    .flatten()
    {
        if !stops.iter().any(|(_, v)| v.key == s.2.key) {
            stops.push((s.1, s.2));
        }
    }
    if stops.is_empty()
        && let Some(s) = near.first()
    {
        stops.push((s.1, s.2));
    }
    let mut sold = false;
    for (at, v) in &stops {
        // beside the vendor, not in it
        let spot = Vec3::new(at.x + 1.5, at.y, at.z + 1.5);
        if !go(b, a, world, spot).await? {
            trip.failed = Some(format!("not moved to {}", v.key));
            break;
        }
        // the vendor's spawn comes a little after the surroundings
        let key = v.key.clone();
        match b
            .wait_until(Duration::from_secs(5), |b| b.find_npc(&key).is_some())
            .await
        {
            Ok(_) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
        let Some(npc) = b.find_npc(&v.key) else {
            trip.failed = Some(format!("{} not in view", v.key));
            continue;
        };
        if !b.shop_try_open(npc.id).await? {
            trip.failed = Some(format!("the shop of {} did not open", v.key));
            continue;
        }
        trip.shops += 1;
        if !sold {
            sold = true;
            let tight = free_slots(b) < BAG_LOW * 2;
            for (obj, num) in junk(b, me, tight) {
                if b.shop_sell(obj, num).await?.item_delta() < 0 {
                    trip.sold += 1;
                }
            }
        }
        let gold = b.items.gold();
        let mut food_money = gold / 3;
        for (item, _) in gear_buys(b, me, &v.items, gold - food_money) {
            if b.shop.find(item).is_some() && room(b) > 0 {
                let r = b.shop_buy_item(item, 1).await?;
                trip.bought += u32::try_from(r.item_delta().max(0)).unwrap_or(0);
            }
        }
        food_money = food_money.min(b.items.gold());
        if let Some((item, cost)) = food_of(b, me, &v.items)
            && b.shop.find(item).is_some()
        {
            let want = fit(
                b,
                item,
                (FOOD_TARGET - gear::useful_heal_count(b, me.hp_max)).min(food_money / cost.max(1)),
            );
            if want > 0 {
                let r = b
                    .shop_buy_item(item, i32::try_from(want).unwrap_or(1))
                    .await?;
                trip.bought += u32::try_from(r.item_delta().max(0)).unwrap_or(0);
            }
        }
        // refreshers and vital drinks, from the food money that is left
        for pool in [gear::Pool::Mp, gear::Pool::Fp] {
            if let Some((item, cost)) = drink_of(b, me, &v.items, pool)
                && b.shop.find(item).is_some()
            {
                let have = gear::drink_count(b, pool);
                let want = fit(
                    b,
                    item,
                    (DRINK_TARGET - have).min(b.items.gold() / 6 / cost.max(1)),
                );
                if have < DRINK_TARGET / 2 && want > 0 {
                    let r = b
                        .shop_buy_item(item, i32::try_from(want).unwrap_or(1))
                        .await?;
                    trip.bought += u32::try_from(r.item_delta().max(0)).unwrap_or(0);
                }
            }
        }
        // a ride, before the gear (it needs at most half of the penya: the cheapest)
        if let Some((item, cost)) = ride_of(b, me, &v.items)
            && cost * 2 <= b.items.gold()
            && b.shop.find(item).is_some()
            && room(b) > 0
        {
            let r = b.shop_buy_item(item, 1).await?;
            trip.bought += u32::try_from(r.item_delta().max(0)).unwrap_or(0);
        }
        // the ammunition, after the gear (at most half of what is left)
        if let Some((item, cost)) = ammo_of(b, me, &v.items)
            && let Some((have, low, target)) = ammo_need(b, me)
            && b.shop.find(item).is_some()
        {
            let want = fit(
                b,
                item,
                (target - have).min(b.items.gold() / 2 / cost.max(1)),
            );
            if have < low && want > 0 {
                let r = b
                    .shop_buy_item(item, i32::try_from(want).unwrap_or(1))
                    .await?;
                trip.bought += u32::try_from(r.item_delta().max(0)).unwrap_or(0);
            }
        }
        // the town wings, from what is left after the food (at most a fifth of the penya)
        if let Some(wing) = town_wing
            && let Some(cost) = b.shared.item(wing).and_then(price)
            && b.shop.find(wing).is_some()
        {
            let have = b.items.count_of(wing);
            let want = fit(
                b,
                wing,
                (WING_TARGET - have).min(b.items.gold() / 5 / cost.max(1)),
            );
            if have < WING_LOW && want > 0 {
                let r = b
                    .shop_buy_item(wing, i32::try_from(want).unwrap_or(1))
                    .await?;
                trip.bought += u32::try_from(r.item_delta().max(0)).unwrap_or(0);
            }
        }
        b.shop_close().await?;
    }
    // back where it stood
    if !go(b, a, world, home).await? && trip.failed.is_none() {
        trip.failed = Some("not moved back".to_owned());
    }
    trip.gold_delta = b.items.gold() - gold0;
    Ok(trip)
}

/// Buys `count` of `item` at the nearest shopkeeper of the bot's world that sells it and leaves the bot beside it (no way back: the
/// caller flies on). `Ok(None)` when bought; else why not.
pub async fn buy_at(
    b: &mut Bot,
    a: &ShopAccess,
    item: u32,
    count: i32,
) -> Result<Option<String>, BotError> {
    let (Some(home), Some(world)) = (b.pos(), b.world().world.as_ref().map(|w| w.id)) else {
        return Ok(Some("no position".to_owned()));
    };
    let mut best: Option<(f32, Vec3, String)> = None;
    for v in a.table.vendors.iter().filter(|v| v.items.contains(&item)) {
        if let Some(p) = place_of(b, &a.table, world, &v.key).await? {
            let d = (p.x - home.x).hypot(p.z - home.z);
            if best.as_ref().is_none_or(|x| d < x.0) {
                best = Some((d, p, v.key.clone()));
            }
        }
    }
    let Some((_, at, key)) = best else {
        return Ok(Some(format!("no shop sells item {item} in this world")));
    };
    if !go(b, a, world, Vec3::new(at.x + 1.5, at.y, at.z + 1.5)).await? {
        return Ok(Some(format!("not moved to {key}")));
    }
    match b
        .wait_until(Duration::from_secs(5), |b| b.find_npc(&key).is_some())
        .await
    {
        Ok(_) => {}
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
        Err(e) => return Err(e),
    }
    let Some(npc) = b.find_npc(&key) else {
        return Ok(Some(format!("{key} not in view")));
    };
    if !b.shop_try_open(npc.id).await? {
        return Ok(Some(format!("the shop of {key} did not open")));
    }
    let before = b.items.count_of(item);
    if b.shop.find(item).is_some() {
        b.shop_buy_item(item, count).await?;
    }
    b.shop_close().await?;
    Ok((b.items.count_of(item) <= before).then(|| format!("{key} sold no item {item}")))
}
