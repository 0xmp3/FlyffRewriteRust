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

/// The line of sight (the user's call, 2026-12-08: the 2006 client's check in the bot, none on the server): a Psykeeper with a wand
/// on the rock right over a Small Hoppre. The bot's own fight sends nothing while the rock is in the way and gives up as stuck.
#[test]
fn no_shots_through_the_hoppres_roof() {
    run_test(300, roof_shots()).unwrap();
}

async fn roof_shots() -> Result<()> {
    use flyff_bot::bot::actions::combat::{AttackOpts, dist};
    use flyff_proto::pb;
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Psykeeper 72", 30).await?;
    gm(&mut b, "createitem 257 1", 20).await?;
    let wand = b.items().find(257).map(|it| it.obj_id()).unwrap();
    b.equip(wand).await?;
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    // a Small Hoppre with rock 6+ m over it: the bot is dropped onto the rock right above it
    let g = rig
        .server
        .hunting_table()
        .grounds
        .into_iter()
        .find(|g| g.name == "Small Hoppre" && g.area.0[0] > 2950.0)
        .unwrap();
    let c = g.drop.unwrap();
    ensure!(
        go(&mut b, &access, 1, Vec3::new(c.x, c.y + 1.0, c.z)).await?,
        "no teleport"
    );
    settle(&mut b).await?;
    // a monster with rock over it; the bot dropped onto the rock above it; again until one is still within the wand's reach and
    // behind the rock once the bot stands (they walk on while it falls)
    let mut found = None;
    for _ in 0..40 {
        let under_rock = monsters_in_view(&b)
            .into_iter()
            .filter(|m| m.prop == g.prop)
            .find_map(|m| {
                let r = b
                    .world()
                    .sim
                    .ray_cast(&[m.pos.x, 600.0, m.pos.z, 0.0, -1.0, 0.0, 600.0, 2.0]);
                (r[0] != 0.0 && r[2] > m.pos.y + 6.0).then_some((m, r[2]))
            });
        let Some((m, rock)) = under_rock else {
            b.run_frames(60).await?;
            continue;
        };
        ensure!(
            go(&mut b, &access, 1, Vec3::new(m.pos.x, rock + 3.0, m.pos.z)).await?,
            "no teleport"
        );
        let y = settle(&mut b).await?;
        if let Some(t) = monsters_in_view(&b)
            .into_iter()
            .find(|o| o.prop == g.prop && o.dist < 6.0 && o.pos.y < y - 5.0 && b.los_blocked(o.id))
        {
            found = Some((t, y));
            break;
        }
    }
    let (m, y) =
        found.ok_or_else(|| anyhow::anyhow!("no Small Hoppre within 6 m under the rock"))?;
    println!(
        "on the rock at {y:.1}: a monster at ({:.0}, {:.1}, {:.0}) below, the line blocked",
        m.pos.x, m.pos.y, m.pos.z
    );
    // the server (2006 has no line-of-sight check there)
    gm(&mut b, "undying", 10).await?;
    let seq = b.fight().seq();
    b.send(pb::MagicAttackReq {
        atk_msg: 36,
        target: m.id,
        param2: 0,
        param3: 0,
        magic_power: 0,
    });
    b.run_frames(60 * 3).await?;
    let through = b
        .fight()
        .dealt
        .iter()
        .filter(|h| h.defender == m.id && h.seq > seq)
        .count();
    // printed only: the server's own range test may refuse it from this high anyway
    println!("a bare MagicAttackReq through the rock: {through} hits");
    // the bot: no shot while the rock is in the way
    let mut opts = AttackOpts::wand(0);
    opts.give_up = Duration::from_secs(8);
    opts.within = Duration::from_secs(30);
    let seq = b.fight().seq();
    let out = b.attack_until_dead(m.id, m.pos, opts).await?;
    let me = b.pos().unwrap();
    println!(
        "the bot's fight: {out:?}; it ends at ({:.0}, {:.1}, {:.0}), {:.1} m from the monster",
        me.x,
        me.y,
        me.z,
        dist(me, out.last_pos)
    );
    ensure!(out.los_blocked > 0, "the bot never saw the rock in the way");
    ensure!(
        me.y < y - 5.0 || out.swings + out.casts == 0,
        "{} shots and {} casts sent from the rock",
        out.swings,
        out.casts
    );
    // any hit of the bot came from where it could see the monster: off the rock (it found a way round) or none at all
    let hits = b
        .fight()
        .dealt
        .iter()
        .filter(|h| h.defender == m.id && h.seq > seq)
        .count();
    ensure!(
        hits == 0 || me.y < y - 5.0,
        "{hits} hits from the rock at {:.1}",
        me.y
    );
    Ok(())
}

/// The way to the Small Mushpoie grounds of Darkon 3 (session 43, the user: bots get stuck a lot in the cramped Darkon 3; 30 host
/// bots of 78 stuck at three fixed points beside these grounds, 4-5 m up on ledges, still on their rides): `reach_ground` as the
/// brain runs it, from 150 m off with a ride. Each arrival ends off the ride, on the floor near the drop point (where the server
/// spawns a monster of the line), standing on the land.
#[test]
fn a_bot_reaches_the_small_mushpoies() {
    run_test(300, reach_mushpoies()).unwrap();
}

async fn reach_mushpoies() -> Result<()> {
    use std::sync::atomic::AtomicBool;
    const HOVER_BOARD: u32 = 5101;
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level JOB_KNIGHT 78", 30).await?;
    gm(&mut b, &format!("createitem {HOVER_BOARD} 1"), 20).await?;
    let board = b.items().find(HOVER_BOARD).map(|it| it.obj_id()).unwrap();
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let mut bad = Vec::new();
    for g in table
        .grounds
        .iter()
        .filter(|g| g.world == 1 && g.name == "Small Mushpoie")
    {
        let d = g.drop.unwrap();
        // 150 m off the drop point, on a cell a ride can take off from
        let mut start = false;
        for k in 0..24 {
            let a = k as f32 * std::f32::consts::TAU / 24.0;
            ensure!(
                go(
                    &mut b,
                    &access,
                    1,
                    Vec3::new(d.x + 150.0 * a.cos(), 300.0, d.z + 150.0 * a.sin())
                )
                .await?,
                "no teleport"
            );
            settle(&mut b).await?;
            if b.height_attr(b.pos().unwrap()) == 0 {
                start = true;
                break;
            }
        }
        ensure!(start, "no start cell around ({:.0}, {:.0})", d.x, d.z);
        let r = flyff_bot::playerbots::travel::reach_ground(
            &mut b,
            Some(board),
            g,
            g.area.centre(),
            Some(&access),
            &AtomicBool::new(false),
        )
        .await?;
        let y = settle(&mut b).await?;
        let at = b.pos().unwrap();
        let floor = b
            .world()
            .sim
            .world()
            .under_height(Vec3::new(d.x, d.y + 1.0, d.z));
        let off = (at.x - d.x).hypot(at.z - d.z);
        println!(
            "Small Mushpoie at ({:.0}, {:.0}): {r:?}; at ({:.1}, {y:.1}, {:.1}), {off:.1} m off, floor {floor:.1}, flying {}",
            d.x,
            d.z,
            at.x,
            at.z,
            b.flying()
        );
        // off the ride, near the drop point (the ride's drift: up to 15 m), standing on the land (not on a ledge or rock over it)
        let land = b.world().sim.land_height(at.x, at.z);
        if b.flying() || off > 15.0 || y > land + 2.5 {
            bad.push(format!(
                "({:.0}, {:.0}): {r:?}, {off:.1} m off at y {y:.1} (floor {floor:.1}), flying {}",
                d.x,
                d.z,
                b.flying()
            ));
        }
    }
    ensure!(bad.is_empty(), "{bad:#?}");
    Ok(())
}
