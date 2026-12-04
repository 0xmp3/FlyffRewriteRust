//! Flight as the bot sees it (Plan/60 §11.6 S-FLY-01, Plan/18 §6, Plan/16 §15; WP-TEST-22): the ride notifications (`DoEquipNtf` of
//! the ride part, for every player in view), the fuel (`SetFuel`), the flight EXP (`SetFxp`, `SetFlightLevel`) and what the bot's own
//! sim did about them (the take-offs and landings of the ride rule, [`WorldMirror::sync_ride`]).
//!
//! [`WorldMirror::sync_ride`]: crate::bot::mirror::WorldMirror::sync_ride

use crate::bot::mirror::RideChange;
use flyff_proto::pb;

/// `PARTS_RIDE`.
pub const PARTS_RIDE: u32 = flyff_common::defs::neuz::PARTS_RIDE;
/// Records kept per list.
const CAP: usize = 2_000;

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

/// A `DoEquipNtf` of the ride part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RideEvent {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The server frame of the batch.
    pub server_frame: u64,
    /// The wearer.
    pub obj: u32,
    /// The ride item id.
    pub item: u32,
    /// `true`: put on, `false`: taken off.
    pub equip: bool,
    /// What the ride rule did to the bot's copy of the wearer.
    pub change: RideChange,
}

/// A `SetFuel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuelRecord {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// `m_nFuel`.
    pub fuel: i32,
    /// `m_tmAccFuel`.
    pub acc_fuel: u32,
}

/// The flight side of the bot.
#[derive(Clone, Debug, Default)]
pub struct FlightMirror {
    /// Every ride put on or taken off in view, in order.
    pub rides: Vec<RideEvent>,
    /// Every `SetFuel` of the own mover.
    pub fuel: Vec<FuelRecord>,
    /// `(seq, frame, fxp, flight_level)` of every `SetFxp`.
    pub fxp: Vec<(u64, u64, u32, u32)>,
    /// `(seq, frame, obj, flight_level)` of every `SetFlightLevel`.
    pub levels: Vec<(u64, u64, u32, u32)>,
    /// Take-offs the ride rule gave the bot's own copy.
    pub takeoffs: u32,
    /// Landings the ride rule gave the bot's own copy.
    pub landings: u32,
}

impl FlightMirror {
    /// A ride notification (`item` is the ride's item id).
    #[allow(clippy::too_many_arguments)]
    pub fn on_ride(
        &mut self,
        seq: u64,
        frame: u64,
        server_frame: u64,
        obj: u32,
        item: u32,
        equip: bool,
        change: RideChange,
        own: bool,
    ) {
        if own {
            match change {
                RideChange::TakeOff => self.takeoffs += 1,
                RideChange::Land => self.landings += 1,
                RideChange::None => {}
            }
        }
        push_capped(
            &mut self.rides,
            RideEvent {
                seq,
                frame,
                server_frame,
                obj,
                item,
                equip,
                change,
            },
        );
    }

    /// `SetFuel`.
    pub fn on_fuel(&mut self, m: &pb::SetFuel, seq: u64, frame: u64) {
        push_capped(
            &mut self.fuel,
            FuelRecord {
                seq,
                frame,
                fuel: m.fuel,
                acc_fuel: m.acc_fuel,
            },
        );
    }

    /// `SetFxp`.
    pub fn on_fxp(&mut self, m: &pb::SetFxp, seq: u64, frame: u64) {
        push_capped(&mut self.fxp, (seq, frame, m.fxp, m.flight_level));
    }

    /// `SetFlightLevel` of player `obj`.
    pub fn on_level(&mut self, obj: u32, m: &pb::SetFlightLevel, seq: u64, frame: u64) {
        push_capped(&mut self.levels, (seq, frame, obj, m.flight_level));
    }

    /// The ride events of wearer `obj`.
    pub fn rides_of(&self, obj: u32) -> impl Iterator<Item = &RideEvent> {
        self.rides.iter().filter(move |r| r.obj == obj)
    }

    /// The last fuel the server announced.
    pub fn last_fuel(&self) -> Option<FuelRecord> {
        self.fuel.last().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_own_changes_count_as_the_bots_takeoffs() {
        let mut f = FlightMirror::default();
        f.on_ride(1, 10, 40, 7, 5101, true, RideChange::TakeOff, true);
        f.on_ride(2, 11, 44, 8, 5101, true, RideChange::TakeOff, false);
        f.on_ride(3, 90, 400, 7, 5101, false, RideChange::Land, true);
        assert_eq!((f.takeoffs, f.landings), (1, 1));
        assert_eq!(f.rides_of(7).count(), 2);
        f.on_fuel(
            &pb::SetFuel {
                fuel: 12_000,
                acc_fuel: 3000,
            },
            4,
            100,
        );
        assert_eq!(f.last_fuel().map(|x| x.fuel), Some(12_000));
    }
}
