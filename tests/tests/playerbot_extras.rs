//! The extras a playerbot gets at its first job change (`flyff_bot::playerbots::jobs::extra_for`) are looked up in the profile's own
//! item data: on v6 they are the ids the list held until session 40 (Iron Yoyo 380, Cron Staff 280, Cram Knuckle 330, Guard Shield
//! 2004); V15 has none of these four, so there each archetype must still find one of every kind it asks for. Lockstep v6 (V15 with
//! `FLYFF_BOT_PROFILE=v15`). Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use anyhow::{Result, ensure};
use flyff_bot::playerbots::jobs;
use flyff_bot::playerbots::names::Archetype;
use flyff_e2e::rig::{Rig, run_test};
use std::time::Duration;

#[test]
fn extras_of_the_profile() {
    run_test(60, run()).unwrap();
}

async fn run() -> Result<()> {
    let rig = Rig::v6(1, 0).await?;
    let mut b = rig.bot(0).await?;
    b.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    for a in Archetype::ALL {
        let extra = jobs::extra_for(&b.shared, a);
        let names: Vec<String> = extra
            .iter()
            .map(|(id, _)| {
                let name = b
                    .shared
                    .items()
                    .find(|r| r.id == *id)
                    .map(|r| r.name.clone());
                format!("{id} {}", name.unwrap_or_default())
            })
            .collect();
        println!("{a:?}: {names:?}");
        ensure!(
            extra.len() == jobs::extra_kinds_of(a).len(),
            "{a:?}: {extra:?} for the kinds {:?}",
            jobs::extra_kinds_of(a)
        );
        if !Rig::on_v15() {
            let want: &[u32] = match a {
                Archetype::Ranger | Archetype::Jester => &[380],
                Archetype::Elementor => &[280],
                Archetype::Billposter => &[330, 2004],
                Archetype::Knight => &[2004],
                _ => &[],
            };
            let got: Vec<u32> = extra.iter().map(|(id, _)| *id).collect();
            ensure!(got == want, "{a:?}: {got:?}, the 2006 list was {want:?}");
        }
    }
    Ok(())
}
