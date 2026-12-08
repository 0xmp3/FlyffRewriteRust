//! Party mode of the playerbots (session 35, `flyff_bot::playerbots::party`): a level-20 Ringmaster playerbot grinds; a level-1
//! "player" (bot 0, scripted) invites it, fights the monsters around the start, then walks off. The playerbot accepts, stays out of
//! the fights (a Ringmaster with Heal is pure support since session 46), heals the player when the player's HP runs low, and follows the walk. Lockstep v6. Needs `FLYFF_RESOURCE` and
//! `FLYFF_V6_HOME`; `-- --nocapture` prints the numbers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::WalkMode;
use flyff_bot::bot::actions::combat::{dist, monsters_in_view};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn party_mode() {
    run_test(300, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let stats = Arc::new(BrainStats::default());
    let stop = Arc::new(AtomicBool::new(false));
    // the playerbot: its own task, as on the host
    let (r2, s2, stop2) = (Arc::clone(&rig), Arc::clone(&stats), Arc::clone(&stop));
    let (pos_tx, pos_rx) = tokio::sync::watch::channel(None::<Vec3>);
    let pbot = tokio::spawn(async move {
        let mut b = r2.bot(1).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level Assist 20", 30).await?;
        // Heal needs a stick: the job change's CheerStickDevotion (the brain's gear step puts it on)
        gm(&mut b, "createitem 8010 1", 20).await?;
        let p = (0..4000)
            .map(personality)
            .find(|p| p.archetype == Archetype::Ringmaster && p.kind == Kind::Casual)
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
            shops: None,
            party_rules: None,
        };
        let report = |_: &Status| ();
        grind(&mut b, 1, p, &wits, &stop2, &report).await?;
        let _ = pos_tx.send(b.pos());
        anyhow::Ok(b)
    });

    // the player
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    // to the lowest ground of Madrigal (no fence between the player and its monsters), the playerbot summoned along
    let table = rig.server.hunting_table();
    let g = table
        .grounds
        .iter()
        .find(|g| g.world == flyff_bot::playerbots::hunting::MADRIGAL)
        .unwrap();
    let c = g.area.centre();
    println!("on {} (level {})", g.name, g.level);
    a.expect_teleport();
    gm(&mut a, &format!("teleport 1 {:.0} {:.0}", c.x, c.z), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let name = Rig::name(1);
    // the playerbot logs in and levels in its own task: wait for it before the summon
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
    println!("in a party with {name}");

    // fights around the start for 60 s of game time
    let until = a.frame() + 60 * 60;
    let mut kills = 0;
    let mut lowest = i32::MAX;
    // how far the playerbot strays while the player fights (the user saw bots run off for ten seconds, 2026-12-05)
    let mut stray = 0.0f32;
    while a.frame() < until {
        if let (Some(me), Some(pb)) = (a.pos(), a.player_named(&name))
            && let Some(at) = a.world().pos_of(pb.obj)
        {
            stray = stray.max(dist(me, at));
        }
        if a.fight().vitals.dead {
            break;
        }
        let Some(m) = monsters_in_view(&a)
            .into_iter()
            .filter(|m| m.killable && !m.flying && m.level <= 6)
            .min_by(|x, y| x.dist.total_cmp(&y.dist))
        else {
            a.run_frames(30).await?;
            continue;
        };
        if !flyff_bot::playerbots::brain::approach(&mut a, m.pos).await? {
            a.run_frames(30).await?;
            continue;
        }
        let r = a
            .attack_until_dead(
                m.id,
                m.pos,
                flyff_bot::bot::actions::combat::AttackOpts::melee(),
            )
            .await?;
        if r.killed {
            kills += 1;
        }
        lowest = lowest.min(a.fight().vitals.hp.unwrap_or(i32::MAX));
    }
    let assists = stats.party_assists.load(Ordering::Relaxed);
    println!("the playerbot strayed at most {stray:.1} m from the player while fighting");
    println!(
        "player: {kills} kills, lowest HP {lowest}, dead {}; playerbot: {} joins, {assists} assists, {} heals, {} kills",
        a.fight().vitals.dead,
        stats.party_joins.load(Ordering::Relaxed),
        stats.party_heals.load(Ordering::Relaxed),
        stats.kills.load(Ordering::Relaxed),
    );

    // the player walks 40 m away; the playerbot follows
    let here = a.pos().unwrap();
    let to = Vec3::new(here.x + 40.0, here.y, here.z);
    let _ = a.walk_to(to, WalkMode::Click, 2.0).await;
    a.run_frames(60 * 8).await?;
    let lead_at = a.pos().unwrap();
    stop.store(true, Ordering::Relaxed);
    // the playerbot's brain ends at its next round; the player plays on meanwhile (lockstep)
    let pb = loop {
        tokio::select! {
            r = async { pos_rx.clone().wait_for(Option::is_some).await.map(|p| *p) } => break r.ok().flatten(),
            r = a.run_frames(4) => r?,
        }
    };
    let gap = pb.map_or(f32::MAX, |p| dist(p, lead_at));
    println!("after the walk: the playerbot is {gap:.1} m from the player");
    let _ = tokio::time::timeout(Duration::from_secs(5), pbot).await;

    ensure!(
        stats.party_joins.load(Ordering::Relaxed) == 1,
        "the invitation was not accepted"
    );
    // a Ringmaster with Heal is pure support in a party (the user, 2026-12-08, `b8d255e`): it never joins the fight
    ensure!(
        assists == 0,
        "the pure-support Ringmaster joined the player's fight {assists} times"
    );
    ensure!(stray < 20.0, "the playerbot ran off: {stray:.1} m");
    ensure!(gap < 12.0, "the playerbot did not follow: {gap:.1} m");
    ensure!(
        stats.party_heals.load(Ordering::Relaxed) >= 1,
        "the player fell to {lowest} HP and got no heal"
    );
    ensure!(!a.fight().vitals.dead, "the player died beside its healer");
    Ok(())
}
