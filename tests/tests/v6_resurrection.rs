//! Resurrection gains skill EXP before v7 only when the dead player accepts it (v5 `DPSrvr.cpp` `OnResurrectionOK`:
//! `pSrc->IncSkillExp` after `ApplyParam`); the cast itself gains nothing (review part 3, P1). Without the gain the skill
//! stays at level 1, and Circle Healing and Prevention, which need it, can never be learned. Needs `FLYFF_RESOURCE` (the
//! v6 client data) and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use anyhow::{Context, Result, ensure};
use flyff_common::defs::skill::{SI_ASS_HEAL_PATIENCE, SI_ASS_HEAL_RESURRECTION as RESURRECTION};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Crew, Rig, run_test};
use flyff_proto::pb;
use std::sync::Arc;
use std::time::Duration;

/// `II_WEA_CHEE_MAY` in the v6 data (another id in V15's defines).
/// The Plim Stick (`II_WEA_CHEE_PLIM`, in the 2006 and the V15 data; V15 has no May Stick).
const STICK: u32 = 181;
const CASTER: usize = 0;
const DEAD: usize = 1;

async fn lines(rig: &Rig, c: &Crew, i: usize, lines: &[&str]) -> Result<()> {
    for l in lines {
        let a = rig.as_bot(i, l).await?;
        ensure!(a["result"] == "ok", "{} /{l}: {a}", Rig::name(i));
    }
    c.wait(1).await
}

/// `(level, exp)` of the caster's Resurrection and the number of `SetSkillExp` for it.
async fn resurrection(c: &Crew) -> Result<((u32, u32), usize)> {
    c.look(CASTER, |b| {
        let s = b.skills().slots.iter().find(|s| s.id == RESURRECTION);
        let n = b
            .skills()
            .skill_exps
            .iter()
            .filter(|m| m.skill_id == RESURRECTION)
            .count();
        (s.map(|s| (s.level, s.exp)), n)
    })
    .await
    .and_then(|(s, n)| Ok((s.context("no Resurrection in the table")?, n)))
}

async fn pxp(c: &Crew) -> Result<i64> {
    c.look(CASTER, |b| b.skills().pxp).await
}

#[test]
fn resurrection_gains_when_accepted() {
    run_test(60, async {
        let rig = Arc::new(Rig::v6(2, 1).await?);
        let c = rig.crew(2).await?;
        for i in [CASTER, DEAD] {
            c.act(i, |b| {
                b.expect_teleport();
                Box::pin(async { Ok(()) })
            })
            .await?;
            let x = 6835 + i * 2;
            lines(&rig, &c, i, &[&format!("teleport 1 {x} 3305")]).await?;
        }
        // an Assist with a cheer stick (the Plim Stick, item 181) and Patience 4, Resurrection's prerequisite
        lines(
            &rig,
            &c,
            CASTER,
            &[
                "level assist 40",
                "createitem 181 1",
                &format!("skilllevel {SI_ASS_HEAL_PATIENCE} 4"),
            ],
        )
        .await?;
        c.act(CASTER, |b: &mut Bot| {
            Box::pin(async move {
                let stick = b.items().find(STICK).context("no stick")?.obj_id();
                Ok(b.equip(stick).await?)
            })
        })
        .await?;
        // PXP to pay for the gain (`m_nExp2 >= dwExp`)
        for _ in 0..10 {
            if pxp(&c).await? > 100 {
                break;
            }
            lines(&rig, &c, CASTER, &["addexp 2000000"]).await?;
        }
        let p0 = pxp(&c).await?;
        ensure!(p0 > 0, "no PXP to pay with");
        let (before, n0) = resurrection(&c).await?;
        println!("Resurrection {before:?}, PXP {p0}");

        lines(&rig, &c, DEAD, &["noundying"]).await?;
        lines(&rig, &c, CASTER, &[&format!("kill {}", Rig::name(DEAD))]).await?;
        ensure!(
            c.look(DEAD, |b| b.fight().vitals.dead).await?,
            "/kill did not kill"
        );

        // the cast alone gains nothing
        let target = Rig::name(DEAD);
        let r = c
            .act(CASTER, move |b: &mut Bot| {
                Box::pin(async move {
                    let t = b
                        .player_named(&target)
                        .context("the dead one is not in view")?;
                    Ok(b.use_skill(RESURRECTION, t.obj).await?)
                })
            })
            .await?;
        ensure!(r.accepted(), "the cast was refused: {r:?}");
        // the offer reaches the dead one after the cast time
        c.act(DEAD, |b: &mut Bot| {
            Box::pin(async move {
                Ok(b.wait_until(Duration::from_secs(10), |b| {
                    b.message_log()
                        .iter()
                        .any(|l| l.contains("ResurrectionMessage"))
                })
                .await?)
            })
        })
        .await?;
        let (cast, n1) = resurrection(&c).await?;
        ensure!(
            (cast, n1) == (before, n0),
            "the cast gained by itself: {before:?} -> {cast:?}"
        );

        // the dead one accepts: the caster gains
        c.act(DEAD, |b: &mut Bot| {
            Box::pin(async move {
                // the bot's fight mirror counts only lodestar and scroll revivals, so it is not asked here
                b.send(pb::ResurrectionOk {});
                Ok(b.run_frames(120).await?)
            })
        })
        .await?;
        c.wait(2).await?;
        let (after, n2) = resurrection(&c).await?;
        println!(
            "after the accept: Resurrection {after:?}, PXP {}",
            pxp(&c).await?
        );
        ensure!(
            n2 == n0 + 1 && after != before,
            "no skill EXP for the accepted Resurrection: {before:?} -> {after:?}"
        );
        Ok(())
    })
    .unwrap();
}
