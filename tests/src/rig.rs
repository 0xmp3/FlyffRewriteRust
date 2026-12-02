//! A v6 server with lockstep bots in a few lines: `let rig = Rig::v6(1)?; let mut b = rig.bot(0).await?;`.
//!
//! The server has its own temporary home (a new database every time: nothing is left over from another test), the profile's `config.env`
//! and the converted data of a v6 home (`FLYFF_V6_HOME`, only read). The derived assets are kept in `target/e2e/v6-cache`.

use crate::bot::assets::BotShared;
use crate::bot::lockstep::LockstepGroup;
use crate::bot::{Bot, BotConfig, ChatKind, Pace, session};
use crate::server::{TestServer, TestServerOptions};
use anyhow::{Context, Result, ensure};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PASSWORD: &str = "test";

pub struct Rig {
    pub server: Arc<TestServer>,
    group: Arc<LockstepGroup>,
    shared: Arc<BotShared>,
    token: String,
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
    /// A v6 server for `bots` bots that are game masters.
    pub async fn v6(bots: usize) -> Result<Rig> {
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
        let server = Arc::new(tokio::task::spawn_blocking(move || TestServer::start(opts)).await??);
        let token = server.admin_token()?;
        let shared = BotShared::load(server.local_addr()).await?;
        let rig = Rig {
            group: LockstepGroup::for_server(bots, &server),
            server,
            shared,
            token,
        };
        for i in 0..bots {
            let name = Self::account(i);
            session::create_account(&rig.shared, rig.addr(), &rig.token, &name, PASSWORD).await?;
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

    pub fn addr(&self) -> SocketAddr {
        self.server.local_addr()
    }

    fn account(i: usize) -> String {
        format!("rigbot{i}")
    }

    /// Runs `f` while the server ticks: an admin request that the game thread answers would wait for ever on a server that stands still.
    pub async fn ticking<T>(&self, f: impl Future<Output = Result<T>>) -> Result<T> {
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
        let name = format!("Rigbot{}", char::from(b'a' + u8::try_from(i)?));
        let mut c = BotConfig::new(&self.server.base_url(), &Self::account(i), PASSWORD, &name);
        c.shared = Some(Arc::clone(&self.shared));
        c.pace = Pace::Lockstep(self.group.member(i));
        let mut b = Bot::connect(c).await?;
        b.ensure_character().await?;
        b.enter_world().await?;
        Ok(b)
    }

    /// Where the admin "Find on map" sees `name` (a live monster or NPC): `(world, x, z)`.
    pub async fn find(&self, name: &str) -> Result<(u64, f64, f64)> {
        let (addr, auth) = (self.addr(), format!("Bearer {}", self.token));
        let path = format!("/admin/api/world/find?q={name}");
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
        v["hits"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|h| h["obj_id"].as_u64().is_some_and(|id| id != 0))
            .and_then(|h| Some((h["world"].as_u64()?, h["x"].as_f64()?, h["z"].as_f64()?)))
            .with_context(|| format!("no live {name}"))
    }
}

/// A GM line, and `frames` (60 a second) of game time for its effect.
pub async fn gm(b: &mut Bot, line: &str, frames: u64) -> Result<()> {
    b.chat(ChatKind::Say, &format!("/{line}")).await?;
    b.run_frames(frames).await?;
    Ok(())
}
