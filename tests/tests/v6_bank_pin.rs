//! The bank PIN of a new character (`flyff_rules::pin::creation_pin`): before v15 creation asks for none, the first visit to the bank sets
//! it (v5 `OnOpenBankWnd`, `OnChangeBankPass`). Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Context, Result, ensure};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Rig, gm, run_test};
use std::time::Duration;

/// A bot beside the banker Juria. Its creation request carries the PIN "1234" in both versions.
async fn at_the_bank(rig: &Rig) -> Result<Bot> {
    let (world, x, z) = rig.find("Juria").await?;
    let mut b = rig.bot(0).await?;
    b.expect_teleport();
    gm(&mut b, &format!("teleport {world} {x:.0} {z:.0}"), 10).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    b.run_frames(60).await?;
    Ok(b)
}

#[test]
fn the_first_visit_sets_it() {
    run_test(60, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = at_the_bank(&rig).await?;
        let w = b.bank_open().await?.context("the bank does not answer")?;
        ensure!(w.mode == 0, "it must ask for a new PIN: {w:?}");
        ensure!(
            !b.bank_change_pin("1234", "5678").await?,
            "the PIN sent at creation counts"
        );
        ensure!(b.bank_change_pin("0000", "5678").await?, "not changed");
        ensure!(b.bank_confirm("5678").await?, "the new PIN is refused");
        b.bank_close().await?;
        let w = b.bank_open().await?.context("no second answer")?;
        ensure!(w.mode == 1, "it must ask for the PIN now: {w:?}");
        Ok(())
    })
    .unwrap();
}

#[test]
fn v15_takes_it_from_creation() {
    run_test(60, async {
        let version = ("gameplay.game_version".to_owned(), toml::Value::Integer(15));
        let rig = Rig::v6_with(1, 1, |o| o.config_overrides.push(version)).await?;
        let mut b = at_the_bank(&rig).await?;
        let w = b.bank_open().await?.context("the bank does not answer")?;
        ensure!(w.mode == 1, "it must ask for the PIN: {w:?}");
        ensure!(b.bank_confirm("1234").await?, "the PIN of the creation");
        Ok(())
    })
    .unwrap();
}
