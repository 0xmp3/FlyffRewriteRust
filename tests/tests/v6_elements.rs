//! Element combat before v13 (`early_damage_property_factor`, `prop_damage`): a sword of each relation against an earth giant, hits and Clean
//! Hit. Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use anyhow::{Context, Result, ensure};
use flyff_common::defs::obj::MI_GIGGLEBOX4 as GIANT;
use flyff_common::defs::skill::SI_VAG_ONE_CLEANHIT as CLEANHIT;
use flyff_e2e::bot::Bot;
use flyff_e2e::bot::actions::combat::monsters_in_view;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_rules::combat::AtkFlags;
use std::time::Duration;

/// The Blink Sword (50-52, level 15, Mercenary).
const SWORD: u32 = 31;
/// Flat ground west of Flaris.
const PLACE: &str = "teleport 1 6835 3305";

/// Puts on a new sword with this element at +10.
async fn arm(b: &mut Bot, element: u32) -> Result<()> {
    let old: Vec<u32> = b.items().all().map(|i| i.obj_id()).collect();
    gm(b, &format!("createitem {SWORD} 1"), 30).await?;
    let sword = b
        .items()
        .all()
        .find(|i| i.item_id() == SWORD && !old.contains(&i.obj_id()))
        .context("no sword")?
        .obj_id();
    gm(b, &format!("ritem {sword} {element} 10 0"), 30).await?;
    b.equip(sword).await?;
    Ok(())
}

/// The damage of `n` hits that landed without a critical, by the sword or by Clean Hit.
async fn hits(b: &mut Bot, giant: u32, n: usize, skill: bool) -> Result<Vec<u32>> {
    let seq = b.fight().seq();
    let landed = |b: &Bot| -> Vec<u32> {
        let out = AtkFlags::CRITICAL.0 | AtkFlags::MISS.0;
        b.fight()
            .dealt_to(giant, seq)
            .filter(|h| h.flags & out == 0)
            .map(|h| h.damage)
            .collect()
    };
    for _ in 0..n * 4 {
        if landed(b).len() >= n {
            break;
        }
        b.approach(giant, 2.0, Duration::from_secs(15)).await?;
        if skill {
            b.use_skill(CLEANHIT, giant).await?;
            b.run_frames(90).await?;
        } else {
            b.swing(giant, 66).await?;
        }
    }
    let l = landed(b);
    ensure!(l.len() >= n, "only {} hits", l.len());
    Ok(l)
}

/// The middle value: a block (a tenth or a fifth of the damage) does not move it.
fn median(v: &[u32]) -> f64 {
    let mut v = v.to_vec();
    v.sort_unstable();
    v.get(v.len() / 2).copied().map_or(0.0, f64::from)
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.gm_level("Mercenary", 60, None).await?;
    gm(&mut b, "undying", 10).await?;
    b.expect_teleport();
    gm(&mut b, PLACE, 120).await?;
    gm(&mut b, &format!("createnpc {GIANT} 1 0"), 60).await?;
    let giant = monsters_in_view(&b)
        .iter()
        .find(|m| m.prop == GIANT)
        .context("no giant")?
        .id;

    // the giant is earth: 1 fire has no relation to it, 3 electricity is inferior, 4 wind is superior, 5 the same
    let (mut sword, mut skill) = (Vec::new(), Vec::new());
    for element in [0, 1, 3, 4, 5] {
        arm(&mut b, element).await?;
        let n = if element == 5 { 80 } else { 9 };
        let h = hits(&mut b, giant, n, false).await?;
        // `max(damage, 1)`: a hit without ATK shows 1
        let zero = h.iter().filter(|&&d| d == 1).count();
        let s = if element < 2 {
            median(&hits(&mut b, giant, 7, true).await?)
        } else {
            0.0
        };
        println!(
            "element {element}: sword {:.1} ({zero} of {} without damage), Clean Hit {s:.1}",
            median(&h),
            h.len()
        );
        sword.push((median(&h), zero as f64 / h.len() as f64));
        skill.push(s);
    }
    let [none, fire, inferior, superior, same] = sword[..] else {
        anyhow::bail!("five swords");
    };
    ensure!((fire.0 / none.0 - 1.0).abs() < 0.03, "fire has an effect");
    ensure!(inferior.0 < none.0 * 0.82, "electricity is not inferior");
    ensure!(superior.0 > none.0 * 1.18, "wind is not superior");
    ensure!((0.1..0.5).contains(&same.1), "same: {} without", same.1);
    // 4 per level, no resistance changes it much
    ensure!(skill[1] > skill[0] + 20.0, "no element damage in the skill");
    Ok(())
}

#[test]
fn elements() {
    run_test(120, run()).unwrap();
}
