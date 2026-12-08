//! A playerbot's death (session 35; the user, 2026-12-05): it waits 10 s for a Resurrection and accepts one; without one it revives at
//! the lodestar, and in a party it is set back beside its leader instead of walking back. A level-40 Assist "player" (bot 0, scripted)
//! with a level-20 Blade playerbot in its party on the Small Aibatts: the playerbot is killed twice by a GM line, resurrected the first
//! time, left alone the second. Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the steps.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Context, Result, ensure};
use flyff_bot::bot::actions::combat::dist;
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::{GroundUse, MADRIGAL};
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::ShopAccess;
use flyff_common::defs::skill::{SI_ASS_HEAL_PATIENCE, SI_ASS_HEAL_RESURRECTION};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const MAY_STICK: u32 = 180;

#[test]
fn death_in_a_party() {
    run_test(300, run()).unwrap();
}

/// A GM line as bot `i` (the admin console) while the player plays on (lockstep).
async fn as_bot(rig: &Rig, a: &mut Bot, i: usize, line: &str) -> Result<()> {
    let call = rig.as_bot(i, line);
    tokio::pin!(call);
    loop {
        tokio::select! {
            r = &mut call => {
                let v = r?;
                ensure!(v["result"] == "ok", "/{line}: {v}");
                return Ok(());
            }
            r = a.run_frames(4) => r?,
        }
    }
}

/// The playerbot's place as the player sees it.
fn pbot_at(a: &Bot, name: &str) -> Option<flyff_sim::num::Vec3> {
    let p = a.player_named(name)?;
    a.world().pos_of(p.obj)
}

async fn run() -> Result<()> {
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let stats = Arc::new(BrainStats::default());
    let stop = Arc::new(AtomicBool::new(false));
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let (r2, s2, stop2) = (Arc::clone(&rig), Arc::clone(&stats), Arc::clone(&stop));
    let pbot = tokio::spawn(async move {
        let mut b = r2.bot(1).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level Mercenary 20", 30).await?;
        let p = (0..4000)
            .map(personality)
            .find(|p| p.archetype == Archetype::Blade && p.kind == Kind::Casual)
            .unwrap();
        let table = r2.server.hunting_table();
        let (map, claims, crowd) = (
            HuntingMap::default(),
            Claims::default(),
            GroundUse::default(),
        );
        let wits = Wits {
            kit_level: 0,
            fashion: false,
            party_chatter: 100,
            gate: None,
            map: &map,
            claims: &claims,
            stats: &s2,
            table: &table,
            crowd: &crowd,
            job_changes: false,
            shops: Some(&access),
            party_rules: None,
        };
        let report = |_: &Status| ();
        // it stands where the player summons it until its invitation comes (it would set off for its own ground;
        // `playerbot_party` covers the answer of a bot that is busy)
        b.wait_until(Duration::from_secs(300), |b| !b.party().invites.is_empty())
            .await?;
        grind(&mut b, 1, p, &wits, &stop2, &report).await?;
        anyhow::Ok(())
    });

    // the player: an Assist with a stick, on the lowest ground of Madrigal, the playerbot summoned and invited
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level Assist 40", 30).await?;
    gm(&mut a, &format!("createitem {MAY_STICK} 1"), 20).await?;
    // Resurrection needs Patience at level 4 (as `tests/v6_resurrection.rs`)
    gm(&mut a, &format!("skilllevel {SI_ASS_HEAL_PATIENCE} 4"), 20).await?;
    let stick = a.items().find(MAY_STICK).context("no May Stick")?.obj_id();
    a.equip(stick).await?;
    let table = rig.server.hunting_table();
    let g = table.grounds.iter().find(|g| g.world == MADRIGAL).unwrap();
    let c = g.area.centre();
    a.expect_teleport();
    gm(&mut a, &format!("teleport 1 {:.0} {:.0}", c.x, c.z), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let name = Rig::name(1);
    a.run_frames(60 * 5).await?;
    gm(&mut a, &format!("summon {name}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
        .await?;
    let member = a.player_named(&name).unwrap();
    a.party_invite(member.id_player, false).await?;
    a.wait_until(Duration::from_secs(10), |b| {
        b.party()
            .party
            .as_ref()
            .is_some_and(|p| p.members.len() == 2)
    })
    .await?;
    // let it settle beside the player
    a.run_frames(60 * 5).await?;
    as_bot(&rig, &mut a, 1, "noundying").await?;

    // 1. killed, then resurrected by the player within the 10 s: it accepts and stays
    as_bot(&rig, &mut a, 0, &format!("kill {name}")).await?;
    a.run_frames(60 * 2).await?;
    let target = a
        .player_named(&name)
        .context("the dead one is not in view")?;
    let cast = a.use_skill(SI_ASS_HEAL_RESURRECTION, target.obj).await?;
    ensure!(cast.accepted(), "the Resurrection was refused: {cast:?}");
    a.run_frames(60 * 6).await?;
    let resurrected = stats.resurrected.load(Ordering::Relaxed);
    let near1 = match (a.pos(), pbot_at(&a, &name)) {
        (Some(me), Some(p)) => dist(me, p),
        _ => f32::MAX,
    };
    println!("1. resurrected {resurrected}, {near1:.1} m from the player");

    // 2. killed and left alone: after 10 s the lodestar, then set back beside the player
    as_bot(&rig, &mut a, 0, &format!("kill {name}")).await?;
    let until = a.frame() + 60 * 40;
    while a.frame() < until && stats.back_to_party.load(Ordering::Relaxed) == 0 {
        a.run_frames(30).await?;
    }
    a.run_frames(60 * 3).await?;
    let near2 = match (a.pos(), pbot_at(&a, &name)) {
        (Some(me), Some(p)) => dist(me, p),
        _ => f32::MAX,
    };
    let back = stats.back_to_party.load(Ordering::Relaxed);
    println!(
        "2. deaths {}, back to the party {back}, {near2:.1} m from the player",
        stats.deaths.load(Ordering::Relaxed)
    );
    stop.store(true, Ordering::Relaxed);
    // the playerbot's brain ends at its next round; the player plays on meanwhile (lockstep)
    let pb = async { pbot.await };
    tokio::pin!(pb);
    loop {
        tokio::select! {
            r = &mut pb => { r??; break; }
            r = a.run_frames(4) => r?,
        }
    }

    // its canned party lines (session 47, `playerbots::lines`): "rez pls", "ty" and the like, by chance
    let lines: Vec<String> = a
        .chat_log()
        .lines
        .iter()
        .filter(|l| l.channel == flyff_bot::bot::chat::Channel::Party && l.from != a.me().name)
        .map(|l| l.text.clone())
        .collect();
    println!("the playerbot's party lines: {lines:?}");
    ensure!(resurrected == 1, "the Resurrection was not accepted");
    ensure!(
        near1 < 15.0,
        "after the Resurrection it is {near1:.1} m away"
    );
    ensure!(back == 1, "it was not set back beside the player");
    ensure!(near2 < 15.0, "after the lodestar it is {near2:.1} m away");
    Ok(())
}
