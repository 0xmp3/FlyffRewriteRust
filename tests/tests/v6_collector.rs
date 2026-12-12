//! The old collecting (`flyff_game::item::collect::early`; the v6 system `gameplay.v6_collecting`, always before v7): the catcher's
//! corpse, the collectors, whose corpse it is. Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`; on V15's data with
//! `FLYFF_BOT_PROFILE=v15 FLYFF_V6_PRESET=1` (the catchers come from `flyff_data::v6_collect`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use anyhow::{Context, Result, ensure};
use flyff_common::defs::item::{
    II_GEN_MAT_SUP_MINERAL as MINERAL, II_GEN_TOO_COL_NOMAL as NORMAL,
    II_GEN_TOO_COL_ULTRA as ULTRA,
};
use flyff_common::defs::obj::MI_MINECATCHER;
use flyff_common::defs::text::{TID_COLLECT_EMPTY, TID_COLLECT_ERROROTHER};
use flyff_e2e::bot::actions::combat::monsters_in_view;
use flyff_e2e::bot::{Bot, WalkMode};
use flyff_e2e::rig::{Crew, Rig, run_test};
use flyff_proto::pb;
use std::sync::Arc;
use std::time::{Duration, Instant};

const KILLER: usize = 0;
const OTHER: usize = 1;

async fn lines(rig: &Rig, c: &Crew, i: usize, lines: &[&str]) -> Result<()> {
    for l in lines {
        let a = rig.as_bot(i, l).await?;
        ensure!(a["result"] == "ok", "{} /{l}: {a}", Rig::name(i));
    }
    c.wait(1).await
}

async fn minerals(c: &Crew, i: usize) -> Result<i64> {
    c.look(i, |b| b.items().count_of(MINERAL)).await
}

async fn collect(c: &Crew, i: usize, target: u32) -> Result<()> {
    c.act(i, move |b: &mut Bot| {
        Box::pin(async move {
            b.send(pb::DoCollectReq { target });
            Ok(b.run_frames(30).await?)
        })
    })
    .await
}

/// Equips `item` from the bag, or takes off the weapon.
async fn hold(rig: &Rig, c: &Crew, i: usize, item: u32) -> Result<()> {
    lines(rig, c, i, &[&format!("createitem {item} 1")]).await?;
    c.act(i, move |b: &mut Bot| {
        Box::pin(async move {
            b.unequip(flyff_common::defs::neuz::PARTS_RWEAPON).await?;
            let obj = b.items().find(item).context("no tool")?.obj_id();
            b.equip(obj).await?;
            ensure!(
                b.items()
                    .equipped_at(flyff_common::defs::neuz::PARTS_RWEAPON)
                    .is_some_and(|x| x.item_id() == item),
                "item {item} cannot be worn"
            );
            Ok(())
        })
    })
    .await
}

/// A live MineCatcher by "Find on map": `(world, x, z)`. The name depends on the data: the v6 text fixes
/// (`V6_TEXT_FIXES=1`) spell it "Mine Catcher" as V15 does, the 2006 data "MineCatcher".
async fn find_catcher(rig: &Rig) -> Result<(u64, f64, f64)> {
    match rig.find("Mine Catcher").await {
        Ok(hit) => Ok(hit),
        Err(_) => rig.find("MineCatcher").await,
    }
}

async fn heard(c: &Crew, i: usize, tid: u32) -> Result<usize> {
    c.look(i, move |b| b.chat_log().defined_since(tid as i32, 0).len())
        .await
}

#[test]
fn collecting() {
    run_test(90, run()).unwrap();
}

async fn run() -> Result<()> {
    let t = Instant::now();
    let mark = |what: &str| println!("{:6.2}s  {what}", t.elapsed().as_secs_f64());
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let c = rig.crew(2).await?;
    let (world, x, z) = find_catcher(&rig).await?;
    for i in [KILLER, OTHER] {
        lines(&rig, &c, i, &["level Mercenary 20", "undying"]).await?;
        c.act(i, |b: &mut Bot| {
            b.expect_teleport();
            Box::pin(async { Ok(()) })
        })
        .await?;
        lines(&rig, &c, i, &[&format!("teleport {world} {x:.0} {z:.0}")]).await?;
        c.act(i, |b: &mut Bot| {
            Box::pin(async move {
                Ok(b.wait_until(Duration::from_secs(60), |b| {
                    b.world_ready() && monsters_in_view(b).iter().any(|m| m.prop == MI_MINECATCHER)
                })
                .await?)
            })
        })
        .await?;
    }
    let catcher = c
        .look(KILLER, |b| {
            monsters_in_view(b)
                .into_iter()
                .find(|m| m.prop == MI_MINECATCHER)
                .map(|m| m.id)
        })
        .await?
        .context("no catcher in view")?;
    mark("a MineCatcher spawned");

    // 1: a living one gives nothing
    hold(&rig, &c, KILLER, ULTRA).await?;
    collect(&c, KILLER, catcher).await?;
    c.wait(2).await?;
    ensure!(
        minerals(&c, KILLER).await? == 0,
        "a living catcher gave something"
    );

    // 2: killed; without a tool nothing, for the other one nothing yet
    lines(&rig, &c, KILLER, &["onekill", "aroundkill", "noonekill"]).await?;
    let near = |i: usize| {
        c.act(i, move |b: &mut Bot| {
            Box::pin(async move {
                let p = b.world().pos_of(catcher).context("no corpse")?;
                // 5 m is enough for the server; an obstacle may stop the walk 3 m away
                b.walk_to(p, WalkMode::Click, 4.0).await?;
                Ok(())
            })
        })
    };
    near(KILLER).await?;
    near(OTHER).await?;
    collect(&c, OTHER, catcher).await?;
    c.wait(2).await?;
    ensure!(minerals(&c, OTHER).await? == 0, "collected without a tool");
    hold(&rig, &c, OTHER, NORMAL).await?;
    collect(&c, OTHER, catcher).await?;
    c.wait(2).await?;
    ensure!(
        minerals(&c, OTHER).await? == 0 && heard(&c, OTHER, TID_COLLECT_ERROROTHER).await? == 1,
        "the corpse of another one"
    );
    mark("refused: alive, no tool, another one's corpse");

    // 3: Ultra: 20 of 20 a second, one Mineral each; walking ends it
    collect(&c, KILLER, catcher).await?;
    c.wait(10).await?;
    let n = minerals(&c, KILLER).await?;
    ensure!((9..=11).contains(&n), "{n} in 10 s");
    c.act(KILLER, |b: &mut Bot| {
        Box::pin(async move {
            let from = b.pos().context("no position")?;
            // one of the sides may be blocked: half a metre is enough to end it
            for (dx, dz) in [(-6.0, 0.0), (0.0, 6.0)] {
                let mut p = from;
                p.x += dx;
                p.z += dz;
                let _ = b.walk_to(p, WalkMode::Click, 3.0).await;
            }
            Ok(b.run_frames(60).await?)
        })
    })
    .await?;
    let n = minerals(&c, KILLER).await?;
    c.wait(4).await?;
    ensure!(
        minerals(&c, KILLER).await? == n,
        "still collecting after a walk"
    );
    mark(&format!("{n} Minerals, then a walk ended it"));

    // 4: after 40 s it is anybody's; the normal tool needs 50 units, 2.5 s
    c.wait(35).await?;
    collect(&c, OTHER, catcher).await?;
    c.wait(11).await?;
    let m = minerals(&c, OTHER).await?;
    ensure!((3..=5).contains(&m), "{m} in 11 s with the normal tool");
    mark(&format!("40 s later the other one collects: {m}"));

    // 5: both empty it (2000 units), or the 180 s are over: it ends for both and the corpse goes
    near(KILLER).await?;
    collect(&c, KILLER, catcher).await?;
    c.wait(70).await?;
    let (a, b) = (minerals(&c, KILLER).await?, minerals(&c, OTHER).await?);
    let heard_empty = heard(&c, KILLER, TID_COLLECT_EMPTY).await?;
    mark(&format!(
        "{a} and {b} Minerals, empty said {heard_empty} time(s)"
    ));
    ensure!(heard_empty == 1 && a + b >= 60, "it must be empty by now");
    c.wait(3).await?;
    let gone = c
        .look(KILLER, move |b| b.world().pos_of(catcher).is_none())
        .await?;
    ensure!(gone, "the empty corpse is still there");
    mark("the corpse is gone");
    Ok(())
}

/// From v7 on nothing changes: no catcher spawns, one made by a GM gives nothing and its corpse goes like any other.
#[test]
fn not_from_v7() {
    run_test(60, later()).unwrap();
}

async fn later() -> Result<()> {
    let version = ("gameplay.game_version".to_owned(), toml::Value::Integer(15));
    // without the v6 switch (`FLYFF_V6_PRESET` turns it on)
    let switch = (
        "gameplay.v6_collecting".to_owned(),
        toml::Value::Boolean(false),
    );
    let rig = Arc::new(Rig::v6_with(1, 1, |o| o.config_overrides.extend([version, switch])).await?);
    ensure!(find_catcher(&rig).await.is_err(), "a catcher spawned");
    let c = rig.crew(1).await?;
    lines(&rig, &c, KILLER, &["level Mercenary 20", "undying"]).await?;
    hold(&rig, &c, KILLER, ULTRA).await?;
    lines(
        &rig,
        &c,
        KILLER,
        &[&format!("createnpc {MI_MINECATCHER} 1 0")],
    )
    .await?;
    let catcher = c
        .look(KILLER, |b| {
            monsters_in_view(b)
                .into_iter()
                .find(|m| m.prop == MI_MINECATCHER)
                .map(|m| m.id)
        })
        .await?
        .context("the GM made no catcher")?;
    lines(&rig, &c, KILLER, &["onekill", "aroundkill", "noonekill"]).await?;
    collect(&c, KILLER, catcher).await?;
    c.wait(10).await?;
    ensure!(minerals(&c, KILLER).await? == 0, "collected from v7 on");
    let gone = c
        .look(KILLER, move |b| b.world().pos_of(catcher).is_none())
        .await?;
    ensure!(gone, "the corpse stayed");
    Ok(())
}

/// Side by side (the user, 2026-12-12): with the 2006 collecting on, V15's own collecting still works. V15's data only (its
/// collecting field next to Flaris; the 2006 data has none): skipped without `FLYFF_BOT_PROFILE=v15`.
#[test]
fn v15_collecting_beside() {
    if !Rig::on_v15() {
        println!("skipped: V15's collecting needs FLYFF_BOT_PROFILE=v15");
        return;
    }
    run_test(60, beside()).unwrap();
}

async fn beside() -> Result<()> {
    use flyff_common::defs::item::II_GEN_TOO_COL_NORMAL as V15_COLLECTOR;
    let rig = Arc::new(Rig::v6(1, 1).await?);
    let c = rig.crew(1).await?;
    // a collecting field (`RA_COLLECTING`) of V15's `WdMadrigal.rgn`, by Flaris
    lines(
        &rig,
        &c,
        KILLER,
        &["level Mercenary 60", "undying", "teleport 1 6967 3095"],
    )
    .await?;
    hold(&rig, &c, KILLER, V15_COLLECTOR).await?;
    let before = c.look(KILLER, |b| b.items().bag().len()).await?;
    c.act(KILLER, move |b: &mut Bot| {
        Box::pin(async move {
            b.send(pb::QueryStartCollecting {});
            // the first item at the tool's level 0: 105 passes of 16 ticks (about 112 s; the battery loses a point a pass)
            for _ in 0..100 {
                b.run_frames(120).await?;
                if b.items().bag().len() > before {
                    return Ok(());
                }
            }
            let tool = b
                .items()
                .equipped_at(flyff_common::defs::neuz::PARTS_RWEAPON)
                .map(|x| (x.item_id(), x.elem.hit_point));
            anyhow::bail!(
                "V15's collector brought nothing in 200 s: at {:?}, tool and battery {tool:?}",
                b.pos()
            )
        })
    })
    .await?;
    Ok(())
}
