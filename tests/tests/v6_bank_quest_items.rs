//! Quest items in the bank (`flyff_rules::early::bank_holds_quest_items`, v5 `__S050504_QUESTITEM`): with the common bank a character reaches
//! the compartments of the others, but a quest item neither comes out of them nor goes from one to another. V15 lets it.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Context, Result, ensure};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Rig, gm, run_test};
use std::time::Duration;

/// `II_SYS_SYS_QUE_VISIONSTONE` (IK3_QUEST).
const QUEST_ITEM: u32 = 6001;
/// `II_CHR_SYS_SCR_COMMBANK15`: the other compartments open up.
const COMMON_BANK: u32 = 10216;
/// `II_WEA_SWO_WOODEN`, the item without any rule.
const SWORD: u32 = 21;

/// To a banker (Juria in Flaris; on V15's data she is not placed, so Helena or Ollien), and through the PIN windows.
async fn open_bank(rig: &Rig, b: &mut Bot) -> Result<()> {
    let mut at = None;
    for name in ["Juria", "Helena", "Ollien"] {
        if let Ok(p) = rig.find(name).await {
            at = Some(p);
            break;
        }
    }
    let (world, x, z) = at.context("no live banker")?;
    b.expect_teleport();
    gm(b, &format!("teleport {world} {x:.0} {z:.0}"), 10).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    b.run_frames(60).await?;
    let w = b.bank_open().await?.context("the bank does not answer")?;
    if w.mode == 0 {
        ensure!(b.bank_change_pin("0000", "1234").await?, "no first PIN");
    }
    ensure!(b.bank_confirm("1234").await?, "the PIN is refused");
    Ok(())
}

async fn create(b: &mut Bot, item: u32) -> Result<u32> {
    gm(b, &format!("createitem {item} 1"), 30).await?;
    let it = b.items().find(item);
    Ok(it.with_context(|| format!("no item {item}"))?.obj_id())
}

fn in_bank(b: &Bot, comp: usize, item: u32) -> Result<u32> {
    let c = b.bank().compartment(comp).context("no compartment")?;
    let it = c.items.find(item);
    Ok(it
        .with_context(|| format!("no {item} in compartment {comp}"))?
        .obj_id)
}

/// The first character banks one quest item and two swords, the second one reaches for them. `free`: the quest item may move.
async fn second_character(version: u32, switch: bool, free: bool) -> Result<()> {
    let v = toml::Value::Integer(version.into());
    let v = ("gameplay.game_version".to_owned(), v);
    let s = (
        "gameplay.v6_bank_quest_items".to_owned(),
        toml::Value::Boolean(switch),
    );
    let rig = Rig::v6_with(1, 1, |o| o.config_overrides.extend([v, s])).await?;
    let mut b = rig.bot(0).await?;
    open_bank(&rig, &mut b).await?;
    for item in [QUEST_ITEM, SWORD, SWORD] {
        let id = create(&mut b, item).await?;
        let r = b.bank_put_item(0, id, 1).await?;
        ensure!(r.bank_delta() == 1, "{item} not put: {r:?}");
    }
    // the owner takes it and puts it back: the own compartment has no such rule
    let id = in_bank(&b, 0, QUEST_ITEM)?;
    let r = b.bank_get_item(0, id, 1).await?;
    ensure!(r.bank_delta() == -1, "the owner cannot take it: {r:?}");
    let id = b.items().find(QUEST_ITEM).context("not in the bag")?;
    let id = id.obj_id();
    b.bank_put_item(0, id, 1).await?;
    b.bank_close().await?;

    b.switch_character(1, "Rigsecond").await?;
    let scroll = create(&mut b, COMMON_BANK).await?;
    b.use_item(scroll).await?;
    open_bank(&rig, &mut b).await?;
    // between the compartments, then into the bag: the sword always goes
    let id = in_bank(&b, 0, SWORD)?;
    let r = b.bank_item_between(0, 1, id, 1).await?;
    ensure!(r.bank_delta() == 1, "the sword does not go over: {r:?}");
    let id = in_bank(&b, 0, SWORD)?;
    let r = b.bank_get_item(0, id, 1).await?;
    ensure!(r.bank_delta() == -1, "the sword does not come out: {r:?}");
    let id = in_bank(&b, 0, QUEST_ITEM)?;
    let r = b.bank_item_between(0, 1, id, 1).await?;
    ensure!((r.bank_delta() == 1) == free, "between: {r:?}");
    if !free {
        let r = b.bank_get_item(0, id, 1).await?;
        ensure!(!r.answered, "into the bag: {r:?}");
        in_bank(&b, 0, QUEST_ITEM)?;
    }
    Ok(())
}

#[test]
fn it_stays_with_its_character() {
    run_test(60, second_character(6, false, false)).unwrap();
}

#[test]
fn v15_moves_it() {
    run_test(60, second_character(15, false, true)).unwrap();
}

/// Version 15 with the v6 switch (`gameplay.v6_bank_quest_items`, the plan of 2026-12-12) keeps the 2006 rule.
#[test]
fn v15_with_the_v6_switch_keeps_it() {
    run_test(60, second_character(15, true, false)).unwrap();
}
