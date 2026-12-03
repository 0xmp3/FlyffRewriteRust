//! The guild ranking boards before v7 (`flyff_game::social::guild::ranking`): the answer at a banker, its names and order. The orders themselves are a
//! unit test of `flyff-game`. Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Context, Result, ensure};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Crew, Rig, run_test};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use std::sync::Arc;

async fn ask(c: &Crew, i: usize) -> Result<Option<pb::GuildRankNtf>> {
    c.act(i, |b: &mut Bot| {
        Box::pin(async move {
            b.clear_inbox();
            b.send(pb::GuildRankReq {});
            b.run_frames(30).await?;
            Ok(b.drain_inbox().into_iter().find_map(|(_, m)| match m {
                Msg::GuildRankNtf(n) => Some(n),
                _ => None,
            }))
        })
    })
    .await
}

async fn line(rig: &Rig, c: &Crew, i: usize, l: &str) -> Result<()> {
    let a = rig.as_bot(i, l).await?;
    ensure!(a["result"] == "ok", "/{l}: {a}");
    c.wait(1).await
}

/// Two guilds: "Poor" with a level 60 master, "Rich" with a level 20 one and the penya. Bot 0 stands at the banker.
async fn two_guilds(version: Option<i64>) -> Result<(Arc<Rig>, Crew)> {
    let rig = Arc::new(
        Rig::v6_with(2, 2, |o| {
            if let Some(v) = version {
                o.config_overrides
                    .push(("gameplay.game_version".to_owned(), toml::Value::Integer(v)));
            }
        })
        .await?,
    );
    let c = rig.crew(2).await?;
    for (i, job, name) in [(0, "Mercenary 20", "Rich"), (1, "Knight 60", "Poor")] {
        line(&rig, &c, i, &format!("level {job}")).await?;
        line(&rig, &c, i, &format!("createguild {name}")).await?;
    }
    line(&rig, &c, 0, "getgold 100000").await?;
    c.act(0, |b: &mut Bot| {
        Box::pin(async move {
            b.guild_contribute(5000).await?;
            Ok(b.run_frames(30).await?)
        })
    })
    .await?;
    Ok((rig, c))
}

async fn to_the_bank(rig: &Rig, c: &Crew) -> Result<()> {
    let (world, x, z) = rig.find("Juria").await?;
    c.act(0, |b: &mut Bot| {
        b.expect_teleport();
        Box::pin(async { Ok(()) })
    })
    .await?;
    line(rig, c, 0, &format!("teleport {world} {x:.0} {z:.0}")).await?;
    c.wait(3).await
}

#[test]
fn the_boards_at_a_banker() {
    run_test(90, async {
        let (rig, c) = two_guilds(None).await?;
        to_the_bank(&rig, &c).await?;
        let n = ask(&c, 0).await?.context("no answer at the banker")?;
        ensure!(n.boards.len() == 8, "{} boards", n.boards.len());
        let names =
            |b: usize| -> Vec<&str> { n.boards[b].rows.iter().map(|r| r.guild.as_str()).collect() };
        ensure!(names(5) == ["Rich", "Poor"], "penya: {:?}", names(5));
        ensure!(names(6) == ["Poor", "Rich"], "level: {:?}", names(6));
        let first = &n.boards[6].rows[0];
        ensure!(
            first.avg_level == 60 && first.master == Rig::name(1),
            "{first:?}"
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn not_from_v7() {
    run_test(90, async {
        let (rig, c) = two_guilds(Some(15)).await?;
        to_the_bank(&rig, &c).await?;
        ensure!(ask(&c, 0).await?.is_none(), "an answer at version 15");
        Ok(())
    })
    .unwrap();
}
