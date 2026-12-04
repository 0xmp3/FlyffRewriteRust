//! Couples, campus, honor titles and cheering as the bot sees them (Plan/21 §11-§14, Plan/60 §11.6 S-SOCIAL-06 and S-SOCIAL-07;
//! WP-SOCIAL-24): the partner (`CoupleNtf` in the join batch, `CoupleResult`, `DecoupleResult`), the couple EXP (`AddCoupleExperience`), the
//! proposal (`ProposeResult`), the campus (`CampusInviteNtf`, `CampusUpdate`, `CampusRemove`, `CampusUpdatePoint`), the honor counters and the
//! selected title (`HonorListAck`, `HonorChangeAck` of any mover) and the cheer points (`SetCheerParam`). The rules are the browser's
//! (`web/src/features/relation/reducers.ts`); every record carries the global sequence number of the fight log.

use flyff_proto::pb;
use std::collections::BTreeMap;

/// Records kept per list.
const CAP: usize = 1_000;

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

/// The couple record (`CoupleNtf`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoupleState {
    /// The couple EXP.
    pub experience: i32,
    /// The first partner's character id.
    pub first: u32,
    /// The second partner's character id.
    pub second: u32,
}

impl CoupleState {
    /// The partner of `me`.
    pub fn partner_of(&self, me: u32) -> u32 {
        if self.first == me {
            self.second
        } else {
            self.first
        }
    }
}

/// The campus record (`CampusUpdate`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CampusState {
    /// The campus id.
    pub id: u32,
    /// The master's character id.
    pub master: u32,
    /// `(character id, member level)`: 1 master, 2 pupil.
    pub members: Vec<(u32, i32)>,
}

/// The bot's relation state.
#[derive(Clone, Debug, Default)]
pub struct RelationMirror {
    /// The couple, `None` without a partner.
    pub couple: Option<CoupleState>,
    /// `(seq, frame, proposer id, name)` of every `ProposeResult` (a proposal TO the bot).
    pub proposals: Vec<(u64, u64, u32, String)>,
    /// `(seq, frame, partner, name)` of every `CoupleResult`.
    pub couple_results: Vec<(u64, u64, u32, String)>,
    /// `(seq, frame)` of every `DecoupleResult`.
    pub decouples: Vec<(u64, u64)>,
    /// `(seq, frame, exp)` of every `AddCoupleExperience`.
    pub couple_exp: Vec<(u64, u64, i32)>,
    /// `(seq, frame, requester, name)` of every `CampusInviteNtf`.
    pub campus_invites: Vec<(u64, u64, u32, String)>,
    /// The campus, `None` without one.
    pub campus: Option<CampusState>,
    /// `(seq, frame, campus id)` of every `CampusRemove`.
    pub campus_removals: Vec<(u64, u64, u32)>,
    /// The campus points of the last `CampusUpdatePoint`.
    pub points: Option<i32>,
    /// `(seq, frame, points)` of every `CampusUpdatePoint`.
    pub point_updates: Vec<(u64, u64, i32)>,
    /// The honor counters of the last `HonorListAck`.
    pub honor_counters: Vec<i32>,
    /// `(seq, frame)` of every `HonorListAck`.
    pub honor_acks: Vec<(u64, u64)>,
    /// `(seq, frame, wire object id, title id)` of every `HonorChangeAck`.
    pub honor_changes: Vec<(u64, u64, u32, i32)>,
    /// The selected title per mover (the wire object id of the last `HonorChangeAck`).
    pub title_of_obj: BTreeMap<u32, i32>,
    /// `(seq, frame, points, rest_ms, add)` of every `SetCheerParam`.
    pub cheer: Vec<(u64, u64, i32, u32, bool)>,
}

impl RelationMirror {
    /// `CoupleNtf` (join batch, or after a proposal is accepted): the couple record.
    pub fn on_couple(&mut self, m: &pb::CoupleNtf) {
        self.couple = m.couple.as_ref().map(|c| CoupleState {
            experience: c.experience,
            first: c.id_first,
            second: c.id_second,
        });
    }

    /// `ProposeResult`: somebody proposes to the bot.
    pub fn on_propose(&mut self, m: &pb::ProposeResult, seq: u64, frame: u64) {
        push_capped(
            &mut self.proposals,
            (seq, frame, m.proposer, m.name.clone()),
        );
    }

    /// `CoupleResult`: the couple is formed; `me` is the bot's character id.
    pub fn on_couple_result(&mut self, m: &pb::CoupleResult, me: u32, seq: u64, frame: u64) {
        push_capped(
            &mut self.couple_results,
            (seq, frame, m.partner, m.name.clone()),
        );
        self.couple = Some(CoupleState {
            experience: 0,
            first: me,
            second: m.partner,
        });
    }

    /// `DecoupleResult`.
    pub fn on_decouple(&mut self, seq: u64, frame: u64) {
        push_capped(&mut self.decouples, (seq, frame));
        self.couple = None;
    }

    /// `AddCoupleExperience`.
    pub fn on_couple_exp(&mut self, m: &pb::AddCoupleExperience, seq: u64, frame: u64) {
        push_capped(&mut self.couple_exp, (seq, frame, m.exp));
        if let Some(c) = self.couple.as_mut() {
            c.experience = c.experience.saturating_add(m.exp);
        }
    }

    /// `CampusInviteNtf`.
    pub fn on_campus_invite(&mut self, m: &pb::CampusInviteNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.campus_invites,
            (seq, frame, m.requester, m.name.clone()),
        );
    }

    /// `CampusUpdate`: the whole campus record.
    pub fn on_campus(&mut self, m: &pb::CampusUpdate) {
        self.campus = m.campus.as_ref().map(|c| CampusState {
            id: c.id_campus,
            master: c.id_master,
            members: c
                .members
                .iter()
                .map(|x| (x.id_player, x.member_level))
                .collect(),
        });
    }

    /// `CampusRemove`: the campus goes.
    pub fn on_campus_remove(&mut self, m: &pb::CampusRemove, seq: u64, frame: u64) {
        push_capped(&mut self.campus_removals, (seq, frame, m.id_campus));
        if self.campus.as_ref().is_some_and(|c| c.id == m.id_campus) {
            self.campus = None;
        }
    }

    /// `CampusUpdatePoint`.
    pub fn on_campus_point(&mut self, m: &pb::CampusUpdatePoint, seq: u64, frame: u64) {
        self.points = Some(m.point);
        push_capped(&mut self.point_updates, (seq, frame, m.point));
    }

    /// `HonorListAck`: the counters of every title.
    pub fn on_honor_list(&mut self, m: &pb::HonorListAck, seq: u64, frame: u64) {
        self.honor_counters = m.counters.clone();
        push_capped(&mut self.honor_acks, (seq, frame));
    }

    /// `HonorChangeAck` of the mover `obj` (`-1`: none selected).
    pub fn on_honor_change(&mut self, obj: u32, m: &pb::HonorChangeAck, seq: u64, frame: u64) {
        push_capped(&mut self.honor_changes, (seq, frame, obj, m.id));
        self.title_of_obj.insert(obj, m.id);
    }

    /// `SetCheerParam`.
    pub fn on_cheer(&mut self, m: &pb::SetCheerParam, seq: u64, frame: u64) {
        push_capped(&mut self.cheer, (seq, frame, m.points, m.rest_ms, m.add));
    }

    /// The counter of title `id` of the last `HonorListAck` (0 when the list is shorter).
    pub fn counter(&self, id: usize) -> i32 {
        self.honor_counters.get(id).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_couple_forms_earns_and_breaks() {
        let mut r = RelationMirror::default();
        r.on_propose(
            &pb::ProposeResult {
                proposer: 7,
                name: "Ann".into(),
            },
            1,
            1,
        );
        r.on_couple_result(
            &pb::CoupleResult {
                partner: 7,
                name: "Ann".into(),
            },
            9,
            2,
            2,
        );
        let c = r.couple.unwrap();
        assert_eq!((c.first, c.second, c.partner_of(9)), (9, 7, 7));
        r.on_couple_exp(&pb::AddCoupleExperience { exp: 1 }, 3, 3);
        assert_eq!(r.couple.unwrap().experience, 1);
        r.on_decouple(4, 4);
        assert!(r.couple.is_none());
        // the join batch carries the record
        r.on_couple(&pb::CoupleNtf {
            couple: Some(pb::Couple {
                experience: 5,
                id_first: 7,
                id_second: 9,
            }),
        });
        assert_eq!(r.couple.unwrap().partner_of(9), 7);
        assert_eq!(r.couple_exp.len(), 1);
    }

    #[test]
    fn a_campus_forms_scores_and_dissolves() {
        let mut r = RelationMirror::default();
        r.on_campus_invite(
            &pb::CampusInviteNtf {
                requester: 3,
                name: "Mia".into(),
            },
            1,
            1,
        );
        r.on_campus(&pb::CampusUpdate {
            campus: Some(pb::Campus {
                id_campus: 4,
                id_master: 3,
                members: vec![
                    pb::CampusMember {
                        id_player: 3,
                        member_level: 1,
                    },
                    pb::CampusMember {
                        id_player: 5,
                        member_level: 2,
                    },
                ],
            }),
        });
        assert_eq!(r.campus.as_ref().unwrap().members.len(), 2);
        r.on_campus_point(&pb::CampusUpdatePoint { point: 2 }, 2, 2);
        assert_eq!(r.points, Some(2));
        r.on_campus_remove(&pb::CampusRemove { id_campus: 9 }, 3, 3);
        assert!(
            r.campus.is_some(),
            "another campus' removal changes nothing"
        );
        r.on_campus_remove(&pb::CampusRemove { id_campus: 4 }, 4, 4);
        assert!(r.campus.is_none());
    }

    #[test]
    fn honor_and_cheer_are_recorded_per_mover() {
        let mut r = RelationMirror::default();
        r.on_honor_list(
            &pb::HonorListAck {
                counters: vec![0, 5, 7],
            },
            1,
            1,
        );
        assert_eq!(r.counter(2), 7);
        assert_eq!(r.counter(99), 0);
        r.on_honor_change(70, &pb::HonorChangeAck { id: 2 }, 2, 2);
        r.on_honor_change(71, &pb::HonorChangeAck { id: -1 }, 3, 3);
        assert_eq!(r.title_of_obj[&70], 2);
        assert_eq!(r.title_of_obj[&71], -1);
        r.on_cheer(
            &pb::SetCheerParam {
                points: 2,
                rest_ms: 3_600_000,
                add: false,
            },
            4,
            4,
        );
        assert_eq!(r.cheer[0].2, 2);
    }
}
