//! Couple, campus, honor and cheering actions (Plan/21 §11-§14, Plan/60 §11.6 S-SOCIAL-06 and S-SOCIAL-07; WP-SOCIAL-24): the requests of the
//! couple and campus dialogs as `web/src/features/relation/senders.ts` sends them. Every action settles; the receipt marks the point
//! before it and [`RelationMirror`](crate::bot::relation::RelationMirror), [`ChatLog`](crate::bot::chat::ChatLog) answer what came since.

use super::chat::Receipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

impl Bot {
    /// `Propose{target_name}`.
    pub async fn couple_propose(&mut self, target_name: &str) -> Result<Receipt, BotError> {
        self.request(
            "couple_propose",
            pb::Propose {
                target_name: target_name.to_owned(),
            },
        )
        .await
    }

    /// `Refuse`.
    pub async fn couple_refuse(&mut self) -> Result<Receipt, BotError> {
        self.request("couple_refuse", pb::Refuse {}).await
    }

    /// `CoupleReq`: accepts the proposal.
    pub async fn couple_accept(&mut self) -> Result<Receipt, BotError> {
        self.request("couple_accept", pb::CoupleReq {}).await
    }

    /// `Decouple`.
    pub async fn couple_break(&mut self) -> Result<Receipt, BotError> {
        self.request("couple_break", pb::Decouple {}).await
    }

    /// `CampusInviteReq{target}`: the master invites the character id `target`.
    pub async fn campus_invite(&mut self, target: u32) -> Result<Receipt, BotError> {
        self.request("campus_invite", pb::CampusInviteReq { target })
            .await
    }

    /// `CampusAccept{requester}`.
    pub async fn campus_accept(&mut self, requester: u32) -> Result<Receipt, BotError> {
        self.request("campus_accept", pb::CampusAccept { requester })
            .await
    }

    /// `CampusRefuse{requester}`.
    pub async fn campus_refuse(&mut self, requester: u32) -> Result<Receipt, BotError> {
        self.request("campus_refuse", pb::CampusRefuse { requester })
            .await
    }

    /// `CampusRemoveMember{target}`.
    pub async fn campus_remove(&mut self, target: u32) -> Result<Receipt, BotError> {
        self.request("campus_remove", pb::CampusRemoveMember { target })
            .await
    }

    /// `HonorListReq`: asks for the counters (answered with `HonorListAck`).
    pub async fn honor_list(&mut self) -> Result<Receipt, BotError> {
        self.request("honor_list", pb::HonorListReq {}).await
    }

    /// `HonorChangeReq{id}`: selects the title `id` (`-1` clears).
    pub async fn honor_change(&mut self, id: i32) -> Result<Receipt, BotError> {
        self.request("honor_change", pb::HonorChangeReq { id })
            .await
    }

    /// `Cheering{target_obj}`.
    pub async fn cheer(&mut self, target_obj: u32) -> Result<Receipt, BotError> {
        self.request("cheer", pb::Cheering { target_obj }).await
    }
}
