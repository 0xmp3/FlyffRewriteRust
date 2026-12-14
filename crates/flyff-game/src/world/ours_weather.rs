//! Ours, not upstream's: the game-thread side of the weather source (`ours-weather`; `Documents\Flyff\notes\weather.md`).
//!
//! With `[weather] mode = "ours"` in `<home>/ours.toml` the minute job (`event::weather::minute`) runs [`minute`] instead
//! of upstream's roll, and the GM's `/frain` and `/sr` force rain and clear. A new weather goes to every in-world player
//! through upstream's existing messages: `EnvironmentAll{season}` (summer = rain, winter = snow, none) and
//! `Environment{effect}`; a joining player gets the same season ([`season_at_join`]). The effect also drives the event
//! modifier upstream ties to the weather (`lua_weather_exp`, 1.0 with the shipped Event.lua), as a roll would.
//!
//! In `"game"` mode (the default) or without the shared state (unit tests) every function here does nothing and
//! returns `false` / `None`: upstream's weather runs as it is.
//!
//! Hooks (each marked `ours:`): `pub mod ours_weather` and two fields in `world/mod.rs`, one line in `tick.rs`, three
//! in `event/weather.rs`, one in `world/join.rs`, one in `flyff-server/src/wiring.rs`.

use crate::ctx::{GameCtx, Services};
use crate::outbox::Audience;
use crate::world::environment;
use ::ours_weather::{Mode, Preset, Shared};
use flyff_common::ObjId;
use flyff_common::rng::GameRng;
use flyff_proto::pb;
use std::sync::Arc;

fn ours(ctx: &GameCtx<'_>) -> Option<Arc<Shared>> {
    ctx.worlds
        .ours_weather
        .as_ref()
        .filter(|w| w.mode() == Mode::Ours)
        .cloned()
}

/// The minute job: `true` when our schedule ran (upstream's roll is then skipped).
pub fn minute(s: &mut Services, ctx: &mut GameCtx<'_>) -> bool {
    let Some(w) = ours(ctx) else {
        return false;
    };
    let mut draw = |n: u32| ctx.rng.event().random_below(n.max(1));
    if let Some(p) = w.minute(&mut draw) {
        announce(s, ctx, p);
    }
    true
}

/// `/frain` in our mode: rain now for 20 minutes, announced at once. `true` when handled.
pub fn fall_rain(s: &mut Services, ctx: &mut GameCtx<'_>) -> bool {
    force_now(s, ctx, Preset::Rain, 20)
}

/// `/sr` in our mode: clear now (the schedule goes on from a short clear spell). `true` when handled.
pub fn stop_rain(s: &mut Services, ctx: &mut GameCtx<'_>) -> bool {
    force_now(s, ctx, Preset::Clear, 30)
}

fn force_now(s: &mut Services, ctx: &mut GameCtx<'_>, p: Preset, minutes: u32) -> bool {
    let Some(w) = ours(ctx) else {
        return false;
    };
    w.set_now(p, minutes);
    announce(s, ctx, p);
    true
}

/// The first weather kind of our admin command (upstream's `SetWeather.kind` uses 0 clear, 1 rain, 2 snow): kind
/// `OURS_KIND_BASE + Preset::index()` forces that weather (`PUT /admin/api/ours/weather`, sent as upstream's recorded
/// admin input so the game thread changes the weather, never an HTTP thread).
pub const OURS_KIND_BASE: u8 = 16;

/// The admin command's kind for `p`.
pub fn admin_kind(p: Preset) -> u8 {
    OURS_KIND_BASE + p.index()
}

/// Upstream's `SetWeather` (one `ours:` line in `admin/actions/world.rs`): our kinds force that weather now and announce
/// it; `None` for upstream's kinds (they go on to `fall_rain` / `stop_rain`, which our mode also handles).
pub fn admin_set_weather(
    s: &mut Services,
    ctx: &mut GameCtx<'_>,
    kind: u8,
) -> Option<crate::input::AdminOutput> {
    use crate::input::AdminOutput;
    let index = kind.checked_sub(OURS_KIND_BASE)?;
    let Some(p) = Preset::ALL.get(usize::from(index)).copied() else {
        return Some(AdminOutput::Done { affected: 0 });
    };
    if !force_now(s, ctx, p, p.forced_minutes()) {
        return Some(AdminOutput::Done { affected: 0 });
    }
    Some(AdminOutput::Done { affected: 1 })
}

/// `EnvironmentAll` for a joining player in our mode: the season the players in world hold (after a rain it stays rain's
/// while the effect is off, so a later rain that only switches the effect on starts for the joiner too); `None`: upstream's
/// season table.
pub fn season_at_join(worlds: &crate::world::Worlds) -> Option<pb::EnvironmentAll> {
    let w = worlds
        .ours_weather
        .as_ref()
        .filter(|w| w.mode() == Mode::Ours)?;
    Some(pb::EnvironmentAll {
        season: w.announced_season(),
    })
}

/// Tells every in-world player. The game's client does not see the messages one by one: their handlers only write its store,
/// and once per frame it reads the latest season and effect and applies the season FIRST, then the effect (`weatherSim.ts`
/// `WeatherController.input`); it turns the weather off by "the kind of the season it holds, off" (`OnEnvironmentEffect`).
/// So a season must never change in the same announcement as an effect that ends: messages of one tick land in one frame, the
/// season goes first whatever the order on the wire, and the client tries to switch off the wrong kind (the user, 2026-12-15:
/// after `/frain` then `/sr` the splashes went on, also after a first fix that only reordered the messages).
///
/// * the effect ends: only `Environment{off}`; the client keeps the season it holds (harmless with the effect off);
/// * the effect starts: the new season if it differs from the one held, then `Environment{on}` (season first is what the client
///   needs here);
/// * both falling, seasons differ (rain <-> snow, forced only): off now, season and on at the next minute job.
fn announce(s: &mut Services, ctx: &mut GameCtx<'_>, p: Preset) {
    let Some(w) = ours(ctx) else {
        return;
    };
    let season = p.season();
    let held = w.announced_season();
    let was_on = ctx.worlds.environment.effect;
    let on = p.effect();
    if was_on && (!on || held != season) {
        environment::set_effect(ctx.worlds, false, String::new());
        s.event.lua_events.set_weather_effect(false);
        environment::broadcast_environment(ctx);
        if on {
            w.announce_next_minute();
        }
        return;
    }
    if !on {
        return;
    }
    if held != season {
        w.swap_announced_season(season);
        ctx.broadcast(
            None,
            ObjId(0),
            Audience::AllOnline,
            pb::EnvironmentAll { season },
        );
    }
    environment::set_effect(ctx.worlds, true, String::new());
    s.event.lua_events.set_weather_effect(true);
    environment::broadcast_environment(ctx);
}
