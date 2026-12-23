//! The server's messages, folded into the bot's [`View`] (#160).
//!
//! **Where others are.** The server never sends positions tick by tick: it says where a mover starts, where it is
//! going and in which frame that was true (an `IntentStamp`), and once a second a keyframe with a moving monster's real
//! position. [`Track`] walks each mover along that intent in a straight line at its own speed, which is what the web
//! client does with the full simulation. It knows no walls and no turns, so it is off by a little between two keyframes.
//!
//! **Where the bot itself is.** Nobody tells a walking player its own position: a real client knows because it does the
//! walking. The body asks instead ([`Fix`]: upstream's read-only `InspectObject`, sent by [`super::Body`]), which also
//! brings the maxima of HP, MP and FP, told by no message either.

use crate::types::{
    BagItem, Gauge, GroundItem, Me, Monster, Place, Player, Stats, View as BotView,
};
use flyff_common::defs::attribute::{DST_FP, DST_GOLD, DST_HP, DST_MP, DST_SPEED};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::neuz::{AII_EGG, AII_HUMAN, AII_MONSTER, AII_MOVER, AII_NONE, AII_PET};
use flyff_common::math::Vec3;
use flyff_common::{CharacterId, ObjId, WorldId};
use flyff_data::GameData;
use flyff_game::admin::events::EntityDetail;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use flyff_rules::consts::{EXPUP_STOP_MODE, MAX_HUMAN_PARTS, NULL_CHGPARAM};
use flyff_sim::bounds::{ModelBounds, radius};
use flyff_sim::mover::SimMoverParams;
use flyff_sim::num::angle_to_vector_xz;
use flyff_sim::types::defs::OT_MOVER;
use flyff_sim::types::{MoverKind, OBJSTA_ATK_ALL, OBJSTA_FMOVE, OBJSTA_MOVE_ALL, OBJSTAF_WALK};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Sim frames per tick (60 Hz frames, 15 Hz ticks).
pub(super) const FRAMES_PER_TICK: u64 = 4;
/// A player's key-driven movement is followed at most this many frames past its last message, as the clients do
/// (upstream's `REMOTE_EXTRAP_CAP`: a walking client reports every 30 frames).
const DRIFT_FRAMES: u64 = 37;
/// A keyframe this many frames after an intent that shows the mover standing ends the intent. Sooner it may show the
/// moment before the first step: a monster turns to its goal in the first frame of a tick only.
const INTENT_SETTLES: u64 = 4;
/// A mover that swings stands still about this long: no message tells how long its attack motion is (104 frames for an
/// Aibatt). A keyframe that shows it swinging still makes it [`SWINGS_ON`] longer.
const SWING_FRAMES: u64 = 104;
/// See [`SWING_FRAMES`].
const SWINGS_ON: u64 = 8;
/// Frames between two keyframes of a moving monster.
const KEYFRAME_FRAMES: u64 = 60;
/// Moving less than this between two fixes is standing still, metres.
const STILL_M: f32 = 0.01;
/// `UpdateItem.param` for a count.
const UI_NUM: i32 = 0;
/// The same when the item has a cooldown, which begins with it: every meal is told so.
const UI_COOLTIME: i32 = 8;

/// Where a mover is going.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    /// Nowhere.
    None,
    /// To a point.
    Point(Vec3),
    /// To another mover, stopping at the server's range rule.
    Mover { id: u32, range: f32 },
    /// On by this much a frame (a player on its keys, a chase out of sight), until this frame.
    Drift { step: Vec3, until: u64 },
}

/// One mover's position, dead-reckoned from the server's movement messages.
#[derive(Clone, Debug)]
pub(super) struct Track {
    /// Where it was at the start of `frame`.
    pos: Vec3,
    /// The frame `pos` holds for.
    frame: u64,
    goal: Goal,
    /// The frame `goal` was set in.
    goal_since: u64,
    /// Standing (a swing) until this frame.
    held_until: u64,
    /// Its own running speed, metres a frame.
    base: f32,
    /// The AI's factor (2.0 chasing, 2.66 going home).
    factor: f32,
    /// `DST_SPEED`, percent.
    adj: i32,
    /// `DST_SPEED` is overridden: it cannot move.
    rooted: bool,
    /// It walks instead of running.
    walks: bool,
    radius: f32,
}

impl Track {
    fn new(pos: Vec3, frame: u64, base: f32, radius: f32) -> Self {
        Self {
            pos,
            frame,
            goal: Goal::None,
            goal_since: frame,
            held_until: 0,
            base,
            factor: 1.0,
            adj: 0,
            rooted: false,
            walks: false,
            radius,
        }
    }

    /// Metres a frame now (upstream's `own_speed`; walking is a quarter of it).
    fn speed(&self) -> f32 {
        if self.rooted {
            return 0.0;
        }
        let v = self.base * self.factor;
        let v = (v + v * self.adj as f32 / 100.0).max(0.0);
        if self.walks { v / 4.0 } else { v }
    }

    fn place_at(&mut self, pos: Option<pb::Vec3>, frame: u64) {
        if let Some(p) = pos {
            self.pos = vec3(p);
            self.frame = frame;
        }
    }

    /// The start state of an intent.
    fn stamp(&mut self, s: Option<&pb::IntentStamp>) {
        if let Some(s) = s {
            self.place_at(s.start_pos, s.server_frame);
            self.walks = s.start_state_flags & OBJSTAF_WALK != 0;
            self.acts(s.start_state, s.server_frame);
        }
    }

    /// Its state word at `frame`: one that shows no swing ends the swing. For a player that is the only word of it.
    fn acts(&mut self, state: u32, frame: u64) {
        if state & OBJSTA_ATK_ALL == 0 {
            self.held_until = self.held_until.min(frame);
        }
    }

    fn go(&mut self, goal: Goal) {
        self.goal = goal;
        self.goal_since = self.frame;
    }

    /// Walks on to the start of frame `now`. `target`: position and radius of the mover it goes to, when that is its
    /// goal and in sight.
    fn advance(&mut self, now: u64, target: Option<(Vec3, f32)>) {
        let from = self.frame.max(self.held_until.min(now));
        let frames = now.saturating_sub(from);
        self.frame = self.frame.max(now);
        if frames == 0 {
            return;
        }
        let reach = self.speed() * frames as f32;
        match self.goal {
            Goal::None => {}
            Goal::Point(to) => {
                if self.walk_towards(to, reach, 0.0) {
                    self.goal = Goal::None;
                }
            }
            Goal::Mover { range, .. } => match target {
                Some((to, r)) => {
                    let stop = stop_distance(self.radius, r, range);
                    if self.walk_towards(to, reach, stop) {
                        self.goal = Goal::None;
                    }
                }
                // out of sight, or gone: where it went is not known
                None => self.goal = Goal::None,
            },
            Goal::Drift { step, until } => {
                let n = until.min(now).saturating_sub(from) as f32;
                self.pos = Vec3::new(self.pos.x + step.x * n, self.pos.y, self.pos.z + step.z * n);
                if now >= until {
                    self.goal = Goal::None;
                }
            }
        }
    }

    /// Up to `reach` metres towards `to`, not nearer than `stop`. `true`: it is there.
    fn walk_towards(&mut self, to: Vec3, reach: f32, stop: f32) -> bool {
        let left = flat(self.pos, to);
        let go = (left - stop).max(0.0).min(reach);
        if go > 0.0 && left > 0.0 {
            let k = go / left;
            self.pos = Vec3::new(
                self.pos.x + (to.x - self.pos.x) * k,
                self.pos.y + (to.y - self.pos.y) * k,
                self.pos.z + (to.z - self.pos.z) * k,
            );
        }
        left - go <= stop + 0.001
    }
}

fn vec3(p: pb::Vec3) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

/// The distance on the ground.
pub(super) fn flat(a: Vec3, b: Vec3) -> f32 {
    (a.x - b.x).hypot(a.z - b.z)
}

/// How near the server lets a walker come to an object (`IsRangeObj`): `range` (0 counts as 1) and 0.8 of both bodies.
pub(super) fn stop_distance(a_radius: f32, b_radius: f32, range: f32) -> f32 {
    0.8 * (a_radius + b_radius) + if range == 0.0 { 1.0 } else { range }
}

/// What a tracked mover is.
#[derive(Clone, Debug)]
enum Kind {
    Monster {
        prop: u32,
        level: u32,
        aggressive: bool,
        fighting: Option<ObjId>,
    },
    Player {
        character: CharacterId,
        name: String,
        level: u32,
        dead: bool,
    },
}

#[derive(Clone, Debug)]
struct Mover {
    track: Track,
    kind: Kind,
}

/// The bot's own position and pools as the server had them at the start of tick `tick`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fix {
    pub tick: u64,
    pub pos: Vec3,
}

/// What happened, for the pending actions ([`super::act`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Note {
    /// The bot's hit (or miss) on this object was resolved.
    Hit(u32),
    /// This object died.
    Died(u32),
    /// This object is out of sight or no more.
    Gone(u32),
    /// The bot got this item (`ItemProp` id).
    Got(u32),
    /// Its penya changed.
    Gold,
    /// This stack of the bag was used, worn or taken off.
    Used(u32),
    /// Its stats were told anew.
    Stats,
    /// It was revived.
    Revived,
    /// The server put it somewhere else.
    Moved,
    /// The server showed it a text (its id).
    Text(u32),
}

/// The folded messages of one stay in the world.
pub(super) struct Eyes {
    data: Arc<GameData>,
    bounds: Option<Arc<ModelBounds>>,
    movers: BTreeMap<u32, Mover>,
    items: BTreeMap<u32, GroundItem>,
    bag: BTreeMap<u32, BagItem>,
    /// The bot's body radius.
    pub radius: f32,
    /// The newest known position of the bot.
    pub fix: Fix,
    /// The tick of the last fix that differed from the one before it.
    pub moved_at: u64,
    /// The tick of the look before this one.
    pub before: u64,
    /// What happened since [`Eyes::take_notes`].
    notes: Vec<Note>,
    /// What the brain sees.
    pub view: BotView,
}

impl Eyes {
    /// Starts from the bot's own spawn; `None` when the message is not complete.
    pub fn new(
        data: Arc<GameData>,
        bounds: Option<Arc<ModelBounds>>,
        world: WorldId,
        tick: u64,
        id: u32,
        spawn: &pb::SpawnSelf,
    ) -> Option<Self> {
        let (obj, mover) = (spawn.obj.as_ref()?, spawn.mover.as_ref()?);
        let (public, own) = (spawn.player.as_ref()?, spawn.self_.as_ref()?);
        let pos = vec3(obj.pos?);
        let gauge = |now| Gauge { now, max: now };
        let mut eyes = Self {
            data,
            bounds,
            movers: BTreeMap::new(),
            items: BTreeMap::new(),
            bag: bag_of(own.inventory.as_ref()),
            radius: player_radius(obj.scale_x100),
            fix: Fix { tick, pos },
            moved_at: tick,
            before: tick,
            notes: Vec::new(),
            view: BotView {
                tick,
                me: Me {
                    id: ObjId(id),
                    place: place(world, pos),
                    y: pos.y,
                    dead: mover.hp <= 0,
                    sitting: false, // (#178)
                    hp: gauge(mover.hp),
                    mp: gauge(own.mp),
                    fp: gauge(own.fp),
                    level: public.level,
                    // not filled yet, as `sitting`, `npcs` and `BagItem::part`: the next piece does that (#178)
                    job: JOB_VAGRANT,
                    skills: Vec::new(),
                    skill_points: 0,
                    buffs: Vec::new(),
                    exp: own.exp,
                    exp_stopped: public.mode & EXPUP_STOP_MODE != 0,
                    stats: Stats {
                        str: public.str,
                        sta: public.sta,
                        dex: public.dex,
                        int: public.int,
                    },
                    stat_points: count(own.remain_gp),
                    gold: own.gold,
                    bag: Vec::new(),
                },
                monsters: Vec::new(),
                npcs: Vec::new(), // (#178)
                players: Vec::new(),
                items: Vec::new(),
                pending: Vec::new(),
                ended: Vec::new(),
            },
        };
        eyes.show_bag();
        Some(eyes)
    }

    /// Arrived in another world: what the actions have to hear and what the brain has not seen yet comes along.
    pub fn go_on_from(&mut self, old: Eyes) {
        self.notes = old.notes;
        self.view.ended = old.view.ended;
        self.view.pending = old.view.pending;
    }

    fn me(&self) -> u32 {
        self.view.me.id.0
    }

    /// The notes since the last call.
    pub fn take_notes(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.notes)
    }

    /// Position and body radius of a living monster or a player in sight.
    pub fn mover(&self, id: ObjId) -> Option<(Vec3, f32)> {
        self.movers
            .get(&id.0)
            .map(|m| (m.track.pos, m.track.radius))
    }

    /// `id` is a living monster in sight.
    pub fn is_monster(&self, id: ObjId) -> bool {
        self.movers
            .get(&id.0)
            .is_some_and(|m| matches!(m.kind, Kind::Monster { .. }))
    }

    /// The item on the ground `id`.
    pub fn item(&self, id: ObjId) -> Option<GroundItem> {
        self.items.get(&id.0).copied()
    }

    /// The stack `storage_id` of the bag.
    pub fn held(&self, storage_id: u32) -> Option<BagItem> {
        self.bag.get(&storage_id).copied()
    }

    /// The server's answer to "where am I".
    pub fn fixed(&mut self, tick: u64, d: &EntityDetail) {
        let pos = Vec3::new(d.x, d.y, d.z);
        if flat(pos, self.fix.pos) > STILL_M {
            self.moved_at = tick;
        }
        self.fix = Fix { tick, pos };
        let me = &mut self.view.me;
        me.place = place(WorldId(d.world), pos);
        me.y = pos.y;
        me.hp = pool(d.hp, d.hp_max);
        me.mp = pool(d.mp, d.mp_max);
        me.fp = pool(d.fp, d.fp_max);
    }

    /// The bot was put at `pos` by the server.
    fn put(&mut self, tick: u64, world: WorldId, pos: Vec3) {
        self.fix = Fix { tick, pos };
        self.moved_at = tick;
        self.view.me.place = place(world, pos);
        self.view.me.y = pos.y;
        self.notes.push(Note::Moved);
    }

    /// Takes in one message about object `id`, sent in tick `tick`.
    pub fn fold(&mut self, tick: u64, id: u32, msg: Msg) {
        // messages about the receiver alone carry no object id
        let mine = id == 0 || id == self.me();
        match msg {
            Msg::SpawnNpc(s) => self.spawn_npc(tick, id, &s),
            Msg::SpawnPlayer(s) => self.spawn_player(tick, id, *s),
            Msg::SpawnItem(s) => {
                if let (Some(o), Some(it)) = (&s.obj, &s.item)
                    && let Some(p) = o.pos
                {
                    let at = place(self.view.me.place.world, vec3(p));
                    self.items.insert(
                        id,
                        GroundItem {
                            id: ObjId(id),
                            item: it.item_id,
                            place: at,
                        },
                    );
                }
            }
            Msg::DelObj(_) => {
                self.forget(id);
                self.items.remove(&id);
                self.notes.push(Note::Gone(id));
            }
            // another world (its `SpawnSelf` follows): nothing seen so far is there
            Msg::Replace(r) => {
                for id in self.movers.keys().chain(self.items.keys()) {
                    self.notes.push(Note::Gone(*id));
                }
                self.movers.clear();
                self.items.clear();
                self.put(tick, WorldId(r.world_id), r.pos.map_or(self.fix.pos, vec3));
            }
            Msg::SetPos(s) if mine => {
                if let Some(p) = s.pos {
                    self.put(tick, self.view.me.place.world, vec3(p));
                }
            }
            Msg::Damage(d) => self.damage(id, &d),
            Msg::MoverDeath(_) => {
                self.notes.push(Note::Died(id));
                if mine {
                    self.view.me.dead = true;
                    self.view.me.hp.now = 0;
                } else if self.is_monster(ObjId(id)) {
                    self.forget(id);
                } else {
                    self.player_dead(id, true);
                }
            }
            Msg::RevivalNtf(_) | Msg::RevivalToLodestarNtf(_) | Msg::Resurrection(_) => {
                if mine {
                    self.view.me.dead = false;
                    self.notes.push(Note::Revived);
                } else {
                    self.player_dead(id, false);
                }
            }
            Msg::SetPointParam(p) if mine => self.point(p.dst, p.value),
            Msg::SetExperience(x) if mine => {
                self.view.me.exp = x.exp;
                self.view.me.level = x.level;
            }
            Msg::SetLevel(l) => {
                if let Some(Mover {
                    kind: Kind::Player { level, .. },
                    ..
                }) = self.movers.get_mut(&id)
                {
                    *level = l.level;
                }
            }
            Msg::SetGrowthLearningPoint(g) if mine => {
                self.view.me.stat_points = count(g.remain_gp);
            }
            Msg::SetState(s) if mine => {
                self.view.me.stats = Stats {
                    str: count(s.str),
                    sta: count(s.sta),
                    dex: count(s.dex),
                    int: count(s.int),
                };
                self.view.me.stat_points = count(s.remain_gp);
                self.notes.push(Note::Stats);
            }
            Msg::ModifyMode(m) if mine => {
                self.view.me.exp_stopped = m.mode & EXPUP_STOP_MODE != 0;
            }
            Msg::CreateItem(c) if mine => self.create_item(&c),
            Msg::UpdateItem(u) if mine => {
                if matches!(u.param, UI_NUM | UI_COOLTIME) {
                    match i32::try_from(u.value) {
                        Ok(n) if n > 0 => {
                            if let Some(b) = self.bag.get_mut(&u.obj_id) {
                                b.count = u.value;
                            }
                        }
                        _ => {
                            self.bag.remove(&u.obj_id);
                        }
                    }
                    self.show_bag();
                }
                self.notes.push(Note::Used(u.obj_id));
            }
            Msg::DoEquipNtf(d) if mine => {
                if let Some(b) = self.bag.get_mut(&d.obj_id) {
                    b.worn = d.equip;
                }
                self.show_bag();
                self.notes.push(Note::Used(d.obj_id));
            }
            Msg::DefinedText(t) => {
                if let Ok(tid) = u32::try_from(t.tid) {
                    self.notes.push(Note::Text(tid));
                }
            }
            other => {
                if let Some(m) = self.movers.get_mut(&id) {
                    movement(&mut m.track, &other);
                }
            }
        }
    }

    fn spawn_npc(&mut self, tick: u64, id: u32, s: &pb::SpawnNpc) {
        self.forget(id); // a spawn of a known id replaces it
        let (Some(obj), Some(mover), Some(npc)) = (&s.obj, &s.mover, &s.npc) else {
            return;
        };
        let (Some(pos), Some(prop)) = (obj.pos, self.data.mover(obj.index)) else {
            return;
        };
        // townspeople have a character key; the rest that is no monster tells by its AI
        let monster = npc.character_key.is_empty()
            && !matches!(
                prop.ai,
                AII_NONE | AII_MOVER | AII_HUMAN | AII_PET | AII_EGG
            );
        if !monster || mover.hp <= 0 {
            return;
        }
        // upstream halves the speed of the common monster AI (`construct.rs`, `sim_params`)
        let base = if prop.ai == AII_MONSTER {
            prop.speed / 2.0
        } else {
            prop.speed
        };
        let scale = obj.scale_x100 as f32 / 100.0;
        let body = self
            .bounds
            .as_ref()
            .zip(self.data.models.model_file(OT_MOVER, obj.index))
            .and_then(|(b, file)| b.get(&format!("model/{}", file.to_ascii_lowercase())))
            .unwrap_or(SimMoverParams::default_for(MoverKind::Monster).bounds);
        let mut track = Track::new(
            vec3(pos),
            tick * FRAMES_PER_TICK,
            base,
            radius(&body, scale),
        );
        track.factor = npc.speed_factor;
        track.walks = mover.state_flag & OBJSTAF_WALK != 0;
        speed_params(&mut track, mover);
        let kind = Kind::Monster {
            prop: obj.index,
            level: prop.level,
            aggressive: npc.active_attack,
            fighting: None,
        };
        self.movers.insert(id, Mover { track, kind });
    }

    fn spawn_player(&mut self, tick: u64, id: u32, s: pb::SpawnPlayer) {
        self.forget(id);
        let (Some(obj), Some(mover), Some(public)) = (&s.obj, &s.mover, s.player) else {
            return;
        };
        let Some(pos) = obj.pos else { return };
        let base = self.data.mover(obj.index).map_or(
            SimMoverParams::default_for(MoverKind::Player).base_speed,
            |p| p.speed,
        );
        let mut track = Track::new(
            vec3(pos),
            tick * FRAMES_PER_TICK,
            base,
            player_radius(obj.scale_x100),
        );
        track.walks = mover.state_flag & OBJSTAF_WALK != 0;
        speed_params(&mut track, mover);
        let kind = Kind::Player {
            character: CharacterId(public.id_player),
            name: public.name,
            level: public.level,
            dead: mover.hp <= 0,
        };
        self.movers.insert(id, Mover { track, kind });
    }

    /// Object `id` is out of sight; a monster that fought it fights nobody the bot can see.
    fn forget(&mut self, id: u32) {
        if self.movers.remove(&id).is_none() {
            return;
        }
        for m in self.movers.values_mut() {
            if let Kind::Monster { fighting, .. } = &mut m.kind
                && *fighting == Some(ObjId(id))
            {
                *fighting = None;
            }
        }
    }

    fn player_dead(&mut self, id: u32, is: bool) {
        if let Some(m) = self.movers.get_mut(&id)
            && let Kind::Player { dead, .. } = &mut m.kind
        {
            *dead = is;
            m.track.goal = Goal::None;
        }
    }

    fn is_player(&self, id: u32) -> bool {
        id == self.me()
            || self
                .movers
                .get(&id)
                .is_some_and(|m| matches!(m.kind, Kind::Player { .. }))
    }

    /// A hit or a miss on `defender`.
    fn damage(&mut self, defender: u32, d: &pb::Damage) {
        if defender == self.me() {
            self.view.me.hp.now = d.hp_after;
        }
        if d.attacker == self.me() {
            self.notes.push(Note::Hit(defender));
        }
        for (monster, player) in [(defender, d.attacker), (d.attacker, defender)] {
            if self.is_player(player)
                && let Some(Mover {
                    kind: Kind::Monster { fighting, .. },
                    ..
                }) = self.movers.get_mut(&monster)
            {
                *fighting = Some(ObjId(player));
            }
        }
        // knocked into the air: it lands somewhere else, and its next keyframe says where
        if let (Some(p), Some(m)) = (d.defender_pos, self.movers.get_mut(&defender)) {
            m.track.place_at(Some(p), d.server_frame);
            m.track.goal = Goal::None;
        }
    }

    fn point(&mut self, dst: i32, value: i32) {
        let me = &mut self.view.me;
        match u32::try_from(dst) {
            Ok(DST_HP) => me.hp.now = value,
            Ok(DST_MP) => me.mp.now = value,
            Ok(DST_FP) => me.fp.now = value,
            Ok(DST_GOLD) => {
                me.gold = count(value);
                self.notes.push(Note::Gold);
            }
            _ => {}
        }
    }

    /// New or grown stacks: each count is the stack's new total.
    fn create_item(&mut self, c: &pb::CreateItem) {
        let Some(it) = &c.item else { return };
        for (i, &id) in c.obj_ids.iter().enumerate() {
            let n = c.nums.get(i).copied().unwrap_or(1).max(1);
            let worn = self
                .bag
                .get(&id)
                .is_some_and(|b| b.item == it.item_id && b.worn);
            self.bag.insert(
                id,
                BagItem {
                    storage_id: id,
                    item: it.item_id,
                    count: count(n),
                    worn,
                    part: None, // (#178)
                },
            );
        }
        self.notes.push(Note::Got(it.item_id));
        self.show_bag();
    }

    fn show_bag(&mut self) {
        self.view.me.bag.clear();
        self.view.me.bag.extend(self.bag.values().copied());
    }

    /// Everything in sight as it is at the start of frame `now` (tick `tick` was the last one started).
    pub fn look(&mut self, tick: u64, now: u64) {
        if tick > self.view.tick {
            self.before = self.view.tick;
        }
        self.view.tick = tick;
        let me = (self.fix.pos, self.radius);
        let mut chased: Vec<(u32, Option<(Vec3, f32)>)> = Vec::new();
        for (id, m) in &self.movers {
            if let Goal::Mover { id: to, .. } = m.track.goal {
                let at = if to == self.me() {
                    Some(me)
                } else {
                    self.mover(ObjId(to))
                };
                chased.push((*id, at));
            }
        }
        let mut chased = chased.into_iter().peekable();
        let world = self.view.me.place.world;
        self.view.monsters.clear();
        self.view.players.clear();
        for (id, m) in &mut self.movers {
            let target = chased.next_if(|(c, _)| c == id).and_then(|(_, at)| at);
            m.track.advance(now, target);
            let at = place(world, m.track.pos);
            match &m.kind {
                Kind::Monster {
                    prop,
                    level,
                    aggressive,
                    fighting,
                } => self.view.monsters.push(Monster {
                    id: ObjId(*id),
                    kind: *prop,
                    level: *level,
                    place: at,
                    aggressive: *aggressive,
                    fighting: *fighting,
                }),
                Kind::Player {
                    character,
                    name,
                    level,
                    dead,
                } => self.view.players.push(Player {
                    id: ObjId(*id),
                    character: *character,
                    name: name.clone(),
                    level: *level,
                    place: at,
                    dead: *dead,
                }),
            }
        }
        self.view.items.clear();
        self.view.items.extend(self.items.values().copied());
    }
}

/// One message about how a mover moves.
fn movement(t: &mut Track, msg: &Msg) {
    match msg {
        Msg::DestPosNtf(n) => {
            t.stamp(n.stamp.as_ref());
            t.go(n.pos.map_or(Goal::None, |p| Goal::Point(vec3(p))));
        }
        Msg::SetDestObjNtf(n) => {
            t.stamp(n.stamp.as_ref());
            t.go(Goal::Mover {
                id: n.target_obj_id,
                range: n.range,
            });
        }
        // both leave it standing where it is
        Msg::DestAngle(n) => {
            t.stamp(n.stamp.as_ref());
            t.go(Goal::None);
        }
        Msg::SetMovePattern(n) => {
            t.stamp(n.stamp.as_ref());
            t.go(Goal::None);
        }
        Msg::SetPos(n) => {
            t.stamp(n.stamp.as_ref());
            let frame = t.frame;
            t.place_at(n.pos, frame);
            t.go(Goal::None);
        }
        Msg::SetSpeedFactor(n) => {
            t.stamp(n.stamp.as_ref());
            t.factor = n.factor;
        }
        Msg::MoverKeyframe(k) => {
            t.place_at(k.pos, k.server_frame);
            if k.state & OBJSTA_ATK_ALL != 0 {
                // it goes on to its goal afterwards
                t.held_until = t.held_until.max(k.server_frame + SWINGS_ON);
            } else if k.state & OBJSTA_MOVE_ALL == OBJSTA_FMOVE {
                t.held_until = t.held_until.min(k.server_frame);
                // on its way, but its goal is not known (it chases somebody out of the bot's sight)
                if t.goal == Goal::None {
                    let v = t.speed();
                    let step = angle_to_vector_xz(k.angle, v);
                    t.go(Goal::Drift {
                        step,
                        until: k.server_frame + KEYFRAME_FRAMES,
                    });
                }
            } else if k.server_frame >= t.goal_since.max(t.held_until) + INTENT_SETTLES {
                t.goal = Goal::None;
            }
        }
        Msg::MoverStateNtf(n) => {
            t.place_at(n.pos, n.server_frame);
            t.walks = n.state_flags & OBJSTAF_WALK != 0;
            t.acts(n.state, n.server_frame);
            let goal = match n.delta {
                Some(d) if n.state & OBJSTA_MOVE_ALL == OBJSTA_FMOVE => Goal::Drift {
                    step: vec3(d),
                    until: n.server_frame + DRIFT_FRAMES,
                },
                _ => Goal::None,
            };
            t.go(goal);
        }
        Msg::MeleeAttackNtf(n) => t.held_until = n.server_frame + SWING_FRAMES,
        Msg::RangeAttackNtf(n) => t.held_until = n.server_frame + SWING_FRAMES,
        Msg::MagicAttackNtf(n) => t.held_until = n.server_frame + SWING_FRAMES,
        Msg::SpAttack(n) => t.held_until = n.server_frame + SWING_FRAMES,
        Msg::SetDestParam(p) if is_speed(p.dst) => {
            t.adj += p.adj;
            t.rooted |= p.chg != NULL_CHGPARAM;
        }
        Msg::ResetDestParam(p) if is_speed(p.dst) => {
            t.adj -= p.adj;
            t.rooted = false;
        }
        Msg::ResetDestParamSync(p) if is_speed(p.dst) => {
            t.adj = p.total;
            t.rooted = false;
        }
        _ => {}
    }
}

fn is_speed(dst: i32) -> bool {
    u32::try_from(dst) == Ok(DST_SPEED)
}

/// The speed adjustments a mover spawns with.
fn speed_params(t: &mut Track, m: &pb::MoverCommon) {
    if let Some(p) = m.dst_params.iter().find(|p| p.dst == DST_SPEED) {
        t.adj = p.adj;
        t.rooted = p.chg != NULL_CHGPARAM;
    }
}

/// Players keep the default body box, whatever they wear (upstream's `init_mover`).
fn player_radius(scale_x100: u32) -> f32 {
    radius(
        &SimMoverParams::default_for(MoverKind::Player).bounds,
        scale_x100 as f32 / 100.0,
    )
}

fn place(world: WorldId, p: Vec3) -> Place {
    Place {
        world,
        x: p.x,
        z: p.z,
    }
}

fn count(n: i32) -> u32 {
    u32::try_from(n).unwrap_or(0)
}

fn pool(now: u32, max: u32) -> Gauge {
    let n = |v| i32::try_from(v).unwrap_or(i32::MAX);
    Gauge {
        now: n(now),
        max: n(max),
    }
}

/// The bag of a spawn: the last [`MAX_HUMAN_PARTS`] slots are what is worn.
fn bag_of(inv: Option<&pb::ItemContainer>) -> BTreeMap<u32, BagItem> {
    let Some(inv) = inv else {
        return BTreeMap::new();
    };
    let worn_from = inv.index.len().saturating_sub(MAX_HUMAN_PARTS);
    inv.items
        .iter()
        .map(|it| {
            let slot = inv
                .index
                .iter()
                .position(|&s| u32::try_from(s) == Ok(it.obj_id));
            let b = BagItem {
                storage_id: it.obj_id,
                item: it.item_id,
                count: count(it.num.max(1)),
                worn: slot.is_some_and(|s| s >= worn_from),
                part: None, // (#178)
            };
            (it.obj_id, b)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Vec3 {
        Vec3::new(x, 0.0, 0.0)
    }

    fn track() -> Track {
        Track::new(at(0.0), 100, 0.1, 0.5)
    }

    #[test]
    fn a_walker_goes_at_its_speed_and_stops_at_its_goal() {
        let mut t = track();
        t.go(Goal::Point(at(3.0)));
        t.advance(110, None);
        assert!((t.pos.x - 1.0).abs() < 1e-4, "10 frames: {}", t.pos.x);
        t.factor = 2.0;
        t.advance(115, None);
        assert!((t.pos.x - 2.0).abs() < 1e-4, "5 frames twice as fast");
        t.advance(500, None);
        assert!((t.pos.x - 3.0).abs() < 1e-4, "past its goal: {}", t.pos.x);
        assert_eq!(t.goal, Goal::None);
    }

    /// A stack that is eaten up is gone from the bag, whichever message tells it. Else the bot goes on eating nothing.
    #[test]
    fn a_stack_counts_down_to_nothing() {
        let spawn = pb::SpawnSelf {
            obj: Some(pb::ObjCommon {
                pos: Some(pb::Vec3::default()),
                ..Default::default()
            }),
            mover: Some(Default::default()),
            player: Some(Default::default()),
            self_: Some(Default::default()),
            ..Default::default()
        };
        let me = 7;
        for param in [UI_NUM, UI_COOLTIME] {
            let mut eyes = Eyes::new(Arc::default(), None, WorldId(1), 1, me, &spawn).unwrap();
            eyes.bag.insert(
                3,
                BagItem {
                    storage_id: 3,
                    item: 50,
                    count: 2,
                    worn: false,
                    part: None,
                },
            );
            eyes.show_bag();
            let mut left = |param, value| {
                let told = pb::UpdateItem {
                    obj_id: 3,
                    param,
                    value,
                    ..Default::default()
                };
                eyes.fold(2, me, Msg::UpdateItem(told));
                let bag = &eyes.view.me.bag;
                bag.iter().map(|b| b.count).collect::<Vec<_>>()
            };
            // another value of the item (its endurance) is no count
            assert_eq!(left(1, 9), [2]);
            assert_eq!(left(param, 1), [1], "param {param}");
            assert_eq!(left(param, 0), [0; 0], "param {param}");
        }
    }

    #[test]
    fn a_swing_holds_until_a_message_shows_it_is_over() {
        let swing = Msg::MeleeAttackNtf(pb::MeleeAttackNtf {
            server_frame: 100,
            ..Default::default()
        });
        let walk = |start_state| {
            Msg::DestPosNtf(pb::DestPosNtf {
                pos: Some(pb::Vec3 {
                    x: 3.0,
                    y: 0.0,
                    z: 0.0,
                }),
                forward: true,
                stamp: Some(pb::IntentStamp {
                    server_frame: 120,
                    start_pos: Some(pb::Vec3 {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    }),
                    start_state,
                    ..Default::default()
                }),
            })
        };
        let keys = Msg::MoverStateNtf(pb::MoverStateNtf {
            pos: Some(pb::Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            }),
            delta: Some(pb::Vec3 {
                x: 0.1,
                y: 0.0,
                z: 0.0,
            }),
            state: OBJSTA_FMOVE,
            server_frame: 120,
            ..Default::default()
        });
        // still swinging (`ATK1`), standing, running on the keys
        for (next, x) in [(walk(0x0001_0001), 0.0), (walk(1), 1.0), (keys, 1.0)] {
            let mut t = track();
            movement(&mut t, &swing);
            movement(&mut t, &next);
            t.advance(130, None);
            assert!((t.pos.x - x).abs() < 1e-4, "{next:?}: {}", t.pos.x);
        }
    }

    #[test]
    fn a_chaser_stops_at_the_servers_range() {
        let mut t = track();
        t.go(Goal::Mover { id: 1, range: 0.0 });
        t.advance(1000, Some((at(10.0), 0.5)));
        // 1 m (range 0) and 0.8 of both radii
        assert!((t.pos.x - 8.2).abs() < 1e-3, "{}", t.pos.x);
    }

    #[test]
    fn a_player_on_its_keys_is_followed_for_a_while_only() {
        let mut t = track();
        t.go(Goal::Drift {
            step: at(0.1),
            until: 137,
        });
        t.advance(120, None);
        t.advance(400, None);
        assert!((t.pos.x - 3.7).abs() < 1e-3, "{}", t.pos.x);
    }
}
