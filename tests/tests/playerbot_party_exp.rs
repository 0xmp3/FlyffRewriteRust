//! The party EXP share against the kill speed of a bot party (session 48; `Documents/Flyff/notes/playerbots.md`, "Session 46",
//! the user's worry that "8 bots do all the work", and `notes/balancing.md`: the EXP share should make party size a choice). A
//! level-60 Blade "player" (bot 0, scripted, the shops' gear of its level, `undying2`: hurt but never dead, no skills) hunts the
//! level-60 ground nearest its level for [`HUNT_S`] of game time, alone or leading 1, 3 or 7 playerbots of 60 (their shop gear,
//! their own fights on the player's target, the Ringmaster pure support). Printed: the player's kills and EXP a minute, and the
//! EXP a minute against the solo run of the same seed.
//!
//! The 2006 party rule (level mode, `flyff_rules::exp_share::party_level_mode`): a kill's EXP is raised by 20 % per member after
//! the first and split by the squared levels; at equal levels the player keeps 1, 0.6, 0.4 and 0.29 of a kill in a party of 1, 2,
//! 4 and 8. A measurement, not a check of a rule: it fails only when the hunt itself broke (no kill, no EXP). A long run: out of
//! the everyday nextest profile. Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture --test-threads 1` prints
//! the table.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::Bot;
use flyff_bot::bot::actions::combat::monsters_in_view;
use flyff_bot::bot::me::WalkMode;
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::gear;
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::{Me, ShopAccess, catch_up_gear};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Game seconds of the measured hunt.
const HUNT_S: u64 = 900;
/// The level of everyone.
const LEVEL: u32 = 60;
/// The PXP pool of level 60 (`expCharacter`): filled before the hunt, so every gain after it is EXP.
const PXP_60: i64 = 2497;

/// The members after the player, by party size.
const PARTY_8: [(Archetype, &str); 7] = [
    (Archetype::Ringmaster, "JOB_RINGMASTER"),
    (Archetype::Blade, "JOB_BLADE"),
    (Archetype::Psykeeper, "JOB_PSYCHIKEEPER"),
    (Archetype::Knight, "JOB_KNIGHT"),
    (Archetype::Jester, "JOB_JESTER"),
    (Archetype::Ranger, "JOB_RANGER"),
    (Archetype::Elementor, "JOB_ELEMENTOR"),
];

#[test]
fn solo() {
    run_test(1500, run(0, false)).unwrap();
}

#[test]
fn party_of_2() {
    run_test(1500, run(1, false)).unwrap();
}

#[test]
fn party_of_4() {
    run_test(1500, run(3, false)).unwrap();
}

#[test]
fn party_of_8() {
    run_test(2400, run(7, false)).unwrap();
}

/// The advanced party (party level 10, named by its leader) sharing by contribution (`party_contribution_mode`): the attackers
/// earn their share of the damage, everyone the level-weighted bonus of 20 % a member, plus 1 % per attacker when two or more hit,
/// plus 10 % when eight are in range.
#[test]
fn contribution_of_2() {
    run_test(1500, run(1, true)).unwrap();
}

#[test]
fn contribution_of_4() {
    run_test(1500, run(3, true)).unwrap();
}

#[test]
fn contribution_of_8() {
    run_test(2400, run(7, true)).unwrap();
}

/// A GM line as the player, the bots playing on.
async fn admin(rig: &Rig) -> Result<ShopAccess> {
    Ok(ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    })
}

/// The player spends its stat points by the bots' Blade build (STR 60 %, STA 20 %, DEX 20 %), in bursts as the bots do.
async fn spend_stats(a: &mut Bot) -> Result<()> {
    let build = Archetype::Blade.build();
    let mut spent = [0u32; 4];
    let mut total = 0u32;
    a.run_frames(30).await?;
    while a.fight().vitals.gp > 0 {
        for _ in 0..a.fight().vitals.gp.min(10) {
            total += 1;
            // the stat furthest below its share
            let k = (0..4)
                .filter(|&k| build[k] > 0)
                .min_by_key(|&k| spent[k] * 100 / build[k])
                .unwrap();
            spent[k] += 1;
            a.send(flyff_proto::pb::IncStatLevel {
                stat_id: 100 + k as i32,
            });
        }
        a.run_frames(30).await?;
        ensure!(total < 2000, "the stat points do not go down");
    }
    Ok(())
}

/// The player puts on the shops' best gear of its level (as a bot's catch-up grant).
async fn gear_up(a: &mut Bot, access: &ShopAccess) -> Result<()> {
    let me = Me {
        level: LEVEL,
        sex: a.config().character.sex,
        job: u32::try_from(a.skills().job).unwrap_or(0),
        archetype: Archetype::Blade,
        hp_max: a.fight().vitals.hp_max_seen,
    };
    // the starting sword off first (a second sword went to the left hand beside it)
    for part in [
        flyff_common::defs::neuz::PARTS_RWEAPON,
        flyff_common::defs::neuz::PARTS_LWEAPON,
    ] {
        a.unequip(part).await?;
    }
    for (item, part) in catch_up_gear(a, me, &access.table) {
        // a Blade's sword in each hand
        let n = if part == flyff_common::defs::neuz::PARTS_RWEAPON {
            2
        } else {
            1
        };
        gm(a, &format!("createitem {item} {n}"), 20).await?;
        a.run_frames(10).await?;
        for _ in 0..n {
            let worn: Vec<u32> = a
                .items()
                .equipped()
                .iter()
                .map(|(_, it)| it.obj_id())
                .collect();
            if let Some(obj) = a
                .items()
                .bag()
                .iter()
                .find(|(_, i)| i.item_id() == item && !worn.contains(&i.obj_id()))
                .map(|(_, i)| i.obj_id())
            {
                a.equip(obj).await?;
                a.run_frames(20).await?;
            }
        }
    }
    Ok(())
}

async fn run(bots: usize, contribution: bool) -> Result<()> {
    // `FLYFF_EXP_TRACE`: the player's fights, the server's reasons for dropped swings and refused skills, the bots' party log
    if std::env::var_os("FLYFF_EXP_TRACE").is_some() {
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
                    .with_target("melee_refused", tracing::Level::DEBUG)
                    .with_target("skill_refused", tracing::Level::DEBUG)
                    .with_target("party_trace", tracing::Level::DEBUG),
            )
            .try_init();
    }
    let rig = Arc::new(Rig::v6(bots + 1, bots + 1).await?);
    let access = Arc::new(admin(&rig).await?);
    let stop = Arc::new(AtomicBool::new(false));
    let mut stats = Vec::new();
    let mut tasks = Vec::new();
    for (k, (arch, job)) in PARTY_8.into_iter().take(bots).enumerate() {
        let i = k + 1;
        let s = Arc::new(BrainStats::default());
        stats.push(Arc::clone(&s));
        let (r2, stop2, acc2) = (Arc::clone(&rig), Arc::clone(&stop), Arc::clone(&access));
        tasks.push(tokio::spawn(async move {
            let mut b = r2.bot(i).await?;
            b.wait_until(Duration::from_secs(30), |b| b.world_ready())
                .await?;
            gm(&mut b, &format!("level {job} {LEVEL}"), 30).await?;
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
            // the user's settings: the kit from 70 (below it the shops' gear of its level), the admin edits; no willingness rule
            let wits = Wits {
                kit_level: 70,
                fashion: false,
                party_chatter: 0,
                gate: None,
                map: &map,
                claims: &claims,
                stats: &s,
                table: &table,
                crowd: &crowd,
                job_changes: false,
                shops: Some(&acc2),
                party_rules: None,
            };
            let report = |_: &Status| ();
            b.wait_until(Duration::from_secs(600), |b| !b.party().invites.is_empty())
                .await?;
            grind(&mut b, i as u32, p, &wits, &stop2, &report).await?;
            anyhow::Ok(())
        }));
    }

    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, &format!("level JOB_BLADE {LEVEL}"), 30).await?;
    gm(&mut a, "undying2", 10).await?;
    spend_stats(&mut a).await?;
    gear_up(&mut a, &access).await?;
    let table = rig.server.hunting_table();
    // the fullest ground of plain monsters within 3 levels (a captain's 11,000 HP took the player alone minutes a kill)
    let g = table
        .grounds
        .iter()
        .filter(|g| g.level.abs_diff(LEVEL) <= 3 && !g.name.starts_with("Captain"))
        .max_by_key(|g| (g.count, std::cmp::Reverse(g.level.abs_diff(LEVEL))))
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
    for i in 1..=bots {
        let name = Rig::name(i);
        gm(&mut a, &format!("summon {name}"), 60).await?;
        a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
            .await?;
        let member = a.player_named(&name).unwrap();
        a.party_invite(member.id_player, false).await?;
        a.wait_until(Duration::from_secs(120), |b| {
            b.party()
                .party
                .as_ref()
                .is_some_and(|p| p.members.len() == i + 1)
        })
        .await?;
    }
    // an advanced party sharing by contribution: level 10 by GM, named, the mode set by the leader
    if contribution {
        gm(&mut a, "PartyLevel 10", 20).await?;
        a.send(flyff_proto::pb::ChangeTroup {
            name: "Measure".into(),
        });
        a.run_frames(30).await?;
        a.send(flyff_proto::pb::PartyChangeExpModeReq { mode: 1 });
        a.run_frames(30).await?;
    }
    if contribution {
        let mode = a
            .party()
            .party
            .as_ref()
            .map(|p| (p.kind_troupe, p.level, p.exp_mode));
        ensure!(
            mode.is_some_and(|(k, _, m)| k == 1 && m == 1),
            "no advanced party by contribution: (kind, level, mode) {mode:?}"
        );
    }
    // the bots' start (stat points, skills, gear) and the first buffs
    a.run_frames(60 * 20).await?;
    // the PXP pool full: every gain of the hunt is EXP
    gm(&mut a, &format!("addexp {}", PXP_60 + 100), 20).await?;
    a.run_frames(30).await?;

    let start = a.frame();
    let until = start + 60 * HUNT_S;
    let (lv0, exp0) = (a.fight().vitals.level, a.fight().vitals.exp);
    let mut kills = 0u32;
    let mut wander = 0usize;
    let mut potions = 0u32;
    let mut unreachable: Vec<u32> = Vec::new();
    while a.frame() < until {
        // as a player hunts: the nearest monster in view, else on across the ground to one of its corners
        let Some(m) = monsters_in_view(&a)
            .into_iter()
            .filter(|m| m.killable && !m.flying && !unreachable.contains(&m.id))
            .min_by(|x, y| x.dist.total_cmp(&y.dist))
        else {
            let [x1, z1, x2, z2] = g.area.0;
            let corner = [(x1, z1), (x2, z1), (x2, z2), (x1, z2)][wander % 4];
            wander += 1;
            let to = flyff_sim::num::Vec3::new(corner.0, 0.0, corner.1);
            let f0 = a.frame();
            let _ = a.walk_to(to, WalkMode::Click, 3.0).await;
            // a walk refused at once (a fight's motion, a closed cell): time still passes
            if a.frame() < f0 + 30 {
                a.run_frames(30).await?;
            }
            continue;
        };
        // the weapon's own fight, as the playerbots' (the Blade's two swords and their combo); no skills: they would spend PXP
        let mut opts = gear::attack_opts(&a);
        opts.within = Duration::from_secs(90);
        let r = a.attack_until_dead(m.id, m.pos, opts).await?;
        if std::env::var_os("FLYFF_EXP_TRACE").is_some() {
            println!(
                "f{} {} lv{} at {:.1} m: {r:?}; {} in view",
                a.frame(),
                m.prop,
                m.level,
                m.dist,
                monsters_in_view(&a).len()
            );
        }
        if r.killed {
            kills += 1;
        }
        // one it could not walk up to is left alone (a slope: the solo player got stuck 62 times on one Small Volt)
        if r.stuck && r.swings == 0 {
            unreachable.push(m.id);
        }
        // its potions between fights, in every run: an `undying2` player left at 10 % HP earned the 2006 low-HP EXP bonus (up to
        // +20 %) on every solo kill, which no player keeps up
        let v = &a.fight().vitals;
        if v.hp.is_some_and(|h| h * 10 < v.hp_max_seen * 6) {
            gm(&mut a, "heal", 10).await?;
            potions += 1;
        }
    }
    // the EXP gained: the rises of the level's EXP, a level-up counted from 0
    let mut gained = 0i64;
    let mut grants = Vec::new();
    let mut last = (lv0, exp0);
    for r in a.fight().exp.iter().filter(|r| r.frame >= start) {
        let g = if r.level == last.0 {
            (r.exp - last.1).max(0)
        } else if r.level > last.0 {
            r.exp
        } else {
            0
        };
        if g > 0 {
            grants.push(g);
        }
        gained += g;
        last = (r.level, r.exp);
    }
    if std::env::var_os("FLYFF_EXP_TRACE").is_some() {
        let levels: Vec<(u32, Option<u32>)> = a
            .party()
            .party
            .as_ref()
            .map(|p| p.members.iter().map(|m| (*m, a.player_level(*m))).collect())
            .unwrap_or_default();
        println!("grants in order {grants:?}; members' levels {levels:?}");
    }
    grants.sort_unstable();
    println!(
        "the player's grants: {} of median {}, min {}, max {}",
        grants.len(),
        grants.get(grants.len() / 2).copied().unwrap_or(0),
        grants.first().copied().unwrap_or(0),
        grants.last().copied().unwrap_or(0)
    );
    let minutes = HUNT_S as f32 / 60.0;
    if let Some(p) = a.party().party.as_ref() {
        println!(
            "the party: level {}, party EXP {}, points {}",
            p.level, p.exp, p.point
        );
    }
    let dealt: Vec<u32> = a
        .fight()
        .dealt
        .iter()
        .filter(|h| h.frame >= start)
        .map(|h| h.damage)
        .collect();
    println!(
        "the player: {} hits, {} misses, {:.0} damage a hit; worn {:?}",
        dealt.iter().filter(|d| **d > 0).count(),
        dealt.iter().filter(|d| **d == 0).count(),
        dealt.iter().sum::<u32>() as f32 / dealt.iter().filter(|d| **d > 0).count().max(1) as f32,
        a.items()
            .equipped()
            .iter()
            .map(|(part, it)| (
                *part,
                a.shared
                    .item(it.item_id())
                    .map_or(String::new(), |r| format!("{} {:?}", r.name, r.limit_level))
            ))
            .collect::<Vec<_>>()
    );
    let size = a
        .party()
        .party
        .as_ref()
        .map_or(1, |p| p.members.len().max(1));
    let kpm = kills as f32 / minutes;
    let epm = gained as f32 / minutes;
    let assists: u64 = stats
        .iter()
        .map(|s| s.party_assists.load(Ordering::Relaxed))
        .sum();
    let heals: u64 = stats
        .iter()
        .map(|s| s.party_heals.load(Ordering::Relaxed))
        .sum();
    println!(
        "party EXP ({}): size {size} on {} ({}): {kills} kills in {minutes:.0} min = {kpm:.2} a minute; the player's EXP {gained} = {epm:.0} a minute \
         (level {lv0} -> {}); {potions} potions; the bots: {assists} assists, {heals} heals",
        if contribution {
            "contribution"
        } else {
            "level"
        },
        g.name,
        g.level,
        a.fight().vitals.level,
    );

    // the bots stop; one that has not within a game minute is aborted (seen once in four runs of the party of 8, after the numbers
    // above: not looked into, the measurement is complete by then)
    stop.store(true, Ordering::Relaxed);
    let give_up = a.frame() + 60 * 60;
    for t in tasks {
        let abort = t.abort_handle();
        let t = async { t.await };
        tokio::pin!(t);
        loop {
            tokio::select! {
                r = &mut t => { r??; break; }
                r = a.run_frames(4) => {
                    r?;
                    if a.frame() > give_up {
                        println!("a bot did not stop: aborted");
                        abort.abort();
                        break;
                    }
                }
            }
        }
    }
    ensure!(
        size == bots + 1,
        "the party has {size} members, not {}",
        bots + 1
    );
    ensure!(
        kills > 0 && gained > 0,
        "the hunt broke: {kills} kills, {gained} EXP"
    );
    Ok(())
}
