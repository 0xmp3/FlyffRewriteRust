//! `ours-testkit`: the test kit for our additions (Phase 3, `notes/phase3-tests.md`).
//!
//! Ours, not upstream's. We test only what we add; upstream's own code is covered by the author's suite.
//!
//! [`TestServer`] starts upstream's real server in-process through `flyff_server::runtime::start`, with
//! upstream's own test options:
//! * a manual tick: nothing happens between [`TestServer::step`] calls, so no test waits on the wall clock;
//! * a fixed seed (`debug.seed`), so runs replay;
//! * a fresh temp home (new database, new world) per server, removed afterwards;
//! * a free port on 127.0.0.1;
//! * no logging subscriber, no signal handlers;
//! * the environment ignored (`FLYFF__*` of the shell never leaks in).
//!
//! Real data comes from `FLYFF_RESOURCE` (the VS22 Resource folder) and `FLYFF_RESOURCE_VS19` (retail VS19). A test
//! that needs it uses [`needs_resource`] / [`needs_resource_vs19`] / [`needs_both`] or [`require_resource!`]: without
//! the data it FAILS, unless `OURS_ALLOW_SKIP` is set, then it skips ([`skip_or_fail`], #3).

mod actor_host;

use flyff_game::tick::WallClockSource;
use flyff_server::data_load::DataMode;
use flyff_server::exit::ExitStatusCode;
use flyff_server::runtime::{
    self, LoggingMode, RuntimeError, ServerHandle, ServerOptions, StartupError, TickDriverKind,
};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

/// The environment variable that names the Resource folder (the same as upstream's `--resource`).
pub const RESOURCE_ENV: &str = "FLYFF_RESOURCE";

/// The seed every test server uses unless the test sets its own.
pub const DEFAULT_SEED: u64 = 0x0005_EED5;

/// The Resource folder from [`RESOURCE_ENV`], when set.
pub fn resource_from_env() -> Option<PathBuf> {
    std::env::var_os(RESOURCE_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The environment variable that names the retail V15 (VS19) Resource folder, for the VS19 port's loader tests.
pub const RESOURCE_VS19_ENV: &str = "FLYFF_RESOURCE_VS19";

/// The VS19 Resource folder from [`RESOURCE_VS19_ENV`], when set.
pub fn resource_vs19_from_env() -> Option<PathBuf> {
    std::env::var_os(RESOURCE_VS19_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The environment variable that lets a test without its game data skip instead of fail. CI sets it on purpose
/// (no game data on its runners); `tools/ci/data_tests.py` refuses to run with it.
pub const ALLOW_SKIP_ENV: &str = "OURS_ALLOW_SKIP";

/// What a test does when the game data it needs (`missing`, e.g. `"FLYFF_RESOURCE_VS19"`) is not set: it FAILS,
/// unless [`ALLOW_SKIP_ENV`] is set, then it skips (`None`, a note on stderr).
///
/// A skip that counts as a pass hid debug runs and would turn every sweep green with a misspelled variable
/// (2026-12-16 / 12-17, then #3, 2026-12-18): a test that cannot run says so.
///
/// # Panics
/// When `missing` is not set and skipping is not allowed: that is the point.
#[allow(clippy::print_stderr)]
pub fn skip_or_fail<T>(missing: &str) -> Option<T> {
    if std::env::var_os(ALLOW_SKIP_ENV).is_some_and(|v| !v.is_empty()) {
        // tools/ci/test_counts.py parses this line (CI's skipped count, #10): keep its shape.
        eprintln!("skipped: {missing} is not set ({ALLOW_SKIP_ENV} allows the skip)");
        None
    } else {
        panic!(
            "{missing} is not set: this test needs game data (set {ALLOW_SKIP_ENV}=1 to skip instead)"
        )
    }
}

/// The VS22 Resource folder ([`RESOURCE_ENV`]), or [`skip_or_fail`].
pub fn needs_resource() -> Option<PathBuf> {
    resource_from_env().or_else(|| skip_or_fail(RESOURCE_ENV))
}

/// The VS19 Resource folder ([`RESOURCE_VS19_ENV`]), or [`skip_or_fail`].
pub fn needs_resource_vs19() -> Option<PathBuf> {
    resource_vs19_from_env().or_else(|| skip_or_fail(RESOURCE_VS19_ENV))
}

/// Both Resource folders, `(vs19, vs22)`, or [`skip_or_fail`] naming the missing one(s).
pub fn needs_both() -> Option<(PathBuf, PathBuf)> {
    match (resource_vs19_from_env(), resource_from_env()) {
        (Some(a), Some(b)) => Some((a, b)),
        (None, Some(_)) => skip_or_fail(RESOURCE_VS19_ENV),
        (Some(_), None) => skip_or_fail(RESOURCE_ENV),
        (None, None) => skip_or_fail(&format!("{RESOURCE_VS19_ENV} and {RESOURCE_ENV}")),
    }
}

/// Evaluates to `(vs19, vs22)`, the two Resource folders a VS19 port loader test checks; without them the test
/// fails, or returns early (a skip) when [`ALLOW_SKIP_ENV`] is set ([`needs_both`]).
#[macro_export]
macro_rules! require_both_resources {
    () => {
        match $crate::needs_both() {
            Some(both) => both,
            None => return,
        }
    };
}

/// Evaluates to the VS22 Resource path; without it the test fails, or returns early (a skip) when
/// [`ALLOW_SKIP_ENV`] is set ([`needs_resource`]).
#[macro_export]
macro_rules! require_resource {
    () => {
        match $crate::needs_resource() {
            Some(p) => p,
            None => return,
        }
    };
}

/// What a [`TestServer`] starts with.
#[derive(Debug, Clone)]
pub struct TestServerOptions {
    /// The Resource folder; `None` = [`resource_from_env`].
    pub resource: Option<PathBuf>,
    /// Load the game data (`true`) or run with empty data (protocol tests with a fake Resource).
    pub load_data: bool,
    /// `debug.seed`.
    pub seed: u64,
    /// More `flyff.toml` keys, dotted (`"rates.exp"`); applied after the kit's own.
    pub config: Vec<(String, toml::Value)>,
    /// Where the derived assets (model bounds, motion, collision) are cached.
    pub cache: Cache,
    /// Use this home instead of a fresh temp one (kept afterwards): a second server on the same home sees what the
    /// first one wrote (settings files, the database).
    pub home: Option<PathBuf>,
    /// Files written into the home before the start (`("settings.toml", "...")`).
    pub home_files: Vec<(String, String)>,
}

/// Where a [`TestServer`] keeps its derived-asset cache (`paths.cache_dir`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Cache {
    /// Shared by all test servers on the same Resource ([`shared_cache_dir`]): the first start builds it
    /// (~3.3 s on VS22), later ones reuse it (~0.8 s). Warmed once under a lock file, so parallel tests do
    /// not race to build it. The default.
    #[default]
    Shared,
    /// Inside the temp home: every start builds its own (a test of the cache itself).
    InHome,
    /// This folder.
    At(PathBuf),
}

/// The shared cache of a Resource folder: `<workspace>/target/ours-testkit-cache/<key of the path>/cache`
/// (`OURS_TEST_CACHE` overrides the base folder).
pub fn shared_cache_dir(resource: &Path) -> PathBuf {
    let base = std::env::var_os("OURS_TEST_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ours-testkit-cache")
        });
    // FNV-1a over the path text: stable across Rust versions (DefaultHasher is not).
    let key = resource
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    // The cache in its own `cache/` folder: upstream refuses a cache folder that holds other files (our
    // lock and marker live one level up).
    base.join(format!("{key:016x}")).join("cache")
}

/// Marks a warmed shared cache.
const WARM_MARKER: &str = ".ours-warm";
/// Held while a server warms the shared cache.
const WARM_LOCK: &str = ".ours-warm.lock";
/// A lock older than this is from a crashed run and is taken over.
const STALE_LOCK: Duration = Duration::from_secs(600);

/// Holds the warm lock of a shared cache; released on drop.
struct WarmLock(PathBuf);

impl Drop for WarmLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `None` when the cache is warm already; else waits for the lock (another process may be warming it) and
/// returns it, or `None` once the other process finished the warm-up.
fn acquire_warm_lock(cache: &Path) -> Result<Option<WarmLock>, StartupError> {
    let Some(dir) = cache.parent() else {
        return Err(StartupError::Setup(format!(
            "cache {} has no parent",
            cache.display()
        )));
    };
    std::fs::create_dir_all(dir)
        .map_err(|e| StartupError::Setup(format!("cache {}: {e}", dir.display())))?;
    let lock = dir.join(WARM_LOCK);
    let deadline = Instant::now() + STALE_LOCK + Duration::from_secs(60);
    loop {
        if dir.join(WARM_MARKER).exists() {
            return Ok(None);
        }
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(_) => return Ok(Some(WarmLock(lock))),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let stale = std::fs::metadata(&lock)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age > STALE_LOCK);
                if stale {
                    let _ = std::fs::remove_file(&lock);
                } else if Instant::now() > deadline {
                    return Err(StartupError::Setup(format!(
                        "waited too long for the cache warm-up lock {}",
                        lock.display()
                    )));
                } else {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Err(e) => {
                return Err(StartupError::Setup(format!("lock {}: {e}", lock.display())));
            }
        }
    }
}

impl Default for TestServerOptions {
    fn default() -> Self {
        Self {
            resource: None,
            load_data: true,
            seed: DEFAULT_SEED,
            config: Vec::new(),
            cache: Cache::Shared,
            home: None,
            home_files: Vec::new(),
        }
    }
}

impl TestServerOptions {
    /// Sets one config key (dotted).
    pub fn with(mut self, key: &str, value: impl Into<toml::Value>) -> Self {
        self.config.push((key.to_owned(), value.into()));
        self
    }
}

/// A temp home (removed on drop) or one the test owns.
enum Home {
    Temp(tempfile::TempDir),
    Given(PathBuf),
}

impl Home {
    fn path(&self) -> &Path {
        match self {
            Home::Temp(t) => t.path(),
            Home::Given(p) => p,
        }
    }
}

/// Upstream's server, in-process, on a manual tick and a temp home.
pub struct TestServer {
    // Dropped in field order: the server first, then its home.
    handle: Option<ServerHandle>,
    home: Home,
    /// What it was started with ([`TestServer::restart`] starts it again).
    opts: TestServerOptions,
    start_time: Duration,
    /// The wall-clock time skipped so far ([`TestServer::skip`]).
    skipped_ms: AtomicI64,
}

impl TestServer {
    /// Starts a server. Fails when the start fails (the error says why, e.g. a missing Resource).
    pub fn start(opts: TestServerOptions) -> Result<Self, StartupError> {
        let home = match &opts.home {
            Some(p) => {
                std::fs::create_dir_all(p)
                    .map_err(|e| StartupError::Setup(format!("home {}: {e}", p.display())))?;
                Home::Given(p.clone())
            }
            None => Home::Temp(
                tempfile::Builder::new()
                    .prefix("ours-testkit-")
                    .tempdir()
                    .map_err(|e| StartupError::Setup(format!("temp home: {e}")))?,
            ),
        };
        for (name, text) in &opts.home_files {
            std::fs::write(home.path().join(name), text)
                .map_err(|e| StartupError::Setup(format!("home file {name}: {e}")))?;
        }
        let t = Instant::now();
        let handle = Self::boot(home.path(), &opts, WallClockSource::System)?;
        Ok(Self {
            handle: Some(handle),
            home,
            opts,
            start_time: t.elapsed(),
            skipped_ms: AtomicI64::new(0),
        })
    }

    /// Starts upstream's server on `home`.
    fn boot(
        home: &Path,
        opts: &TestServerOptions,
        wall_clock: WallClockSource,
    ) -> Result<ServerHandle, StartupError> {
        let mut so = ServerOptions::new(home.to_path_buf());
        so.wall_clock = wall_clock;
        so.resource = opts.resource.clone().or_else(resource_from_env);
        // The shared cache only for real data (an empty-data server builds next to nothing).
        let cache_dir = match (&opts.cache, &so.resource) {
            (Cache::Shared, Some(res)) if opts.load_data => Some(shared_cache_dir(res)),
            (Cache::At(dir), _) => Some(dir.clone()),
            _ => None,
        };
        let warm_lock = match (&opts.cache, &cache_dir) {
            (Cache::Shared, Some(dir)) => acquire_warm_lock(dir)?,
            _ => None,
        };
        so.bind = Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
        so.tick_driver = TickDriverKind::Manual;
        so.logging = LoggingMode::Disabled;
        so.handle_signals = false;
        so.env = Some(Vec::new());
        so.interfaces = Some(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        so.data = if opts.load_data {
            DataMode::Load
        } else {
            DataMode::Empty
        };
        so.config_overrides.push((
            "debug.seed".to_owned(),
            toml::Value::Integer(opts.seed as i64),
        ));
        if let Some(cache) = &cache_dir {
            so.config_overrides.push((
                "paths.cache_dir".to_owned(),
                toml::Value::String(cache.display().to_string()),
            ));
        }
        // ours (#77): no background prewarm of the web client's derived assets (gzip / DDS / PNG of ~3,200
        // Resource files). A test server never serves the client; a request still builds what it needs on demand
        // (`/data`, `/gen`). With the prewarm on, every test server in a fresh checkout re-ran it (a shutdown drops
        // its queued jobs), four in parallel took ~165 s each in a break run, and it doubled the tick time
        // (housing: 15.6 s -> 7.7 s). A test that wants it sets `assets.prewarm` back with `with()`.
        so.config_overrides
            .push(("assets.prewarm".to_owned(), toml::Value::Boolean(false)));
        so.config_overrides.extend(opts.config.iter().cloned());
        let handle = runtime::start(so)?;
        if let (Some(_lock), Some(dir)) = (&warm_lock, &cache_dir) {
            // Warmed: later servers read it without the lock.
            let marker = dir.parent().unwrap_or(dir).join(WARM_MARKER);
            std::fs::write(marker, b"")
                .map_err(|e| StartupError::Setup(format!("cache marker: {e}")))?;
        }
        drop(warm_lock);
        Ok(handle)
    }

    /// Stops the server gracefully and starts it again on the same home, database and config: whatever lived only in
    /// its memory is gone, the rest is loaded from the database. The wall clock goes on as it was set (skipped time, a
    /// frozen clock); the tick clock starts anew. `home_files` are not written again. Fails when the stop was not clean.
    ///
    /// It takes `&mut self`: every actor of the server must be gone first (`Actor::leave`, then drop it). A test bot borrows
    /// nothing, so the compiler does not catch one that is kept: its socket is dead and the port is a new one.
    pub fn restart(&mut self) -> Result<(), StartupError> {
        let Some(h) = self.handle.take() else {
            return Err(StartupError::Setup("restart: no server".to_owned()));
        };
        let wall = h.wall_clock();
        let code = h.shutdown(0);
        if code != flyff_server::exit::OK {
            return Err(StartupError::Setup(format!(
                "restart: the shutdown ended with exit code {code}"
            )));
        }
        let t = Instant::now();
        self.handle = Some(Self::boot(
            self.home.path(),
            &self.opts,
            WallClockSource::Cell(wall),
        )?);
        self.start_time = t.elapsed();
        Ok(())
    }

    /// Starts with the defaults (real data from `FLYFF_RESOURCE`, the default seed).
    pub fn start_default() -> Result<Self, StartupError> {
        Self::start(TestServerOptions::default())
    }

    /// Runs `n` game ticks (15 per game second) and returns when they are done.
    pub fn step(&self, n: u32) -> Result<(), RuntimeError> {
        self.handle().step_ticks(n)
    }

    /// Skips `ticks` ticks of game time at once, then runs one tick. Both clocks move: the tick counter jumps
    /// (buffs, respawns, cooldowns: deadlines on the tick clock) and the wall clock moves the same time ahead (the
    /// timed item modes `SmMode`, item expiry, daily resets: unix seconds). 15 ticks are one game second.
    pub fn skip(&self, ticks: u64) -> Result<(), RuntimeError> {
        let ms = i64::try_from(ticks.saturating_mul(1000) / 15).unwrap_or(i64::MAX);
        let total = self
            .skipped_ms
            .fetch_add(ms, Ordering::Relaxed)
            .saturating_add(ms);
        self.handle()
            .wall_clock()
            .set_source(WallClockSource::Offset(total));
        self.handle().ours_skip_ticks(ticks)
    }

    /// Runs `f` on its own thread and steps one tick every millisecond until it returns. For calls that wait on the
    /// game thread, which answers only during a tick on the manual clock: most admin API routes (`/admin/api/config`
    /// asks for the live rates).
    ///
    /// It gives up (waits without stepping) only when `max_ticks` ticks AND 60 s of real time are both used up. Ticks
    /// alone are no limit: without game data 600 of them last under 1 s, and on a busy PC the request can reach the
    /// server later than that (B172).
    pub fn stepping<T: Send>(&self, max_ticks: u32, f: impl FnOnce() -> T + Send) -> T {
        const TIME_LIMIT: Duration = Duration::from_secs(60);
        std::thread::scope(|scope| {
            let job = scope.spawn(f);
            let started = Instant::now();
            let mut ticks = 0;
            while !job.is_finished() && (ticks < max_ticks || started.elapsed() < TIME_LIMIT) {
                if self.step(1).is_err() {
                    break;
                }
                ticks = ticks.saturating_add(1);
                std::thread::sleep(Duration::from_millis(1));
            }
            match job.join() {
                Ok(v) => v,
                Err(p) => std::panic::resume_unwind(p),
            }
        })
    }

    /// Upstream's handle: data, persistence, admin ops, telemetry, the game inbox.
    pub fn handle(&self) -> &ServerHandle {
        // Only `shutdown` (which consumes `self`) and a failed `restart` leave it empty.
        match &self.handle {
            Some(h) => h,
            None => unreachable!("no server: shut down, or its restart failed"),
        }
    }

    /// The bound address (a free port on 127.0.0.1).
    pub fn addr(&self) -> SocketAddr {
        self.handle().local_addr()
    }

    /// The temp home (database, logs, cache).
    pub fn home(&self) -> &Path {
        self.home.path()
    }

    /// How long the last start took (with the wait for the shared cache's warm-up, if there was one).
    pub fn start_time(&self) -> Duration {
        self.start_time
    }

    /// Shuts down gracefully (no countdown) and returns the exit code (0 = clean).
    pub fn shutdown(mut self) -> ExitStatusCode {
        match self.handle.take() {
            Some(h) => h.shutdown(0),
            None => flyff_server::exit::OK,
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        // A test that panicked before `shutdown` still stops its server before the home is removed.
        if let Some(h) = self.handle.take() {
            let _ = h.shutdown(0);
        }
    }
}
