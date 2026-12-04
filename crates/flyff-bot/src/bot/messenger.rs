//! The messenger as the bot sees it (Plan/21 §9, Plan/60 §11.6 S-SOCIAL-05; WP-SOCIAL-24): the friend list with the state each friend shows
//! and the block flag (`AddFriendGameJoin`, `AddFriendNtf`, `SetFriendStateNtf`, `FriendInterceptStateNtf`, `FriendNoIntercept`,
//! `RemoveFriendNtf`, `AddFriendJoin`, `AddFriendLogout`, `GetFriendStateNtf`), the requests received (`AddFriendRequestNtf`,
//! `AddFriendNameRequestNtf`, `AddFriendCancelNtf`), the answers to the bot's own requests (`AddFriendNameNotFound`, `AddFriendError`), the offline
//! notes (`Tag`, `InsertTagResult`) and the friend summon (`Summon`). The state rules are the browser's
//! (`web/src/features/messenger/reducers.ts`); every record carries the global sequence number of the fight log.

use flyff_proto::pb;
use std::collections::BTreeMap;

/// `FriendState::Offline`.
pub const OFFLINE: u32 = 1;
/// Records kept per list.
const CAP: usize = 1_000;

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

/// One friend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Friend {
    /// The bot blocked this friend.
    pub blocked: bool,
    /// The state the friend shows (1 = offline).
    pub state: u32,
}

/// A friend request the bot received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The requester's character id.
    pub requester: u32,
    /// The requester's name.
    pub name: String,
    /// `true` for `AddFriendNameRequestNtf` (by name).
    pub by_name: bool,
    /// The requester's job.
    pub job: i32,
}

/// One offline note of a `Tag`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The sender's name.
    pub from: String,
    /// The `YYYYMMDD` date.
    pub date: u32,
    /// The text.
    pub text: String,
}

/// The friend summon messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SummonMsg {
    /// The scroll was used: `data`, the scroll's inventory object id.
    Friend {
        /// The packed word the client echoes.
        data: u32,
        /// The scroll's object id.
        item_obj_id: u32,
    },
    /// Somebody wants to summon the bot.
    Confirm {
        /// The summoner's object id.
        summoner_obj: u32,
        /// The word to echo.
        data: u32,
        /// The summoner's name.
        summoner: String,
        /// The world named.
        world: String,
    },
    /// A party summon.
    PartyConfirm {
        /// The leader's object id.
        leader_obj: u32,
        /// The word to echo.
        data: u32,
        /// The world named.
        world: String,
    },
}

/// The bot's messenger.
#[derive(Clone, Debug, Default)]
pub struct MessengerMirror {
    /// The bot's own state (`AddFriendGameJoin.messenger.my_state`).
    pub my_state: u32,
    /// The friends by character id.
    pub friends: BTreeMap<u32, Friend>,
    /// How many `AddFriendGameJoin` came.
    pub game_joins: u32,
    /// Requests received.
    pub requests: Vec<Request>,
    /// `(seq, frame)` of every `AddFriendCancelNtf`.
    pub cancels: Vec<(u64, u64)>,
    /// `(seq, frame, name)` of every `AddFriendNameNotFound`.
    pub not_found: Vec<(u64, u64, String)>,
    /// `(seq, frame, error, name)` of every `AddFriendError`.
    pub errors: Vec<(u64, u64, u32, String)>,
    /// `(seq, frame, id, name)` of every `AddFriendNtf`.
    pub added: Vec<(u64, u64, u32, String)>,
    /// `(seq, frame, id, state)` of every `SetFriendStateNtf` / `OneFriendState`.
    pub states: Vec<(u64, u64, u32, u32)>,
    /// `(seq, frame, player, friend)` of every `FriendInterceptStateNtf`.
    pub intercepts: Vec<(u64, u64, u32, u32)>,
    /// `(seq, frame, friend, state)` of every `FriendNoIntercept`.
    pub unblocked: Vec<(u64, u64, u32, i32)>,
    /// `(seq, frame, id)` of every `RemoveFriendNtf`.
    pub removed: Vec<(u64, u64, u32)>,
    /// `(seq, frame, remover)` of every `RemoveFriendState`.
    pub removed_by: Vec<(u64, u64, u32)>,
    /// `(seq, frame, id, state, multi_no)` of every `AddFriendJoin`.
    pub joins: Vec<(u64, u64, u32, u32, u32)>,
    /// `(seq, frame, id)` of every `AddFriendLogout`.
    pub logouts: Vec<(u64, u64, u32)>,
    /// `(seq, friends, blocked)` of every `GetFriendStateNtf`: `(id, state, multi_no)` rows.
    #[allow(clippy::type_complexity)]
    pub answers: Vec<(u64, Vec<(u32, u32, u32)>, Vec<(u32, u32, u32)>)>,
    /// `(seq, frame, notes)` of every `Tag`.
    pub tags: Vec<(u64, u64, Vec<Note>)>,
    /// `(seq, frame, ok)` of every `InsertTagResult`.
    pub tag_results: Vec<(u64, u64, bool)>,
    /// Every `Summon`.
    pub summons: Vec<(u64, u64, SummonMsg)>,
}

impl MessengerMirror {
    /// `AddFriendGameJoin`: the whole list replaces the old one.
    pub fn on_game_join(&mut self, m: &pb::AddFriendGameJoin) {
        self.game_joins += 1;
        let Some(msgr) = m.messenger.as_ref() else {
            return;
        };
        self.my_state = msgr.my_state;
        self.friends = msgr
            .friends
            .iter()
            .map(|f| {
                (
                    f.id_friend,
                    Friend {
                        blocked: f.blocked,
                        state: f.state,
                    },
                )
            })
            .collect();
    }

    /// `AddFriendRequestNtf` (by id).
    pub fn on_request(&mut self, m: &pb::AddFriendRequestNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.requests,
            Request {
                seq,
                frame,
                requester: m.requester,
                name: m.name.clone(),
                by_name: false,
                job: m.job,
            },
        );
    }

    /// `AddFriendNameRequestNtf` (by name).
    pub fn on_name_request(&mut self, m: &pb::AddFriendNameRequestNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.requests,
            Request {
                seq,
                frame,
                requester: m.requester,
                name: m.requester_name.clone(),
                by_name: true,
                job: m.job,
            },
        );
    }

    /// `AddFriendCancelNtf`.
    pub fn on_cancel(&mut self, seq: u64, frame: u64) {
        push_capped(&mut self.cancels, (seq, frame));
    }

    /// `AddFriendNameNotFound`.
    pub fn on_not_found(&mut self, m: &pb::AddFriendNameNotFound, seq: u64, frame: u64) {
        push_capped(&mut self.not_found, (seq, frame, m.name.clone()));
    }

    /// `AddFriendError`.
    pub fn on_error(&mut self, m: &pb::AddFriendError, seq: u64, frame: u64) {
        push_capped(&mut self.errors, (seq, frame, m.error, m.name.clone()));
    }

    /// `AddFriendNtf`: the friend joins the list (online, not blocked).
    pub fn on_added(&mut self, m: &pb::AddFriendNtf, seq: u64, frame: u64) {
        push_capped(&mut self.added, (seq, frame, m.id_player, m.name.clone()));
        self.friends.entry(m.id_player).or_insert(Friend {
            blocked: false,
            state: 0,
        });
    }

    /// `SetFriendStateNtf` / `OneFriendState`.
    pub fn on_state(&mut self, id: u32, state: u32, seq: u64, frame: u64) {
        push_capped(&mut self.states, (seq, frame, id, state));
        if let Some(f) = self.friends.get_mut(&id) {
            f.state = state;
        }
    }

    /// `FriendInterceptStateNtf`: `friend`'s block flag toggles for the player named first; `me` is the bot's character id.
    pub fn on_intercept(&mut self, m: &pb::FriendInterceptStateNtf, me: u32, seq: u64, frame: u64) {
        push_capped(&mut self.intercepts, (seq, frame, m.id_player, m.id_friend));
        let (owner, other) = (m.id_player, m.id_friend);
        // the owner of the list is told which friend he blocked; the friend is told that he was blocked (his own entry for the owner shows offline)
        if owner == me {
            if let Some(f) = self.friends.get_mut(&other) {
                f.blocked = true;
            }
        } else if let Some(f) = self.friends.get_mut(&owner) {
            f.state = OFFLINE;
        }
    }

    /// `FriendNoIntercept`: the block is lifted; the friend shows the state sent.
    pub fn on_no_intercept(&mut self, m: &pb::FriendNoIntercept, seq: u64, frame: u64) {
        push_capped(&mut self.unblocked, (seq, frame, m.id_friend, m.state));
        if let Some(f) = self.friends.get_mut(&m.id_friend) {
            f.blocked = false;
            f.state = u32::try_from(m.state).unwrap_or(OFFLINE);
        }
    }

    /// `RemoveFriendNtf`.
    pub fn on_removed(&mut self, m: &pb::RemoveFriendNtf, seq: u64, frame: u64) {
        push_capped(&mut self.removed, (seq, frame, m.id_player));
        self.friends.remove(&m.id_player);
    }

    /// `RemoveFriendState`: the other side removed the bot.
    pub fn on_removed_by(&mut self, m: &pb::RemoveFriendState, seq: u64, frame: u64) {
        push_capped(&mut self.removed_by, (seq, frame, m.remover));
        self.friends.remove(&m.remover);
    }

    /// `AddFriendJoin`.
    pub fn on_join(&mut self, m: &pb::AddFriendJoin, seq: u64, frame: u64) {
        push_capped(
            &mut self.joins,
            (seq, frame, m.id_friend, m.state, m.multi_no),
        );
        if let Some(f) = self.friends.get_mut(&m.id_friend) {
            f.state = m.state;
        }
    }

    /// `AddFriendLogout`.
    pub fn on_logout(&mut self, m: &pb::AddFriendLogout, seq: u64, frame: u64) {
        push_capped(&mut self.logouts, (seq, frame, m.id_friend));
        if let Some(f) = self.friends.get_mut(&m.id_friend) {
            f.state = OFFLINE;
        }
    }

    /// `GetFriendStateNtf`: the states of the friends and, split by the block flag, of the blocked ones.
    pub fn on_friend_states(&mut self, m: &pb::GetFriendStateNtf, seq: u64) {
        let rows = |v: &[pb::get_friend_state_ntf::FriendPresence]| -> Vec<(u32, u32, u32)> {
            v.iter()
                .map(|p| (p.id_friend, p.state, p.multi_no))
                .collect()
        };
        for p in m.friends.iter().chain(&m.blocked) {
            if let Some(f) = self.friends.get_mut(&p.id_friend) {
                f.state = p.state;
            }
        }
        self.answers.push((seq, rows(&m.friends), rows(&m.blocked)));
    }

    /// `Tag`: the offline notes of a login (the client keeps them in memory only; each batch replaces the last).
    pub fn on_tag(&mut self, m: &pb::Tag, seq: u64, frame: u64) {
        push_capped(
            &mut self.tags,
            (
                seq,
                frame,
                m.notes
                    .iter()
                    .map(|n| Note {
                        from: n.from_name.clone(),
                        date: n.date,
                        text: n.text.clone(),
                    })
                    .collect(),
            ),
        );
    }

    /// `InsertTagResult`.
    pub fn on_tag_result(&mut self, m: &pb::InsertTagResult, seq: u64, frame: u64) {
        push_capped(&mut self.tag_results, (seq, frame, m.ok));
    }

    /// `Summon`.
    pub fn on_summon(&mut self, m: &pb::Summon, seq: u64, frame: u64) {
        use pb::summon::Sub;
        let msg = match m.sub.as_ref() {
            Some(Sub::Friend(f)) => SummonMsg::Friend {
                data: f.data,
                item_obj_id: f.item_obj_id,
            },
            Some(Sub::FriendConfirm(c)) => SummonMsg::Confirm {
                summoner_obj: c.summoner_obj,
                data: c.data,
                summoner: c.summoner_name.clone(),
                world: c.world_name.clone(),
            },
            Some(Sub::PartyConfirm(c)) => SummonMsg::PartyConfirm {
                leader_obj: c.leader_obj,
                data: c.data,
                world: c.world_name.clone(),
            },
            None => return,
        };
        push_capped(&mut self.summons, (seq, frame, msg));
    }

    /// The friend named `id` (character id).
    pub fn friend(&self, id: u32) -> Option<&Friend> {
        self.friends.get(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(friends: &[(u32, bool, u32)]) -> MessengerMirror {
        let mut m = MessengerMirror::default();
        m.on_game_join(&pb::AddFriendGameJoin {
            messenger: Some(pb::Messenger {
                my_state: 0,
                friends: friends
                    .iter()
                    .map(|&(id, blocked, state)| pb::FriendEntry {
                        id_friend: id,
                        blocked,
                        state,
                    })
                    .collect(),
            }),
        });
        m
    }

    #[test]
    fn the_join_replaces_the_list_and_presence_moves_the_states() {
        let mut m = joined(&[(2, false, 1), (3, true, 1)]);
        assert_eq!(m.friends.len(), 2);
        m.on_join(
            &pb::AddFriendJoin {
                id_friend: 2,
                state: 0,
                multi_no: 1,
            },
            1,
            1,
        );
        assert_eq!(m.friend(2).unwrap().state, 0);
        m.on_logout(&pb::AddFriendLogout { id_friend: 2 }, 2, 2);
        assert_eq!(m.friend(2).unwrap().state, OFFLINE);
        m.on_state(2, 3, 3, 3);
        assert_eq!(m.friend(2).unwrap().state, 3);
        m.on_state(99, 3, 4, 4);
        assert_eq!(
            m.states.len(),
            2,
            "an unknown friend is recorded, not added"
        );
        assert!(m.friend(99).is_none());
        // a second join replaces the whole list
        m.on_game_join(&pb::AddFriendGameJoin {
            messenger: Some(pb::Messenger {
                my_state: 4,
                friends: vec![],
            }),
        });
        assert!(m.friends.is_empty());
        assert_eq!((m.my_state, m.game_joins), (4, 2));
    }

    #[test]
    fn a_block_shows_the_blocker_the_flag_and_the_blocked_one_an_offline_friend() {
        // the bot is character 1; it blocks 2
        let mut a = joined(&[(2, false, 0)]);
        a.on_intercept(
            &pb::FriendInterceptStateNtf {
                id_player: 1,
                id_friend: 2,
            },
            1,
            1,
            1,
        );
        assert!(a.friend(2).unwrap().blocked);
        // the bot is character 2; 1 blocked it
        let mut b = joined(&[(1, false, 0)]);
        b.on_intercept(
            &pb::FriendInterceptStateNtf {
                id_player: 1,
                id_friend: 2,
            },
            2,
            1,
            1,
        );
        assert_eq!(b.friend(1).unwrap().state, OFFLINE);
        a.on_no_intercept(
            &pb::FriendNoIntercept {
                id_friend: 2,
                state: 0,
            },
            2,
            2,
        );
        assert!(!a.friend(2).unwrap().blocked);
        assert_eq!(a.unblocked.len(), 1);
    }

    #[test]
    fn requests_removals_notes_and_summons_are_recorded() {
        let mut m = MessengerMirror::default();
        m.on_request(
            &pb::AddFriendRequestNtf {
                requester: 7,
                sex: 0,
                job: 1,
                name: "Ann".into(),
            },
            1,
            1,
        );
        m.on_name_request(
            &pb::AddFriendNameRequestNtf {
                requester: 8,
                target: 1,
                job: 2,
                sex: 1,
                requester_name: "Bob".into(),
            },
            2,
            2,
        );
        assert_eq!(
            m.requests
                .iter()
                .map(|r| (r.requester, r.by_name))
                .collect::<Vec<_>>(),
            vec![(7, false), (8, true)]
        );
        m.on_added(
            &pb::AddFriendNtf {
                id_player: 7,
                name: "Ann".into(),
            },
            3,
            3,
        );
        assert!(m.friend(7).is_some());
        m.on_removed(&pb::RemoveFriendNtf { id_player: 7 }, 4, 4);
        assert!(m.friend(7).is_none());
        m.on_not_found(&pb::AddFriendNameNotFound { name: "Zed".into() }, 5, 5);
        m.on_error(
            &pb::AddFriendError {
                error: 2,
                name: "Zed".into(),
            },
            6,
            6,
        );
        m.on_tag(
            &pb::Tag {
                notes: vec![pb::tag::Note {
                    from_name: "Ann".into(),
                    date: 20261024,
                    text: "hi".into(),
                }],
            },
            7,
            7,
        );
        m.on_tag_result(&pb::InsertTagResult { ok: true }, 8, 8);
        m.on_summon(
            &pb::Summon {
                sub: Some(pb::summon::Sub::FriendConfirm(pb::summon::FriendConfirm {
                    summoner_obj: 5,
                    data: 6,
                    summoner_name: "Ann".into(),
                    world_name: "Madrigal".into(),
                })),
            },
            9,
            9,
        );
        assert_eq!(m.tags[0].2[0].text, "hi");
        assert_eq!(m.tag_results, vec![(8, 8, true)]);
        assert!(matches!(
            m.summons[0].2,
            SummonMsg::Confirm {
                summoner_obj: 5,
                data: 6,
                ..
            }
        ));
        assert_eq!((m.not_found.len(), m.errors[0].2), (1, 2));
    }

    #[test]
    fn the_friend_state_answer_updates_the_list_and_keeps_both_halves() {
        let mut m = joined(&[(2, false, 1), (3, true, 1)]);
        m.on_friend_states(
            &pb::GetFriendStateNtf {
                friends: vec![pb::get_friend_state_ntf::FriendPresence {
                    id_friend: 2,
                    state: 0,
                    multi_no: 1,
                }],
                blocked: vec![pb::get_friend_state_ntf::FriendPresence {
                    id_friend: 3,
                    state: 1,
                    multi_no: 100,
                }],
            },
            1,
        );
        assert_eq!(m.friend(2).unwrap().state, 0);
        assert_eq!(m.answers[0].1.len() + m.answers[0].2.len(), 2);
    }
}
