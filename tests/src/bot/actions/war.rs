//! Guild war actions (Plan/21 §6, Plan/60 §11.6 S-SOCIAL-03; WP-SOCIAL-24): the war tab of the guild window as the browser sends it
//! (`DeclGuildWarReq`, `AcptGuildWarReq`, `SurrenderReq`, `QueryTruceReq`, `AcptTruce`). Every action settles; the receipt marks the point
//! before it and the [`WarMirror`](crate::bot::war::WarMirror) / the chat log answer what came since.

use super::chat::Receipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

impl Bot {
    /// `DeclGuildWarReq{target_name}`: the master declares war on the guild named `target_name`.
    pub async fn war_declare(&mut self, target_name: &str) -> Result<Receipt, BotError> {
        self.request(
            "war_declare",
            pb::DeclGuildWarReq {
                target_name: target_name.to_owned(),
            },
        )
        .await
    }

    /// `AcptGuildWarReq{id_decl_guild}`: the acceptor's master accepts the declaration of the guild `id_decl_guild`.
    pub async fn war_accept(&mut self, id_decl_guild: u32) -> Result<Receipt, BotError> {
        self.request("war_accept", pb::AcptGuildWarReq { id_decl_guild })
            .await
    }

    /// `SurrenderReq`.
    pub async fn war_surrender(&mut self) -> Result<Receipt, BotError> {
        self.request("war_surrender", pb::SurrenderReq {}).await
    }

    /// `QueryTruceReq`.
    pub async fn war_query_truce(&mut self) -> Result<Receipt, BotError> {
        self.request("war_query_truce", pb::QueryTruceReq {}).await
    }

    /// `AcptTruce`.
    pub async fn war_accept_truce(&mut self) -> Result<Receipt, BotError> {
        self.request("war_accept_truce", pb::AcptTruce {}).await
    }

    /// Swings at the mover `target` until a `MoverDeath` of it arrives or `swings` swings were made (one every 1.1 s, standing next to it).
    /// Returns whether the target died. The caller has walked the bot next to the target.
    pub async fn swing_until_dead(&mut self, target: u32, swings: u32) -> Result<bool, BotError> {
        self.step("swing_until_dead");
        for _ in 0..swings {
            self.swing(target, 66).await?;
            if self.fight.dead(target) {
                self.run_frames(10).await?;
                return Ok(true);
            }
        }
        Ok(self.fight.dead(target))
    }
}
