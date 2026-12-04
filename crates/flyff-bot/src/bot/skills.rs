//! What the bot knows about skills, jobs and the stat ledger (Plan/60 §11.1, §11.6 S-SKILL-01 / S-JOB-01; WP-TEST-22): the 45 job-skill
//! slots with their levels and the skill points, every `UseSkillNtf` / `ClearUseSkill` / `DoApplyUseSkill` in message order with the
//! global sequence number of the [`FightLog`](crate::bot::fight::FightLog), the job changes, and the **DST ledger**: the sum of the
//! `SetDestParam` / `ResetDestParam` / `ResetDestParamSync` messages per mover and DST, which is how a test sees that a buff applied
//! its stats and gave exactly them back at its end.
//!
//! The table is rebuilt like the browser's `skillTreeStore` (`web/src/features/skills/tree/reducers.ts`): the join batch carries the 45
//! slots in server order (0-2 vagrant, 3-22 expert, 23-42 pro, 43 master, 44 hero), `JobChanged` (self copy: 45 entries) and
//! `DoUseSkillPointNtf` replace the table, `InitSkillPoint` takes every level below the master slot back to 0, `CmdSetSkillLevel` sets one.

use flyff_proto::pb;
use std::collections::BTreeMap;

/// `MAX_SKILL_JOB`: the job-skill slots of a player.
pub const SLOTS: usize = 45;
/// `NULL_ID`: an empty slot or an absent object.
pub const NULL_ID: u32 = 0xFFFF_FFFF;
/// The slot of the master skill (`m_aJobSkill[43]`); slot 44 is the hero skill. Both keep their level through a reset.
pub const MASTER_SLOT: usize = 43;
/// Records kept per list (the oldest go first).
const CAP: usize = 5_000;

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

/// One job-skill slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillSlot {
    /// `SI_*` (`NULL_ID`: the slot is empty).
    pub id: u32,
    /// The level the server table says.
    pub level: u32,
    /// The skill EXP inside the level (before v7; 0 otherwise).
    pub exp: u32,
}

impl SkillSlot {
    /// An empty slot.
    pub const EMPTY: SkillSlot = SkillSlot {
        id: NULL_ID,
        level: 0,
        exp: 0,
    };

    /// `true` for an empty slot.
    pub fn is_empty(&self) -> bool {
        self.id == NULL_ID
    }
}

/// The slots of a wire list, padded with empty slots or cut to 45.
pub fn slots_of(list: &[pb::Skill]) -> Vec<SkillSlot> {
    let mut v: Vec<SkillSlot> = list
        .iter()
        .take(SLOTS)
        .map(|s| SkillSlot {
            id: s.skill_id,
            level: s.level,
            exp: s.exp,
        })
        .collect();
    v.resize(SLOTS, SkillSlot::EMPTY);
    v
}

/// One `UseSkillNtf` (any caster in view).
#[derive(Clone, Debug, PartialEq)]
pub struct UseRecord {
    /// Global message sequence number (the fight log's).
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// `UseSkillNtf.server_frame`: the frame the server started the action.
    pub server_frame: u64,
    /// The caster (`ServerMsg.obj_id`).
    pub caster: u32,
    /// `SI_*`.
    pub skill_id: u32,
    /// The effective level.
    pub level: u32,
    /// The target object (`NULL_ID`: none).
    pub target: u32,
    /// `SKILLUSETYPE`.
    pub use_type: i32,
    /// The cast time in server ticks.
    pub casting_ticks: i32,
    /// The caster's animation speed when the action started on the server.
    pub ani_speed: f32,
}

/// One `DoApplyUseSkill` (the effect of a skill was applied).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApplyRecord {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The casting object (`ServerMsg.obj_id`).
    pub caster: u32,
    /// The target.
    pub target: u32,
    /// `SI_*`.
    pub skill_id: u32,
    /// Level.
    pub level: u32,
}

/// A `DoUseSkillPointNtf`: the table after a spend of skill points.
#[derive(Clone, Debug, PartialEq)]
pub struct TableAck {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The 45 slots.
    pub slots: Vec<SkillSlot>,
    /// The remaining skill points.
    pub points: i32,
}

/// A `JobChanged` (self copy: 45 positional entries; an observer's copy: a subset).
#[derive(Clone, Debug, PartialEq)]
pub struct JobChange {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The player whose job changed (`ServerMsg.obj_id`).
    pub obj: u32,
    /// The new job (`JOB_*`).
    pub job: i32,
    /// The skill list as sent, padded to 45 entries.
    pub slots: Vec<SkillSlot>,
    /// The number of entries the message carried (45 for the own copy, 20 or 21 for an observer's).
    pub raw_len: usize,
    /// `true` for the own copy (45 entries).
    pub own: bool,
}

/// The skills of the own character and the casts in view.
#[derive(Clone, Debug)]
pub struct SkillMirror {
    /// The own job (`JOB_*`), from the join and `JobChanged`.
    pub job: i32,
    /// The own 45 slots in server order.
    pub slots: Vec<SkillSlot>,
    /// The own skill points.
    pub points: i32,
    /// Every `UseSkillNtf` in view, in order.
    pub uses: Vec<UseRecord>,
    /// `(seq, frame)` of every `ClearUseSkill` (a request the server refused or a skill that was cleared).
    pub cleared: Vec<(u64, u64)>,
    /// Every `DoApplyUseSkill`.
    pub applied: Vec<ApplyRecord>,
    /// Every `DoUseSkillPointNtf`.
    pub tables: Vec<TableAck>,
    /// `(seq, frame, skill_point)` of every `InitSkillPoint`.
    pub resets: Vec<(u64, u64, i32)>,
    /// Every `JobChanged` in view.
    pub job_changes: Vec<JobChange>,
    /// `(seq, frame, skill, level)` of every `CmdSetSkillLevel`.
    pub level_sets: Vec<(u64, u64, u32, u32)>,
    /// `(seq, frame, level)` of every `SetLevel` of the own mover.
    pub levels: Vec<(u64, u64, u32)>,
    /// The action points of the last `SetActionPoint`.
    pub action_points: Option<i32>,
    /// `EndSkillQueueNtf` received.
    pub queue_ends: u32,
    /// The PXP pool (before v7), from the join, `SetExperience` and `SetSkillExp`.
    pub pxp: i64,
    /// Every `SetSkillExp` in order (before v7).
    pub skill_exps: Vec<pb::SetSkillExp>,
}

impl Default for SkillMirror {
    fn default() -> SkillMirror {
        SkillMirror {
            job: 0,
            slots: vec![SkillSlot::EMPTY; SLOTS],
            points: 0,
            uses: Vec::new(),
            cleared: Vec::new(),
            applied: Vec::new(),
            tables: Vec::new(),
            resets: Vec::new(),
            job_changes: Vec::new(),
            level_sets: Vec::new(),
            levels: Vec::new(),
            action_points: None,
            queue_ends: 0,
            pxp: 0,
            skill_exps: Vec::new(),
        }
    }
}

impl SkillMirror {
    /// `SpawnSelf`: the table, the points and the job of the join (also after a world change).
    pub fn on_join(&mut self, m: &pb::SpawnSelf) {
        if let Some(p) = &m.player {
            self.job = i32::try_from(p.job).unwrap_or(0);
        }
        if let Some(s) = &m.self_ {
            self.slots = slots_of(&s.job_skills);
            self.points = s.skill_point;
            self.pxp = s.pxp;
        }
    }

    /// The slot of skill `id` in the own table.
    pub fn slot_of(&self, id: u32) -> Option<usize> {
        self.slots.iter().position(|s| s.id == id)
    }

    /// The level of skill `id` in the own table (0: unknown or not learned).
    pub fn level_of(&self, id: u32) -> u32 {
        self.slot_of(id)
            .and_then(|i| self.slots.get(i))
            .map_or(0, |s| s.level)
    }

    /// The skills with a level above 0.
    pub fn learned(&self) -> Vec<SkillSlot> {
        self.slots
            .iter()
            .filter(|s| !s.is_empty() && s.level > 0)
            .copied()
            .collect()
    }

    /// `SetSkillExp` (before v7): the skill gained EXP or a level, paid with PXP.
    pub fn on_skill_exp(&mut self, m: pb::SetSkillExp) {
        if let Some(s) = self.slots.iter_mut().find(|s| s.id == m.skill_id) {
            s.level = m.level;
            s.exp = m.exp;
        }
        self.pxp = m.pxp;
        push_capped(&mut self.skill_exps, m);
    }

    /// `UseSkillNtf` of caster `obj`.
    pub fn on_use(&mut self, obj: u32, m: &pb::UseSkillNtf, seq: u64, frame: u64) {
        push_capped(
            &mut self.uses,
            UseRecord {
                seq,
                frame,
                server_frame: m.server_frame,
                caster: obj,
                skill_id: m.skill_id,
                level: m.level,
                target: m.target,
                use_type: m.use_type,
                casting_ticks: m.casting_time,
                ani_speed: m.ani_speed,
            },
        );
    }

    /// `ClearUseSkill`.
    pub fn on_clear(&mut self, seq: u64, frame: u64) {
        push_capped(&mut self.cleared, (seq, frame));
    }

    /// `DoApplyUseSkill` of the casting object `obj`.
    pub fn on_apply(&mut self, obj: u32, m: &pb::DoApplyUseSkill, seq: u64, frame: u64) {
        push_capped(
            &mut self.applied,
            ApplyRecord {
                seq,
                frame,
                caster: obj,
                target: m.target,
                skill_id: m.skill_id,
                level: m.level,
            },
        );
    }

    /// `DoUseSkillPointNtf`: the table and the points after the spend.
    pub fn on_table(&mut self, m: &pb::DoUseSkillPointNtf, seq: u64, frame: u64) {
        self.slots = slots_of(&m.skills);
        self.points = m.skill_point;
        push_capped(
            &mut self.tables,
            TableAck {
                seq,
                frame,
                slots: self.slots.clone(),
                points: self.points,
            },
        );
    }

    /// `InitSkillPoint`: every level below the master slot goes back to 0 and the points are the new total.
    pub fn on_reset(&mut self, m: &pb::InitSkillPoint, seq: u64, frame: u64) {
        for s in self.slots.iter_mut().take(MASTER_SLOT) {
            if !s.is_empty() {
                s.level = 0;
            }
        }
        self.points = m.skill_point;
        push_capped(&mut self.resets, (seq, frame, m.skill_point));
    }

    /// `CmdSetSkillLevel`: a GM or a script set one level (an unknown skill changes nothing).
    pub fn on_level_set(&mut self, m: &pb::CmdSetSkillLevel, seq: u64, frame: u64) {
        if let Some(i) = self.slot_of(m.skill_id)
            && let Some(s) = self.slots.get_mut(i)
        {
            s.level = m.level;
        }
        push_capped(&mut self.level_sets, (seq, frame, m.skill_id, m.level));
    }

    /// `JobChanged` of player `obj` (0 for the self copy); `me` is the bot's object id. The own copy (45 entries) replaces the table.
    pub fn on_job_changed(&mut self, obj: u32, me: u32, m: &pb::JobChanged, seq: u64, frame: u64) {
        // the self copy (45 positional entries) is addressed to the session: its header carries object id 0
        let own = (obj == me || obj == 0) && m.skills.len() == SLOTS;
        let slots = slots_of(&m.skills);
        if own {
            self.job = m.job;
            self.slots = slots.clone();
        }
        push_capped(
            &mut self.job_changes,
            JobChange {
                seq,
                frame,
                obj,
                job: m.job,
                slots,
                raw_len: m.skills.len(),
                own,
            },
        );
    }

    /// `SetActionPoint`.
    pub fn on_action_point(&mut self, m: &pb::SetActionPoint) {
        self.action_points = Some(m.action_point);
    }

    /// The `UseSkillNtf` of the bot (`me`) for `skill_id` after sequence number `after`.
    pub fn own_use_after(&self, me: u32, skill_id: u32, after: u64) -> Option<&UseRecord> {
        self.uses
            .iter()
            .find(|u| u.caster == me && u.skill_id == skill_id && u.seq > after)
    }

    /// Refusals (`ClearUseSkill`) after sequence number `after`.
    pub fn cleared_after(&self, after: u64) -> usize {
        self.cleared.iter().filter(|c| c.0 > after).count()
    }
}

/// How a DST message changed a stat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DstKind {
    /// `SetDestParam`: `adj` was added.
    Set,
    /// `ResetDestParam`: `adj` was taken back.
    Reset,
    /// `ResetDestParamSync` (`DST_SPEED`): `adj` was taken back; the message also carries the resulting total.
    ResetSync,
}

/// One DST message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DstEvent {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The server frame of the batch that carried it.
    pub server_frame: u64,
    /// The mover whose stat changed.
    pub obj: u32,
    /// What happened.
    pub kind: DstKind,
    /// `DST_*`.
    pub dst: i32,
    /// The adjustment.
    pub adj: i32,
    /// `SetDestParam.chg` (`NULL_CHGPARAM` 0x7FFFFFFF when unset); 0 for a reset.
    pub chg: i32,
    /// For `ResetSync`: the absolute total the server said after the reset.
    pub total: Option<i32>,
}

/// The sum of every DST message per mover and DST: a buff that gave back exactly what it took leaves the total where it was.
#[derive(Clone, Debug, Default)]
pub struct DstLedger {
    /// Every message, in order.
    pub events: Vec<DstEvent>,
    totals: BTreeMap<(u32, i32), i64>,
}

impl DstLedger {
    /// `SetDestParam` / `ResetDestParam` / `ResetDestParamSync` of mover `obj`.
    #[allow(clippy::too_many_arguments)]
    pub fn note(
        &mut self,
        seq: u64,
        frame: u64,
        server_frame: u64,
        obj: u32,
        kind: DstKind,
        dst: i32,
        adj: i32,
        chg: i32,
        total: Option<i32>,
    ) {
        let delta = match kind {
            DstKind::Set => i64::from(adj),
            DstKind::Reset | DstKind::ResetSync => -i64::from(adj),
        };
        *self.totals.entry((obj, dst)).or_default() += delta;
        push_capped(
            &mut self.events,
            DstEvent {
                seq,
                frame,
                server_frame,
                obj,
                kind,
                dst,
                adj,
                chg,
                total,
            },
        );
    }

    /// The net adjustment of `dst` on mover `obj` since the bot joined (adds minus takes back).
    pub fn total(&self, obj: u32, dst: i32) -> i64 {
        self.totals.get(&(obj, dst)).copied().unwrap_or(0)
    }

    /// The messages of mover `obj` after sequence number `after`.
    pub fn after(&self, obj: u32, after: u64) -> impl Iterator<Item = &DstEvent> {
        self.events
            .iter()
            .filter(move |e| e.obj == obj && e.seq > after)
    }

    /// The DSTs of mover `obj` whose net adjustment is not 0.
    pub fn nonzero(&self, obj: u32) -> Vec<(i32, i64)> {
        self.totals
            .iter()
            .filter(|((o, _), v)| *o == obj && **v != 0)
            .map(|((_, d), v)| (*d, *v))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(id: u32, level: u32) -> pb::Skill {
        pb::Skill {
            skill_id: id,
            level,
            exp: 0,
        }
    }

    #[test]
    fn the_table_follows_the_join_the_spend_the_reset_and_the_job_change() {
        let mut m = SkillMirror::default();
        let join = pb::SpawnSelf {
            player: Some(pb::PlayerPublic {
                job: 0,
                ..pb::PlayerPublic::default()
            }),
            self_: Some(pb::PlayerSelf {
                skill_point: 28,
                job_skills: vec![skill(1, 0), skill(2, 0), skill(NULL_ID, 0)],
                ..pb::PlayerSelf::default()
            }),
            ..pb::SpawnSelf::default()
        };
        m.on_join(&join);
        assert_eq!((m.slots.len(), m.points, m.level_of(1)), (SLOTS, 28, 0));
        assert_eq!(m.slot_of(2), Some(1));
        m.on_table(
            &pb::DoUseSkillPointNtf {
                skills: vec![skill(1, 3), skill(2, 1)],
                skill_point: 20,
            },
            5,
            10,
        );
        assert_eq!((m.level_of(1), m.points, m.tables.len()), (3, 20, 1));
        assert_eq!(m.learned().len(), 2);
        m.on_reset(&pb::InitSkillPoint { skill_point: 28 }, 6, 11);
        assert_eq!((m.level_of(1), m.level_of(2), m.points), (0, 0, 28));
        // the own copy of a job change replaces the table, an observer's copy does not
        let jc = pb::JobChanged {
            job: 1,
            skills: (0..45).map(|i| skill(100 + i, 1)).collect(),
        };
        m.on_job_changed(0, 7, &jc, 7, 12);
        assert_eq!((m.job, m.level_of(100)), (1, 1));
        let obs = pb::JobChanged {
            job: 2,
            skills: vec![skill(5, 1)],
        };
        m.on_job_changed(9, 7, &obs, 8, 13);
        assert_eq!(m.job, 1);
        assert_eq!(m.job_changes.len(), 2);
        assert!(m.job_changes.first().is_some_and(|j| j.own));
        assert!(m.job_changes.get(1).is_some_and(|j| !j.own));
    }

    #[test]
    fn uses_and_refusals_are_found_by_sequence_number() {
        let mut m = SkillMirror::default();
        m.on_clear(3, 10);
        m.on_use(
            7,
            &pb::UseSkillNtf {
                skill_id: 237,
                level: 1,
                target: NULL_ID,
                casting_time: 8,
                server_frame: 400,
                ..pb::UseSkillNtf::default()
            },
            4,
            11,
        );
        assert!(m.own_use_after(7, 237, 3).is_some());
        assert!(m.own_use_after(7, 237, 4).is_none());
        assert!(m.own_use_after(8, 237, 0).is_none());
        assert_eq!((m.cleared_after(0), m.cleared_after(3)), (1, 0));
    }

    #[test]
    fn the_dst_ledger_returns_to_zero_when_a_buff_gives_back_what_it_took() {
        let mut l = DstLedger::default();
        l.note(1, 1, 4, 7, DstKind::Set, 72, 100, 0x7FFF_FFFF, None);
        l.note(2, 1, 4, 7, DstKind::Set, 38, 30, 0x7FFF_FFFF, None);
        assert_eq!(l.total(7, 72), 100);
        assert_eq!(l.nonzero(7), vec![(38, 30), (72, 100)]);
        l.note(9, 600, 2400, 7, DstKind::Reset, 72, 100, 0, None);
        l.note(9, 600, 2400, 7, DstKind::Reset, 38, 30, 0, None);
        assert!(l.nonzero(7).is_empty());
        assert_eq!(l.after(7, 2).count(), 2);
        // another mover's stats are separate
        l.note(10, 601, 2404, 8, DstKind::Set, 72, 5, 0, None);
        assert_eq!((l.total(7, 72), l.total(8, 72)), (0, 5));
        // a sync reset takes back like a reset
        l.note(11, 602, 2408, 8, DstKind::ResetSync, 72, 5, 0, Some(0));
        assert_eq!(l.total(8, 72), 0);
    }
}
