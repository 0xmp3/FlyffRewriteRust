//! `event::weather`: the weather effect toggle (Plan/22 §17.5, WP-EVENT-22; Plan/15 §17.2).
//!
//! The original's `CEnvironment` worker (`_Common/Environment.cpp:162-245`) wakes once a minute on the Core server.
//! Without a GM `authority` flag it rolls a 50 % chance (`random( 10 ) < 5`) every time its 60-minute `CTimer` has run
//! out: a result ON arms the timer, a result OFF does not (so an OFF is re-rolled every minute and the effect is on
//! about 98 % of the time, owner note R10: KEEP). A GM's `/FallRain` sets the authority flag and the effect without a
//! message; the next worker run releases the authority, arms the timer and broadcasts `Environment`; `/StopRain`
//! clears the authority and the effect and broadcasts at once. This port keeps those rules in [`WeatherService`] and
//! the P10 job [`minute`]:
//!
//! * the effect and its title are the single copy in `Worlds.environment` (the join step, the world change and the
//!   admin query read it; `world::environment` owns the messages and the broadcast helpers); `authority` and the
//!   hold live here (memory only, a restart forgets them: the timer starts expired);
//! * every change of the effect also writes `EventModifiers::weather_effect` (22 §4.3), which switches the
//!   `lua_weather_exp` factor into the EXP composition (the shipped Event.lua has none, so the factor is 1.0);
//! * the clock is `ctx.clock.game_ms` (PL-012: the tick-derived game clock replaces `timeGetTime` for in-game
//!   timers, which `CTimer` is): P10 runs every 900 ticks = exactly 60 000 ms, so a hold set at run k ends at run
//!   k+60 and a jump of the wall clock neither shortens nor stretches it;
//! * the roll is ONE draw of the `event` stream per rolling run (the CRT `rand() % 10` of the original, Plan §2.9).
//!
//! The functions [`fall_rain`] and [`stop_rain`] are the whole interface of the GM commands `/frain` and `/sr` and of
//! the admin console switch (task gm-broadcast); `/fs` and `/ss` (`FallSnow`, `StopSnow`) change nothing and have no
//! function here.

use crate::ctx::{GameCtx, Services};
use crate::world::environment;
use flyff_common::GameMs;
use flyff_common::rng::GameRng;

/// `MIN(60)`: the hold after an ON result or a released authority (`CTimer::Set( MIN( 60 ), TRUE )`).
pub const HOLD_MS: u64 = 3_600_000;

/// The odds of the roll: `random( 10 ) < 5`.
const ROLL_RANGE: u32 = 10;
/// A roll below this value switches the effect on.
const ROLL_ON_BELOW: u32 = 5;

/// What the weather service has done since the start (tests, the soak and a future `/metrics` series; nothing grows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeatherStats {
    /// Draws of the `event` stream made by [`minute`].
    pub rolls: u64,
    /// Effect changes OFF to ON made by a roll.
    pub switched_on: u64,
    /// Effect changes ON to OFF made by a roll.
    pub switched_off: u64,
    /// Runs of [`minute`] that released a GM authority (step 1).
    pub authority_releases: u64,
    /// Every `Environment` this service sent, including the one of [`stop_rain`].
    pub broadcasts: u64,
}

/// The authority flag, the hold timer and the counters of the weather toggle (22 §17.5). `Default` is the state of a
/// fresh server: no authority and a hold that has already run out, so the first P10 run rolls.
#[derive(Clone, Debug, Default)]
pub struct WeatherService {
    /// A GM forced the effect (`/FallRain`) and the next run has not released it yet (`m_bAuthority`).
    authority: bool,
    /// The game time from which a roll may happen again (`CTimer::m_endTime`); `GameMs(0)` = expired.
    hold_until: GameMs,
    stats: WeatherStats,
}

impl WeatherService {
    /// A GM-forced effect that the next P10 run still has to release.
    pub fn authority(&self) -> bool {
        self.authority
    }

    /// The game time (`TickClock::game_ms`) before which no roll happens; `GameMs(0)` while the timer is expired.
    pub fn hold_until(&self) -> GameMs {
        self.hold_until
    }

    /// The counters.
    pub fn stats(&self) -> WeatherStats {
        self.stats
    }
}

/// P10 `weather_minute` (22 §2.3, §17.5), every 900 ticks from tick 421: `CEnvironment::Worker` once.
///
/// 1. With the authority flag: when the effect is on, release the authority, arm the hold and broadcast
///    `Environment` (unconditionally: the original calls `SendEnvironmentEffect()` without comparing); the run ends
///    here either way, an authority blocks the roll.
/// 2. Else, when the hold has run out (`now >= hold_until`, `CTimer::Over`): ONE draw decides the effect. ON arms
///    the hold, OFF leaves it expired. `Environment` is sent only when the effect changed.
pub fn minute(s: &mut Services, ctx: &mut GameCtx<'_>) {
    if crate::world::ours_weather::minute(s, ctx) {
        return; // ours: [weather] mode = "ours" runs our schedule instead of the roll
    }
    let now = ctx.clock.game_ms;
    if s.event.weather.authority {
        if ctx.worlds.environment.effect {
            s.event.weather.authority = false;
            s.event.weather.hold_until = GameMs(now.0.saturating_add(HOLD_MS));
            s.event.weather.stats.authority_releases += 1;
            announce(s, ctx, true);
        }
        return;
    }
    if now < s.event.weather.hold_until {
        return;
    }
    let was_on = ctx.worlds.environment.effect;
    let on = ctx.rng.event().random_below(ROLL_RANGE) < ROLL_ON_BELOW;
    s.event.weather.stats.rolls += 1;
    if on {
        s.event.weather.hold_until = GameMs(now.0.saturating_add(HOLD_MS));
    }
    if on == was_on {
        return;
    }
    if on {
        s.event.weather.stats.switched_on += 1;
    } else {
        s.event.weather.stats.switched_off += 1;
    }
    announce(s, ctx, on);
}

/// `/FallRain` (`OnFallRain`): the authority flag and the effect on, with NO message; the next [`minute`] run
/// broadcasts `Environment{true}` and releases the authority. The hold is not touched. The caller checked the GM
/// rank (or the admin capability); a second call changes nothing.
pub fn fall_rain(s: &mut Services, ctx: &mut GameCtx<'_>) {
    if crate::world::ours_weather::fall_rain(s, ctx) {
        return; // ours: rain now in our weather mode
    }
    s.event.weather.authority = true;
    let title = title_now(s, ctx);
    environment::fall_rain(ctx, title);
    s.event.lua_events.set_weather_effect(true);
    tracing::info!("weather effect forced on (GM authority); announced by the next weather run");
}

/// `/StopRain` (`OnStopRain`): the authority flag and the effect off, then one `Environment{false}` to every
/// in-world session in the same tick (also when the effect was off already). The hold is not touched: a natural ON
/// period's timer keeps running and the roll resumes when it has run out.
pub fn stop_rain(s: &mut Services, ctx: &mut GameCtx<'_>) {
    if crate::world::ours_weather::stop_rain(s, ctx) {
        return; // ours: clear now in our weather mode
    }
    s.event.weather.authority = false;
    environment::stop_rain(ctx);
    s.event.lua_events.set_weather_effect(false);
    s.event.weather.stats.broadcasts += 1;
    tracing::info!("weather effect stopped (GM)");
}

/// The effect change of a roll or a release: the title is read now (a missing `GetWeatherEventTitle` is the shipped
/// state, KQ-11, and gives `""`), the effect and the cached modifier follow in the same call, then one `Environment`
/// goes to every in-world session.
fn announce(s: &mut Services, ctx: &mut GameCtx<'_>, on: bool) {
    let title = if on { title_now(s, ctx) } else { String::new() };
    environment::set_effect(ctx.worlds, on, title);
    s.event.lua_events.set_weather_effect(on);
    environment::broadcast_environment(ctx);
    s.event.weather.stats.broadcasts += 1;
    tracing::info!(effect = on, "weather effect changed");
}

/// `GetWeatherEventTitle()` of the running Event.lua, `""` when the script has none.
fn title_now(s: &Services, ctx: &GameCtx<'_>) -> String {
    s.event
        .lua_events
        .scripts(ctx.lua, ctx.data)
        .weather_title()
        .unwrap_or_default()
}
