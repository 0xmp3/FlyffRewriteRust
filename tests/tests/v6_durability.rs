//! Durability before v7 (`flyff_rules::durability`): the wear of one hit, what worn gear does, and the smith. Needs `FLYFF_RESOURCE` (the v6
//! client data) and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use anyhow::{Context, Result, ensure};
use flyff_common::defs::neuz::{PARTS_RWEAPON, PARTS_UPPER_BODY};
use flyff_common::defs::text::{TID_GAME_REPAIRITEM, TID_GAME_WASTEENDURANCE};
use flyff_e2e::bot::actions::combat::{AttackOpts, MonsterView, monsters_in_view};
use flyff_e2e::bot::{Bot, LeaveMode};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_proto::pb;
use std::time::{Duration, Instant};

/// Wooden Sword: 7 200 000 durability, abrasion 130, hardness 0, cost 60.
const SWORD: u32 = 21;
const SWORD_MAX: i32 = 7_200_000;
/// The Vagrant suits (male, female): 9 000 000, hardness 10, cost 12.
const SUITS: [u32; 2] = [502, 504];
const SUIT_MAX: i32 = 9_000_000;
/// Every monster and every monster weapon of the 2006 data has an abrasion of 130.
const MOB: i32 = 130;
const MONSTER: &str = "Mushpang";

fn worn(b: &Bot, part: u32) -> Result<i32> {
    let it = b.items().equipped_at(part).context("nothing worn")?;
    Ok(it.elem.hit_point)
}

async fn go(rig: &Rig, b: &mut Bot, name: &str) -> Result<()> {
    let (w, x, z) = rig.find(name).await?;
    b.expect_teleport();
    gm(b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
    Ok(b.wait_until(Duration::from_secs(30), Bot::world_ready)
        .await?)
}

/// The nearest monster to fight: the peaceful critters have no level (`=`).
fn prey(b: &Bot) -> Option<MonsterView> {
    monsters_in_view(b)
        .into_iter()
        .find(|m| m.dist < 60.0 && !m.flying && m.level < 200)
}

/// Fights until `done` (checked between short fights); returns the hits that landed.
async fn fight(rig: &Rig, b: &mut Bot, done: impl Fn(&Bot, &[i64]) -> bool) -> Result<Vec<i64>> {
    let mut hits = Vec::new();
    // a landed blow wears the suit with 20 % only
    for _ in 0..150 {
        let Some(m) = prey(b) else {
            go(rig, b, MONSTER).await?;
            b.wait_until(Duration::from_secs(30), |b| prey(b).is_some())
                .await?;
            continue;
        };
        let seq = b.fight().seq();
        let mut o = AttackOpts::melee();
        // V15's map: the nearest monster can be 20-40 m away (3 s was enough on the 2006 map only)
        o.within = Duration::from_secs(10);
        let pos = b.world().pos_of(m.id).context("no position")?;
        b.attack_until_dead(m.id, pos, o).await?;
        // a fight that ran out of time leaves the target claimed: no swing may land after it (on V15's map one wore the
        // sword after `/durability 60`)
        b.stop();
        b.release_target(m.id);
        b.run_frames(30).await?;
        hits.extend(b.fight().dealt_to(m.id, seq).map(|h| i64::from(h.damage)));
        if done(b, &hits) {
            return Ok(hits);
        }
    }
    anyhow::bail!("the fight did not bring it: {hits:?}")
}

#[test]
fn durability() {
    run_test(60, run()).unwrap();
}

async fn run() -> Result<()> {
    let t = Instant::now();
    let mark = |what: &str| println!("{:6.2}s  {what}", t.elapsed().as_secs_f64());
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "level Vagrant 12", 30).await?;
    gm(&mut b, "stat sta 400", 10).await?; // it has to live through the fights
    for part in [PARTS_RWEAPON, PARTS_UPPER_BODY] {
        b.unequip(part).await?;
    }
    gm(&mut b, &format!("createitem {SWORD} 1"), 30).await?;
    let sword = b.items().find(SWORD).context("no sword")?.obj_id();
    b.equip(sword).await?;
    for id in SUITS {
        gm(&mut b, &format!("createitem {id} 1"), 30).await?;
        let obj = b.items().find(id).context("no suit")?.obj_id();
        if b.items().equipped_at(PARTS_UPPER_BODY).is_none() {
            b.equip(obj).await?; // the suit of the other sex stays in the bag
        }
    }
    let suit = b
        .items()
        .equip_id(PARTS_UPPER_BODY)
        .context("no suit fits")?;
    ensure!(
        worn(&b, PARTS_RWEAPON)? == SWORD_MAX,
        "a new sword is at 100 %"
    );
    mark("equipped");

    // 1: one hit at 100 % takes 13 + 130 from the sword, and the changed percent is told
    let sword_at = |b: &Bot| worn(b, PARTS_RWEAPON).unwrap();
    fight(&rig, &mut b, |b, _| sword_at(b) < SWORD_MAX).await?;
    ensure!(
        sword_at(&b) == SWORD_MAX - (13 + MOB),
        "first hit: {}",
        sword_at(&b)
    );
    mark("the sword wears by 143");

    // 2: at 60 % twice as fast; the suit too, when the monster's blow lands on it
    gm(&mut b, "durability 60", 30).await?;
    let (s60, a60) = (SWORD_MAX / 100 * 60, SUIT_MAX / 100 * 60);
    ensure!(
        worn(&b, PARTS_RWEAPON)? == s60 && worn(&b, PARTS_UPPER_BODY)? == a60,
        "/durability 60: sword {}, suit {}",
        worn(&b, PARTS_RWEAPON)?,
        worn(&b, PARTS_UPPER_BODY)?
    );
    fight(&rig, &mut b, |b, _| {
        sword_at(b) < s60 && worn(b, PARTS_UPPER_BODY).unwrap() < a60
    })
    .await?;
    ensure!(sword_at(&b) == s60 - 2 * 143, "at 60 %: {}", sword_at(&b));
    let a = worn(&b, PARTS_UPPER_BODY)?;
    ensure!(a == a60 - 2 * (MOB - 10), "the suit at 60 %: {a}");
    mark("at 60 %: 286 a hit, the suit 240");

    // 3: at 0 % the sword does nothing, and says so
    gm(&mut b, "durability 100", 30).await?;
    let good = fight(&rig, &mut b, |_, hits| hits.iter().any(|h| *h > 1)).await?;
    gm(&mut b, "durability 0", 30).await?;
    let seq = b.fight().seq();
    let bad = fight(&rig, &mut b, |b, hits| {
        !hits.is_empty()
            && !b
                .chat_log()
                .defined_since(TID_GAME_WASTEENDURANCE as i32, seq)
                .is_empty()
    })
    .await?;
    mark(&format!("damage at 100 %: {good:?}, at 0 %: {bad:?}"));
    ensure!(
        bad.iter().all(|h| *h <= 1),
        "a broken sword must do nothing: {good:?} {bad:?}"
    );

    // 4: the smith, in town and out of the fight (on V15's map the last monster can still be fighting: no unequip then)
    go(&rig, &mut b, "Boboko").await?;
    b.run_frames(6 * 60).await?;
    gm(&mut b, "durability 40", 30).await?;
    let repair = |b: &mut Bot| {
        b.send(pb::RepairItemReq {
            obj_ids: vec![sword, suit, suit],
        })
    };
    b.unequip(PARTS_UPPER_BODY).await?;
    ensure!(
        b.items().equipped_at(PARTS_UPPER_BODY).is_none(),
        "the suit is still worn"
    );
    gm(&mut b, "getgold 100000", 30).await?;
    let gold = b.items().gold();
    // 60 m away: beyond the menu range (`npc_menu_range`, 32 m)
    let (w, x, z) = rig.find("Boboko").await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {w} {:.0} {z:.0}", x + 60.0), 60).await?;
    b.wait_until(Duration::from_secs(30), Bot::world_ready)
        .await?;
    repair(&mut b);
    b.run_frames(60).await?;
    ensure!(b.items().gold() == gold, "no smith near, yet it was paid");
    go(&rig, &mut b, "Boboko").await?;
    let seq = b.fight().seq();
    repair(&mut b);
    b.run_frames(60).await?;
    let done = b.items().get(suit).context("the suit")?.elem.clone();
    // 60 % x (12 / 1000 + 1) penya, once; the worn sword is left alone
    ensure!(
        gold - b.items().gold() == 60,
        "paid {}",
        gold - b.items().gold()
    );
    ensure!(
        done.hit_point == SUIT_MAX && done.repair_number == 60,
        "the suit: {done:?}"
    );
    ensure!(
        sword_at(&b) == SWORD_MAX / 100 * 40,
        "the worn sword was repaired"
    );
    ensure!(
        b.chat_log()
            .defined_since(TID_GAME_REPAIRITEM as i32, seq)
            .len()
            == 1,
        "no \"All items are repaired.\""
    );
    mark("the smith repaired the suit for 60 penya");

    // 5: it survives a relog
    b.leave(LeaveMode::CharSelect).await?;
    b.enter_world().await?;
    ensure!(
        sword_at(&b) == SWORD_MAX / 100 * 40,
        "after the relog: {}",
        sword_at(&b)
    );
    ensure!(
        b.items()
            .all()
            .any(|i| i.elem.hit_point == SUIT_MAX && i.elem.repair_number == 60),
        "the repair number is gone"
    );
    mark("relog");
    Ok(())
}
