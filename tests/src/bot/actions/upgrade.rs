//! Upgrade actions (Plan/60 §11.4 `upgrade_refine`; Plan/19 §12.1; WP-TEST-19): the safe smelt of the repack as the auto-upgrade window plays it
//! (`web/src/features/upgrade/safeSmelt/`): one `SmeltSafetyReq{item, material, protection, scroll}` per try, answered by `SmeltSafetyNtf` (0 refused,
//! 1 success, 2 failed with the target kept, 3 at the maximum) and, on a success, `UpdateItem{UI_AO}` for the item. A try consumes one material and one
//! protection scroll unless it is refused. The server paces the requests (PL-076, `gameplay.upgrade_min_interval_ms`, 600 ms; an early one is answered
//! with 0 and costs nothing): the bot keeps 700 ms between two tries itself.
//!
//! The material decides the branch (Orichalcum: the general refine, +1 to +10, with the shipped odds 100 / 100 / 70 / 60 / 50 ... percent for
//! +1, +2, +3, +4 ...).

use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// `SmeltSafetyReq.smelt_scroll_obj_id` for "no smelting scroll" (kept verbatim).
pub const NO_SCROLL: u32 = 0xFFFF;
/// Frames between two tries (700 ms > the 600 ms of PL-076).
pub const UPGRADE_PAUSE_FRAMES: u64 = 42;
/// Frames a try waits for its answer (3 s).
pub const UPGRADE_WAIT_FRAMES: u64 = 180;
/// Frames the bot keeps running after the answer so that the `UpdateItem` has arrived.
pub const UPGRADE_SETTLE_FRAMES: u64 = 10;

/// What one try did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefineReport {
    /// `SmeltSafetyNtf.result` (`None`: no answer came).
    pub result: Option<u32>,
    /// The upgrade level of the target before and after.
    pub level: (i32, i32),
    /// The count of the material in the bag before and after.
    pub material: (i64, i64),
    /// The count of the protection scroll in the bag before and after.
    pub protection: (i64, i64),
    /// The `Text` lines (the legacy refusals) that came.
    pub lines: Vec<String>,
}

impl RefineReport {
    /// The try succeeded.
    pub fn success(&self) -> bool {
        self.result == Some(crate::bot::smelt::SUCCESS)
    }
    /// The try failed its roll (the target is kept).
    pub fn failed(&self) -> bool {
        self.result == Some(crate::bot::smelt::FAILED)
    }
}

/// What a run of tries did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefineRun {
    /// The tries, in order.
    pub tries: Vec<RefineReport>,
    /// The level the target reached.
    pub level: i32,
}

impl RefineRun {
    /// Tries that succeeded.
    pub fn successes(&self) -> usize {
        self.tries.iter().filter(|t| t.success()).count()
    }
    /// Tries that failed their roll.
    pub fn failures(&self) -> usize {
        self.tries.iter().filter(|t| t.failed()).count()
    }
}

impl Bot {
    /// The upgrade level (`+N`) of a bag or worn entry (`None`: no such item).
    pub fn upgrade_level(&self, obj_id: u32) -> Option<i32> {
        self.items.get(obj_id).map(|i| i.elem.ability_option)
    }

    /// `SmeltSafetyReq` for the entries `target`, `material` and `protection` (an optional smelting scroll entry): one try.
    pub async fn upgrade_refine(
        &mut self,
        target: u32,
        material: u32,
        protection: u32,
        scroll: Option<u32>,
    ) -> Result<RefineReport, BotError> {
        self.step("upgrade_refine");
        self.catch_up().await?;
        if let Some(last) = self.last_smelt {
            let due = last + UPGRADE_PAUSE_FRAMES;
            if self.frame() < due {
                self.run_frames(due - self.frame()).await?;
            }
        }
        let item_of = |b: &Bot, obj: u32| b.items.get(obj).map_or(0, |i| i.item_id());
        let (mat_id, prot_id) = (item_of(self, material), item_of(self, protection));
        let level0 = self.upgrade_level(target).unwrap_or(0);
        let (m0, p0) = (self.items.count_of(mat_id), self.items.count_of(prot_id));
        let seq0 = self.fight.stamp();
        self.last_smelt = Some(self.frame());
        self.send(pb::SmeltSafetyReq {
            item_obj_id: target,
            material_obj_id: material,
            protection_obj_id: protection,
            smelt_scroll_obj_id: scroll.unwrap_or(NO_SCROLL),
        });
        let n0 = self.smelt.results.len();
        let until = self.frame() + UPGRADE_WAIT_FRAMES;
        while self.smelt.results.len() == n0 && self.frame() < until {
            self.advance().await?;
        }
        let result = self.smelt.results.get(n0).map(|r| r.result);
        if result.is_some() {
            self.run_frames(UPGRADE_SETTLE_FRAMES).await?;
        }
        Ok(RefineReport {
            result,
            level: (level0, self.upgrade_level(target).unwrap_or(level0)),
            material: (m0, self.items.count_of(mat_id)),
            protection: (p0, self.items.count_of(prot_id)),
            lines: self
                .notices
                .since(seq0)
                .iter()
                .map(|n| n.text.clone())
                .collect(),
        })
    }

    /// Tries until the target (a bag entry) reaches `+level` or `max_tries` tries were made; the material and the protection scroll are found in the bag
    /// by their item ids before every try. A refused try (result 0) or a missing answer ends the run with an error: the scenario made a mistake.
    pub async fn upgrade_to(
        &mut self,
        target: u32,
        material_item: u32,
        protection_item: u32,
        level: i32,
        max_tries: usize,
    ) -> Result<RefineRun, BotError> {
        let mut tries = Vec::new();
        while self.upgrade_level(target).unwrap_or(0) < level && tries.len() < max_tries {
            let (Some(mat), Some(prot)) = (
                self.items.find(material_item).map(|i| i.obj_id()),
                self.items.find(protection_item).map(|i| i.obj_id()),
            ) else {
                return Err(self.error(BotErrorKind::Protocol(format!(
                    "no material {material_item} or protection {protection_item} left after {} tries",
                    tries.len()
                ))));
            };
            let r = self.upgrade_refine(target, mat, prot, None).await?;
            if !r.success() && !r.failed() {
                let msg = format!("a try was not answered with success or failure: {r:?}");
                return Err(self.error(BotErrorKind::Protocol(msg)));
            }
            tries.push(r);
        }
        Ok(RefineRun {
            level: self.upgrade_level(target).unwrap_or(0),
            tries,
        })
    }
}
