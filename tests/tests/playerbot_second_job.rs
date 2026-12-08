//! The playerbots' second job change at level 60 (`flyff_bot::playerbots::jobs::change_second`, the user 2026-12-07), one test per
//! archetype: a level-60 bot of the first job, in that job's weapon, gets its second job through the admin API (the host's own
//! path) and what the guardians give (a weapon, or the Acrobat chains' penya), keeps its stats, then plays: a Knight puts the
//! two-handed sword on and drops the shield, a Blade fills its left hand, and each casts a second-job attack skill.
//! Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints what each did.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::Bot;
use flyff_bot::bot::buffs::BUFF_SKILL;
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::jobs;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::ShopAccess;
use flyff_bot::playerbots::skills::attack_skills_with;
use flyff_common::defs::attribute::HD_TWO;
use flyff_common::defs::itemkind::{
    IK3_ARROW, IK3_AXE, IK3_BOW, IK3_CHEERSTICK, IK3_KNUCKLEHAMMER, IK3_SHIELD, IK3_STAFF, IK3_SWD,
    IK3_WAND, IK3_YOYO,
};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const PARTS_LWEAPON: u32 = 9;
const PARTS_RWEAPON: u32 = 10;
const PARTS_SHIELD: u32 = 11;
const PARTS_BULLET: u32 = 25;

#[test]
fn knight() {
    run_test(240, one(Archetype::Knight, IK3_SWD)).unwrap();
}

#[test]
fn blade() {
    run_test(240, one(Archetype::Blade, IK3_SWD)).unwrap();
}

#[test]
fn jester() {
    run_test(240, one(Archetype::Jester, IK3_YOYO)).unwrap();
}

#[test]
fn ranger() {
    run_test(240, one(Archetype::Ranger, IK3_BOW)).unwrap();
}

#[test]
fn psykeeper() {
    run_test(240, one(Archetype::Psykeeper, IK3_WAND)).unwrap();
}

#[test]
fn elementor() {
    run_test(240, one(Archetype::Elementor, IK3_STAFF)).unwrap();
}

#[test]
fn billposter() {
    run_test(240, one(Archetype::Billposter, IK3_KNUCKLEHAMMER)).unwrap();
}

#[test]
fn ringmaster() {
    run_test(240, one(Archetype::Ringmaster, IK3_CHEERSTICK)).unwrap();
}

/// The first job's name for the GM `/level`.
fn first_job_name(a: Archetype) -> &'static str {
    match a.job() {
        1 => "Mercenary",
        2 => "Acrobat",
        3 => "Assist",
        _ => "Magician",
    }
}

/// The best shop item of `kind3` the first job may use at 60 (a one-handed sword for a Mercenary).
fn best_of(b: &Bot, kind3: u32, job: u32) -> u32 {
    b.shared
        .items()
        .filter(|r| {
            r.kind3 == kind3
                && r.limit_level.is_some_and(|l| l <= 60)
                && r.cost > 0
                && r.cost != u32::MAX
                && r.job.is_none_or(|j| j == job || j == 0)
                && (kind3 != IK3_SWD || r.handed != Some(HD_TWO))
        })
        .max_by_key(|r| (r.limit_level, r.ability_min))
        .map(|r| r.id)
        .unwrap()
}

async fn give_and_wear(b: &mut Bot, item: u32, count: u32) -> Result<()> {
    gm(b, &format!("createitem {item} {count}"), 20).await?;
    let obj = b.items().find(item).map(|it| it.obj_id()).unwrap();
    Ok(b.equip(obj).await?)
}

/// The ids and (level, exp) of the skills `ids` in the bot's table.
fn skill_marks(b: &Bot, ids: &[u32]) -> Vec<(u32, u32, u32)> {
    b.skills()
        .slots
        .iter()
        .filter(|s| ids.contains(&s.id))
        .map(|s| (s.id, s.level, s.exp))
        .collect()
}

async fn one(a: Archetype, weapon: u32) -> Result<()> {
    let first = a.job();
    let second = a.second_job();
    let rig = Rig::v6(1, 1).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut b, &format!("level {} 60", first_job_name(a)), 30).await?;
    let held = best_of(&b, weapon, first);
    give_and_wear(&mut b, held, 1).await?;
    if a.shield() {
        let shield = best_of(&b, IK3_SHIELD, first);
        give_and_wear(&mut b, shield, 1).await?;
    }
    if a == Archetype::Ranger {
        let arrow = b
            .shared
            .items()
            .find(|r| r.kind3 == IK3_ARROW && r.cost > 0)
            .map(|r| r.id)
            .unwrap();
        give_and_wear(&mut b, arrow, 99).await?;
    }
    // a geared bot lives (a bare one dies over and over); the host's bots log in with a purse (`bots.start_gold`, 1,000,000)
    gm(&mut b, "stat sta 300", 20).await?;
    gm(&mut b, "getgold 1000000", 20).await?;
    let slot = b.ensure_character().await?;
    let token = rig.server.admin_token()?;
    let addr = rig.addr();
    let stats0 = (b.fight().vitals.gp, b.items().gold());
    // the admin call waits for the game thread, which ticks with the bot: run the bot meanwhile
    let call = jobs::change_second(addr, &token, slot.id_player, &slot.name, a);
    tokio::pin!(call);
    let mut answer = None;
    for _ in 0..600 {
        tokio::select! {
            r = &mut call => { answer = Some(r); break; }
            r = b.run_frames(4) => r?,
        }
    }
    answer.ok_or_else(|| anyhow::anyhow!("the admin calls did not end"))??;
    b.run_frames(60).await?;
    ensure!(
        b.skills().job == second as i32,
        "job {} after the change, wanted {second}",
        b.skills().job
    );
    let (items, gold) = jobs::second_reward_of(a);
    for (id, _) in items {
        ensure!(
            b.items().count_of(*id) >= 1,
            "the reward {id} is not in the bag"
        );
    }
    ensure!(
        b.items().gold() >= stats0.1 + i64::try_from(gold)?,
        "gold {} after the change, wanted {} more than {}",
        b.items().gold(),
        gold,
        stats0.1
    );
    ensure!(
        b.fight().vitals.gp == stats0.0,
        "the stats changed at the second job: {} points, were {}",
        b.fight().vitals.gp,
        stats0.0
    );

    // play near Drillers (level 55-60): the brain puts the new weapon on and fights with the new skills
    let (w, x, z) = rig.find("Driller").await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {w} {x:.0} {z:.0}"), 60).await?;
    b.run_frames(120).await?;
    let table = rig.server.hunting_table();
    let access = ShopAccess {
        addr,
        token: token.clone(),
        table: Arc::new(rig.server.shop_table()),
    };
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == a && p.kind == Kind::Casual)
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
        job_changes: true,
        shops: Some(&access),
        party_rules: None,
    };
    // the second job's own attack skills open at 60, for any weapon it may end up with (a Knight buys an axe, a Ranger has a bow);
    // a Jester's start at 70
    let new_skills = |_: &Bot| -> Vec<u32> {
        let mut v: Vec<u32> = [None, Some(IK3_SWD), Some(IK3_AXE), Some(IK3_BOW)]
            .into_iter()
            .flat_map(|k| attack_skills_with(second, a, k).iter())
            .filter(|(_, need)| *need == 60)
            .map(|(id, _)| *id)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    // the poster buff of a Billposter (Asmodeus) or Ringmaster (Spiriture Fortune): it needs a poster worn, bought on a trip
    // (a Ringmaster's poster buff, Spiriture Fortune, needs 65: at 60 only its poster is checked)
    // (the Billposter's, Asmodeus, is left out of the bots' list for now: `skills::BILLPOSTER_BUFFS`)
    let poster_buff: Option<u32> = None;
    let wants_poster = matches!(a, Archetype::Billposter | Archetype::Ringmaster);
    let poster_on = |b: &Bot| {
        poster_buff.is_none_or(|id| b.buffs().has(BUFF_SKILL, id))
            && (!wants_poster || b.items().equip_id(PARTS_BULLET).is_some())
    };
    let none = |_: &Status| ();
    let mut before: Option<Vec<(u32, u32, u32)>> = None;
    let _ = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                grind(&mut b, 1, p, &wits, &stop, &none),
            )
            .await;
            // the marks after the first round (the unlock has raised the levels by then)
            let ids = new_skills(&b);
            // nothing to cast at 60 (Jester, Ringmaster): a few kills with the new gear are enough
            if ids.is_empty() && stats.kills.load(Ordering::Relaxed) >= 5 && poster_on(&b) {
                break;
            }
            match &before {
                None => before = Some(skill_marks(&b, &ids)),
                Some(m) if *m != skill_marks(&b, &ids) && poster_on(&b) => break,
                Some(_) => {}
            }
        }
    })
    .await;
    let worn = |part: u32| {
        b.items()
            .equipped()
            .into_iter()
            .find(|(p, _)| *p == part)
            .map(|(_, it)| it.item_id())
    };
    let (right, left, shield) = (worn(PARTS_RWEAPON), worn(PARTS_LWEAPON), worn(PARTS_SHIELD));
    let bullet = worn(PARTS_BULLET);
    let ids = new_skills(&b);
    let after = skill_marks(&b, &ids);
    println!(
        "{a:?} -> job {second}: right {right:?}, left {left:?}, shield {shield:?}; kills {}, casts {}, deaths {}, trips {}, equips {}; \
         second-job skills before {before:?}, after {after:?}",
        stats.kills.load(Ordering::Relaxed),
        stats.skill_casts.load(Ordering::Relaxed),
        stats.deaths.load(Ordering::Relaxed),
        stats.shop_trips.load(Ordering::Relaxed),
        stats.equipped.load(Ordering::Relaxed),
    );
    match a {
        Archetype::Knight => {
            // the shield is not put on again (it would push the two-handed sword off, and the sword the shield: back and forth)
            let sex = b.config().character.sex;
            let offered: Vec<String> =
                flyff_bot::playerbots::gear::upgrades(&b, 60, sex, second, a, &[])
                    .into_iter()
                    .filter_map(|o| b.items().get(o).and_then(|it| b.shared.item(it.item_id())))
                    .filter(|r| r.kind3 == IK3_SHIELD)
                    .map(|r| r.name.clone())
                    .collect();
            ensure!(
                offered.is_empty(),
                "the Knight would put a shield on: {offered:?}"
            );
            let r = right.and_then(|id| b.shared.item(id)).unwrap();
            ensure!(
                r.handed == Some(HD_TWO),
                "the Knight holds {} (one-handed)",
                r.name
            );
            ensure!(shield.is_none(), "the Knight keeps its shield {shield:?}");
            // with the other kind of two-hander in the bag (BastardSword 128, TwoHandedAxe 137) it wants no buff of that weapon: a
            // swap for it would drop the mastery of the one in hand, and back (the user, 2026-12-07)
            let held = r.kind3;
            let other = if held == IK3_SWD { 137 } else { 128 };
            gm(&mut b, &format!("createitem {other} 1"), 20).await?;
            let swaps: Vec<(u32, Option<u32>)> = flyff_bot::playerbots::skills::missing_buffs(
                &b,
                60,
                a,
                &flyff_bot::playerbots::skills::Refusals::default(),
            )
            .into_iter()
            .filter(|(_, w)| w.is_some_and(|w| w != held))
            .collect();
            ensure!(
                swaps.is_empty(),
                "the Knight would swap weapons for buffs {swaps:?}"
            );
        }
        Archetype::Blade => {
            ensure!(left.is_some(), "the Blade's left hand is empty");
        }
        Archetype::Billposter => {
            ensure!(shield.is_some(), "the Billposter lost its shield");
        }
        _ => {}
    }
    // the posters: bought, worn in the bullet part, and the poster buff on
    if wants_poster {
        let kind = flyff_bot::playerbots::gear::ammo_kind(second, a).unwrap();
        let worn = bullet.and_then(|i| b.shared.item(i)).map(|r| r.kind3);
        ensure!(
            worn == Some(kind),
            "{a:?} wears {worn:?} in the bullet part, not its posters ({kind})"
        );
        if let Some(id) = poster_buff {
            ensure!(
                b.buffs().has(BUFF_SKILL, id),
                "{a:?}: the poster buff {id} is not on"
            );
        }
    }
    // the reward is worn, or something better that a shop trip bought meanwhile
    let ability = |id: Option<u32>| {
        id.and_then(|i| b.shared.item(i))
            .map_or(0, |r| r.ability_min)
    };
    for (id, _) in items {
        let reward = b.shared.item(*id).unwrap();
        ensure!(
            right == Some(*id)
                || left == Some(*id)
                || ability(right).max(ability(left)) > reward.ability_min,
            "the reward {} is not worn and nothing better is ({right:?}, {left:?})",
            reward.name
        );
    }
    // a second-job attack skill was cast (it gained skill EXP or a level); a Ringmaster has none
    if !ids.is_empty() {
        ensure!(
            before.as_ref().is_some_and(|m| *m != after),
            "{a:?} cast no second-job skill: {after:?}"
        );
    }
    Ok(())
}
