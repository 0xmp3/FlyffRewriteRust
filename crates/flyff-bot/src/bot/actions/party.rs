//! Party actions (Plan/60 §11.4 `party_invite`, `party_accept`, `party_leave`; §11.6 S-PARTY-01; WP-TEST-22): the invitation, the accept
//! and the leave of Plan/21 §4.2/§4.3 as the browser sends them (`web/src/features/party/senders.ts`), plus the lookups a script needs
//! (the character id of a player in view). Every action waits for the message that proves its effect and reports the numbers.

use crate::bot::party::{Invite, InviteCancel, PartyState};
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// Frames to wait for an answer.
pub const PARTY_WAIT_FRAMES: u64 = 240;

/// What a `MemberRequest` did, seen by the leader.
#[derive(Clone, Debug, PartialEq)]
pub struct InviteReport {
    /// The fight-log sequence number before the request.
    pub seq0: u64,
    /// The invitee's character id.
    pub member: u32,
    /// The refusal the leader was told (`PartyRequestCancel`), if any.
    pub refused: Option<InviteCancel>,
}

/// A player in view: object id, character id, name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerView {
    /// Object id.
    pub obj: u32,
    /// Character id (`id_player`).
    pub id_player: u32,
    /// Name.
    pub name: String,
}

impl Bot {
    /// The character id of the bot (`id_player`).
    pub fn character_id(&self) -> u32 {
        self.me.id_player
    }

    /// The level of the player `id_player` in view (`None`: not in view, or its level not known).
    pub fn player_level(&self, id_player: u32) -> Option<u32> {
        self.world
            .players()
            .find(|e| e.id_player == id_player)
            .map(|e| e.level)
            .filter(|l| *l > 0)
    }

    /// The players in view (not the bot), nearest first is not promised.
    pub fn players_in_view(&self) -> Vec<PlayerView> {
        self.world
            .players()
            .map(|e| PlayerView {
                obj: e.id,
                id_player: e.id_player,
                name: e.name.clone(),
            })
            .collect()
    }

    /// The player in view named `name`.
    pub fn player_named(&self, name: &str) -> Option<PlayerView> {
        self.players_in_view().into_iter().find(|p| p.name == name)
    }

    /// `MemberRequest{member_id, troupe}`: invites a player. Waits a moment for a refusal (`PartyRequestCancel`: already in a party,
    /// invitations off, offline); a normal invitation is answered only when the invitee decides.
    pub async fn party_invite(
        &mut self,
        member: u32,
        troupe: bool,
    ) -> Result<InviteReport, BotError> {
        self.step("party_invite");
        let seq0 = self.fight.seq();
        let n0 = self.party.cancels.len();
        self.send(pb::MemberRequest {
            member_id: member,
            troupe,
        });
        // a refusal comes within a tick; an invitation that went through is silent for the leader
        let until = self.frame() + 45;
        while self.party.cancels.len() == n0 && self.frame() < until {
            self.advance().await?;
        }
        Ok(InviteReport {
            seq0,
            member,
            refused: self.party.cancels.get(n0).copied(),
        })
    }

    /// Waits for an invitation (`PartyRequest`) newer than the `n0` the bot had when it started waiting, within `within` frames.
    pub async fn wait_party_invite(&mut self, n0: usize, within: u64) -> Result<Invite, BotError> {
        self.step("wait_party_invite");
        let until = self.frame() + within;
        while self.party.invites.len() <= n0 && self.frame() < until {
            self.advance().await?;
        }
        self.party
            .invites
            .get(n0)
            .cloned()
            .ok_or_else(|| self.error(BotErrorKind::Timeout("a PartyRequest (invitation)".into())))
    }

    /// `AddPartyMember{leader_id}`: accepts the last invitation (or the one of `leader`) and waits until the bot is in the party.
    pub async fn party_accept(&mut self, leader: u32) -> Result<PartyState, BotError> {
        self.step("party_accept");
        self.send(pb::AddPartyMember { leader_id: leader });
        self.wait_in_party(PARTY_WAIT_FRAMES).await
    }

    /// Waits until a `PartyMember` made the bot a member of a party.
    pub async fn wait_in_party(&mut self, within: u64) -> Result<PartyState, BotError> {
        let until = self.frame() + within;
        while !self.party.in_party() && self.frame() < until {
            self.advance().await?;
        }
        self.party
            .party
            .clone()
            .ok_or_else(|| self.error(BotErrorKind::Timeout("PartyMember (joined)".into())))
    }

    /// `MemberRequestCancel{leader_id, mode}`: declines the last invitation.
    pub async fn party_decline(&mut self, leader: u32, mode: i32) -> Result<(), BotError> {
        self.step("party_decline");
        self.send(pb::MemberRequestCancel {
            leader_id: leader,
            mode,
        });
        self.run_frames(30).await
    }

    /// `RemovePartyMember{member_id}`: the bot leaves its party (its own id) or, as the leader, removes `member`. Waits until the bot's
    /// party record is gone (when it removed itself) or changed.
    pub async fn party_remove(&mut self, member: u32) -> Result<(), BotError> {
        self.step("party_remove");
        let n0 = self.party.members.len();
        self.send(pb::RemovePartyMember { member_id: member });
        let until = self.frame() + PARTY_WAIT_FRAMES;
        while self.party.members.len() == n0 && self.frame() < until {
            self.advance().await?;
        }
        if self.party.members.len() == n0 {
            return Err(self.error(BotErrorKind::Timeout(
                "PartyMember (after RemovePartyMember)".into(),
            )));
        }
        Ok(())
    }

    /// `PartyAllowJoinReq{mode}`: the leader of a party sets whether it recruits (needs `features.party_find`, on by default). Settles.
    pub async fn party_allow_join(&mut self, allow: bool) -> Result<(), BotError> {
        self.request(
            "party_allow_join",
            pb::PartyAllowJoinReq {
                mode: i32::from(allow),
            },
        )
        .await?;
        Ok(())
    }

    /// The bot leaves its party.
    pub async fn party_leave(&mut self) -> Result<(), BotError> {
        let me = self.me.id_player;
        self.party_remove(me).await
    }
}
