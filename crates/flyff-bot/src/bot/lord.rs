//! The lord system as the bot sees it (task tests-m7, WP-TEST-26; Plan/22 §9, WP-EVENT-10/11): the `Lord` snapshot of the join batch (the lord, the election and its
//! candidates, the running lord events, the skill cool-downs) and every S2C message of `lord.proto` - the phase changes (`ElectionBeginCandidacy`,
//! `ElectionBeginVote`, `ElectionEndVote`), the candidates' changes (`ElectionAddDepositNtf`, `ElectionSetPledgeNtf`, `ElectionIncVoteNtf`), the lord events
//! (`LEventCreateNtf`, `LEventInitialize`, `LEventTick`) and the lord skills (`LordSkillTick` to the lord only, `LordSkillUseNtf`). Every message is kept in order
//! with the global sequence number of the fight log; the candidates, the voters and the election state are derived from the messages.

use crate::bot::event::{Stamped, push_capped};
use flyff_proto::pb;
use std::collections::BTreeMap;

/// The election states of the wire (`LordElection.state`, Plan/22 §9: `ELECTION_STATE`).
pub mod state {
    /// No election (or the one that ended).
    pub const READY: i32 = 0;
    /// Candidacy: deposits and pledges.
    pub const CANDIDACY: i32 = 1;
    /// The vote.
    pub const VOTE: i32 = 2;
}

/// A candidate as the messages describe him.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Candidate {
    /// The deposit.
    pub deposit: i64,
    /// The votes.
    pub votes: i32,
    /// The pledge text.
    pub pledge: String,
    /// Seconds of the deposit.
    pub created_at: i64,
}

/// One message of the lord system.
#[derive(Clone, Debug, PartialEq)]
pub enum LordMsg {
    /// `ElectionBeginCandidacy`.
    BeginCandidacy,
    /// `ElectionAddDepositNtf`.
    AddDeposit {
        /// The candidate.
        player: u32,
        /// The RAISE this message carries (the server sends the difference to the old deposit).
        raise: i64,
        /// Seconds.
        created_at: i64,
    },
    /// `ElectionSetPledgeNtf`.
    SetPledge {
        /// The candidate.
        player: u32,
        /// The pledge.
        pledge: String,
    },
    /// `ElectionBeginVote`.
    BeginVote {
        /// The number of the final candidates.
        requirement: i32,
    },
    /// `ElectionIncVoteNtf`.
    IncVote {
        /// The candidate.
        candidate: u32,
        /// The voter.
        elector: u32,
    },
    /// `ElectionEndVote`.
    EndVote {
        /// The new lord (0 = none).
        lord: u32,
    },
    /// `LEventCreateNtf`.
    EventCreate(pb::LordEventComponent),
    /// `LEventInitialize`.
    EventInitialize,
    /// `LEventTick`: `(player, remaining ticks)`.
    EventTick(Vec<(u32, i32)>),
    /// `LordSkillTick`: `(skill, remaining ticks)`.
    SkillTick(Vec<(i32, i32)>),
    /// `LordSkillUseNtf`.
    SkillUse {
        /// The target object.
        target: u32,
        /// The skill.
        skill: i32,
    },
}

impl LordMsg {
    /// A short name for logs and `count_of`.
    pub fn name(&self) -> &'static str {
        match self {
            LordMsg::BeginCandidacy => "BeginCandidacy",
            LordMsg::AddDeposit { .. } => "AddDeposit",
            LordMsg::SetPledge { .. } => "SetPledge",
            LordMsg::BeginVote { .. } => "BeginVote",
            LordMsg::IncVote { .. } => "IncVote",
            LordMsg::EndVote { .. } => "EndVote",
            LordMsg::EventCreate(_) => "EventCreate",
            LordMsg::EventInitialize => "EventInitialize",
            LordMsg::EventTick(_) => "EventTick",
            LordMsg::SkillTick(_) => "SkillTick",
            LordMsg::SkillUse { .. } => "SkillUse",
        }
    }
}

/// The bot's view of the lord system.
#[derive(Clone, Debug, Default)]
pub struct LordMirror {
    /// The `Lord` snapshots of the join batch (a re-attach sends another).
    pub snapshots: Vec<Stamped<pb::Lord>>,
    /// The lord (player id, 0 = none), from the last snapshot or `ElectionEndVote`.
    pub lord: u32,
    /// The election id of the last snapshot.
    pub election_id: u32,
    /// The election state: [`state`].
    pub state: i32,
    /// The number of final candidates announced at the vote start.
    pub requirement: i32,
    /// The candidates by player id.
    pub candidates: BTreeMap<u32, Candidate>,
    /// The voters in the order their votes arrived `(elector, candidate)`.
    pub votes: Vec<(u32, u32)>,
    /// The running lord events of the last snapshot and the `LEventCreateNtf` since.
    pub events: Vec<pb::LordEventComponent>,
    /// The last skill cool-downs `(skill, ticks)`.
    pub skill_ticks: Vec<(i32, i32)>,
    /// Every message in order.
    pub log: Vec<Stamped<LordMsg>>,
}

impl LordMirror {
    /// `Lord` (the join batch).
    pub fn on_lord(&mut self, m: &pb::Lord, seq: u64, frame: u64) {
        push_capped(&mut self.snapshots, seq, frame, m.clone());
        self.lord = m.id_lord;
        self.events = m.events.clone();
        self.skill_ticks = m.skill_ticks.iter().map(|t| (t.skill, t.tick)).collect();
        self.candidates.clear();
        self.votes.clear();
        if let Some(e) = &m.election {
            self.election_id = e.election_id;
            self.state = e.state;
            self.requirement = e.requirement;
            for c in &e.candidates {
                self.candidates.insert(
                    c.id_player,
                    Candidate {
                        deposit: c.deposit,
                        votes: c.votes,
                        pledge: c.pledge.clone(),
                        created_at: c.created_at,
                    },
                );
            }
        }
    }

    fn log(&mut self, seq: u64, frame: u64, m: LordMsg) {
        push_capped(&mut self.log, seq, frame, m);
    }

    /// `ElectionBeginCandidacy`: a fresh election, the old candidates are gone.
    pub fn on_begin_candidacy(&mut self, seq: u64, frame: u64) {
        self.state = state::CANDIDACY;
        self.candidates.clear();
        self.votes.clear();
        self.log(seq, frame, LordMsg::BeginCandidacy);
    }

    /// `ElectionAddDepositNtf`.
    pub fn on_add_deposit(&mut self, m: &pb::ElectionAddDepositNtf, seq: u64, frame: u64) {
        // the message carries the RAISE (the server sends `delta`), the snapshot the total: the mirror adds up
        let c = self.candidates.entry(m.id_player).or_default();
        c.deposit += m.deposit;
        c.created_at = m.created_at;
        self.log(
            seq,
            frame,
            LordMsg::AddDeposit {
                player: m.id_player,
                raise: m.deposit,
                created_at: m.created_at,
            },
        );
    }

    /// `ElectionSetPledgeNtf`.
    pub fn on_set_pledge(&mut self, m: &pb::ElectionSetPledgeNtf, seq: u64, frame: u64) {
        self.candidates.entry(m.id_player).or_default().pledge = m.pledge.clone();
        self.log(
            seq,
            frame,
            LordMsg::SetPledge {
                player: m.id_player,
                pledge: m.pledge.clone(),
            },
        );
    }

    /// `ElectionBeginVote`.
    pub fn on_begin_vote(&mut self, m: &pb::ElectionBeginVote, seq: u64, frame: u64) {
        self.state = state::VOTE;
        self.requirement = m.requirement;
        self.log(
            seq,
            frame,
            LordMsg::BeginVote {
                requirement: m.requirement,
            },
        );
    }

    /// `ElectionIncVoteNtf`.
    pub fn on_inc_vote(&mut self, m: &pb::ElectionIncVoteNtf, seq: u64, frame: u64) {
        self.candidates.entry(m.id_candidate).or_default().votes += 1;
        self.votes.push((m.id_elector, m.id_candidate));
        self.log(
            seq,
            frame,
            LordMsg::IncVote {
                candidate: m.id_candidate,
                elector: m.id_elector,
            },
        );
    }

    /// `ElectionEndVote`.
    pub fn on_end_vote(&mut self, m: &pb::ElectionEndVote, seq: u64, frame: u64) {
        self.state = state::READY;
        self.lord = m.id_lord;
        self.log(seq, frame, LordMsg::EndVote { lord: m.id_lord });
    }

    /// `LEventCreateNtf`.
    pub fn on_event_create(&mut self, m: &pb::LEventCreateNtf, seq: u64, frame: u64) {
        if let Some(c) = &m.component {
            self.events.push(*c);
            self.log(seq, frame, LordMsg::EventCreate(*c));
        }
    }

    /// `LEventInitialize`: every running event ends.
    pub fn on_event_initialize(&mut self, seq: u64, frame: u64) {
        self.events.clear();
        self.log(seq, frame, LordMsg::EventInitialize);
    }

    /// `LEventTick`.
    pub fn on_event_tick(&mut self, m: &pb::LEventTick, seq: u64, frame: u64) {
        let ticks: Vec<(u32, i32)> = m.ticks.iter().map(|t| (t.id_player, t.tick)).collect();
        for (p, t) in &ticks {
            for e in self.events.iter_mut().filter(|e| e.id_player == *p) {
                e.tick = *t;
            }
        }
        self.log(seq, frame, LordMsg::EventTick(ticks));
    }

    /// `LordSkillTick`.
    pub fn on_skill_tick(&mut self, m: &pb::LordSkillTick, seq: u64, frame: u64) {
        self.skill_ticks = m.ticks.iter().map(|t| (t.skill, t.tick)).collect();
        self.log(seq, frame, LordMsg::SkillTick(self.skill_ticks.clone()));
    }

    /// `LordSkillUseNtf`.
    pub fn on_skill_use(&mut self, m: &pb::LordSkillUseNtf, seq: u64, frame: u64) {
        self.log(
            seq,
            frame,
            LordMsg::SkillUse {
                target: m.target,
                skill: m.skill,
            },
        );
    }

    /// How many messages named `name` ([`LordMsg::name`]) came after `seq`.
    pub fn count_since(&self, name: &str, seq: u64) -> usize {
        self.log
            .iter()
            .filter(|l| l.seq > seq && l.v.name() == name)
            .count()
    }

    /// The first message named `name` after `seq`.
    pub fn first_since(&self, name: &str, seq: u64) -> Option<&Stamped<LordMsg>> {
        self.log.iter().find(|l| l.seq > seq && l.v.name() == name)
    }

    /// The candidate with the most votes, ties broken by the earlier deposit (the order of the legacy `VoteCompare`).
    pub fn leader(&self) -> Option<u32> {
        self.candidates
            .iter()
            .max_by(|a, b| {
                a.1.votes
                    .cmp(&b.1.votes)
                    .then(b.1.created_at.cmp(&a.1.created_at))
            })
            .map(|(id, _)| *id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snapshot_and_the_phase_messages_build_the_election() {
        let mut l = LordMirror::default();
        l.on_lord(
            &pb::Lord {
                id_lord: 7,
                election: Some(pb::LordElection {
                    election_id: 3,
                    state: state::CANDIDACY,
                    requirement: 0,
                    candidates: vec![pb::LordCandidate {
                        id_player: 4,
                        deposit: 100_000_000,
                        votes: 0,
                        created_at: 10,
                        pledge: "x".into(),
                    }],
                    ..pb::LordElection::default()
                }),
                events: vec![],
                skill_ticks: vec![pb::LordSkillTickEntry { skill: 1, tick: 9 }],
            },
            1,
            1,
        );
        assert_eq!((l.lord, l.election_id, l.state), (7, 3, state::CANDIDACY));
        assert_eq!(l.candidates[&4].deposit, 100_000_000);
        assert_eq!(l.skill_ticks, vec![(1, 9)]);
        l.on_add_deposit(
            &pb::ElectionAddDepositNtf {
                id_player: 5,
                deposit: 110_000_000,
                created_at: 20,
            },
            2,
            2,
        );
        l.on_set_pledge(
            &pb::ElectionSetPledgeNtf {
                id_player: 5,
                pledge: "vote me".into(),
            },
            3,
            3,
        );
        l.on_begin_vote(&pb::ElectionBeginVote { requirement: 10 }, 4, 4);
        assert_eq!((l.state, l.requirement), (state::VOTE, 10));
        for (voter, cand) in [(1, 5), (2, 5), (3, 4)] {
            l.on_inc_vote(
                &pb::ElectionIncVoteNtf {
                    id_candidate: cand,
                    id_elector: voter,
                },
                5,
                5,
            );
        }
        assert_eq!((l.candidates[&5].votes, l.candidates[&4].votes), (2, 1));
        assert_eq!(l.leader(), Some(5));
        assert_eq!(l.candidates[&5].pledge, "vote me");
        l.on_end_vote(&pb::ElectionEndVote { id_lord: 5 }, 6, 6);
        assert_eq!((l.lord, l.state), (5, state::READY));
        assert_eq!(l.count_since("IncVote", 0), 3);
        assert_eq!(l.count_since("IncVote", 5), 0);
        assert!(l.first_since("EndVote", 5).is_some());
        // a new candidacy starts from nothing
        l.on_begin_candidacy(7, 7);
        assert!(l.candidates.is_empty() && l.votes.is_empty());
    }

    #[test]
    fn a_tie_goes_to_the_earliest_deposit() {
        let mut l = LordMirror::default();
        for (id, at) in [(1u32, 30i64), (2, 10), (3, 20)] {
            l.on_add_deposit(
                &pb::ElectionAddDepositNtf {
                    id_player: id,
                    deposit: 100_000_000,
                    created_at: at,
                },
                u64::from(id),
                0,
            );
        }
        assert_eq!(l.leader(), Some(2), "zero votes: the earliest candidacy");
    }

    #[test]
    fn lord_events_and_skills_keep_their_ticks() {
        let mut l = LordMirror::default();
        let comp = pb::LordEventComponent {
            tick: 60,
            id_player: 9,
            exp_factor: 0.05,
            item_factor: 0.0,
        };
        l.on_event_create(
            &pb::LEventCreateNtf {
                component: Some(comp),
            },
            1,
            1,
        );
        assert_eq!(l.events.len(), 1);
        l.on_event_tick(
            &pb::LEventTick {
                ticks: vec![pb::LordEventTickEntry {
                    id_player: 9,
                    tick: 59,
                }],
            },
            2,
            2,
        );
        assert_eq!(l.events[0].tick, 59);
        l.on_skill_tick(
            &pb::LordSkillTick {
                ticks: vec![pb::LordSkillTickEntry { skill: 2, tick: 5 }],
            },
            3,
            3,
        );
        l.on_skill_use(
            &pb::LordSkillUseNtf {
                target: 4,
                skill: 2,
            },
            4,
            4,
        );
        assert_eq!(l.skill_ticks, vec![(2, 5)]);
        l.on_event_initialize(5, 5);
        assert!(l.events.is_empty());
        let names: Vec<&str> = l.log.iter().map(|m| m.v.name()).collect();
        assert_eq!(
            names,
            vec![
                "EventCreate",
                "EventTick",
                "SkillTick",
                "SkillUse",
                "EventInitialize"
            ]
        );
    }
}
