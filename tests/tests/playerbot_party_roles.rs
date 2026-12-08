//! Party roles of the playerbots (session 46, `flyff_bot::playerbots::party`; the user's decisions of 2026-12-08 in
//! `Documents/Flyff/notes/playerbots.md`, "Session 46"). A level-30 "player" (bot 0, scripted) invites four level-30 playerbots: a
//! Full Assist, a Blade and two Knights. The fourth is one too many for a player of 30 (`band::bots_welcome`): it declines. The
//! player fights around the start; then a GM line kills the Blade.
//!
//! Checked: the willingness rule, the Full Assist's buffs on the members and itself, that it never fights, that the melee bots
//! join only the party's fights, and the Full Assist's Resurrection on the dead Blade, which the Blade accepts. Lockstep v6. Needs
//! `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the numbers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::Bot;
use flyff_bot::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_bot::bot::buffs::BUFF_SKILL;
use flyff_bot::playerbots::band::{PartyBook, PartyRules};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::{GroundUse, MADRIGAL};
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_common::defs::skill::{
    SI_ASS_CHEER_HEAPUP, SI_ASS_CHEER_QUICKSTEP, SI_ASS_HEAL_HEALING, SI_ASS_HEAL_PATIENCE,
    SI_ASS_HEAL_RESURRECTION,
};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The job change's Cheer Stick (Heal and the cheers need a stick in hand).
const CHEER_STICK: u32 = 8010;

#[test]
fn party_roles() {
    run_test(420, run()).unwrap();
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

async fn run() -> Result<()> {
    // `FLYFF_PARTY_LOG`: the server's reasons for refused skills, and the bots' party log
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
                    .with_target("playerbots", tracing::Level::INFO),
            )
            .try_init();
    }
    let rig = Arc::new(Rig::v6(5, 5).await?);
    let book = Arc::new(PartyBook::default());
    let stop = Arc::new(AtomicBool::new(false));
    // bot 1 Full Assist, 2 Blade, 3 and 4 Knights
    let cast = [
        (Archetype::FullAssist, "Assist"),
        (Archetype::Blade, "Mercenary"),
        (Archetype::Knight, "Mercenary"),
        (Archetype::Knight, "Mercenary"),
    ];
    let mut stats = Vec::new();
    let mut tasks = Vec::new();
    for (k, (arch, job)) in cast.into_iter().enumerate() {
        let i = k + 1;
        let s = Arc::new(BrainStats::default());
        stats.push(Arc::clone(&s));
        let (r2, stop2, book2) = (Arc::clone(&rig), Arc::clone(&stop), Arc::clone(&book));
        tasks.push(tokio::spawn(async move {
            let mut b = r2.bot(i).await?;
            b.wait_until(Duration::from_secs(30), |b| b.world_ready())
                .await?;
            gm(&mut b, &format!("level {job} 30"), 30).await?;
            if arch == Archetype::FullAssist {
                gm(&mut b, &format!("createitem {CHEER_STICK} 1"), 20).await?;
                // the cheers need Heal 3, Resurrection Patience 4, Circle Healing Resurrection 4 (the data's prerequisites): a Full
                // Assist of 30 that healed its way up has them
                for (skill, level) in [
                    (SI_ASS_HEAL_HEALING, 5),
                    (SI_ASS_HEAL_PATIENCE, 4),
                    (SI_ASS_HEAL_RESURRECTION, 4),
                    (SI_ASS_CHEER_HEAPUP, 4),
                    (SI_ASS_CHEER_QUICKSTEP, 4),
                ] {
                    gm(&mut b, &format!("skilllevel {skill} {level}"), 20).await?;
                }
            }
            let p = (0..4000)
                .map(personality)
                .find(|p| p.archetype == arch && p.kind == Kind::Casual)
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
                stats: &s,
                table: &table,
                crowd: &crowd,
                job_changes: false,
                shops: None,
                party_rules: Some(PartyRules {
                    parties: &book2,
                    index: i as u32,
                }),
            };
            let report = |_: &Status| ();
            // it stands where the player summons it until its invitation comes (a bot of 30 would set off for its own ground)
            b.wait_until(Duration::from_secs(300), |b| !b.party().invites.is_empty())
                .await?;
            grind(&mut b, i as u32, p, &wits, &stop2, &report).await?;
            anyhow::Ok(())
        }));
    }

    // the player: a level-30 Mercenary on the lowest ground of Madrigal
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level Mercenary 30", 30).await?;
    let table = rig.server.hunting_table();
    let g = table.grounds.iter().find(|g| g.world == MADRIGAL).unwrap();
    let c = g.area.centre();
    a.expect_teleport();
    gm(&mut a, &format!("teleport 1 {:.0} {:.0}", c.x, c.z), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(60 * 8).await?;
    // three join one by one; the fourth is one bot too many for a player of 30
    for i in 1..=4 {
        let name = Rig::name(i);
        gm(&mut a, &format!("summon {name}"), 60).await?;
        a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
            .await?;
        let member = a.player_named(&name).unwrap();
        a.party_invite(member.id_player, false).await?;
        let want = i.min(3) + 1;
        if i < 4 {
            let joined = a
                .wait_until(Duration::from_secs(60), |b| {
                    b.party()
                        .party
                        .as_ref()
                        .is_some_and(|p| p.members.len() == want)
                })
                .await;
            if joined.is_err() {
                let d: Vec<u64> = stats
                    .iter()
                    .map(|s| s.party_declines.load(Ordering::Relaxed))
                    .collect();
                let j: Vec<u64> = stats
                    .iter()
                    .map(|s| s.party_joins.load(Ordering::Relaxed))
                    .collect();
                let done: Vec<bool> = tasks.iter().map(|t| t.is_finished()).collect();
                let pos = a
                    .player_named(&name)
                    .and_then(|p| a.world().pos_of(p.obj))
                    .zip(a.pos())
                    .map(|(p, me)| flyff_bot::bot::actions::combat::dist(p, me));
                for t in tasks.iter_mut().filter(|t| t.is_finished()) {
                    if let Ok(r) = t.await {
                        println!("a task ended: {r:?}");
                    }
                }
                anyhow::bail!(
                    "{name} did not join: declines {d:?}, joins {j:?}, tasks ended {done:?}, {pos:?} m away"
                );
            }
        } else {
            let declines = &stats[3];
            let t0 = a.frame();
            while a.frame() < t0 + 60 * 60 && declines.party_declines.load(Ordering::Relaxed) == 0 {
                a.run_frames(30).await?;
            }
        }
        println!("invited {name}");
    }
    a.run_frames(60 * 10).await?;
    let size = a.party().party.as_ref().map_or(0, |p| p.members.len());
    let declined = stats[3].party_declines.load(Ordering::Relaxed);
    println!("party of {size}; the fourth declined {declined}");

    // fights around the start for 90 s of game time
    let until = a.frame() + 60 * 90;
    let mut kills = 0;
    while a.frame() < until {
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
        if a.attack_until_dead(m.id, m.pos, AttackOpts::melee())
            .await?
            .killed
        {
            kills += 1;
        }
        // a pause between pulls: the buffer's window
        a.run_frames(60 * 2).await?;
    }
    let player_buffs: Vec<u32> = a
        .buffs()
        .all()
        .filter(|e| e.kind == BUFF_SKILL)
        .map(|e| e.id)
        .collect();
    let n = |i: usize, f: fn(&BrainStats) -> &std::sync::atomic::AtomicU64| {
        f(&stats[i]).load(Ordering::Relaxed)
    };
    println!(
        "player: {kills} kills, buffs on it {player_buffs:?}; full assist: {} party buffs, {} heals, {} assists, {} kills, {} hits held back",
        n(0, |s| &s.party_buffs),
        n(0, |s| &s.party_heals),
        n(0, |s| &s.party_assists),
        n(0, |s| &s.kills),
        n(0, |s| &s.party_held_back),
    );
    for (i, who) in [(1, "blade"), (2, "knight")] {
        println!(
            "{who}: {} assists, {} kills",
            n(i, |s| &s.party_assists),
            n(i, |s| &s.kills)
        );
    }

    // the Blade dies; the Full Assist revives it within its 10 s wait
    let blade = Rig::name(2);
    as_bot(&rig, &mut a, 2, "noundying").await?;
    as_bot(&rig, &mut a, 0, &format!("kill {blade}")).await?;
    let until = a.frame() + 60 * 20;
    while a.frame() < until && n(1, |s| &s.resurrected) == 0 {
        a.run_frames(30).await?;
    }
    println!(
        "the Blade: {} deaths, {} resurrected; the full assist cast {} Resurrections",
        n(1, |s| &s.deaths),
        n(1, |s| &s.resurrected),
        n(0, |s| &s.party_revives),
    );

    stop.store(true, Ordering::Relaxed);
    for t in tasks {
        let t = async { t.await };
        tokio::pin!(t);
        loop {
            tokio::select! {
                r = &mut t => { r??; break; }
                r = a.run_frames(4) => r?,
            }
        }
    }

    ensure!(size == 4, "the party has {size} members, not 4");
    ensure!(declined == 1, "the fourth bot did not decline");
    ensure!(
        n(0, |s| &s.party_buffs) >= 3,
        "the Full Assist cast few buffs"
    );
    ensure!(
        !player_buffs.is_empty(),
        "no buff of the Full Assist on the player"
    );
    ensure!(
        n(0, |s| &s.party_assists) == 0 && n(0, |s| &s.kills) == 0,
        "the Full Assist fought"
    );
    ensure!(
        n(1, |s| &s.party_assists) + n(2, |s| &s.party_assists) >= 1,
        "the melee bots never joined the party's fight"
    );
    ensure!(n(0, |s| &s.party_revives) >= 1, "no Resurrection cast");
    ensure!(
        n(1, |s| &s.resurrected) == 1,
        "the Blade did not take the Resurrection"
    );
    Ok(())
}
