//! The guild as the bot sees it (Plan/21 §5, Plan/60 §11.6 S-SOCIAL-02; WP-SOCIAL-24): the table of every guild in brief (`AllGuilds`,
//! `CreateGuild`), the full record of the OWN guild (`Guild`: powers, salaries, notice, pxp, members) and every change after it, applied exactly
//! like the browser's `reducers.ts` (`web/src/features/guild/reducers.ts`), each with the global sequence number of the fight log so that "the
//! invitation came before the accept" and "one `GuildContributionNtf` per contribution" are exact statements.
//!
//! | message | effect |
//! |---|---|
//! | `AllGuilds` | the table of briefs is replaced |
//! | `CreateGuild` | a brief (level 1); for the founder the own guild with the master |
//! | `Guild` | the own guild replaced (a full record) |
//! | `SetGuild` | `obj_id` = the bot: joins (`id != 0`) or leaves (0); another object: its guild id (the nameplate) |
//! | `DestroyGuildNtf` | the guild goes (the own record too) |
//! | `AddGuildMemberNtf`, `RemoveGuildMemberNtf`, `GuildMemberLevelNtf`, `GuildClassNtf`, `GuildNicknameNtf`, `ChgMasterNtf` | the roster |
//! | `GuildAuthorityNtf`, `GuildPenyaNtf`, `GuildSetNameNtf`, `GuildLogoNtf`, `GuildNoticeNtf`, `GuildContributionNtf`, `GuildRealPenya` | the guild's settings and pools |
//! | `GuildGameLogin`, `GuildGameJoin` | presence |
//! | `GuildError`, `GuildInviteNtf` | recorded |

use flyff_proto::pb;
use std::collections::BTreeMap;

/// Records kept in the event log.
const CAP: usize = 4_000;

/// One member of the own guild (`MemberRecord` of the client).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Member {
    /// `0` master .. `4` rookie.
    pub rank: u32,
    /// `0..=2`.
    pub class: i32,
    /// The nickname.
    pub alias: String,
    /// Penya given (falls with a withdrawal; may go negative).
    pub give_gold: i32,
    /// PXP given.
    pub give_pxp: u32,
    /// Wars lost.
    pub lose: i32,
    /// Wars won.
    pub win: i32,
    /// Surrenders.
    pub surrender: i32,
}

/// A guild in brief (`AllGuilds`, `Guild.brief`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brief {
    /// The id.
    pub id: u32,
    /// The master's character id.
    pub master: u32,
    /// The level.
    pub level: i32,
    /// The name (`""` until named).
    pub name: String,
    /// The logo.
    pub logo: u32,
    /// The guild's penya.
    pub gold: u32,
    /// Wars won / lost / surrendered.
    pub win: i32,
    /// Wars lost.
    pub lose: i32,
    /// Surrenders.
    pub surrender: i32,
}

impl Brief {
    fn of(b: &pb::GuildBrief) -> Brief {
        Brief {
            id: b.id_guild,
            master: b.id_master,
            level: b.level,
            name: b.name.clone(),
            logo: b.logo,
            gold: b.guild_gold,
            win: b.win,
            lose: b.lose,
            surrender: b.surrender,
        }
    }
}

/// The full record of the guild the bot belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnGuild {
    /// The guild id.
    pub id: u32,
    /// `m_adwPower` per rank.
    pub powers: [u32; 5],
    /// The salary per rank.
    pub salaries: [u32; 5],
    /// The notice.
    pub notice: String,
    /// The guild's PXP.
    pub pxp: u32,
    /// The enemy guild of a war (0 none).
    pub enemy: u32,
    /// The roster by character id.
    pub members: BTreeMap<u32, Member>,
}

fn five(v: &[u32]) -> [u32; 5] {
    let mut out = [0; 5];
    for (o, x) in out.iter_mut().zip(v) {
        *o = *x;
    }
    out
}

/// What happened, in the order it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// `GuildInviteNtf`.
    Invite {
        /// The inviting guild.
        guild: u32,
        /// The inviting member's character id.
        inviter: u32,
    },
    /// `CreateGuild`.
    Create {
        /// The founder.
        master: u32,
        /// The guild.
        guild: u32,
        /// The founder's name.
        master_name: String,
        /// The guild's name (`""` for an unnamed guild).
        name: String,
    },
    /// `DestroyGuildNtf`.
    Destroy {
        /// The guild.
        guild: u32,
        /// The master's name.
        master_name: String,
    },
    /// `SetGuild` (`obj` is the wire object id).
    SetGuild {
        /// The mover.
        obj: u32,
        /// Its guild (0 none).
        guild: u32,
    },
    /// `Guild` (the full record).
    Full {
        /// The guild.
        guild: u32,
        /// The number of members.
        members: usize,
    },
    /// `AllGuilds`.
    All {
        /// The number of guilds.
        guilds: usize,
    },
    /// `AddGuildMemberNtf`.
    Added {
        /// The member.
        player: u32,
        /// The guild.
        guild: u32,
        /// Its name.
        name: String,
    },
    /// `RemoveGuildMemberNtf`.
    Removed {
        /// The member.
        player: u32,
        /// The guild.
        guild: u32,
    },
    /// `GuildMemberLevelNtf`.
    Rank {
        /// The member.
        player: u32,
        /// The new rank.
        rank: i32,
    },
    /// `GuildClassNtf`.
    Class {
        /// The member.
        player: u32,
        /// The new class.
        class: i32,
    },
    /// `GuildNicknameNtf`.
    Nickname {
        /// The member.
        player: u32,
        /// The nickname.
        alias: String,
    },
    /// `ChgMasterNtf`.
    Master {
        /// The old master.
        old: u32,
        /// The new master.
        new: u32,
    },
    /// `GuildAuthorityNtf`.
    Authority {
        /// The five words.
        powers: [u32; 5],
    },
    /// `GuildPenyaNtf`.
    Salary {
        /// The rank.
        rank: u32,
        /// Its salary.
        penya: u32,
    },
    /// `GuildSetNameNtf`.
    Named {
        /// The guild.
        guild: u32,
        /// The name.
        name: String,
    },
    /// `GuildLogoNtf`.
    Logo {
        /// The guild.
        guild: u32,
        /// The logo.
        logo: u32,
    },
    /// `GuildNoticeNtf`.
    Notice {
        /// The guild.
        guild: u32,
        /// The notice.
        notice: String,
    },
    /// `GuildContributionNtf`.
    Contribution {
        /// The guild.
        guild: u32,
        /// The contributor.
        player: u32,
        /// The PXP of this contribution.
        pxp_delta: u32,
        /// The penya of this contribution.
        penya_delta: u32,
        /// The guild's PXP after it.
        guild_pxp: u32,
        /// The guild's penya after it.
        guild_penya: u32,
        /// The guild's level after it.
        level: u32,
    },
    /// `GuildRealPenya` (the salary payout).
    RealPenya {
        /// The guild's penya.
        gold: i32,
        /// The receiver's rank.
        rank: i32,
    },
    /// `GuildGameLogin`.
    Login {
        /// Login (true) or logout.
        login: bool,
        /// The member.
        player: u32,
    },
    /// `GuildGameJoin`.
    Join {
        /// The members that are online.
        ids: Vec<u32>,
    },
    /// `GuildError`.
    Error {
        /// 1 name taken, 2 salary out of range.
        code: i32,
    },
}

/// An [`Ev`] with when it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Global sequence number of the fight log.
    pub seq: u64,
    /// Local sim frame.
    pub frame: u64,
    /// What.
    pub ev: Ev,
}

/// The bot's view of guilds.
#[derive(Clone, Debug, Default)]
pub struct GuildMirror {
    /// Every guild in brief by id.
    pub briefs: BTreeMap<u32, Brief>,
    /// The `next_id` of the last `AllGuilds`.
    pub next_id: u32,
    /// The full record of the own guild.
    pub own: Option<OwnGuild>,
    /// The guild id of every mover that announced one (`SetGuild`, wire object id).
    pub guild_of_obj: BTreeMap<u32, u32>,
    /// Members that are online (`GuildGameJoin`, `GuildGameLogin`).
    pub online: BTreeMap<u32, bool>,
    /// The last `GuildRealPenya`.
    pub real_penya: Option<(i32, i32)>,
    /// Everything that came, in order.
    pub events: Vec<Event>,
}

impl GuildMirror {
    fn push(&mut self, seq: u64, frame: u64, ev: Ev) {
        if self.events.len() >= CAP {
            self.events.drain(..CAP / 10);
        }
        self.events.push(Event { seq, frame, ev });
    }

    /// The own guild in brief.
    pub fn own_brief(&self) -> Option<&Brief> {
        self.briefs.get(&self.own.as_ref()?.id)
    }

    /// The id of the own guild (0 none).
    pub fn own_id(&self) -> u32 {
        self.own.as_ref().map_or(0, |o| o.id)
    }

    /// The brief of the guild named `name` (case-insensitive).
    pub fn by_name(&self, name: &str) -> Option<&Brief> {
        self.briefs
            .values()
            .find(|b| !b.name.is_empty() && b.name.eq_ignore_ascii_case(name))
    }

    /// The events after `seq`.
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &Event> {
        self.events.iter().filter(move |e| e.seq > seq)
    }

    /// How many events after `seq` satisfy `pred`.
    pub fn count_since(&self, seq: u64, pred: impl Fn(&Ev) -> bool) -> usize {
        self.since(seq).filter(|e| pred(&e.ev)).count()
    }

    /// `GuildInviteNtf`.
    pub fn on_invite(&mut self, m: &pb::GuildInviteNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Invite {
                guild: m.id_guild,
                inviter: m.id_inviter,
            },
        );
    }

    /// `CreateGuild`; `me` is the bot's character id.
    pub fn on_create(&mut self, m: &pb::CreateGuild, me: u32, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Create {
                master: m.id_player,
                guild: m.id_guild,
                master_name: m.master_name.clone(),
                name: m.guild_name.clone(),
            },
        );
        if self.briefs.contains_key(&m.id_guild) {
            return;
        }
        self.briefs.insert(
            m.id_guild,
            Brief {
                id: m.id_guild,
                master: m.id_player,
                level: 1,
                name: m.guild_name.clone(),
                ..Brief::default()
            },
        );
        if m.id_player == me && me != 0 {
            self.own = Some(OwnGuild {
                id: m.id_guild,
                powers: [0xFF, 0, 0, 0, 0],
                members: BTreeMap::from([(m.id_player, Member::default())]),
                ..OwnGuild::default()
            });
        }
    }

    /// `DestroyGuildNtf`.
    pub fn on_destroy(&mut self, m: &pb::DestroyGuildNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Destroy {
                guild: m.id_guild,
                master_name: m.master_name.clone(),
            },
        );
        if self.briefs.remove(&m.id_guild).is_none() {
            return;
        }
        if self.own.as_ref().is_some_and(|o| o.id == m.id_guild) {
            self.own = None;
        }
    }

    /// `SetGuild` of the object `obj`; `self_obj` is the bot's object id.
    pub fn on_set_guild(
        &mut self,
        obj: u32,
        m: &pb::SetGuild,
        self_obj: u32,
        seq: u64,
        frame: u64,
    ) {
        self.push(
            seq,
            frame,
            Ev::SetGuild {
                obj,
                guild: m.id_guild,
            },
        );
        self.guild_of_obj.insert(obj, m.id_guild);
        if obj == self_obj && self_obj != 0 {
            // the own guild record is dropped when the player has none now or when it is another guild's
            if m.id_guild == 0 || self.own.as_ref().is_some_and(|o| o.id != m.id_guild) {
                self.own = None;
            }
        }
    }

    /// `Guild`: the full record of the own guild.
    pub fn on_full(&mut self, m: &pb::Guild, seq: u64, frame: u64) {
        let Some(g) = m.guild.as_ref() else { return };
        let Some(b) = g.brief.as_ref() else { return };
        let mut members = BTreeMap::new();
        for x in &g.members {
            members.insert(
                x.id_player,
                Member {
                    rank: x.member_level,
                    class: x.class,
                    alias: x.alias.clone(),
                    give_gold: x.give_gold,
                    give_pxp: x.give_pxp_count,
                    lose: x.lose,
                    win: x.win,
                    surrender: x.surrender,
                },
            );
        }
        self.push(
            seq,
            frame,
            Ev::Full {
                guild: b.id_guild,
                members: members.len(),
            },
        );
        self.briefs.insert(b.id_guild, Brief::of(b));
        self.own = Some(OwnGuild {
            id: b.id_guild,
            powers: five(&g.power),
            salaries: five(&g.penya_per_level),
            notice: g.notice.clone(),
            pxp: g.contribution_pxp,
            enemy: g.id_enemy_guild,
            members,
        });
    }

    /// `AllGuilds`.
    pub fn on_all(&mut self, m: &pb::AllGuilds, seq: u64, frame: u64) {
        self.briefs = m
            .guilds
            .iter()
            .map(|b| (b.id_guild, Brief::of(b)))
            .collect();
        self.next_id = m.next_id;
        self.push(
            seq,
            frame,
            Ev::All {
                guilds: m.guilds.len(),
            },
        );
    }

    /// `AddGuildMemberNtf`.
    pub fn on_added(&mut self, m: &pb::AddGuildMemberNtf, seq: u64, frame: u64) {
        let player = m.info.as_ref().map_or(0, |i| i.id_player);
        self.push(
            seq,
            frame,
            Ev::Added {
                player,
                guild: m.id_guild,
                name: m.name.clone(),
            },
        );
        if let Some(o) = self.own.as_mut().filter(|o| o.id == m.id_guild) {
            o.members.entry(player).or_insert(Member {
                rank: 4,
                ..Member::default()
            });
        }
    }

    /// `RemoveGuildMemberNtf`.
    pub fn on_removed(&mut self, m: &pb::RemoveGuildMemberNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Removed {
                player: m.id_player,
                guild: m.id_guild,
            },
        );
        if let Some(o) = self.own.as_mut().filter(|o| o.id == m.id_guild) {
            o.members.remove(&m.id_player);
        }
    }

    /// `GuildMemberLevelNtf`: the new rank resets the class.
    pub fn on_rank(&mut self, m: &pb::GuildMemberLevelNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Rank {
                player: m.id_player,
                rank: m.rank,
            },
        );
        if let Some(x) = self.member_mut(m.id_player) {
            x.rank = u32::try_from(m.rank).unwrap_or(4);
            x.class = 0;
        }
    }

    /// `GuildClassNtf`.
    pub fn on_class(&mut self, m: &pb::GuildClassNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Class {
                player: m.id_player,
                class: m.class,
            },
        );
        if let Some(x) = self.member_mut(m.id_player) {
            x.class = m.class;
        }
    }

    /// `GuildNicknameNtf`.
    pub fn on_nickname(&mut self, m: &pb::GuildNicknameNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Nickname {
                player: m.id_player,
                alias: m.alias.clone(),
            },
        );
        if let Some(x) = self.member_mut(m.id_player) {
            x.alias = m.alias.clone();
        }
    }

    /// `ChgMasterNtf`: the old master becomes a rookie, the new one the master.
    pub fn on_master(&mut self, m: &pb::ChgMasterNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Master {
                old: m.old_master,
                new: m.new_master,
            },
        );
        if let Some(o) = self.own.as_mut() {
            if let Some(a) = o.members.get_mut(&m.old_master) {
                a.rank = 4;
                a.class = 0;
            }
            if let Some(b) = o.members.get_mut(&m.new_master) {
                b.rank = 0;
                b.class = 0;
            }
            let id = o.id;
            if let Some(br) = self.briefs.get_mut(&id) {
                br.master = m.new_master;
            }
        }
    }

    /// `GuildAuthorityNtf`.
    pub fn on_authority(&mut self, m: &pb::GuildAuthorityNtf, seq: u64, frame: u64) {
        let powers = five(&m.power);
        self.push(seq, frame, Ev::Authority { powers });
        if let Some(o) = self.own.as_mut() {
            o.powers = powers;
        }
    }

    /// `GuildPenyaNtf`: the salary of one rank.
    pub fn on_salary(&mut self, m: &pb::GuildPenyaNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Salary {
                rank: m.rank,
                penya: m.penya,
            },
        );
        if let Some(s) = self
            .own
            .as_mut()
            .and_then(|o| o.salaries.get_mut(m.rank as usize))
        {
            *s = m.penya;
        }
    }

    /// `GuildSetNameNtf`.
    pub fn on_named(&mut self, m: &pb::GuildSetNameNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Named {
                guild: m.id_guild,
                name: m.name.clone(),
            },
        );
        if let Some(b) = self.briefs.get_mut(&m.id_guild) {
            b.name = m.name.clone();
        }
    }

    /// `GuildLogoNtf`.
    pub fn on_logo(&mut self, m: &pb::GuildLogoNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Logo {
                guild: m.id_guild,
                logo: m.logo,
            },
        );
        if let Some(b) = self.briefs.get_mut(&m.id_guild) {
            b.logo = m.logo;
        }
    }

    /// `GuildNoticeNtf`.
    pub fn on_notice(&mut self, m: &pb::GuildNoticeNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Notice {
                guild: m.id_guild,
                notice: m.notice.clone(),
            },
        );
        if let Some(o) = self.own.as_mut().filter(|o| o.id == m.id_guild) {
            o.notice = m.notice.clone();
        }
    }

    /// `GuildContributionNtf`: the guild's level, PXP and penya are set, the contributor's counters grow by the deltas.
    pub fn on_contribution(&mut self, m: &pb::GuildContributionNtf, seq: u64, frame: u64) {
        self.push(
            seq,
            frame,
            Ev::Contribution {
                guild: m.id_guild,
                player: m.id_player,
                pxp_delta: m.pxp_delta,
                penya_delta: m.penya_delta,
                guild_pxp: m.guild_pxp,
                guild_penya: m.guild_penya,
                level: m.guild_level,
            },
        );
        let Some(b) = self.briefs.get_mut(&m.id_guild) else {
            return;
        };
        b.level = i32::try_from(m.guild_level).unwrap_or(i32::MAX);
        b.gold = m.guild_penya;
        if let Some(o) = self.own.as_mut().filter(|o| o.id == m.id_guild) {
            o.pxp = m.guild_pxp;
            if let Some(x) = o.members.get_mut(&m.id_player) {
                x.give_pxp = x.give_pxp.wrapping_add(m.pxp_delta);
                x.give_gold = x.give_gold.wrapping_add(m.penya_delta as i32); // BOUNDS: the wire word is the signed delta
            }
        }
    }

    /// `GuildRealPenya`: the guild's penya after the salary run.
    pub fn on_real_penya(&mut self, m: &pb::GuildRealPenya, seq: u64, frame: u64) {
        self.real_penya = Some((m.gold, m.rank));
        self.push(
            seq,
            frame,
            Ev::RealPenya {
                gold: m.gold,
                rank: m.rank,
            },
        );
        if let Some(id) = self.own.as_ref().map(|o| o.id)
            && let Some(b) = self.briefs.get_mut(&id)
        {
            b.gold = u32::try_from(m.gold).unwrap_or(0);
        }
    }

    /// `GuildGameLogin`.
    pub fn on_login(&mut self, m: &pb::GuildGameLogin, seq: u64, frame: u64) {
        self.online.insert(m.id_player, m.login);
        self.push(
            seq,
            frame,
            Ev::Login {
                login: m.login,
                player: m.id_player,
            },
        );
    }

    /// `GuildGameJoin`: the members that are online at the join.
    pub fn on_join(&mut self, m: &pb::GuildGameJoin, seq: u64, frame: u64) {
        for id in &m.ids {
            self.online.insert(*id, true);
        }
        self.push(seq, frame, Ev::Join { ids: m.ids.clone() });
    }

    /// `GuildError`.
    pub fn on_error(&mut self, m: &pb::GuildError, seq: u64, frame: u64) {
        self.push(seq, frame, Ev::Error { code: m.code });
    }

    /// The guild's penya as the bank window says it (`GuildBankWndNtf`): the brief of the own guild follows (the browser keeps it there).
    pub fn set_own_gold(&mut self, gold: u32) {
        if let Some(id) = self.own.as_ref().map(|o| o.id)
            && let Some(b) = self.briefs.get_mut(&id)
        {
            b.gold = gold;
        }
    }

    /// Penya left the guild bank (`PenyaMine`, `PenyaAll`, a game master's removal): the pool never goes below zero and - unless the penya paid
    /// for a cloak - the contribution of the member who took it falls by the amount.
    pub fn take_own_gold(&mut self, gold: u32, player: u32, cloak: bool) {
        let Some(id) = self.own.as_ref().map(|o| o.id) else {
            return;
        };
        if let Some(b) = self.briefs.get_mut(&id) {
            b.gold = b.gold.saturating_sub(gold);
        }
        if !cloak && let Some(x) = self.member_mut(player) {
            x.give_gold = x.give_gold.wrapping_sub(gold as i32); // BOUNDS: the wire word is signed
        }
    }

    fn member_mut(&mut self, id: u32) -> Option<&mut Member> {
        self.own.as_mut()?.members.get_mut(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brief(id: u32, name: &str, level: i32) -> pb::GuildBrief {
        pb::GuildBrief {
            id_guild: id,
            id_master: 10,
            level,
            name: name.into(),
            ..pb::GuildBrief::default()
        }
    }

    fn full(id: u32) -> pb::Guild {
        pb::Guild {
            guild: Some(pb::GuildFull {
                brief: Some(brief(id, "Lions", 2)),
                power: vec![255, 0, 0, 0, 0],
                penya_per_level: vec![0, 0, 0, 0, 1000],
                notice: "hi".into(),
                contribution_pxp: 7,
                id_enemy_guild: 0,
                members: vec![
                    pb::GuildMember {
                        id_player: 10,
                        member_level: 0,
                        ..pb::GuildMember::default()
                    },
                    pb::GuildMember {
                        id_player: 11,
                        member_level: 4,
                        alias: "bob".into(),
                        ..pb::GuildMember::default()
                    },
                ],
                ..pb::GuildFull::default()
            }),
        }
    }

    #[test]
    fn a_founder_gets_the_stub_and_the_full_record_replaces_it() {
        let mut g = GuildMirror::default();
        g.on_create(
            &pb::CreateGuild {
                id_player: 10,
                id_guild: 5,
                master_name: "Ann".into(),
                guild_name: "Lions".into(),
            },
            10,
            1,
            1,
        );
        assert_eq!(g.own_id(), 5);
        assert_eq!(g.own.as_ref().unwrap().powers, [255, 0, 0, 0, 0]);
        assert_eq!(g.own_brief().unwrap().level, 1);
        g.on_full(&full(5), 2, 2);
        let o = g.own.as_ref().unwrap();
        assert_eq!(o.members.len(), 2);
        assert_eq!(o.members[&11].alias, "bob");
        assert_eq!(o.salaries, [0, 0, 0, 0, 1000]);
        assert_eq!(g.own_brief().unwrap().level, 2);
        // a second CreateGuild of the same id (another listener) changes nothing
        g.on_create(
            &pb::CreateGuild {
                id_player: 10,
                id_guild: 5,
                master_name: "Ann".into(),
                guild_name: "Lions".into(),
            },
            10,
            3,
            3,
        );
        assert_eq!(g.own.as_ref().unwrap().members.len(), 2);
        assert_eq!(g.count_since(0, |e| matches!(e, Ev::Create { .. })), 2);
    }

    #[test]
    fn a_bystander_learns_only_the_brief() {
        let mut g = GuildMirror::default();
        g.on_create(
            &pb::CreateGuild {
                id_player: 10,
                id_guild: 5,
                master_name: "Ann".into(),
                guild_name: "Lions".into(),
            },
            99,
            1,
            1,
        );
        assert!(g.own.is_none());
        assert_eq!(g.by_name("lions").unwrap().id, 5);
        assert_eq!(g.by_name("Tigers"), None);
    }

    #[test]
    fn membership_changes_follow_the_client_reducers() {
        let mut g = GuildMirror::default();
        g.on_full(&full(5), 1, 1);
        g.on_added(
            &pb::AddGuildMemberNtf {
                info: Some(pb::GuildMemberInfo {
                    id_player: 12,
                    multi_no: 1,
                }),
                id_guild: 5,
                name: "Cy".into(),
            },
            2,
            2,
        );
        assert_eq!(g.own.as_ref().unwrap().members[&12].rank, 4);
        g.on_rank(
            &pb::GuildMemberLevelNtf {
                id_player: 12,
                rank: 2,
            },
            3,
            3,
        );
        g.on_class(
            &pb::GuildClassNtf {
                id_player: 12,
                class: 1,
            },
            4,
            4,
        );
        assert_eq!(g.own.as_ref().unwrap().members[&12].class, 1);
        // a rank change resets the class
        g.on_rank(
            &pb::GuildMemberLevelNtf {
                id_player: 12,
                rank: 1,
            },
            5,
            5,
        );
        let m = &g.own.as_ref().unwrap().members[&12];
        assert_eq!((m.rank, m.class), (1, 0));
        g.on_master(
            &pb::ChgMasterNtf {
                old_master: 10,
                new_master: 12,
            },
            6,
            6,
        );
        let o = g.own.as_ref().unwrap();
        assert_eq!((o.members[&10].rank, o.members[&12].rank), (4, 0));
        assert_eq!(g.own_brief().unwrap().master, 12);
        g.on_removed(
            &pb::RemoveGuildMemberNtf {
                id_player: 11,
                id_guild: 5,
            },
            7,
            7,
        );
        assert!(!g.own.as_ref().unwrap().members.contains_key(&11));
        // a removal of another guild's member is ignored
        g.on_removed(
            &pb::RemoveGuildMemberNtf {
                id_player: 10,
                id_guild: 9,
            },
            8,
            8,
        );
        assert!(g.own.as_ref().unwrap().members.contains_key(&10));
    }

    #[test]
    fn contributions_set_the_guild_and_grow_the_member() {
        let mut g = GuildMirror::default();
        g.on_full(&full(5), 1, 1);
        g.on_contribution(
            &pb::GuildContributionNtf {
                id_guild: 5,
                id_player: 11,
                pxp_delta: 0,
                penya_delta: 5_200,
                guild_pxp: 7,
                guild_penya: 5_200,
                guild_level: 3,
            },
            2,
            2,
        );
        assert_eq!(g.own_brief().unwrap().level, 3);
        assert_eq!(g.own_brief().unwrap().gold, 5_200);
        assert_eq!(g.own.as_ref().unwrap().members[&11].give_gold, 5_200);
        g.on_real_penya(
            &pb::GuildRealPenya {
                gold: 4_200,
                rank: 4,
            },
            3,
            3,
        );
        assert_eq!(g.own_brief().unwrap().gold, 4_200);
        assert_eq!(g.real_penya, Some((4_200, 4)));
    }

    #[test]
    fn leaving_and_destroying_drop_the_own_record() {
        let mut g = GuildMirror::default();
        g.on_full(&full(5), 1, 1);
        g.on_set_guild(77, &pb::SetGuild { id_guild: 5 }, 77, 2, 2);
        assert_eq!(g.own_id(), 5);
        g.on_set_guild(77, &pb::SetGuild { id_guild: 0 }, 77, 3, 3);
        assert_eq!(g.own_id(), 0);
        assert_eq!(g.guild_of_obj[&77], 0);
        g.on_full(&full(5), 4, 4);
        g.on_destroy(
            &pb::DestroyGuildNtf {
                master_name: "Ann".into(),
                id_guild: 5,
            },
            5,
            5,
        );
        assert!(g.own.is_none() && g.briefs.is_empty());
    }

    #[test]
    fn all_guilds_replaces_the_table_and_the_log_keeps_the_order() {
        let mut g = GuildMirror::default();
        g.on_all(
            &pb::AllGuilds {
                next_id: 9,
                guilds: vec![brief(5, "Lions", 2), brief(6, "Tigers", 1)],
            },
            1,
            1,
        );
        assert_eq!((g.briefs.len(), g.next_id), (2, 9));
        g.on_error(&pb::GuildError { code: 1 }, 2, 2);
        g.on_invite(
            &pb::GuildInviteNtf {
                id_guild: 5,
                id_inviter: 10,
            },
            3,
            3,
        );
        let seqs: Vec<u64> = g.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3]);
        assert_eq!(g.count_since(1, |e| matches!(e, Ev::Error { code: 1 })), 1);
    }
}
