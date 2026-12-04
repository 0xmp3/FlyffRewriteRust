//! Re-attach of a bot to the avatar that its dropped socket left in the world (Plan/12 §13, RA1-RA3; the reconnector role of the
//! load harness, WP-TEST-14).
//!
//! A bot that drops its socket without a word (`LeaveMode::DropSocket`) leaves the avatar standing in the world for the linger
//! (`gameplay.timewait_close_s`, 10 s) when it is outside a safe region. A new socket that sends `Hello{token, reattach: true}`
//! with the same session token is bound to that avatar: the server answers `HelloAck{OK, reattached = true}` and then replays
//! the join batch from memory (`WorldReadInfo`, `SpawnSelf`, the spawns in view). With no avatar left (the linger ran out, a safe
//! region) the answer is a normal `HelloAck{OK, reattached = false}` followed by the `CharList`.
//!
//! The replay is handled exactly like a join (`on_world_read_info` starts the world again, `on_spawn_self` puts the avatar
//! back); the object id must be the one the bot had (RA1: the avatar did not change).

use super::transport::Link;
use super::{Bot, BotError, BotErrorKind, BotState};
use flyff_proto::{PROTO_HASH, pb};
use std::time::Duration;

/// How a [`Bot::reattach`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reattach {
    /// `HelloAck{reattached = true}`: the avatar of the dropped socket is the bot's again (same object id), the world is loaded.
    Attached,
    /// `HelloAck{reattached = false}`: the avatar was gone; the bot stands at the character select with its list. The caller does
    /// `ensure_character` and `enter_world`.
    Lost,
}

impl Bot {
    /// Opens a new socket and sends `Hello{token, reattach: true}` with the token of the session (the socket was dropped with
    /// [`LeaveMode::DropSocket`](super::LeaveMode::DropSocket) or lost). Returns when the bot is back in the world
    /// ([`Reattach::Attached`]) or at the character select ([`Reattach::Lost`]).
    ///
    /// A `HelloAck` that refuses (`RELOAD_REQUIRED`, `SHUTTING_DOWN`, `BAD_TOKEN`) is the error of the bot, and so is a re-attach that
    /// hands the bot another object id than it had.
    pub async fn reattach(&mut self) -> Result<Reattach, BotError> {
        self.step("reattach");
        let before = self.me.obj_id;
        let link = Link::connect(&format!("ws://{}/ws", self.addr), self.cfg.latency)
            .await
            .map_err(|e| self.error(BotErrorKind::Setup(format!("reattach: {e:#}"))))?;
        self.link = Some(link);
        self.fatal = None;
        self.hello_ack = None;
        self.char_list = None;
        self.lobby_error = None;
        self.time_echoes.clear();
        self.state = BotState::Connecting;
        // the bot's own frame: the server derives the stamp offset of the session from `client_frame` of the Hello, and this socket
        // starts long after frame 0 (`send_hello` sends 0, which is right for the first connect only)
        let frame = self.frame() as u32; // BOUNDS: the wire carries the low 32 bits
        self.send(pb::Hello {
            token: self.token.clone(),
            proto_hash: PROTO_HASH.to_owned(),
            client_build: self
                .cfg
                .client_build
                .clone()
                .unwrap_or_else(|| self.shared.build_id.clone()),
            client_frame: frame,
            reattach: true,
        });
        self.wait_until_real(
            Duration::from_secs(20),
            "the HelloAck of the re-attach",
            |b| b.hello_ack.is_some(),
        )
        .await?;
        let attached = self.hello_ack.as_ref().is_some_and(|a| a.reattached);
        if !attached {
            // the avatar was gone: the normal Hello path, the character list follows the flush wait
            self.wait_until_real(
                Duration::from_secs(30),
                "the CharList after a re-attach that found no avatar",
                |b| b.char_list.is_some(),
            )
            .await?;
            return Ok(Reattach::Lost);
        }
        // the replay is a join: WorldReadInfo, SpawnSelf, the spawns; wait for the avatar and the collision window
        self.wait_until(Duration::from_secs(60), |b| {
            b.state == BotState::InWorld && b.world_ready()
        })
        .await?;
        if self.me.obj_id != before {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "re-attach: the object id changed from {before} to {}",
                self.me.obj_id
            ))));
        }
        Ok(Reattach::Attached)
    }
}
