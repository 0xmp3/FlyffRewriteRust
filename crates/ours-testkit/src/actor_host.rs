//! The test server as an actor host (`ours_actor::Host`): a manual clock, one tick per [`Host::tick`]. Lives here,
//! not in `ours-actor`, so the actor does not depend on `flyff-server` (the server hosts actors itself).

use crate::TestServer;
use flyff_common::rt::Telemetry;
use flyff_data::GameData;
use flyff_db::PersistHandle;
use flyff_game::GameInput;
use ours_actor::Host;
use std::sync::Arc;

impl Host for TestServer {
    fn game(&self) -> flume::Sender<GameInput> {
        self.handle().game_sender()
    }

    fn persist(&self) -> PersistHandle {
        self.handle().persist()
    }

    fn data(&self) -> Arc<GameData> {
        self.handle().data()
    }

    fn telemetry(&self) -> Arc<Telemetry> {
        self.handle().telemetry()
    }

    fn tick(&self) -> Result<u64, String> {
        self.step(1).map_err(|e| format!("tick failed: {e:?}"))?;
        Ok(Host::now(self))
    }

    fn skip(&self, ticks: u64) -> Result<(), String> {
        TestServer::skip(self, ticks).map_err(|e| format!("skip failed: {e:?}"))
    }

    fn run_ticks(&self, n: u32) -> Result<(), String> {
        self.step(n).map_err(|e| format!("run failed: {e:?}"))
    }
}
