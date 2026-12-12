//! A v6 server with lockstep bots in a few lines: `let rig = Rig::v6(1)?; let mut b = rig.bot(0).await?;`.
//!
//! The server has its own temporary home (a new database every time: nothing is left over from another test), the profile's `config.env`
//! and the converted data of a v6 home (`FLYFF_V6_HOME`, only read). The derived assets are kept in `target/e2e/v6-cache`.

use crate::bot::assets::BotShared;
use crate::bot::lockstep::LockstepGroup;
use crate::bot::{Bot, BotConfig, ChatKind, Pace, session};
use crate::server::{TestServer, TestServerOptions};
use anyhow::{Context, Result, ensure};
use futures_util::future::BoxFuture;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};

/// The v6 systems' switches (`gameplay.v6_<name>`, `flyff_rules::v6`) that `FLYFF_V6_PRESET=1` turns on.
pub const V6_SYSTEMS: &[&str] = &[
    "dice",
    "death",
    "comeback_bonus",
    "buff_recast",
    "monster_ai",
    "combat",
    "penya_drop",
    "weather",
    "bank_quest_items",
    "skill_exp",
    "durability",
    "collecting",
];

const PASSWORD: &str = "test";

pub struct Rig {
    pub server: Arc<TestServer>,
    group: Arc<LockstepGroup>,
    shared: Arc<BotShared>,
    token: String,
    /// The server ticks by itself (`TickDriverKind::RealTime`) and the bots run at [`Pace::RealTime`] (load runs).
    realtime: bool,
    /// The bots run the lean client sim ([`crate::bot::BotConfig::lean`]).
    pub lean: bool,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The `FLYFF__KEY=value` lines of a profile.
fn profile_env(file: &Path) -> Result<Vec<(String, String)>> {
    let text = std::fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
    Ok(text
        .lines()
        .filter(|l| l.trim_start().starts_with("FLYFF__"))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect())
}

impl Rig {
    /// A v6 server for `bots` bots, the first `gms` of them game masters.
    pub async fn v6(bots: usize, gms: usize) -> Result<Rig> {
        Self::v6_with(bots, gms, |_| ()).await
    }

    /// [`Rig::v6`] with other server options (`config_overrides`, e.g. `rates.monster_aggressive`: the monsters are peaceful without it).
    pub async fn v6_with(
        bots: usize,
        gms: usize,
        change: impl FnOnce(&mut TestServerOptions),
    ) -> Result<Rig> {
        // `FLYFF_BOT_PROFILE=v15`: the same test on a V15 server (the playerbots run on both profiles; session 40)
        let (opts, lock_path) = if Self::on_v15() {
            let opts = Self::v15_options(change)?.context(
                "FLYFF_BOT_PROFILE=v15 needs FLYFF_V15_RESOURCE (the V15 Resource folder)",
            )?;
            (opts, repo().join("target/e2e/v15-cache.lock"))
        } else {
            (
                Self::v6_options(change)?,
                repo().join("target/e2e/v6-cache.lock"),
            )
        };
        let server = tokio::task::spawn_blocking(move || -> Result<TestServer> {
            // one start at a time, also across processes: servers that fill an empty cache together fail on each other's files
            std::fs::create_dir_all(repo().join("target/e2e"))?;
            let lock = std::fs::File::create(&lock_path)?;
            lock.lock()?;
            TestServer::start(opts) // the lock ends with the file
        })
        .await??;
        let server = Arc::new(server);
        let token = server.admin_token()?;
        let shared = BotShared::load(server.local_addr()).await?;
        let rig = Rig {
            group: lockstep_group(bots, &server),
            realtime: server.is_realtime(),
            lean: false,
            server,
            shared,
            token,
        };
        for i in 0..bots {
            let name = Self::account(i);
            session::create_account(&rig.shared, rig.addr(), &rig.token, &name, PASSWORD).await?;
            if i >= gms {
                continue;
            }
            rig.ticking(session::set_authority(
                rig.addr(),
                &rig.token,
                &name,
                "admin",
            ))
            .await?;
        }
        Ok(rig)
    }

    /// The options of a v6 test server (the profile's `config.env`, the converted data of `FLYFF_V6_HOME`), changed by `change`.
    pub fn v6_options(change: impl FnOnce(&mut TestServerOptions)) -> Result<TestServerOptions> {
        let home = std::env::var_os("FLYFF_V6_HOME")
            .map(PathBuf::from)
            .context("FLYFF_V6_HOME: the home with the converted v6 data (.dev-v6)")?;
        let text = |p: PathBuf| toml::Value::String(p.display().to_string());
        let mut opts = TestServerOptions::lockstep(crate::PackKind::Real);
        opts.env = profile_env(&repo().join("profiles/v6/config.env"))?;
        opts.config_overrides.extend([
            (
                "paths.overrides_dir".to_owned(),
                text(home.join("overrides")),
            ),
            ("paths.npc_scripts_dir".to_owned(), text(home.join("npc"))),
            (
                "paths.cache_dir".to_owned(),
                text(std::path::absolute(repo().join("target/e2e/v6-cache"))?),
            ),
        ]);
        change(&mut opts);
        Ok(opts)
    }

    /// `FLYFF_BOT_PROFILE=v15`: [`Rig::v6`] and [`Rig::v6_with`] start a V15 server instead (to run the playerbot tests on V15;
    /// with `FLYFF_V6_PRESET=1` the v6 systems are switched on there, [`V6_SYSTEMS`]).
    pub fn on_v15() -> bool {
        std::env::var("FLYFF_BOT_PROFILE").is_ok_and(|v| v.eq_ignore_ascii_case("v15"))
    }

    /// The options of a V15 test server: the data of `FLYFF_V15_RESOURCE`, the profile's `config.env`, the overrides of `FLYFF_V15_HOME`
    /// (`.dev`, only read). `None` when `FLYFF_V15_RESOURCE` is not set (the V15 tests are then skipped).
    pub fn v15_options(
        change: impl FnOnce(&mut TestServerOptions),
    ) -> Result<Option<TestServerOptions>> {
        let Some(resource) = std::env::var_os("FLYFF_V15_RESOURCE").map(PathBuf::from) else {
            return Ok(None);
        };
        let home =
            std::env::var_os("FLYFF_V15_HOME").map_or_else(|| repo().join(".dev"), PathBuf::from);
        let text = |p: PathBuf| toml::Value::String(p.display().to_string());
        let mut opts = TestServerOptions::lockstep(crate::PackKind::Real);
        opts.resource_dir = Some(resource);
        opts.env = profile_env(&repo().join("profiles/retail-v15/config.env"))?;
        opts.config_overrides.extend([
            (
                "paths.overrides_dir".to_owned(),
                text(home.join("overrides")),
            ),
            (
                "paths.npc_scripts_dir".to_owned(),
                text(repo().join("content/npc")),
            ),
            (
                "paths.cache_dir".to_owned(),
                text(std::path::absolute(repo().join("target/e2e/v15-cache"))?),
            ),
        ]);
        // `FLYFF_V6_PRESET=1`: the v6 systems on (`gameplay.v6_*`, the admin page's v6 preset), so the v6 tests check
        // them on V15's data (the plan of 2026-12-12)
        if std::env::var("FLYFF_V6_PRESET").is_ok_and(|v| v == "1") {
            opts.config_overrides.extend(
                V6_SYSTEMS
                    .iter()
                    .map(|k| (format!("gameplay.v6_{k}"), toml::Value::Boolean(true))),
            );
        }
        change(&mut opts);
        Ok(Some(opts))
    }

    /// Stops the server (everything saved), so that another [`Rig`] can run over the same `home`. The bots must be gone.
    pub fn stop(self) -> Result<()> {
        let Rig { server, group, .. } = self;
        drop(group);
        let server =
            Arc::try_unwrap(server).map_err(|_| anyhow::anyhow!("the server is still in use"))?;
        let code = tokio::task::block_in_place(|| server.shutdown());
        ensure!(code == 0, "the server stopped with exit code {code}");
        Ok(())
    }

    pub fn addr(&self) -> SocketAddr {
        self.server.local_addr()
    }

    fn account(i: usize) -> String {
        format!("rigbot{i}")
    }

    /// The character of bot `i`: `Rigbota` to `Rigbotz`, then letters only (`Rigbotba`...), as names allow no digits.
    pub fn name(i: usize) -> String {
        let mut tail = Vec::new();
        let mut n = i;
        loop {
            tail.push(char::from(b'a' + (n % 26) as u8)); // BOUNDS: below 26
            n /= 26;
            if n == 0 {
                break;
            }
        }
        tail.reverse();
        format!("Rigbot{}", tail.into_iter().collect::<String>())
    }

    /// A GM line the administrator runs on behalf of bot `i`, which needs no rights for it. Returns the answer.
    pub async fn as_bot(&self, i: usize, line: &str) -> Result<serde_json::Value> {
        let line = format!("as {} /{line}", Self::name(i));
        self.ticking(session::admin_console(self.addr(), &self.token, &line))
            .await
    }

    /// Switches a world event live (`PUT /admin/api/events/{id}`).
    pub async fn set_event(&self, id: u32, state: u32) -> Result<()> {
        let (addr, auth) = (self.addr(), format!("Bearer {}", self.token));
        let r = self
            .ticking(async move {
                tokio::task::spawn_blocking(move || {
                    let body = serde_json::json!({ "state": state }).to_string();
                    let path = format!("/admin/api/events/{id}");
                    crate::http::json_request(
                        "PUT",
                        addr,
                        &path,
                        &body,
                        &[("Authorization", &auth)],
                    )
                })
                .await?
            })
            .await?;
        ensure!(
            r.status == 200,
            "event {id}: HTTP {}: {}",
            r.status,
            r.text()
        );
        Ok(())
    }

    /// All bots in the world, each in its own task (see [`Crew`]).
    pub async fn crew(self: &Arc<Self>, bots: usize) -> Result<Crew> {
        // every seat of the lockstep group has to play until the last one is in: each bot goes on from its login by itself
        let (mut tx, mut ready) = (Vec::new(), Vec::new());
        for i in 0..bots {
            let (job_tx, jobs) = mpsc::unbounded_channel();
            let (in_tx, in_rx) = oneshot::channel();
            let rig = Arc::clone(self);
            tokio::spawn(async move {
                match rig.bot(i).await {
                    Ok(b) => {
                        let _ = in_tx.send(Ok(()));
                        play(b, jobs).await;
                    }
                    Err(e) => {
                        let _ = in_tx.send(Err(e));
                    }
                }
            });
            tx.push(job_tx);
            ready.push(in_rx);
        }
        for (i, r) in ready.into_iter().enumerate() {
            r.await?.with_context(|| format!("login of bot {i}"))?;
        }
        Ok(Crew { tx })
    }

    /// Runs `f` while the server ticks: an admin request that the game thread answers would wait for ever on a server that stands still.
    pub async fn ticking<T>(&self, f: impl Future<Output = Result<T>>) -> Result<T> {
        if self.realtime {
            return f.await;
        }
        tokio::pin!(f);
        loop {
            tokio::select! {
                r = &mut f => return r,
                () = tokio::time::sleep(std::time::Duration::from_millis(2)) => self.server.step_ticks(1)?,
            }
        }
    }

    /// Bot `i`, with a new character, in the world.
    pub async fn bot(&self, i: usize) -> Result<Bot> {
        let name = Self::name(i);
        let mut c = BotConfig::new(&self.server.base_url(), &Self::account(i), PASSWORD, &name);
        c.shared = Some(Arc::clone(&self.shared));
        c.lean = self.lean;
        c.pace = if self.realtime {
            Pace::RealTime
        } else {
            Pace::Lockstep(self.group.member(i))
        };
        let mut b = Bot::connect(c).await?;
        b.ensure_character().await?;
        b.enter_world().await?;
        Ok(b)
    }

    /// Where the admin "Find on map" sees `name` (a live monster or NPC): `(world, x, z)`.
    pub async fn find(&self, name: &str) -> Result<(u64, f64, f64)> {
        let all = self.find_all(name).await?;
        let h = all.first().with_context(|| format!("no live {name}"))?;
        Ok((h.1, h.2, h.3))
    }

    /// Every live hit of "Find on map": `(object id, world, x, z)`.
    pub async fn find_all(&self, name: &str) -> Result<Vec<(u64, u64, f64, f64)>> {
        let (addr, auth) = (self.addr(), format!("Bearer {}", self.token));
        let path = format!("/admin/api/world/find?q={}", name.replace(' ', "%20"));
        let r = self
            .ticking(async move {
                tokio::task::spawn_blocking(move || {
                    crate::http::get_with(addr, &path, &[("Authorization", &auth)])
                })
                .await?
            })
            .await?;
        ensure!(
            r.status == 200,
            "find {name}: HTTP {}: {}",
            r.status,
            r.text()
        );
        let v: serde_json::Value = serde_json::from_slice(&r.body)?;
        let hit = |h: &serde_json::Value| {
            let id = h["obj_id"].as_u64().filter(|id| *id != 0)?;
            Some((id, h["world"].as_u64()?, h["x"].as_f64()?, h["z"].as_f64()?))
        };
        Ok(v["hits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(hit)
            .collect())
    }
}

/// The lockstep group of a manually ticked in-process server: one tick per round, bulk ticks for the fast-forward, the inbox probe.
pub fn lockstep_group(members: usize, server: &Arc<TestServer>) -> Arc<LockstepGroup> {
    let (one, bulk, probe) = (Arc::clone(server), Arc::clone(server), Arc::clone(server));
    LockstepGroup::with_bulk(
        members,
        Arc::new(move || one.step_ticks(1)),
        Arc::new(move |n| bulk.step_ticks(n)),
        Arc::new(move || probe.game_inbox_len()),
    )
}

/// A GM line, and `frames` (60 a second) of game time for its effect.
pub async fn gm(b: &mut Bot, line: &str, frames: u64) -> Result<()> {
    b.chat(ChatKind::Say, &format!("/{line}")).await?;
    b.run_frames(frames).await?;
    Ok(())
}

type Job = Box<dyn for<'a> FnOnce(&'a mut Bot) -> BoxFuture<'a, ()> + Send>;

/// Several bots for one sequential script: a bot without a job stands still and keeps the time running for the others.
pub struct Crew {
    tx: Vec<mpsc::UnboundedSender<Job>>,
}

async fn play(mut b: Bot, mut jobs: mpsc::UnboundedReceiver<Job>) {
    loop {
        match jobs.try_recv() {
            Ok(job) => job(&mut b).await,
            Err(mpsc::error::TryRecvError::Disconnected) => break,
            Err(mpsc::error::TryRecvError::Empty) => {
                if b.advance().await.is_err() {
                    break; // the next job of this bot reports that it has stopped
                }
            }
        }
    }
}

impl Crew {
    /// Lets bot `i` do `f` (`|b| Box::pin(async move { ... })`) and returns its result.
    pub async fn act<T, F>(&self, i: usize, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(&'a mut Bot) -> BoxFuture<'a, Result<T>> + Send + 'static,
    {
        let (done, result) = oneshot::channel();
        let job: Job = Box::new(move |b| {
            Box::pin(async move {
                let _ = done.send(f(b).await);
            })
        });
        self.tx
            .get(i)
            .context("no such bot")?
            .send(job)
            .map_err(|_| anyhow::anyhow!("bot {i} has stopped"))?;
        result
            .await
            .with_context(|| format!("bot {i} has stopped"))?
    }

    /// What bot `i` knows.
    pub async fn look<T: Send + 'static>(
        &self,
        i: usize,
        f: impl FnOnce(&Bot) -> T + Send + 'static,
    ) -> Result<T> {
        self.act(i, move |b| {
            let t = f(b);
            Box::pin(async move { Ok(t) })
        })
        .await
    }

    /// `seconds` of game time.
    pub async fn wait(&self, seconds: u64) -> Result<()> {
        self.act(0, move |b| {
            Box::pin(async move { Ok(b.run_frames(seconds * 60).await?) })
        })
        .await
    }
}

/// Runs a test on its own runtime; it fails after `seconds` of real time instead of hanging.
pub fn run_test(seconds: u64, test: impl Future<Output = Result<()>>) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()?;
    let r = rt.block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(seconds), test).await
    });
    rt.shutdown_background();
    r.with_context(|| format!("not finished after {seconds} s"))?
}
