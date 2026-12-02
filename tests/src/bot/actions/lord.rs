//! The lord requests (task tests-m7, WP-TEST-26; Plan/22 §9): deposit and pledge at the Lord Manager's candidacy menu, the vote, a lord event and a lord
//! skill. Refusals are `DefinedText` ids (`E001` ... `E005` of the lord texts); the answers of a good request are the
//! [`LordMirror`](crate::bot::lord::LordMirror) messages.

use super::event::EventReceipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

impl Bot {
    /// `ElectionAddDepositReq{total}`: sets the deposit to `total` penya (the difference to the previous deposit comes out of the purse).
    pub async fn election_deposit(&mut self, total: i64) -> Result<EventReceipt, BotError> {
        self.event_request("election_deposit", pb::ElectionAddDepositReq { total })
            .await
    }

    /// `ElectionSetPledgeReq{pledge}`.
    pub async fn election_pledge(&mut self, pledge: &str) -> Result<EventReceipt, BotError> {
        self.event_request(
            "election_pledge",
            pb::ElectionSetPledgeReq {
                pledge: pledge.to_owned(),
            },
        )
        .await
    }

    /// `ElectionIncVoteReq{candidate}`: one vote for the candidate (character id).
    pub async fn election_vote(&mut self, candidate: u32) -> Result<EventReceipt, BotError> {
        self.event_request("election_vote", pb::ElectionIncVoteReq { candidate })
            .await
    }

    /// `LEventCreateReq{e_index, i_index}`: the lord starts an EXP and a drop boost (the cost comes from the tables: perins first).
    pub async fn levent_create(
        &mut self,
        e_index: i32,
        i_index: i32,
    ) -> Result<EventReceipt, BotError> {
        self.event_request("levent_create", pb::LEventCreateReq { e_index, i_index })
            .await
    }

    /// `LordSkillUseReq{skill, target_name}`: the lord casts a lord skill; the cool-down is in the next `LordSkillTick` (to the lord only).
    pub async fn lord_skill(
        &mut self,
        skill: i32,
        target_name: &str,
    ) -> Result<EventReceipt, BotError> {
        self.event_request(
            "lord_skill",
            pb::LordSkillUseReq {
                skill,
                target_name: target_name.to_owned(),
            },
        )
        .await
    }
}
