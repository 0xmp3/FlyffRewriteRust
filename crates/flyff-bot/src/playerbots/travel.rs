//! Blinkwings: how a playerbot moves between continents and gets to town (`Documents/Flyff/notes/playerbots.md`, "Session 38").
//!
//! The user's choice (2026-12-06): the **real items**, but few of them. A bot keeps one stack of Town Blinkwings for its shop trips
//! ([`super::shop`]); when its continent has nothing of its level left (Flaris ends at about 20), it buys **one** wing to the next
//! continent ([`super::hunting::HuntingTable::pick_far`]) at the nearest shop that sells it and uses it at once: no stacks of every
//! wing in the bag. No wing leads back to a field, so the way back from a shop stays the admin teleport.

use super::hunting::HuntingTable;
use super::shop::{ShopAccess, buy_at};
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_sim::num::Vec3;
use std::time::Duration;

/// How long a wing may take: its cast (`dwSkillReady`, a few seconds) and the arrival with the surroundings loaded.
const WING_WAIT: Duration = Duration::from_secs(30);

/// Uses the wing `item` from the bag and waits until `arrived` holds with the surroundings loaded. `false`: no such wing in the bag,
/// refused, or it did not arrive in time.
pub async fn use_wing(
    b: &mut Bot,
    item: u32,
    arrived: impl Fn(&Bot) -> bool,
) -> Result<bool, BotError> {
    let Some(obj) = b.items.find(item).map(|it| it.obj_id()) else {
        return Ok(false);
    };
    // (a wing is refused while sitting; the bots rest standing)
    b.use_item(obj).await?;
    match b
        .wait_until(WING_WAIT, |b| b.world_ready() && arrived(b))
        .await
    {
        Ok(_) => Ok(true),
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Flies the bot to the continent `region` with that continent's wing: bought first (one, at the nearest shop that sells it) when
/// the bag has none. `Ok(Ok(()))` when it stands there; `Ok(Err(why))` when not.
pub async fn fly_to(
    b: &mut Bot,
    a: &ShopAccess,
    table: &HuntingTable,
    region: u8,
    level: u32,
) -> Result<Result<(), String>, BotError> {
    let Some(wing) = table.wing_to(region, level) else {
        return Ok(Err(format!("no wing to continent {region}")));
    };
    let item = wing.item;
    if b.items.find(item).is_none() {
        if b.items.gold() < i64::from(wing.cost) {
            return Ok(Err(format!(
                "{} penya for a wing of {}",
                b.items.gold(),
                wing.cost
            )));
        }
        if let Some(why) = buy_at(b, a, item, 1).await? {
            return Ok(Err(why));
        }
    }
    let arrived = |b: &Bot| {
        let world = b.world().world.as_ref().map_or(0, |w| w.id);
        b.pos()
            .and_then(|p| table.continent_of(world, p))
            .is_some_and(|r| r.id == region)
    };
    if use_wing(b, item, arrived).await? {
        Ok(Ok(()))
    } else {
        Ok(Err(format!("the wing {item} did not take it there")))
    }
}

/// From this far (metres) a bot does not walk to its hunting ground: it flies (from [`FLIGHT_LEVEL`]) or is teleported (the user's
/// choice, 2026-12-06: "fly, teleport fallback"; the walkers climbed the cliffs on the way to the Feferns, and Darkon is cramped).
pub const FLY_FROM_M: f32 = 150.0;
/// The level a character flies from (`m_nFlightLv`, `level >= 20 ? 1 : 0`; the boards' own level 15 does not let it fly earlier).
pub const FLIGHT_LEVEL: u32 = 20;
/// The height above the highest ground seen ahead that a flight keeps.
const CRUISE_ABOVE_M: f32 = 30.0;
/// One leg of a flight (the ground ahead loads as the bot comes nearer: the next leg's height is looked at again).
const FLY_LEG_M: f32 = 120.0;
/// The slowest a board or broom flies without turbo, for the time a leg may take (measured: ~8 m/s, `tests/playerbot_flight.rs`).
const FLY_SPEED_MPS: f32 = 5.0;

/// A ride in the bag the bot may use at `level` (`IK2_RIDING`, its `dwLimitLevel1` reached): its object id.
pub fn ride_in_bag(b: &Bot, level: u32) -> Option<u32> {
    use flyff_common::defs::itemkind::IK2_RIDING;
    b.items.bag().into_iter().find_map(|(_, it)| {
        let row = b.shared.item(it.item_id())?;
        (row.kind2 == IK2_RIDING && !row.limit_level.is_some_and(|l| l > level))
            .then(|| it.obj_id())
    })
}

/// The highest land the bot's sim knows along `a`..`b` (0 where nothing is loaded yet).
fn highest_land(b: &Bot, from: Vec3, to: Vec3) -> f32 {
    let sim = &b.world().sim;
    (0..=12)
        .map(|i| {
            let t = i as f32 / 12.0;
            sim.land_height(from.x + (to.x - from.x) * t, from.z + (to.z - from.z) * t)
        })
        .fold(f32::MIN, f32::max)
}

/// Flies the bot to `to` on the ride `ride` (from its bag): takes off, flies in legs of [`FLY_LEG_M`] at [`CRUISE_ABOVE_M`] above the
/// highest ground it sees ahead, comes down over `to` and lands. `Ok(Err(why))` when the flight did not get there; the bot is on the
/// ground again either way (it lands where it is). `stop` (the brain's: gated out, the host stops) ends the flight between legs: it
/// lands where it is.
pub async fn fly_over(
    b: &mut Bot,
    ride: u32,
    to: Vec3,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<Result<(), String>, BotError> {
    if !b.flying() {
        match b.take_off(ride).await {
            Ok(()) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
                return Ok(Err("the ride was refused (no take-off)".to_owned()));
            }
            Err(e) => return Err(e),
        }
    }
    let why = loop {
        let Some(here) = b.pos() else {
            break Some("no position".to_owned());
        };
        let d = (to.x - here.x).hypot(to.z - here.z);
        if d < 6.0 {
            break None;
        }
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            break Some("stopped".to_owned());
        }
        let k = (FLY_LEG_M / d).min(1.0);
        let next = Vec3::new(
            here.x + (to.x - here.x) * k,
            0.0,
            here.z + (to.z - here.z) * k,
        );
        // the leg and one more ahead: the bot must clear what comes next, not climb into it
        let ahead = Vec3::new(
            here.x + (to.x - here.x) * (2.0 * k).min(1.0),
            0.0,
            here.z + (to.z - here.z) * (2.0 * k).min(1.0),
        );
        let cruise = here.y.max(highest_land(b, here, ahead) + CRUISE_ABOVE_M);
        let leg_m = d.min(FLY_LEG_M);
        let within = Duration::from_secs_f32(leg_m / FLY_SPEED_MPS + 10.0);
        let leg = b
            .fly_to(Vec3::new(next.x, cruise, next.z), 4.0, false, within)
            .await?;
        if leg.dismounted {
            break Some("dismounted on the way (a no-fly cell)".to_owned());
        }
        if !leg.arrived {
            break Some(format!("a leg stalled {:.0} m short", leg.miss()));
        }
    };
    // down: off the ride over the goal; the character drops to the ground (a leg's tolerance is horizontal: it does not descend)
    if b.flying() {
        match b.land().await {
            Ok(()) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
                return Ok(Err("could not land".to_owned()));
            }
            Err(e) => return Err(e),
        }
    }
    // standing: the drop from the ride (up to the cruise height) settles
    let mut y = b.pos().map_or(0.0, |p| p.y);
    for _ in 0..60 {
        b.run_frames(10).await?;
        let now = b.pos().map_or(0.0, |p| p.y);
        if (now - y).abs() < 0.05 {
            break;
        }
        y = now;
    }
    Ok(why.map_or(Ok(()), Err))
}
