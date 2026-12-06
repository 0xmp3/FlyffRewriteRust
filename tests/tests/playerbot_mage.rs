//! A Magician playerbot casts (the user, 2026-12-06: a level-25 Elementor swung its staff and cast nothing). Its best bolts need Mental
//! Strike at 2 to 5 first and every skill was at 1: the brain picked Ice Missile, the server refused it fight after fight. The pick
//! now checks the prerequisite (`playerbots::skills`), so it casts Mental Strike, which levels by use. Lockstep v6.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the casts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn a_magician_casts_mental_strike() {
    run_test(200, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level Magician 25", 30).await?;
        gm(&mut b, "createitem 284 1", 20).await?;
        let staff = b.items().find(284).map(|it| it.obj_id()).unwrap();
        b.equip(staff).await?;
        let (w, x, z) = rig.find("Small Mia").await?;
        b.expect_teleport();
        gm(&mut b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
        b.run_frames(120).await?;
        let table = rig.server.hunting_table();
        let p = (0..4000)
            .map(personality)
            .find(|p| p.archetype == Archetype::Elementor && p.kind == Kind::Casual)
            .unwrap();
        let (map, claims, crowd, stats, stop) = (
            HuntingMap::default(),
            Claims::default(),
            GroundUse::default(),
            BrainStats::default(),
            AtomicBool::new(false),
        );
        let wits = Wits {
            map: &map,
            claims: &claims,
            stats: &stats,
            table: &table,
            crowd: &crowd,
            job_changes: false,
            shops: None,
        };
        let none = |_: &Status| ();
        let mut uses = std::collections::BTreeMap::new();
        let _ = tokio::time::timeout(Duration::from_secs(90), async {
            loop {
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    grind(&mut b, 1, p, &wits, &stop, &none),
                )
                .await;
                if stats.kills.load(Ordering::Relaxed) >= 12 {
                    break;
                }
            }
        })
        .await;
        let me = b.obj_id();
        for u in b.skills().uses.iter().filter(|u| u.caster == me) {
            *uses.entry(u.skill_id).or_insert(0) += 1;
        }
        println!(
            "kills {}, casts {}, deaths {}, mental strike level {}, uses by skill {uses:?}",
            stats.kills.load(Ordering::Relaxed),
            stats.skill_casts.load(Ordering::Relaxed),
            stats.deaths.load(Ordering::Relaxed),
            b.skills().level_of(121)
        );
        anyhow::ensure!(uses.get(&121).copied().unwrap_or(0) > 0, "no Mental Strike");
        Ok(())
    })
    .unwrap();
}
