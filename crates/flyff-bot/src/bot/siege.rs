//! The weekly guild siege as the bot sees it (Plan/21 §7, Plan/60 §11.6 S-SOCIAL-04; WP-SOCIAL-24): every `GuildCombat` sub-message in the
//! order it came (with the global sequence number of the fight log) and the state those messages leave: the siege state and the war state,
//! the bid window and the bids, the line-up, the user state, the boards, the winner and the best player, the diagnostic and teleport boxes.
//! The semantics are the browser's (`web/src/features/events/siege/reducers.ts`): a message replaces its slot, nothing is inferred.

use flyff_proto::pb;
use flyff_proto::pb::guild_combat::Sub;

/// Records kept.
const CAP: usize = 6_000;

/// `m_nState` of the siege (`GC_GCSTATE.state`).
pub mod state {
    /// Applications are open.
    pub const OPEN: i32 = 0;
    /// Closed.
    pub const CLOSE: i32 = 1;
    /// The fight.
    pub const WAR: i32 = 2;
    /// Closed for good (results).
    pub const COMPLETE_CLOSE: i32 = 3;
    /// Closed by a game master.
    pub const GM_CLOSE: i32 = 4;
}

/// `m_nGCState` (`GC_GCSTATE.war_state`).
pub mod war_state {
    /// The line-up cannot be changed any more.
    pub const NOT_ENTER: i32 = 100;
    /// The line-up window.
    pub const NOT_ENTER_COUNT: i32 = 101;
    /// Entry.
    pub const ENTER: i32 = 102;
    /// Maintenance.
    pub const MAINTENANCE: i32 = 103;
    /// The fight.
    pub const WAR: i32 = 104;
    /// The close.
    pub const CLOSE: i32 = 105;
    /// The wait before the teleport.
    pub const CLOSE_WAIT: i32 = 106;
    /// The teleport out.
    pub const TELEPORT: i32 = 107;
}

/// One `GuildCombat` message with when it came.
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The sub-message.
    pub sub: Sub,
}

/// `GC_SELECTPLAYER`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// `MAXJOINMEMBERSIZE`.
    pub max_join: i32,
    /// `MAXWARPLAYER`.
    pub max_war: i32,
    /// The window flag.
    pub window: bool,
    /// The defender.
    pub defender: u32,
    /// The selected character ids.
    pub ids: Vec<u32>,
}

/// `GC_INWINDOW`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BidWindow {
    /// The prize pool.
    pub prize: i64,
    /// The bot's guild's bid.
    pub my_bid: u32,
    /// The least bid.
    pub min_bid: u32,
}

/// `GC_REQUESTSTATUS`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranking {
    /// Seconds to the next siege.
    pub seconds_to_next: i32,
    /// The prize pool.
    pub prize: i64,
    /// The bidding guilds' names, best bid first.
    pub guild_names: Vec<String>,
    /// The bot's guild's bid.
    pub my_bid: u32,
}

/// One guild of `GC_WARPLAYERLIST`: `(defender, [(player, fighting)])`.
pub type WarGuildRow = (u32, Vec<(u32, bool)>);

/// The bot's view of the siege.
#[derive(Clone, Debug, Default)]
pub struct SiegeMirror {
    /// Every sub-message in order.
    pub msgs: Vec<Msg>,
    /// `GC_GCSTATE` as `(seq, frame, state, war_state)`.
    pub states: Vec<(u64, u64, i32, i32)>,
    /// The last siege state (`None` before the first message).
    pub state: Option<i32>,
    /// The last war state.
    pub war_state: Option<i32>,
    /// The last `GC_INWINDOW`.
    pub window: Option<BidWindow>,
    /// How many `GC_INCOMPLETE` came.
    pub complete: u32,
    /// The last `GC_REQUESTSTATUS`.
    pub ranking: Option<Ranking>,
    /// The last `GC_SELECTPLAYER`.
    pub selection: Option<Selection>,
    /// The last `GC_SELECTWARPOS`: `(map, join seconds)`.
    pub war_pos: Option<(i32, i32)>,
    /// The last `GC_ISREQUEST`.
    pub is_request: Option<bool>,
    /// The last `GC_USERSTATE` as `(mover obj id, state)`; `by_mover` keeps one per mover.
    pub user_states: Vec<(u64, u64, u32, i32)>,
    /// The last `GC_WINGUILD`: `(combat index, win guild, win count)`.
    pub win_guild: Option<(i32, u32, i32)>,
    /// The last `GC_BESTPLAYER`.
    pub best_player: Option<u32>,
    /// The last `GC_NEXTTIMESTATE`: `(time ms, state)`.
    pub next_time: Option<(u32, u32)>,
    /// The last `GC_ENTERTIME` (ms).
    pub enter_time: Option<u32>,
    /// The texts of `GC_DIAGMESSAGE`, in order.
    pub diag: Vec<(u64, String)>,
    /// The texts of `GC_TELE`, in order.
    pub tele: Vec<(u64, String)>,
    /// The last `GC_GUILDSTATUS`: `(max war players, [(player, lives)])`.
    pub guild_status: Option<(i32, Vec<(u32, i32)>)>,
    /// The last `GC_WARPLAYERLIST`: per guild `(defender, [(player, fighting)])`.
    pub war_players: Option<Vec<WarGuildRow>>,
    /// The last `GC_GUILDPRECEDENCE`: `(send, name, point)`.
    pub guild_points: Option<Vec<(bool, String, i32)>>,
    /// The last `GC_PLAYERPRECEDENCE`: per guild `[(player, job, point)]`.
    pub player_points: Option<Vec<Vec<(u32, i32, i32)>>>,
    /// The last `GC_PLAYERPOINT`: `[(player, job, point)]`.
    pub point_board: Option<Vec<(u32, i32, i32)>>,
    /// The last `GC_LOG` size.
    pub log_entries: Option<usize>,
    /// Every `GC_LOG_REALTIME`: `(attacker name, defender name, point, kill other guild)`.
    pub realtime: Vec<(String, String, i32, bool)>,
    /// `GC_GETPENYAGUILD` answers: `(result, penya)`.
    pub guild_claims: Vec<(i32, i64)>,
    /// `GC_GETPENYAPLAYER` answers: `(result, penya)`.
    pub player_claims: Vec<(i32, i64)>,
}

impl SiegeMirror {
    /// One `GuildCombat` message.
    pub fn on_msg(&mut self, m: &pb::GuildCombat, seq: u64, frame: u64) {
        let Some(sub) = m.sub.clone() else { return };
        match &sub {
            Sub::GcGcState(s) => {
                self.states.push((seq, frame, s.state, s.war_state));
                self.state = Some(s.state);
                self.war_state = Some(s.war_state);
            }
            Sub::GcInWindow(w) => {
                self.window = Some(BidWindow {
                    prize: w.prize,
                    my_bid: w.my_bid,
                    min_bid: w.min_bid,
                });
            }
            Sub::GcInComplete(_) => self.complete += 1,
            Sub::GcRequestStatus(r) => {
                self.ranking = Some(Ranking {
                    seconds_to_next: r.seconds_to_next,
                    prize: r.prize,
                    guild_names: r.guild_names.clone(),
                    my_bid: r.my_bid,
                });
            }
            Sub::GcSelectPlayer(s) => {
                self.selection = Some(Selection {
                    max_join: s.max_join_member,
                    max_war: s.max_war_player,
                    window: s.window,
                    defender: s.defender,
                    ids: s.ids.clone(),
                });
            }
            Sub::GcSelectWarPos(p) => self.war_pos = Some((p.map, p.join_time_s)),
            Sub::GcIsRequest(r) => self.is_request = Some(r.request),
            Sub::GcUserState(u) => {
                if self.user_states.len() >= CAP {
                    self.user_states.drain(..CAP / 10);
                }
                self.user_states.push((seq, frame, u.mover_obj_id, u.state));
            }
            Sub::GcWinGuild(w) => self.win_guild = Some((w.combat_index, w.win_guild, w.win_count)),
            Sub::GcBestPlayer(b) => self.best_player = Some(b.id_player),
            Sub::GcNextTimeState(n) => self.next_time = Some((n.time_ms, n.state)),
            Sub::GcEnterTime(e) => self.enter_time = Some(e.time_ms),
            Sub::GcDiagMessage(d) => self.diag.push((seq, d.text.clone())),
            Sub::GcTele(t) => self.tele.push((seq, t.text.clone())),
            Sub::GcGuildStatus(g) => {
                self.guild_status = Some((
                    g.max_war_player,
                    g.players.iter().map(|p| (p.id_player, p.lives)).collect(),
                ));
            }
            Sub::GcWarPlayerList(l) => {
                self.war_players = Some(
                    l.guilds
                        .iter()
                        .map(|g| {
                            (
                                g.defender,
                                g.players
                                    .iter()
                                    .map(|p| (p.id_player, p.fighting))
                                    .collect(),
                            )
                        })
                        .collect(),
                );
            }
            Sub::GcGuildPrecedence(p) => {
                self.guild_points = Some(
                    p.entries
                        .iter()
                        .map(|e| (e.send, e.guild_name.clone(), e.point))
                        .collect(),
                );
            }
            Sub::GcPlayerPrecedence(p) => {
                self.player_points = Some(
                    p.guilds
                        .iter()
                        .map(|g| {
                            g.players
                                .iter()
                                .map(|e| (e.id_player, e.job, e.point))
                                .collect()
                        })
                        .collect(),
                );
            }
            Sub::GcPlayerPoint(p) => {
                self.point_board = Some(
                    p.entries
                        .iter()
                        .map(|e| (e.id_player, e.job, e.point))
                        .collect(),
                );
            }
            Sub::GcLog(l) => self.log_entries = Some(l.entries.len()),
            Sub::GcLogRealtime(r) => self.realtime.push((
                r.attacker_name.clone(),
                r.defender_name.clone(),
                r.point,
                r.kill_other_guild,
            )),
            Sub::GcGetPenyaGuild(g) => self.guild_claims.push((g.result, g.penya)),
            Sub::GcGetPenyaPlayer(g) => self.player_claims.push((g.result, g.penya)),
        }
        if self.msgs.len() >= CAP {
            self.msgs.drain(..CAP / 10);
        }
        self.msgs.push(Msg { seq, frame, sub });
    }

    /// The messages after `seq` that satisfy `pred`.
    pub fn since(&self, seq: u64, pred: impl Fn(&Sub) -> bool) -> Vec<&Msg> {
        self.msgs
            .iter()
            .filter(|m| m.seq > seq && pred(&m.sub))
            .collect()
    }

    /// The `(state, war_state)` sequence of the `GC_GCSTATE` messages after `seq`.
    pub fn states_since(&self, seq: u64) -> Vec<(i32, i32)> {
        self.states
            .iter()
            .filter(|s| s.0 > seq)
            .map(|s| (s.2, s.3))
            .collect()
    }

    /// The last user state announced for the mover `obj` (`None` when none came).
    pub fn user_state_of(&self, obj: u32) -> Option<i32> {
        self.user_states
            .iter()
            .rev()
            .find(|u| u.2 == obj)
            .map(|u| u.3)
    }

    /// Whether the siege is closed again (`Close` and war state 105 or 107).
    pub fn closed(&self) -> bool {
        self.state == Some(state::CLOSE)
            && matches!(self.war_state, Some(war_state::CLOSE | war_state::TELEPORT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gc(sub: Sub) -> pb::GuildCombat {
        pb::GuildCombat { sub: Some(sub) }
    }

    #[test]
    fn states_windows_and_boards_follow_the_messages() {
        let mut s = SiegeMirror::default();
        s.on_msg(
            &gc(Sub::GcGcState(pb::guild_combat::GcGcState {
                state: 0,
                war_state: 100,
            })),
            1,
            1,
        );
        s.on_msg(
            &gc(Sub::GcInWindow(pb::guild_combat::GcInWindow {
                prize: 5,
                my_bid: 0,
                min_bid: 100,
            })),
            2,
            2,
        );
        s.on_msg(
            &gc(Sub::GcInComplete(pb::guild_combat::GcInComplete {})),
            3,
            3,
        );
        s.on_msg(
            &gc(Sub::GcRequestStatus(pb::guild_combat::GcRequestStatus {
                seconds_to_next: 60,
                prize: 9,
                guild_names: vec!["A".into(), "B".into()],
                my_bid: 150,
            })),
            4,
            4,
        );
        s.on_msg(
            &gc(Sub::GcSelectPlayer(pb::guild_combat::GcSelectPlayer {
                max_join_member: 10,
                max_war_player: 10,
                request_war: false,
                window: true,
                defender: 7,
                ids: vec![7, 8],
            })),
            5,
            5,
        );
        s.on_msg(
            &gc(Sub::GcUserState(pb::guild_combat::GcUserState {
                mover_obj_id: 70,
                state: 2,
            })),
            6,
            6,
        );
        s.on_msg(
            &gc(Sub::GcGcState(pb::guild_combat::GcGcState {
                state: 1,
                war_state: 105,
            })),
            7,
            7,
        );
        assert_eq!(s.states_since(0), vec![(0, 100), (1, 105)]);
        assert_eq!(s.states_since(1), vec![(1, 105)]);
        assert_eq!(s.window.unwrap().min_bid, 100);
        assert_eq!(s.complete, 1);
        assert_eq!(s.ranking.as_ref().unwrap().guild_names.len(), 2);
        assert_eq!(s.selection.as_ref().unwrap().ids, vec![7, 8]);
        assert_eq!(s.user_state_of(70), Some(2));
        assert_eq!(s.user_state_of(71), None);
        assert!(s.closed());
        assert_eq!(s.msgs.len(), 7);
    }

    #[test]
    fn texts_logs_and_claims_are_kept_in_order() {
        let mut s = SiegeMirror::default();
        s.on_msg(
            &gc(Sub::GcDiagMessage(pb::guild_combat::GcDiagMessage {
                text: "a".into(),
            })),
            1,
            1,
        );
        s.on_msg(
            &gc(Sub::GcTele(pb::guild_combat::GcTele { text: "b".into() })),
            2,
            2,
        );
        s.on_msg(
            &gc(Sub::GcLogRealtime(pb::guild_combat::GcLogRealtime {
                guild_attack: 1,
                guild_defence: 2,
                attacker_name: "Xa".into(),
                defender_name: "Yb".into(),
                player_attack: 3,
                player_defence: 4,
                point: 2,
                kill_other_guild: true,
                master: false,
                defender: false,
                last_life: false,
            })),
            3,
            3,
        );
        s.on_msg(
            &gc(Sub::GcGetPenyaGuild(pb::guild_combat::GcGetPenyaGuild {
                result: 2,
                penya: 0,
            })),
            4,
            4,
        );
        s.on_msg(
            &gc(Sub::GcWinGuild(pb::guild_combat::GcWinGuild {
                combat_index: 3,
                win_guild: 5,
                win_count: 1,
            })),
            5,
            5,
        );
        s.on_msg(
            &gc(Sub::GcBestPlayer(pb::guild_combat::GcBestPlayer {
                id_player: 9,
            })),
            6,
            6,
        );
        assert_eq!(s.diag[0].1, "a");
        assert_eq!(s.tele[0].1, "b");
        assert_eq!(s.realtime[0], ("Xa".into(), "Yb".into(), 2, true));
        assert_eq!(s.guild_claims, vec![(2, 0)]);
        assert_eq!(s.win_guild, Some((3, 5, 1)));
        assert_eq!(s.best_player, Some(9));
        // an empty envelope is ignored
        s.on_msg(&pb::GuildCombat { sub: None }, 7, 7);
        assert_eq!(s.msgs.len(), 6);
    }
}
