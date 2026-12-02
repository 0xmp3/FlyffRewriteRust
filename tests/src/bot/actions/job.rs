//! Job actions (Plan/60 §11.4 `change_job`, §11.6 S-JOB-01; WP-TEST-22): the repack's fast job change (`UpdateJob`, Plan/16 §11.4) and the
//! skill reset by a game master (`/InitSE`, Plan/16 §8.4). Both are answered with the same burst of messages (`JobChanged`, `SetLevel`,
//! `SetGrowthLearningPoint`, `SetExperience`, `TaskBar`, `SetState`, the three forced `SetPointParam`) whose order a scenario checks.

use crate::bot::skills::{JobChange, SkillSlot};
use crate::bot::{Bot, BotError, ChatKind};
use flyff_proto::pb;

/// Frames to wait for the answer to a job change (the server answers within a tick; the lobby save follows).
pub const JOB_WAIT_FRAMES: u64 = 240;
/// Frames the bot keeps running after the first sign so that the whole burst has arrived.
pub const JOB_SETTLE_FRAMES: u64 = 30;

/// What an `UpdateJob` did.
#[derive(Clone, Debug, PartialEq)]
pub struct JobReport {
    /// The job asked for.
    pub requested: i32,
    /// The own `JobChanged` the request caused (`None`: the server ignored it, as for every invalid target).
    pub changed: Option<JobChange>,
    /// The case names of everything the server sent from the request on, in wire order (`ServerTime` left out).
    pub order: Vec<&'static str>,
    /// Level before and after.
    pub level: (u32, u32),
    /// Skill points before and after.
    pub skill_points: (i32, i32),
    /// Stat points (GP) after.
    pub gp_after: i32,
    /// The own table after the change.
    pub table: Vec<SkillSlot>,
}

impl JobReport {
    /// The server answered (`JobChanged` to the bot).
    pub fn answered(&self) -> bool {
        self.changed.is_some()
    }

    /// The position of the first message `name` in [`JobReport::order`].
    pub fn position(&self, name: &str) -> Option<usize> {
        self.order.iter().position(|n| *n == name)
    }
}

/// What a skill reset did.
#[derive(Clone, Debug, PartialEq)]
pub struct ResetReport {
    /// An `InitSkillPoint` came.
    pub answered: bool,
    /// The skill points the server said.
    pub skill_points: Option<i32>,
    /// The case names from the command on, in wire order.
    pub order: Vec<&'static str>,
}

impl Bot {
    /// The case names of the inbox, in wire order (`ServerTime` is session plumbing).
    pub(crate) fn inbox_names(&self) -> Vec<&'static str> {
        self.inbox
            .iter()
            .map(|(_, m)| m.case().name())
            .filter(|n| *n != "ServerTime")
            .collect()
    }

    /// `UpdateJob{job}` (the fast job change, Plan/16 §11.4): waits for the own `JobChanged` and for the rest of the burst. A target the
    /// strict table does not allow is ignored by the server: `changed` is `None` after [`JOB_WAIT_FRAMES`].
    pub async fn fast_job_change(&mut self, job: i32) -> Result<JobReport, BotError> {
        self.step("fast_job_change");
        let level0 = self.fight.vitals.level;
        let sp0 = self.skills.points;
        let n0 = self.skills.job_changes.len();
        self.clear_inbox();
        self.send(pb::UpdateJob { job });
        let until = self.frame() + JOB_WAIT_FRAMES;
        let answered = |b: &Bot| b.skills.job_changes.iter().skip(n0).any(|j| j.own);
        while !answered(self) && self.frame() < until {
            self.advance().await?;
        }
        if answered(self) {
            self.run_frames(JOB_SETTLE_FRAMES).await?;
        }
        let changed = self
            .skills
            .job_changes
            .iter()
            .skip(n0)
            .find(|j| j.own)
            .cloned();
        Ok(JobReport {
            requested: job,
            changed,
            order: self.inbox_names(),
            level: (level0, self.fight.vitals.level),
            skill_points: (sp0, self.skills.points),
            gp_after: self.fight.vitals.gp,
            table: self.skills.slots.clone(),
        })
    }

    /// `/InitSE` (a game master resets the own skills and gets the points back): waits for `InitSkillPoint`.
    pub async fn gm_reset_skills(&mut self) -> Result<ResetReport, BotError> {
        self.step("gm_reset_skills");
        let n0 = self.skills.resets.len();
        self.clear_inbox();
        self.chat(ChatKind::Say, "/InitSE").await?;
        let until = self.frame() + JOB_WAIT_FRAMES;
        while self.skills.resets.len() == n0 && self.frame() < until {
            self.advance().await?;
        }
        let answered = self.skills.resets.len() > n0;
        if answered {
            self.run_frames(JOB_SETTLE_FRAMES / 2).await?;
        }
        Ok(ResetReport {
            answered,
            skill_points: self.skills.resets.get(n0).map(|r| r.2),
            order: self.inbox_names(),
        })
    }

    /// A game master's `/lv <job> <level> [legend]` (rebuilds the character as that job and level): waits for the answer and returns
    /// the burst. `job` is the job name of the original (`Vagrant`, `Mercenary`, `Blade`...).
    pub async fn gm_level(
        &mut self,
        job: &str,
        level: u32,
        legend: Option<u32>,
    ) -> Result<JobReport, BotError> {
        self.step("gm_level");
        let sp0 = self.skills.points;
        let level0 = self.fight.vitals.level;
        let n0 = self.skills.job_changes.len();
        self.clear_inbox();
        let line = match legend {
            Some(l) => format!("/lv {job} {level} {l}"),
            None => format!("/lv {job} {level}"),
        };
        self.chat(ChatKind::Say, &line).await?;
        let until = self.frame() + JOB_WAIT_FRAMES;
        let answered = |b: &Bot| b.skills.job_changes.iter().skip(n0).any(|j| j.own);
        while !answered(self) && self.frame() < until {
            self.advance().await?;
        }
        if answered(self) {
            self.run_frames(JOB_SETTLE_FRAMES).await?;
        }
        let changed = self
            .skills
            .job_changes
            .iter()
            .skip(n0)
            .find(|j| j.own)
            .cloned();
        Ok(JobReport {
            requested: changed.as_ref().map_or(-1, |c| c.job),
            changed,
            order: self.inbox_names(),
            level: (level0, self.fight.vitals.level),
            skill_points: (sp0, self.skills.points),
            gp_after: self.fight.vitals.gp,
            table: self.skills.slots.clone(),
        })
    }
}
