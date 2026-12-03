//! The karma PK system before v8 with two players: the checks of `tools/agent/scenarios/pk-karma-v6.mjs` without a browser. The Ctrl key is a
//! rule of the client, so it is not checked here. Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use anyhow::{Context, Result, ensure};
use flyff_common::defs::item::{II_GOLD_SEED1, II_GOLD_SEED4};
use flyff_e2e::bot::Bot;
use flyff_e2e::bot::actions::combat::{AttackOpts, AttackOutcome};
use flyff_e2e::bot::mirror::EntityKind;
use flyff_e2e::rig::{Crew, Rig, run_test};
use flyff_proto::pb;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// West of Flaris: Madrigal's default zone, penalty PK.
const FIELD: (i32, i32) = (6700, 3300);
/// `events.pk`.
const EVE_PK: u32 = 11;
/// The game master (VSixTest in the browser scenario) and the normal player that kills it first (PkVictim).
const MAIN: usize = 0;
const PARTNER: usize = 1;

#[derive(Clone, Debug)]
#[allow(dead_code)] // `exp` is for the report
struct Me {
    karma: i32,
    kills: i32,
    hp: Option<i32>,
    dead: bool,
    level: u32,
    exp: i64,
    gold: i64,
    world: u32,
}

async fn me(c: &Crew, i: usize) -> Result<Me> {
    c.look(i, |b| {
        let v = &b.fight().vitals;
        let (karma, kills) = b.karma().of(b.obj_id()).unwrap_or_default();
        Me {
            karma,
            kills,
            hp: v.hp,
            dead: v.dead,
            level: v.level,
            exp: v.exp,
            gold: b.items().gold(),
            world: b.world().world.as_ref().map_or(0, |w| w.id),
        }
    })
    .await
}

/// Bot `i` attacks the other one for at most `within` seconds.
async fn attack(c: &Crew, i: usize, within: u64) -> Result<AttackOutcome> {
    attack_on(c, i, 1 - i, within).await
}

async fn attack_on(c: &Crew, i: usize, target: usize, within: u64) -> Result<AttackOutcome> {
    let other = Rig::name(target);
    c.act(i, move |b: &mut Bot| {
        Box::pin(async move {
            let t = b
                .player_named(&other)
                .with_context(|| format!("{other} is not in view"))?;
            let mut o = AttackOpts::melee();
            o.within = Duration::from_secs(within);
            let pos = b.world().pos_of(t.obj).context("no position")?;
            Ok(b.attack_until_dead(t.obj, pos, o).await?)
        })
    })
    .await
}

/// The lodestar revival; waits until the character stands in a loaded world again.
async fn revive(c: &Crew, i: usize) -> Result<()> {
    c.act(i, |b: &mut Bot| {
        Box::pin(async move {
            b.fight_mut().on_revival_request();
            b.expect_teleport();
            b.send(pb::RevivalToLodestarReq {});
            b.wait_until(Duration::from_secs(60), |b| !b.fight().vitals.dead)
                .await?;
            b.run_frames(120).await?;
            Ok(b.wait_until(Duration::from_secs(60), Bot::world_ready)
                .await?)
        })
    })
    .await
}

async fn lines(rig: &Rig, c: &Crew, i: usize, lines: &[&str]) -> Result<()> {
    for l in lines {
        let a = rig.as_bot(i, l).await?;
        ensure!(a["result"] == "ok", "{} /{l}: {a}", Rig::name(i));
    }
    c.wait(1).await
}

async fn to_field(rig: &Rig, c: &Crew, i: usize) -> Result<()> {
    let d = i as i32 * 2;
    c.act(i, |b| {
        b.expect_teleport();
        Box::pin(async { Ok(()) })
    })
    .await?;
    lines(
        rig,
        c,
        i,
        &[&format!("teleport 1 {} {}", FIELD.0 + d, FIELD.1 + d)],
    )
    .await?;
    c.act(i, |b: &mut Bot| {
        Box::pin(async move {
            Ok(b.wait_until(Duration::from_secs(60), Bot::world_ready)
                .await?)
        })
    })
    .await
}

/// The whole scenario; `run` counts from 1, `gap` is the karma a normal killer of the chaotic partner gains.
async fn scenario(rig: &Rig, c: &Crew, run: u32, gap: i32) -> Result<()> {
    let t = Instant::now();
    let mark = |what: String| println!("run {run} {:5.2}s  {what}", t.elapsed().as_secs_f64());

    // 1: two mercenaries of level 30 at karma 0 in the field
    for (i, str_) in [(MAIN, 200), (PARTNER, 400)] {
        let s = format!("stat str {str_}");
        lines(
            rig,
            c,
            i,
            &["noundying", "level mercenary 30", &s, "PvpParam 0 0"],
        )
        .await?;
        to_field(rig, c, i).await?;
    }
    lines(rig, c, PARTNER, &["getgold 100000", "addexp 5000"]).await?;
    let (m, p) = (me(c, MAIN).await?, me(c, PARTNER).await?);
    mark(format!("ready: main {m:?}, partner {p:?}"));
    ensure!(
        m.karma == 0 && p.karma == 0 && p.level == 30 && p.gold >= 100_000,
        "not ready"
    );

    // 1b: `events.pk` off: no PK hit and no karma
    rig.set_event(EVE_PK, 0).await?;
    let hp = me(c, MAIN).await?.hp;
    let o = attack(c, PARTNER, 5).await?;
    ensure!(o.swings > 0, "PK off: the partner never swung: {o:?}");
    let (m, p) = (me(c, MAIN).await?, me(c, PARTNER).await?);
    ensure!(
        m.hp == hp && p.karma == 0,
        "PK off, and still: main {m:?}, partner {p:?}"
    );
    rig.set_event(EVE_PK, 1).await?;
    c.wait(3).await?;
    mark("PK off: nothing landed".to_owned());

    // 2: the first hit of a PK session costs 50
    let kills0 = me(c, PARTNER).await?.kills;
    let mut karma = 0;
    for _ in 0..20 {
        attack(c, PARTNER, 1).await?;
        karma = me(c, PARTNER).await?.karma;
        if karma != 0 {
            break;
        }
    }
    let dead = me(c, MAIN).await?.dead;
    ensure!(
        karma == if dead { -2050 } else { -50 },
        "the first hit: karma {karma}, main dead: {dead}"
    );

    // 3: the kill: -2000 more, and the victim sees it
    if !dead {
        let o = attack(c, PARTNER, 60).await?;
        ensure!(o.killed, "the partner did not kill: {o:?}");
    }
    c.wait(1).await?;
    let p = me(c, PARTNER).await?;
    ensure!(
        p.karma == -2050 && p.kills == kills0 + 1,
        "after the kill: {p:?}"
    );
    let seen = c
        .look(MAIN, |b| {
            b.player_named(&Rig::name(PARTNER))
                .and_then(|p| b.karma().of(p.obj))
        })
        .await?;
    ensure!(seen.map(|s| s.0) == Some(-2050), "the victim sees {seen:?}");
    revive(c, MAIN).await?;
    ensure!(
        me(c, MAIN).await?.world == 1,
        "a normal player revives in Madrigal"
    );
    mark(format!("hit and kill: {p:?}"));

    // 4: a normal kills the chaotic: 20 % of its penya falls, the killer gains the grade gap
    to_field(rig, c, MAIN).await?;
    lines(rig, c, MAIN, &["heal"]).await?;
    let (m0, p0) = (me(c, MAIN).await?, me(c, PARTNER).await?);
    let o = attack(c, MAIN, 60).await?;
    ensure!(o.killed, "main did not kill the chaotic partner: {o:?}");
    c.wait(1).await?;
    let (m1, p1) = (me(c, MAIN).await?, me(c, PARTNER).await?);
    mark(format!(
        "the chaotic died: main karma {} -> {}, before its death {p0:?}, after {p1:?}",
        m0.karma, m1.karma
    ));
    ensure!(
        p1.gold == p0.gold - p0.gold / 5,
        "penya {} -> {}",
        p0.gold,
        p1.gold
    );
    let seeds = c
        .look(MAIN, |b| {
            let e = b.world().entities.values();
            e.filter(|e| {
                e.kind == EntityKind::Item && (II_GOLD_SEED1..=II_GOLD_SEED4).contains(&e.prop)
            })
            .count()
        })
        .await?;
    ensure!(seeds > 0, "no penya on the ground");
    ensure!(
        m1.karma == m0.karma + gap,
        "the grade gap: karma {} -> {}",
        m0.karma,
        m1.karma
    );

    let relations = c.look(MAIN, |b| b.karma().relations).await?;
    ensure!(
        relations == 0,
        "{relations} PkRelation: a viewer takes the dead chaotic for a normal player"
    );

    // 5: a chaotic revives on Kebaras
    revive(c, PARTNER).await?;
    let p = me(c, PARTNER).await?;
    ensure!(p.world == 2, "a chaotic revives on Kebaras: {p:?}");

    // 6: a Scoundrel recovers 1 karma every 6 s
    lines(rig, c, MAIN, &["PvpParam 0 -500"]).await?;
    c.wait(13).await?;
    let k = me(c, MAIN).await?.karma;
    ensure!(k == -498, "recovery: -500 -> {k}");
    mark(format!("Kebaras, recovery -500 -> {k}"));
    Ok(())
}

async fn start() -> Result<(Arc<Rig>, Crew)> {
    let rig = Arc::new(Rig::v6(2, 1).await?);
    let crew = rig.crew(2).await?;
    Ok((rig, crew))
}

#[test]
fn pk_karma() {
    run_test(60, async {
        let (rig, crew) = start().await?;
        scenario(&rig, &crew, 1, 4).await
    })
    .unwrap();
}

/// The second run has characters that already died once at the EXP they have again now.
#[test]
fn pk_karma_again_with_the_same_characters() {
    run_test(60, async {
        let (rig, crew) = start().await?;
        for i in 1..=2 {
            scenario(&rig, &crew, i, 4)
                .await
                .with_context(|| format!("run {i}"))?;
        }
        Ok(())
    })
    .unwrap();
}

/// `IsAfterDeath`: a victim below the EXP of its last death gives its killer nothing (v5 `IncSlaughterPoint`, MoverParam.cpp:697).
/// This was the state of the browser scenario's PkVictim (level 30, 4927 EXP, died at 35 000) when it "failed" in December 2026.
#[test]
fn a_victim_after_its_death_gives_no_karma() {
    run_test(60, async {
        let (rig, crew) = start().await?;
        lines(
            &rig,
            &crew,
            PARTNER,
            &["noundying", "level mercenary 30", "addexp 35000"],
        )
        .await?;
        let before = me(&crew, PARTNER).await?;
        lines(
            &rig,
            &crew,
            PARTNER,
            &[&format!("kill {}", Rig::name(PARTNER))],
        )
        .await?;
        let dead = me(&crew, PARTNER).await?;
        ensure!(
            before.level == 30 && before.exp > 30_000 && dead.dead,
            "{before:?}, then {dead:?}"
        );
        revive(&crew, PARTNER).await?;
        scenario(&rig, &crew, 1, 0).await
    })
    .unwrap();
}

/// v5 `SubPVP` (Mover.cpp:4953): a solo duelist killed by somebody else ends the duel, and the kill counts for nothing. The attack
/// itself still costs its 50 karma. The bounty board next to it: the victim of a real PK kill pays for a bounty on its killer.
#[test]
fn a_duelist_killed_by_a_third_and_a_bounty() {
    const THIRD: usize = 2;
    run_test(60, async {
        let rig = Arc::new(Rig::v6(3, 1).await?);
        let c = rig.crew(3).await?;
        for (i, str_) in [(MAIN, 15), (PARTNER, 15), (THIRD, 400)] {
            let s = format!("stat str {str_}");
            lines(
                &rig,
                &c,
                i,
                &["noundying", "level mercenary 30", &s, "PvpParam 0 0"],
            )
            .await?;
            to_field(&rig, &c, i).await?;
        }
        lines(&rig, &c, MAIN, &["getgold 100000"]).await?;
        let dst = c.look(PARTNER, |b| b.me().id_player).await?;
        c.act(MAIN, move |b: &mut Bot| {
            Box::pin(async move { Ok(b.duel_request(dst).await?) })
        })
        .await?;
        c.act(PARTNER, |b: &mut Bot| {
            Box::pin(async move {
                let src = b.wait_duel_request(0, 240).await?;
                Ok(b.duel_accept(src).await?)
            })
        })
        .await?;
        c.wait(8).await?;
        ensure!(
            c.look(MAIN, |b| b.duel().fighting()).await?,
            "the duel did not begin"
        );

        // the third player kills a duelist
        let o = attack_on(&c, THIRD, MAIN, 40).await?;
        ensure!(o.killed, "the third did not kill: {o:?}");
        c.wait(1).await?;
        let t = me(&c, THIRD).await?;
        ensure!(
            t.karma == -50 && t.kills == 0,
            "a duelist killed by a third player is no PK kill: {t:?}"
        );

        // without a duel it is one, and the victim may put a bounty on the killer
        revive(&c, MAIN).await?;
        to_field(&rig, &c, MAIN).await?;
        lines(&rig, &c, MAIN, &["heal"]).await?;
        let o = attack_on(&c, THIRD, MAIN, 40).await?;
        ensure!(o.killed, "the third did not kill again: {o:?}");
        c.wait(1).await?;
        ensure!(me(&c, THIRD).await?.kills == 1, "the second kill counts");
        let before = me(&c, MAIN).await?.gold;
        c.act(MAIN, |b: &mut Bot| {
            Box::pin(async move {
                b.send(pb::WantedGold {
                    gold: 10_000,
                    msg: "get them".to_owned(),
                });
                b.run_frames(30).await?;
                b.send(pb::WantedListReq {});
                Ok(b.run_frames(30).await?)
            })
        })
        .await?;
        let (gold, wanted) = (
            me(&c, MAIN).await?.gold,
            c.look(MAIN, |b| b.karma().wanted.clone()).await?,
        );
        ensure!(gold == before - 11_000, "penya {before} -> {gold}");
        ensure!(
            wanted == [(Rig::name(THIRD), 10_000)],
            "the board: {wanted:?}"
        );

        // the board follows a rename (v5 `CWantedList::Rename`); the database commits it in real time, not in game time
        lines(&rig, &c, THIRD, &["spn Renamed"]).await?;
        let mut wanted = Vec::new();
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            c.act(MAIN, |b: &mut Bot| {
                Box::pin(async move {
                    b.send(pb::WantedListReq {});
                    Ok(b.run_frames(30).await?)
                })
            })
            .await?;
            wanted = c.look(MAIN, |b| b.karma().wanted.clone()).await?;
            if wanted == [("Renamed".to_owned(), 10_000)] {
                return Ok(());
            }
        }
        anyhow::bail!("the board after the rename: {wanted:?}")
    })
    .unwrap();
}

/// The Saint Morning arena (`RA_DANGER | RA_FIGHT`) is a penalty zone like the land around it (`karma::zone`): an attack there costs 50.
/// The web client asks for Ctrl there by the same rule (`regionClassBeforeV8`).
#[test]
fn the_arena_is_a_penalty_zone() {
    run_test(60, async {
        let (rig, c) = start().await?;
        for (i, x) in [(MAIN, 8490), (PARTNER, 8492)] {
            lines(
                &rig,
                &c,
                i,
                &["noundying", "level mercenary 30", "PvpParam 0 0"],
            )
            .await?;
            c.act(i, |b| {
                b.expect_teleport();
                Box::pin(async { Ok(()) })
            })
            .await?;
            lines(&rig, &c, i, &[&format!("teleport 1 {x} 3470")]).await?;
            c.act(i, |b: &mut Bot| {
                Box::pin(async move {
                    Ok(b.wait_until(Duration::from_secs(60), Bot::world_ready)
                        .await?)
                })
            })
            .await?;
        }
        let mut karma = 0;
        for _ in 0..20 {
            attack(&c, PARTNER, 1).await?;
            karma = me(&c, PARTNER).await?.karma;
            if karma != 0 {
                break;
            }
        }
        let dead = me(&c, MAIN).await?.dead;
        ensure!(
            karma == if dead { -2050 } else { -50 },
            "karma {karma}, dead {dead}"
        );
        Ok(())
    })
    .unwrap();
}
