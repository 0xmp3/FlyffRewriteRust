//! The PXP contribution to a guild before v7 (v5 `CDPSrvr::OnGuildContribution`): only a full PXP bar, for one point, and it empties the bar.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Context, Result, ensure};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_proto::pb;

/// The guild's points, the points of the bot, the guild's level.
fn points(b: &Bot) -> Result<(u32, u32)> {
    let g = b.guild().own.as_ref().context("no guild")?;
    let mine = g.members.values().next().context("no member")?.give_pxp;
    Ok((g.pxp, mine))
}

async fn give(b: &mut Bot) -> Result<()> {
    b.send(pb::GuildContributionReq {
        gold: 0,
        item_flag: false,
        pxp: true,
    });
    Ok(b.run_frames(30).await?)
}

async fn member(rig: &Rig) -> Result<Bot> {
    let mut b = rig.bot(0).await?;
    gm(&mut b, "level Mercenary 20", 30).await?;
    gm(&mut b, "createguild PxpTest", 60).await?;
    ensure!(points(&b)? == (0, 0), "a new guild: {:?}", points(&b)?);
    Ok(b)
}

#[test]
fn a_full_bar_is_one_point() {
    run_test(60, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = member(&rig).await?;
        give(&mut b).await?;
        ensure!(points(&b)? == (0, 0), "an empty bar counts");
        // the EXP fills the PXP bar first
        gm(&mut b, "addexp 2000", 30).await?;
        give(&mut b).await?;
        ensure!(points(&b)? == (1, 1), "the full bar: {:?}", points(&b)?);
        give(&mut b).await?;
        ensure!(points(&b)? == (1, 1), "the bar was not emptied");
        Ok(())
    })
    .unwrap();
}

#[test]
fn not_from_v7() {
    run_test(60, async {
        let version = ("gameplay.game_version".to_owned(), toml::Value::Integer(15));
        // without the v6 switch (`FLYFF_V6_PRESET` turns it on)
        let switch = (
            "gameplay.v6_skill_exp".to_owned(),
            toml::Value::Boolean(false),
        );
        let rig = Rig::v6_with(1, 1, |o| o.config_overrides.extend([version, switch])).await?;
        let mut b = member(&rig).await?;
        gm(&mut b, "addexp 2000", 30).await?;
        give(&mut b).await?;
        ensure!(points(&b)? == (0, 0), "{:?}", points(&b)?);
        Ok(())
    })
    .unwrap();
}
