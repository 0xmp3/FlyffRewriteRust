//! The secret-room requests of the Secret Room Manager menus (task tests-m7, WP-TEST-26; Plan/22 §11.2): 84 tender, 85 view, 86 line-up, 87 entrance, 103
//! cancel. Every handler of the server needs an NPC with the menu within `gameplay.npc_menu_range` in the player's world and layer (VR-012) and answers
//! silently otherwise: the receipts say what came back. The answers are the [`SecretRoomMirror`](crate::bot::secretroom::SecretRoomMirror) messages, the
//! purse and the defined texts.

use super::event::EventReceipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

impl Bot {
    /// `SecretRoomTender{penya}` (menu 84): bids (or raises to) `penya` for the guild; the purse pays the difference to the previous bid.
    pub async fn sr_tender(&mut self, penya: i32) -> Result<EventReceipt, BotError> {
        self.event_request("sr_tender", pb::SecretRoomTender { penya })
            .await
    }

    /// `SecretRoomTenderCancelReturn` (menu 103): cancels the tender; 80 % of it comes back into the purse.
    pub async fn sr_cancel(&mut self) -> Result<EventReceipt, BotError> {
        self.event_request("sr_cancel", pb::SecretRoomTenderCancelReturn {})
            .await
    }

    /// `SecretRoomTenderViewReq` (menu 85): the answer is a `SecretRoomTenderViewNtf` (own bid, rank, seconds to the next opening, the ranked guilds).
    pub async fn sr_view(&mut self) -> Result<(EventReceipt, bool), BotError> {
        let n = self.secret_room.tender_views.len();
        self.event_request_until("sr_view", pb::SecretRoomTenderViewReq {}, move |b| {
            b.secret_room.tender_views.len() > n
        })
        .await
    }

    /// `SecretRoomTenderOpenWndReq` (menu 84 window): the answer is a `SecretRoomTenderOpenWndNtf` (the minimum and the own bid).
    pub async fn sr_window(&mut self) -> Result<(EventReceipt, bool), BotError> {
        let n = self.secret_room.tender_windows.len();
        self.event_request_until("sr_window", pb::SecretRoomTenderOpenWndReq {}, move |b| {
            b.secret_room.tender_windows.len() > n
        })
        .await
    }

    /// `SecretRoomLineUpOpenWndReq` (menu 86 window): the answer is a `SecretRoomLineUpOpenWndNtf` (the limits and the stored line-up).
    pub async fn sr_lineup_window(&mut self) -> Result<(EventReceipt, bool), BotError> {
        let n = self.secret_room.lineup_windows.len();
        self.event_request_until(
            "sr_lineup_window",
            pb::SecretRoomLineUpOpenWndReq {},
            move |b| b.secret_room.lineup_windows.len() > n,
        )
        .await
    }

    /// `SecretRoomLineUpMember{ids}` (menu 86): submits the line-up (character ids). A list that is not a set of the guild's members is dropped whole
    /// and silently (VR-065); a good one answers `TID_GAME_SECRETROOM_LINEUPCOMPLETE`.
    pub async fn sr_lineup(&mut self, ids: &[u32]) -> Result<EventReceipt, BotError> {
        self.event_request(
            "sr_lineup",
            pb::SecretRoomLineUpMember { ids: ids.to_vec() },
        )
        .await
    }

    /// `SecretRoomEntrance` (menu 87): into the guild's room during the entrance, the wait and the war.
    pub async fn sr_enter(&mut self) -> Result<EventReceipt, BotError> {
        self.event_request("sr_enter", pb::SecretRoomEntrance {})
            .await
    }

    /// `SecretRoomTeleportToNpc`: from a room (151..167) back to the manager's town.
    pub async fn sr_teleport_to_npc(&mut self) -> Result<EventReceipt, BotError> {
        self.event_request("sr_teleport_to_npc", pb::SecretRoomTeleportToNpc {})
            .await
    }

    /// `SecretRoomTeleportToDungeon` (menu 100, the West NPC): into the hunting ground 151 for the guild that owns the area.
    pub async fn sr_teleport_to_dungeon(&mut self) -> Result<EventReceipt, BotError> {
        self.event_request("sr_teleport_to_dungeon", pb::SecretRoomTeleportToDungeon {})
            .await
    }
}
