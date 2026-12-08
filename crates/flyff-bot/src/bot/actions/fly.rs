//! Flight actions (Plan/60 §11.4 `take_off`, `fly_route`, `land`; §11.6 S-FLY-01; WP-TEST-22): wearing a ride takes the character off (the
//! server runs `RedoEquip`'s ride rule on its copy, `flyff_game::movement::flying`, and the bot's sim runs the same rule on
//! `DoEquipNtf`, [`WorldMirror::sync_ride`]); the flight itself is the local control core of `flyff-sim` (`control::fly`) driven by
//! [`SelfState::start_fly`] - the acceleration key and the mouse - and reported like the browser's `MoveReporter` does
//! (`PlayerMoveState` with the `fly` tail). A leg returns the position of every step so that a scenario can ask whether the flight
//! ever went through a wall.
//!
//! [`WorldMirror::sync_ride`]: crate::bot::mirror::WorldMirror::sync_ride
//! [`SelfState::start_fly`]: crate::bot::me::SelfState::start_fly

use crate::bot::flight::PARTS_RIDE;
use crate::bot::me::JobStatus;
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_sim::num::Vec3;
use std::time::Duration;

/// `RAY_STATIC`: the mask of a ray against the static objects of the world.
const RAY_STATIC: f32 = 2.0;

/// One leg of a flight.
#[derive(Clone, Debug, PartialEq)]
pub struct FlightLeg {
    /// Where the leg started.
    pub from: Vec3,
    /// Where it was meant to end.
    pub to: Vec3,
    /// The bot got within the tolerance of `to`.
    pub arrived: bool,
    /// The bot stopped flying during the leg (a dismount by the server's NOFLY rule, or by the script).
    pub dismounted: bool,
    /// Sim frames the leg took.
    pub frames: u64,
    /// `(sim frame, position)` after every step of the bot.
    pub track: Vec<(u64, Vec3)>,
    /// Steps whose segment from the previous position crossed a static object of the world (a flight through a wall).
    pub crossings: Vec<(u64, Vec3, Vec3)>,
    /// The highest ground clearance (`y - land height`) reached.
    pub max_clearance: f32,
}

impl FlightLeg {
    /// The flight went through no wall.
    pub fn clean(&self) -> bool {
        self.crossings.is_empty()
    }

    /// The horizontal distance from the end of the track to `to`.
    pub fn miss(&self) -> f32 {
        self.track.last().map_or(f32::MAX, |(_, p)| {
            ((p.x - self.to.x).powi(2) + (p.z - self.to.z).powi(2)).sqrt()
        })
    }
}

impl Bot {
    /// The own mover flies in the bot's sim.
    pub fn flying(&self) -> bool {
        self.world.flying(self.me.obj_id)
    }

    /// The `(attribute, fly allowed)` of the cell below `p`: the height attribute (`HATTR_*`, `-1` outside the world).
    pub fn height_attr(&self, p: Vec3) -> i32 {
        self.world.sim.height_attr(p.x, p.z)
    }

    /// Waits until the own mover flies in the bot's sim (the ride rule ran on the `DoEquipNtf`).
    pub async fn wait_flying(&mut self, within: Duration) -> Result<(), BotError> {
        self.step("wait_flying");
        self.wait_until(within, |b| b.flying()).await
    }

    /// Waits until the own mover stands on the ground again.
    pub async fn wait_landed(&mut self, within: Duration) -> Result<(), BotError> {
        self.step("wait_landed");
        self.wait_until(within, |b| !b.flying()).await
    }

    /// Wears the bag item `obj_id` (a ride): `DoEquipReq`; waits for the take-off.
    pub async fn take_off(&mut self, ride_obj: u32) -> Result<(), BotError> {
        self.step("take_off");
        self.equip(ride_obj).await?;
        self.wait_flying(Duration::from_secs(5)).await
    }

    /// Takes the ride off (`DoEquipReq` on the worn part); waits for the landing.
    pub async fn land(&mut self) -> Result<(), BotError> {
        self.step("land");
        self.hover();
        self.unequip(PARTS_RIDE).await?;
        self.wait_landed(Duration::from_secs(5)).await
    }

    /// Stops flying forward (the acceleration key off) and stands in the air.
    pub fn hover(&mut self) {
        self.me.stop(&mut self.world.sim);
    }

    /// Flies to `target` (the altitude of `target` is kept) with the acceleration key and the mouse and returns the leg. `tol` is the
    /// horizontal arrival tolerance in metres; `turbo` runs the turbo; `within` bounds the leg. A dismount ends the leg early
    /// (`dismounted`), it is not an error; so does a call the bot breaks for ([`Bot::invite_waiting`]: not `arrived`).
    pub async fn fly_to(
        &mut self,
        target: Vec3,
        tol: f32,
        turbo: bool,
        within: Duration,
    ) -> Result<FlightLeg, BotError> {
        self.step("fly_to");
        let from = self
            .pos()
            .ok_or_else(|| self.error(BotErrorKind::Protocol("fly_to: not in the world".into())))?;
        if !self.flying() {
            return Err(self.error(BotErrorKind::Protocol(
                "fly_to: the character does not fly".into(),
            )));
        }
        let start = self.frame();
        let deadline = start + (within.as_secs_f64() * 60.0).ceil() as u64;
        self.me.start_fly(target, tol.max(0.5), turbo, start);
        // the status of the previous leg must not end this one before the first frame ran
        self.last_job = JobStatus::Walking;
        let mut leg = FlightLeg {
            from,
            to: target,
            arrived: false,
            dismounted: false,
            frames: 0,
            track: Vec::new(),
            crossings: Vec::new(),
            max_clearance: 0.0,
        };
        let mut prev = from;
        loop {
            self.advance().await?;
            let Some(pos) = self.pos() else {
                return Err(self.error(BotErrorKind::Protocol(
                    "the avatar vanished during a flight".into(),
                )));
            };
            let frame = self.frame();
            leg.track.push((frame, pos));
            let clearance = pos.y - self.world.sim.land_height(pos.x, pos.z);
            if clearance > leg.max_clearance {
                leg.max_clearance = clearance;
            }
            if let Some(c) = self.segment_crosses_static(prev, pos) {
                leg.crossings.push((frame, prev, c));
            }
            prev = pos;
            if !self.flying() {
                leg.dismounted = true;
                break;
            }
            if self.last_job == JobStatus::Arrived {
                leg.arrived = true;
                break;
            }
            // an invitation, a command or a GM's summon ([`Bot::invite_waiting`]; session 49: a playerbot on a flight to its
            // ground heard nothing for the whole flight): the leg ends where it is
            if frame >= deadline || self.invite_waiting() {
                break;
            }
        }
        leg.frames = self.frame() - start;
        self.hover();
        Ok(leg)
    }

    /// The point where the segment `a -> b` meets a static object (`None`: it meets none).
    fn segment_crosses_static(&self, a: Vec3, b: Vec3) -> Option<Vec3> {
        let d = Vec3::new(b.x - a.x, b.y - a.y, b.z - a.z);
        let len = (d.x * d.x + d.y * d.y + d.z * d.z).sqrt();
        if len < 0.01 {
            return None;
        }
        let r = self.world.sim.ray_cast(&[
            a.x,
            a.y,
            a.z,
            d.x / len,
            d.y / len,
            d.z / len,
            len,
            RAY_STATIC,
        ]);
        (r[0] != 0.0).then(|| Vec3::new(r[1], r[2], r[3]))
    }

    /// Flies through `pts` in order (see [`Bot::fly_to`]); stops at the first dismount.
    pub async fn fly_route(
        &mut self,
        pts: &[Vec3],
        tol: f32,
        turbo: bool,
        per_leg: Duration,
    ) -> Result<Vec<FlightLeg>, BotError> {
        let mut legs = Vec::new();
        for p in pts {
            let leg = self.fly_to(*p, tol, turbo, per_leg).await?;
            let stop = leg.dismounted;
            legs.push(leg);
            if stop {
                break;
            }
        }
        Ok(legs)
    }
}
