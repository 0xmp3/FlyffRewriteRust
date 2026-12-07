//! Covered grounds (session 43, the user in game 2026-12-08): the Hoppre grounds of Darkon (~75) lie partly under rock; bots sent
//! there stayed high up, and Psykeepers then hit the monsters through it. Two causes, both checked here on every Hoppre ground:
//! - a bot teleported into land its client had not loaded yet "landed" in the air (a `Pending` land reads flat at the mover's own
//!   height) and hung there until it moved: the sim now lets it fall when the land arrives (`ClientSim::load_chunk`);
//! - the drop from high above the area's centre landed on whatever was highest: a bot is now put down at its ground's drop point,
//!   the biggest spawn line's `vPos` (where the monsters spawn), and falls the last metre.
//!
//! Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the table.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::monsters_in_view;
use flyff_bot::playerbots::shop::{ShopAccess, go};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::Arc;
use std::time::Duration;

#[test]
fn bots_land_on_the_hoppres_floor() {
    run_test(300, hoppres()).unwrap();
}

/// Lets the bot fall until its height holds for a second (at most 40 s); its height then.
async fn settle(b: &mut flyff_e2e::bot::Bot) -> Result<f32> {
    let mut last = f32::NAN;
    for _ in 0..40 {
        b.run_frames(60).await?;
        let y = b.pos().unwrap().y;
        if (y - last).abs() < 0.05 {
            return Ok(y);
        }
        last = y;
    }
    Ok(last)
}

/// Points of the area (a 5 m grid) under a static surface 4+ m above the land: how covered the ground is.
fn covered(b: &flyff_e2e::bot::Bot, area: [f32; 4]) -> (u32, u32) {
    let [x1, z1, x2, z2] = area;
    let (mut pts, mut covered) = (0, 0);
    let mut x = x1;
    while x <= x2 {
        let mut z = z1;
        while z <= z2 {
            pts += 1;
            let land = b.world().sim.land_height(x, z);
            let r = b
                .world()
                .sim
                .ray_cast(&[x, 600.0, z, 0.0, -1.0, 0.0, 600.0, 2.0]);
            if r[0] != 0.0 && r[2] > land + 4.0 {
                covered += 1;
            }
            z += 5.0;
        }
        x += 5.0;
    }
    (covered, pts)
}

async fn hoppres() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Psykeeper 72", 30).await?;
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let grounds: Vec<_> = table
        .grounds
        .iter()
        .filter(|g| g.name.contains("Hoppre"))
        .collect();
    ensure!(!grounds.is_empty(), "no Hoppre ground in the table");
    let mut bad = Vec::new();
    for g in grounds {
        let c = g.area.centre();
        let d = g.drop.expect("a ground of the spawn data has a drop point");
        // before: the host's drop from 150 m above the centre (the first one from Flaris: into land not loaded yet)
        let here = b.pos().unwrap();
        let above = Vec3::new(c.x, here.y.max(0.0) + 150.0, c.z);
        ensure!(go(&mut b, &access, g.world, above).await?, "no teleport");
        let y_old = settle(&mut b).await?;
        let land_old = b.world().sim.land_height(c.x, c.z);
        // it fell to the first surface down from above (the sim fix: no hanging in the air over land that loaded late)
        let top = b
            .world()
            .sim
            .ray_cast(&[c.x, 600.0, c.z, 0.0, -1.0, 0.0, 700.0, 3.0]);
        if top[0] != 0.0 && (y_old - top[2]).abs() > 1.0 {
            bad.push(format!(
                "{}: dropped above the centre it stays at {y_old:.1}, the first surface is at {:.1}",
                g.name, top[2]
            ));
        }
        // now: put down at the drop point
        let to = g.put_down(above);
        ensure!(go(&mut b, &access, g.world, to).await?, "no teleport");
        let y_new = settle(&mut b).await?;
        let me = b.pos().unwrap();
        let near = monsters_in_view(&b)
            .iter()
            .filter(|m| m.prop == g.prop && m.dist < 40.0)
            .count();
        let (cov, pts) = covered(&b, g.area.0);
        println!(
            "{} ({}) world {} area {:?}, {cov} of {pts} points covered: from above the centre the bot stood at {y_old:.1} (land {land_old:.1}); put down at ({:.0}, {:.1}, {:.0}) it stands at ({:.0}, {y_new:.1}, {:.0}), {near} of them within 40 m",
            g.name, g.level, g.world, g.area.0, d.x, d.y, d.z, me.x, me.z,
        );
        // on the spawn floor: where the server puts a monster of this line (`pick_position`: the first surface down from y + 1)
        let floor = b
            .world()
            .sim
            .world()
            .under_height(Vec3::new(d.x, d.y + 1.0, d.z));
        if (y_new - floor).abs() > 1.0 {
            bad.push(format!(
                "{} at ({:.0}, {:.0}): stands at {y_new:.1}, its monsters spawn at {floor:.1}",
                g.name, d.x, d.z
            ));
        }
    }
    ensure!(bad.is_empty(), "bots off the spawn floor: {bad:#?}");
    Ok(())
}
