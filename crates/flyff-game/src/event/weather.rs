//! `event::weather`: the weather timer (Plan/22 §17.5, WP-EVENT-22).
//!
//! **Before v7** (`gameplay.game_version`, the v6 profile) the rules of v5's `CEnvironment::Worker` (`_Common/Environment.cpp`, the Core server's
//! one-minute thread): December to February it can snow, in the other months it can rain. Once a minute 5 in 1440 starts it; it lasts at least
//! 10 minutes, then the same roll decides each minute whether it goes on. The first 10 minutes after a start are dry. The calendar is the real one
//! (`server.timezone`). A GM's `/FallRain` and `/FallSnow` stop the rolls and show with the next run; `/StopRain` and `/StopSnow` end the weather at
//! once and let the rolls go on.
//!
//! The wire knows only an effect and a season, so rain is sent as summer and snow as winter (`world::environment`).
//!
//! **From v7** nothing runs yet (the timer of the `__ENVIRONMENT_EFFECT` versions is not ported; with the shipped `EnvironmentEffect.txt` no season
//! has a weather anyway).

use crate::ctx::{GameCtx, Services};
use crate::world::environment;
use flyff_common::defs::define::{SEASON_SUMMER, SEASON_WINTER};
use flyff_common::rng::GameRng;
use flyff_rules::combat::x_random;
use flyff_rules::skill_exp::V7;

/// `MIN( 10 )`: the shortest weather, and the dry time after a start (`CTimer::Set` in the constructor).
const HOLD_MS: u64 = 600_000;
/// `random( 1440 ) < 5`, once a minute.
const ROLL_RANGE: u32 = 1440;
const ROLL_ON_BELOW: u32 = 5;

/// The state of the weather timer (memory only, as in the original).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeatherTimer {
    /// `m_Authority`: a GM set the weather, no rolls.
    authority: bool,
    /// The weather that runs was rolled at this game time.
    since_ms: u64,
}

/// `12 == nMonth || 1 == nMonth || 2 == nMonth`.
fn snows_in(month: u8) -> bool {
    matches!(month, 12 | 1 | 2)
}

fn season_of(snow: bool) -> u32 {
    if snow { SEASON_WINTER } else { SEASON_SUMMER }
}

/// The roll of one minute: the weather from now on, `None` while the timer holds.
fn roll(t: &mut WeatherTimer, now_ms: u64, rng: &mut dyn GameRng) -> Option<bool> {
    if now_ms.saturating_sub(t.since_ms) < HOLD_MS {
        return None;
    }
    let on = x_random(rng, ROLL_RANGE) < ROLL_ON_BELOW;
    if on {
        t.since_ms = now_ms;
    }
    Some(on)
}

/// The weather rules of this module apply.
pub fn runs(ctx: &GameCtx<'_>) -> bool {
    ctx.cfg.rules.gameplay.game_version < V7
}

/// P10 `event::weather::minute` (22 §2.3, §17.5): the weather effect roll and the authority handling.
pub fn minute(_s: &mut Services, ctx: &mut GameCtx<'_>) {
    if !runs(ctx) {
        return;
    }
    let timer = ctx.worlds.environment.timer;
    if timer.authority {
        // the GM's weather is sent again every minute (the first time with this run)
        if ctx.worlds.environment.effect {
            environment::broadcast_weather(ctx);
        }
        return;
    }
    let now = ctx.clock.game_ms.0;
    let Some(on) = roll(&mut ctx.worlds.environment.timer, now, ctx.rng.event()) else {
        return;
    };
    let season = Some(season_of(snows_in(ctx.clock.local.month)));
    let changed =
        on != ctx.worlds.environment.effect || (on && season != ctx.worlds.environment.season);
    ctx.worlds.environment.season = season;
    environment::set_effect(ctx.worlds, on, String::new());
    if changed {
        environment::broadcast_weather(ctx);
    }
}

/// `OnFallRain` / `OnFallSnow`: the GM's weather, which the next [`minute`] sends.
pub fn fall(ctx: &mut GameCtx<'_>, snow: bool) {
    ctx.worlds.environment.timer.authority = true;
    ctx.worlds.environment.season = Some(season_of(snow));
    environment::fall_rain(ctx, String::new());
}

/// `OnStopRain` / `OnStopSnow`: both end any weather at once.
pub fn stop(ctx: &mut GameCtx<'_>) {
    ctx.worlds.environment.timer.authority = false;
    environment::stop_rain(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_snows_from_december_to_february() {
        let snow: Vec<u8> = (1..=12).filter(|m| snows_in(*m)).collect();
        assert_eq!(snow, [1, 2, 12]);
    }

    /// 1000 days of minutes: dry at first, every weather at least 10 minutes, and about 5 a day.
    #[test]
    fn the_rolls_of_v5() {
        let mut rng = flyff_common::rng::Pcg32Rng::new(7, 1);
        let mut t = WeatherTimer::default();
        let (mut on, mut began, mut starts, mut first) = (false, 0, 0, None);
        for minute in 1..=1_440_000_u64 {
            let Some(now) = roll(&mut t, minute * 60_000, &mut rng) else {
                continue;
            };
            if now && !on {
                (began, starts) = (minute, starts + 1);
                first.get_or_insert(minute);
            }
            if on && !now {
                assert!(minute - began >= 10, "{} minutes", minute - began);
            }
            on = now;
        }
        assert!(first.is_some_and(|m| m >= 10), "{first:?}");
        assert!((4500..5300).contains(&starts), "{starts} in 1000 days");
    }
}
