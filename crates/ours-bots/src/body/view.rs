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
//!
//! **What the server does not tell** and is worked out here: that a hit made the bot stand up, when it has got up by
//! itself, and when a cast is over ([`CastClock`]).

use crate::types::{
    BagItem, Buff, BuffKind, Finish, Gauge, GroundItem, Me, Monster, Npc, Place, Player, Skill,
    Stats, View as BotView,
};
use flyff_common::defs::attribute::KT_MAGIC;
use flyff_common::defs::attribute::{
    CHS_STUN, DST_CHRSTATE, DST_FP, DST_GOLD, DST_HP, DST_MP, DST_SPEED,
};
use flyff_common::defs::itemkind::IK2_TEXT;
use flyff_common::defs::neuz::{
    AII_EGG, AII_HUMAN, AII_MONSTER, AII_MOVER, AII_NONE, AII_PET, PARTS_LWEAPON, PARTS_RWEAPON,
};
use flyff_common::defs::obj::MI_MALE;
use flyff_common::defs::skill::SI_BLD_DOUBLESW_SILENTSTRIKE;
use flyff_common::math::Vec3;
use flyff_common::{CharacterId, ObjId, WorldId};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_game::admin::events::EntityDetail;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use flyff_rules::combat::AtkFlags;
use flyff_rules::consts::job::{JTYPE_HERO, JTYPE_MASTER};
use flyff_rules::consts::{EXPUP_STOP_MODE, MAX_HUMAN_PARTS, NULL_CHGPARAM, NULL_ID};
use flyff_sim::anim::motion_table::{ModelKey, MotionTable};
use flyff_sim::bounds::{ModelBounds, radius};
use flyff_sim::mover::SimMoverParams;
use flyff_sim::num::{angle_to_vector_xz, trunc3};
use flyff_sim::types::defs::OT_MOVER;
use flyff_sim::types::{
    MA_HIT, MoverKind, OBJMSG_SITDOWN, OBJMSG_STANDUP, OBJSTA_ATK_ALL, OBJSTA_FMOVE,
    OBJSTA_MOVE_ALL, OBJSTAF_SIT, OBJSTAF_WALK,
};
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
const TICKS_A_SECOND: u64 = 15;
/// The server's number for a cash item with a fixed end; its level is the seconds left.
const BUFF_ITEM2: u32 = 3;
/// `UpdateItem.param` for a count.
const UI_NUM: i32 = 0;
/// The same when the item has a cooldown, which begins with it: every meal is told so.
const UI_COOLTIME: i32 = 8;
/// The same for what a [`Finish`] tells: the upgrade, the element's level, the element, the number of sockets, and the card in
/// one of them (`socket | card << 16`).
const UI_AO: i32 = 3;
const UI_RAO: i32 = 4;
const UI_IR: i32 = 5;
const UI_PIERCING_SIZE: i32 = 6;
const UI_PIERCING: i32 = 7;
/// The server keeps no more sockets than this, whatever it is told.
const MAX_SOCKETS: usize = 10;

/// Ticks a player takes to get up: its animation (`MTI_GETUP`) is 19 long for a man and 23 for a woman, and the server
/// tells only its start.
const GETUP_TICKS: u64 = 24;
/// The longest animations of the skills of the first and second jobs, in frames: a melee skill, and the beginning and
/// the end of a spell. For a body without the motion table ([`super::Parts::with_motions`]).
const MELEE_SKILL_FRAMES: f32 = 136.0;
const SPELL_FRAMES: (f32, f32) = (52.0, 80.0);

/// When a cast that has begun is over. The server plays the skill's animation and lets the bot do nothing else
/// meanwhile, and does not say when it is through (`process_melee_skill`, `process_casting` and `process_magic_skill` in
/// `flyff_sim::act::state_ground`). A swing or shot that is asked for too early is lost: it goes into a queue, and the
/// end of a skill does not start what is in there.
pub(super) struct CastClock<'a> {
    pub data: &'a GameData,
    pub motions: Option<&'a MotionTable>,
    /// Which animations: a man's or a woman's.
    pub model: u32,
}

impl CastClock<'_> {
    /// The frames until the animation `mti` has gone through `part` of itself, at `speed`.
    fn frames(&self, mti: u32, part: f32, speed: f32) -> Option<f32> {
        let motions = self.motions?;
        let model = ModelKey {
            ot: OT_MOVER,
            index: self.model,
        };
        let clip = motions.clip(motions.resolve(model, mti)?)?;
        let step = trunc3(clip.per_slerp_raw) * speed;
        (step > 0.0).then(|| (clip.frames as f32 * part / step).ceil())
    }

    /// The first tick in which the bot is free again. `ticks`: the casting time.
    pub fn over(&self, c: &pb::UseSkillNtf) -> u64 {
        let prop = self.data.skill(c.skill_id);
        let motion = prop.map_or(NULL_ID, |p| p.use_motion);
        let speed = if c.ani_speed > 0.0 { c.ani_speed } else { 1.0 };
        let frames = if prop.is_some_and(|p| p.skill_type == KT_MAGIC) {
            let cast = c.casting_time.max(0) as f32 * FRAMES_PER_TICK as f32;
            let (first, last) = SPELL_FRAMES;
            // without a casting time only the last of the three animations is played
            let begin = if cast > 0.0 {
                self.frames(motion, 1.0, speed)
                    .unwrap_or(first / speed)
                    .max(cast)
            } else {
                0.0
            };
            begin
                + self
                    .frames(motion.wrapping_add(2), 1.0, speed)
                    .unwrap_or(last / speed)
        } else {
            // the server ends a melee skill at 65 % of its animation, all but this one
            let part = if c.skill_id == SI_BLD_DOUBLESW_SILENTSTRIKE {
                1.0
            } else {
                0.65
            };
            self.frames(motion, part, speed)
                .unwrap_or(MELEE_SKILL_FRAMES / speed)
        };
        // a frame or two go by between the animations
        c.server_frame.div_ceil(FRAMES_PER_TICK) + (frames as u64 + 2).div_ceil(FRAMES_PER_TICK)
    }
}

/// How long one cast of `skill` takes, in ticks, and how many hits its animation lands. `casting_ms`: its casting time.
/// `None`: the table does not know the animation. (A man's; a woman's differ by a tick or so.)
pub fn cast_of(
    data: &GameData,
    motions: &MotionTable,
    skill: u32,
    casting_ms: u32,
) -> Option<(u64, u32)> {
    let clock = CastClock {
        data,
        motions: Some(motions),
        model: MI_MALE,
    };
    let prop = data.skill(skill)?;
    let magic = prop.skill_type == KT_MAGIC;
    // a spell hits in the last of its three animations, a melee skill before the server cuts its one short
    let (motion, part) = if magic {
        (prop.use_motion.wrapping_add(2), 1.0)
    } else {
        (prop.use_motion, 0.65)
    };
    let model = ModelKey::new(OT_MOVER, MI_MALE);
    let clip = motions.clip(motions.resolve(model, motion)?)?;
    let end = clip.frames as f32 * part;
    let hits = clip
        .attrs
        .iter()
        .filter(|a| a.flags & MA_HIT != 0 && a.frame <= end);
    let casting = if casting_ms == NULL_ID { 0 } else { casting_ms };
    let ticks = clock.over(&pb::UseSkillNtf {
        skill_id: skill,
        casting_time: i32::try_from(u64::from(casting) * TICKS_A_SECOND / 1000).unwrap_or(0),
        ani_speed: 1.0,
        ..Default::default()
    });
    Some((ticks, u32::try_from(hits.count()).unwrap_or(1)))
}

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
    /// The bot's swing at this object hit or missed. Not its shots, skills and what a poison does later.
    Hit(u32),
    /// The bot's arrow or its wand's bolt flies at this object. Not the shots of its skills.
    Shot(u32),
    /// A skill of the bot began; it is busy until this tick.
    Cast(u64),
    /// The server refused the skill (why, a text says, if anything).
    NoCast,
    /// The bot begins to sit down or stand up (`OBJMSG_SITDOWN`, `OBJMSG_STANDUP`), or may not (0).
    Motion(u32),
    /// The window of this shopkeeper is open ([`Eyes::ware`]).
    Shop(u32),
    /// This object died.
    Died(u32),
    /// This object is out of sight or no more.
    Gone(u32),
    /// The bot got so many of this item (`ItemProp` id).
    Got(u32, u32),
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

/// An entry of an open shop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ware {
    pub tab: i32,
    pub obj_id: u32,
    pub item: u32,
    /// The server sells no more than this at once.
    pub stack: u32,
}

/// The folded messages of one stay in the world.
pub(super) struct Eyes {
    data: Arc<GameData>,
    bounds: Option<Arc<ModelBounds>>,
    movers: BTreeMap<u32, Mover>,
    npcs: BTreeMap<u32, Npc>,
    items: BTreeMap<u32, GroundItem>,
    bag: BTreeMap<u32, BagItem>,
    /// The sockets of those items of the bag that have any: which card is in each, 0 for none.
    sockets: BTreeMap<u32, Vec<u32>>,
    /// The 45 skill slots as the server has them; `NULL_ID`: an empty one. Requests name the slot.
    slots: Vec<Skill>,
    /// On its way up from its seat, standing at this tick.
    up_at: Option<u64>,
    /// How long the server said it would be stunned ([`Eyes::stunned`]).
    stunned_until: u64,
    /// What the last shop that opened sells.
    wares: Vec<Ware>,
    motions: Option<Arc<MotionTable>>,
    /// The bot's model (`MoverProp` id).
    model: u32,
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
        (bounds, motions): (Option<Arc<ModelBounds>>, Option<Arc<MotionTable>>),
        world: WorldId,
        tick: u64,
        id: u32,
        spawn: &pb::SpawnSelf,
    ) -> Option<Self> {
        let (obj, mover) = (spawn.obj.as_ref()?, spawn.mover.as_ref()?);
        let (public, own) = (spawn.player.as_ref()?, spawn.self_.as_ref()?);
        let pos = vec3(obj.pos?);
        let gauge = |now| Gauge { now, max: now };
        let bag = bag_of(&data, own.inventory.as_ref());
        let items = own.inventory.iter().flat_map(|c| &c.items);
        let sockets = items.map(|i| (i.obj_id, sockets_of(i).to_vec()));
        let sockets = sockets.filter(|(_, s)| !s.is_empty()).collect();
        let mut eyes = Self {
            data,
            bounds,
            movers: BTreeMap::new(),
            npcs: BTreeMap::new(),
            slots: slots_of(&own.job_skills),
            up_at: None,
            stunned_until: 0,
            wares: Vec::new(),
            motions,
            model: obj.index,
            items: BTreeMap::new(),
            bag,
            sockets,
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
                    sitting: mover.state_flag & OBJSTAF_SIT != 0,
                    hp: gauge(mover.hp),
                    mp: gauge(own.mp),
                    fp: gauge(own.fp),
                    level: public.level,
                    job: public.job,
                    skills: Vec::new(),
                    skill_points: count(own.skill_point),
                    buffs: spawn.buffs.iter().map(|b| buff_of(tick, b)).collect(),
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
                npcs: Vec::new(),
                players: Vec::new(),
                items: Vec::new(),
                pending: Vec::new(),
                ended: Vec::new(),
            },
        };
        eyes.show_bag();
        eyes.show_skills();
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

    /// The shopkeeper or other townsperson `id`, in sight.
    pub fn npc(&self, id: ObjId) -> Option<&Npc> {
        self.npcs.get(&id.0)
    }

    /// The loaded data.
    pub fn data(&self) -> &GameData {
        &self.data
    }

    /// It sits and stays seated: it is not on its way up.
    pub fn seated(&self) -> bool {
        self.view.me.sitting && self.up_at.is_none()
    }

    /// The slot of a skill of the bot, and its level.
    pub fn slot(&self, skill: u32) -> Option<(usize, u32)> {
        self.slots
            .iter()
            .position(|s| s.skill == skill && skill != NULL_ID)
            .and_then(|i| self.slots.get(i).map(|s| (i, s.level)))
    }

    /// All 45 slots with `skill` at `level`: what the server wants to be told when skill points are spent.
    pub fn slots_with(&self, skill: u32, level: u32) -> Vec<pb::Skill> {
        let raised = |s: &Skill| if s.skill == skill { level } else { s.level };
        self.slots
            .iter()
            .map(|s| pb::Skill {
                skill_id: s.skill,
                level: raised(s),
            })
            .collect()
    }

    /// The entry of the shop that opened last which sells `item`.
    pub fn ware(&self, item: u32) -> Option<Ware> {
        self.wares.iter().find(|w| w.item == item).copied()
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
                self.npcs.remove(&id);
                self.items.remove(&id);
                self.notes.push(Note::Gone(id));
            }
            // another world (its `SpawnSelf` follows): nothing seen so far is there
            Msg::Replace(r) => {
                let seen = self.movers.keys().chain(self.npcs.keys());
                for id in seen.chain(self.items.keys()) {
                    self.notes.push(Note::Gone(*id));
                }
                self.movers.clear();
                self.npcs.clear();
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
                    self.stands();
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
                self.view.me.skill_points = count(x.skill_point);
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
            Msg::JobChanged(j) if mine => {
                self.view.me.job = count(j.job);
                self.slots = slots_of(&j.skills);
                self.show_skills();
            }
            Msg::DoUseSkillPointNtf(s) if mine => {
                self.slots = slots_of(&s.skills);
                self.view.me.skill_points = count(s.skill_point);
                self.show_skills();
            }
            Msg::CmdSetSkillLevel(c) if mine => {
                for s in self.slots.iter_mut().filter(|s| s.skill == c.skill_id) {
                    s.level = c.level;
                }
                self.show_skills();
            }
            // all but the skills of a master and a hero start anew
            Msg::InitSkillPoint(p) if mine => {
                for s in &mut self.slots {
                    let kind = self.data.skill(s.skill).map(|p| p.item_kind1);
                    if !matches!(kind, Some(JTYPE_MASTER | JTYPE_HERO)) {
                        s.level = 0;
                    }
                }
                self.view.me.skill_points = count(p.skill_point);
                self.show_skills();
            }
            Msg::SetSkillState(b) if b.target == self.me() => self.buffed(tick, &b),
            Msg::RemoveSkillInfluence(b) if mine => {
                let gone = (buff_kind(b.buff_type), b.buff_id);
                self.view.me.buffs.retain(|b| (b.kind, b.id) != gone);
            }
            Msg::RemoveAllSkillInfluence(_) if mine => self.view.me.buffs.clear(),
            Msg::SetStun(s) if mine => {
                self.stunned_until = tick + u64::from(s.duration_ms) * TICKS_A_SECOND / 1000;
            }
            Msg::MotionNtf(m) if mine => {
                match m.obj_msg {
                    OBJMSG_SITDOWN => {
                        self.view.me.sitting = true;
                        self.up_at = None;
                    }
                    // asked twice, it does not begin to get up twice
                    OBJMSG_STANDUP if self.view.me.sitting => {
                        self.up_at.get_or_insert(tick + GETUP_TICKS);
                    }
                    _ => {}
                }
                self.notes.push(Note::Motion(m.obj_msg));
            }
            Msg::UseSkillNtf(c) if mine => {
                let clock = CastClock {
                    data: &self.data,
                    motions: self.motions.as_deref(),
                    model: self.model,
                };
                self.notes.push(Note::Cast(clock.over(&c)));
            }
            Msg::ClearUseSkill(_) if mine => self.notes.push(Note::NoCast),
            Msg::ProjectileSpawn(p) if mine && p.skill_id == 0 => {
                self.notes.push(Note::Shot(p.target_obj_id));
            }
            Msg::OpenShopWndNtf(w) => {
                self.wares = wares_of(&w);
                self.notes.push(Note::Shop(id));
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
                            self.sockets.remove(&u.obj_id);
                        }
                    }
                } else {
                    self.finished(&u);
                }
                self.show_bag();
                self.notes.push(Note::Used(u.obj_id));
            }
            Msg::DoEquipNtf(d) if mine => {
                self.worn(&d);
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
        if !npc.character_key.is_empty() {
            let who = Npc {
                id: ObjId(id),
                key: npc.character_key.as_str().into(),
                place: place(self.view.me.place.world, vec3(pos)),
            };
            self.npcs.insert(id, who);
        }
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
            // the server makes a sitting player stand when it is hit, and tells nobody (a miss does no damage)
            if d.damage > 0 {
                self.stands();
            }
        }
        let other = AtkFlags::MAGIC.bits()
            | AtkFlags::RANGE.bits()
            | AtkFlags::MELEESKILL.bits()
            | AtkFlags::MAGICSKILL.bits()
            | AtkFlags::FORCE.bits();
        if d.attacker == self.me() && d.atk_flags & other == 0 {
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

    /// It stands.
    fn stands(&mut self) {
        self.view.me.sitting = false;
        self.up_at = None;
    }

    /// Puts something into the bag.
    #[cfg(test)]
    pub fn give(&mut self, b: BagItem) {
        self.bag.insert(b.storage_id, b);
    }

    /// It is stunned. A skill's stun ends with its buff, up to a second later than was said.
    pub fn stunned(&self) -> bool {
        let stuns = |b: &Buff| {
            let skill = self.data.skill(b.id).filter(|_| b.kind == BuffKind::Skill);
            let Some(p) = skill else {
                return false;
            };
            let add = self.data.add_skill(p.sub_define, b.level);
            (0..2).any(|i| {
                let (dst, adj) = add.map_or((p.dest_param[i], p.adj_param_val[i]), |a| {
                    (a.dest_param[i], a.adj_param_val[i] as i32)
                });
                dst == DST_CHRSTATE && adj as u32 & CHS_STUN != 0
            })
        };
        self.view.tick < self.stunned_until || self.view.me.buffs.iter().any(stuns)
    }

    /// A buff began, or began anew.
    fn buffed(&mut self, tick: u64, b: &pb::SetSkillState) {
        let (kind, id, level) = (buff_kind(b.buff_type), b.buff_id, count(b.level));
        let buffs = &mut self.view.me.buffs;
        let old = buffs.iter_mut().find(|o| (o.kind, o.id) == (kind, id));
        // told also when a weaker one was cast on it, which changes nothing
        if kind == BuffKind::Skill && old.as_ref().is_some_and(|o| o.level > level) {
            return;
        }
        let new = if b.buff_type == BUFF_ITEM2 {
            Buff {
                kind,
                id,
                level: 0,
                until: Some(tick + u64::from(level) * TICKS_A_SECOND),
            }
        } else {
            Buff {
                kind,
                id,
                level,
                until: ends(tick, b.total_ms),
            }
        };
        match old {
            Some(o) => *o = new,
            None => buffs.push(new),
        }
    }

    /// An item of the bag was put on or taken off.
    fn worn(&mut self, d: &pb::DoEquipNtf) {
        let part = u32::try_from(d.part).ok();
        let item = self.bag.get(&d.obj_id).map(|b| b.item);
        let part = part.or_else(|| self.data.item(item?).map(|p| p.parts));
        if let Some(b) = self.bag.get_mut(&d.obj_id) {
            b.worn = d.equip;
            b.part = part.filter(|_| d.equip);
        }
    }

    /// The upgrade, the element or a socket of an item of the bag changed.
    fn finished(&mut self, u: &pb::UpdateItem) {
        let Some(b) = self.bag.get_mut(&u.obj_id) else {
            return;
        };
        let f = &mut b.finish;
        let n = u8::try_from(u.value).unwrap_or(0);
        match u.param {
            UI_AO => f.upgrade = n,
            UI_RAO => f.element_level = n,
            UI_IR if !is_text(&self.data, b.item) => f.element = n,
            UI_PIERCING_SIZE | UI_PIERCING => {
                let all = self.sockets.entry(u.obj_id).or_default();
                let (low, high) = (u.value & 0xFFFF, u.value >> 16);
                if u.param == UI_PIERCING_SIZE {
                    all.resize((u.value as usize).min(MAX_SOCKETS), 0);
                } else if let Some(card) = all.get_mut(low as usize) {
                    *card = high;
                }
                f.cards = cards(all);
            }
            _ => {}
        }
    }

    fn show_skills(&mut self) {
        let known = self.slots.iter().filter(|s| s.skill != NULL_ID);
        self.view.me.skills = known.copied().collect();
    }

    /// New or grown stacks: each count is the stack's new total.
    fn create_item(&mut self, c: &pb::CreateItem) {
        let Some(it) = &c.item else { return };
        let mut got = 0;
        let (finish, sockets) = (finish_of(&self.data, it), sockets_of(it));
        for (i, &id) in c.obj_ids.iter().enumerate() {
            let n = c.nums.get(i).copied().unwrap_or(1).max(1);
            let old = self.bag.get(&id).filter(|b| b.item == it.item_id);
            let (had, worn, part) = old.map_or((0, false, None), |b| (b.count, b.worn, b.part));
            got += count(n).saturating_sub(had);
            self.bag.insert(
                id,
                BagItem {
                    storage_id: id,
                    item: it.item_id,
                    count: count(n),
                    worn,
                    part,
                    finish,
                },
            );
            // (the number may have been another item's)
            if sockets.is_empty() {
                self.sockets.remove(&id);
            } else {
                self.sockets.insert(id, sockets.to_vec());
            }
        }
        self.notes.push(Note::Got(it.item_id, got));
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
        if self.up_at.is_some_and(|t| tick >= t) {
            self.stands();
        }
        // when the right hand's weapon goes, the left hand's takes its place, and nobody tells
        let on = |part| move |b: &&mut BagItem| b.part == Some(part);
        if !self.bag.values_mut().any(|b| on(PARTS_RWEAPON)(&b))
            && let Some(left) = self.bag.values_mut().find(on(PARTS_LWEAPON))
        {
            left.part = Some(PARTS_RWEAPON);
            self.show_bag();
        }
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
        self.view.npcs.clear();
        self.view.npcs.extend(self.npcs.values().cloned());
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

/// Which kind of buff the server's number means (`flyff_game::buff::set::BuffKind`).
fn buff_kind(n: u32) -> BuffKind {
    match n {
        1 => BuffKind::Skill,
        0 | BUFF_ITEM2 => BuffKind::Item,
        _ => BuffKind::Other,
    }
}

/// The tick something ends in that has this long left. 0: it has no end.
fn ends(tick: u64, ms: u32) -> Option<u64> {
    (ms > 0).then(|| tick + (u64::from(ms) * TICKS_A_SECOND).div_ceil(1000))
}

/// A buff the bot has when it arrives.
fn buff_of(tick: u64, b: &pb::Buff) -> Buff {
    Buff {
        kind: buff_kind(b.r#type),
        id: b.id,
        level: b.level,
        // a cash item ends at a time of day, which is not worth a clock here
        until: ends(tick, b.remain_ms).filter(|_| b.r#type != BUFF_ITEM2),
    }
}

fn slots_of(skills: &[pb::Skill]) -> Vec<Skill> {
    let slot = |s: &pb::Skill| Skill {
        skill: s.skill_id,
        level: s.level,
    };
    skills.iter().map(slot).collect()
}

fn wares_of(w: &pb::OpenShopWndNtf) -> Vec<Ware> {
    let tabs = (0..).zip(&w.tabs);
    tabs.flat_map(|(tab, c)| {
        c.items.iter().map(move |i| Ware {
            tab,
            obj_id: i.obj_id,
            item: i.item_id,
            stack: count(i.num.max(1)),
        })
    })
    .collect()
}

/// The item in the bot's right hand; `None`: its bare hands.
pub(super) fn in_hand<'a>(data: &'a GameData, me: &Me) -> Option<&'a ItemProp> {
    worn_on(data, me, PARTS_RWEAPON)
}

/// The item worn on `part`.
pub(super) fn worn_on<'a>(data: &'a GameData, me: &Me, part: u32) -> Option<&'a ItemProp> {
    let on = me.bag.iter().find(|b| b.part == Some(part))?;
    data.item(on.item)
}

/// The cards in the sockets of an item. A pet has something else there.
fn sockets_of(it: &pb::ItemElem) -> &[u32] {
    match &it.piercing {
        Some(p) if p.vis_expire_at.is_empty() => &p.card_item_ids,
        _ => &[],
    }
}

fn cards(sockets: &[u32]) -> u8 {
    u8::try_from(sockets.iter().filter(|c| **c != 0).count()).unwrap_or(u8::MAX)
}

/// `item` is something to read: where others have their element it tells that its quest has begun.
fn is_text(data: &GameData, item: u32) -> bool {
    data.item(item).is_some_and(|p| p.item_kind2 == IK2_TEXT)
}

fn finish_of(data: &GameData, it: &pb::ItemElem) -> Finish {
    let small = |n: i32| u8::try_from(n).unwrap_or(0);
    let element = u8::try_from(it.item_resist).unwrap_or(0);
    Finish {
        upgrade: small(it.ability_option),
        element: if is_text(data, it.item_id) {
            0
        } else {
            element
        },
        element_level: small(it.resist_ability_option),
        cards: cards(sockets_of(it)),
    }
}

/// The bag of a spawn: the last [`MAX_HUMAN_PARTS`] slots are what is worn.
fn bag_of(data: &GameData, inv: Option<&pb::ItemContainer>) -> BTreeMap<u32, BagItem> {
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
            let part = slot.and_then(|s| s.checked_sub(worn_from));
            let b = BagItem {
                storage_id: it.obj_id,
                item: it.item_id,
                count: count(it.num.max(1)),
                worn: part.is_some(),
                part: part.and_then(|p| u32::try_from(p).ok()),
                finish: finish_of(data, it),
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
            let mut eyes =
                Eyes::new(Arc::default(), (None, None), WorldId(1), 1, me, &spawn).unwrap();
            eyes.bag.insert(
                3,
                BagItem {
                    storage_id: 3,
                    item: 50,
                    count: 2,
                    worn: false,
                    part: None,
                    finish: Finish::default(),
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

    /// The upgrade, the element and the cards of an item, whichever message tells them; and wearing it changes nothing.
    #[test]
    fn an_item_keeps_its_finish() {
        let elem = |obj_id, upgrade, cards: &[u32]| pb::ItemElem {
            obj_id,
            item_id: 50 + obj_id,
            num: 1,
            ability_option: upgrade,
            item_resist: 2,
            resist_ability_option: 5,
            piercing: (!cards.is_empty()).then(|| pb::Piercing {
                card_item_ids: cards.to_vec(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let finish = |upgrade, element, element_level, cards| Finish {
            upgrade,
            element,
            element_level,
            cards,
        };
        let inventory = pb::ItemContainer {
            index: vec![1, 2],
            items: vec![elem(1, 7, &[90, 0, 91, 0]), elem(2, 0, &[])],
            ..Default::default()
        };
        let own = pb::PlayerSelf {
            inventory: Some(inventory),
            ..Default::default()
        };
        let mut eyes = empty(
            1,
            pb::SpawnSelf {
                self_: Some(own),
                ..Default::default()
            },
        );
        let now = |eyes: &Eyes, id| {
            let mut bag = eyes.view.me.bag.iter();
            bag.find(|b| b.storage_id == id).unwrap().finish
        };
        assert_eq!(now(&eyes, 1), finish(7, 2, 5, 2), "an empty socket counts");
        assert_eq!(now(&eyes, 2), finish(0, 2, 5, 0));
        // new in the bag
        let new = pb::CreateItem {
            item_type: 0,
            item: Some(elem(0, 3, &[90])),
            obj_ids: vec![4],
            nums: vec![1],
        };
        eyes.fold(2, 7, Msg::CreateItem(Box::new(new)));
        assert_eq!(now(&eyes, 4), finish(3, 2, 5, 1));
        // changed: `socket | card << 16`
        let mut told = |id, param, value| {
            let told = pb::UpdateItem {
                obj_id: id,
                param,
                value,
                ..Default::default()
            };
            eyes.fold(3, 7, Msg::UpdateItem(told));
            now(&eyes, id)
        };
        assert_eq!(told(1, UI_AO, 8), finish(8, 2, 5, 2));
        assert_eq!(told(1, UI_IR, 4), finish(8, 4, 5, 2));
        assert_eq!(told(1, UI_RAO, 6), finish(8, 4, 6, 2));
        assert_eq!(told(1, UI_PIERCING, 1 | 92 << 16), finish(8, 4, 6, 3));
        assert_eq!(told(1, UI_PIERCING, 0), finish(8, 4, 6, 2), "taken out");
        // its last two sockets go, with one card in them
        assert_eq!(told(1, UI_PIERCING_SIZE, 2), finish(8, 4, 6, 1));
        assert_eq!(told(2, UI_PIERCING_SIZE, 1), finish(0, 2, 5, 0));
        assert_eq!(told(2, UI_PIERCING, 90 << 16), finish(0, 2, 5, 1));
        // nothing of all that: its endurance
        assert_eq!(told(2, 1, 9), finish(0, 2, 5, 1));
        // put on, taken off, and its count told
        for equip in [true, false] {
            let worn = pb::DoEquipNtf {
                obj_id: 1,
                equip,
                part: 10,
                ..Default::default()
            };
            eyes.fold(4, 7, Msg::DoEquipNtf(worn));
            eyes.look(4, 16);
            assert_eq!(now(&eyes, 1), finish(8, 4, 6, 1));
        }
        let count = pb::UpdateItem {
            obj_id: 1,
            param: UI_NUM,
            value: 1,
            ..Default::default()
        };
        eyes.fold(5, 7, Msg::UpdateItem(count));
        assert_eq!(now(&eyes, 1), finish(8, 4, 6, 1));
    }

    /// Of a letter or a book the same number tells whether its quest has begun.
    #[test]
    fn what_can_be_read_has_no_element() {
        let mut data = GameData::default();
        let book = ItemProp {
            id: 60,
            item_kind2: IK2_TEXT,
            ..Default::default()
        };
        let _ = data.items.insert(60, book);
        let begun = pb::ItemElem {
            item_id: 60,
            item_resist: 1,
            ..Default::default()
        };
        assert_eq!(finish_of(&data, &begun), Finish::default());
        let other = pb::ItemElem {
            item_id: 61,
            ..begun
        };
        assert_eq!(finish_of(&data, &other).element, 1);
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

    fn empty(tick: u64, spawn: pb::SpawnSelf) -> Eyes {
        let whole = pb::SpawnSelf {
            obj: Some(pb::ObjCommon {
                pos: Some(pb::Vec3::default()),
                ..Default::default()
            }),
            mover: Some(Default::default()),
            player: Some(Default::default()),
            self_: spawn.self_.or(Some(Default::default())),
            buffs: spawn.buffs,
        };
        Eyes::new(Arc::default(), (None, None), WorldId(1), tick, 7, &whole).unwrap()
    }

    #[test]
    fn buffs_come_run_out_and_go() {
        let there = |r#type, id, remain_ms| pb::Buff {
            r#type,
            id,
            level: 2,
            remain_ms,
            expire_at: 0,
        };
        let mut eyes = empty(
            100,
            pb::SpawnSelf {
                buffs: vec![there(1, 20, 60_000), there(1, 21, 0), there(2, 5, 0)],
                ..Default::default()
            },
        );
        let buff = |kind, id, level, until| Buff {
            kind,
            id,
            level,
            until,
        };
        let (skill, item) = (BuffKind::Skill, BuffKind::Item);
        let pet = buff(BuffKind::Other, 5, 2, None);
        let lasting = buff(skill, 21, 2, None);
        assert_eq!(
            eyes.view.me.buffs,
            [buff(skill, 20, 2, Some(1000)), lasting, pet]
        );
        let mut told = |target, buff_type, buff_id, level, total_ms| {
            let told = pb::SetSkillState {
                target,
                buff_type,
                buff_id,
                level,
                total_ms,
            };
            // the object is whoever is in the middle of it, which may be another
            eyes.fold(200, 99, Msg::SetSkillState(told));
        };
        told(8, 1, 30, 1, 1000); // somebody else's
        told(7, 1, 20, 1, 90_000); // weaker than the one it has
        told(7, 1, 21, 3, 10_000); // stronger
        told(7, 0, 20, 0, 1000); // an item with the number of a skill
        told(7, 3, 40, 60, 0); // a cash item, 60 seconds left
        assert_eq!(
            eyes.view.me.buffs,
            [
                buff(skill, 20, 2, Some(1000)),
                buff(skill, 21, 3, Some(350)),
                pet,
                buff(item, 20, 0, Some(215)),
                buff(item, 40, 0, Some(1100)),
            ]
        );
        let gone = pb::RemoveSkillInfluence {
            buff_type: 1,
            buff_id: 20,
        };
        eyes.fold(201, 8, Msg::RemoveSkillInfluence(gone));
        assert_eq!(eyes.view.me.buffs.len(), 5, "another's buff");
        eyes.fold(201, 7, Msg::RemoveSkillInfluence(gone));
        assert_eq!(eyes.view.me.buffs.len(), 4);
        assert_eq!(eyes.view.me.buffs[2].kind, item, "the item went too");
        eyes.fold(202, 7, Msg::RemoveAllSkillInfluence(Default::default()));
        assert_eq!(eyes.view.me.buffs, []);
    }

    #[test]
    fn a_worn_item_has_its_part() {
        // two slots of the bag, then the parts: one item in the bag, one in each hand
        let mut index = vec![1, -1];
        index.extend((0..MAX_HUMAN_PARTS as u32).map(|p| match p {
            PARTS_RWEAPON => 2,
            PARTS_LWEAPON => 3,
            _ => -1,
        }));
        let item = |obj_id| pb::ItemElem {
            obj_id,
            item_id: 50 + obj_id,
            num: 1,
            ..Default::default()
        };
        let inventory = pb::ItemContainer {
            index,
            items: vec![item(1), item(2), item(3)],
            ..Default::default()
        };
        let own = pb::PlayerSelf {
            inventory: Some(inventory),
            ..Default::default()
        };
        let mut eyes = empty(
            1,
            pb::SpawnSelf {
                self_: Some(own),
                ..Default::default()
            },
        );
        let mut parts = |told: Option<(u32, bool, u32)>| {
            if let Some((obj_id, equip, part)) = told {
                let told = pb::DoEquipNtf {
                    obj_id,
                    equip,
                    part: part.cast_signed(),
                    ..Default::default()
                };
                eyes.fold(2, 7, Msg::DoEquipNtf(told));
            }
            eyes.look(2, 8);
            let bag = &eyes.view.me.bag;
            assert!(bag.iter().all(|b| b.worn == b.part.is_some()));
            bag.iter().map(|b| b.part).collect::<Vec<_>>()
        };
        let (right, left) = (Some(PARTS_RWEAPON), Some(PARTS_LWEAPON));
        assert_eq!(parts(None), [None, right, left]);
        // the right hand's goes: the left hand's takes its place, untold
        assert_eq!(parts(Some((2, false, PARTS_RWEAPON))), [None, None, right]);
        assert_eq!(parts(Some((1, true, PARTS_LWEAPON))), [left, None, right]);
    }
}
