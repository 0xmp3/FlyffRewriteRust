//! Skill actions (Plan/60 §11.4 `learn_skill`, `use_skill`; §11.6 S-SKILL-01; WP-TEST-22): spending skill points with the whole desired
//! table (`DoUseSkillPointReq`, VR-086) and using a skill by its slot (`UseSkillReq`, Plan/17 §6.3). Each action returns a report with the
//! messages the request caused, in the order of the fight log's global sequence numbers; the scenarios assert on the reports.

use crate::bot::fight::{DST_FP, DST_MP};
use crate::bot::skills::{SkillSlot, UseRecord};
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// Frames to wait for the answer to a skill request.
pub const SKILL_WAIT_FRAMES: u64 = 240;
/// Frames the bot keeps running after the answer so that the cost messages have arrived.
pub const SKILL_SETTLE_FRAMES: u64 = 8;
/// `TID_RESKILLPOINT_ERROR`: the answer to a refused skill plan.
pub const TID_RESKILLPOINT_ERROR: i32 = flyff_common::defs::text::TID_RESKILLPOINT_ERROR as i32;

/// What a `DoUseSkillPointReq` did.
#[derive(Clone, Debug, PartialEq)]
pub struct LearnReport {
    /// The server answered with `DoUseSkillPointNtf`.
    pub acked: bool,
    /// The `DefinedText` ids of the answer (`TID_RESKILLPOINT_ERROR` for a refused plan).
    pub texts: Vec<i32>,
    /// Skill points before and after.
    pub points: (i32, i32),
    /// The table the server answered with (the unchanged own table when it refused).
    pub table: Vec<SkillSlot>,
}

/// What a `UseSkillReq` did.
#[derive(Clone, Debug, PartialEq)]
pub struct UseReport {
    /// `SI_*`.
    pub skill_id: u32,
    /// The job-skill slot sent.
    pub slot: usize,
    /// The fight-log sequence number before the request (messages above it belong to it).
    pub seq0: u64,
    /// The bot's local frame when the request went out.
    pub sent_at: u64,
    /// The `UseSkillNtf` of the bot (`None`: refused or ignored).
    pub ntf: Option<UseRecord>,
    /// A `ClearUseSkill` came: the server refused the request.
    pub refused: bool,
    /// The `DefinedText` ids since the request (the reason of a refusal).
    pub texts: Vec<i32>,
    /// MP before the request and the first MP the server said after it.
    pub mp: (Option<i32>, Option<i32>),
    /// FP before the request and the first FP the server said after it.
    pub fp: (Option<i32>, Option<i32>),
}

impl UseReport {
    /// The skill started.
    pub fn accepted(&self) -> bool {
        self.ntf.is_some()
    }

    /// MP paid by the request (`None` when no MP message came).
    pub fn mp_paid(&self) -> Option<i32> {
        Some(self.mp.0? - self.mp.1?)
    }

    /// FP paid by the request (`None` when no FP message came).
    pub fn fp_paid(&self) -> Option<i32> {
        Some(self.fp.0? - self.fp.1?)
    }
}

/// Why [`Bot::kill_with_skill`] stopped: the exits of its loop. A fight that ended with 0 casts is told apart by it (the monster left the
/// view, or the walk up to it failed, or the bot died), so that a red check names its cause instead of "0 casts".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KillEnd {
    /// The monster died (`MoverDeath` seen).
    Killed,
    /// The bot died.
    Dead,
    /// The time given ran out.
    Timeout,
    /// The monster has no mover in the sim of the bot (`world().pos_of(mon)` is `None`): "the monster left the view".
    LeftView,
    /// `approach` (2.5 m within 15 s) did not reach the monster.
    ApproachFailed,
}

impl KillEnd {
    /// The name printed in check details: `killed`, `dead`, `timeout`, `left_view`, `approach_failed`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Killed => "killed",
            Self::Dead => "dead",
            Self::Timeout => "timeout",
            Self::LeftView => "left_view",
            Self::ApproachFailed => "approach_failed",
        }
    }
}

/// How [`Bot::kill_with_skill`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KillReport {
    /// The monster died.
    pub killed: bool,
    /// The bot is the killer of the `MoverDeath`.
    pub by_me: bool,
    /// Casts the server accepted.
    pub casts: u32,
    /// Casts the server refused.
    pub refused: u32,
    /// The fight-log sequence number when the fight began.
    pub seq0: u64,
    /// The sequence number of the `MoverDeath`.
    pub death_seq: Option<u64>,
    /// Bot frames the fight took.
    pub frames: u64,
    /// Why the fight stopped.
    pub ended: KillEnd,
}

impl Bot {
    /// The own cast starts on the own sim when the server took it (its `UseSkillNtf`), as the browser does
    /// (`web/src/game/combat/skills.ts`, `useSkillNtf`; `DoUseSkill` steps 17-19): `SET_SKILL`, then the motion message through
    /// `local_act`. Before session 43 the bot skipped it: its sim never knew a cast was running, it sent the next one during the
    /// motion and the server dropped it at step 20 (an Elementor's server took 532 of 1,450 casts). Now [`Bot::attack_until_dead`]
    /// waits for the motion's end, as a player's client would.
    pub(crate) fn start_own_cast(&mut self, m: &pb::UseSkillNtf) {
        use flyff_common::defs::attribute::{KT_MAGIC, KT_SKILL};
        use flyff_common::defs::skill::SI_GEN_ATK_COUNTER;
        use flyff_sim::{
            OBJACT_USESKILL, OBJMSG_MAGICCASTING, OBJMSG_MAGICSKILL, OBJMSG_MELEESKILL,
        };
        /// `SUT_QUEUEING`.
        const QUEUEING: i32 = 2;
        let Some(prop) = self.shared.skill(m.skill_id).cloned() else {
            return;
        };
        let cast_ticks = m.casting_time.max(0);
        let mut motion = prop.use_motion;
        let msg = if prop.skill_type == KT_MAGIC {
            if m.use_type == QUEUEING {
                motion += 2;
                OBJMSG_MAGICSKILL
            } else {
                OBJMSG_MAGICCASTING
            }
        } else if prop.skill_type == KT_SKILL {
            OBJMSG_MELEESKILL
        } else {
            return;
        };
        // no cast animation
        if m.use_type != QUEUEING && cast_ticks == 0 && m.skill_id != SI_GEN_ATK_COUNTER {
            motion += 2;
        }
        let me = flyff_common::ObjId(self.me.obj_id);
        let skill_count = self.shared.skill_count(m.skill_id, m.level);
        let _ = self
            .world
            .sim
            .submit(flyff_sim::client::commands::Cmd::SetSkill {
                id: me,
                skill: m.skill_id,
                level: m.level,
                target: flyff_common::ObjId(m.target),
                skill_count,
                act: OBJACT_USESKILL,
            });
        // BOUNDS: ids and motions as the sim's i32 parameters (bit patterns, as the browser passes them)
        let r = self.world.sim.local_act(
            msg,
            [
                motion as i32,
                m.target as i32,
                cast_ticks,
                m.skill_id as i32,
                0,
            ],
        );
        tracing::trace!(target: "flyff_bot", "own cast {} started on the sim: {r}", m.skill_id);
    }

    /// Asks for the whole table `want` (45 entries, positional): `DoUseSkillPointReq`. The server validates it (VR-086), spends the points
    /// and answers with `DoUseSkillPointNtf`, or with `TID_RESKILLPOINT_ERROR`.
    pub async fn learn_table(&mut self, want: Vec<SkillSlot>) -> Result<LearnReport, BotError> {
        self.step("learn_table");
        let n0 = self.skills.tables.len();
        let seq0 = self.fight.seq();
        let sp0 = self.skills.points;
        self.send(pb::DoUseSkillPointReq {
            skills: want
                .iter()
                .map(|s| pb::Skill {
                    skill_id: s.id,
                    level: s.level,
                    exp: s.exp,
                })
                .collect(),
        });
        let until = self.frame() + SKILL_WAIT_FRAMES;
        let seen =
            |b: &Bot| b.skills.tables.len() > n0 || b.fight.texts.iter().any(|(s, _)| *s > seq0);
        while !seen(self) && self.frame() < until {
            self.advance().await?;
        }
        if seen(self) {
            self.run_frames(SKILL_SETTLE_FRAMES).await?;
        }
        Ok(LearnReport {
            acked: self.skills.tables.len() > n0,
            texts: self
                .fight
                .texts
                .iter()
                .filter(|(s, _)| *s > seq0)
                .map(|(_, t)| *t)
                .collect(),
            points: (sp0, self.skills.points),
            table: self.skills.slots.clone(),
        })
    }

    /// Raises the skills of `raises` (`(SI_*, target level)`) and asks for the resulting table.
    pub async fn learn_skills(&mut self, raises: &[(u32, u32)]) -> Result<LearnReport, BotError> {
        let mut want = self.skills.slots.clone();
        for &(id, level) in raises {
            let Some(slot) = self.skills.slot_of(id) else {
                return Err(self.error(BotErrorKind::Protocol(format!(
                    "the skill {id} is not in the table of the job {}",
                    self.skills.job
                ))));
            };
            if let Some(s) = want.get_mut(slot) {
                s.level = level;
            }
        }
        self.learn_table(want).await
    }

    /// `UseSkillReq{slot of skill_id, target}` (`target` `NULL_ID` for a skill on self): waits for the `UseSkillNtf` of the bot or the
    /// `ClearUseSkill` of a refusal and for the cost messages.
    pub async fn use_skill(&mut self, skill_id: u32, target: u32) -> Result<UseReport, BotError> {
        self.step("use_skill");
        let Some(slot) = self.skills.slot_of(skill_id) else {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the skill {skill_id} is not in the table of the job {}",
                self.skills.job
            ))));
        };
        let seq0 = self.fight.seq();
        let sent_at = self.frame();
        let (mp0, fp0) = (self.fight.vitals.mp, self.fight.vitals.fp);
        // the client's line of sight for a skill on another mover (`ProcessMoveArrival`, `OBJACT_USESKILL`): blocked, nothing is
        // sent and the client says `TID_GAME_BLOCKTARGETING` (`Bot::los_blocked`)
        if target != crate::bot::skills::NULL_ID
            && target != self.me.obj_id
            && self.los_blocked(target)
        {
            return Ok(UseReport {
                skill_id,
                slot,
                seq0,
                sent_at,
                ntf: None,
                refused: true,
                texts: vec![flyff_common::defs::text::TID_GAME_BLOCKTARGETING as i32],
                mp: (mp0, None),
                fp: (fp0, None),
            });
        }
        self.send(pb::UseSkillReq {
            r#type: 0,
            slot: slot as u32, // BOUNDS: below 45
            target,
            use_type: 0,
            control: false,
        });
        let me = self.me.obj_id;
        let until = self.frame() + SKILL_WAIT_FRAMES;
        let seen = |b: &Bot| {
            b.skills.own_use_after(me, skill_id, seq0).is_some() || b.skills.cleared_after(seq0) > 0
        };
        while !seen(self) && self.frame() < until {
            self.advance().await?;
        }
        if seen(self) {
            self.run_frames(SKILL_SETTLE_FRAMES).await?;
        }
        let first_after = |dst: i32| {
            self.fight
                .pools
                .iter()
                .find(|(s, _, d, _)| *s > seq0 && *d == dst)
                .map(|(_, _, _, v)| *v)
        };
        Ok(UseReport {
            skill_id,
            slot,
            seq0,
            sent_at,
            ntf: self.skills.own_use_after(me, skill_id, seq0).cloned(),
            refused: self.skills.cleared_after(seq0) > 0,
            texts: self
                .fight
                .texts
                .iter()
                .filter(|(s, _)| *s > seq0)
                .map(|(_, t)| *t)
                .collect(),
            mp: (mp0, first_after(DST_MP)),
            fp: (fp0, first_after(DST_FP)),
        })
    }

    /// Walks up to monster `mon` (`SetTargetReq` and a follow) until it is within `reach_m` or `within` has passed; the bot stands
    /// still afterwards. `true` when it is in reach.
    pub async fn approach(
        &mut self,
        mon: u32,
        reach_m: f32,
        within: std::time::Duration,
    ) -> Result<bool, BotError> {
        self.step("approach");
        let until = self.frame() + (within.as_secs_f64() * 60.0) as u64;
        self.target(mon);
        self.start_follow(mon, (reach_m - 1.0).max(0.8));
        let mut near = false;
        while self.frame() < until {
            self.run_frames(6).await?;
            let (Some(me), Some(t)) = (self.pos(), self.world.pos_of(mon)) else {
                break;
            };
            if crate::bot::actions::combat::dist(me, t) <= reach_m {
                near = true;
                break;
            }
        }
        self.stop();
        // the stop settles and the final state goes out
        self.run_frames(12).await?;
        Ok(near)
    }

    /// Kills monster `mon` with the skill `skill_id` (one cast every `gap` frames, walking up again when the monster moved away):
    /// returns how it ended. The killing blow has no `Damage` message (the browser learns the death from `MoverDeath`).
    pub async fn kill_with_skill(
        &mut self,
        mon: u32,
        skill_id: u32,
        gap_frames: u64,
        within: std::time::Duration,
    ) -> Result<KillReport, BotError> {
        self.step("kill_with_skill");
        let began = self.frame();
        let until = began + (within.as_secs_f64() * 60.0) as u64;
        let seq0 = self.fight.seq();
        let mut casts = 0u32;
        let mut refused = 0u32;
        let ended = loop {
            if let Some(d) = self.fight.deaths.iter().rev().find(|d| d.obj == mon) {
                return Ok(KillReport {
                    killed: true,
                    by_me: d.attacker == self.fight.me,
                    casts,
                    refused,
                    seq0,
                    death_seq: Some(d.seq),
                    frames: self.frame() - began,
                    ended: KillEnd::Killed,
                });
            }
            if self.fight.vitals.dead {
                break KillEnd::Dead;
            }
            if self.frame() >= until {
                break KillEnd::Timeout;
            }
            let Some(t) = self.world.pos_of(mon) else {
                break KillEnd::LeftView; // the monster left the view
            };
            let far = self
                .pos()
                .is_none_or(|me| crate::bot::actions::combat::dist(me, t) > 3.0);
            if far
                && !self
                    .approach(mon, 2.5, std::time::Duration::from_secs(15))
                    .await?
            {
                break KillEnd::ApproachFailed;
            }
            let r = self.use_skill(skill_id, mon).await?;
            if r.accepted() {
                casts += 1;
            } else {
                refused += 1;
            }
            self.run_frames(gap_frames).await?;
        };
        Ok(KillReport {
            killed: false,
            by_me: false,
            casts,
            refused,
            seq0,
            death_seq: None,
            frames: self.frame() - began,
            ended,
        })
    }

    /// `UseSkillReq` for a skill on self: the target is the own object (step 2 of `DoUseSkill` wants a valid target; the browser sends
    /// its own id for a skill with `EXT_SELFCHGPARAMET`).
    pub async fn use_skill_on_self(&mut self, skill_id: u32) -> Result<UseReport, BotError> {
        let me = self.me.obj_id;
        self.use_skill(skill_id, me).await
    }
}
