//! Party phase 2 of the playerbots (session 47, `flyff_bot::playerbots::talk` and `obey`): a level-30 Ringmaster playerbot (a noob:
//! it says yes to trades and duels) grinds; a level-28 Mercenary "player" (the level bands on: the bot is its helper) (bot 0, scripted) talks to it:
//!
//! 1. the menu's trade: the bot accepts, the player gives 1000 penya, the bot confirms after the player and says thanks;
//! 2. `/say <bot> buff me` outside a party: the bot buffs the player;
//! 3. `/w <bot> inv`: the bot invites, the player joins, the bot hands it the lead;
//! 4. party chat "stay", the player walks off: the bot stays; "follow": it comes;
//! 5. party chat "leave": the bot leaves the party;
//! 6. the menu's duel: the bot accepts and fights it to the end.
//!
//! Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the numbers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::dist;
use flyff_bot::bot::chat::Channel;
use flyff_bot::bot::{Bot, WalkMode};
use flyff_bot::playerbots::band::{PartyBook, PartyRules};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_common::defs::skill::{
    SI_ASS_CHEER_HEAPUP, SI_ASS_CHEER_QUICKSTEP, SI_ASS_HEAL_HEALING, SI_ASS_HEAL_PATIENCE,
    SI_ASS_HEAL_RESURRECTION,
};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

#[test]
fn talk_trade_duel() {
    run_test(400, run()).unwrap();
}

fn c(a: &AtomicU64) -> u64 {
    a.load(Ordering::Relaxed)
}

/// The lines the bot `name` said to the player after `seq` (whispers, `/say`, party chat).
fn said(a: &Bot, name: &str, seq: u64) -> Vec<String> {
    a.chat_log()
        .lines
        .iter()
        .filter(|l| {
            l.seq > seq
                && l.from == name
                && matches!(l.channel, Channel::Whisper | Channel::Say | Channel::Party)
        })
        .map(|l| l.text.clone())
        .collect()
}

/// The bot's place as the player sees it.
fn bot_at(a: &Bot, name: &str) -> Option<Vec3> {
    a.player_named(name).and_then(|p| a.world().pos_of(p.obj))
}

async fn run() -> Result<()> {
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let stats = Arc::new(BrainStats::default());
    let stop = Arc::new(AtomicBool::new(false));
    // the level bands' rules as on the host (the user's world has them): the bot of 30 is the party's helper above a player of 28
    let book = Arc::new(PartyBook::default());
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
        gm(&mut b, "level Assist 30", 30).await?;
        gm(&mut b, "createitem 8010 1", 20).await?;
        // the cheers' prerequisites (Heal 3, Patience 4, Resurrection 4), as an Assist of 30 that healed its way up has them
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
            .find(|p| p.archetype == Archetype::Ringmaster && p.kind == Kind::Noob)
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
        grind(&mut b, 1, p, &wits, &stop2, &report).await?;
        anyhow::Ok(())
    });

    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level Mercenary 28", 30).await?;
    gm(&mut a, "getgold 5000", 20).await?;
    let table = rig.server.hunting_table();
    let g = table
        .grounds
        .iter()
        .find(|g| g.world == flyff_bot::playerbots::hunting::MADRIGAL)
        .unwrap();
    let centre = g.area.centre();
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", centre.x, centre.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let name = Rig::name(1);
    a.run_frames(60 * 5).await?;
    gm(&mut a, &format!("summon {name}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
        .await?;
    let pb = a.player_named(&name).unwrap();

    // 1. the menu's trade: a gift of 1000 penya
    let seq = a.fight().seq();
    let ended0 = a.trade().ended.len();
    a.trade_request(pb.obj).await?;
    a.wait_until(Duration::from_secs(10), |b| b.trade().is_open())
        .await?;
    a.trade_put_gold(1000).await?;
    a.trade_ok().await?;
    a.wait_until(Duration::from_secs(10), |b| {
        b.trade().session.as_ref().is_some_and(|s| s.last_confirm)
    })
    .await?;
    a.trade_confirm().await?;
    let traded = a.trade_wait_end(ended0, 60 * 10).await?;
    a.run_frames(60).await?;
    println!(
        "trade: ended {traded}, gold {}, bot said {:?}",
        a.items().gold(),
        said(&a, &name, seq)
    );
    ensure!(c(&stats.trade_gifts) == 1, "the trade gave the bot nothing");
    ensure!(
        !said(&a, &name, seq).is_empty(),
        "the bot said nothing after the gift"
    );

    // 2. `/say <bot> buff me` outside a party
    let seq = a.fight().seq();
    let buffs0 = a.buffs().len();
    a.say_line(&format!("/say {name} buff me")).await?;
    let _ = a
        .wait_until(Duration::from_secs(15), |b| b.buffs().len() > buffs0)
        .await;
    a.run_frames(60 * 3).await?;
    println!(
        "buff me: {} -> {} buffs; bot said {:?}",
        buffs0,
        a.buffs().len(),
        said(&a, &name, seq)
    );
    ensure!(a.buffs().len() > buffs0, "no buff after `buff me`");

    // 3. `/w <bot> inv`: it invites, the player joins and leads
    let seq = a.fight().seq();
    let n0 = a.party().invites.len();
    a.whisper_to(&name, "inv pls").await?;
    let inv = a.wait_party_invite(n0, 60 * 10).await?;
    a.party_accept(inv.leader_id).await?;
    let me = a.character_id();
    a.wait_until(Duration::from_secs(10), |b| {
        b.party()
            .party
            .as_ref()
            .is_some_and(|p| p.leader() == Some(me))
    })
    .await?;
    // the bot counts it after a moment (its own settle)
    a.run_frames(60).await?;
    println!("inv: the player leads; bot said {:?}", said(&a, &name, seq));
    ensure!(c(&stats.lead_handed) == 1, "the lead was not handed over");

    // 4. "stay", the player walks off: the bot stays; "follow": it comes. First its buffs on its new leader (a Ringmaster stands
    // casting them)
    a.run_frames(60 * 15).await?;
    a.party_say("stay").await?;
    a.run_frames(60).await?;
    let spot = bot_at(&a, &name).unwrap();
    let here = a.pos().unwrap();
    let _ = a
        .walk_to(
            Vec3::new(here.x + 30.0, here.y, here.z),
            WalkMode::Click,
            2.0,
        )
        .await;
    a.run_frames(60 * 10).await?;
    let moved = bot_at(&a, &name).map_or(f32::MAX, |p| dist(p, spot));
    println!("stay: the bot moved {moved:.1} m");
    ensure!(moved < 3.0, "the bot did not stay: {moved:.1} m");
    a.party_say("follow").await?;
    a.run_frames(60 * 8).await?;
    let gap = bot_at(&a, &name).map_or(f32::MAX, |p| dist(p, a.pos().unwrap()));
    println!("follow: the bot is {gap:.1} m away");
    ensure!(gap < 12.0, "the bot did not follow: {gap:.1} m");

    // 5. "leave"
    a.party_say("leave").await?;
    let left = a
        .wait_until(Duration::from_secs(15), |b| {
            b.party().party.as_ref().is_none_or(|p| p.members.len() < 2)
        })
        .await;
    println!("leave: {left:?}");
    ensure!(left.is_ok(), "the bot did not leave");
    a.run_frames(60 * 2).await?;

    // 6. the menu's duel: accepted and fought to the end (the player stands and takes it)
    gm(&mut a, "noundying", 10).await?;
    let seq = a.fight().seq();
    let pb = a.player_named(&name).unwrap();
    // a request to a player in a fight is dropped without a word (`GetSummonState` 4, the 2006 rule): the bot hunts again
    // after leaving, so the player asks again, as a player would
    let mut started = Err(anyhow::anyhow!("no answer"));
    let mut asked = 0;
    while started.is_err() && asked < 10 {
        asked += 1;
        a.duel_request(pb.id_player).await?;
        started = a
            .wait_until(Duration::from_secs(4), |b| b.duel().own.0 != 0)
            .await
            .map_err(anyhow::Error::from);
    }
    println!("duel: asked {asked} times");
    if started.is_err() {
        println!(
            "duel refused: player texts {:?}, bot said {:?}, bot declines {}",
            a.chat_log()
                .defined
                .iter()
                .filter(|d| d.seq > seq)
                .map(|d| d.tid)
                .collect::<Vec<_>>(),
            said(&a, &name, seq),
            c(&stats.duel_declines)
        );
    }
    ensure!(started.is_ok(), "the bot did not accept the duel");
    let _ = a
        .wait_until(Duration::from_secs(150), |b| b.duel().own.0 == 0)
        .await;
    a.run_frames(60 * 2).await?;
    println!(
        "duel: fought {}, won {}, player dead {}; bot said {:?}",
        c(&stats.duels),
        c(&stats.duel_wins),
        a.fight().vitals.dead,
        said(&a, &name, seq)
    );
    ensure!(c(&stats.duels) == 1, "the duel was not fought");
    ensure!(a.duel().own.0 == 0, "the duel did not end");

    println!(
        "commands {}, trades {}, duels {} (won {})",
        c(&stats.commands),
        c(&stats.trades),
        c(&stats.duels),
        c(&stats.duel_wins)
    );
    stop.store(true, Ordering::Relaxed);
    a.run_frames(60).await?;
    let _ = tokio::time::timeout(Duration::from_secs(5), pbot).await;
    Ok(())
}

#[test]
fn attack_by_name() {
    run_test(200, run_attack()).unwrap();
}

/// "attack <monster>" in party chat (the user, 2026-12-09: "attack" and "attack Elderguard" got "attack what?" and nothing): a
/// level-20 Blade-to-be in the player's party goes for the named monster although nobody touched it (the bots pull on an
/// order only).
async fn run_attack() -> Result<()> {
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let stats = Arc::new(BrainStats::default());
    let stop = Arc::new(AtomicBool::new(false));
    let (r2, s2, stop2) = (Arc::clone(&rig), Arc::clone(&stats), Arc::clone(&stop));
    let pbot = tokio::spawn(async move {
        let mut b = r2.bot(1).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level Mercenary 20", 30).await?;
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
            shops: None,
            party_rules: None,
        };
        let report = |_: &Status| ();
        grind(&mut b, 1, p, &wits, &stop2, &report).await?;
        anyhow::Ok(())
    });

    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level Mercenary 20", 30).await?;
    let table = rig.server.hunting_table();
    let g = table
        .grounds
        .iter()
        .find(|g| g.world == flyff_bot::playerbots::hunting::MADRIGAL)
        .unwrap();
    let centre = g.area.centre();
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport 1 {:.0} {:.0}", centre.x, centre.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    let name = Rig::name(1);
    a.run_frames(60 * 5).await?;
    gm(&mut a, &format!("summon {name}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
        .await?;
    let pb = a.player_named(&name).unwrap();
    a.party_invite(pb.id_player, false).await?;
    a.wait_until(Duration::from_secs(10), |b| {
        b.party()
            .party
            .as_ref()
            .is_some_and(|p| p.members.len() == 2)
    })
    .await?;
    a.run_frames(60 * 3).await?;
    // a monster near the player that has a name, untouched
    let here = a.pos().unwrap();
    let (mon, mname) = flyff_bot::bot::actions::combat::monsters_in_view(&a)
        .into_iter()
        .filter(|m| m.killable && dist(m.pos, here) < 25.0)
        .find_map(|m| table.name_of(m.prop).map(|n| (m, n.to_owned())))
        .unwrap();
    let assists0 = c(&stats.party_assists);
    let seq = a.fight().seq();
    a.party_say(&format!("attack {mname}")).await?;
    let hit = a
        .wait_until(Duration::from_secs(20), |b| {
            b.fight()
                .others
                .get(&mon.id)
                .is_some_and(|(att, _)| *att == pb.obj)
                || b.fight()
                    .deaths
                    .iter()
                    .any(|d| d.obj == mon.id && d.seq > seq)
        })
        .await;
    println!(
        "attack {mname}: hit {}, assists {} -> {}; bot said {:?}",
        hit.is_ok(),
        assists0,
        c(&stats.party_assists),
        said(&a, &name, seq)
    );
    stop.store(true, Ordering::Relaxed);
    a.run_frames(60).await?;
    let _ = tokio::time::timeout(Duration::from_secs(5), pbot).await;
    ensure!(hit.is_ok(), "the bot did not attack the {mname}");
    Ok(())
}
