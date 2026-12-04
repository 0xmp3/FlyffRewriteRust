//! Messenger actions (Plan/21 §9, Plan/60 §11.6 S-SOCIAL-05; WP-SOCIAL-24): the friend requests, the accept, the states, the block toggle,
//! the notes and the friend summon as the messenger window sends them (`web/src/features/messenger/senders.ts`). Every action settles; the
//! receipt marks the point before it and [`MessengerMirror`](crate::bot::messenger::MessengerMirror), [`ChatLog`](crate::bot::chat::ChatLog)
//! answer what came since.

use super::chat::Receipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

impl Bot {
    /// `AddFriendRequestReq{target}`: asks the character id `target` (in view or not) to become a friend.
    pub async fn friend_request(&mut self, target: u32) -> Result<Receipt, BotError> {
        self.request("friend_request", pb::AddFriendRequestReq { target })
            .await
    }

    /// `AddFriendNameRequestReq{name}`: the same by name.
    pub async fn friend_request_name(&mut self, name: &str) -> Result<Receipt, BotError> {
        self.request(
            "friend_request_name",
            pb::AddFriendNameRequestReq {
                name: name.to_owned(),
            },
        )
        .await
    }

    /// `AddFriendReq{requester}`: accepts the request of the character id `requester`.
    pub async fn friend_accept(&mut self, requester: u32) -> Result<Receipt, BotError> {
        self.request("friend_accept", pb::AddFriendReq { requester })
            .await
    }

    /// `AddFriendCancelReq{requester}`: declines it.
    pub async fn friend_decline(&mut self, requester: u32) -> Result<Receipt, BotError> {
        self.request("friend_decline", pb::AddFriendCancelReq { requester })
            .await
    }

    /// `RemoveFriendReq{id_friend}`.
    pub async fn friend_remove(&mut self, id_friend: u32) -> Result<Receipt, BotError> {
        self.request("friend_remove", pb::RemoveFriendReq { id_friend })
            .await
    }

    /// `SetFriendStateReq{state}`.
    pub async fn friend_set_state(&mut self, state: i32) -> Result<Receipt, BotError> {
        self.request("friend_set_state", pb::SetFriendStateReq { state })
            .await
    }

    /// `GetFriendStateReq`.
    pub async fn friend_get_states(&mut self) -> Result<Receipt, BotError> {
        self.request("friend_get_states", pb::GetFriendStateReq {})
            .await
    }

    /// `FriendInterceptStateReq{id_friend}`: toggles the block flag.
    pub async fn friend_block_toggle(&mut self, id_friend: u32) -> Result<Receipt, BotError> {
        self.request("friend_block", pb::FriendInterceptStateReq { id_friend })
            .await
    }

    /// `SendTag{to, text}`: an offline note to a friend; `InsertTagResult` answers when the friend is offline.
    pub async fn friend_note(&mut self, to: u32, text: &str) -> Result<Receipt, BotError> {
        self.request(
            "friend_note",
            pb::SendTag {
                to,
                text: text.to_owned(),
            },
        )
        .await
    }

    /// `BlockReq{gu, target_name}`: relays a refusal notice (codes 4..=8) to an online player.
    pub async fn block_notice(&mut self, gu: u32, target_name: &str) -> Result<Receipt, BotError> {
        self.request(
            "block_notice",
            pb::BlockReq {
                gu,
                target_name: target_name.to_owned(),
            },
        )
        .await
    }

    /// `SummonFriend{data, name}`: summons the friend `name` with the scroll the last `Summon{Friend}` named (`data`).
    pub async fn friend_summon(&mut self, data: u32, name: &str) -> Result<Receipt, BotError> {
        self.request(
            "friend_summon",
            pb::SummonFriend {
                data,
                name: name.to_owned(),
            },
        )
        .await
    }

    /// `SummonFriendConfirm{summoner_obj, data}`.
    pub async fn friend_summon_confirm(
        &mut self,
        summoner_obj: u32,
        data: u32,
    ) -> Result<Receipt, BotError> {
        self.request(
            "friend_summon_confirm",
            pb::SummonFriendConfirm { summoner_obj, data },
        )
        .await
    }

    /// `SummonFriendCancel{summoner_obj, data}`.
    pub async fn friend_summon_cancel(
        &mut self,
        summoner_obj: u32,
        data: u32,
    ) -> Result<Receipt, BotError> {
        self.request(
            "friend_summon_cancel",
            pb::SummonFriendCancel { summoner_obj, data },
        )
        .await
    }

    /// `QueryPlayerDataReq{id_player, version}`: asks for the player data of a character (answered with `QueryPlayerDataNtf`).
    pub async fn query_player_data(
        &mut self,
        id_player: u32,
        version: i32,
    ) -> Result<Receipt, BotError> {
        self.request(
            "query_player_data",
            pb::QueryPlayerDataReq { id_player, version },
        )
        .await
    }
}
