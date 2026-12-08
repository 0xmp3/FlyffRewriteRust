//! A Ranger's skills wait for their cool-down (session 46, the user's play test of 2026-12-08: "they shoot with their bow twice,
//! and then they pause for a second and continue attacking"). The bot cast a skill every 3 s in place of a shot; Flame Arrow
//! cools 4 s (`propSkillAdd` `dwCooldown`), so every other cast was refused (step 16, `TID_GAME_SKILLWAITTIME`) and that turn sent
//! nothing. A level-63 Ranger with a bow, arrows and Flame Arrow fights on a ground of its level for 60 s: no cool-down refusals.
//! Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the pace.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_bot::playerbots::shop::{ShopAccess, go};
use flyff_common::defs::itemkind::{IK3_ARROW, IK3_BOW};
use flyff_common::defs::skill::SI_RAG_BOW_FLAMEARROW;
use flyff_common::defs::text::TID_GAME_SKILLWAITTIME;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::Arc;
use std::time::Duration;

#[test]
fn a_ranger_waits_for_its_skill() {
    run_test(240, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level JOB_RANGER 63", 30).await?;
    gm(&mut b, "undying", 10).await?;
    gm(&mut b, &format!("skilllevel {SI_RAG_BOW_FLAMEARROW} 5"), 20).await?;
    // the best bow of its level and a stack of arrows from the data
    let bow = b
        .shared
        .items()
        .filter(|r| r.kind3 == IK3_BOW && r.limit_level.is_some_and(|l| (40..=63).contains(&l)))
        .max_by_key(|r| r.limit_level)
        .map(|r| r.id)
        .unwrap();
    let arrow = b
        .shared
        .items()
        .filter(|r| r.kind3 == IK3_ARROW)
        .min_by_key(|r| r.cost)
        .map(|r| r.id)
        .unwrap();
    gm(&mut b, &format!("createitem {bow} 1"), 20).await?;
    gm(&mut b, &format!("createitem {arrow} 999"), 20).await?;
    b.run_frames(60).await?;
    for id in [bow, arrow] {
        let o = b.items().find(id).map(|it| it.obj_id()).unwrap();
        b.equip(o).await?;
        b.run_frames(30).await?;
    }
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let g = table
        .grounds
        .iter()
        .filter(|g| g.level.abs_diff(60) <= 4)
        .min_by_key(|g| g.level.abs_diff(60))
        .unwrap();
    let c = g.area.centre();
    ensure!(
        go(
            &mut b,
            &access,
            g.world,
            g.put_down(Vec3::new(c.x, 300.0, c.z))
        )
        .await?,
        "no teleport"
    );
    b.run_frames(60 * 3).await?;
    let texts0 = b.fight().texts.len();
    let t0 = b.frame();
    let (mut shots, mut casts, mut frames, mut kills) = (0u64, 0u64, 0u64, 0u32);
    while b.frame() < t0 + 60 * 60 {
        let Some(m) = monsters_in_view(&b)
            .into_iter()
            .filter(|m| m.killable && !m.flying && m.dist < 30.0)
            .min_by(|x, y| x.dist.total_cmp(&y.dist))
        else {
            b.run_frames(30).await?;
            continue;
        };
        let mut opts = AttackOpts::bow(0);
        opts.skill = Some(SI_RAG_BOW_FLAMEARROW);
        opts.within = Duration::from_secs(30);
        let r = b.attack_until_dead(m.id, m.pos, opts).await?;
        shots += u64::from(r.swings);
        casts += u64::from(r.casts);
        frames += r.frames;
        kills += u32::from(r.killed);
    }
    let waits = b.fight().texts[texts0..]
        .iter()
        .filter(|(_, t)| *t == TID_GAME_SKILLWAITTIME as i32)
        .count();
    let secs = frames as f64 / 60.0;
    println!(
        "on {} ({}): {kills} kills, {secs:.0} s fighting, {shots} shots + {casts} casts ({:.2} a second), {waits} refused for the cool-down",
        g.name,
        g.level,
        (shots + casts) as f64 / secs.max(1.0)
    );
    ensure!(casts > 0, "no Flame Arrow cast");
    ensure!(
        waits == 0,
        "{waits} casts refused for the cool-down (of {casts})"
    );
    Ok(())
}
