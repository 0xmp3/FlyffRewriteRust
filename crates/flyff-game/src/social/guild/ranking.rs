//! The guild ranking boards before v7 (`MMI_RANK_GUILD`, `MMI_RANK_WAR`, `MMI_RANK_INFO` of three bankers; v5 `CGuildRank`, _Common/guild.h). The
//! rules were stored procedures: `MAKE_RANKING_STR` and `RANKING_STR` of V15's `Database.sql` (v5's own SQL is lost).
//!
//! * Eight boards of at most 20 guilds, [`BOARDS`]; equal values: the older guild first.
//! * Developer decisions (2026-12-03): guilds of game master accounts are listed (the SQL left them out; this is a single-player world), and
//!   the average level and the playing time are those of all members (the SQL joined only the master's character).
//! * The boards are made when somebody asks (the original kept them for hours). FIX: an unnamed guild is not listed, and a banker must be near.

use super::model::{Guild, GuildRank};
use crate::ctx::{GameCtx, PlayerRef, Services};
use crate::persist::snapshot::play_time_s;
use flyff_common::defs::neuz::{MMI_RANK_GUILD, MMI_RANK_INFO, MMI_RANK_WAR};
use flyff_proto::pb;
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// `MAX_RANK_LIST`.
const MAX_ROWS: usize = 20;
/// `RANK_END`.
pub const BOARDS: usize = 8;

/// What the boards compare of one guild.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// `m_nWinPoint`.
    pub points: i32,
    /// `m_nWin`.
    pub wins: i32,
    /// `m_nLose + m_nSurrender`.
    pub losses: i32,
    /// `m_nSurrender`.
    pub surrenders: i32,
    /// `m_nLevel`.
    pub level: i32,
    /// `m_nGuildGold`.
    pub gold: u32,
    /// The whole average level of the members.
    pub avg_level: u32,
    /// The playing time of the members in seconds.
    pub play_time: i64,
    /// When the guild was made, then its id: the order of equal guilds.
    pub age: (i64, u32),
}

/// The indices into `guilds` in the order of board `board` (`R1` = 0 best guild, wins, losses, surrenders, unity, penya, level, playing time).
pub fn order(board: usize, guilds: &[Facts]) -> Vec<usize> {
    let key = |f: &Facts| -> (i64, i64) {
        let n = i64::from;
        match board {
            0 => (n(f.points), n(f.wins)),
            1 => (n(f.wins), 0),
            2 => (n(f.losses), n(f.surrenders)),
            3 => (n(f.surrenders), n(f.losses)),
            // `MAX(m_nWin) - (COUNT(m_nSurrender) / MAX(m_nLevel))` with the one master row counted
            4 => (n(f.wins) - 1 / n(f.level.max(1)), 0),
            5 => (i64::from(f.gold), 0),
            6 => (i64::from(f.avg_level), 0),
            _ => (f.play_time, 0),
        }
    };
    let mut ix: Vec<usize> = (0..guilds.len()).collect();
    ix.sort_by_key(|&i| guilds.get(i).map(|f| (Reverse(key(f)), f.age)));
    ix.truncate(MAX_ROWS);
    ix
}

fn facts(svc: &Services, g: &Guild, online: &BTreeMap<u32, i64>) -> Facts {
    let (mut levels, mut play_time) = (0_u32, 0_i64);
    let mut n = 0_u32;
    for e in g.members.keys().filter_map(|c| svc.presence.get(*c)) {
        n += 1;
        levels += u32::from(e.level);
        play_time += online.get(&e.id.0).copied().unwrap_or(e.play_time_s);
    }
    Facts {
        points: g.war_points,
        wins: g.war_wins,
        losses: g.war_losses.saturating_add(g.war_surrenders),
        surrenders: g.war_surrenders,
        level: g.level,
        gold: g.gold,
        avg_level: levels.checked_div(n).unwrap_or(0),
        play_time,
        age: (g.created_at.0, g.id.0),
    }
}

/// `GuildRankReq`.
pub fn on_request(svc: &Services, ctx: &mut GameCtx<'_>, who: PlayerRef) {
    if !flyff_rules::skill_exp::uses_skill_exp(ctx.cfg.rules.gameplay.game_version) {
        return;
    }
    let near = ctx.player(who).is_some_and(|m| {
        [MMI_RANK_GUILD, MMI_RANK_WAR, MMI_RANK_INFO]
            .into_iter()
            .any(|menu| {
                ctx.worlds
                    .close_npc(menu, m.core.world, m.core.layer, m.core.pos)
                    .is_some()
            })
    });
    if !near {
        return;
    }
    let guilds: Vec<&Guild> = svc.social.guild.guilds().filter(|g| g.is_named()).collect();
    // the running stay of the members that are online is not in the directory yet
    let online: BTreeMap<u32, i64> = guilds
        .iter()
        .flat_map(|g| g.members.keys())
        .filter_map(|c| {
            let p = PlayerRef(svc.presence.get(*c)?.online.as_ref()?.obj);
            Some((c.0, play_time_s(ctx.entry(p)?, ctx.clock.unix_ms)))
        })
        .collect();
    let all: Vec<Facts> = guilds.iter().map(|g| facts(svc, g, &online)).collect();
    let boards = (0..BOARDS)
        .map(|b| pb::GuildRankBoard {
            rows: order(b, &all)
                .into_iter()
                .filter_map(|i| {
                    let (g, f) = (guilds.get(i)?, all.get(i)?);
                    let master = g
                        .members
                        .values()
                        .find(|m| m.rank == GuildRank::Master)
                        .and_then(|m| svc.presence.get(m.id));
                    Some(pb::GuildRankRow {
                        logo: g.logo,
                        guild: g.name.clone(),
                        master: master.map_or_else(String::new, |e| e.name.clone()),
                        win: f.wins,
                        lose: f.losses,
                        surrender: f.surrenders,
                        avg_level: f.avg_level,
                    })
                })
                .collect(),
        })
        .collect();
    super::wire::to_one(ctx, who.0, pb::GuildRankNtf { boards });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_orders_of_the_boards() {
        let g = |points, wins, losses, surrenders, gold, avg_level, play_time, age| Facts {
            points,
            wins,
            losses,
            surrenders,
            level: 2,
            gold,
            avg_level,
            play_time,
            age: (age, age as u32),
        };
        let all = [
            g(5, 1, 9, 0, 100, 20, 10, 3),
            g(5, 4, 2, 2, 100, 60, 30, 2),
            g(9, 0, 2, 1, 900, 60, 20, 1),
        ];
        assert_eq!(order(0, &all), [2, 1, 0]); // points, then wins
        assert_eq!(order(1, &all), [1, 0, 2]);
        assert_eq!(order(2, &all), [0, 1, 2]); // losses, then surrenders
        assert_eq!(order(3, &all), [1, 2, 0]);
        assert_eq!(order(4, &all), [1, 0, 2]);
        assert_eq!(order(5, &all), [2, 1, 0]); // equal penya: the older guild
        assert_eq!(order(6, &all), [2, 1, 0]);
        assert_eq!(order(7, &all), [1, 2, 0]);
        let many = vec![Facts::default(); 30];
        assert_eq!(order(0, &many).len(), 20);
    }
}
