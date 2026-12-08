//! `TestServer`: starts the real server in-process in a temporary home on `127.0.0.1:0`
//! (Plan/02 §14.5; the wrapper that WP-TEST-55 extends).

use anyhow::{Context, Result, bail};
use flyff_common::rt::Telemetry;
use flyff_game::GameInput;
use flyff_server::data_load::DataMode;
use flyff_server::runtime::{self, LoggingMode, ServerHandle, ServerOptions, TickDriverKind};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Which `Resource/` the server is started with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackKind {
    /// A minimal fake Resource folder (just `Masquerade.prj`): enough for the walking skeleton.
    /// Becomes the generated synthetic pack with WP-TEST-50.
    Synthetic,
    /// The real data from `FLYFF_RESOURCE` (fails when unset).
    Real,
}

/// The loopback profile of Plan/60 §12.5: every client of a test server connects from 127.0.0.1, so the per-IP ops
/// limits are raised. Exactly these seven keys differ from the shipped defaults of a default [`TestServer`]; the
/// server under test is otherwise the shipped configuration. Load runs additionally set
/// `auth.allow_registration = false` and `debug.record_inputs = false` (WP-TEST-14, not here).
pub const LOOPBACK_PROFILE: [(&str, i64); 7] = [
    ("net.max_conns_per_ip", 4096),
    ("net.upgrade_per_ip_per_sec", 1000),
    ("net.upgrade_per_ip_burst", 4096),
    ("web.max_tcp_per_ip", 0),
    ("web.api_per_ip_per_sec", 1000),
    ("web.api_per_ip_burst", 4096),
    ("web.gen_waits_per_ip", 1024),
];

/// The key a real-data test server sets to `0.0` unless the test overrides it: no aggressive monsters (see
/// [`TestServer::start`]).
pub const QUIET_MONSTERS: (&str, f64) = ("rates.monster_aggressive", 0.0);

/// The loopback profile as config overrides.
pub fn loopback_overrides() -> Vec<(String, toml::Value)> {
    LOOPBACK_PROFILE
        .iter()
        .map(|(k, v)| ((*k).to_owned(), toml::Value::Integer(*v)))
        .collect()
}

/// Options of [`TestServer::start`].
#[derive(Clone, Debug)]
pub struct TestServerOptions {
    /// Resource pack.
    pub resource: PackKind,
    /// Tick pacing.
    pub tick_driver: TickDriverKind,
    /// Dotted-key config overrides (they win over the loopback profile).
    pub config_overrides: Vec<(String, toml::Value)>,
    /// Apply the loopback profile of 60 §12.5 ([`LOOPBACK_PROFILE`], default `true`). Tests of the per-IP limits
    /// themselves (WP-NET-02/04, WP-WEB-17) set `false` and run with the shipped defaults.
    pub loopback: bool,
    /// `true`: the real lobby of doc 12 (`/api/login` issues the tokens `Hello` needs); `false`: the stub lobby
    /// behind the gateway (any non-empty token is an account, a fixed character; the gateway tests, WP-NET-01).
    pub real_lobby: bool,
    /// Behaviour of the stub lobby behind the gateway (`EnterWorld`, WP-NET-01); only with `real_lobby = false`.
    pub stub_lobby: flyff_server::gateway::StubOptions,
    /// Install the trivial wandering AI for every NPC (`ServerOptions::wander_ai_ms`): the NPCs of the real
    /// data stand still until the monster brain of doc 18 exists, and the NPC movement KPIs need moving NPCs.
    pub wander_ai_ms: Option<u64>,
    /// A frozen wall clock (unix ms) instead of the system time: everything the server stamps with the date (the
    /// in-game clock of the join batch, `HelloAck.server_unix_ms`) is then the same in every run (lockstep replays).
    pub fixed_wall_ms: Option<i64>,
    /// A Resource folder for THIS server instead of `FLYFF_RESOURCE` (the process-global environment variable is unsafe with parallel tests; the
    /// patched tree of [`crate::overlay::resource_overlay`] is passed this way). Only with [`PackKind::Real`].
    pub resource_dir: Option<PathBuf>,
    /// `FLYFF__SECTION__KEY` pairs, as a profile's `config.env` sets them.
    pub env: Vec<(String, String)>,
    /// An existing home directory the server runs in. It is not deleted by [`TestServer::shutdown`] (the caller owns it); `None`: a temporary home
    /// that [`TestServer::restart`] hands over to the next server.
    pub home: Option<PathBuf>,
}

impl TestServerOptions {
    /// The options of the gateway tests: the stub lobby.
    pub fn stub() -> Self {
        Self {
            real_lobby: false,
            ..Self::default()
        }
    }
}

impl TestServerOptions {
    /// The same options over the real `Resource/` (`FLYFF_RESOURCE`).
    pub fn with_real(mut self) -> Self {
        self.resource = PackKind::Real;
        self
    }

    /// A real-data server for lockstep bot runs (Plan/60 §11.3): the tick driver is `Manual` and the per-session
    /// message budget (`net.client_msgs_per_sec`, `net.client_msgs_burst`) is raised, because a lockstep bot sends
    /// two `ServerTimeReq` sync echoes per tick and a tick takes milliseconds, far above the shipped 60 messages
    /// per second, and the world RNG seed is fixed (`debug.seed`).
    pub fn lockstep(resource: PackKind) -> Self {
        let mut o = TestServerOptions {
            resource,
            tick_driver: TickDriverKind::Manual,
            ..TestServerOptions::default()
        };
        for key in ["net.client_msgs_per_sec", "net.client_msgs_burst"] {
            o.config_overrides
                .push((key.to_owned(), toml::Value::Integer(10_000)));
        }
        // the world RNG stream (respawn positions, the monster brains) is seeded from the OS unless `debug.seed` is
        // set: two lockstep runs of one scenario only replay byte for byte with the same seed
        o.config_overrides
            .push(("debug.seed".to_owned(), toml::Value::Integer(0x5EED)));
        o
    }
}

impl Default for TestServerOptions {
    fn default() -> Self {
        Self {
            resource: PackKind::Synthetic,
            tick_driver: TickDriverKind::RealTime,
            config_overrides: Vec::new(),
            loopback: true,
            real_lobby: true,
            stub_lobby: flyff_server::gateway::StubOptions::default(),
            wander_ai_ms: None,
            fixed_wall_ms: None,
            resource_dir: None,
            home: None,
            env: Vec::new(),
        }
    }
}

/// Where the server keeps its files: a temporary directory the server owns, or one the caller supplied.
enum Home {
    /// Deleted with the last server that used it.
    Temp(tempfile::TempDir),
    /// The caller's directory; never deleted here.
    Fixed(PathBuf),
}

impl Home {
    fn path(&self) -> &Path {
        match self {
            Home::Temp(t) => t.path(),
            Home::Fixed(p) => p,
        }
    }
}

/// A running in-process server with its home.
pub struct TestServer {
    handle: Option<ServerHandle>,
    home: Home,
    resource: PathBuf,
    overrides: Vec<(String, toml::Value)>,
    realtime: bool,
}

/// The loopback profile (when enabled) followed by the caller's overrides; a caller key replaces the profile's.
fn effective_overrides(
    loopback: bool,
    mut caller: Vec<(String, toml::Value)>,
) -> Vec<(String, toml::Value)> {
    let mut out = if loopback {
        loopback_overrides()
    } else {
        Vec::new()
    };
    out.retain(|(k, _)| !caller.iter().any(|(c, _)| c == k));
    out.append(&mut caller);
    out
}

impl TestServer {
    /// Starts a server (library entry point of `flyff-server`, no sockets besides its own).
    pub fn start(opts: TestServerOptions) -> Result<TestServer> {
        let home = match &opts.home {
            Some(p) => {
                std::fs::create_dir_all(p).with_context(|| format!("home {}", p.display()))?;
                Home::Fixed(p.clone())
            }
            None => Home::Temp(tempfile::tempdir().context("temporary home")?),
        };
        Self::start_in(opts, home)
    }

    /// Stops this server (a clean shutdown, countdown 0) and starts another one over the SAME home: the database, the admin token and the
    /// derived caches survive. `opts.home` is ignored; the old server must exit with code 0.
    /// The new server listens on another port, so the callers build their environment again from [`TestServer::base_url`].
    pub fn restart(mut self, opts: TestServerOptions) -> Result<TestServer> {
        let code = self.handle.take().map_or(0, |h| h.shutdown(0));
        anyhow::ensure!(code == 0, "the server stopped with exit code {code}");
        let home = std::mem::replace(&mut self.home, Home::Fixed(PathBuf::new()));
        Self::start_in(opts, home)
    }

    fn start_in(opts: TestServerOptions, home: Home) -> Result<TestServer> {
        let data_mode = if opts.resource == PackKind::Synthetic {
            DataMode::Empty
        } else {
            DataMode::Load
        };
        let resource = match opts.resource {
            PackKind::Synthetic => {
                let r = home.path().join("Resource");
                std::fs::create_dir_all(&r)?;
                std::fs::write(r.join("Masquerade.prj"), b"")?;
                r
            }
            PackKind::Real => match opts
                .resource_dir
                .clone()
                .or_else(|| std::env::var_os("FLYFF_RESOURCE").map(PathBuf::from))
            {
                Some(p) if p.is_dir() => p,
                _ => bail!(
                    "PackKind::Real needs FLYFF_RESOURCE (or resource_dir) to point at the real Resource folder"
                ),
            },
        };
        let mut o = ServerOptions::new(home.path().to_path_buf());
        o.resource = Some(resource.clone());
        o.bind = Some("127.0.0.1:0".parse::<SocketAddr>()?);
        o.logging = LoggingMode::Disabled;
        o.handle_signals = false;
        o.console = false;
        o.env = Some(opts.env);
        o.tick_driver = opts.tick_driver;
        let realtime = !matches!(opts.tick_driver, TickDriverKind::Manual);
        let mut caller = opts.config_overrides;
        // The monsters of the real data attack since the monster brains are installed (B4): a bot that walks or
        // stands in a field is killed by them. The movement, visibility and lobby scenarios are not about fights, so
        // a real-data test server has no aggressive monsters unless the test asks (`rates.monster_aggressive`;
        // the combat scenarios `kill_slime_loot` and `die_and_revive` set it themselves).
        if opts.resource == PackKind::Real && !caller.iter().any(|(k, _)| k == QUIET_MONSTERS.0) {
            caller.push((
                QUIET_MONSTERS.0.to_owned(),
                toml::Value::Float(QUIET_MONSTERS.1),
            ));
        }
        let overrides = effective_overrides(opts.loopback, caller);
        o.config_overrides = overrides.clone();
        o.use_stub_lobby = !opts.real_lobby;
        o.stub_lobby = opts.stub_lobby;
        o.wander_ai_ms = opts.wander_ai_ms;
        if let Some(ms) = opts.fixed_wall_ms {
            o.wall_clock = flyff_game::WallClockSource::Fixed(flyff_common::UnixMs(ms));
        }
        // The synthetic pack is a bare `Masquerade.prj`: no game data to load (the real pack loads everything).
        o.data = data_mode;
        let handle = runtime::start(o).map_err(|e| anyhow::anyhow!("server start failed: {e}"))?;
        Ok(TestServer {
            handle: Some(handle),
            home,
            resource,
            overrides,
            realtime,
        })
    }

    fn handle(&self) -> &ServerHandle {
        self.handle
            .as_ref()
            .expect("the server handle exists until shutdown")
    }

    /// The bound address.
    pub fn local_addr(&self) -> SocketAddr {
        self.handle().local_addr()
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base_url(&self) -> String {
        format!("http://{}", self.local_addr())
    }

    /// `ws://127.0.0.1:<port>/ws`.
    pub fn ws_url(&self) -> String {
        format!("ws://{}/ws", self.local_addr())
    }

    /// The admin surface of the server (the playerbots' activity gating asks it where everyone is).
    pub fn admin_ops(&self) -> Arc<flyff_server::admin::ops::AdminOps> {
        self.handle().admin_ops()
    }

    /// Shared counters.
    pub fn telemetry(&self) -> Arc<Telemetry> {
        self.handle().telemetry()
    }

    /// `ws://127.0.0.1:<port>/ws` for a different Host spelling (Origin tests).
    pub fn addr_string(&self) -> String {
        self.local_addr().to_string()
    }

    /// The game inbox (to inject test hooks and inputs).
    pub fn game_sender(&self) -> flume::Sender<GameInput> {
        self.handle().game_sender()
    }

    /// The wall-clock cell (switch it to a fixed or manual source for fake-clock tests).
    pub fn wall_clock(&self) -> flyff_game::WallClockCell {
        self.handle().wall_clock()
    }

    /// The persistence handle.
    pub fn persist(&self) -> flyff_db::PersistHandle {
        self.handle().persist()
    }

    /// The game data this server loaded (props, drop tables, ...).
    pub fn game_data(&self) -> Arc<flyff_data::GameData> {
        self.handle().data()
    }

    /// The playerbots' hunting table of the data this server loaded (as `flyff serve` builds it).
    pub fn hunting_table(&self) -> flyff_bot::playerbots::hunting::HuntingTable {
        flyff_server::playerbots::hunting_table(
            &self.handle().data(),
            self.handle().config().rules().gameplay.increased_spawn,
        )
    }

    /// Madrigal's NPCs of its `.dyo` with their keys (x, z), as the town layout sees them.
    pub fn madrigal_npcs(&self) -> Vec<(String, f32, f32)> {
        self.handle()
            .assets()
            .map(|a| flyff_server::playerbots::madrigal_npc_places(&a.vfs))
            .unwrap_or_default()
    }

    /// The town bots' towns of the data this server loaded (as `flyff serve` builds them).
    pub fn towns(&self) -> Vec<flyff_bot::playerbots::town::Town> {
        flyff_server::playerbots::towns(&self.handle().data())
    }

    /// The towns with their spots, generated into (or read from) `<dir>/data/playerbots-towns.json` (as `flyff serve` does in
    /// its home).
    pub fn towns_laid_out(
        &self,
        dir: &Path,
    ) -> (Vec<flyff_bot::playerbots::town::Town>, Option<String>) {
        let h = self.handle();
        let vfs = h.assets().map(|a| Arc::clone(&a.vfs));
        flyff_server::playerbots::towns_laid_out(
            &h.data(),
            h.derived()
                .collision
                .as_ref()
                .and_then(|c| c.folder("wdmadrigal"))
                .map(|c| c.as_ref()),
            vfs.as_deref(),
            dir,
        )
    }

    /// The EXP from each level to the next of the data this server loaded (the playerbots' catch-up, as `flyff serve` builds it).
    pub fn exp_next(&self) -> Vec<i64> {
        flyff_server::playerbots::exp_next(&self.handle().data())
    }

    /// The playerbots' shopkeepers of the data this server loaded (as `flyff serve` builds them).
    pub fn shop_table(&self) -> flyff_bot::playerbots::shop::ShopTable {
        flyff_server::playerbots::shop_table(&self.handle().data())
    }

    /// The programmatic config overrides the server was started with (the loopback profile plus the caller's).
    pub fn config_overrides(&self) -> &[(String, toml::Value)] {
        &self.overrides
    }

    /// The effective configuration of this server, re-derived exactly like the start did (`<home>/flyff.toml`,
    /// no environment, the programmatic overrides) together with the source of every explicitly set key.
    pub fn effective_config(&self) -> Result<flyff_server::config::load::LoadedConfig> {
        runtime::load_config(
            self.home.path(),
            &flyff_server::config::load::CliOverrides::default(),
            &[],
            &self.overrides,
        )
        .map_err(|e| anyhow::anyhow!("load the effective configuration: {e}"))
    }

    /// Inputs waiting in the game thread's inbox (live; the lockstep bots wait for their join to arrive there).
    pub fn game_inbox_len(&self) -> usize {
        self.handle().game_sender().len()
    }

    /// `/gen` requests the server answered with 200 so far (the HTTP telemetry of the server).
    pub fn gen_requests(&self) -> u64 {
        self.handle()
            .http_state()
            .telemetry
            .requests_of(flyff_server::http::telemetry::Family::Gen, 200)
    }

    /// The admin bearer token of the server (`<home>/data/admin.token`, created at the first start).
    pub fn admin_token(&self) -> Result<String> {
        let path = self.home.path().join("data").join("admin.token");
        Ok(std::fs::read_to_string(&path)
            .with_context(|| format!("read {}", path.display()))?
            .trim()
            .to_owned())
    }

    /// The temporary home directory.
    pub fn home(&self) -> &Path {
        self.home.path()
    }

    /// The Resource folder in use.
    pub fn resource(&self) -> &Path {
        &self.resource
    }

    /// The server ticks by itself (not the manual driver of the lockstep runs).
    pub fn is_realtime(&self) -> bool {
        self.realtime
    }

    /// Runs `n` ticks (manual driver only).
    pub fn step_ticks(&self, n: u32) -> Result<()> {
        self.handle()
            .step_ticks(n)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// Graceful shutdown (countdown 0); returns the exit code.
    pub fn shutdown(mut self) -> i32 {
        self.handle.take().map_or(0, |h| h.shutdown(0))
    }

    /// Waits for the game loop to end by itself (e.g. after a panic hook) and returns the exit code.
    pub fn wait(mut self) -> i32 {
        self.handle.take().map_or(0, ServerHandle::wait)
    }
}
