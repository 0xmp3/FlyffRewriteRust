//! The bot's picture of the world (Plan/60 §11.1 `mirror.rs`, §11.2 items 5 and 7; WP-TEST-09 + WP-TEST-29): the
//! entity table (`Spawn*`/`DelObj`/`Replace`/`SetPos`), the last relayed position of every remote player and, for
//! every mover, the **shared simulation** of `flyff-sim`: remote movers are extrapolated per Plan/18 §5.8 (intent
//! fast-forward up to 120 frames, `MoverStateNtf` extrapolation up to 37 frames, keyframe shift up to 0.5 units
//! else re-base) by [`ClientSim`], the very code the browser runs through `SimWorld`. There is no bot-specific
//! extrapolation logic: the message handlers below only translate a `ServerMsg` into the sim command the web
//! client's handlers (`web/src/game/world/{spawn,movement}.ts`) write.

use crate::bot::assets::{BotShared, MoverRow, OT_MOVER, WorldInfo};
use crate::bot::kpi::KpiCollector;
use anyhow::{Context, Result};
use flyff_common::ObjId;
use flyff_common::defs::obj::{MI_FEMALE, MI_MALE};
use flyff_proto::pb;
use flyff_sim::anim::motion_table::ModelKey;
use flyff_sim::client::commands::{AddMover, Cmd};
use flyff_sim::client::{ClientConfig, ClientSim};
use flyff_sim::mover::{RideParams, SimMoverParams, WeaponStance};
use flyff_sim::num::Vec3;
use flyff_sim::sync::{IntentOp, IntentStampData, StateUpdate};
use flyff_sim::types::{MoverKind, ObjState, StateFlags};
use flyff_sim::wire;
use std::collections::BTreeMap;
use std::sync::Arc;

/// `AII_PET` / `AII_EGG` / `AII_MONSTER` of `defineNeuz.h`.
const AII_MONSTER: u32 = 2;
const AII_PET: u32 = 17;
const AII_EGG: u32 = 18;

/// What an entity is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    /// Another player.
    Player,
    /// An NPC with a character key (town NPC, vendor).
    Npc,
    /// A monster.
    Monster,
    /// A pet.
    Pet,
    /// A ground item.
    Item,
    /// A ctrl object.
    Ctrl,
}

/// The last relay of a remote mover's state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relay {
    /// The relayed position.
    pub pos: Vec3,
    /// `server_frame` of the relay (the converted client stamp).
    pub server_frame: u64,
    /// The local sim frame at which it arrived.
    pub local_frame: u64,
    /// The relay's `MoveReason` value.
    pub reason: i32,
}

/// One object of the world as the bot knows it.
#[derive(Clone, Debug)]
pub struct Entity {
    /// Object id.
    pub id: u32,
    /// Kind.
    pub kind: EntityKind,
    /// `MoverProp` / item / ctrl id.
    pub prop: u32,
    /// Name (players; NPC character key).
    pub name: String,
    /// `DB` character id (players).
    pub id_player: u32,
    /// Position at the spawn.
    pub spawn_pos: Vec3,
    /// The local sim frame of the spawn message.
    pub spawned_frame: u64,
    /// The last `MoverStateNtf` relay.
    pub last_relay: Option<Relay>,
    /// Relays received.
    pub relays: u64,
    /// The mover exists in the sim.
    pub in_sim: bool,
    /// Its level (players: from the spawn and every `SetLevel`; 0 for the rest).
    pub level: u32,
    /// Its job (players, from the spawn; 0 for the rest).
    pub job: u32,
    /// Its base stamina (players, from the spawn; 0 for the rest): with the level and the job, its maximum HP
    /// ([`super::Bot::max_hp_of`]).
    pub sta: u32,
}

/// What happened to the world, in message order (bounded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldEventKind {
    /// A `Spawn*` message (the second field of the event holds the kind).
    Spawn(EntityKind),
    /// A `DelObj`.
    Despawn,
    /// A `SetPos` (the object teleported inside the world).
    SetPos,
    /// The own `SpawnSelf` of a join, world change or re-attach.
    SpawnSelf,
    /// A `Replace`: the world is about to change.
    Replace,
}

/// One entry of the event log of the mirror.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldEvent {
    /// What.
    pub kind: WorldEventKind,
    /// The object (0 for `Replace`).
    pub id: u32,
    /// The local sim frame at which the message was processed.
    pub local_frame: u64,
    /// `ServerBatch.server_frame` of the frame that carried it (`4(n+1)` after tick `n`).
    pub batch_frame: u64,
    /// How many batches the bot had received when it arrived (1-based).
    pub batch_no: u64,
}

/// What the bot must do after a message (the async part of a world change).
#[derive(Clone, Debug, PartialEq)]
pub enum MirrorEffect {
    /// A world starts: load its collision window around `pos` (the sim was already given the world).
    WorldChanged {
        /// The world.
        world: WorldInfo,
        /// The join position.
        pos: Vec3,
    },
    /// The own mover was spawned (join, world change or re-attach).
    SelfSpawned {
        /// Object id.
        id: u32,
        /// Character id.
        id_player: u32,
        /// Name.
        name: String,
    },
}

/// Where a message came from in time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stamp {
    /// Local sim frame now.
    pub local_frame: u64,
    /// `ServerBatch.server_frame` of the frame being processed.
    pub batch_frame: u64,
    /// Batches received so far, this one included.
    pub batch_no: u64,
}

/// What the ride rule did to a mover ([`WorldMirror::sync_ride`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RideChange {
    /// Nothing: the mover already flies with its ride, or walks without one.
    None,
    /// A forced `MODE_FLY` was sent.
    TakeOff,
    /// A forced `MODE_GROUND` was sent.
    Land,
}

/// The mirror: entity table + the shared sim.
pub struct WorldMirror {
    /// The simulation (own active mover and every mirrored mover).
    pub sim: ClientSim,
    shared: Option<Arc<BotShared>>,
    /// The world entered.
    pub world: Option<WorldInfo>,
    /// Every object in view, by id.
    pub entities: BTreeMap<u32, Entity>,
    /// The own mover's id.
    pub self_id: Option<u32>,
    /// The event log (bounded to 4096 entries).
    pub events: Vec<WorldEvent>,
    /// The movement KPIs (K1, K2, K4, K6 are collected by the handlers).
    pub kpi: KpiCollector,
    /// Teleports of the own mover the script asked for and that have not arrived yet (not a K4 correction).
    pub requested_teleports: u32,
    /// `SetPos` messages of the own mover that answered a requested teleport.
    pub teleports: u32,
    /// Worlds entered (`WorldReadInfo`, `Replace`): a teleport to another world or layer arrives as one, not as a `SetPos`.
    pub world_entries: u32,
    /// Keyframes and NPC intents stamped with a frame the bot has not reached yet: the sim holds the command until
    /// its frame, so the K1/K2/K6 error is taken just before the step that applies it ([`WorldMirror::resolve`]).
    pending: Vec<Pending>,
    /// The `FLMB` entries each mover's parameter block was written with (a parameter block is rewritten whole, for the ride).
    entries: BTreeMap<u32, Vec<u32>>,
}

/// A K1/K2 (keyframe) or K6 (intent) observation waiting for its frame.
#[derive(Clone, Copy, Debug)]
struct Pending {
    id: u32,
    local: u64,
    pos: Vec3,
    keyframe: bool,
}

/// Frames after the spawn of a mover during which its keyframes and intents are not measured (K1, K2, K6).
const SETTLE_FRAMES: u64 = 120;

/// Frames in the world before the clock-dependent KPIs (K1, K2, K6) count: ten seconds.
const CLOCK_SETTLE_FRAMES: u64 = 600;

/// Events kept in the log.
const EVENT_CAP: usize = 4096;

fn v3(v: Option<&pb::Vec3>) -> Vec3 {
    v.map_or(Vec3::ZERO, |v| Vec3::new(v.x, v.y, v.z))
}

fn stamp_data(s: Option<&pb::IntentStamp>) -> (u64, IntentStampData) {
    match s {
        Some(s) => (
            s.server_frame,
            IntentStampData {
                pos: v3(s.start_pos.as_ref()),
                angle: s.start_angle,
                state: ObjState(s.start_state),
                flags: StateFlags(s.start_state_flags),
                angle_x: s.start_angle_x,
            },
        ),
        None => (
            0,
            IntentStampData {
                pos: Vec3::ZERO,
                angle: 0.0,
                state: ObjState(0),
                flags: StateFlags(0),
                angle_x: 0.0,
            },
        ),
    }
}

impl WorldMirror {
    /// A mirror with an empty sim configured like the browser's (`SimWorld::new` words from the bootstrap
    /// features), the motion table and the model bounds loaded.
    pub fn new(shared: Arc<BotShared>, seed: u32) -> Result<WorldMirror> {
        let features = &shared.bootstrap["features"];
        let f = |k: &str| features["features"][k].as_bool().unwrap_or(false);
        let mut bits = 0;
        for (key, bit) in [
            ("better_movement", wire::FLAG_BETTER_MOVEMENT),
            ("fix_ranger_roller", wire::FLAG_FIX_RANGER_ROLLER),
            ("attack_range_code", wire::FLAG_ATTACK_RANGE_CODE),
            ("speed_cast", wire::FLAG_SPEED_CAST),
            ("improved_pets", wire::FLAG_IMPROVED_PETS),
        ] {
            if f(key) {
                bits |= bit;
            }
        }
        if features["gameplay"]["v5_cast_times"].as_bool() == Some(true) {
            bits |= wire::FLAG_V5_CAST_TIMES;
        }
        let rule = u32::from(features["fidelity"]["hit_attr_rule"].as_str() == Some("window"));
        let cap = features["fidelity"]["remote_extrap_cap_frames"]
            .as_u64()
            .and_then(|c| u32::try_from(c).ok())
            .unwrap_or(37);
        let cfg = ClientConfig::from_words(&[bits, rule, seed, cap])
            .map_err(|e| anyhow::anyhow!("sim configuration: {e}"))?;
        let mut sim = ClientSim::with_config(cfg);
        sim.load_motion_table(&shared.motion_table)
            .map_err(|e| anyhow::anyhow!("load the motion table: {e}"))?;
        sim.load_model_bounds(&shared.bounds_bytes)
            .map_err(|e| anyhow::anyhow!("load the model bounds: {e}"))?;
        Ok(WorldMirror::over(sim, Some(shared)))
    }

    /// A mirror over a ready-made sim and without shared data (unit tests of the message mapping: movers get the
    /// default parameters and no `SET_PARAMS`).
    pub fn for_sim(sim: ClientSim) -> WorldMirror {
        WorldMirror::over(sim, None)
    }

    fn over(sim: ClientSim, shared: Option<Arc<BotShared>>) -> WorldMirror {
        WorldMirror {
            sim,
            shared,
            world: None,
            entities: BTreeMap::new(),
            self_id: None,
            events: Vec::new(),
            kpi: KpiCollector::new(),
            requested_teleports: 0,
            teleports: 0,
            world_entries: 0,
            pending: Vec::new(),
            entries: BTreeMap::new(),
        }
    }

    fn log(&mut self, kind: WorldEventKind, id: u32, at: Stamp) {
        if self.events.len() >= EVENT_CAP {
            self.events.drain(..EVENT_CAP / 2);
        }
        self.events.push(WorldEvent {
            kind,
            id,
            local_frame: at.local_frame,
            batch_frame: at.batch_frame,
            batch_no: at.batch_no,
        });
    }

    fn submit(&mut self, cmd: Cmd) {
        // a rejected command (unknown mover, bad value) is ignored like the browser's `JsError` path: the message
        // tally and the KPIs show the effect
        let _ = self.sim.submit(cmd);
    }

    // ---- joining a world -------------------------------------------------------------------------------------

    /// `WorldReadInfo`: the sim gets the world; the bot loads the collision window next.
    pub fn world_read_info(&mut self, m: &pb::WorldReadInfo) -> Result<MirrorEffect> {
        let world = self
            .shared
            .as_ref()
            .and_then(|s| s.world(m.world_id))
            .cloned()
            .with_context(|| format!("world {} is not in the client data", m.world_id))?;
        self.begin_world(&world)?;
        Ok(MirrorEffect::WorldChanged {
            world,
            pos: v3(m.pos.as_ref()),
        })
    }

    /// Starts `world` in the sim and forgets every entity.
    pub fn begin_world(&mut self, world: &WorldInfo) -> Result<()> {
        self.sim
            .set_world(&world.sim_desc())
            .map_err(|e| anyhow::anyhow!("set_world: {e}"))?;
        self.entities.clear();
        self.entries.clear();
        self.self_id = None;
        self.world = Some(world.clone());
        self.world_entries += 1;
        Ok(())
    }

    /// `Replace`: the world is about to change (the next `WorldReadInfo`/`SpawnSelf` starts the new one).
    pub fn replace(&mut self, at: Stamp) {
        self.log(WorldEventKind::Replace, 0, at);
    }

    // ---- spawns ----------------------------------------------------------------------------------------------

    fn bounds_entries(&self, files: &[String]) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        for f in files {
            if let Some(i) = self
                .shared
                .as_ref()
                .and_then(|s| s.bounds.index_of(&f.to_lowercase()))
                && !out.contains(&i)
            {
                out.push(i);
            }
            if out.len() == wire::MAX_BOUNDS_ENTRIES {
                break;
            }
        }
        if out.is_empty() { vec![0] } else { out }
    }

    /// The body parts a humanoid is assembled from (`DEFAULT_PART_FILES` of the web client).
    fn part_files(sex: u32, hair: u32, head: u32) -> Vec<String> {
        let g = if sex == 0 { "male" } else { "female" };
        vec![
            format!("model/part_{g}upper.o3d"),
            format!("model/part_{g}lower.o3d"),
            format!("model/part_{g}hand.o3d"),
            format!("model/part_{g}foot.o3d"),
            format!("model/part_{g}hair{:02}.o3d", hair + 1),
            format!("model/part_{g}head{:02}.o3d", head + 1),
        ]
    }

    #[allow(clippy::too_many_arguments)]
    fn add_mover(
        &mut self,
        id: u32,
        kind: u8,
        own: bool,
        obj: &pb::ObjCommon,
        mover: &pb::MoverCommon,
        params: SimMoverParams,
        files: &[String],
    ) {
        let a = AddMover {
            id: ObjId(id),
            kind,
            is_active: own,
            mover_index: obj.index,
            model: (OT_MOVER, obj.index),
            skel_id: 0,
            pos: v3(obj.pos.as_ref()),
            angle: obj.angle_x10 as f32 / 10.0,
            angle_x: 0.0,
            state: mover.state,
            state_flags: mover.state_flag,
            motion: mover.motion,
            scale: obj.scale_x100 as f32 / 100.0,
        };
        self.submit(Cmd::AddMover(a));
        // without shared data (unit tests) there is no bounds table for the sim to resolve entries against
        if self.shared.is_some() {
            let entries = self.bounds_entries(files);
            self.entries.insert(id, entries.clone());
            if let Ok(words) = wire::params_to_words(&params, &entries) {
                self.submit(Cmd::SetParams {
                    id: ObjId(id),
                    words: words.to_vec(),
                });
            }
        }
        if own {
            self.submit(Cmd::SetActive(ObjId(id)));
        }
    }

    fn player_params(
        &self,
        obj: &pb::ObjCommon,
        mover: &pb::MoverCommon,
        p: &pb::PlayerPublic,
        ride_item: Option<u32>,
    ) -> SimMoverParams {
        let mut params = SimMoverParams::default_for(MoverKind::Player);
        params.mover_index = obj.index;
        params.model_key = ModelKey {
            ot: OT_MOVER,
            index: obj.index,
        };
        if let Some(row) = self.shared.as_ref().and_then(|s| s.mover(obj.index)) {
            params.base_speed = row.speed;
            params.frame_factor = row.frame;
            params.ai = row.ai;
            params.rank = row.class;
            params.killable = row.killable;
        }
        params.level = p.level.max(1);
        params.mode = p.mode;
        params.scale = obj.scale_x100 as f32 / 100.0;
        params.hp_positive = mover.hp > 0;
        params.ride = ride_item.and_then(|i| self.ride_of(i));
        params
    }

    /// The ride parameters of the ride item `item` (`None`: the item is not in the client data).
    pub fn ride_of(&self, item: u32) -> Option<RideParams> {
        let row = self.shared.as_ref()?.item(item)?;
        Some(RideParams {
            item,
            flight_speed: row.flight_speed,
            lr_angle: row.flight_lr_angle,
            tb_angle: row.flight_tb_angle,
            use_motion: row.use_motion,
            f_fuel_re_max: row.f_fuel_re_max,
        })
    }

    /// Rewrites the parameter block of mover `id` with `ride` (the browser's `params.mark(id)` + `flushOne`). `false` when the mover
    /// or its model entries are unknown.
    pub fn set_ride(&mut self, id: u32, ride: Option<RideParams>) -> bool {
        let Some(entries) = self.entries.get(&id).cloned() else {
            return false;
        };
        let Some(mut params) = self.sim.mover(ObjId(id)).map(|m| m.sim.params.clone()) else {
            return false;
        };
        params.ride = ride;
        let Ok(words) = wire::params_to_words(&params, &entries) else {
            return false;
        };
        self.submit(Cmd::SetParams {
            id: ObjId(id),
            words: words.to_vec(),
        });
        true
    }

    /// Rewrites the weapon stance of mover `id` (the browser's `stanceOf`: the kind of the weapon in hand, which decides the motions
    /// and the melee combo: a yoyo chains ATK1 -> ATK2 only). Unchanged: nothing is sent. `false` when the mover or its model
    /// entries are unknown.
    pub fn set_stance(&mut self, id: u32, stance: WeaponStance) -> bool {
        let Some(entries) = self.entries.get(&id).cloned() else {
            return false;
        };
        let Some(mut params) = self.sim.mover(ObjId(id)).map(|m| m.sim.params.clone()) else {
            return false;
        };
        if params.stance == Some(stance) {
            return true;
        }
        params.stance = Some(stance);
        let Ok(words) = wire::params_to_words(&params, &entries) else {
            return false;
        };
        self.submit(Cmd::SetParams {
            id: ObjId(id),
            words: words.to_vec(),
        });
        true
    }

    /// `CMover::RedoEquip`'s ride rule (the browser's `RideSync`, `web/src/game/flight.ts`) for mover `id` after its equipment changed:
    /// a worn ride on a mover that does not fly takes it off (forced `MODE_FLY`), no ride on a flyer lands it (forced `MODE_GROUND`).
    /// `frame` is the server frame of the notification.
    pub fn sync_ride(&mut self, id: u32, ride_item: Option<u32>, frame: u64) -> RideChange {
        let Some(flying) = self.sim.mover(ObjId(id)).map(|m| m.sim.act.flags.fly()) else {
            return RideChange::None;
        };
        match (ride_item, flying) {
            (Some(item), false) => {
                self.set_ride(id, self.ride_of(item));
                self.submit(Cmd::Act {
                    id: ObjId(id),
                    frame,
                    msg: flyff_sim::ActMsg::with(
                        flyff_sim::types::OBJMSG_MODE_FLY,
                        [i32::try_from(item).unwrap_or(0), 0, 1, 0, 0],
                    ),
                    queue_if_busy: false,
                });
                RideChange::TakeOff
            }
            (None, true) => {
                self.set_ride(id, None);
                self.submit(Cmd::Act {
                    id: ObjId(id),
                    frame,
                    msg: flyff_sim::ActMsg::with(
                        flyff_sim::types::OBJMSG_MODE_GROUND,
                        [0, 0, 1, 0, 0],
                    ),
                    queue_if_busy: false,
                });
                RideChange::Land
            }
            _ => RideChange::None,
        }
    }

    /// The mover `id` flies in the sim (`OBJSTAF_FLY`).
    pub fn flying(&self, id: u32) -> bool {
        self.sim
            .mover(ObjId(id))
            .is_some_and(|m| m.sim.act.flags.fly())
    }

    /// `SpawnSelf`: the own mover (active) with its parameters.
    pub fn spawn_self(&mut self, id: u32, m: &pb::SpawnSelf, at: Stamp) -> Option<MirrorEffect> {
        let (obj, mover, player) = (m.obj.as_ref()?, m.mover.as_ref()?, m.player.as_ref()?);
        let ride = m
            .self_
            .as_ref()
            .and_then(|s| {
                s.equip_item_ids
                    .get(flyff_common::defs::neuz::PARTS_RIDE as usize)
            })
            .copied()
            .filter(|i| *i != 0 && *i != u32::MAX);
        let params = self.player_params(obj, mover, player, ride);
        let files = Self::part_files(player.sex, player.hair_mesh, player.head_mesh);
        self.entities.insert(
            id,
            Entity {
                id,
                kind: EntityKind::Player,
                prop: obj.index,
                name: player.name.clone(),
                id_player: player.id_player,
                spawn_pos: v3(obj.pos.as_ref()),
                spawned_frame: at.local_frame,
                last_relay: None,
                relays: 0,
                in_sim: true,
                level: player.level,
                job: player.job,
                sta: player.sta,
            },
        );
        self.add_mover(id, wire::KIND_PLAYER, true, obj, mover, params, &files);
        self.self_id = Some(id);
        self.log(WorldEventKind::SpawnSelf, id, at);
        Some(MirrorEffect::SelfSpawned {
            id,
            id_player: player.id_player,
            name: player.name.clone(),
        })
    }

    /// `SpawnPlayer`: another player.
    pub fn spawn_player(&mut self, id: u32, m: &pb::SpawnPlayer, at: Stamp) {
        let (Some(obj), Some(mover), Some(player)) = (&m.obj, &m.mover, &m.player) else {
            return;
        };
        let known = self.entities.get(&id).is_some_and(|e| e.in_sim);
        let ride = m
            .other
            .as_ref()
            .and_then(|o| {
                o.equip
                    .iter()
                    .find(|e| e.part == flyff_common::defs::neuz::PARTS_RIDE)
            })
            .map(|e| e.item_id)
            .filter(|i| *i != 0);
        let params = self.player_params(obj, mover, player, ride);
        let files = Self::part_files(player.sex, player.hair_mesh, player.head_mesh);
        let relay = self.entities.get(&id).and_then(|e| e.last_relay);
        self.entities.insert(
            id,
            Entity {
                id,
                kind: EntityKind::Player,
                prop: obj.index,
                name: player.name.clone(),
                id_player: player.id_player,
                spawn_pos: v3(obj.pos.as_ref()),
                spawned_frame: at.local_frame,
                last_relay: relay,
                relays: 0,
                in_sim: true,
                level: player.level,
                job: player.job,
                sta: player.sta,
            },
        );
        // a re-appearing object keeps its sim mover (ref/09a 6.1)
        if !known {
            self.add_mover(id, wire::KIND_PLAYER, false, obj, mover, params, &files);
        }
        self.log(WorldEventKind::Spawn(EntityKind::Player), id, at);
    }

    /// `SpawnNpc`: NPC, monster or pet.
    pub fn spawn_npc(&mut self, id: u32, m: &pb::SpawnNpc, at: Stamp) {
        let (Some(obj), Some(mover)) = (&m.obj, &m.mover) else {
            return;
        };
        let known = self.entities.get(&id).is_some_and(|e| e.in_sim);
        let row = self
            .shared
            .as_ref()
            .and_then(|s| s.mover(obj.index))
            .cloned();
        let key = m
            .npc
            .as_ref()
            .map(|n| n.character_key.as_str())
            .unwrap_or_default();
        let ai = row.as_ref().map_or(0, |r| r.ai);
        // `CreateObj` halves a monster's speed from v9 on, unless the v6 monster AI runs (`gameplay.v6_monster_ai`, or
        // a version before 9), as the server and the browser know it
        let halved = self.shared.as_ref().is_none_or(|s| {
            let g = &s.bootstrap["features"]["gameplay"];
            let version = g["game_version"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(15);
            let switch = g["v6_monster_ai"].as_bool().unwrap_or(false);
            flyff_rules::early::halves_monster_speed(switch || version < flyff_rules::early::V9)
        });
        let (ekind, mkind, wkind) = if ai == AII_PET || ai == AII_EGG {
            (EntityKind::Pet, MoverKind::Pet, wire::KIND_PET)
        } else if !key.is_empty() {
            (EntityKind::Npc, MoverKind::Npc, wire::KIND_NPC)
        } else {
            (EntityKind::Monster, MoverKind::Monster, wire::KIND_MONSTER)
        };
        let mut params = SimMoverParams::default_for(mkind);
        params.mover_index = obj.index;
        params.model_key = ModelKey {
            ot: OT_MOVER,
            index: obj.index,
        };
        params.hp_positive = mover.hp > 0;
        params.scale = obj.scale_x100 as f32 / 100.0;
        params.mode = 0;
        let mut files = Vec::new();
        if let Some(r) = &row {
            params.ai = r.ai;
            params.flying_npc = mkind != MoverKind::Player && r.flying == 1;
            params.rank = r.class;
            params.killable = r.killable;
            params.base_speed = if r.ai == AII_MONSTER && halved {
                r.speed / 2.0
            } else {
                r.speed
            };
            params.frame_factor = r.frame;
            params.level = r.level.max(1);
            params.prop_flying = r.flying;
            files = Self::npc_files(r, obj.index, m.npc.as_ref());
        }
        if let Some(n) = &m.npc
            && n.speed_factor > 0.0
        {
            params.speed_factor = n.speed_factor;
        }
        params.is_pet = mkind == MoverKind::Pet;
        let relay = self.entities.get(&id).and_then(|e| e.last_relay);
        self.entities.insert(
            id,
            Entity {
                id,
                kind: ekind,
                prop: obj.index,
                name: key.to_owned(),
                id_player: 0,
                spawn_pos: v3(obj.pos.as_ref()),
                spawned_frame: at.local_frame,
                last_relay: relay,
                relays: 0,
                in_sim: true,
                level: 0,
                job: 0,
                sta: 0,
            },
        );
        if !known {
            self.add_mover(id, wkind, false, obj, mover, params, &files);
        }
        self.log(WorldEventKind::Spawn(ekind), id, at);
    }

    fn npc_files(r: &MoverRow, index: u32, npc: Option<&pb::NpcPart>) -> Vec<String> {
        if r.if_parts {
            let sex = u32::from(index == MI_FEMALE);
            let (hair, head) = npc.map_or((0, 0), |n| (n.hair_mesh, n.head_mesh));
            debug_assert!(index == MI_FEMALE || index == MI_MALE || r.if_parts);
            Self::part_files(sex, hair, head)
        } else {
            r.file.iter().cloned().collect()
        }
    }

    /// `SpawnItem` / `SpawnCtrl`: entity only (no sim mover).
    pub fn spawn_static(
        &mut self,
        id: u32,
        kind: EntityKind,
        obj: Option<&pb::ObjCommon>,
        at: Stamp,
    ) {
        let Some(obj) = obj else { return };
        self.entities.insert(
            id,
            Entity {
                id,
                kind,
                prop: obj.index,
                name: String::new(),
                id_player: 0,
                spawn_pos: v3(obj.pos.as_ref()),
                spawned_frame: at.local_frame,
                last_relay: None,
                relays: 0,
                in_sim: false,
                level: 0,
                job: 0,
                sta: 0,
            },
        );
        self.log(WorldEventKind::Spawn(kind), id, at);
    }

    /// `DelObj`: the entity and its sim mover go.
    pub fn del_obj(&mut self, id: u32, at: Stamp) {
        if let Some(e) = self.entities.remove(&id) {
            if e.in_sim {
                self.submit(Cmd::RemoveMover(ObjId(id)));
            }
            if self.self_id == Some(id) {
                self.self_id = None;
            }
            self.log(WorldEventKind::Despawn, id, at);
        }
    }

    // ---- movement --------------------------------------------------------------------------------------------

    fn is_self(&self, id: u32) -> bool {
        self.self_id == Some(id)
    }

    /// The error of a stamp or keyframe against the bot's own simulation of mover `id` at local frame `local`: the
    /// recorded history, or the logical position itself when `local` is the frame about to run (its history entry is
    /// written by the step); `None` when the frame left the ring or is still ahead.
    fn error_at(&self, id: u32, local: u64, pos: Vec3) -> Option<f32> {
        let m = self.sim.mover(ObjId(id))?;
        let at = if local == self.sim.frame() {
            Some(m.sim.pos)
        } else {
            m.hist.get(local)
        };
        at.map(|h| (h - pos).length())
    }

    /// The local frame of a server frame under the sim's clock.
    fn local_of(&self, server_frame: u64) -> u64 {
        let local = i128::from(server_frame) - i128::from(self.sim.clock_offset());
        u64::try_from(local.max(0)).unwrap_or(0)
    }

    /// Takes the K1/K2/K6 observations whose frame has come (call before every `sim.step(1)`).
    pub fn resolve(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let now = self.sim.frame();
        let mut keep = Vec::new();
        for p in std::mem::take(&mut self.pending) {
            if p.local > now {
                keep.push(p);
                continue;
            }
            let err = self.error_at(p.id, p.local, p.pos);
            if p.keyframe {
                self.kpi.keyframe(err);
            } else {
                self.kpi.intent(err);
            }
        }
        self.pending = keep;
    }

    fn observe(&mut self, id: u32, server_frame: u64, pos: Vec3, keyframe: bool) {
        // a mover that appeared a moment ago is still being settled: its copy starts at the position of the spawn
        // message, not at the position the server's mover had when the message arrived (the replayed intent and the
        // first keyframes put it right), so the first two seconds in view are not corrections; the clock estimate of
        // the session (median of five samples, re-timed whenever a new median arrives) needs its first ten seconds
        // in the world to settle too
        let own_settled = self
            .self_id
            .and_then(|s| self.entities.get(&s))
            .is_none_or(|e| {
                self.sim.frame() >= e.spawned_frame.saturating_add(CLOCK_SETTLE_FRAMES)
            });
        if !own_settled
            || self
                .entities
                .get(&id)
                .is_none_or(|e| self.sim.frame() < e.spawned_frame + SETTLE_FRAMES)
        {
            return;
        }
        let local = self.local_of(server_frame);
        let p = Pending {
            id,
            local,
            pos,
            keyframe,
        };
        if local <= self.sim.frame() {
            let err = self.error_at(id, local, pos);
            if keyframe {
                self.kpi.keyframe(err);
            } else {
                self.kpi.intent(err);
            }
        } else if self.pending.len() < 4096 {
            self.pending.push(p);
        }
    }

    /// `MoverStateNtf` (a relay of another player, an NPC correction or a forced pose).
    pub fn mover_state(&mut self, id: u32, m: &pb::MoverStateNtf, at: Stamp) {
        if !self.entities.contains_key(&id) {
            return;
        }
        let pos = v3(m.pos.as_ref());
        if self.is_self(id) {
            // a server-forced pose of the own mover
            self.kpi.self_correction("MoverStateNtf", at.local_frame);
        } else if self
            .entities
            .get(&id)
            .is_some_and(|e| e.kind == EntityKind::Player)
        {
            let age = i64::try_from(at.batch_frame).unwrap_or(i64::MAX)
                - i64::try_from(m.server_frame).unwrap_or(0);
            self.kpi.relay_age_frames.push(age);
        }
        if let Some(e) = self.entities.get_mut(&id) {
            e.last_relay = Some(Relay {
                pos,
                server_frame: m.server_frame,
                local_frame: at.local_frame,
                reason: m.reason,
            });
            e.relays += 1;
        }
        let s = StateUpdate {
            pos,
            delta: v3(m.delta.as_ref()),
            angle: m.angle,
            state: ObjState(m.state),
            flags: StateFlags(m.state_flags),
            motion: m.motion,
            motion_ex: m.motion_ex,
            loop_: u32::try_from(m.r#loop).unwrap_or(0),
            motion_option: m.motion_option,
            motion_frame: (m.motion_frame >= 0.0).then_some(m.motion_frame),
            fly: m.fly.map(|f| flyff_sim::sync::FlyFields {
                angle_x: f.angle_x,
                acc_power: f.acc_power,
                turn_angle: f.turn_angle,
            }),
        };
        self.submit(Cmd::State {
            id: ObjId(id),
            frame: m.server_frame,
            reason: u8::try_from(m.reason).unwrap_or(0),
            s,
        });
    }

    /// `MoverKeyframe`: records K1/K2, then the sim applies the keyframe rule.
    pub fn mover_keyframe(&mut self, id: u32, m: &pb::MoverKeyframe) {
        let pos = v3(m.pos.as_ref());
        if self.entities.contains_key(&id) {
            self.observe(id, m.server_frame, pos, true);
        }
        self.submit(Cmd::Keyframe {
            id: ObjId(id),
            frame: m.server_frame,
            pos,
            angle: m.angle,
            state: m.state,
        });
    }

    fn intent(&mut self, id: u32, stamp: Option<&pb::IntentStamp>, op: IntentOp) {
        if !self.entities.contains_key(&id) {
            return;
        }
        let (frame, data) = stamp_data(stamp);
        // K6: the intent's start position against the bot's own simulation of this mover
        let is_npc = self
            .entities
            .get(&id)
            .is_some_and(|e| !matches!(e.kind, EntityKind::Player));
        if is_npc && stamp.is_some() {
            self.observe(id, frame, data.pos, false);
        }
        self.submit(Cmd::Intent {
            id: ObjId(id),
            frame,
            stamp: data,
            op,
        });
    }

    /// `DestPosNtf`.
    pub fn dest_pos(&mut self, id: u32, m: &pb::DestPosNtf) {
        self.intent(
            id,
            m.stamp.as_ref(),
            IntentOp::DestPos {
                pos: v3(m.pos.as_ref()),
                forward: m.forward,
            },
        );
    }

    /// `SetDestObjNtf`.
    pub fn dest_obj(&mut self, id: u32, m: &pb::SetDestObjNtf) {
        self.intent(
            id,
            m.stamp.as_ref(),
            IntentOp::DestObj {
                target: ObjId(m.target_obj_id),
                range: m.range,
            },
        );
    }

    /// `DestAngle`.
    pub fn dest_angle(&mut self, id: u32, m: &pb::DestAngle) {
        self.intent(
            id,
            m.stamp.as_ref(),
            IntentOp::DestAngle {
                angle: m.angle,
                left: m.left,
            },
        );
    }

    /// `SetMovePattern`.
    pub fn move_pattern(&mut self, id: u32, m: &pb::SetMovePattern) {
        self.intent(
            id,
            m.stamp.as_ref(),
            IntentOp::SetMovePattern {
                pattern: m.pattern,
                pos: v3(m.pos.as_ref()),
                angle: m.angle,
                angle_x: m.angle_x,
            },
        );
    }

    /// `SetSpeedFactor`.
    pub fn speed_factor(&mut self, id: u32, m: &pb::SetSpeedFactor) {
        self.intent(
            id,
            m.stamp.as_ref(),
            IntentOp::SpeedFactor { factor: m.factor },
        );
    }

    /// `SetPos`: the own mover (same world) is set and its smoothing restarts; others get the intent.
    pub fn set_pos(&mut self, id: u32, m: &pb::SetPos, at: Stamp) {
        let pos = v3(m.pos.as_ref());
        if !self.entities.contains_key(&id) {
            return;
        }
        if self.is_self(id) {
            // a teleport the script asked for is not a correction (K4)
            if self.requested_teleports > 0 {
                self.requested_teleports -= 1;
                self.teleports += 1;
            } else {
                self.kpi.self_correction("SetPos", at.local_frame);
            }
            self.submit(Cmd::SetPos { id: ObjId(id), pos });
            self.sim.reset_render_smoothing();
        } else {
            let (frame, data) = stamp_data(m.stamp.as_ref());
            self.submit(Cmd::Intent {
                id: ObjId(id),
                frame,
                stamp: data,
                op: IntentOp::SetPos { pos },
            });
        }
        if let Some(e) = self.entities.get_mut(&id) {
            e.last_relay = Some(Relay {
                pos,
                server_frame: m.stamp.as_ref().map_or(0, |s| s.server_frame),
                local_frame: at.local_frame,
                reason: 0,
            });
        }
        self.log(WorldEventKind::SetPos, id, at);
    }

    /// `MotionNtf`.
    pub fn motion(&mut self, id: u32, m: &pb::MotionNtf) {
        // `obj_msg` 0 is the answer to a rejected own request
        if m.obj_msg == 0 || !self.entities.contains_key(&id) {
            return;
        }
        let own = self.is_self(id);
        self.submit(Cmd::Act {
            id: ObjId(id),
            frame: m.server_frame,
            msg: flyff_sim::ActMsg::with(m.obj_msg, [0; 5]),
            queue_if_busy: !own,
        });
    }

    /// `MotionArrive`.
    pub fn motion_arrive(&mut self, id: u32, m: &pb::MotionArrive) {
        self.submit(Cmd::MotionArrive {
            id: ObjId(id),
            obj_msg: u32::try_from(m.obj_msg).unwrap_or(0),
        });
    }

    /// `PushPower`.
    pub fn push_power(&mut self, id: u32, m: &pb::PushPower) {
        self.submit(Cmd::PushPower {
            id: ObjId(id),
            frame: m.server_frame,
            angle: m.angle,
            push_angle: m.push_angle,
            power: m.power,
        });
    }

    // ---- queries ---------------------------------------------------------------------------------------------

    /// The simulated (extrapolated, logical) position of mover `id` now.
    pub fn pos_of(&self, id: u32) -> Option<Vec3> {
        self.sim.mover(ObjId(id)).map(|m| m.sim.pos)
    }

    /// The last relayed position of entity `id`.
    pub fn relayed_pos(&self, id: u32) -> Option<Vec3> {
        self.entities.get(&id)?.last_relay.map(|r| r.pos)
    }

    /// The remote players in view.
    pub fn players(&self) -> impl Iterator<Item = &Entity> {
        self.entities
            .values()
            .filter(|e| e.kind == EntityKind::Player && self.self_id != Some(e.id))
    }

    /// A player's level changed (`SetLevel` to the near set).
    pub fn set_level(&mut self, id: u32, level: u32) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.level = level;
        }
    }

    /// The entity of a player by name.
    pub fn player_named(&self, name: &str) -> Option<&Entity> {
        self.players().find(|e| e.name == name)
    }

    /// The NPCs, monsters and pets in view.
    pub fn npcs(&self) -> impl Iterator<Item = &Entity> {
        self.entities.values().filter(|e| {
            matches!(
                e.kind,
                EntityKind::Npc | EntityKind::Monster | EntityKind::Pet
            )
        })
    }

    /// NPC movers (not players) currently in a move state: the denominator of K1.
    pub fn moving_npc_count(&self) -> u64 {
        const MOVE_MASK: u32 = 0xFF;
        self.sim
            .movers()
            .iter()
            .filter(|m| m.sim.params.kind != MoverKind::Player)
            .filter(|m| {
                matches!(
                    m.sim.act.state.bits() & MOVE_MASK,
                    4 | 5 | 6 | 7 | 9 | 0xA | 0xB
                )
            })
            .count() as u64
    }

    /// Drops the sim world (a leave): the entity table is empty afterwards.
    pub fn leave_world(&mut self) {
        let _ = self.sim.set_world(&[0.0; 6]);
        self.entities.clear();
        self.self_id = None;
        self.world = None;
    }
}
