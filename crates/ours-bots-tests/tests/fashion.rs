//! Tests: costumes (#214), with VS19's data. The behaviour does nothing yet; the settings for it are there.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common::start;
use flyff_rules::names::NameLimits;
use ours_bots::body::Parts;
use ours_bots::brain::Shared;
use ours_bots::host::BotHost;
use ours_bots::host::config::Config;
use ours_bots::host::run::Hunters;
use ours_bots::host::status::Status;
use ours_bots::types::Finery;
use ours_bots::world::grounds::Grounds;
use ours_bots::world::path::Maps;
use std::time::Duration;

/// What the host was started with is what the brains go by, and what the admin panel changes while the bots run.
#[test]
fn the_settings_reach_the_brains() {
    let Some(s) = start() else { return };
    let data = s.handle().data();
    let hunters =
        Hunters::make_with(move || Shared::new(data, Maps::default(), Grounds::default())).unwrap();
    let finery = Finery {
        costumes: false,
        maxed: 33,
        ..Finery::default()
    };
    let config = Config {
        on: true,
        count: 1,
        finery,
        ..Config::default()
    };
    let parts = Parts::of(&s, None);
    let (limits, brains) = (NameLimits::default(), hunters.clone().brains());
    let host = BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap();
    let until = |wanted: Finery| {
        for _ in 0..3000 {
            if hunters.shared().is_some_and(|s| s.finery() == wanted) {
                return;
            }
            s.step(1).unwrap();
            std::thread::sleep(Duration::from_millis(3));
        }
        panic!("{:?}", hunters.shared().map(|s| s.finery()));
    };
    until(finery);
    let status = Status::of(s.home()).expect("it runs");
    let other = Finery {
        costumes_high: 50,
        ..Finery::default()
    };
    status.apply(&Config {
        finery: other,
        ..status.config()
    });
    until(other);
    assert_eq!(status.config().finery, other);
    drop(status);
    host.stop();
}
