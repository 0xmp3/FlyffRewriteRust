//! The user's proof (2026-12-04): a bot of each archetype at level 30, with its job's armour, its archetype's weapon (and shield) and
//! food, set down in the Saint Morning ground the hunting table picks for it, grinds well (kills, few deaths). The gear is the plainest
//! of the highest level up to 30 the v6 data has for the job, picked here and put on by the brain's own gear step. Lockstep v6,
//! aggressive monsters as in the game. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the numbers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::assets::ItemRow;
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::{GroundUse, MADRIGAL, Want};
use flyff_bot::playerbots::names::{Archetype, Kind, Personality, personality};
use flyff_common::defs::itemkind::{
    IK2_ARMOR, IK2_ARMORETC, IK2_FOOD, IK3_AXE, IK3_BOOTS, IK3_CHEERSTICK, IK3_GAUNTLET,
    IK3_HELMET, IK3_KNUCKLEHAMMER, IK3_SHIELD, IK3_STAFF, IK3_SUIT, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::job::{JOB_ACROBAT, JOB_ASSIST, JOB_MAGICIAN, JOB_MERCENARY};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const LEVEL: u32 = 30;
/// The middle of Saint Morning (its continent's polygon).
const SAINT: Vec3 = Vec3::new(8208.0, 100.0, 2879.0);

macro_rules! archetype_test {
    ($name:ident, $a:expr) => {
        #[test]
        fn $name() {
            run_test(300, one($a)).unwrap();
        }
    };
}
archetype_test!(blade, Archetype::Blade);
archetype_test!(knight, Archetype::Knight);
archetype_test!(ranger, Archetype::Ranger);
archetype_test!(jester, Archetype::Jester);
archetype_test!(psykeeper, Archetype::Psykeeper);
archetype_test!(elementor, Archetype::Elementor);
archetype_test!(billposter, Archetype::Billposter);
archetype_test!(ringmaster, Archetype::Ringmaster);
archetype_test!(full_assist, Archetype::FullAssist);

fn casual(a: Archetype) -> Personality {
    (0..4000)
        .map(personality)
        .find(|p| p.archetype == a && p.kind == Kind::Casual)
        .unwrap()
}

fn job_name(job: u32) -> &'static str {
    match job {
        JOB_MERCENARY => "Mercenary",
        JOB_ACROBAT => "Acrobat",
        JOB_ASSIST => "Assist",
        JOB_MAGICIAN => "Magician",
        _ => "Vagrant",
    }
}

/// The plainest item of the highest level up to [`LEVEL`] that `ok` accepts (the lowest price among those of that level).
fn best(b: &Bot, ok: impl Fn(&ItemRow) -> bool) -> Option<u32> {
    let rows: Vec<&ItemRow> = b
        .shared
        .items()
        .filter(|r| r.limit_level.unwrap_or(1) <= LEVEL && ok(r))
        .collect();
    let top = rows.iter().map(|r| r.limit_level.unwrap_or(1)).max()?;
    rows.into_iter()
        .filter(|r| r.limit_level.unwrap_or(1) == top && r.cost != u32::MAX)
        .min_by_key(|r| r.cost)
        .map(|r| r.id)
}

fn weapon_kind(a: Archetype) -> &'static [u32] {
    match a {
        Archetype::Blade | Archetype::Knight => &[IK3_SWD, IK3_AXE],
        Archetype::Ranger | Archetype::Jester => &[IK3_YOYO],
        Archetype::Psykeeper => &[IK3_WAND],
        Archetype::Elementor => &[IK3_STAFF],
        Archetype::Billposter => &[IK3_KNUCKLEHAMMER],
        Archetype::Ringmaster | Archetype::FullAssist => &[IK3_CHEERSTICK],
    }
}

async fn one(a: Archetype) -> Result<()> {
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
    let job = a.job();
    let sex = b.config().character.sex;
    b.gm_level(job_name(job), LEVEL, None).await?;
    // the gear: the job's armour (helmet, suit, gauntlets, boots), the archetype's weapon, a shield, food
    let mut gear = Vec::new();
    for k3 in [IK3_HELMET, IK3_SUIT, IK3_GAUNTLET, IK3_BOOTS] {
        if let Some(id) = best(&b, |r| {
            matches!(r.kind2, IK2_ARMOR | IK2_ARMORETC)
                && r.kind3 == k3
                && r.job == Some(job)
                && (r.sex == u32::MAX || r.sex == sex)
        }) {
            gear.push(id);
        }
    }
    let weapon = best(&b, |r| {
        weapon_kind(a).contains(&r.kind3) && r.job.is_none_or(|j| j == 0 || j == job)
    })
    .ok_or_else(|| anyhow::anyhow!("no weapon for {a:?}"))?;
    gear.push(weapon);
    if a.shield() {
        gear.extend(best(&b, |r| r.kind3 == IK3_SHIELD));
    }
    let food = b
        .shared
        .items()
        .filter(|r| r.kind2 == IK2_FOOD && r.hp_recovery > 0 && r.limit_level.unwrap_or(1) <= LEVEL)
        .max_by_key(|r| r.hp_recovery)
        .map(|r| r.id)
        .unwrap();
    for id in &gear {
        gm(&mut b, &format!("createitem {id} 1"), 20).await?;
    }
    gm(&mut b, &format!("createitem {food} 80"), 20).await?;
    let names: Vec<String> = gear
        .iter()
        .filter_map(|id| b.shared.item(*id).map(|r| r.name.clone()))
        .collect();
    // the ground the table picks for a casual of 30 from the middle of Saint Morning
    let p = casual(a);
    let table = rig.server.hunting_table();
    let want = Want {
        world: MADRIGAL,
        from: SAINT,
        level: LEVEL,
        margin: p.level_margin,
        below: p.level_below,
        ideal: p.level_ideal,
        bold: false,
        noise: 0.0,
        at: None,
    };
    let g = &table.grounds[table
        .pick(&want, &[], &GroundUse::default())
        .ok_or_else(|| anyhow::anyhow!("no ground for 30 on Saint Morning"))?];
    let c = g.area.centre();
    b.expect_teleport();
    gm(&mut b, &format!("teleport 1 {:.0} {:.0}", c.x, c.z), 60).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let (map, claims, crowd, stats, stop) = (
        HuntingMap::default(),
        Claims::default(),
        GroundUse::default(),
        BrainStats::default(),
        AtomicBool::new(false),
    );
    let wits = Wits {
        kit_level: 0,
        fashion: false,
        party_chatter: 100,
        gate: None,
        map: &map,
        claims: &claims,
        stats: &stats,
        table: &table,
        crowd: &crowd,
        job_changes: false,
        shops: None,
        party_rules: None,
    };
    let none = |_: &Status| ();
    let brain = grind(&mut b, 1, p, &wits, &stop, &none);
    let _ = tokio::time::timeout(Duration::from_secs(90), brain).await;
    let worn: Vec<String> = b
        .items()
        .equipped()
        .into_iter()
        .filter_map(|(_, it)| b.shared.item(it.item_id()).map(|r| r.name.clone()))
        .collect();
    let (kills, deaths) = (
        stats.kills.load(Ordering::Relaxed),
        stats.deaths.load(Ordering::Relaxed),
    );
    println!(
        "{a:?} on {} ({}): {kills} kills, {deaths} deaths, {} levels, {} skill casts, {} heals eaten, {} fled; gave {names:?}, wears {worn:?}",
        g.name,
        g.level,
        stats.levels.load(Ordering::Relaxed),
        stats.skill_casts.load(Ordering::Relaxed),
        stats.healed.load(Ordering::Relaxed),
        stats.fled.load(Ordering::Relaxed),
    );
    ensure!(
        b.items()
            .equipped()
            .iter()
            .any(|(_, it)| it.item_id() == weapon),
        "{a:?} does not hold its weapon"
    );
    ensure!(kills >= 5, "{a:?}: only {kills} kills");
    ensure!(
        deaths * 2 <= kills,
        "{a:?}: {deaths} deaths for {kills} kills"
    );
    Ok(())
}
