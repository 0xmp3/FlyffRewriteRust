//! Blinkwings: how a playerbot moves between continents and gets to town (`Documents/Flyff/notes/playerbots.md`, "Session 38").
//!
//! The user's choice (2026-12-06): the **real items**, but few of them. A bot keeps one stack of Town Blinkwings for its shop trips
//! ([`super::shop`]); when its continent has nothing of its level left (Flaris ends at about 20), it buys **one** wing to the next
//! continent ([`super::hunting::HuntingTable::pick_far`]) at the nearest shop that sells it and uses it at once: no stacks of every
//! wing in the bag. No wing leads back to a field, so the way back from a shop stays the admin teleport.

use super::hunting::HuntingTable;
use super::shop::{ShopAccess, buy_at};
use crate::bot::{Bot, BotError, BotErrorKind};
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
