//! Guild actions (Plan/21 §5, Plan/60 §11.6 S-SOCIAL-02; WP-SOCIAL-24): the requests of the guild windows as the browser sends them
//! (`web/src/features/guild/senders.ts`). Every action sends ONE message and settles ([`Bot::request`]); the [`Receipt`] marks the point
//! before it, and the mirrors answer what came since (`guild().since(seq0)`, `chat_log().defined_since(tid, seq0)`). A refusal of the server
//! is mostly silence, so "nothing changed" is a statement about the mirrors after the settle time, not about a missing answer.

use super::chat::Receipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

impl Bot {
    /// `GuildInviteReq{target_obj}`: invites the player with the object id `target_obj` (in view).
    pub async fn guild_invite(&mut self, target_obj: u32) -> Result<Receipt, BotError> {
        self.request("guild_invite", pb::GuildInviteReq { target_obj })
            .await
    }

    /// `AddGuildMemberReq{inviter}`: accepts the invitation of the master / member with the character id `inviter`.
    pub async fn guild_accept(&mut self, inviter: u32) -> Result<Receipt, BotError> {
        self.request("guild_accept", pb::AddGuildMemberReq { inviter })
            .await
    }

    /// `IgnoreGuildInvite{inviter}`: declines.
    pub async fn guild_decline(&mut self, inviter: u32) -> Result<Receipt, BotError> {
        self.request("guild_decline", pb::IgnoreGuildInvite { inviter })
            .await
    }

    /// `RemoveGuildMemberReq{id_player}`: the own id leaves the guild, another id is a kick.
    pub async fn guild_remove(&mut self, id_player: u32) -> Result<Receipt, BotError> {
        self.request("guild_remove", pb::RemoveGuildMemberReq { id_player })
            .await
    }

    /// `DestroyGuildReq`.
    pub async fn guild_destroy(&mut self) -> Result<Receipt, BotError> {
        self.request("guild_destroy", pb::DestroyGuildReq {}).await
    }

    /// `GuildMemberLevelReq{id_player, rank}`.
    pub async fn guild_rank(&mut self, id_player: u32, rank: i32) -> Result<Receipt, BotError> {
        self.request("guild_rank", pb::GuildMemberLevelReq { id_player, rank })
            .await
    }

    /// `GuildClassReq{up, id_player}`.
    pub async fn guild_class(&mut self, id_player: u32, up: bool) -> Result<Receipt, BotError> {
        self.request("guild_class", pb::GuildClassReq { up, id_player })
            .await
    }

    /// `GuildNicknameReq{id_player, alias}`.
    pub async fn guild_nickname(
        &mut self,
        id_player: u32,
        alias: &str,
    ) -> Result<Receipt, BotError> {
        self.request(
            "guild_nickname",
            pb::GuildNicknameReq {
                id_player,
                alias: alias.to_owned(),
            },
        )
        .await
    }

    /// `ChgMasterReq{new_master}`.
    pub async fn guild_chg_master(&mut self, new_master: u32) -> Result<Receipt, BotError> {
        self.request("guild_chg_master", pb::ChgMasterReq { new_master })
            .await
    }

    /// `GuildAuthorityReq{power}`: the five permission words.
    pub async fn guild_authority(&mut self, power: [u32; 5]) -> Result<Receipt, BotError> {
        self.request(
            "guild_authority",
            pb::GuildAuthorityReq {
                power: power.to_vec(),
            },
        )
        .await
    }

    /// `GuildPenyaReq{rank, penya}`: the salary of one rank.
    pub async fn guild_salary(&mut self, rank: u32, penya: u32) -> Result<Receipt, BotError> {
        self.request("guild_salary", pb::GuildPenyaReq { rank, penya })
            .await
    }

    /// `GuildSetNameReq{name}`: the first naming of an unnamed guild.
    pub async fn guild_set_name(&mut self, name: &str) -> Result<Receipt, BotError> {
        self.request(
            "guild_set_name",
            pb::GuildSetNameReq {
                name: name.to_owned(),
            },
        )
        .await
    }

    /// `QuerySetGuildName{item_obj_id, name}`: the rename scroll.
    pub async fn guild_rename_scroll(
        &mut self,
        item_obj_id: u32,
        name: &str,
    ) -> Result<Receipt, BotError> {
        self.request(
            "guild_rename_scroll",
            pb::QuerySetGuildName {
                item_obj_id,
                name: name.to_owned(),
            },
        )
        .await
    }

    /// `GuildLogoReq{logo}`.
    pub async fn guild_logo(&mut self, logo: u32) -> Result<Receipt, BotError> {
        self.request("guild_logo", pb::GuildLogoReq { logo }).await
    }

    /// `GuildContributionReq{gold, item_flag}`: penya (`item_flag` false) into the guild.
    pub async fn guild_contribute(&mut self, gold: i32) -> Result<Receipt, BotError> {
        self.request(
            "guild_contribute",
            pb::GuildContributionReq {
                gold,
                item_flag: false,
                pxp: false,
            },
        )
        .await
    }

    /// `GuildNoticeReq{notice}`.
    pub async fn guild_notice(&mut self, notice: &str) -> Result<Receipt, BotError> {
        self.request(
            "guild_notice",
            pb::GuildNoticeReq {
                notice: notice.to_owned(),
            },
        )
        .await
    }

    /// `CreateGuildCloak`.
    pub async fn guild_cloak(&mut self) -> Result<Receipt, BotError> {
        self.request("guild_cloak", pb::CreateGuildCloak {}).await
    }

    /// The object id of the player with the character id `id_player` in view (the guild invitation names an object).
    pub fn obj_of_player(&self, id_player: u32) -> Option<u32> {
        self.players_in_view()
            .into_iter()
            .find(|p| p.id_player == id_player)
            .map(|p| p.obj)
    }
}
