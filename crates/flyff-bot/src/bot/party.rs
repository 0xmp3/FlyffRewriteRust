//! The party as the bot sees it (Plan/60 §11.1, §11.6 S-PARTY-01; WP-TEST-22): the party record of the last `PartyMember`, the invitations
//! received and refused, the party EXP and level (`PartyExp`), the share modes and every `ErrorParty`, each with the global sequence
//! number of the fight log so that "the invitation came before the accept" and "the `PartyExp` came with the kill's `SetExperience`" are
//! exact statements. The rules are the ones of `web/src/features/party/reducers.ts`: a `PartyMember` without a party record means the bot
//! is no longer in a party (it left, was removed, or the party was dissolved).

use flyff_proto::pb;

/// Records kept per list.
const CAP: usize = 2_000;

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

/// The party record of the last `PartyMember` (`CParty::Serialize`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyState {
    /// The party id.
    pub party_id: u32,
    /// 0 normal, 1 advanced (named).
    pub kind_troupe: i32,
    /// The party level.
    pub level: i32,
    /// The party EXP.
    pub exp: i32,
    /// The party skill points.
    pub point: i32,
    /// 0 by level, 1 by contribution.
    pub exp_mode: i32,
    /// 0 finder, 1 round robin, 2 leader, 3 random.
    pub item_mode: i32,
    /// The name of an advanced party.
    pub name: String,
    /// The members' character ids, the leader first.
    pub members: Vec<u32>,
}

impl PartyState {
    fn of(p: &pb::PartyInfo) -> PartyState {
        PartyState {
            party_id: p.party_id,
            kind_troupe: p.kind_troupe,
            level: p.level,
            exp: p.exp,
            point: p.point,
            exp_mode: p.share_exp_mode,
            item_mode: p.share_item_mode,
            name: p.name.clone(),
            members: p.members.iter().map(|m| m.id_player).collect(),
        }
    }

    /// The leader (the first member).
    pub fn leader(&self) -> Option<u32> {
        self.members.first().copied()
    }
}

/// A `PartyRequest` the bot received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The inviting leader's character id.
    pub leader_id: u32,
    /// The leader's name.
    pub leader_name: String,
    /// The leader's level.
    pub leader_level: u32,
    /// The invited character (the bot).
    pub member_id: u32,
    /// An invitation to an advanced party.
    pub troupe: bool,
}

/// A `PartyRequestCancel` (the invitation failed or was declined).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InviteCancel {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The leader's character id.
    pub leader_id: u32,
    /// The invited character.
    pub member_id: u32,
    /// 0 declined, 1 in a party already, 2 failed to enter, 3 invitations off, 4 on another server.
    pub mode: i32,
}

/// A `PartyMember`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberEvent {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The member that joined or left (0 at the login).
    pub changed: u32,
    /// The leader's name.
    pub leader_name: String,
    /// The name of the changed member.
    pub member_name: String,
    /// The party after the change (`None`: the bot is not in a party any more).
    pub party: Option<PartyState>,
}

/// A `PartyExp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartyExpRecord {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The party EXP after the kill.
    pub exp: i32,
    /// The party level.
    pub level: i32,
    /// The party points.
    pub point: i32,
}

/// The bot's party.
#[derive(Clone, Debug, Default)]
pub struct PartyMirror {
    /// The party the bot is in.
    pub party: Option<PartyState>,
    /// Every `PartyMember`, in order.
    pub members: Vec<MemberEvent>,
    /// Every invitation received.
    pub invites: Vec<Invite>,
    /// Every `PartyRequestCancel`.
    pub cancels: Vec<InviteCancel>,
    /// Every `PartyExp`.
    pub exp: Vec<PartyExpRecord>,
    /// `(seq, frame, code, skill)` of every `ErrorParty`.
    pub errors: Vec<(u64, u64, u32, u32)>,
    /// `(seq, frame, mode, time_ms, on, point)` of every `SetPartyMode`.
    pub modes: Vec<(u64, u64, i32, u32, bool, i32)>,
    /// `(seq, mode)` of `PartyChangeExpModeNtf`.
    pub exp_mode_changes: Vec<(u64, i32)>,
    /// `(seq, frame, new_leader)` of `AddPartyChangeLeader`.
    pub leader_changes: Vec<(u64, u64, u32)>,
    /// `(seq, mode)` of `PartyChangeItemModeNtf`.
    pub item_mode_changes: Vec<(u64, i32)>,
    /// `(seq, name)` of `PartyChangeTroup` (the advanced party's name) and of `PartyChangeName`.
    pub troup_names: Vec<(u64, String)>,
    /// `(seq, name)` of every `PartyChangeName`.
    pub names: Vec<(u64, String)>,
    /// The last `PartyMapInfo` of each member: the position of a member out of sight (sent for members more than 32 m away
    /// when they moved), by its index in the party list, with the bot frame it came. A party follower walks to it (session 46:
    /// "bots will not continue to follow you if you go out of their line of sight").
    pub map_pos: std::collections::BTreeMap<i32, (flyff_sim::num::Vec3, u64)>,
}

impl PartyMirror {
    /// `PartyMapInfo`.
    pub fn on_map_info(&mut self, m: &pb::PartyMapInfo, frame: u64) {
        if let Some(p) = m.pos.as_ref() {
            self.map_pos.insert(
                m.member_index,
                (flyff_sim::num::Vec3::new(p.x, p.y, p.z), frame),
            );
        }
    }

    /// The last map position of the member with character id `id_player`, with the frame it came.
    pub fn map_pos_of(&self, id_player: u32) -> Option<(flyff_sim::num::Vec3, u64)> {
        let i = self
            .party
            .as_ref()?
            .members
            .iter()
            .position(|m| *m == id_player)?;
        self.map_pos.get(&i32::try_from(i).ok()?).copied()
    }

    /// `PartyMember`.
    pub fn on_member(&mut self, m: &pb::PartyMember, seq: u64, frame: u64) {
        let party = m.party.as_ref().map(PartyState::of);
        // the indices of the map positions shift with the member list
        if party.as_ref().map(|p| &p.members) != self.party.as_ref().map(|p| &p.members) {
            self.map_pos.clear();
        }
        self.party = party.clone();
        push_capped(
            &mut self.members,
            MemberEvent {
                seq,
                frame,
                changed: m.changed,
                leader_name: m.leader_name.clone(),
                member_name: m.member_name.clone(),
                party,
            },
        );
    }

    /// `PartyRequest`.
    pub fn on_request(&mut self, m: &pb::PartyRequest, seq: u64, frame: u64) {
        push_capped(
            &mut self.invites,
            Invite {
                seq,
                frame,
                leader_id: m.leader_id,
                leader_name: m.leader_name.clone(),
                leader_level: u32::try_from(m.leader_level).unwrap_or(0),
                member_id: m.member_id,
                troupe: m.troupe,
            },
        );
    }

    /// `PartyRequestCancel`.
    pub fn on_cancel(&mut self, m: &pb::PartyRequestCancel, seq: u64, frame: u64) {
        push_capped(
            &mut self.cancels,
            InviteCancel {
                seq,
                frame,
                leader_id: m.leader_id,
                member_id: m.member_id,
                mode: m.mode,
            },
        );
    }

    /// `PartyExp`: the party's EXP, level and points (also kept in the party record).
    pub fn on_exp(&mut self, m: &pb::PartyExp, seq: u64, frame: u64) {
        if let Some(p) = &mut self.party {
            p.exp = m.exp;
            p.level = m.level;
            p.point = m.point;
        }
        push_capped(
            &mut self.exp,
            PartyExpRecord {
                seq,
                frame,
                exp: m.exp,
                level: m.level,
                point: m.point,
            },
        );
    }

    /// `ErrorParty`.
    pub fn on_error(&mut self, m: &pb::ErrorParty, seq: u64, frame: u64) {
        push_capped(&mut self.errors, (seq, frame, m.code, m.skill));
    }

    /// `SetPartyMode`.
    pub fn on_mode(&mut self, m: &pb::SetPartyMode, seq: u64, frame: u64) {
        push_capped(
            &mut self.modes,
            (seq, frame, m.mode, m.time_ms, m.on, m.point),
        );
    }

    /// `PartyChangeExpModeNtf`.
    pub fn on_exp_mode(&mut self, m: &pb::PartyChangeExpModeNtf, seq: u64) {
        if let Some(p) = &mut self.party {
            p.exp_mode = m.mode;
        }
        push_capped(&mut self.exp_mode_changes, (seq, m.mode));
    }

    /// `PartyChangeItemModeNtf`.
    pub fn on_item_mode(&mut self, m: &pb::PartyChangeItemModeNtf, seq: u64) {
        if let Some(p) = &mut self.party {
            p.item_mode = m.mode;
        }
        push_capped(&mut self.item_mode_changes, (seq, m.mode));
    }

    /// `PartyChangeTroup`: the party becomes (or stays) an advanced party with `name`.
    pub fn on_troup(&mut self, m: &pb::PartyChangeTroup, seq: u64) {
        if let Some(p) = &mut self.party {
            p.kind_troupe = 1;
            p.name.clone_from(&m.name);
        }
        push_capped(&mut self.troup_names, (seq, m.name.clone()));
    }

    /// `PartyChangeName`.
    pub fn on_name(&mut self, m: &pb::PartyChangeName, seq: u64) {
        if let Some(p) = &mut self.party {
            p.name.clone_from(&m.name);
        }
        push_capped(&mut self.names, (seq, m.name.clone()));
    }

    /// `AddPartyChangeLeader`: the new leader takes member slot 0.
    pub fn on_leader(&mut self, m: &pb::AddPartyChangeLeader, seq: u64, frame: u64) {
        if let Some(p) = &mut self.party
            && let Some(i) = p.members.iter().position(|id| *id == m.new_leader)
        {
            p.members.swap(0, i);
        }
        push_capped(&mut self.leader_changes, (seq, frame, m.new_leader));
    }

    /// The bot is in a party.
    pub fn in_party(&self) -> bool {
        self.party.is_some()
    }

    /// The members of the party (empty outside one).
    pub fn member_ids(&self) -> Vec<u32> {
        self.party
            .as_ref()
            .map_or_else(Vec::new, |p| p.members.clone())
    }

    /// The last invitation received.
    pub fn last_invite(&self) -> Option<&Invite> {
        self.invites.last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(members: &[u32]) -> pb::PartyInfo {
        pb::PartyInfo {
            party_id: 1,
            level: 1,
            share_exp_mode: 0,
            members: members
                .iter()
                .map(|&id| pb::PartyMemberRef {
                    id_player: id,
                    removed: false,
                })
                .collect(),
            ..pb::PartyInfo::default()
        }
    }

    #[test]
    fn a_party_member_message_sets_and_clears_the_party() {
        let mut p = PartyMirror::default();
        assert!(!p.in_party());
        p.on_request(
            &pb::PartyRequest {
                leader_id: 5,
                member_id: 6,
                leader_name: "Lead".into(),
                ..pb::PartyRequest::default()
            },
            1,
            1,
        );
        assert_eq!(p.last_invite().map(|i| i.leader_id), Some(5));
        p.on_member(
            &pb::PartyMember {
                changed: 6,
                party: Some(info(&[5, 6])),
                ..pb::PartyMember::default()
            },
            2,
            2,
        );
        assert_eq!(p.member_ids(), vec![5, 6]);
        assert_eq!(p.party.as_ref().and_then(PartyState::leader), Some(5));
        p.on_exp(
            &pb::PartyExp {
                exp: 100,
                level: 2,
                point: 15,
            },
            3,
            3,
        );
        assert_eq!(
            p.party.as_ref().map(|x| (x.exp, x.level, x.point)),
            Some((100, 2, 15))
        );
        p.on_leader(&pb::AddPartyChangeLeader { new_leader: 6 }, 4, 4);
        assert_eq!(p.member_ids(), vec![6, 5]);
        // left: the record is absent
        p.on_member(
            &pb::PartyMember {
                changed: 6,
                party: None,
                ..pb::PartyMember::default()
            },
            5,
            5,
        );
        assert!(!p.in_party());
        assert_eq!(p.members.len(), 2);
    }
}
