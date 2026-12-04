//! The secret room as the bot sees it (task tests-m7, WP-TEST-26; Plan/22 §11, WP-EVENT-13): the five S2C messages - `SecretRoomMngState` (the manager state 1..6
//! and the continent states 101..104 share one field), `SecretRoomTenderOpenWndNtf` (the minimum and the own bid), `SecretRoomTenderViewNtf` (the own bid, its rank,
//! the seconds to the next opening and the ranked guilds), `SecretRoomLineUpOpenWndNtf` (the limits and the stored line-up) and `SecretRoomInfo` with its three
//! sub-messages (the guild list with the monster totals, a kill count, a war state). Every record carries the sequence number of the fight log.

use crate::bot::event::{Stamped, push_capped};
use flyff_proto::pb;

/// The manager states of `SecretRoomMngState.state` (`SRMNG_*`, `SRCONT_*`).
pub mod mng {
    /// Manager closed.
    pub const CLOSE: i32 = 1;
    /// Manager open (tenders ranked, the sides opened).
    pub const OPEN: i32 = 2;
    /// Line-up (masters only get the message).
    pub const LINEUP: i32 = 3;
    /// Entrance.
    pub const ENTRANCE: i32 = 4;
    /// War wait.
    pub const WARWAIT: i32 = 5;
    /// War.
    pub const WAR: i32 = 6;
    /// A side closed (also: the guild failed).
    pub const CONT_CLOSE: i32 = 101;
    /// A side opened.
    pub const CONT_OPEN: i32 = 102;
    /// A side at war.
    pub const CONT_WAR: i32 = 103;
    /// A side in its close wait.
    pub const CONT_CLOSEWAIT: i32 = 104;
}

/// The war states of a guild (`SRWAR_*`).
pub mod war {
    /// The guild failed.
    pub const FAILED: i32 = 0;
    /// Fighting the normal monsters.
    pub const NORMAL: i32 = 1;
    /// Fighting the mid boss.
    pub const MIDBOSS: i32 = 2;
    /// Fighting the boss.
    pub const BOSS: i32 = 3;
    /// Won.
    pub const WIN: i32 = 4;
}

/// `SecretRoomTenderViewNtf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TenderView {
    /// The own bid.
    pub my_penya: i32,
    /// The own rank (1-based, 0 = none).
    pub my_rank: i32,
    /// Seconds to the next opening.
    pub remain_s: i32,
    /// The bidding guilds in rank order.
    pub guilds: Vec<u32>,
}

/// `SecretRoomLineUpOpenWndNtf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineUpWindow {
    /// The minimum number of members.
    pub min_members: i32,
    /// The maximum.
    pub max_members: i32,
    /// The stored line-up.
    pub ids: Vec<u32>,
}

/// One guild of a `SecretRoomInfo` guild list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoGuild {
    /// The guild.
    pub guild: u32,
    /// Its war state.
    pub war_state: i32,
    /// Its kills in the current state.
    pub kills: i32,
    /// The line-up (own guild only).
    pub lineup: Vec<u32>,
}

/// One `SecretRoomInfo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Info {
    /// The guilds of a side (rank order) with the monster totals `(war state, total)`.
    GuildList {
        /// 15 East, 240 West.
        continent: u32,
        /// The ranked guilds.
        guilds: Vec<InfoGuild>,
        /// `(war state, kills needed)`.
        totals: Vec<(i32, i32)>,
    },
    /// A kill counter changed.
    KillCount {
        /// The side.
        continent: u32,
        /// The rank index in the guild list.
        index: i32,
        /// The kills.
        kills: i32,
    },
    /// A guild's war state changed.
    WarState {
        /// The side.
        continent: u32,
        /// The rank index in the guild list.
        index: i32,
        /// The new state.
        war_state: i32,
    },
}

/// A guild list as the mirror holds it: `(continent, ranked guilds, monster totals)`.
pub type GuildListView<'a> = (u32, &'a [InfoGuild], &'a [(i32, i32)]);

/// The bot's view of the secret room.
#[derive(Clone, Debug, Default)]
pub struct SecretRoomMirror {
    /// Every `SecretRoomMngState` `(state, remain_ms)`.
    pub states: Vec<Stamped<(i32, u32)>>,
    /// Every `SecretRoomTenderOpenWndNtf` `(min_penya, my_tender)`.
    pub tender_windows: Vec<Stamped<(i32, i32)>>,
    /// Every `SecretRoomTenderViewNtf`.
    pub tender_views: Vec<Stamped<TenderView>>,
    /// Every `SecretRoomLineUpOpenWndNtf`.
    pub lineup_windows: Vec<Stamped<LineUpWindow>>,
    /// Every `SecretRoomInfo`.
    pub infos: Vec<Stamped<Info>>,
}

impl SecretRoomMirror {
    /// `SecretRoomMngState`.
    pub fn on_state(&mut self, m: &pb::SecretRoomMngState, seq: u64, frame: u64) {
        push_capped(&mut self.states, seq, frame, (m.state, m.remain_ms));
    }

    /// `SecretRoomTenderOpenWndNtf`.
    pub fn on_tender_window(&mut self, m: &pb::SecretRoomTenderOpenWndNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.tender_windows,
            seq,
            frame,
            (m.min_penya, m.my_tender),
        );
    }

    /// `SecretRoomTenderViewNtf`.
    pub fn on_tender_view(&mut self, m: &pb::SecretRoomTenderViewNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.tender_views,
            seq,
            frame,
            TenderView {
                my_penya: m.my_penya,
                my_rank: m.my_rank,
                remain_s: m.remain_s,
                guilds: m.guilds.clone(),
            },
        );
    }

    /// `SecretRoomLineUpOpenWndNtf`.
    pub fn on_lineup_window(&mut self, m: &pb::SecretRoomLineUpOpenWndNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.lineup_windows,
            seq,
            frame,
            LineUpWindow {
                min_members: m.min_members,
                max_members: m.max_members,
                ids: m.ids.clone(),
            },
        );
    }

    /// `SecretRoomInfo`.
    pub fn on_info(&mut self, m: &pb::SecretRoomInfo, seq: u64, frame: u64) {
        use pb::secret_room_info::Sub;
        let continent = m.continent;
        let info = match &m.sub {
            Some(Sub::GuildList(g)) => Info::GuildList {
                continent,
                guilds: g
                    .guilds
                    .iter()
                    .map(|x| InfoGuild {
                        guild: x.id_guild,
                        war_state: x.war_state,
                        kills: x.kill_count,
                        lineup: x.lineup.clone(),
                    })
                    .collect(),
                totals: g
                    .monster_totals
                    .iter()
                    .map(|t| (t.war_state, t.total))
                    .collect(),
            },
            Some(Sub::KillCount(k)) => Info::KillCount {
                continent,
                index: k.index,
                kills: k.kills,
            },
            Some(Sub::WarState(w)) => Info::WarState {
                continent,
                index: w.index,
                war_state: w.war_state,
            },
            None => return,
        };
        push_capped(&mut self.infos, seq, frame, info);
    }

    /// The last manager or side state `(state, remain_ms)`.
    pub fn state(&self) -> Option<(i32, u32)> {
        self.states.last().map(|s| s.v)
    }

    /// The states after `seq`, in order.
    pub fn states_since(&self, seq: u64) -> Vec<(i32, u32)> {
        self.states
            .iter()
            .filter(|s| s.seq > seq)
            .map(|s| s.v)
            .collect()
    }

    /// Whether a `SecretRoomMngState` with `state` came after `seq`.
    pub fn saw_state_since(&self, state: i32, seq: u64) -> bool {
        self.states.iter().any(|s| s.seq > seq && s.v.0 == state)
    }

    /// The last kill count `(index, kills)` after `seq`.
    pub fn last_kill_count(&self, seq: u64) -> Option<(i32, i32)> {
        self.infos.iter().rev().find_map(|i| match &i.v {
            Info::KillCount { index, kills, .. } if i.seq > seq => Some((*index, *kills)),
            _ => None,
        })
    }

    /// The war states `(index, state)` that came after `seq`, in order.
    pub fn war_states_since(&self, seq: u64) -> Vec<(i32, i32)> {
        self.infos
            .iter()
            .filter(|i| i.seq > seq)
            .filter_map(|i| match &i.v {
                Info::WarState {
                    index, war_state, ..
                } => Some((*index, *war_state)),
                _ => None,
            })
            .collect()
    }

    /// The war states of the guild at rank index `index` that came after `seq`, in order (`SecretRoomInfo.WarState` names guilds by their rank index in
    /// the guild list; the other guilds of the side fail one after the other).
    pub fn war_states_of(&self, index: i32, seq: u64) -> Vec<i32> {
        self.war_states_since(seq)
            .into_iter()
            .filter(|s| s.0 == index)
            .map(|s| s.1)
            .collect()
    }

    /// The last kill count of the guild at rank index `index` after `seq`.
    pub fn kills_of(&self, index: i32, seq: u64) -> Option<i32> {
        self.infos.iter().rev().find_map(|i| match &i.v {
            Info::KillCount {
                index: k, kills, ..
            } if i.seq > seq && *k == index => Some(*kills),
            _ => None,
        })
    }

    /// The last guild list `(continent, guilds, totals)`.
    pub fn last_guild_list(&self) -> Option<GuildListView<'_>> {
        self.infos.iter().rev().find_map(|i| match &i.v {
            Info::GuildList {
                continent,
                guilds,
                totals,
            } => Some((*continent, guilds.as_slice(), totals.as_slice())),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pb::secret_room_info::{
        GuildList, KillCount, SecretRoomGuild, SecretRoomMonsterTotal, Sub, WarState,
    };

    fn info(sub: Sub) -> pb::SecretRoomInfo {
        pb::SecretRoomInfo {
            continent: 15,
            sub: Some(sub),
        }
    }

    #[test]
    fn states_come_in_order_with_their_remaining_time() {
        let mut s = SecretRoomMirror::default();
        for (st, ms, seq) in [(1, 0u32, 1u64), (3, 3000, 5), (4, 0, 7), (5, 2000, 8)] {
            s.on_state(
                &pb::SecretRoomMngState {
                    state: st,
                    remain_ms: ms,
                },
                seq,
                seq,
            );
        }
        assert_eq!(s.state(), Some((5, 2000)));
        assert_eq!(s.states_since(5), vec![(4, 0), (5, 2000)]);
        assert!(s.saw_state_since(mng::LINEUP, 0));
        assert!(!s.saw_state_since(mng::LINEUP, 5));
    }

    #[test]
    fn the_windows_and_the_view_are_kept() {
        let mut s = SecretRoomMirror::default();
        s.on_tender_window(
            &pb::SecretRoomTenderOpenWndNtf {
                min_penya: 100_000_000,
                my_tender: 0,
            },
            1,
            1,
        );
        s.on_tender_view(
            &pb::SecretRoomTenderViewNtf {
                my_penya: 120_000_000,
                my_rank: 2,
                remain_s: 604_770,
                guilds: vec![9, 8],
            },
            2,
            2,
        );
        s.on_lineup_window(
            &pb::SecretRoomLineUpOpenWndNtf {
                min_members: 1,
                max_members: 11,
                ids: vec![4],
            },
            3,
            3,
        );
        assert_eq!(s.tender_windows[0].v, (100_000_000, 0));
        assert_eq!(s.tender_views[0].v.my_rank, 2);
        assert_eq!(s.tender_views[0].v.guilds, vec![9, 8]);
        assert_eq!(s.lineup_windows[0].v.max_members, 11);
    }

    #[test]
    fn info_messages_become_guild_lists_kill_counts_and_war_states() {
        let mut s = SecretRoomMirror::default();
        s.on_info(
            &info(Sub::GuildList(GuildList {
                guilds: vec![SecretRoomGuild {
                    id_guild: 5,
                    war_state: 1,
                    kill_count: 0,
                    lineup: vec![1, 2],
                }],
                monster_totals: vec![
                    SecretRoomMonsterTotal {
                        war_state: 1,
                        total: 100,
                    },
                    SecretRoomMonsterTotal {
                        war_state: 2,
                        total: 1,
                    },
                ],
            })),
            1,
            1,
        );
        s.on_info(
            &info(Sub::KillCount(KillCount { index: 0, kills: 7 })),
            2,
            2,
        );
        s.on_info(
            &info(Sub::KillCount(KillCount { index: 0, kills: 8 })),
            3,
            3,
        );
        s.on_info(
            &info(Sub::WarState(WarState {
                index: 0,
                war_state: 2,
            })),
            4,
            4,
        );
        s.on_info(
            &pb::SecretRoomInfo {
                continent: 15,
                sub: None,
            },
            5,
            5,
        );
        let (c, guilds, totals) = s.last_guild_list().unwrap();
        assert_eq!(
            (c, guilds[0].guild, totals),
            (15, 5, &[(1, 100), (2, 1)][..])
        );
        assert_eq!(s.last_kill_count(0), Some((0, 8)));
        assert_eq!(s.last_kill_count(3), None);
        assert_eq!(s.war_states_since(0), vec![(0, 2)]);
        assert_eq!(s.infos.len(), 4, "an empty info is ignored");
    }
}
