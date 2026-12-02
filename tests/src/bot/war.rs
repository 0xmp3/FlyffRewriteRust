//! The declared guild war as the bot sees it (Plan/21 §6, Plan/60 §11.6 S-SOCIAL-03; WP-SOCIAL-24): the declaration the master got
//! (`DeclGuildWarNtf`), the start (`AcptGuildWarNtf` to everybody, `SetWar` near each member, `War` in the join batch), surrenders, truce
//! requests, deaths (`WarDead`) and the end (`WarEnd` with the points). Each record carries the global sequence number of the fight log.

use flyff_proto::pb;
use std::collections::BTreeMap;

/// Records kept per list.
const CAP: usize = 1_000;

/// One side of a war (`WarEntry`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Side {
    /// The guild.
    pub guild: u32,
    /// Members at the start.
    pub size: i32,
    /// Surrenders.
    pub surrender: i32,
    /// Deaths.
    pub dead: i32,
    /// Seconds without the master.
    pub absent: i32,
}

/// The record of a running war (`War`, the join batch).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WarInfo {
    /// The war id.
    pub id: u32,
    /// The declarer.
    pub decl: Side,
    /// The acceptor.
    pub acpt: Side,
    /// The flag word.
    pub flag: u32,
    /// Unix seconds of the start.
    pub start_at: i64,
}

/// `DeclGuildWarNtf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The declaring guild.
    pub guild: u32,
    /// The declaring master.
    pub master_name: String,
}

/// `AcptGuildWarNtf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Started {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The war.
    pub war: u32,
    /// The declarer.
    pub decl: u32,
    /// The acceptor.
    pub acpt: u32,
}

/// `SurrenderNtf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surrender {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The war.
    pub war: u32,
    /// The member.
    pub player: u32,
    /// His name.
    pub name: String,
    /// On the declarer's side.
    pub decl: bool,
}

/// `WarDead`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dead {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The war.
    pub war: u32,
    /// The victim.
    pub player: String,
    /// On the declarer's side.
    pub decl: bool,
}

/// `WarEnd`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The war.
    pub war: u32,
    /// The declarer's points.
    pub points_decl: i32,
    /// The acceptor's points.
    pub points_acpt: i32,
    /// `WR_*`.
    pub result: i32,
}

/// The bot's view of wars.
#[derive(Clone, Debug, Default)]
pub struct WarMirror {
    /// The last `War` record (join batch).
    pub war: Option<WarInfo>,
    /// Declarations received.
    pub declarations: Vec<Declaration>,
    /// Wars started (`AcptGuildWarNtf` goes to everybody).
    pub started: Vec<Started>,
    /// Surrenders announced.
    pub surrenders: Vec<Surrender>,
    /// `(seq, frame)` of every `QueryTruceNtf`.
    pub truce_requests: Vec<(u64, u64)>,
    /// War deaths announced.
    pub deaths: Vec<Dead>,
    /// War ends announced.
    pub ends: Vec<Ended>,
    /// `SetWar` per mover (the wire object id): the war id, 0 none.
    pub war_of_obj: BTreeMap<u32, u32>,
    /// Every `SetWar` in order: `(seq, frame, obj, war)`.
    pub set_wars: Vec<(u64, u64, u32, u32)>,
}

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

fn side(e: Option<&pb::WarEntry>) -> Side {
    e.map_or_else(Side::default, |e| Side {
        guild: e.id_guild,
        size: e.size,
        surrender: e.surrender,
        dead: e.dead,
        absent: e.absent,
    })
}

impl WarMirror {
    /// `War` (the join batch): the war the bot's guild fights.
    pub fn on_war(&mut self, m: &pb::War) {
        self.war = m.war.as_ref().map(|w| WarInfo {
            id: w.id_war,
            decl: side(w.decl.as_ref()),
            acpt: side(w.acpt.as_ref()),
            flag: w.flag,
            start_at: w.start_at,
        });
    }

    /// `SetWar` of the mover `obj`.
    pub fn on_set_war(&mut self, obj: u32, m: &pb::SetWar, seq: u64, frame: u64) {
        self.war_of_obj.insert(obj, m.id_war);
        push_capped(&mut self.set_wars, (seq, frame, obj, m.id_war));
    }

    /// `DeclGuildWarNtf`.
    pub fn on_decl(&mut self, m: &pb::DeclGuildWarNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.declarations,
            Declaration {
                seq,
                frame,
                guild: m.id_decl_guild,
                master_name: m.master_name.clone(),
            },
        );
    }

    /// `AcptGuildWarNtf`.
    pub fn on_acpt(&mut self, m: &pb::AcptGuildWarNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.started,
            Started {
                seq,
                frame,
                war: m.id_war,
                decl: m.id_decl,
                acpt: m.id_acpt,
            },
        );
    }

    /// `SurrenderNtf`.
    pub fn on_surrender(&mut self, m: &pb::SurrenderNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.surrenders,
            Surrender {
                seq,
                frame,
                war: m.id_war,
                player: m.id_player,
                name: m.name.clone(),
                decl: m.decl,
            },
        );
    }

    /// `QueryTruceNtf`.
    pub fn on_truce(&mut self, seq: u64, frame: u64) {
        push_capped(&mut self.truce_requests, (seq, frame));
    }

    /// `WarDead`.
    pub fn on_dead(&mut self, m: &pb::WarDead, seq: u64, frame: u64) {
        push_capped(
            &mut self.deaths,
            Dead {
                seq,
                frame,
                war: m.id_war,
                player: m.player_name.clone(),
                decl: m.decl,
            },
        );
    }

    /// `WarEnd`: the war record goes.
    pub fn on_end(&mut self, m: &pb::WarEnd, seq: u64, frame: u64) {
        push_capped(
            &mut self.ends,
            Ended {
                seq,
                frame,
                war: m.id_war,
                points_decl: m.points_decl,
                points_acpt: m.points_acpt,
                result: m.result,
            },
        );
        if self.war.as_ref().is_some_and(|w| w.id == m.id_war) {
            self.war = None;
        }
    }

    /// The war id the bot's own mover carries (`SetWar` of `obj`), 0 for none.
    pub fn war_of(&self, obj: u32) -> u32 {
        self.war_of_obj.get(&obj).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_war_starts_fights_and_ends() {
        let mut w = WarMirror::default();
        w.on_decl(
            &pb::DeclGuildWarNtf {
                id_decl_guild: 3,
                master_name: "Ann".into(),
            },
            1,
            1,
        );
        w.on_acpt(
            &pb::AcptGuildWarNtf {
                id_war: 9,
                id_decl: 3,
                id_acpt: 4,
            },
            2,
            2,
        );
        w.on_set_war(77, &pb::SetWar { id_war: 9 }, 3, 3);
        assert_eq!(w.war_of(77), 9);
        w.on_war(&pb::War {
            war: Some(pb::GuildWarInfo {
                id_war: 9,
                decl: Some(pb::WarEntry {
                    id_guild: 3,
                    size: 10,
                    ..pb::WarEntry::default()
                }),
                acpt: Some(pb::WarEntry {
                    id_guild: 4,
                    size: 10,
                    ..pb::WarEntry::default()
                }),
                flag: 1,
                start_at: 100,
            }),
        });
        assert_eq!(w.war.as_ref().unwrap().decl.size, 10);
        w.on_dead(
            &pb::WarDead {
                id_war: 9,
                player_name: "Xan".into(),
                decl: false,
            },
            4,
            4,
        );
        w.on_end(
            &pb::WarEnd {
                id_war: 9,
                points_decl: 50,
                points_acpt: 0,
                result: 1,
            },
            5,
            5,
        );
        assert!(w.war.is_none());
        w.on_set_war(77, &pb::SetWar { id_war: 0 }, 6, 6);
        assert_eq!(w.war_of(77), 0);
        assert_eq!(w.ends[0].points_decl, 50);
        assert_eq!(w.deaths[0].player, "Xan");
        assert_eq!(w.set_wars.len(), 2);
        w.on_truce(7, 7);
        w.on_surrender(
            &pb::SurrenderNtf {
                id_war: 9,
                id_player: 1,
                name: "Cy".into(),
                decl: true,
            },
            8,
            8,
        );
        assert_eq!((w.truce_requests.len(), w.surrenders.len()), (1, 1));
    }
}
