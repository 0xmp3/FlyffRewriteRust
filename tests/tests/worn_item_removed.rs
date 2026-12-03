//! A worn item that is deleted (the last arrow, a broken ride, `/InvenClear`) goes through the bag first, as in the original
//! (`CMover::RemoveItemId`): the client does the same, and both must agree on the bag slots afterwards. Any version; needs
//! `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Result, ensure};
use flyff_e2e::bot::{Bot, LeaveMode};
use flyff_e2e::rig::{Rig, gm, run_test};

/// The bag as the player sees it: `(slot, object, item)`.
fn bag(b: &Bot) -> Vec<(usize, u32, u32)> {
    let mut v: Vec<_> = b
        .items()
        .bag()
        .iter()
        .map(|(s, i)| (*s, i.obj_id(), i.item_id()))
        .collect();
    v.sort_unstable();
    v
}

#[test]
fn the_bag_is_the_same_after_a_relog() {
    run_test(60, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        let worn = b.items().equipped().len();
        ensure!(worn > 0, "a new character wears its first clothes");
        gm(&mut b, "InvenClear", 60).await?;
        ensure!(b.items().equipped().is_empty(), "still worn");
        // more than the worn pieces: every entry that moved is used again
        for item in [21, 515, 502, 2801, 3200, 2531, 3207, 2950] {
            gm(&mut b, &format!("createitem {item} 1"), 20).await?;
        }
        let seen = bag(&b);
        b.leave(LeaveMode::CharSelect).await?;
        b.enter_world().await?;
        ensure!(seen == bag(&b), "before {seen:?}, after {:?}", bag(&b));
        ensure!(seen.len() == 8, "eight items: {seen:?}");
        Ok(())
    })
    .unwrap();
}
