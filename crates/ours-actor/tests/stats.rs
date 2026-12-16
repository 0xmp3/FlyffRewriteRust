//! The stats module: spend points on several stats, raise one, and the refusals. VS19 data; run with BOTH
//! `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use common::{must, start};
use ours_actor::Actor;
use ours_actor::systems::{gm, stats};

#[test]
fn spend_raise_and_refusals() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActStat"));
    // a new Vagrant has no points: both ways are refused
    assert!(stats::raise(&mut a, stats::STR).is_err());
    let e = stats::spend(&mut a, [1, 0, 0, 0]).unwrap_err();
    assert!(
        e.why.contains("refused") || e.why.contains("Timeout"),
        "{e}"
    );

    must(gm::line(&mut a, "/lv mercenary 20"));
    let pts = must(a.detail()).stat_points;
    assert!(pts >= 6, "no stat points at level 20: {pts}");
    let r = must(stats::spend(&mut a, [3, 2, 1, 0]));
    assert_eq!(
        r.diff.value("stat_points"),
        Some((pts.into(), (pts - 6).into())),
        "{}",
        r.to_json()
    );
    let (s0, s1) = r.diff.value("str").unwrap();
    assert_eq!(s1 - s0, 3, "{}", r.to_json());
    let r = must(stats::raise(&mut a, stats::DEX));
    let (d0, d1) = r.diff.value("dex").unwrap();
    assert_eq!(d1 - d0, 1, "{}", r.to_json());
    // more than is left
    let left = i32::try_from(must(a.detail()).stat_points).unwrap();
    assert!(stats::spend(&mut a, [left + 1, 0, 0, 0]).is_err());
}
