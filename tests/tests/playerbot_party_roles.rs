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
                    .with_target("playerbots", tracing::Level::INFO)
                    .with_target("party_trace", tracing::Level::DEBUG),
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
                party_chatter: 100,
                gate: None,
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

/// The user's test of 2026-12-08: a bot that joined started following only after 3-4 minutes. A level-40 Blade without gear of
/// its level (as after a jump to the player's level) joins a level-40 player who stands still, with the shops open: it must stand
/// beside the player soon after the accept. Prints the seconds and the shop trips.
#[test]
fn a_new_member_follows_at_once() {
    run_test(400, follows_at_once()).unwrap();
}

async fn follows_at_once() -> Result<()> {
    use flyff_bot::bot::actions::combat::dist;
    use flyff_bot::playerbots::shop::ShopAccess;
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let stats = Arc::new(BrainStats::default());
    let book = Arc::new(PartyBook::default());
    let stop = Arc::new(AtomicBool::new(false));
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let (r2, s2, stop2, book2) = (
        Arc::clone(&rig),
        Arc::clone(&stats),
        Arc::clone(&stop),
        Arc::clone(&book),
    );
    let pbot = tokio::spawn(async move {
        let mut b = r2.bot(1).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level Mercenary 40", 30).await?;
        // the host's start purse (`bots.start_gold`): it can buy the gear of its level
        gm(&mut b, "getgold 1000000", 30).await?;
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

    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level Mercenary 40", 30).await?;
    let table = rig.server.hunting_table();
    let g = table.grounds.iter().find(|g| g.world == MADRIGAL).unwrap();
    let c = g.area.centre();
    a.expect_teleport();
    gm(&mut a, &format!("teleport 1 {:.0} {:.0}", c.x, c.z), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(60 * 5).await?;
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
    let joined = a.frame();
    // the player stands still; the bot is "beside" it when within the follow distance for 5 s in a row
    let mut near_since = None;
    let mut beside_at = None;
    let mut away = 0u64;
    while a.frame() < joined + 60 * 240 {
        let d = a
            .player_named(&name)
            .and_then(|p| a.world().pos_of(p.obj))
            .zip(a.pos())
            .map_or(f32::MAX, |(p, me)| dist(p, me));
        if d < 8.0 {
            let since = *near_since.get_or_insert(a.frame());
            if a.frame() >= since + 300 {
                beside_at = Some(since);
                break;
            }
        } else {
            near_since = None;
            away += 30;
        }
        a.run_frames(30).await?;
    }
    let secs = beside_at.map(|f| (f - joined) as f32 / 60.0);
    println!(
        "beside the player after {secs:?} s ({:.0} s away in all); shop trips {}",
        away as f32 / 60.0,
        stats.shop_trips.load(Ordering::Relaxed)
    );
    // the player goes out of the bot's sight: 120 m (a walk on the server's map positions) and 400 m (set back beside it)
    let mut gaps = Vec::new();
    for off in [120.0f32, 400.0] {
        let at = a.pos().unwrap();
        a.expect_teleport();
        gm(
            &mut a,
            &format!("teleport 1 {:.0} {:.0}", at.x + off, at.z),
            60,
        )
        .await?;
        a.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        let t0 = a.frame();
        let mut reached = None;
        while a.frame() < t0 + 60 * 90 {
            let d = a
                .player_named(&name)
                .and_then(|p| a.world().pos_of(p.obj))
                .zip(a.pos())
                .map_or(f32::MAX, |(p, me)| dist(p, me));
            if d < 8.0 {
                reached = Some((a.frame() - t0) as f32 / 60.0);
                break;
            }
            a.run_frames(30).await?;
        }
        println!("after a {off} m teleport the bot came in {reached:?} s");
        gaps.push(reached);
    }
    stop.store(true, Ordering::Relaxed);
    let t = async { pbot.await };
    tokio::pin!(t);
    loop {
        tokio::select! {
            r = &mut t => { r??; break; }
            r = a.run_frames(4) => r?,
        }
    }
    ensure!(
        secs.is_some_and(|s| s < 20.0),
        "the new member stood beside the player only after {secs:?} s"
    );
    ensure!(
        gaps.iter().all(|g| g.is_some_and(|s| s < 60.0)),
        "the bot did not follow the player out of sight: {gaps:?}"
    );
    Ok(())
}

/// Runs an admin call while bot `b` keeps playing (lockstep: the call waits for the game thread).
async fn admin<F: std::future::Future<Output = anyhow::Result<()>>>(
    b: &mut Bot,
    f: F,
) -> Result<()> {
    tokio::pin!(f);
    loop {
        tokio::select! {
            r = &mut f => return r,
            r = b.run_frames(4) => r?,
        }
    }
}

/// The user's test of 2026-12-08, again after the map positions: bots still followed only 3-4 minutes after the join. Their bots
/// were fresh (`bots.reset`) and below the player's 63: the join jumps them, across the second job change at 60. Here a level-59
/// Knight-to-be joins a level-63 player 25 m away, the jump and the job changes done as the host does them (`climb`, `GrindEnd`):
/// it must stand beside the player soon. Prints the seconds, what ended each round and the shop trips.
#[test]
fn a_jumped_member_follows_soon() {
    run_test(400, jumped_follows()).unwrap();
}

async fn jumped_follows() -> Result<()> {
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
                    .with_target("playerbots", tracing::Level::INFO)
                    .with_target("party_trace", tracing::Level::DEBUG),
            )
            .try_init();
    }
    use flyff_bot::bot::actions::combat::dist;
    use flyff_bot::playerbots::brain::GrindEnd;
    use flyff_bot::playerbots::jobs;
    use flyff_bot::playerbots::shop::ShopAccess;
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let stats = Arc::new(BrainStats::default());
    let book = Arc::new(PartyBook::default());
    let stop = Arc::new(AtomicBool::new(false));
    let token = rig.server.admin_token()?;
    let access = ShopAccess {
        addr: rig.addr(),
        token: token.clone(),
        table: Arc::new(rig.server.shop_table()),
    };
    let ends = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (r2, s2, stop2, book2, ends2) = (
        Arc::clone(&rig),
        Arc::clone(&stats),
        Arc::clone(&stop),
        Arc::clone(&book),
        Arc::clone(&ends),
    );
    let pbot = tokio::spawn(async move {
        let mut b = r2.bot(1).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level Mercenary 59", 30).await?;
        gm(&mut b, "getgold 1000000", 30).await?;
        let slot = b.ensure_character().await?;
        let p = (0..4000)
            .map(personality)
            .find(|p| p.archetype == Archetype::Knight && p.kind == Kind::Casual)
            .unwrap();
        let table = r2.server.hunting_table();
        let (map, claims, crowd) = (
            HuntingMap::default(),
            Claims::default(),
            GroundUse::default(),
        );
        let (addr, token) = (access.addr, access.token.clone());
        b.wait_until(Duration::from_secs(300), |b| !b.party().invites.is_empty())
            .await?;
        let t0 = b.frame();
        loop {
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
                job_changes: true,
                shops: Some(&access),
                party_rules: Some(PartyRules {
                    parties: &book2,
                    index: 1,
                }),
            };
            let report = |_: &Status| ();
            let end = grind(&mut b, 1, p, &wits, &stop2, &report).await?;
            ends2
                .lock()
                .unwrap()
                .push(format!("{:.1} s: {end:?}", (b.frame() - t0) as f32 / 60.0));
            match end {
                GrindEnd::Stopped => break,
                // the host's `climb`: to 60, the second job, then the party's level
                GrindEnd::Jump(to) => {
                    admin(&mut b, jobs::set_level(addr, &token, slot.id_player, 60)).await?;
                    admin(
                        &mut b,
                        jobs::change_second(addr, &token, slot.id_player, &slot.name, p.archetype),
                    )
                    .await?;
                    admin(&mut b, jobs::set_level(addr, &token, slot.id_player, to)).await?;
                    let _ = b
                        .wait_until(Duration::from_secs(10), |b| b.fight().vitals.level >= to)
                        .await;
                }
                GrindEnd::JobChange => {
                    admin(
                        &mut b,
                        jobs::change_second(addr, &token, slot.id_player, &slot.name, p.archetype),
                    )
                    .await?;
                }
            }
        }
        anyhow::Ok(())
    });

    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level JOB_KNIGHT 63", 30).await?;
    let table = rig.server.hunting_table();
    let g = table.grounds.iter().find(|g| g.world == MADRIGAL).unwrap();
    let c = g.area.centre();
    a.expect_teleport();
    gm(&mut a, &format!("teleport 1 {:.0} {:.0}", c.x, c.z), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(60 * 5).await?;
    let name = Rig::name(1);
    gm(&mut a, &format!("summon {name}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
        .await?;
    // 25 m off, still in view
    let at = a.pos().unwrap();
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", at.x + 25.0, at.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(60).await?;
    let member = a.player_named(&name).unwrap();
    a.party_invite(member.id_player, false).await?;
    a.wait_until(Duration::from_secs(60), |b| {
        b.party()
            .party
            .as_ref()
            .is_some_and(|p| p.members.len() == 2)
    })
    .await?;
    let joined = a.frame();
    let mut near_since = None;
    let mut beside_at = None;
    while a.frame() < joined + 60 * 300 {
        let d = a
            .player_named(&name)
            .and_then(|p| a.world().pos_of(p.obj))
            .zip(a.pos())
            .map_or(f32::MAX, |(p, me)| dist(p, me));
        if d < 8.0 {
            let since = *near_since.get_or_insert(a.frame());
            if a.frame() >= since + 300 {
                beside_at = Some(since);
                break;
            }
        } else {
            near_since = None;
        }
        a.run_frames(30).await?;
    }
    let secs = beside_at.map(|f| (f - joined) as f32 / 60.0);
    println!(
        "jumped member beside the player after {secs:?} s; rounds ended {:?}; shop trips {}, job changes {}",
        ends.lock().unwrap(),
        stats.shop_trips.load(Ordering::Relaxed),
        stats.job_changes.load(Ordering::Relaxed),
    );
    stop.store(true, Ordering::Relaxed);
    let t = async { pbot.await };
    tokio::pin!(t);
    loop {
        tokio::select! {
            r = &mut t => { r??; break; }
            r = a.run_frames(4) => r?,
        }
    }
    ensure!(
        secs.is_some_and(|s| s < 30.0),
        "the jumped member stood beside the player only after {secs:?} s"
    );
    Ok(())
}

/// The user's test of 2026-12-08: party bots "wander off during a fight to cast buffs on themself (stone hand etc.)". A level-30
/// player fights for 90 s with a Billposter and a Knight in its party; between one-second slices of the player's fights the bots'
/// distances to the player are sampled: how often a bot is more than 15 m away while the player fights. Before the fix (self
/// buffs at each fight's start): a Billposter 12 of 94 samples beyond 10 m, up to 26.8 m; after: up to 12.4 m.
#[test]
fn members_stay_in_the_fight() {
    run_test(400, stay_in_fight()).unwrap();
}

async fn stay_in_fight() -> Result<()> {
    use flyff_bot::bot::actions::combat::dist;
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
                    .with_target("playerbots", tracing::Level::DEBUG)
                    .with_target("party_trace", tracing::Level::DEBUG),
            )
            .try_init();
    }
    let rig = Arc::new(Rig::v6(3, 3).await?);
    let book = Arc::new(PartyBook::default());
    let stop = Arc::new(AtomicBool::new(false));
    let cast = [
        (Archetype::Billposter, "Assist"),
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
            if arch == Archetype::Billposter {
                gm(&mut b, &format!("createitem {CHEER_STICK} 1"), 20).await?;
                for (skill, level) in [(SI_ASS_HEAL_HEALING, 5), (SI_ASS_CHEER_HEAPUP, 4)] {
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
                party_chatter: 100,
                gate: None,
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
            b.wait_until(Duration::from_secs(300), |b| !b.party().invites.is_empty())
                .await?;
            grind(&mut b, i as u32, p, &wits, &stop2, &report).await?;
            anyhow::Ok(())
        }));
    }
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
    a.run_frames(60 * 5).await?;
    for i in 1..=2 {
        let name = Rig::name(i);
        gm(&mut a, &format!("summon {name}"), 60).await?;
        a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
            .await?;
        let member = a.player_named(&name).unwrap();
        a.party_invite(member.id_player, false).await?;
        a.wait_until(Duration::from_secs(30), |b| {
            b.party()
                .party
                .as_ref()
                .is_some_and(|p| p.members.len() == i + 1)
        })
        .await?;
    }
    a.run_frames(60 * 5).await?;
    // the player fights in one-second slices; the bots' distances are sampled between them
    let until = a.frame() + 60 * 90;
    let (mut samples, mut far) = ([0u32; 2], [0u32; 2]);
    let mut worst = [0.0f32; 2];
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
        let mut opts = AttackOpts::melee();
        opts.within = Duration::from_secs(1);
        let mut pos = m.pos;
        for _ in 0..30 {
            let r = a.attack_until_dead(m.id, pos, opts).await?;
            for (k, i) in [1usize, 2].into_iter().enumerate() {
                let d = a
                    .player_named(&Rig::name(i))
                    .and_then(|p| a.world().pos_of(p.obj))
                    .zip(a.pos())
                    .map_or(f32::MAX, |(p, me)| dist(p, me));
                samples[k] += 1;
                // off the fight: farther than a follow's lag behind a player who runs to the next monster (~12 m)
                if d > 15.0 {
                    far[k] += 1;
                }
                worst[k] = worst[k].max(d.min(999.0));
            }
            if r.killed || r.killed_by_other || r.died || r.stuck || r.vanished {
                break;
            }
            pos = r.last_pos;
        }
    }
    for (k, who) in ["billposter", "knight"].into_iter().enumerate() {
        println!(
            "{who}: {} of {} fight samples more than 15 m off (worst {:.1} m); {} assists, {} buffs cast, {} fled",
            far[k],
            samples[k],
            worst[k],
            stats[k].party_assists.load(Ordering::Relaxed),
            stats[k].buffs_cast.load(Ordering::Relaxed),
            stats[k].fled.load(Ordering::Relaxed),
        );
    }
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
    ensure!(
        far.iter().zip(samples.iter()).all(|(f, s)| *f * 10 <= *s),
        "a member was off the fight in more than a tenth of the samples: {far:?} of {samples:?}"
    );
    Ok(())
}

/// The user's test of 2026-12-08: "some bots still spawning without good gear (wearing vagrant gear)". A level-45 Blade without
/// penya (it cannot shop) plays for 15 s: the catch-up grant (`shop::catch_up_gear`) dresses each armour part within
/// `CATCH_UP_GAP` levels of its own.
#[test]
fn a_raised_bot_wears_its_level() {
    run_test(240, raised_wears()).unwrap();
}

async fn raised_wears() -> Result<()> {
    use flyff_bot::playerbots::shop::{CATCH_UP_GAP, ShopAccess};
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Mercenary 45", 30).await?;
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == Archetype::Blade && p.kind == Kind::Casual)
        .unwrap();
    let table = rig.server.hunting_table();
    let (map, claims, crowd, stats, stop) = (
        HuntingMap::default(),
        Claims::default(),
        GroundUse::default(),
        BrainStats::default(),
        AtomicBool::new(false),
    );
    let wits = Wits {
        kit_level: 70,
        fashion: false,
        party_chatter: 100,
        gate: None,
        map: &map,
        claims: &claims,
        stats: &stats,
        table: &table,
        crowd: &crowd,
        job_changes: false,
        shops: Some(&access),
        party_rules: None,
    };
    let none = |_: &Status| ();
    let _ = tokio::time::timeout(
        Duration::from_secs(15),
        grind(&mut b, 0, p, &wits, &stop, &none),
    )
    .await;
    let worn: Vec<(u32, String, u32)> = [2u32, 4, 5, 6]
        .into_iter()
        .map(|part| {
            let row = b
                .items()
                .equipped_at(part)
                .and_then(|it| b.shared.item(it.item_id()));
            (
                part,
                row.map_or_else(|| "-".into(), |r| r.name.clone()),
                row.and_then(|r| r.limit_level).unwrap_or(0),
            )
        })
        .collect();
    println!(
        "worn at 45: {worn:?}; granted pieces {}",
        stats.kit_pieces.load(Ordering::Relaxed)
    );
    ensure!(
        worn.iter().all(|(_, _, l)| l + CATCH_UP_GAP >= 45),
        "a part far below the bot's level: {worn:?}"
    );
    Ok(())
}

/// The user's play test of 2026-12-09: "bps should also res, they have the ability" and "bps should also be able to buff but not as
/// good as rms". A level-62 Billposter (knuckles in hand, a cheer stick in its bag) in a level-62 player's party: it puts the stick
/// on for its party cheers (a few, not a Ringmaster's whole list), revives the player after a GM line kills them, and fights with its
/// knuckles again after.
#[test]
fn a_billposter_buffs_and_revives() {
    run_test(150, billposter_support()).unwrap();
}

async fn billposter_support() -> Result<()> {
    use flyff_common::defs::itemkind::IK3_KNUCKLEHAMMER;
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
                    .with_target("playerbots", tracing::Level::DEBUG)
                    .with_target("party_trace", tracing::Level::DEBUG),
            )
            .try_init();
    }
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let book = Arc::new(PartyBook::default());
    let stop = Arc::new(AtomicBool::new(false));
    let s = Arc::new(BrainStats::default());
    let (r2, stop2, book2, s2) = (
        Arc::clone(&rig),
        Arc::clone(&stop),
        Arc::clone(&book),
        Arc::clone(&s),
    );
    let task = tokio::spawn(async move {
        let mut b = r2.bot(1).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level Billposter 62", 30).await?;
        gm(&mut b, &format!("createitem {CHEER_STICK} 1"), 20).await?;
        gm(&mut b, "createitem 330 1", 20).await?; // II_WEA_KNU_CRAM
        for (skill, level) in [
            (SI_ASS_HEAL_HEALING, 5),
            (SI_ASS_HEAL_PATIENCE, 4),
            (SI_ASS_HEAL_RESURRECTION, 4),
            (SI_ASS_CHEER_HEAPUP, 4),
            (SI_ASS_CHEER_QUICKSTEP, 4),
        ] {
            gm(&mut b, &format!("skilllevel {skill} {level}"), 20).await?;
        }
        let p = (0..4000)
            .map(personality)
            .find(|p| p.archetype == Archetype::Billposter && p.kind == Kind::Casual)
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
            party_rules: Some(PartyRules {
                parties: &book2,
                index: 1,
            }),
        };
        let report = |_: &Status| ();
        b.wait_until(Duration::from_secs(300), |b| !b.party().invites.is_empty())
            .await?;
        grind(&mut b, 1, p, &wits, &stop2, &report).await?;
        println!(
            "billposter: job {}, level {}, fight weapon {:?}, knuckles in the bag {:?}",
            b.skills().job,
            b.fight().vitals.level,
            flyff_bot::playerbots::gear::fight_weapon(&b, Archetype::Billposter),
            flyff_bot::playerbots::gear::bag_weapon(
                &b,
                IK3_KNUCKLEHAMMER
            )
        );
        anyhow::Ok(flyff_bot::playerbots::gear::held_kind3(&b))
    });
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level Blade 62", 30).await?;
    a.run_frames(60 * 5).await?;
    let name = Rig::name(1);
    gm(&mut a, &format!("summon {name}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
        .await?;
    let member = a.player_named(&name).unwrap();
    a.party_invite(member.id_player, false).await?;
    a.wait_until(Duration::from_secs(30), |b| {
        b.party()
            .party
            .as_ref()
            .is_some_and(|p| p.members.len() == 2)
    })
    .await?;
    // its party cheers on the player
    a.run_frames(60 * 25).await?;
    let mine: Vec<u32> = a
        .buffs()
        .all()
        .filter(|b| b.kind == BUFF_SKILL)
        .map(|b| b.id)
        .collect();
    let n = |f: fn(&BrainStats) -> &std::sync::atomic::AtomicU64| f(&s).load(Ordering::Relaxed);
    println!(
        "party cheers: {} cast, on the player {mine:?}",
        n(|s| &s.party_buffs)
    );
    // dead: the Billposter revives the player
    let me = Rig::name(0);
    as_bot(&rig, &mut a, 0, "noundying").await?;
    // a GM line of the second account (the Billposter's) kills the player
    as_bot(&rig, &mut a, 1, &format!("kill {me}")).await?;
    let offers0 = a.resurrection_offers();
    let until = a.frame() + 60 * 20;
    while a.frame() < until && a.resurrection_offers() == offers0 {
        a.run_frames(30).await?;
    }
    let offered = a.resurrection_offers() > offers0;
    let revived = offered && a.accept_resurrection().await?;
    a.run_frames(60 * 3).await?;
    println!(
        "revive: offered {offered}, accepted {revived}; {} Resurrections cast",
        n(|s| &s.party_revives)
    );
    // after its heals and the cheers again (the death took them), it puts its knuckles back on
    a.run_frames(60 * 30).await?;
    stop.store(true, Ordering::Relaxed);
    let t = async { task.await };
    tokio::pin!(t);
    let held = loop {
        tokio::select! {
            r = &mut t => break r??,
            r = a.run_frames(4) => r?,
        }
    };
    println!("in its hand at the end: kind3 {held:?}");
    ensure!(
        held == Some(IK3_KNUCKLEHAMMER),
        "the Billposter kept the stick in hand: {held:?}"
    );
    ensure!(!mine.is_empty(), "no cheer of the Billposter on the player");
    ensure!(
        n(|s| &s.party_revives) >= 1,
        "the Billposter cast no Resurrection"
    );
    ensure!(revived, "no Resurrection reached the player");
    Ok(())
}
