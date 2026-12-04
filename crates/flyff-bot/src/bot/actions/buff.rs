//! Buff actions (Plan/60 §11.4 buff apply / expiry check; WP-TEST-19): asking an NPC for its buffs (`NpcBuff`, Plan/20 §8.5, Plan/17
//! §7.11) and waiting for a buff to run out. The bot's [`BuffMirror`] has the list; the actions add the timing: a buff announced
//! with `total_ms` must be removed `total_ms` of game time after the `SetSkillState` that added it (the game clock is the tick
//! count: 15 ticks per second, `Tick(n).game_ms()`), which `check_expiry` compares to the server frames the two messages carried.
//!
//! [`BuffMirror`]: crate::bot::buffs::BuffMirror

use crate::bot::buffs::BuffEntry;
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;
use std::time::Duration;

/// Frames an `NpcBuff` waits for the first sign of an answer.
pub const BUFF_WAIT_FRAMES: u64 = 180;
/// Frames the bot keeps running after the first sign so that the rest of the buffs have arrived.
pub const BUFF_SETTLE_FRAMES: u64 = 16;
/// Server frames per game tick (`FRAMES_PER_TICK`).
const FRAMES_PER_TICK: u64 = 4;

/// What an `NpcBuff` request did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuffReport {
    /// Any answer came (a buff or a text).
    pub answered: bool,
    /// The buffs the answer added or refreshed, in message order.
    pub applied: Vec<BuffEntry>,
    /// The `DefinedText` ids of the answer (`TID_GAME_NPCBUFF_*`).
    pub texts: Vec<i32>,
}

/// The expiry arithmetic of one buff: how long it lived in game time against what the server announced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expiry {
    /// `BUFF_*`.
    pub kind: u32,
    /// The skill or item id.
    pub id: u32,
    /// The announced duration.
    pub total_ms: u32,
    /// Server ticks from the add to the removal.
    pub lived_ticks: u64,
    /// The game milliseconds of those ticks (`Tick(n).game_ms()` differences are within one tick of `ticks * 1000 / 15`).
    pub lived_ms: u64,
}

impl Expiry {
    /// The announced end in server ticks (`total_ms` at 15 ticks a second).
    pub fn due_ticks(&self) -> u64 {
        u64::from(self.total_ms) * 15 / 1000
    }

    /// The removal came at the next buff pass after the announced end: the buff engine looks at a mover once per `period` ticks
    /// (`PERIOD` = 16 in `flyff_game::buff::tick`, the phase is the mover's object id), so a buff goes at most `period` ticks late and
    /// never early (a tick of slack for the frame the add was stamped with).
    pub fn within_pass(&self, period: u64) -> bool {
        let due = self.due_ticks();
        self.lived_ticks + 1 >= due && self.lived_ticks <= due + period
    }

    /// The removal came within `slack_ticks` ticks of the announced end.
    pub fn on_time(&self, slack_ticks: u64) -> bool {
        let due = u64::from(self.total_ms) * 15 / 1000;
        self.lived_ticks + slack_ticks >= due && self.lived_ticks <= due + slack_ticks
    }
}

impl Bot {
    /// `NpcBuff{character_key}`: asks for the buffs of the NPC (VR-012: an `MMI_NPC_BUFF` NPC must be within range). The server
    /// answers with a `SetSkillState` per buff (and `DoApplyUseSkill` for the effect), or with `TID_GAME_NPCBUFF_*`; a request out
    /// of range is dropped silently (`answered == false`).
    pub async fn npc_buff(&mut self, character_key: &str) -> Result<BuffReport, BotError> {
        self.step("npc_buff");
        let sets0 = self.buffs.sets;
        let events0 = self.buffs.events.len();
        let seq0 = self.fight.seq();
        self.send(pb::NpcBuff {
            character_key: character_key.to_owned(),
        });
        let until = self.frame() + BUFF_WAIT_FRAMES;
        let answered =
            |b: &Bot| b.buffs.sets > sets0 || b.fight.texts.iter().any(|(s, _)| *s > seq0);
        while !answered(self) && self.frame() < until {
            self.advance().await?;
        }
        let answer = answered(self);
        if answer {
            self.run_frames(BUFF_SETTLE_FRAMES).await?;
        }
        let events = self.buffs.events.len();
        let applied = self
            .buffs
            .events
            .iter()
            .skip(events0.min(events))
            .filter_map(|e| match &e.kind {
                crate::bot::buffs::BuffEventKind::Set(b) => Some(b.clone()),
                _ => None,
            })
            .collect();
        let texts = self
            .fight
            .texts
            .iter()
            .filter(|(s, _)| *s > seq0)
            .map(|(_, t)| *t)
            .collect();
        Ok(BuffReport {
            answered: answer,
            applied,
            texts,
        })
    }

    /// Waits until the own buff `(kind, id)` is gone (`RemoveSkillInfluence`) and returns how long it lived. A buff that was added
    /// and removed already (several buffs end in the same tick) is answered at once from the log.
    pub async fn wait_buff_removed(
        &mut self,
        kind: u32,
        id: u32,
        within: Duration,
    ) -> Result<Expiry, BotError> {
        self.step("wait_buff_removed");
        if self.buffs.lifetime(kind, id).is_none() {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the bot never saw the buff {kind}/{id} added"
            ))));
        }
        self.wait_until(within, |b| {
            b.buffs.lifetime(kind, id).is_some_and(|l| l.1.is_some())
        })
        .await?;
        let (set, gone) = self
            .buffs
            .lifetime(kind, id)
            .ok_or_else(|| self.error(BotErrorKind::Protocol("the buff vanished".to_owned())))?;
        let removed = gone.unwrap_or(set.server_frame);
        let lived_ticks = removed.saturating_sub(set.server_frame) / FRAMES_PER_TICK;
        Ok(Expiry {
            kind,
            id,
            total_ms: set.total_ms,
            lived_ticks,
            lived_ms: lived_ticks * 1000 / 15,
        })
    }

    /// Fast-forwards the server (lockstep) to `margin_ticks` before the end of the own buff `(kind, id)`: the buff's announced
    /// duration minus what has passed since its add. Returns the ticks skipped (0 when the end is nearer than the margin).
    pub fn skip_to_expiry(
        &mut self,
        kind: u32,
        id: u32,
        margin_ticks: u64,
    ) -> Result<u64, BotError> {
        let Some((set, _)) = self.buffs.lifetime(kind, id) else {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the bot never saw the buff {kind}/{id} added"
            ))));
        };
        let due = u64::from(set.total_ms) * 15 / 1000;
        let passed = self.last_batch_frame.saturating_sub(set.server_frame) / FRAMES_PER_TICK;
        let n = due.saturating_sub(passed).saturating_sub(margin_ticks);
        if n > 0 {
            self.skip_ticks(u32::try_from(n).unwrap_or(u32::MAX))?;
        }
        Ok(n)
    }
}
