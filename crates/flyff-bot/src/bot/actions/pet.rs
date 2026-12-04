//! Pet actions (Plan/60 §11.4 "summon pet"; Plan/19 §13; WP-TEST-19): a system pet (`IK3_EGG`) is summoned by using its item (`DoUseItem`): the server
//! answers `Pet{PF_PET}` (the whole pet data) to the owner, `PetCall` to everybody near including the owner and, about once a second,
//! `PetState`. `PetReleaseReq` dismisses it (`PetReleaseNtf`). A system pet has no server mover (the clients build it from `PetCall`).

use crate::bot::pet::Call;
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// Frames a pet request waits for its answer (4 s).
pub const PET_WAIT_FRAMES: u64 = 240;

impl Bot {
    /// Uses the egg (a bag entry) and waits for the `PetCall` of the bot's own pet; returns the call. A timeout is an error (an egg that cannot be
    /// summoned answers a text instead: the caller reads the notices).
    pub async fn pet_summon(&mut self, egg: u32) -> Result<Call, BotError> {
        self.step("pet_summon");
        self.catch_up().await?;
        let n0 = self.pet.calls.len();
        let me = self.me.obj_id;
        self.send(pb::DoUseItem {
            data: crate::bot::actions::inventory::item_data(egg),
            target: 0xFFFF_FFFF,
            part: -1,
        });
        let until = self.frame() + PET_WAIT_FRAMES;
        let own_call = |b: &Bot| b.pet.calls.iter().skip(n0).find(|c| c.owner == me).cloned();
        while own_call(self).is_none() && self.frame() < until {
            self.advance().await?;
        }
        match own_call(self) {
            Some(c) => {
                // the rest of the answer (`Pet`, the first `PetState`)
                self.run_frames(12).await?;
                Ok(c)
            }
            None => Err(self.error(BotErrorKind::Timeout("PetCall of the own pet".into()))),
        }
    }

    /// `PetReleaseReq`: dismisses the summoned pet; `Ok(false)` when nothing was released.
    pub async fn pet_release(&mut self) -> Result<bool, BotError> {
        self.step("pet_release");
        self.catch_up().await?;
        let n0 = self.pet.releases.len();
        let me = self.me.obj_id;
        self.send(pb::PetReleaseReq {});
        let until = self.frame() + PET_WAIT_FRAMES / 2;
        let released = |b: &Bot| b.pet.releases.iter().skip(n0).any(|(_, o)| *o == me);
        while !released(self) && self.frame() < until {
            self.advance().await?;
        }
        Ok(released(self))
    }
}
