//! A Magician playerbot casts (the user, 2026-12-06: a level-25 Elementor swung its staff and cast nothing). Its best bolts need Mental
//! Strike at 2 to 5 first and every skill was at 1: the brain picked Ice Missile, the server refused it fight after fight. The pick
//! now checks the prerequisite (`playerbots::skills`), so it casts Mental Strike, which levels by use. Lockstep v6.
//! Then (the user, 2026-12-06): a mage cast once and fought on with its staff; then the MP ran out. Now a Magician casts back to
//! back (`AttackOpts::caster`) and, as every host bot, casts free (the admin edit `free_casting`, the user's idea); without that
//! (no admin access) it drinks refreshers below 40 % and in the fight.
//! Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the casts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
fn a_magician_casts() {
    run_test(330, run(false)).unwrap();
}

#[test]
fn a_magician_drinks_and_casts_on() {
    run_test(330, run(true)).unwrap();
}

/// First Refresher (25 MP), Third (75).
const REFRESHER: u32 = 2532;

async fn run(drinks: bool) -> anyhow::Result<()> {
    {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level Magician 25", 30).await?;
        gm(&mut b, "createitem 284 1", 20).await?;
        let staff = b.items().find(284).map(|it| it.obj_id()).unwrap();
        b.equip(staff).await?;
        if drinks {
            gm(&mut b, &format!("createitem {REFRESHER} 60"), 20).await?;
        }
        // a geared bot lives long enough to run dry (a bare one dies and comes back with full MP)
        gm(&mut b, "stat sta 150", 20).await?;
        let (w, x, z) = rig.find("Small Mia").await?;
        b.expect_teleport();
        gm(&mut b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
        b.run_frames(120).await?;
        let table = rig.server.hunting_table();
        let access = flyff_bot::playerbots::shop::ShopAccess {
            addr: rig.addr(),
            token: rig.server.admin_token()?,
            table: std::sync::Arc::new(rig.server.shop_table()),
        };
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
            // the admin access (no penya: no shop trip): the skills of the level unlocked and free casting, as for the host's
            // bots; the drinking bot has neither
            shops: (!drinks).then_some(&access),
            party_rules: None,
        };
        let none = |_: &Status| ();
        let mut uses = std::collections::BTreeMap::new();
        let s0 = b.fight().seq();
        let _ = tokio::time::timeout(Duration::from_secs(260), async {
            loop {
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    grind(&mut b, 1, p, &wits, &stop, &none),
                )
                .await;
                if stats.kills.load(Ordering::Relaxed) >= 150 {
                    break;
                }
            }
        })
        .await;
        let me = b.obj_id();
        let mine: Vec<u64> = b
            .skills()
            .uses
            .iter()
            .filter(|u| u.caster == me && u.seq > s0)
            .map(|u| {
                *uses.entry(u.skill_id).or_insert(0) += 1;
                u.seq
            })
            .collect();
        // the casts of the last third of the grind (by message order): a bot out of MP has none
        let end = b.fight().seq();
        let late = mine
            .iter()
            .filter(|s| (**s - s0) * 3 > (end - s0) * 2)
            .count();
        println!(
            "drinks {drinks}: kills {}, casts {} ({late} in the last third), drunk {}, parked {}, staff combo steps {}, deaths {}, mp {:?} of {}, uses by skill {uses:?}",
            stats.kills.load(Ordering::Relaxed),
            stats.skill_casts.load(Ordering::Relaxed),
            stats.drinks.load(Ordering::Relaxed),
            stats.skills_parked.load(Ordering::Relaxed),
            b.combo_steps,
            stats.deaths.load(Ordering::Relaxed),
            b.fight().vitals.mp,
            b.fight().vitals.mp_max_seen,
        );
        // Mental Strike, or (unlocked at the level) the element bolts
        anyhow::ensure!(!uses.is_empty(), "no bolt cast");
        anyhow::ensure!(late > 0, "no cast in the last third");
        if drinks {
            anyhow::ensure!(
                stats.drinks.load(Ordering::Relaxed) > 0,
                "no refresher drunk"
            );
        } else {
            // free casting: the bolts all the way, never the staff
            anyhow::ensure!(b.combo_steps == 0, "{} staff combo steps", b.combo_steps);
        }
        Ok(())
    }
}
