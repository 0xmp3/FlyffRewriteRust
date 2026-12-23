//! Ours: starts the playerbots (`ours-bots`) when `<home>/ours.toml` has `[bots] on = true` (off by default). Called
//! once from `cli.rs` after the server started (marked `ours:`). The bots log out by themselves when the server's
//! shutdown is asked for; the returned host only ends its threads.

use crate::runtime::ServerHandle;
use crate::shutdown::ShutdownTrigger;
use flyff_rules::names::NameLimits;
use ours_actor::LiveHost;
use ours_bots::body::Parts;
use ours_bots::host::config::Config;
use ours_bots::host::run::Hunters;
use ours_bots::host::{BotHost, Brains, NewBrain, TARGET};
use ours_bots::world::grounds::SpawnRates;

/// The playerbots of this server, or `None`: switched off, and then nothing was started or written.
pub fn start(server: &ServerHandle) -> Option<BotHost> {
    start_from(server, hunters)
}

/// The brains of the bots: hunters that know this server's monsters and maps.
fn hunters(server: &ServerHandle) -> std::io::Result<Brains> {
    let ops = server.admin_ops();
    let rates = {
        let config = ops.current.lock();
        SpawnRates {
            increased_spawn: config.gameplay.increased_spawn,
            aggressive: config.rates.monster_aggressive,
        }
    };
    let derived = server.derived();
    let (collision, motions) = (derived.collision.clone(), derived.motions.clone());
    let hunters = Hunters::make(server.data(), collision, motions, rates)?;
    Ok(hunters.brains())
}

/// [`start`] with other brains, for tests, and without homes. They are made only when the bots are switched on.
pub fn start_with(
    server: &ServerHandle,
    brains: impl FnOnce(&ServerHandle) -> std::io::Result<NewBrain>,
) -> Option<BotHost> {
    start_from(server, |server| brains(server).map(Brains::from))
}

fn start_from(
    server: &ServerHandle,
    brains: impl FnOnce(&ServerHandle) -> std::io::Result<Brains>,
) -> Option<BotHost> {
    let (cfg, warnings) = Config::read(server.home());
    for w in warnings {
        tracing::warn!(target: TARGET, "{w}");
    }
    if !cfg.on {
        tracing::debug!(target: TARGET, "playerbots off ([bots] on = false in ours.toml)");
        return None;
    }
    let host = LiveHost::new(
        server.game_sender(),
        server.persist(),
        server.data(),
        server.telemetry(),
    );
    // the sizes of the monsters: without them every monster is taken to be as big as a player
    let parts = Parts::of(&host, server.derived().bounds.clone())
        .with_motions(server.derived().motions.clone());
    let settings = server.lobby_core().settings();
    let limits = NameLimits {
        min_name_letters: settings.min_name_letters,
        max_name_letters: settings.max_name_letters,
    };
    let (coordinator, gateway) = (server.coordinator().clone(), server.gateway());
    // through the coordinator, which keeps who asked first and how the server ends (a restart stays one); the shorter
    // countdown holds. Not when the shutdown was called off meanwhile, nor with anybody connected, in the lobby too
    let alone = move || {
        if coordinator.hard_deadline().is_some() && gateway.directory.is_empty() {
            let why = Some("only playerbots were online".to_owned());
            coordinator.request(Some(0), why, ShutdownTrigger::Console);
        }
    };
    let host = brains(server).and_then(|brains| {
        BotHost::start(parts, limits, server.home(), &cfg, brains, Box::new(alone))
    });
    match host {
        Ok(host) => Some(host),
        Err(e) => {
            tracing::warn!(target: TARGET, "playerbots not started: {e}");
            None
        }
    }
}
