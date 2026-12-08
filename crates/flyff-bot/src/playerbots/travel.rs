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

/// A cell a ride can come off over (`HATTR_NONE`: not no-walk, no-fly, no-move, nor a death cell).
fn landable(attr: i32) -> bool {
    attr == flyff_sim::types::HATTR_NONE
}

/// The nearest point around `to` (rings of 3 m out to 24 m) over a cell the ride can come off over.
fn landing_near(b: &Bot, to: Vec3) -> Option<Vec3> {
    if landable(b.height_attr(to)) {
        return Some(to);
    }
    (1..=8).find_map(|ring| {
        let r = ring as f32 * 3.0;
        (0..12).find_map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 12.0;
            let p = Vec3::new(to.x + r * a.cos(), to.y, to.z + r * a.sin());
            landable(b.height_attr(p)).then_some(p)
        })
    })
}

/// Hovers until the ride stops drifting (at most 3 s).
async fn settle_in_air(b: &mut Bot) -> Result<(), BotError> {
    b.hover();
    let mut last = b.pos();
    for _ in 0..18 {
        b.run_frames(10).await?;
        let now = b.pos();
        if let (Some(p), Some(q)) = (last, now)
            && (p.x - q.x).hypot(p.z - q.z) < 0.1
        {
            break;
        }
        last = now;
    }
    Ok(())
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
        if b.invite_waiting() {
            break Some(BROKEN_OFF.to_owned());
        }
        if !leg.arrived {
            break Some(format!("a leg stalled {:.0} m short", leg.miss()));
        }
    };
    // down: off the ride over the goal; the character drops to the ground (a leg's tolerance is horizontal: it does not descend).
    // The ride drifts on after the last leg (about 12 m), and it cannot come off over a no-walk, no-fly or no-move cell (the
    // server's `is_unequip_able`): beside the Small Mushpoies of Darkon 3 it drifted over the rock, every landing failed and the bot
    // was teleported still on its ride (session 43). So: stop, and over such a cell move to the nearest one it can land on.
    if b.flying() && why.is_none() {
        settle_in_air(b).await?;
        if let Some(here) = b.pos()
            && !landable(b.height_attr(here))
            && let Some(spot) = landing_near(b, to)
        {
            let leg = b
                .fly_to(
                    Vec3::new(spot.x, here.y, spot.z),
                    1.0,
                    false,
                    Duration::from_secs(15),
                )
                .await?;
            if !leg.dismounted {
                settle_in_air(b).await?;
            }
        }
    }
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

/// Why a flight ended early when the bot broke off for a call ([`Bot::invite_waiting`]: an invitation, a command, a GM's
/// summon): it lands where it is, and [`reach_ground`] does not teleport it on (the brain answers the call first).
pub const BROKEN_OFF: &str = "broken off for a call";

/// A flight that ends standing this far above the land landed on something over it (a rock, a ledge, the roof of a covered ground).
const ROOF_ABOVE_M: f32 = 2.5;
/// A flight that ends this far from its ground's drop point landed beside it (the ride drifts about 7-12 m on the way down: that
/// much on the floor is fine, a ledge is caught by [`ROOF_ABOVE_M`]).
const LANDED_OFF_M: f32 = 15.0;

/// How [`reach_ground`] went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reach {
    /// It stands on the ground now.
    pub there: bool,
    /// A flight got there (it may still have been put down by the teleport after it: [`Reach::landed_off`]).
    pub flown: bool,
    /// Why a flight did not.
    pub flight_failed: Option<String>,
    /// The flight landed off the drop point or high over the land: the teleport put it down.
    pub landed_off: bool,
    /// The admin teleport put it down.
    pub teleported: bool,
}

/// To the far hunting ground `tg` (its middle `centre`): flown on `ride` to the drop point, else (or when the flight fails or lands
/// off the spot) put down there by the admin teleport (`shops`), and never left on the ride (session 43: beside the Small
/// Mushpoies of Darkon 3 a failed landing left bots on their rides after the teleport; as flyers they could not walk and hung at
/// the drop point; the ledges and the rock over a ground there made flights land off their spot).
pub async fn reach_ground(
    b: &mut Bot,
    ride: Option<u32>,
    tg: &super::hunting::Ground,
    centre: Vec3,
    shops: Option<&ShopAccess>,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<Reach, BotError> {
    let mut r = Reach::default();
    if let Some(ride) = ride {
        // to where its monsters spawn
        let over = tg.drop.map_or(centre, |d| Vec3::new(d.x, 0.0, d.z));
        match fly_over(b, ride, over, stop).await? {
            Ok(()) => {
                r.flown = true;
                // landed off the drop point (the ride drifts on the way down: onto the ledges beside the Small Mushpoies, 4-5 m
                // above a floor the bot could not walk down to) or on something high over the land (a roof)
                r.landed_off = tg.drop.zip(b.pos()).is_some_and(|(d, p)| {
                    (p.x - d.x).hypot(p.z - d.z) > LANDED_OFF_M
                        || p.y > b.world().sim.land_height(p.x, p.z) + ROOF_ABOVE_M
                });
                r.there = !r.landed_off;
            }
            Err(why) => r.flight_failed = Some(why),
        }
    }
    let broken_off = r.flight_failed.as_deref() == Some(BROKEN_OFF);
    if !r.there
        && !broken_off
        && let Some(sa) = shops
    {
        let here = b.pos().unwrap_or(centre);
        // where its monsters spawn (the admin teleport keeps the height it is given; the bot falls the last metre), else high
        // above the middle onto whatever is there
        let to = tg.put_down(Vec3::new(
            centre.x,
            here.y.max(b.world().sim.land_height(centre.x, centre.z)) + 60.0,
            centre.z,
        ));
        let world = b.world().world.as_ref().map_or(0, |w| w.id);
        if super::shop::go(b, sa, world, to).await? {
            r.teleported = true;
            r.there = true;
        }
    }
    // off the ride: a flight that could not land (over a no-move cell) was teleported still mounted
    if b.flying() {
        match b.land().await {
            Ok(()) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
                tracing::info!(target: "playerbots", "{}: still on its ride at {}", b.me().name, tg.name);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(r)
}
