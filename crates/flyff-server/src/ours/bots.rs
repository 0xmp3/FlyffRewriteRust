//! Ours: starts the playerbots (`ours-bots`) when `<home>/ours.toml` has `[bots] on = true` (off by default). Called
//! once from `cli.rs` after the server started (marked `ours:`). The bots log out by themselves when the server's
//! shutdown is asked for; the returned host only ends its threads.

use crate::runtime::ServerHandle;
use crate::shutdown::ShutdownTrigger;
use flyff_common::WorldId;
use flyff_common::defs::define::OT_MOVER;
use flyff_rules::names::NameLimits;
use ours_actor::LiveHost;
use ours_bots::body::Parts;
use ours_bots::host::config::Config;
use ours_bots::host::run::Hunters;
use ours_bots::host::{BotHost, Brains, NewBrain, TARGET};
use ours_bots::types::Place;
use ours_bots::world::grounds::SpawnRates;
use ours_bots::world::shops::Placed;

/// The playerbots of this server, or `None`: switched off, and then nothing was started or written.
pub fn start(server: &ServerHandle) -> Option<BotHost> {
    start_from(server, |server| hunters(server).map(Hunters::brains))
}

/// The brains of the bots: hunters that know this server's monsters, maps and shops.
pub fn hunters(server: &ServerHandle) -> std::io::Result<Hunters> {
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
    Hunters::make_with_shops(server.data(), collision, motions, rates, placed(server))
}

/// Where the townspeople stand, from the worlds' `.dyo` files: the loaded data does not have it. A world whose file is missing
/// or broken has no shops for the bots.
pub fn placed(server: &ServerHandle) -> Vec<Placed> {
    let Some(assets) = server.assets() else {
        return Vec::new();
    };
    let mut all = Vec::new();
    for world in assets.data.worlds.worlds.values().filter(|w| w.loadable) {
        let path = format!("World/{0}/{0}.dyo", world.folder);
        let read = assets.vfs.read(&path).map_err(|e| e.to_string());
        match read.and_then(|b| townspeople(&b, WorldId(world.id))) {
            Ok(some) => all.extend(some),
            Err(e) => {
                tracing::warn!(target: TARGET, "no shops for the playerbots in world {}: {path}: {e}", world.id);
            }
        }
    }
    all
}

/// Those in the `.dyo` file `bytes` of `world`. An error too when the parser found nothing in it but things to complain of.
pub fn townspeople(bytes: &[u8], world: WorldId) -> Result<Vec<Placed>, String> {
    let file = flyff_formats::dyo::parse(bytes).map_err(|e| e.to_string())?;
    let records = &file.value.records;
    if records.is_empty() && !file.warnings.is_empty() {
        return Err(format!("nothing readable in it: {:?}", file.warnings));
    }
    let movers = records.iter().filter(|r| r.obj_type == OT_MOVER);
    let placed = movers.filter_map(|r| {
        let [x, _, z] = r.base.absolute_position(None);
        let key = r.mover()?.character_key.to_string_lossy_ascii();
        let place = Place { world, x, z };
        Some(Placed { key, place })
    });
    Ok(placed.collect())
}

/// [`start`] with other brains, for tests, and without homes. They are made only when the bots are switched on.
pub fn start_with(
    server: &ServerHandle,
    brains: impl FnOnce(&ServerHandle) -> std::io::Result<NewBrain>,
) -> Option<BotHost> {
    start_from(server, |server| brains(server).map(Brains::from))
}

/// [`start`] with other brains, for tests; with homes when the brains share hunting grounds.
pub fn start_from(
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
