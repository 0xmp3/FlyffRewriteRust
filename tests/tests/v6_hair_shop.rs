//! The price of the hair shop before v8 (`flyff_rules::item::hair_cost`, v5 `CMover::GetHairCost`): 2 500 for the styles 1 to 5, 4 000 for the
//! others, 13 penya a colour step up and 7 a step down; from v8 on 2 000 000 and 4 000 000.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Result, ensure};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_proto::pb;

/// What the server takes for this look.
async fn pay(b: &mut Bot, hair: u32, [r, g, b_]: [u32; 3]) -> Result<i64> {
    let had = b.items().gold();
    b.send(pb::SetHairReq {
        hair,
        r,
        g,
        b: b_,
        use_coupon: false,
    });
    b.run_frames(40).await?;
    Ok(had - b.items().gold())
}

async fn prices(version: u32, want: [i64; 5]) -> Result<()> {
    let v = toml::Value::Integer(version.into());
    let v = ("gameplay.game_version".to_owned(), v);
    let rig = Rig::v6_with(1, 1, |o| o.config_overrides.push(v)).await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "getgold 50000000", 30).await?;
    // a known colour first (200 each), its price does not matter; every later one is compared with it
    pay(&mut b, 0, [200, 200, 200]).await?;
    let got = [
        pay(&mut b, 0, [200, 200, 200]).await?, // nothing new
        pay(&mut b, 4, [200, 200, 200]).await?, // the fifth style
        pay(&mut b, 5, [200, 200, 200]).await?, // the sixth
        pay(&mut b, 5, [210, 200, 190]).await?, // ten up, ten down
        pay(&mut b, 1, [210, 200, 190]).await?, // the second style
    ];
    ensure!(got == want, "{got:?}, expected {want:?}");
    Ok(())
}

#[test]
fn before_v8() {
    run_test(60, prices(6, [0, 2_500, 4_000, 130 + 70, 2_500])).unwrap();
}

#[test]
fn from_v8() {
    let want = [0, 2_000_000, 2_000_000, 4_000_000, 2_000_000];
    run_test(60, prices(15, want)).unwrap();
}
