//! The bot's pet (Plan/19 §13, `proto/flyff/v1/pet.proto`; WP-TEST-19 "summon pet"): what the pet messages said about the pet the bot summoned,
//! as the browser's pet feature keeps it (`web/src/features/pets/store.ts`). A system pet has no server mover (the clients build it from
//! `PetCall`); the owner hears `Pet` (the whole pet data, flag 0 on the first summon) and, about once a second, `PetState`.
//!
//! | message (header) | effect |
//! |---|---|
//! | `PetCall` (the owner, near including self) | a pet was summoned; for the bot's own header it becomes [`PetMirror::summoned`] |
//! | `PetReleaseNtf` (the owner) | the pet was dismissed; the bot's own clears [`PetMirror::summoned`] |
//! | `Pet{pet, flag}` (self) | the whole pet data: [`PetMirror::data`] |
//! | `PetState` / `PetSetExp` (self) | life, energy and experience of the summoned pet |
//! | `PetLevelup` (the owner, near without self) / `SetPetName` | the pet of another player changed |

use flyff_proto::pb;

/// A `PetCall`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The owner's object id (the header).
    pub owner: u32,
    /// The pet item (the owner's inventory object id).
    pub item_obj_id: u32,
    /// The pet's mover (model) index.
    pub mover_index: u32,
    /// PL_EGG 0 .. PL_S 5.
    pub level: u32,
    /// The pet name.
    pub name: String,
}

/// A `Pet` message.
#[derive(Clone, Debug, PartialEq)]
pub struct PetData {
    /// Global sequence number.
    pub seq: u64,
    /// PF_PET 0 (first summon), PF_PET_LEVEL_UP 1, PF_PET_LEVEL_DOWN 2, PF_PET_GET_AVAIL 3.
    pub flag: u32,
    /// The pet.
    pub pet: pb::PetData,
}

/// A `PetState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// Global sequence number.
    pub seq: u64,
    /// The pet item.
    pub item_obj_id: u32,
    /// Lives left.
    pub life: u32,
    /// Energy.
    pub energy: u32,
    /// Experience.
    pub exp: u32,
}

/// The pet messages of one bot.
#[derive(Clone, Debug, Default)]
pub struct PetMirror {
    /// Every `PetCall` seen (the bot's own and the pets of the players in view).
    pub calls: Vec<Call>,
    /// `(sequence number, owner)` of every `PetReleaseNtf`.
    pub releases: Vec<(u64, u32)>,
    /// The `Pet` messages, oldest first.
    pub data: Vec<PetData>,
    /// The latest `PetState`.
    pub state: Option<State>,
    /// The latest `PetSetExp`.
    pub exp: Option<u32>,
    /// `(sequence number, owner, pet id)` of every `PetLevelup`.
    pub levelups: Vec<(u64, u32, u32)>,
    /// The pet the bot has out now.
    pub summoned: Option<Call>,
    /// `PetState` messages received.
    pub states: u64,
}

impl PetMirror {
    /// `PetCall` of `owner`; `me` is the bot's object id.
    pub fn on_call(&mut self, me: u32, owner: u32, m: &pb::PetCall, seq: u64, frame: u64) {
        let call = Call {
            seq,
            frame,
            owner,
            item_obj_id: m.item_obj_id,
            mover_index: m.mover_index,
            level: m.level,
            name: m.name.clone(),
        };
        if owner == me {
            self.summoned = Some(call.clone());
        }
        if self.calls.len() >= 256 {
            self.calls.remove(0);
        }
        self.calls.push(call);
    }

    /// `PetReleaseNtf` of `owner`.
    pub fn on_release(&mut self, me: u32, owner: u32, seq: u64) {
        if owner == me {
            self.summoned = None;
            self.state = None;
        }
        self.releases.push((seq, owner));
    }

    /// `Pet`.
    pub fn on_pet(&mut self, m: &pb::Pet, seq: u64) {
        self.data.push(PetData {
            seq,
            flag: m.flag,
            pet: m.pet.clone().unwrap_or_default(),
        });
    }

    /// `PetState`.
    pub fn on_state(&mut self, m: &pb::PetState, seq: u64) {
        self.states += 1;
        self.state = Some(State {
            seq,
            item_obj_id: m.item_obj_id,
            life: m.life,
            energy: m.energy,
            exp: m.exp,
        });
    }

    /// `PetSetExp`.
    pub fn on_set_exp(&mut self, m: &pb::PetSetExp) {
        self.exp = Some(m.exp);
    }

    /// `PetLevelup` of `owner`.
    pub fn on_levelup(&mut self, owner: u32, m: &pb::PetLevelup, seq: u64) {
        self.levelups.push((seq, owner, m.pet_id));
    }

    /// The calls of `owner`.
    pub fn calls_of(&self, owner: u32) -> Vec<&Call> {
        self.calls.iter().filter(|c| c.owner == owner).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 4;

    fn call(item: u32) -> pb::PetCall {
        pb::PetCall {
            item_obj_id: item,
            mover_index: 52,
            level: 0,
            name: String::new(),
        }
    }

    #[test]
    fn the_own_call_becomes_the_summoned_pet_and_the_release_takes_it_away() {
        let mut p = PetMirror::default();
        p.on_call(ME, ME, &call(11), 1, 10);
        assert_eq!(p.summoned.as_ref().map(|c| c.item_obj_id), Some(11));
        p.on_state(
            &pb::PetState {
                item_obj_id: 11,
                life: 3,
                energy: 20,
                exp: 0,
            },
            2,
        );
        assert_eq!(p.state.map(|s| (s.life, s.energy)), Some((3, 20)));
        p.on_release(ME, ME, 3);
        assert!(p.summoned.is_none() && p.state.is_none());
        assert_eq!(p.releases, [(3, ME)]);
    }

    #[test]
    fn the_pets_of_other_players_are_recorded_but_are_not_the_bots_pet() {
        let mut p = PetMirror::default();
        p.on_call(ME, 77, &call(5), 1, 10);
        assert!(p.summoned.is_none());
        assert_eq!(p.calls_of(77).len(), 1);
        assert!(p.calls_of(ME).is_empty());
        p.on_release(ME, 77, 2);
        p.on_levelup(
            77,
            &pb::PetLevelup {
                pet_id: 0x0001_0034,
            },
            3,
        );
        assert_eq!(p.levelups, [(3, 77, 0x0001_0034)]);
        assert!(p.summoned.is_none());
    }

    #[test]
    fn the_pet_data_and_the_experience_are_kept() {
        let mut p = PetMirror::default();
        p.on_pet(
            &pb::Pet {
                pet: Some(pb::PetData {
                    kind: 2,
                    level: 1,
                    ..Default::default()
                }),
                flag: 0,
            },
            5,
        );
        p.on_set_exp(&pb::PetSetExp { exp: 120 });
        assert_eq!(p.data.len(), 1);
        assert_eq!((p.data[0].flag, p.data[0].pet.kind), (0, 2));
        assert_eq!(p.exp, Some(120));
    }
}
