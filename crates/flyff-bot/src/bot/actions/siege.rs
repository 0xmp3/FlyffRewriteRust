//! Guild siege actions (Plan/21 §7, Plan/60 §11.6 S-SOCIAL-04; WP-SOCIAL-24): the requests of the siege windows at the siege NPC
//! (`InGuildCombat`, `OutGuildCombat`, `JoinGuildCombat`, `SelectPlayerGuildCombat`, `SelectMapGuildCombat`, `RequestStatus`,
//! `GetPenyaGuildGuildCombat`, `GetPenyaPlayerGuildCombat`, `TeleGuildCombat`, `PlayerPointGuildCombat`) as `web/src/features/events/siege/senders.ts`
//! sends them. The answers are `GuildCombat` sub-messages, kept in order by the [`SiegeMirror`](crate::bot::siege::SiegeMirror).

use super::chat::Receipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

impl Bot {
    /// `InGuildCombat{GcInWindow}`: opens the bid window (`GC_IN_WINDOW`). `false` when the server stays silent.
    pub async fn siege_bid_window(&mut self) -> Result<bool, BotError> {
        let n = self
            .siege
            .msgs
            .iter()
            .filter(|m| matches!(m.sub, pb::guild_combat::Sub::GcInWindow(_)))
            .count();
        let (_, ok) = self
            .request_until(
                "siege_bid_window",
                pb::InGuildCombat {
                    sub: Some(pb::in_guild_combat::Sub::GcInWindow(
                        pb::in_guild_combat::GcInWindow {},
                    )),
                },
                move |b| {
                    b.siege
                        .msgs
                        .iter()
                        .filter(|m| matches!(m.sub, pb::guild_combat::Sub::GcInWindow(_)))
                        .count()
                        > n
                },
            )
            .await?;
        Ok(ok)
    }

    /// `InGuildCombat{GcInApp{penya}}`: bids `penya`.
    pub async fn siege_bid(&mut self, penya: u32) -> Result<Receipt, BotError> {
        self.request(
            "siege_bid",
            pb::InGuildCombat {
                sub: Some(pb::in_guild_combat::Sub::GcInApp(
                    pb::in_guild_combat::GcInApp { penya },
                )),
            },
        )
        .await
    }

    /// `OutGuildCombat`: cancels the bid.
    pub async fn siege_cancel(&mut self) -> Result<Receipt, BotError> {
        self.request("siege_cancel", pb::OutGuildCombat {}).await
    }

    /// `RequestStatus`: the ranking (`GC_REQUEST_STATUS`).
    pub async fn siege_status(&mut self) -> Result<Receipt, BotError> {
        self.request("siege_status", pb::RequestStatus {}).await
    }

    /// `JoinGuildCombat`: enters the arena at the siege NPC.
    pub async fn siege_join(&mut self) -> Result<Receipt, BotError> {
        self.request("siege_join", pb::JoinGuildCombat {}).await
    }

    /// `SelectPlayerGuildCombat{window, defender, ids}`: `window` true only asks for the line-up window.
    pub async fn siege_select(
        &mut self,
        window: bool,
        defender: u32,
        ids: &[u32],
    ) -> Result<Receipt, BotError> {
        self.request(
            "siege_select",
            pb::SelectPlayerGuildCombat {
                window,
                defender,
                ids: ids.to_vec(),
            },
        )
        .await
    }

    /// `SelectMapGuildCombat{map}`.
    pub async fn siege_select_map(&mut self, map: i32) -> Result<Receipt, BotError> {
        self.request("siege_select_map", pb::SelectMapGuildCombat { map })
            .await
    }

    /// `GetPenyaGuildGuildCombat`: the master's claim.
    pub async fn siege_claim_guild(&mut self) -> Result<Receipt, BotError> {
        self.request("siege_claim_guild", pb::GetPenyaGuildGuildCombat {})
            .await
    }

    /// `GetPenyaPlayerGuildCombat`: the best player's claim.
    pub async fn siege_claim_player(&mut self) -> Result<Receipt, BotError> {
        self.request("siege_claim_player", pb::GetPenyaPlayerGuildCombat {})
            .await
    }

    /// `TeleGuildCombat`: the teleport inside the arena.
    pub async fn siege_tele(&mut self) -> Result<Receipt, BotError> {
        self.request("siege_tele", pb::TeleGuildCombat {}).await
    }

    /// `PlayerPointGuildCombat`: the person ranking.
    pub async fn siege_player_points(&mut self) -> Result<Receipt, BotError> {
        self.request("siege_player_points", pb::PlayerPointGuildCombat {})
            .await
    }

    /// Waits until the siege state of the bot's mirror satisfies `pred(state, war_state)`; `within` seconds of bot time. `false` on a timeout.
    pub async fn wait_siege_state(
        &mut self,
        within: std::time::Duration,
        pred: impl Fn(i32, i32) -> bool,
    ) -> Result<bool, BotError> {
        self.step("wait_siege_state");
        let until = self.frame() + (within.as_secs_f64() * 60.0) as u64;
        loop {
            if let (Some(s), Some(w)) = (self.siege.state, self.siege.war_state)
                && pred(s, w)
            {
                return Ok(true);
            }
            if self.frame() >= until {
                return Ok(false);
            }
            self.advance().await?;
        }
    }
}
