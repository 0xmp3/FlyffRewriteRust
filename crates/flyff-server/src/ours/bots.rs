//! Ours: starts the playerbots (`ours-bots`) when `<home>/ours.toml` has `[bots] on = true` (off by default). Called
//! once from `cli.rs` after the server started (marked `ours:`). The bots log out by themselves when the server's
//! shutdown is asked for; the returned host only ends its threads.

use crate::runtime::ServerHandle;
use crate::shutdown::ShutdownTrigger;
use flyff_common::WorldId;
use flyff_common::defs::define::OT_MOVER;
use flyff_game::NetEvent;
use flyff_rules::names::NameLimits;
use ours_actor::LiveHost;
use ours_bots::body::{Parts, is_bot_session};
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

/// A bot's own event, which the lobby must not get. A bot comes in without a login, so the lobby has nothing about it to
/// update and took each leave for an error. On an account that a player has logged in to meanwhile it would even take the
/// bot's leave for the player's. The bot itself sees by its sink that a join was refused, and waits for its last save.
///
/// Asked by `gateway/router.rs` (marked `ours:`).
pub fn is_bots(ev: &NetEvent) -> bool {
    match ev {
        NetEvent::JoinFailed { session, .. } | NetEvent::Left { session, .. } => {
            is_bot_session(*session)
        }
    }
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::gateway::{
        GatewaySession, HelloOutcome, LobbyOutcome, LobbyPort, run_net_event_router,
    };
    use crate::lobby::online::{LobbyClock, OnlineRegistry};
    use flyff_common::rt::LostCause;
    use flyff_common::{AccountId, CharacterId, SaveGen, SessionId};
    use flyff_game::input::{AfterLeave, JoinFailReason};
    use flyff_proto::pb;
    use parking_lot::Mutex;
    use std::sync::Arc;

    /// The real registry behind the router, without the rest of the lobby.
    struct Registry(OnlineRegistry);

    #[async_trait::async_trait]
    impl LobbyPort for Registry {
        async fn hello(&self, _: &mut GatewaySession, _: pb::Hello) -> HelloOutcome {
            unreachable!("no sockets here")
        }
        async fn char_select(
            &self,
            _: &mut GatewaySession,
            _: pb::client_envelope::Msg,
        ) -> LobbyOutcome {
            unreachable!("no sockets here")
        }
        fn on_net_event(&self, ev: NetEvent) {
            self.0.on_net_event(&ev);
        }
        fn on_session_end(&self, _: &GatewaySession, _: LostCause) {}
    }

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// What the server logs when both events of `session` go through the router.
    fn logged(session: u64) -> String {
        let session = SessionId(session);
        let (tx, rx) = flume::unbounded();
        tx.send(NetEvent::JoinFailed {
            session,
            reason: JoinFailReason::AlreadyOnline,
        })
        .unwrap();
        tx.send(NetEvent::Left {
            session,
            account: AccountId(49),
            character: CharacterId(48),
            final_gen: SaveGen(462),
            next: AfterLeave::Close,
        })
        .unwrap();
        drop(tx);
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(move || writer.clone())
            .finish();
        let lobby = Arc::new(Registry(OnlineRegistry::new(LobbyClock::manual(0), 60)));
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        tracing::subscriber::with_default(subscriber, || {
            rt.block_on(run_net_event_router(rx, lobby));
        });
        let bytes = log.0.lock().clone();
        String::from_utf8(bytes).unwrap()
    }

    /// Without the line in the router both bot events reach the lobby, which has no entry for the bot.
    #[test]
    fn a_bots_events_do_not_reach_the_lobby() {
        assert_eq!(logged(u64::MAX / 4 - 52), "");
    }

    /// For anybody else a leave without an entry stays an error: there it means a bug.
    #[test]
    fn a_players_leave_without_an_entry_is_still_an_error() {
        let log = logged(7);
        let error = |l: &&str| {
            l.contains("ERROR") && l.contains("NetEvent::Left for an account without a registry")
        };
        assert_eq!(log.lines().filter(error).count(), 1, "{log}");
        assert!(log.contains("JoinFailed for an unknown session"), "{log}");
    }
}
