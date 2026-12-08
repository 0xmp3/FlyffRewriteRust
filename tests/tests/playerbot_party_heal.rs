//! A party's Ringmaster heals the player (session 46, the user's play test of 2026-12-08: "they dont heal, theyre on point with
//! buffs"). A level-60 Mercenary "player" (bot 0, scripted, not undying, no armour) fights on a ground of its level with a
//! level-62 Ringmaster playerbot (stick, Heal 10) in its party: the monsters bring the player's HP down, and the Ringmaster must
//! cast Heal on it.
//! Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the numbers, `FLYFF_PARTY_LOG` the party log.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_bot::playerbots::band::{PartyBook, PartyRules};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_common::defs::skill::{SI_ASS_HEAL_HEALING, SI_ASS_HEAL_PATIENCE};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The job change's Cheer Stick (Heal needs a stick in hand).
const CHEER_STICK: u32 = 8010;

#[test]
fn a_ringmaster_heals_the_player() {
    run_test(300, run()).unwrap();
}

async fn run() -> Result<()> {
    if std::env::var_os("FLYFF_PARTY_LOG").is_some() {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        let _ = tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_target(false),
            )
            .with(
                tracing_subscriber::filter::Targets::new()
                    .with_target("skill_refused", tracing::Level::DEBUG)
                    .with_target("party_trace", tracing::Level::DEBUG),
            )
            .try_init();
    }
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let book = Arc::new(PartyBook::default());
    let stop = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(BrainStats::default());
    let (r2, stop2, book2, s2) = (
        Arc::clone(&rig),
        Arc::clone(&stop),
        Arc::clone(&book),
        Arc::clone(&stats),
    );
    let task = tokio::spawn(async move {
        let mut b = r2.bot(1).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level JOB_RINGMASTER 62", 30).await?;
        gm(&mut b, &format!("createitem {CHEER_STICK} 1"), 20).await?;
        for (skill, level) in [(SI_ASS_HEAL_HEALING, 10), (SI_ASS_HEAL_PATIENCE, 4)] {
            gm(&mut b, &format!("skilllevel {skill} {level}"), 20).await?;
        }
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
            map: &map,
            claims: &claims,
            stats: &s2,
            table: &table,
            crowd: &crowd,
            job_changes: false,
            shops: None,
            party_rules: Some(PartyRules {
                parties: &book2,
                index: 1,
            }),
        };
        let report = |_: &Status| ();
        b.wait_until(Duration::from_secs(300), |b| !b.party().invites.is_empty())
            .await?;
        grind(&mut b, 1, p, &wits, &stop2, &report).await?;
        anyhow::Ok(())
    });

    // the player: a level-60 Mercenary without armour on a ground of about its level
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level JOB_BLADE 60", 30).await?;
    gm(&mut a, "noundying", 10).await?;
    let table = rig.server.hunting_table();
    let g = table
        .grounds
        .iter()
        .filter(|g| g.level.abs_diff(60) <= 4)
        .min_by_key(|g| g.level.abs_diff(60))
        .unwrap();
    let c = g.area.centre();
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport {} {:.0} {:.0}", g.world, c.x, c.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(60 * 3).await?;
    let name = Rig::name(1);
    gm(&mut a, &format!("summon {name}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
        .await?;
    let member = a.player_named(&name).unwrap();
    a.party_invite(member.id_player, false).await?;
    a.wait_until(Duration::from_secs(60), |b| {
        b.party()
            .party
            .as_ref()
            .is_some_and(|p| p.members.len() == 2)
    })
    .await?;
    a.run_frames(60 * 5).await?;

    // fights for 90 s; notes its lowest HP share and every heal that landed on it
    let until = a.frame() + 60 * 90;
    let (mut kills, mut lowest) = (0, 1.0f32);
    while a.frame() < until {
        let Some(m) = monsters_in_view(&a)
            .into_iter()
            .filter(|m| m.killable && !m.flying && m.dist < 25.0)
            .min_by(|x, y| x.dist.total_cmp(&y.dist))
        else {
            a.run_frames(30).await?;
            continue;
        };
        let mut opts = AttackOpts::melee();
        opts.within = Duration::from_secs(20);
        if a.attack_until_dead(m.id, m.pos, opts).await?.killed {
            kills += 1;
        }
        // the lowest HP of a hit taken (between two fights the heals have topped it up)
        let most = a.fight().vitals.hp_max_seen.max(1) as f32;
        if let Some(hp) = a.fight().taken.iter().map(|h| h.hp_after).min() {
            lowest = lowest.min(hp as f32 / most);
        }
        if a.fight().vitals.dead {
            break;
        }
    }
    let heals = stats.party_heals.load(Ordering::Relaxed);
    let v = &a.fight().vitals;
    println!(
        "on {} ({}): {kills} kills, the player's lowest HP {:.0} %, dead {}; the Ringmaster: {heals} heals, {} assists, {} buffs",
        g.name,
        g.level,
        lowest * 100.0,
        v.dead,
        stats.party_assists.load(Ordering::Relaxed),
        stats.party_buffs.load(Ordering::Relaxed),
    );

    stop.store(true, Ordering::Relaxed);
    let t = async { task.await };
    tokio::pin!(t);
    loop {
        tokio::select! {
            r = &mut t => { r??; break; }
            r = a.run_frames(4) => r?,
        }
    }
    ensure!(
        lowest < 0.8,
        "the player was never hurt below 80 % ({lowest})"
    );
    ensure!(heals >= 1, "the Ringmaster never healed the player");
    Ok(())
}
