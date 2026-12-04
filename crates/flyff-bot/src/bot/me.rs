//! The own character of the bot (Plan/60 §11.1 `me.rs`, §11.2 item 4; WP-TEST-09): the local control core of
//! `flyff-sim` (31 §15.2) decides state and flags, [`SelfState`] only (a) turns what the sim reports into the
//! client's movement messages exactly like the browser's `MoveReporter` (`web/src/game/moveReporter.ts`, 31 §15.3) and
//! (b) plays the part of the player's hands: it latches the input of the walk it was told to do. There is no
//! bot-specific movement logic: a key walk holds `UP` and turns the character with the sim's `LOCAL_FACE`, a click
//! walk is one `LOCAL_DEST_POS`, a follow is one `LOCAL_CMD` on the target.

use flyff_common::ObjId;
use flyff_proto::pb;
use flyff_sim::client::ClientSim;
use flyff_sim::client::commands::Cmd;
use flyff_sim::control::{LocalOp, LocalReport};
use flyff_sim::num::{self, Vec3};
use flyff_sim::wire::{input, report};

/// `0xFFFFFFFF`: the destination slot of the report holds a position, not an object.
const NO_OBJECT: u32 = 0xFFFF_FFFF;
const STATE_BITS: u32 =
    report::CORR | report::BEHAVIOR | report::MOVED | report::ANGLE | report::PERIODIC;
const DEST_BITS: u32 = report::DEST_POS | report::DEST_OBJ | report::KEPT_DEST;
/// `OBJSTAF_FLY`.
const OBJSTAF_FLY: u32 = 0x08;
/// `OBJSTAF_ACC` (the flight acceleration is on).
const OBJSTAF_ACC: u32 = 0x10;
/// `OBJSTAF_TURBO`.
const OBJSTAF_TURBO: u32 = 0x20;
/// The most pixels of mouse movement per frame the flight driver steers with (1 px = half a degree of yaw).
const MAX_STEER_PX: i32 = 8;
/// The pitch the flight driver climbs or dives at most (degrees; negative = nose up).
const MAX_PITCH: f32 = 25.0;

/// How the bot walks (Plan/60 §11.4 `WalkMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkMode {
    /// Hold forward and turn the character towards the target (WASD + camera).
    Keys,
    /// Click the ground: one destination, the sim steers.
    Click,
    /// [`WalkMode::Keys`] that jumps when the walk stalls (no progress for [`JUMP_STALL_FRAMES`]) while facing the target, at
    /// most every [`JUMP_EVERY_FRAMES`]: a player hopping over a low rail (the playerbots at the fence of Flaris, the user,
    /// 2026-12-05). On open ground it is a plain key walk: a jump costs the run its speed.
    Jump,
}

/// The frames between two jumps of [`WalkMode::Jump`] (a jump lasts about this long).
pub const JUMP_EVERY_FRAMES: u64 = 45;
/// A [`WalkMode::Jump`] walk jumps after this many frames without 0.3 m of progress.
pub const JUMP_STALL_FRAMES: u64 = 20;

/// The highest reason of the report bits: CORR > BEHAVIOR > MOVED > ANGLE > PERIODIC (31 §15.3).
pub fn reason_of(bits: u32) -> pb::MoveReason {
    if bits & report::CORR != 0 {
        pb::MoveReason::Corr
    } else if bits & report::BEHAVIOR != 0 {
        pb::MoveReason::Behavior
    } else if bits & report::MOVED != 0 {
        pb::MoveReason::Moved
    } else if bits & report::ANGLE != 0 {
        pb::MoveReason::Angle
    } else {
        pb::MoveReason::Periodic
    }
}

/// Counters of the reporter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReportStats {
    /// `PlayerMoveState` messages produced.
    pub states: u64,
    /// `DestPosReq` messages produced.
    pub dest_pos: u64,
    /// `SetDestObjReq` messages produced.
    pub dest_obj: u64,
}

/// One walk in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Keys {
        target: Vec3,
        tol: f32,
        aimed_at: u64,
        /// [`WalkMode::Jump`]: the frame of the last jump (`None`: a plain key walk).
        jumped_at: Option<u64>,
        /// Where and when the walk last made 0.3 m of progress.
        moved: (Vec3, u64),
    },
    Click {
        target: Vec3,
        tol: f32,
        /// The frame of the last click (`None`: not clicked yet).
        clicked_at: Option<u64>,
    },
    Follow {
        target: u32,
        range: f32,
        issued_at: Option<u64>,
    },
    /// A flight: the acceleration key, mouse steering towards `target` (WP-TEST-22, S-FLY-01).
    Fly {
        target: Vec3,
        tol: f32,
        turbo: bool,
        last_toggle: u64,
    },
}

/// How a walk ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    /// The horizontal distance to the target when the walk ended (meters).
    pub distance: f32,
    /// The position when it ended.
    pub pos: Vec3,
    /// Sim frames the walk took.
    pub frames: u64,
}

/// What the driver says after a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JobStatus {
    /// No walk in progress.
    Idle,
    /// Still walking.
    Walking,
    /// The target is reached (within the tolerance).
    Arrived,
}

fn horizontal(a: Vec3, b: Vec3) -> f32 {
    ((a.x - b.x).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

/// The own character's reporter and hands.
#[derive(Clone, Debug, Default)]
pub struct SelfState {
    /// The own object id (0 before `SpawnSelf`).
    pub obj_id: u32,
    /// The character id.
    pub id_player: u32,
    /// The character name.
    pub name: String,
    seq: u32,
    behavior_armed: bool,
    last_obj: Option<(u32, u32)>,
    /// Counters.
    pub stats: ReportStats,
    job: Option<Job>,
    job_started: u64,
    /// The last `PlayerMoveState`s produced (a bounded tail, for tests and failure dumps).
    pub emitted: Vec<pb::PlayerMoveState>,
}

/// States kept in [`SelfState::emitted`].
const EMITTED_CAP: usize = 2048;

impl SelfState {
    /// A state without an avatar.
    pub fn new() -> SelfState {
        SelfState::default()
    }

    /// The own mover was spawned: the next report sends one `BEHAVIOR` state even without a bit (`SET_ACTIVE`,
    /// ref/09a 6.1).
    pub fn on_spawned(&mut self, id: u32, id_player: u32, name: &str) {
        self.obj_id = id;
        self.id_player = id_player;
        self.name = name.to_owned();
        self.seq = 0;
        self.behavior_armed = true;
        self.last_obj = None;
        self.job = None;
    }

    /// The avatar is gone (leave, world change before the new spawn).
    pub fn on_gone(&mut self) {
        self.obj_id = 0;
        self.job = None;
        self.behavior_armed = false;
        self.last_obj = None;
    }

    /// The position of the own mover in `sim`.
    pub fn pos(&self, sim: &ClientSim) -> Option<Vec3> {
        sim.mover(ObjId(self.obj_id)).map(|m| m.sim.pos)
    }

    // ---- the reporter ------------------------------------------------------------------------------------------

    /// Turns the report of the last `step` call into messages (call it after every `step` that ran at least one
    /// frame): one `PlayerMoveState` for any state bit, then the destination.
    pub fn after_step(&mut self, r: &LocalReport, skew: u32) -> Vec<pb::client_envelope::Msg> {
        if self.obj_id == 0 {
            return Vec::new();
        }
        let bits = r.bits;
        let forced = self.behavior_armed;
        if bits == 0 && !forced {
            return Vec::new();
        }
        let mut out = Vec::new();
        let state_bits = bits & STATE_BITS;
        if state_bits != 0 || forced {
            self.behavior_armed = false;
            let reason = if state_bits == 0 {
                pb::MoveReason::Behavior
            } else {
                reason_of(state_bits)
            };
            out.push(self.state_msg(r, reason, skew).into());
        }
        // a CORR clears the destination on the server: a destination object may be sent again
        if bits & report::CORR != 0 {
            self.last_obj = None;
        }
        if bits & DEST_BITS != 0 {
            self.dest_msgs(r, bits, skew, &mut out);
        }
        out
    }

    fn state_msg(
        &mut self,
        r: &LocalReport,
        reason: pb::MoveReason,
        skew: u32,
    ) -> pb::PlayerMoveState {
        let fly = r.state_flags & OBJSTAF_FLY != 0;
        self.seq += 1;
        let m = pb::PlayerMoveState {
            reason: reason as i32,
            pos: Some(pb::Vec3 {
                x: r.pos.x,
                y: r.pos.y,
                z: r.pos.z,
            }),
            delta: Some(pb::Vec3 {
                x: r.delta.x,
                y: r.delta.y,
                z: r.delta.z,
            }),
            angle: r.angle,
            state: r.state,
            state_flags: r.state_flags,
            motion: r.motion,
            motion_ex: r.motion_ex,
            r#loop: r.loop_,
            motion_option: r.motion_option,
            motion_frame: r.motion_frame,
            client_frame: (r.client_frame as u32).wrapping_add(skew),
            fly: fly.then_some(pb::FlyState {
                angle_x: r.angle_x,
                acc_power: r.acc_power,
                turn_angle: r.turn_angle,
            }),
            seq: self.seq,
        };
        self.stats.states += 1;
        if self.emitted.len() >= EMITTED_CAP {
            self.emitted.drain(..EMITTED_CAP / 2);
        }
        self.emitted.push(m);
        m
    }

    fn stamp(r: &LocalReport, skew: u32) -> pb::ClientStamp {
        pb::ClientStamp {
            client_frame: (r.client_frame as u32).wrapping_add(skew),
            pos: Some(pb::Vec3 {
                x: r.pos.x,
                y: r.pos.y,
                z: r.pos.z,
            }),
            angle: r.angle,
            state: r.state,
            state_flags: r.state_flags,
        }
    }

    fn dest_msgs(
        &mut self,
        r: &LocalReport,
        bits: u32,
        skew: u32,
        out: &mut Vec<pb::client_envelope::Msg>,
    ) {
        if r.dest_obj.0 != NO_OBJECT && bits & (report::DEST_OBJ | report::KEPT_DEST) != 0 {
            let key = (r.dest_obj.0, r.dest_range.to_bits());
            if self.last_obj == Some(key) {
                return; // __TRAFIC_1222: an identical consecutive target is not resent
            }
            self.last_obj = Some(key);
            out.push(
                pb::SetDestObjReq {
                    target_obj_id: r.dest_obj.0,
                    range: r.dest_range,
                    start: Some(Self::stamp(r, skew)),
                }
                .into(),
            );
            self.stats.dest_obj += 1;
            return;
        }
        if bits & (report::DEST_POS | report::KEPT_DEST) == 0 {
            return;
        }
        self.last_obj = None; // a position destination replaces the followed object
        out.push(
            pb::DestPosReq {
                pos: Some(pb::Vec3 {
                    x: r.dest_pos.x,
                    y: r.dest_pos.y,
                    z: r.dest_pos.z,
                }),
                forward: r.dest_forward,
                start: Some(Self::stamp(r, skew)),
            }
            .into(),
        );
        self.stats.dest_pos += 1;
    }

    // ---- the hands ----------------------------------------------------------------------------------------------

    /// `true` while a walk is in progress.
    pub fn walking(&self) -> bool {
        self.job.is_some()
    }

    /// Starts a walk to `target` (the previous one is replaced).
    pub fn start_walk(&mut self, mode: WalkMode, target: Vec3, tol: f32, frame: u64) {
        self.job_started = frame;
        self.job = Some(match mode {
            WalkMode::Keys => Job::Keys {
                target,
                tol,
                aimed_at: 0,
                jumped_at: None,
                moved: (Vec3::ZERO, frame),
            },
            WalkMode::Jump => Job::Keys {
                target,
                tol,
                aimed_at: 0,
                jumped_at: Some(0),
                moved: (Vec3::ZERO, frame),
            },
            WalkMode::Click => Job::Click {
                target,
                tol,
                clicked_at: None,
            },
        });
    }

    /// Starts following object `target` (stop distance `range`).
    pub fn start_follow(&mut self, target: u32, range: f32, frame: u64) {
        self.job_started = frame;
        self.job = Some(Job::Follow {
            target,
            range,
            issued_at: None,
        });
    }

    /// Starts a flight to `target` (acceleration on, steering with the mouse; the altitude of `target` is kept). `turbo` switches the
    /// turbo on with the acceleration.
    pub fn start_fly(&mut self, target: Vec3, tol: f32, turbo: bool, frame: u64) {
        self.job_started = frame;
        self.job = Some(Job::Fly {
            target,
            tol,
            turbo,
            last_toggle: 0,
        });
    }

    /// Ends the walk in progress and releases the keys.
    pub fn stop(&mut self, sim: &mut ClientSim) {
        if self.job.take().is_some() {
            sim.local_input(&[input::NEXT_SKILL_NONE as i32]);
            sim.submit_local(LocalOp::Clear(flyff_sim::wire::CLEAR_DEST));
        }
    }

    /// The input of the next frame (call it before every `sim.step`).
    pub fn drive(&mut self, sim: &mut ClientSim, frame: u64) -> JobStatus {
        let Some(job) = self.job else {
            return JobStatus::Idle;
        };
        let Some(pos) = self.pos(sim) else {
            return JobStatus::Idle;
        };
        match job {
            Job::Fly {
                target,
                tol,
                turbo,
                last_toggle,
            } => {
                let Some(m) = sim.mover(ObjId(self.obj_id)) else {
                    return JobStatus::Idle;
                };
                let (yaw, pitch) = (m.sim.angle, m.sim.angle_x);
                let flags = m.sim.act.flags;
                if !flags.fly() {
                    // dismounted (by the server's NOFLY rule or by the script): the flight is over
                    self.job = None;
                    sim.local_input(&[input::NEXT_SKILL_NONE as i32]);
                    return JobStatus::Idle;
                }
                let acc = flags.0 & OBJSTAF_ACC != 0;
                let is_turbo = flags.0 & OBJSTAF_TURBO != 0;
                let mut buttons = input::NEXT_SKILL_NONE;
                let d = horizontal(pos, target);
                if d <= tol {
                    if acc {
                        buttons |= input::ACC_TOGGLE;
                    }
                    sim.local_input(&[buttons as i32]);
                    self.job = Some(Job::Fly {
                        target,
                        tol,
                        turbo,
                        last_toggle,
                    });
                    return JobStatus::Arrived;
                }
                let mut toggled = last_toggle;
                if !acc && frame >= last_toggle + 12 {
                    buttons |= input::ACC_TOGGLE;
                    toggled = frame;
                }
                if turbo != is_turbo && acc && frame >= last_toggle + 12 {
                    buttons |= input::TURBO_TOGGLE;
                    toggled = frame;
                }
                // the mouse steers the yaw directly (`angle -= dx / 2`) and the pitch (`angle_x += dy / 4`)
                let want = num::get_degree(target, pos);
                let diff = (want - yaw + 540.0) % 360.0 - 180.0;
                let dx = ((-2.0 * diff) as i32).clamp(-MAX_STEER_PX, MAX_STEER_PX);
                let climb = (target.y - pos.y) * 0.8;
                let want_pitch = (-climb).clamp(-MAX_PITCH, MAX_PITCH);
                let dy = (((want_pitch - pitch) * 4.0) as i32).clamp(-16, 16);
                sim.local_input(&[buttons as i32, dx, dy]);
                self.job = Some(Job::Fly {
                    target,
                    tol,
                    turbo,
                    last_toggle: toggled,
                });
                JobStatus::Walking
            }
            Job::Keys {
                target,
                tol,
                aimed_at,
                jumped_at,
                moved,
            } => {
                if horizontal(pos, target) <= tol {
                    sim.local_input(&[input::NEXT_SKILL_NONE as i32]);
                    return JobStatus::Arrived;
                }
                let yaw = sim.mover(ObjId(self.obj_id)).map_or(0.0, |m| m.sim.angle);
                let want = num::get_degree(target, pos);
                let diff = ((want - yaw + 540.0) % 360.0 - 180.0).abs();
                let mut aimed = aimed_at;
                // the camera turns the character; re-aim when it drifts by 2 degrees, at most every 6 frames
                if diff > 2.0 && frame >= aimed_at + 6 {
                    sim.submit_local(LocalOp::Face(want));
                    aimed = frame;
                }
                // a jump only when facing the target (it carries the character the way it faces)
                let moved = if horizontal(pos, moved.0) > 0.3 {
                    (pos, frame)
                } else {
                    moved
                };
                let jump = jumped_at.is_some_and(|j| {
                    diff < 10.0
                        && frame >= moved.1 + JUMP_STALL_FRAMES
                        && frame >= j + JUMP_EVERY_FRAMES
                });
                let jumped_at = if jump { Some(frame) } else { jumped_at };
                self.job = Some(Job::Keys {
                    target,
                    tol,
                    aimed_at: aimed,
                    jumped_at,
                    moved,
                });
                let jump_bit = if jump { input::JUMP } else { 0 };
                sim.local_input(&[(input::UP | input::NEXT_SKILL_NONE | jump_bit) as i32]);
                JobStatus::Walking
            }
            Job::Click {
                target,
                tol,
                clicked_at,
            } => {
                if horizontal(pos, target) <= tol && clicked_at.is_some() {
                    return JobStatus::Arrived;
                }
                // click again when the mover has lost its destination short of the target (a drop off an object ends it on
                // landing), at most every 15 frames, as a player clicks again
                let idle = sim
                    .mover(ObjId(self.obj_id))
                    .is_some_and(|m| m.sim.is_empty_dest());
                let due = clicked_at.is_none_or(|f| idle && frame >= f + 15);
                if due {
                    sim.submit_local(LocalOp::DestPos {
                        pos: target,
                        forward: true,
                    });
                    self.job = Some(Job::Click {
                        target,
                        tol,
                        clicked_at: Some(frame),
                    });
                }
                JobStatus::Walking
            }
            Job::Follow {
                target,
                range,
                issued_at,
            } => {
                // "follow" keeps going: the sim ends a destination object when it is in range, so the command is
                // issued again whenever the target has moved out of reach (at most every 15 frames). Half a metre, not
                // 1.5: with the melee follow (1 m) a monster that drifted to 2.3-2.5 m was beyond the swing (2.2 m) and
                // still not "far", and the bot stood there until the fight gave up (session 30, the bots at the fence)
                let far = sim
                    .mover(ObjId(target))
                    .is_some_and(|t| horizontal(t.sim.pos, pos) > range + 0.5);
                let idle = sim
                    .mover(ObjId(self.obj_id))
                    .is_some_and(|m| m.sim.is_empty_dest_obj());
                let due = issued_at.is_none_or(|f| frame >= f + 15);
                if due && (issued_at.is_none() || (far && idle)) {
                    sim.submit_local(LocalOp::Cmd {
                        act: 0,
                        target: ObjId(target),
                        range,
                        ar: 0,
                        p: [0; 3],
                        flags: 0,
                    });
                    self.job = Some(Job::Follow {
                        target,
                        range,
                        issued_at: Some(frame),
                    });
                }
                JobStatus::Walking
            }
        }
    }

    /// Ends a finished walk and returns how it went.
    pub fn finish(&mut self, sim: &ClientSim, target: Vec3, frame: u64) -> Arrival {
        self.job = None;
        let pos = self.pos(sim).unwrap_or(Vec3::ZERO);
        Arrival {
            distance: horizontal(pos, target),
            pos,
            frames: frame.saturating_sub(self.job_started),
        }
    }
}

/// A local command on the active mover of a sim (`ClientSim::submit` of a `LOCAL_*` op).
pub trait SubmitLocal {
    /// Queues `op` for the next stepped frame.
    fn submit_local(&mut self, op: LocalOp);
}

impl SubmitLocal for ClientSim {
    fn submit_local(&mut self, op: LocalOp) {
        let _ = self.submit(Cmd::Local(op));
    }
}
