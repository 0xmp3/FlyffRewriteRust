//! Ctrl actions (Plan/60 §11.4 ctrl open; WP-TEST-19): opening a ctrl (a chest, a gate, a teleporter) the way the browser does,
//! by walking up to it and sending `SetDestObjReq` for it; the arrival is the open (`CtrlArrival`, Plan/15 §14: the level, key,
//! class and gender checks, then `SetActionPlay`, the item drops, `UA_TELEPORT`). The effects are read from the messages the
//! open caused: `CommonPlace` (the animation), a `Replace` (the teleport), the texts.

use crate::bot::actions::combat::dist;
use crate::bot::mirror::EntityKind;
use crate::bot::{Bot, BotError, BotErrorKind, WalkMode};
use flyff_sim::num::Vec3;

/// A ctrl in view.
#[derive(Clone, Debug, PartialEq)]
pub struct CtrlView {
    /// The object id.
    pub id: u32,
    /// The ctrl prop id (`CI_*`).
    pub prop: u32,
    /// Where it stands.
    pub pos: Vec3,
    /// Metres from the bot (horizontal).
    pub dist: f32,
}

/// What opening a ctrl did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CtrlOpenReport {
    /// `CommonPlace` messages that arrived.
    pub common_place: u64,
    /// `Replace` messages that arrived (the ctrl teleported the bot to another world).
    pub replaced: u64,
    /// The `DefinedText` ids that arrived.
    pub texts: Vec<i32>,
    /// Anything happened.
    pub answered: bool,
}

/// Frames the open waits for its effects (4 s).
const CTRL_WAIT_FRAMES: u64 = 240;

impl Bot {
    /// The ctrls in view, nearest first.
    pub fn ctrls_in_view(&self) -> Vec<CtrlView> {
        let me = self.pos().unwrap_or(Vec3::ZERO);
        let mut v: Vec<CtrlView> = self
            .world
            .entities
            .values()
            .filter(|e| e.kind == EntityKind::Ctrl)
            .map(|e| CtrlView {
                id: e.id,
                prop: e.prop,
                pos: e.spawn_pos,
                dist: dist(me, e.spawn_pos),
            })
            .collect();
        v.sort_by(|a, b| a.dist.total_cmp(&b.dist).then(a.id.cmp(&b.id)));
        v
    }

    /// `ctrl_open`: walks to within `reach` metres of the ctrl (when it is farther), then sends `SetDestObjReq` for it and waits for
    /// the effects.
    pub async fn ctrl_open(&mut self, ctrl: u32, reach: f32) -> Result<CtrlOpenReport, BotError> {
        self.step("ctrl_open");
        let Some(c) = self
            .world
            .entities
            .get(&ctrl)
            .filter(|e| e.kind == EntityKind::Ctrl)
            .map(|e| e.spawn_pos)
        else {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the ctrl {ctrl} is not in view"
            ))));
        };
        let me = self.pos().unwrap_or(Vec3::ZERO);
        if dist(me, c) > reach {
            let to = Vec3::new(c.x, me.y, c.z);
            self.walk_to(to, WalkMode::Click, reach.max(0.8)).await?;
        }
        let place0 = self.tally.server.get("CommonPlace").copied().unwrap_or(0);
        let replace0 = self.tally.server.get("Replace").copied().unwrap_or(0);
        let seq0 = self.fight.seq();
        self.request_dest_obj(ctrl, 0.5);
        let until = self.frame() + CTRL_WAIT_FRAMES;
        let happened = |b: &Bot| {
            b.tally.server.get("CommonPlace").copied().unwrap_or(0) > place0
                || b.tally.server.get("Replace").copied().unwrap_or(0) > replace0
                || b.fight.texts.iter().any(|(s, _)| *s > seq0)
        };
        while !happened(self) && self.frame() < until {
            self.advance().await?;
        }
        let answered = happened(self);
        if answered {
            self.run_frames(12).await?;
        }
        Ok(CtrlOpenReport {
            common_place: self.tally.server.get("CommonPlace").copied().unwrap_or(0) - place0,
            replaced: self.tally.server.get("Replace").copied().unwrap_or(0) - replace0,
            texts: self
                .fight
                .texts
                .iter()
                .filter(|(s, _)| *s > seq0)
                .map(|(_, t)| *t)
                .collect(),
            answered,
        })
    }
}
