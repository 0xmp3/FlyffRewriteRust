//! The skill EXP rules before v7, the same checks as `tools/agent/scenarios/skill-exp-v6.mjs` without a browser. Needs `FLYFF_RESOURCE` (the v6
//! client data) and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_common::defs::skill::SI_VAG_ONE_CLEANHIT as CLEANHIT;
use flyff_e2e::bot::actions::combat::monsters_in_view;
use flyff_e2e::bot::{Bot, LeaveMode};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::time::{Duration, Instant};

async fn to_monsters(rig: &Rig, b: &mut Bot, name: &str) -> Result<()> {
    let (w, x, z) = rig.find(name).await?;
    b.expect_teleport();
    gm(b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
    b.wait_until(Duration::from_secs(30), |b| {
        b.world_ready() && !monsters_in_view(b).is_empty()
    })
    .await?;
    Ok(())
}

fn clean_hit(b: &Bot) -> (u32, u32) {
    let s = b
        .skills()
        .slots
        .iter()
        .find(|s| s.id == CLEANHIT)
        .expect("Clean Hit");
    (s.level, s.exp)
}

/// One accepted cast; `true` when it landed (damage, or the death of the target: a killing blow has no `Damage`). A monster
/// behind an object (`TID_GAME_BLOCKTARGETING`: V15's map near Flaris has more of them) is skipped for another.
async fn cast(rig: &Rig, b: &mut Bot, monster: &str) -> Result<bool> {
    let mut last = None;
    let mut blocked = Vec::new();
    for _ in 0..10 {
        let Some(m) = monsters_in_view(b)
            .into_iter()
            .find(|m| m.dist < 60.0 && !m.flying && !blocked.contains(&m.id))
        else {
            to_monsters(rig, b, monster).await?;
            continue;
        };
        if m.dist > 2.5 && !b.approach(m.id, 2.5, Duration::from_secs(15)).await? {
            continue;
        }
        let (n, seq) = (b.skills().skill_exps.len(), b.fight().seq());
        let r = b.use_skill(CLEANHIT, m.id).await?;
        if r.accepted() {
            b.run_frames(75).await?; // the motion
            ensure!(
                b.skills().skill_exps.len() > n,
                "an accepted cast without SetSkillExp"
            );
            let me = b.obj_id();
            let hit = b.fight().dealt_to(m.id, seq).any(|h| h.damage > 0);
            return Ok(hit
                || b.fight()
                    .deaths
                    .iter()
                    .any(|d| d.seq > seq && d.obj == m.id && d.attacker == me));
        }
        blocked.push(m.id);
        last = Some((r.refused, r.texts));
    }
    anyhow::bail!(
        "no cast was accepted; the last answer (refused, texts): {last:?}; Clean Hit {:?}",
        clean_hit(b)
    )
}

#[test]
fn skill_exp() {
    run_test(60, run()).unwrap();
}

async fn run() -> Result<()> {
    let t = Instant::now();
    let mark = |what: &str| println!("{:6.2}s  {what}", t.elapsed().as_secs_f64());
    let monster = "Mushpang";
    let rig = Rig::v6(1, 1).await?;
    mark("the server is up");
    let mut b = rig.bot(0).await?;
    mark("in the world");

    // 1: the job change: every skill at level 1, no points
    let r = b.gm_level("Mercenary", 20, None).await?;
    let table: Vec<_> = r.table.iter().filter(|s| !s.is_empty()).collect();
    ensure!(r.answered() && !table.is_empty(), "no job change: {r:?}");
    ensure!(
        table.iter().all(|s| s.level == 1),
        "not all skills at level 1: {table:?}"
    );
    ensure!(b.skills().points == 0, "{} skill points", b.skills().points);
    gm(&mut b, "undying", 10).await?;
    gm(&mut b, "createitem 21 1", 30).await?;
    let sword = b.items().find(21).expect("the Wooden Sword").obj_id();
    b.equip(sword).await?;
    gm(&mut b, &format!("skilllevel {CLEANHIT} 1"), 10).await?;
    mark("job change checked");

    // 2: kills fill PXP
    let p0 = b.skills().pxp;
    for _ in 0..8 {
        to_monsters(&rig, &mut b, monster).await?;
        gm(&mut b, "onekill", 10).await?;
        gm(&mut b, "aroundkill", 60).await?;
        gm(&mut b, "noonekill", 10).await?;
        if b.skills().pxp > p0 {
            break;
        }
    }
    ensure!(b.skills().pxp > p0, "the kills did not fill PXP");
    mark(&format!("PXP {p0} -> {}", b.skills().pxp));

    // 3: Clean Hit 1 -> 2 in ten casts
    let (mut casts, mut hits) = (0, 0);
    while clean_hit(&b).0 < 2 && casts < 25 {
        hits += u32::from(cast(&rig, &mut b, monster).await?);
        casts += 1;
    }
    mark(&format!(
        "Clean Hit {:?} after {casts} casts, {hits} landed",
        clean_hit(&b)
    ));
    ensure!(
        clean_hit(&b).0 == 2 && casts >= 10,
        "level {:?} after {casts} casts",
        clean_hit(&b)
    );

    ensure!(hits >= 8, "only {hits} of {casts} casts landed");

    // 4: at level 6 a use gives 2 EXP and costs 1 PXP
    gm(&mut b, &format!("skilllevel {CLEANHIT} 6"), 10).await?;
    let (exp, pxp) = (clean_hit(&b).1, b.skills().pxp);
    cast(&rig, &mut b, monster).await?;
    let after = (clean_hit(&b), b.skills().pxp);
    mark(&format!(
        "level 6: EXP {exp} -> {}, PXP {pxp} -> {}",
        after.0.1, after.1
    ));
    ensure!(
        after.0 == (6, exp + 2) && after.1 == pxp - 1,
        "wrong gain or cost"
    );

    // 5: it survives a relog
    b.leave(LeaveMode::CharSelect).await?;
    b.enter_world().await?;
    ensure!(
        (clean_hit(&b), b.skills().pxp) == after,
        "after the relog: {:?} {}",
        clean_hit(&b),
        b.skills().pxp
    );
    mark("relog");
    Ok(())
}

/// The skill reset is a rule of the skill points (v7): before, the scroll and `/InitSkillExp` change nothing.
#[test]
fn no_skill_reset() {
    run_test(60, reset()).unwrap();
}

async fn reset() -> Result<()> {
    use flyff_common::defs::item::II_SYS_SYS_SCR_RECCURENCE as SCROLL;
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.gm_level("Mercenary", 20, None).await?;
    gm(&mut b, &format!("skilllevel {CLEANHIT} 6"), 10).await?;
    gm(&mut b, &format!("createitem {SCROLL} 1"), 30).await?;
    let scroll = b.items().find(SCROLL).expect("the scroll").obj_id();
    b.use_item(scroll).await?;
    gm(&mut b, "InitSkillExp", 30).await?;
    b.leave(LeaveMode::CharSelect).await?;
    b.enter_world().await?;
    ensure!(
        clean_hit(&b).0 == 6 && b.skills().points == 0,
        "Clean Hit {:?}, {} points",
        clean_hit(&b),
        b.skills().points
    );
    ensure!(b.items().count_of(SCROLL) == 1, "the scroll was used up");
    Ok(())
}
