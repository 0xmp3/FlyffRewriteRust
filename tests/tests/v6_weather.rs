//! The weather of the versions before v7 (v5 `CEnvironment::Worker`, `OnFallRain` ..): the server's half, the messages the clients get. The rolls
//! themselves are unit tests of `flyff-game` (`event/weather.rs`). Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use anyhow::{Result, ensure};
use flyff_common::defs::define::{SEASON_SUMMER, SEASON_WINTER};
use flyff_e2e::bot::{Bot, LeaveMode};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_proto::pb::server_msg::Msg;

/// The weather messages since the last call: `(season, effect)` after each of them.
#[derive(Default)]
struct Weather {
    season: i32,
    effect: bool,
}

impl Weather {
    fn read(&mut self, b: &mut Bot) -> usize {
        let mut n = 0;
        for (_, m) in b.drain_inbox() {
            match m {
                Msg::EnvironmentAll(m) => self.season = m.season,
                Msg::Environment(m) => self.effect = m.effect,
                _ => continue,
            }
            n += 1;
        }
        n
    }
}

async fn minutes(b: &mut Bot, n: u64) -> Result<()> {
    b.run_frames(n * 3600).await?;
    Ok(())
}

#[test]
fn a_gm_makes_rain_and_snow() {
    run_test(60, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        let mut w = Weather::default();
        w.read(&mut b);
        ensure!(!w.effect, "weather at the start");

        gm(&mut b, "FallRain", 30).await?;
        minutes(&mut b, 1).await?;
        w.read(&mut b);
        ensure!(
            w.effect && w.season == SEASON_SUMMER as i32,
            "no rain: {} {}",
            w.effect,
            w.season
        );

        gm(&mut b, "fs", 30).await?;
        minutes(&mut b, 1).await?;
        w.read(&mut b);
        ensure!(
            w.effect && w.season == SEASON_WINTER as i32,
            "no snow: {} {}",
            w.effect,
            w.season
        );

        // a GM's weather does not end by itself, and who joins sees it
        minutes(&mut b, 12).await?;
        b.leave(LeaveMode::CharSelect).await?;
        b.clear_inbox();
        let mut joined = Weather::default();
        b.enter_world().await?;
        b.run_frames(30).await?;
        joined.read(&mut b);
        ensure!(
            joined.effect && joined.season == SEASON_WINTER as i32,
            "the join: {} {}",
            joined.effect,
            joined.season
        );

        gm(&mut b, "StopRain", 30).await?;
        joined.read(&mut b);
        ensure!(!joined.effect, "StopRain did not end the snow at once");
        Ok(())
    })
    .unwrap();
}

/// Version 15 with the v6 switch (`gameplay.v6_weather`, the plan of 2026-12-12): the weather runs as before v7.
#[test]
fn v15_with_the_v6_switch() {
    run_test(60, async {
        let rig = Rig::v6_with(1, 1, |o| {
            o.config_overrides.extend([
                ("gameplay.game_version".to_owned(), toml::Value::Integer(15)),
                ("gameplay.v6_weather".to_owned(), toml::Value::Boolean(true)),
            ]);
        })
        .await?;
        let mut b = rig.bot(0).await?;
        let mut w = Weather::default();
        w.read(&mut b);
        gm(&mut b, "FallRain", 30).await?;
        minutes(&mut b, 1).await?;
        w.read(&mut b);
        ensure!(
            w.effect && w.season == SEASON_SUMMER as i32,
            "no rain: {} {}",
            w.effect,
            w.season
        );
        Ok(())
    })
    .unwrap();
}

/// From v7 on nothing changes: the timer sends nothing, the commands are refused (without the v6 switch, which
/// `FLYFF_V6_PRESET` turns on).
#[test]
fn not_from_v7() {
    run_test(60, async {
        let version = ("gameplay.game_version".to_owned(), toml::Value::Integer(15));
        let switch = (
            "gameplay.v6_weather".to_owned(),
            toml::Value::Boolean(false),
        );
        let rig = Rig::v6_with(1, 1, |o| o.config_overrides.extend([version, switch])).await?;
        let mut b = rig.bot(0).await?;
        let mut w = Weather::default();
        w.read(&mut b);
        gm(&mut b, "FallRain", 30).await?;
        minutes(&mut b, 2).await?;
        let n = w.read(&mut b);
        ensure!(
            n == 0 && !w.effect && w.season == 0,
            "{n} weather messages, {} {}",
            w.effect,
            w.season
        );
        Ok(())
    })
    .unwrap();
}
