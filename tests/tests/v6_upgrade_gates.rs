//! The upgrade packets of later versions are not dispatched before their version (review part 4, I1; V15
//! `WorldServer/DPSrvr.cpp:275-291`): here `REMVOE_ATTRIBUTE` (from v10), which takes 100 000 penya and clears an element.
//! On v6 a raw request changes nothing; with `game_version = 15` the same request pays and clears.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Context, Result, ensure};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_proto::pb;

/// The Blink Sword (level 15): takes an element.
const SWORD: u32 = 31;

/// The penya a raw `RemoveAttributeReq` on a fire +3 sword in the bag costs.
async fn remove_cost(version: u32) -> Result<i64> {
    let v = toml::Value::Integer(version.into());
    let v = ("gameplay.game_version".to_owned(), v);
    let rig = Rig::v6_with(1, 1, |o| o.config_overrides.push(v)).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "getgold 1000000", 30).await?;
    gm(&mut b, &format!("createitem {SWORD} 1"), 30).await?;
    let sword = b
        .items()
        .all()
        .find(|i| i.item_id() == SWORD)
        .context("no sword")?
        .obj_id();
    gm(&mut b, &format!("ritem {sword} 1 3 0"), 30).await?;
    let had = b.items().gold();
    b.send(pb::RemoveAttributeReq { item_obj_id: sword });
    b.run_frames(40).await?;
    Ok(had - b.items().gold())
}

#[test]
fn not_before_v10() {
    run_test(60, async {
        let paid = remove_cost(6).await?;
        ensure!(paid == 0, "v6 took {paid} penya for an element removal");
        Ok(())
    })
    .unwrap();
}

#[test]
fn from_v10() {
    run_test(60, async {
        let paid = remove_cost(15).await?;
        ensure!(paid == 100_000, "V15 took {paid}, expected 100 000");
        Ok(())
    })
    .unwrap();
}
