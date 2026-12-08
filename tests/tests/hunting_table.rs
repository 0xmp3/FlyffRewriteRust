//! The playerbots' hunting table (`flyff_bot::playerbots::hunting`) as the server builds it from the v6 spawn data: Flaris has its
//! Aibatts at level 1 next to the town, grounds up the levels beyond, the bosses apart, and a level picks a ground of its level on its own
//! continent. With the brain (lockstep): a bot of level 10 walks out of Flaris to its ground; a bot beside a giant runs and never hits it.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the table of Madrigal.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::monsters_in_view;
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::{
    BOSS_NEAR_M, GroundUse, HuntingTable, MADRIGAL, Want, is_boss_class,
};
use flyff_bot::playerbots::names::personality;
use flyff_e2e::TestServer;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Where a new v6 character stands (Flaris, beside the start).
const FLARIS_START: Vec3 = Vec3::new(6968.0, 100.0, 3329.0);

#[test]
fn v6_flaris() {
    let opts = Rig::v6_options(|_| ()).unwrap();
    let server = TestServer::start(opts).unwrap();
    let t = server.hunting_table();
    print_table(&t);
    check_capacity(&t).unwrap();
    check_flaris(&t).unwrap();
    check_bands(&t).unwrap();
    assert_eq!(server.shutdown(), 0);
}

/// Ground capacity (`notes/playerbots-scale.md`, "Plan for session 41"): every ground feeds a few bots by its respawn, the big fast
/// fields more; printed: the bots all grounds hold, by band of ten levels.
fn check_capacity(t: &HuntingTable) -> Result<()> {
    use flyff_bot::playerbots::hunting::{CAPACITY_MAX, CAPACITY_MIN};
    let mut bands = std::collections::BTreeMap::<u32, (u32, u32)>::new();
    for g in &t.grounds {
        ensure!(
            (CAPACITY_MIN..=CAPACITY_MAX).contains(&g.capacity) && g.supply > 0.0,
            "{} ({}): capacity {} of {:.1}/min",
            g.name,
            g.level,
            g.capacity,
            g.supply
        );
        let b = bands.entry(g.level / 10 * 10).or_default();
        b.0 += 1;
        b.1 += g.capacity;
    }
    for (lvl, (n, cap)) in &bands {
        println!("levels {lvl:3}-{:3}: {n:3} grounds, {cap:4} bots", lvl + 9);
    }
    for g in t.grounds.iter().filter(|g| g.world != MADRIGAL) {
        println!(
            "world {} lvl {} {} cap {} at {:?}",
            g.world,
            g.level,
            g.name,
            g.capacity,
            g.area.centre()
        );
    }
    println!(
        "all worlds: {} grounds hold {} bots",
        t.grounds.len(),
        t.grounds.iter().map(|g| g.capacity).sum::<u32>()
    );
    Ok(())
}

/// Each personality picks inside its band (the user, 2026-12-04): a pro at its level to two above, never below; a casual one above to
/// two below; a noob its level to two below, mostly below.
fn check_bands(t: &HuntingTable) -> Result<()> {
    use flyff_bot::playerbots::names::Kind;
    // levels 7-10 lead into the fields with a giant in them (Pukepuke, Peakyturtle, Demian): a pick of the three kinds must land there
    // (the giant's weight once kept every bot out of them: the user's world, 2026-12-04)
    let mut giant_fields = 0;
    for kind in [Kind::Noob, Kind::Casual, Kind::Pro] {
        let p = (0..100).map(personality).find(|p| p.kind == kind).unwrap();
        for level in [3u32, 5, 7, 8, 9, 10, 12, 16] {
            let w = Want {
                world: MADRIGAL,
                from: FLARIS_START,
                level,
                margin: p.level_margin,
                below: p.level_below,
                ideal: p.level_ideal,
                bold: kind == Kind::Pro,
                noise: 0.0,
                at: None,
            };
            let g = &t.grounds[t
                .pick(&w, &[], &GroundUse::default())
                .ok_or_else(|| anyhow::anyhow!("{kind:?} level {level}: no ground"))?];
            println!(
                "{kind:?} level {level:2}: {} (level {}), {:.0} m",
                g.name,
                g.level,
                g.area.dist(FLARIS_START)
            );
            ensure!(
                g.level <= level + p.level_margin && g.level + p.level_below >= level,
                "{kind:?} level {level}: a ground of level {}",
                g.level
            );
            if (7..=10).contains(&level)
                && t.bosses_near(g.world, g.area.centre(), BOSS_NEAR_M)
                    .next()
                    .is_some()
            {
                giant_fields += 1;
            }
        }
    }
    ensure!(
        giant_fields >= 2,
        "only {giant_fields} picks at levels 7-10 in a field with a giant"
    );
    Ok(())
}

fn print_table(t: &HuntingTable) {
    for r in &t.regions {
        println!(
            "region {:3} {:5} {:20} middle ({:.0}, {:.0})",
            r.id,
            if r.town { "town" } else { "cont" },
            r.name,
            r.middle().x,
            r.middle().z
        );
    }
    for g in t.grounds.iter().filter(|g| g.world == MADRIGAL) {
        let c = g.area.centre();
        println!(
            "lvl {:3} {:24} x{:<3} {:5.1}/min cap {:2} at ({:6.0}, {:6.0}) {:4.0} x {:4.0} m cont {:3}{}",
            g.level,
            g.name,
            g.count,
            g.supply,
            g.capacity,
            c.x,
            c.z,
            g.area.0[2] - g.area.0[0],
            g.area.0[3] - g.area.0[1],
            g.region,
            if g.aggressive { " aggr" } else { "" }
        );
    }
    for b in t.bosses.iter().filter(|b| b.world == MADRIGAL) {
        let c = b.area.centre();
        println!(
            "BOSS lvl {:3} {:24} class {} at ({:6.0}, {:6.0})",
            b.level, b.name, b.class, c.x, c.z
        );
    }
    println!(
        "{} grounds ({} on Madrigal), {} bosses, {} regions",
        t.grounds.len(),
        t.grounds.iter().filter(|g| g.world == MADRIGAL).count(),
        t.bosses.len(),
        t.regions.len()
    );
}

fn check_flaris(t: &HuntingTable) -> Result<()> {
    let flaris = t
        .continent_of(MADRIGAL, FLARIS_START)
        .map(|r| r.id)
        .ok_or_else(|| anyhow::anyhow!("the start of Flaris is on no continent"))?;
    // the 2006 `.wld.cnt` has no TOWN blocks: towns stay unknown on v6
    ensure!(!t.bosses.is_empty(), "no boss in the v6 data");
    ensure!(
        t.grounds
            .iter()
            .all(|g| g.name.is_empty() || !t.bosses.iter().any(|b| b.prop == g.prop)),
        "a boss is also a ground"
    );
    let crowd = GroundUse::default();
    let mut last = 0;
    for level in [1u32, 5, 10, 15, 20] {
        let w = Want {
            world: MADRIGAL,
            from: FLARIS_START,
            level,
            margin: 2,
            below: 5,
            ideal: 0,
            bold: false,
            noise: 0.0,
            at: None,
        };
        let i = t
            .pick(&w, &[], &crowd)
            .ok_or_else(|| anyhow::anyhow!("no ground for level {level}"))?;
        let g = &t.grounds[i];
        println!(
            "level {level:2}: {} (level {}) at ({:.0}, {:.0}), {:.0} m away",
            g.name,
            g.level,
            g.area.centre().x,
            g.area.centre().z,
            g.area.dist(FLARIS_START)
        );
        ensure!(g.region == flaris, "level {level}: a ground off Flaris");
        ensure!(
            g.level <= level + 2 && g.level + 5 >= level,
            "level {level}: a ground of level {}",
            g.level
        );
        ensure!(g.level >= last, "the grounds go down with the level");
        last = g.level;
    }
    // the Aibatt field: level 1, next to the town
    let first = &t.grounds[t
        .pick(
            &Want {
                world: MADRIGAL,
                from: FLARIS_START,
                level: 1,
                margin: 2,
                below: 5,
                ideal: 0,
                bold: false,
                noise: 0.0,
                at: None,
            },
            &[],
            &crowd,
        )
        .unwrap()];
    ensure!(
        first.area.dist(FLARIS_START) < 300.0,
        "the level-1 ground is {:.0} m from the start",
        first.area.dist(FLARIS_START)
    );
    Ok(())
}

/// A brain with the server's own table: the bot and what it did.
struct Run {
    status: std::sync::Mutex<Status>,
    stats: BrainStats,
}

/// Plays `secs` (game time) with the brain and the server's table.
async fn play(rig: &Rig, b: &mut flyff_e2e::bot::Bot, secs: u64) -> Result<Run> {
    let table = rig.server.hunting_table();
    let (map, claims, crowd, stop) = (
        HuntingMap::default(),
        Claims::default(),
        GroundUse::default(),
        AtomicBool::new(false),
    );
    let run = Run {
        status: std::sync::Mutex::new(Status::default()),
        stats: BrainStats::default(),
    };
    let wits = Wits {
        kit_level: 0,
        fashion: false,
        party_chatter: 100,
        gate: None,
        map: &map,
        claims: &claims,
        stats: &run.stats,
        table: &table,
        crowd: &crowd,
        job_changes: false,
        shops: None,
        party_rules: None,
    };
    let on_status = |s: &Status| {
        *run.status.lock().unwrap() = s.clone();
    };
    let brain = grind(b, 2, personality(2), &wits, &stop, &on_status);
    let _ = tokio::time::timeout(Duration::from_secs(secs), brain).await;
    Ok(run)
}

/// A bot of level 10 at the start of Flaris picks a ground of its level from the table and walks out to it.
#[test]
fn level_10_leaves_for_its_ground() {
    run_test(240, leaves_for_its_ground()).unwrap();
}

async fn leaves_for_its_ground() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Vagrant 10", 30).await?;
    gm(&mut b, "undying", 30).await?;
    let start = b.pos().unwrap();
    let table = rig.server.hunting_table();
    let run = play(&rig, &mut b, 120).await?;
    let st = run.status.lock().unwrap().clone();
    let end = b.pos().unwrap();
    println!("{st:?}; from {start:?} to {end:?}; {:?}", run.stats);
    ensure!(st.level >= 10, "level {}", st.level);
    ensure!(
        st.region.as_deref() == Some("Flaris"),
        "region {:?}",
        st.region
    );
    let name = st.ground.clone().unwrap_or_default();
    let g = table
        .grounds
        .iter()
        // the monster lives in several grounds: the one nearest to where the bot ended
        .filter(|g| name.starts_with(&g.name) && name.ends_with(&format!("({})", g.level)))
        .min_by(|a, b| a.area.dist(end).total_cmp(&b.area.dist(end)))
        .ok_or_else(|| anyhow::anyhow!("no ground picked: {name:?}"))?;
    ensure!(
        g.level + 5 >= st.level && g.level <= st.level + 2,
        "a ground of level {} at level {}",
        g.level,
        st.level
    );
    let (before, after) = (g.area.dist(start), g.area.dist(end));
    println!(
        "{}: {before:.0} m away at the start, {after:.0} m at the end",
        g.name
    );
    ensure!(
        after < before * 0.5 || after < 30.0,
        "the bot came no closer to {} ({before:.0} -> {after:.0} m)",
        g.name
    );
    Ok(())
}

/// A bot set down beside Giant Aibatt (always hostile, level 5) does not fight it: it runs, and it never hits it.
#[test]
fn runs_from_a_giant() {
    run_test(180, giant()).unwrap();
}

async fn giant() -> Result<()> {
    let rig = Rig::v6_with(1, 1, |o| {
        o.config_overrides.push((
            "rates.monster_aggressive".to_owned(),
            toml::Value::Float(0.2),
        ))
    })
    .await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Vagrant 3", 30).await?;
    gm(&mut b, "undying", 30).await?;
    let (w, x, z) = rig.find("Giant Aibatt").await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {w} {:.0} {:.0}", x + 6.0, z), 60).await?;
    b.wait_until(Duration::from_secs(30), |b| {
        b.world_ready() && monsters_in_view(b).iter().any(|m| is_boss_class(m.class))
    })
    .await?;
    let giant = monsters_in_view(&b)
        .into_iter()
        .find(|m| is_boss_class(m.class))
        .unwrap();
    println!("giant {} at {:.1} m", giant.id, giant.dist);
    let run = play(&rig, &mut b, 40).await?;
    let hit_it = b
        .fight()
        .dealt
        .iter()
        .filter(|h| h.defender == giant.id)
        .count();
    let end = b.pos().unwrap();
    let away = ((end.x - giant.pos.x).powi(2) + (end.z - giant.pos.z).powi(2)).sqrt();
    println!(
        "fled {} times, {} hits on the giant, {away:.0} m from where it stood; {:?}",
        run.stats.fled.load(Ordering::Relaxed),
        hit_it,
        run.stats
    );
    ensure!(hit_it == 0, "the bot hit the giant {hit_it} times");
    ensure!(
        run.stats.fled.load(Ordering::Relaxed) > 0,
        "the bot never ran from the giant"
    );
    ensure!(
        away > FLEE_CHECK_M,
        "the bot stayed {away:.0} m from the giant"
    );
    Ok(())
}

/// The bot ends further than this from where the giant stood.
const FLEE_CHECK_M: f32 = 30.0;

/// The V15 table: built from its own data, the same picks by level around Flaris. Skipped without `FLYFF_V15_RESOURCE`.
#[test]
fn v15_flaris() {
    let Some(opts) = Rig::v15_options(|_| ()).unwrap() else {
        println!("skipped: FLYFF_V15_RESOURCE is not set");
        return;
    };
    let server = TestServer::start(opts).unwrap();
    let t = server.hunting_table();
    print_table(&t);
    check_capacity(&t).unwrap();
    check_flaris(&t).unwrap();
    check_bands(&t).unwrap();
    assert_eq!(server.shutdown(), 0);
}

/// A level-6 bot set down in the Aibatt field (level 1: a tenth of the EXP at level 6) picks a ground of its level and leaves, although
/// Aibatts are all around it (the user's world, 2026-12-04: level-6 bots stayed on Aibatts; the pick came only when nothing in view fit).
#[test]
fn level_6_leaves_the_aibatts() {
    run_test(180, leaves_the_aibatts()).unwrap();
}

async fn leaves_the_aibatts() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "level Vagrant 6", 30).await?;
    gm(&mut b, "undying", 30).await?;
    b.expect_teleport();
    gm(&mut b, "teleport 1 7032 3420", 60).await?;
    b.wait_until(Duration::from_secs(30), |b| {
        b.world_ready() && !monsters_in_view(b).is_empty()
    })
    .await?;
    let start = b.pos().unwrap();
    let run = play(&rig, &mut b, 60).await?;
    let st = run.status.lock().unwrap().clone();
    let end = b.pos().unwrap();
    println!("{st:?}; from {start:?} to {end:?}");
    let ground = st.ground.clone().unwrap_or_default();
    ensure!(
        !ground.ends_with("(1)"),
        "still hunting a level-1 ground: {ground}"
    );
    let moved = ((end.x - start.x).powi(2) + (end.z - start.z).powi(2)).sqrt();
    ensure!(
        moved > 60.0,
        "the bot stayed in the Aibatt field ({moved:.0} m)"
    );
    Ok(())
}

/// A noob of level 1 with food in the bag among aggressive Pukepukes (level 7) that hurt it: it eats.
#[test]
fn eats_when_hurt() {
    run_test(180, eats()).unwrap();
}

async fn eats() -> Result<()> {
    let rig = Rig::v6_with(1, 1, |o| {
        o.config_overrides.push((
            "rates.monster_aggressive".to_owned(),
            toml::Value::Float(1.0),
        ))
    })
    .await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;

    gm(&mut b, "createitem 2800 30", 30).await?; // Lollipop, 70 HP
    let food = |b: &flyff_e2e::bot::Bot| b.items().count_of(2800);
    let before = food(&b);
    b.expect_teleport();
    gm(&mut b, "teleport 1 7045 3686", 60).await?; // the Pukepuke field
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let run = play(&rig, &mut b, 60).await?;
    let after = food(&b);
    println!(
        "lollipops {before} -> {after}, healed {}, kills {}",
        run.stats.healed.load(Ordering::Relaxed),
        run.stats.kills.load(Ordering::Relaxed)
    );
    ensure!(before >= 30, "no food given ({before})");
    ensure!(
        run.stats.healed.load(Ordering::Relaxed) > 0,
        "the bot never ate ({before} -> {after})"
    );
    Ok(())
}

/// A level-1 bot with a Long Sword (attack 12-14, level 1) and a Leaf Sword (25-27, level 10) in the bag puts on the Long Sword instead
/// of its Wooden Sword (3-4): the Leaf Sword is above its level.
#[test]
fn wears_the_better_sword() {
    run_test(120, better_sword()).unwrap();
}

async fn better_sword() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, "createitem 23 1", 30).await?; // Long Sword
    gm(&mut b, "createitem 26 1", 30).await?; // Leaf Sword, level 10
    let weapon = |b: &flyff_e2e::bot::Bot| {
        b.items()
            .equipped()
            .into_iter()
            .find(|(part, _)| *part == PARTS_RWEAPON)
            .map(|(_, it)| it.item_id())
    };
    println!("weapon before: {:?}", weapon(&b));
    let run = play(&rig, &mut b, 15).await?;
    println!(
        "weapon after: {:?}, equipped {}",
        weapon(&b),
        run.stats.equipped.load(Ordering::Relaxed)
    );
    ensure!(weapon(&b) == Some(23), "the Long Sword is not worn");
    Ok(())
}

/// `PARTS_RWEAPON`.
const PARTS_RWEAPON: u32 = 10;
