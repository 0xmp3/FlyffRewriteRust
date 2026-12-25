//! Behaviour: spend skill points, and keep the bot's own buffs up between fights (#180). And what the other behaviours need
//! to know of skills: the best strike in a fight ([`strike`]), a heal ([`heal`]), a drink ([`drink`]).
//!
//! **No skill is named here.** What a skill is for ([`Use`]) follows from its row in the loaded data and from the weapons
//! of the bot's class ([`Arms`]).
//!
//! **Growth** ([`plan`]): one level for every four levels above the one that unlocks a skill, paid with the bot's own points.
//! What another skill needs comes first, ahead of that pace. A bot that starts high spends its points as if it had grown up, with
//! a second job through both of its lives ([`Life`]). Its points go by what the job is meant to fight with ([`Arms::meant`]), its
//! casts by what it holds ([`Arms::of`]).
//!
//! **Skill or plain hit** ([`strike`], [`WORTH`], [`WORTH_DRINKS`]): by the damage each does in a second against the monster
//! at hand, casting time included. A skill that is clearly worse than plain hits is not cast, and only one that is clearly
//! better is worth drinks. With a second job the best skill and the best one of that job come by turns.
//!
//! **No drink is wasted** ([`drink`]): from a certain MP or FP on (each drink has its own, `ability_min`) the server gives only
//! 30 % of it. A bot with a big pool waits until it is below that.
//!
//! **The stick of a knuckle fighter.** Its buffs and heals need a stick in hand. [`Casts`] remembers what gave way to it, and
//! [`rearm`] puts that back on, as often as it takes: after the buffs, and before anything else in a fight.

use super::damage::{Fighter, average};
use super::{Behaviour, Mind, SECOND, Shared};
use crate::body::act::reach;
use crate::body::cast_of;
use crate::roster::classes::{self, Beside, FIRST_JOB_LEVEL, SECOND_JOB_LEVEL};
use crate::types::{
    Action, Actions, BagItem, BotIndex, BuffKind, Class, End, Gauge, Me, Skill, Stats, View,
};
use flyff_common::ObjId;
use flyff_common::defs::attribute::{
    AS_BACK, DST_FP, DST_HP, DST_MP, HD_DUAL, HD_ONE, HD_TWO, SRO_DIRECT,
};
use flyff_common::defs::define::{
    EXT_ANOTHERWITH, EXT_OBJCHGPARAMET, EXT_SELFCHGPARAMET, WUI_TARGETCURSORPTZ,
};
use flyff_common::defs::itemkind::{
    IK2_FOOD, IK2_POTION, IK2_REFRESHER, IK3_AXE, IK3_BOW, IK3_ENCHANTWEAPON, IK3_MAGICBOTH,
    IK3_SHIELD, IK3_STAFF, IK3_SWD, IK3_WAND, IK3_YOBO, IK3_YOYO,
};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::neuz::{PARTS_BULLET, PARTS_LWEAPON, PARTS_RWEAPON, PARTS_SHIELD};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_data::props::mover::MoverProp;
use flyff_data::props::skill_add::AddSkillProp;
use flyff_rules::buff::{ReferStats, refer_time};
use flyff_rules::consts::NULL_ID;
use flyff_rules::consts::job::{JTYPE_BASE, JTYPE_EXPERT, JTYPE_PRO};
use flyff_rules::data::RulesData;
use flyff_rules::jobs::{EMPTY_SKILLS, SkillTable, sp_init_for};
use flyff_rules::regen::potion_restore;
use flyff_rules::skill_points::{sp_cost, validate_skill_plan};
use flyff_sim::anim::motion_table::MotionTable;
use std::collections::BTreeMap;

// ---- the rule for attack skills: all of it ----

/// A skill is cast while the bot's own MP and FP last, unless it does less than this share of the damage that plain hits do
/// in the same time.
const WORTH: f32 = 0.7;
/// The bot drinks for its attack skills only when the best one does at least this many times the damage of plain hits.
const WORTH_DRINKS: f32 = 1.6;
/// The same for one that lets a bot stay away which otherwise had to walk up and be hit (a mage with a staff).
const WORTH_DRINKS_AFAR: f32 = 1.0;

// ---- the rest ----

/// A cast without the server's animations: this many ticks, and one hit.
const CAST: (u64, u32) = (23, 1);
/// A swing that took longer than this was held up by something, ticks.
const LONGEST_SWING: u64 = 45;
/// The stacks a bag holds without `features.inventory_168`.
const BAG: usize = 42;
/// Levels of the bot for one level of a skill; and for the buffs and heals of a Billposter, which fights first.
const PACE: u32 = 4;
const SLOW_PACE: u32 = 8;
/// A buff that lasts shorter than this is not kept up (a sprint, a moment of invisibility), milliseconds.
const LASTING_MS: u32 = 30_000;
/// One that lasts shorter than this is cast only with half of the MP left.
const SHORT_MS: u32 = 60_000;
/// Those who fight from afar want no attack skill of a shorter reach than this, metres.
const AFAR_M: f32 = 9.0;
/// It drinks when its MP or FP is below this share, and low enough for the whole drink ([`drink`]).
const THIRSTY: f32 = 0.4;
/// The least time between two drinks. A drink's own cooldown is never taken for longer than the second value.
const SIP: u64 = SECOND;
const LONGEST_SIP: u64 = 30 * SECOND;
/// How long a refused skill waits: this long at first, then twice as long each time, up to the second value. One refusal
/// proves nothing.
const REFUSED: u64 = 3 * SECOND;
const REFUSED_LONGEST: u64 = 180 * SECOND;
/// The same buff is not cast again sooner than this, whatever the view shows.
const SAME_BUFF: u64 = 20 * SECOND;
/// With the stick out it renews what runs out within this time too, and it does not take it out again before that.
const RENEW: u64 = 60 * SECOND;
/// It takes the stick out for its buffs only with this share of its MP.
const STICK_MP: f32 = 0.6;
/// From one try to put the fighting weapon back on to the next.
const REARM: u64 = SECOND;
/// Skill points that were not taken are tried again after this.
const AGAIN: u64 = 5 * SECOND;
/// From new points to spending them, at least and at most.
const CLICK: (u64, u64) = (10, 40);
/// Skills it raises in one tick at most.
const BURST: usize = 3;

// ---- what it has in its hands ----

/// The weapons of a bot, by what it is meant to fight with: not only what it holds now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arms {
    /// What it fights with (`IK3_*`).
    pub main: u32,
    /// Whether that takes one hand or two, or whether it has one in each hand (`HD_*`); `None`: it has no such weapon.
    pub handed: Option<u32>,
    /// The second weapon that it buffs and heals with.
    pub spare: Option<u32>,
    /// It has a shield, on or in the bag.
    pub shield: bool,
}

impl Arms {
    /// Those of bot `index` of `class`, by what it has. A Vagrant fights with what is in its hand. With a second job it may still
    /// hold what it had with its first one: then that counts, so that it goes on with the skills that go with it.
    pub fn of(data: &GameData, me: &Me, class: Class, index: BotIndex) -> Self {
        let props = |worn: bool| {
            let of = move |b: &&BagItem| b.worn == worn;
            let own = me.bag.iter().filter(of);
            own.filter_map(|b| data.item(b.item))
        };
        let shield = props(true)
            .chain(props(false))
            .any(|p| p.item_kind3 == IK3_SHIELD);
        if me.job == JOB_VAGRANT {
            let hand = on(data, me, PARTS_RWEAPON);
            return Self {
                main: hand.map_or(NULL_ID, |p| p.item_kind3),
                handed: hand.map(|p| p.handed),
                spare: None,
                shield,
            };
        }
        if me.job != classes::first_job(class) {
            let meant = Self::meant(class, index);
            let hand = on(data, me, PARTS_RWEAPON).filter(|p| p.item_kind3 == meant.main);
            let two = on(data, me, PARTS_LWEAPON).is_some();
            return Self {
                handed: hand.map_or(meant.handed, |p| Some(if two { HD_DUAL } else { p.handed })),
                shield: on(data, me, PARTS_SHIELD).is_some() || meant.shield && shield,
                ..meant
            };
        }
        let main = classes::weapon(class, index);
        Self {
            main,
            handed: props(true)
                .chain(props(false))
                .find(|p| p.item_kind3 == main)
                .map(|p| p.handed),
            spare: classes::spare_weapon(class),
            shield,
        }
    }

    /// What bot `index` of `class` is meant to fight with after its second job change. Its points go by this, whatever it holds:
    /// else it would change its mind with every weapon.
    pub fn meant(class: Class, index: BotIndex) -> Self {
        let arms = classes::second_arms(class, index);
        Self {
            main: arms.main,
            handed: Some(match arms.beside {
                Beside::Weapon => HD_DUAL,
                _ if arms.two_handed => HD_TWO,
                _ => HD_ONE,
            }),
            spare: arms.spare,
            shield: arms.beside == Beside::Shield,
        }
    }

    /// What it fought with before that. (Swords, axes, wands and knuckles for one hand; of the others there are none.)
    fn before(class: Class, index: BotIndex) -> Self {
        let shield = classes::has_shield(class);
        let one = shield || !classes::second_arms(class, index).two_handed;
        Self {
            handed: Some(if one { HD_ONE } else { HD_TWO }),
            shield,
            ..Self::meant(class, index)
        }
    }

    /// The hands are right for a skill with this `handed`. Two weapons for one hand each are weapons for one hand too.
    fn grip(&self, handed: u32) -> bool {
        handed == NULL_ID
            || Some(handed) == self.handed
            || handed == HD_ONE && self.handed == Some(HD_DUAL)
    }

    /// It has what a skill with this `link_kind` is cast with.
    fn has(&self, link: u32) -> bool {
        match link {
            IK3_SHIELD => self.shield,
            // a weapon with an element, which no bot has
            IK3_ENCHANTWEAPON => false,
            _ => fits(link, self.main) || self.spare.is_some_and(|s| fits(link, s)),
        }
    }

    /// It fights from afar, with a bow or with spells.
    fn afar(&self) -> bool {
        matches!(self.main, IK3_BOW | IK3_WAND | IK3_STAFF)
    }
}

/// A skill with this `link_kind` can be cast with a weapon of `kind` in hand (step 10 of the server's checks).
fn fits(link: u32, kind: u32) -> bool {
    match link {
        NULL_ID => true,
        IK3_MAGICBOTH => matches!(kind, IK3_WAND | IK3_STAFF),
        IK3_YOBO => matches!(kind, IK3_YOYO | IK3_BOW),
        _ => link == kind,
    }
}

/// What it wears on `part`.
fn on<'a>(data: &'a GameData, me: &Me, part: u32) -> Option<&'a ItemProp> {
    let worn = me.bag.iter().find(|b| b.part == Some(part))?;
    data.item(worn.item)
}

// ---- what a skill is for ----

/// What a bot uses a skill for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// To hit a monster.
    Strike,
    /// A buff that it keeps up on itself.
    Buff,
    /// To heal itself.
    Heal,
}

fn row<'a>(data: &'a GameData, p: &ItemProp, level: u32) -> Option<&'a AddSkillProp> {
    data.add_skill(p.sub_define, level)
}

/// What bots with these weapons use the skill `p` for. `None`: they have no use for it, other than that a better one may
/// need it.
///
/// Left out are attacks that hit everything around or in a line (some of that is another player's), skills without damage that
/// only hinder a monster, what the body cannot do, and buffs that last for a moment only or shorter than their own cooldown (under
/// such a one the server lets a Blade cast nothing at all). Of the second jobs' also:
/// - what stays where it is cast, and hurts whoever comes near (a wall): a time to work, but nothing that it does to its target;
/// - an attack that is paid with penya: a factor for its damage (`dest_data1`), but nothing else that this could be for;
/// - what follows a strike from behind: the server takes it only from somebody unseen, which no row says.
pub fn use_of(data: &GameData, p: &ItemProp, arms: &Arms) -> Option<Use> {
    let best = row(data, p, p.expert_max)?;
    // (the event buffs stand in a Vagrant's table too, without a level that unlocks them)
    let known =
        p.use_chance != WUI_TARGETCURSORPTZ && p.atk_style != AS_BACK && p.req_dis_lv != NULL_ID;
    if !known || !arms.has(p.link_kind) || p.link_kind == NULL_ID && !opens(data, p, arms) {
        return None;
    }
    if p.evildoing < 0 {
        let hits = !matches!(best.ability_max, 0 | NULL_ID);
        let hand = fits(p.link_kind, arms.main) && arms.grip(p.handed);
        let far = !arms.afar() || flyff_sim::bounds::get_attack_range(p.attack_range, 0) > AFAR_M;
        let direct = p.spell_region == SRO_DIRECT;
        return (hits && hand && far && direct && !is_odd(data, p, best)).then_some(Use::Strike);
    }
    let own = matches!(
        p.exe_target,
        EXT_SELFCHGPARAMET | EXT_OBJCHGPARAMET | EXT_ANOTHERWITH
    );
    if p.evildoing == 0 || !own {
        return None;
    }
    if matches!(best.skill_time, 0 | NULL_ID) {
        let mut gives = best.dest_param.iter().zip(&best.adj_param_val);
        return gives
            .any(|(dst, v)| *dst == DST_HP && *v > 0)
            .then_some(Use::Heal);
    }
    // the shortest that anybody has it: with the 15 INT that everybody starts with
    let least = ReferStats {
        sta: 15,
        dex: 15,
        int: 15,
    };
    let lasts = lasts(p, best, p.expert_max, least);
    let again = if best.cooldown == NULL_ID {
        0
    } else {
        best.cooldown
    };
    (lasts >= LASTING_MS && lasts >= again).then_some(Use::Buff)
}

/// An attack of a second job that is none to fight with, see [`use_of`]. `best` is the row of its highest level.
fn is_odd(data: &GameData, p: &ItemProp, best: &AddSkillProp) -> bool {
    let nothing = best.dest_param.iter().all(|d| *d == NULL_ID);
    let stays = !matches!(best.skill_time, 0 | NULL_ID);
    let factor = best.dest_data1.first().is_some_and(|d| *d > 0);
    let unseen = || {
        let mut all = needs(p).filter_map(|(id, _)| data.skill(id));
        all.any(|n| n.atk_style == AS_BACK && n.item_kind1 == p.item_kind1)
    };
    p.item_kind1 == JTYPE_PRO && (nothing && (stays || factor) || unseen())
}

/// None of the skills it needs, or those need, is made for a weapon that the bot does not have. Asked of a skill that names
/// no weapon itself: else it is meant for another fighter (Stone Hand comes after a punch). Shields and elements do not
/// count: they are no way to fight.
fn opens(data: &GameData, p: &ItemProp, arms: &Arms) -> bool {
    needs(p).all(|(id, _)| {
        data.skill(id).is_none_or(|n| {
            let weapon = !matches!(n.link_kind, IK3_SHIELD | IK3_ENCHANTWEAPON);
            (!weapon || arms.has(n.link_kind)) && opens(data, n, arms)
        })
    })
}

/// The skills that `p` needs, and their levels.
fn needs(p: &ItemProp) -> impl Iterator<Item = (u32, u32)> {
    [
        (p.re_skill1, p.re_skill_level1),
        (p.re_skill2, p.re_skill_level2),
    ]
    .into_iter()
    .filter(|(id, _)| *id != NULL_ID)
}

/// The level that unlocks `p`.
fn unlock(p: &ItemProp) -> u32 {
    if p.req_dis_lv == NULL_ID {
        1
    } else {
        p.req_dis_lv
    }
}

/// How long the buff `p` works, milliseconds.
fn lasts(p: &ItemProp, add: &AddSkillProp, level: u32, stats: ReferStats) -> u32 {
    let (a, b) = refer_time(p, level, stats);
    add.skill_time.saturating_add(a).saturating_add(b)
}

// ---- growth ----

/// A skill it wants, or that a wanted one needs.
struct Goal<'a> {
    prop: &'a ItemProp,
    /// By the pace.
    level: u32,
    /// Another one needs it at this level, and that one unlocks at `opens`.
    need: u32,
    opens: u32,
    /// Those of a lower rank come first.
    rank: u8,
}

/// A bot of `class` at the last level of its first job, or halfway through its second one, with the stats of its build and bare
/// hands: whom skills are compared for. The same at every level, so that it does not change its mind on the way.
fn grown(class: Class, job: u32) -> Fighter<'static> {
    let level = if job == classes::second_job(class) {
        (SECOND_JOB_LEVEL + classes::job_top(job)) / 2
    } else {
        SECOND_JOB_LEVEL
    };
    let build = if job == JOB_VAGRANT {
        [100, 0, 0, 0]
    } else {
        classes::build(class)
    };
    let [str, sta, dex, int] = build.map(|share| 15 + 2 * (level - 1) * share / 100);
    Fighter {
        level,
        job,
        stats: Stats { str, sta, dex, int },
        weapon: None,
        left: None,
    }
}

/// A time of life in which a bot spent its points for one job.
struct Life {
    job: u32,
    arms: Arms,
    /// From the first to the last level.
    levels: (u32, u32),
    /// The highest job whose skills it could learn (`JTYPE_*`).
    top: u32,
}

impl Life {
    /// The lives of a bot up to now. A second job comes after a first one, also for a bot that starts with it.
    fn all(data: &GameData, me: &Me, class: Class, index: BotIndex) -> Vec<Self> {
        let now = |from: u32, top| Self {
            job: me.job,
            arms: Arms::of(data, me, class, index),
            levels: (from.min(me.level), me.level),
            top,
        };
        if me.job == JOB_VAGRANT {
            return vec![now(1, JTYPE_BASE)];
        }
        if me.job != classes::second_job(class) {
            return vec![now(FIRST_JOB_LEVEL, JTYPE_EXPERT)];
        }
        let first = Self {
            job: classes::first_job(class),
            arms: Arms::before(class, index),
            levels: (FIRST_JOB_LEVEL, SECOND_JOB_LEVEL.min(me.level)),
            top: JTYPE_EXPERT,
        };
        let second = Self {
            arms: Arms::meant(class, index),
            ..now(SECOND_JOB_LEVEL, JTYPE_PRO)
        };
        vec![first, second]
    }

    /// What it wants with the skill `p`. Skills of a job it did not have yet, and those of masters and heroes: nothing.
    fn wants(&self, data: &GameData, p: &ItemProp) -> Option<Use> {
        use_of(data, p, &self.arms).filter(|_| p.item_kind1 <= self.top)
    }

    /// Whether `p` is for after a fight, for one that carries a second weapon for that: its buffs and heals. Those of its second
    /// job are for its fists.
    fn aside(&self, p: &ItemProp, what: Use) -> bool {
        self.arms.spare.is_some() && what != Use::Strike && p.item_kind1 != JTYPE_PRO
    }

    /// Skills of a lower rank get their points first: those of the job it has, then of the ones before it.
    fn rank(&self, p: &ItemProp, what: Use) -> u8 {
        if self.job != JOB_VAGRANT && p.item_kind1 == JTYPE_BASE {
            return 3;
        }
        u8::from(p.item_kind1 != self.top) + u8::from(self.aside(p, what))
    }
}

/// What one cast of the skill `p` does to a monster, with `add`, the row of its level: the damage, and the ticks it takes.
///
/// A skill with a number of shots (`skill_count`) divides its damage by them (`damage_multiplier`), and the server fires that
/// many for each hit of the animation, one a tick (`shoot_cnt`, for melee skills and spells alike).
pub fn cast_does(
    data: &GameData,
    rules: &RulesData,
    motions: Option<&MotionTable>,
    who: &Fighter<'_>,
    foe: &MoverProp,
    p: &ItemProp,
    add: &AddSkillProp,
) -> (f32, u64) {
    let cast = motions.and_then(|m| cast_of(data, m, p.id, add.casting_time));
    let (ticks, hits) = cast.unwrap_or(CAST);
    let times = hits.max(1) as f32 * add.skill_count.max(1) as f32;
    // (a tick goes by before the server begins it)
    (average(rules, who, foe, Some((p, add))) * times, ticks + 1)
}

/// The damage that the skill `p` does to a monster in a tick, with `add`, the row of its level.
fn rate(
    data: &GameData,
    rules: &RulesData,
    motions: Option<&MotionTable>,
    who: &Fighter<'_>,
    foe: &MoverProp,
    p: &ItemProp,
    add: &AddSkillProp,
) -> f32 {
    let (damage, ticks) = cast_does(data, rules, motions, who, foe, p, add);
    damage / ticks as f32
}

/// Adds a wish to the goals: `level` by the pace, or what another skill needs and the level that unlocks that one.
fn want<'a>(
    goals: &mut BTreeMap<u32, Goal<'a>>,
    known: &[(&'a ItemProp, u32)],
    id: u32,
    rank: u8,
    level: u32,
    needed: Option<(u32, u32)>,
) {
    let Some((prop, _)) = known.iter().find(|(p, _)| p.id == id).copied() else {
        return;
    };
    let g = goals.entry(id).or_insert(Goal {
        prop,
        level: 0,
        need: 0,
        opens: u32::MAX,
        rank,
    });
    g.level = g.level.max(level).min(prop.expert_max);
    g.rank = g.rank.min(rank);
    if let Some((need, opens)) = needed {
        g.need = g.need.max(need).min(prop.expert_max);
        g.opens = g.opens.min(opens);
    }
}

/// How a bot spends the skill points it has: which skill to bring to which level, in an order in which the server takes
/// them one by one.
///
/// Of the wanted skills ([`use_of`]) those are left out that do less damage in a second than one of the same job and element it had
/// earlier, both at their highest level. The skills of the job it has come first, then those of its first job, and those of the
/// Vagrant last; and those a Billposter does not fight with after those it does.
pub fn plan(
    data: &GameData,
    rules: &RulesData,
    motions: Option<&MotionTable>,
    me: &Me,
    class: Class,
    index: BotIndex,
) -> Vec<(u32, u32)> {
    let known: Vec<(&ItemProp, u32)> = me
        .skills
        .iter()
        .filter_map(|s| Some((data.skill(s.skill)?, s.level)))
        .collect();
    // Level by level from the start of its first job, with the points it had by then: so whoever starts high has the same
    // skills as one that grew up, also where the points do not reach for everything
    let n = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    let earned = |level: u32, job: u32| sp_init_for(n(level), n(job));
    let mut now: BTreeMap<u32, u32> = known.iter().map(|(p, l)| (p.id, *l)).collect();
    let mut points = me.skill_points;
    let mut steps: Vec<u32> = Vec::new();
    for life in Life::all(data, me, class, index) {
        let who = grown(class, life.job);
        let nobody = MoverProp::default();
        let strikes: Vec<(&ItemProp, f32)> = known
            .iter()
            .filter(|(p, _)| life.wants(data, p) == Some(Use::Strike))
            .filter_map(|(p, _)| Some((*p, row(data, p, p.expert_max)?)))
            .map(|(p, add)| (p, rate(data, rules, motions, &who, &nobody, p, add)))
            .collect();
        let full = |id| {
            strikes
                .iter()
                .find(|(p, _)| p.id == id)
                .map_or(0.0, |s| s.1)
        };
        let beaten = |p: &ItemProp| {
            strikes.iter().any(|(o, r)| {
                o.item_kind1 == p.item_kind1
                    && o.item_type == p.item_type
                    && unlock(o) < unlock(p)
                    && *r >= full(p.id)
            })
        };
        for level in life.levels.0..=life.levels.1 {
            let later = earned(me.level, me.job) - earned(level, life.job);
            let later = u32::try_from(later).unwrap_or(0);
            let mut goals: BTreeMap<u32, Goal<'_>> = BTreeMap::new();
            for (p, _) in &known {
                let Some(what) = life.wants(data, p) else {
                    continue;
                };
                if unlock(p) > level || what == Use::Strike && beaten(p) {
                    continue;
                }
                let rank = life.rank(p, what);
                let pace = if life.aside(p, what) { SLOW_PACE } else { PACE };
                let to = 1 + (level - unlock(p)) / pace;
                want(&mut goals, &known, p.id, rank, to, None);
                // all it needs, down to the first one
                let mut open: Vec<(u32, u32)> = needs(p).collect();
                while let Some((id, need)) = open.pop() {
                    want(&mut goals, &known, id, rank, 0, Some((need, unlock(p))));
                    open.extend(data.skill(id).into_iter().flat_map(needs));
                }
            }
            while let Some((id, cost)) = next(&goals, &now, level, rules) {
                // it saves for the next one: a cheaper one further down would always come first
                if cost + later > points {
                    break;
                }
                points -= cost;
                *now.entry(id).or_default() += 1;
                if !steps.contains(&id) {
                    steps.push(id);
                }
            }
        }
    }
    // in the order of their first levels: what a skill needs was there before it
    let level_of = |id| now.get(&id).map(|l| (id, *l));
    steps.into_iter().filter_map(level_of).collect()
}

/// The skill to raise by one level next, and what that costs. `None`: every goal is reached.
fn next(
    goals: &BTreeMap<u32, Goal<'_>>,
    now: &BTreeMap<u32, u32>,
    level: u32,
    rules: &RulesData,
) -> Option<(u32, u32)> {
    let at = |id: u32| now.get(&id).copied();
    let has = |id| at(id).unwrap_or(0);
    goals
        .values()
        .filter(|g| has(g.prop.id) < g.level.max(g.need) && unlock(g.prop) <= level)
        .filter(|g| needs(g.prop).all(|(id, l)| at(id).is_none_or(|now| now >= l)))
        .min_by_key(|g| {
            let first = has(g.prop.id) < g.need;
            let by = if first { g.opens } else { has(g.prop.id) };
            (g.rank, !first, by, unlock(g.prop), g.prop.id)
        })
        .map(|g| (g.prop.id, sp_cost(g.prop, rules)))
}

/// The skills as the server's own check wants them, with `raised` on top.
pub fn table(skills: &[Skill], raised: &[(u32, u32)]) -> SkillTable {
    let mut t = EMPTY_SKILLS;
    for (slot, s) in t.iter_mut().zip(skills) {
        slot.skill_id = s.skill;
        let to = raised.iter().find(|(id, _)| *id == s.skill);
        slot.level = to.map_or(s.level, |(_, l)| *l);
    }
    t
}

/// The server would take `raised`.
fn valid(data: &GameData, rules: &RulesData, me: &Me, raised: &[(u32, u32)]) -> bool {
    let n = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    let (cur, plan) = (table(&me.skills, &[]), table(&me.skills, raised));
    let (level, job, points) = (n(me.level), n(me.job), n(me.skill_points));
    let r = validate_skill_plan(&cur, &plan, level, job, points, &data.skills, rules);
    if let Err(why) = &r {
        tracing::warn!(target: "ours::bots", ?why, ?raised, level, job, points, "a skill plan the server would refuse");
    }
    r.is_ok()
}

// ---- casting ----

/// What a bot remembers of its casts, drinks and weapons. The view shows no cooldowns.
#[derive(Clone, Debug, Default)]
pub struct Casts {
    /// Each skill: not before this tick, and how often in a row it was refused.
    skills: BTreeMap<u32, (u64, u32)>,
    /// What gave way to the stick: which stack, and where it was worn.
    off: Vec<(u32, u32)>,
    /// No try to put it back on before this tick; no stick before that one.
    rearm_at: u64,
    stick_at: u64,
    /// No drink before this tick, and the last one.
    drink_at: u64,
    drank: Option<u32>,
    /// The ticks from one plain hit to the next, with the weapons it has measured that for.
    swing: Option<((u32, u32), f32)>,
    /// The next attack skill is one of its second job ([`strike`]): the last one was not.
    own_next: bool,
    /// When its last plain hit landed.
    landed: Option<u64>,
    /// Damage in a tick by skill, its level and the kind of monster (skill 0: a plain hit, not divided by its time), for the
    /// level, stats and weapons in front.
    rates: Rates,
}

/// See [`Casts::rates`].
type Rates = ((u32, Stats, (u32, u32)), BTreeMap<(u32, u32, u32), f32>);

impl Casts {
    /// Takes in what ended. At every tick: the view shows it once.
    pub(super) fn hear(&mut self, view: &View, data: &GameData) {
        let now = view.tick;
        for e in &view.ended {
            match e.action {
                Action::CastSkill { skill, .. } => {
                    self.landed = None;
                    self.cast(view, data, skill, e.end);
                }
                Action::Attack { .. } | Action::Shoot { .. } | Action::WandAttack { .. } => {
                    self.swung(view, e.end);
                }
                Action::Follow { .. } | Action::Walk { .. } => self.landed = None,
                Action::Equip { storage_id, .. } => {
                    if e.end == End::Done {
                        self.off.retain(|(id, _)| *id != storage_id);
                    } else if self.off.iter().any(|(id, _)| *id == storage_id) {
                        self.rearm_at = now + REARM;
                    } else {
                        // no room in the bag, for example
                        self.stick_at = now + RENEW;
                        self.rearm_at = now + REARM;
                    }
                }
                _ => {}
            }
        }
    }

    fn cast(&mut self, view: &View, data: &GameData, skill: u32, end: End) {
        let now = view.tick;
        let of = self.skills.entry(skill).or_default();
        match end {
            // (what took its place came after it had begun)
            End::Done | End::Replaced => {
                let level = level_of(&view.me, skill);
                let prop = data.skill(skill);
                let add = prop.and_then(|p| row(data, p, level));
                let ms = add.map_or(0, |a| if a.cooldown == NULL_ID { 0 } else { a.cooldown });
                let mut wait = (u64::from(ms) * SECOND).div_ceil(1000);
                let lasting = add.is_some_and(|a| !matches!(a.skill_time, 0 | NULL_ID));
                if lasting && prop.is_some_and(|p| p.evildoing > 0) {
                    wait = wait.max(SAME_BUFF);
                }
                *of = (now + wait, 0);
                if let Some(p) = prop.filter(|p| p.evildoing < 0) {
                    self.own_next = p.item_kind1 != JTYPE_PRO;
                }
            }
            End::Refused | End::TimedOut => {
                let wait = REFUSED << of.1.min(6);
                *of = (now + wait.min(REFUSED_LONGEST), of.1 + 1);
            }
        }
    }

    /// Measures how fast it hits: by its stats and buffs, and that no message tells.
    fn swung(&mut self, view: &View, end: End) {
        let (now, weapons) = (view.tick, weapons_of(&view.me));
        let before = std::mem::replace(&mut self.landed, (end == End::Done).then_some(now));
        let Some(took) = before.map(|t| now - t).filter(|t| *t <= LONGEST_SWING) else {
            return;
        };
        if end == End::Done {
            let known = self.swing.filter(|(w, _)| *w == weapons);
            let took = took as f32;
            let mean = known.map_or(took, |(_, mean)| mean + (took - mean) * 0.2);
            self.swing = Some((weapons, mean));
        }
    }

    /// `storage_id` was a drink, not a meal.
    pub(super) fn is_drink(&self, storage_id: u32) -> bool {
        self.drank == Some(storage_id)
    }

    fn rested(&self, skill: u32, now: u64) -> bool {
        self.skills.get(&skill).is_none_or(|(at, _)| now >= *at)
    }
}

fn level_of(me: &Me, skill: u32) -> u32 {
    let s = me.skills.iter().find(|s| s.skill == skill);
    s.map_or(0, |s| s.level)
}

/// It is in the middle of a cast, or about to be: until that is over it asks for nothing else.
pub(super) fn casting(view: &View) -> bool {
    let cast = |a: &Action| matches!(a, Action::CastSkill { .. });
    view.pending.iter().any(cast)
}

/// A weapon is on its way into its hand.
pub(super) fn arming(view: &View) -> bool {
    let equip = |a: &Action| matches!(a, Action::Equip { .. });
    view.pending.iter().any(equip)
}

/// What a cast costs, MP and FP.
fn cost(add: &AddSkillProp) -> (i32, i32) {
    (add.req_mp.max(0), add.req_fp.max(0))
}

/// It could cast `p` now if it held the right weapon: learned, not on cooldown and not just refused, the skills it needs
/// high enough, MP and FP enough.
fn ready<'a>(
    data: &'a GameData,
    view: &View,
    casts: &Casts,
    p: &ItemProp,
) -> Option<&'a AddSkillProp> {
    let me = &view.me;
    let level = level_of(me, p.id);
    let has = |(id, need): (u32, u32)| {
        let s = me.skills.iter().find(|s| s.skill == id);
        s.is_none_or(|s| s.level >= need)
    };
    let may = level > 0 && unlock(p) <= me.level && needs(p).all(has);
    row(data, p, level)
        .filter(|_| may && casts.rested(p.id, view.tick))
        .filter(|add| can_pay(me, add))
}

fn can_pay(me: &Me, add: &AddSkillProp) -> bool {
    let (mp, fp) = cost(add);
    me.mp.now >= mp && me.fp.now >= fp
}

/// What it holds is right for `p`: weapon, hands, shield, arrows or posters. For a skill with two weapons the server wants a
/// weapon in the left hand, and looks at the kind of the right one only.
fn in_hand(data: &GameData, me: &Me, p: &ItemProp) -> bool {
    let hand = on(data, me, PARTS_RWEAPON);
    let weapon = match p.link_kind {
        IK3_SHIELD => on(data, me, PARTS_SHIELD).is_some(),
        IK3_ENCHANTWEAPON => false,
        link => fits(link, hand.map_or(NULL_ID, |h| h.item_kind3)),
    };
    let hands = match p.handed {
        NULL_ID => true,
        HD_DUAL => hand.is_some() && on(data, me, PARTS_LWEAPON).is_some(),
        one_or_two => hand.is_some_and(|h| h.handed == one_or_two),
    };
    let bullet = p.link_kind_bullet;
    let arrows =
        bullet == NULL_ID || on(data, me, PARTS_BULLET).is_some_and(|b| b.item_kind2 == bullet);
    weapon && hands && arrows
}

/// The items in its right and its left hand (not a shield); 0: none.
fn weapons_of(me: &Me) -> (u32, u32) {
    let hand = |part| {
        let worn = me.bag.iter().find(|b| b.part == Some(part));
        worn.map_or(0, |b| b.item)
    };
    (hand(PARTS_RWEAPON), hand(PARTS_LWEAPON))
}

/// The damage in a tick that the skill `skill` does to monsters of the kind `foe`, or a plain hit (`None`).
fn rate_of(shared: &Shared, casts: &mut Casts, me: &Me, foe: u32, skill: Option<&ItemProp>) -> f32 {
    let (data, rules) = (&*shared.data, &shared.rules);
    let weapons = weapons_of(me);
    let state = (me.level, me.stats, weapons);
    if casts.rates.0 != state {
        casts.rates = (state, BTreeMap::new());
    }
    let level = skill.map_or(0, |p| level_of(me, p.id));
    let (hand, left) = (data.item(weapons.0), data.item(weapons.1));
    let key = (skill.map_or(0, |p| p.id), level, foe);
    let damage = *casts.rates.1.entry(key).or_insert_with(|| {
        let who = Fighter {
            level: me.level,
            job: me.job,
            stats: me.stats,
            weapon: hand,
            left,
        };
        // no monster in front: one of its own level without armour
        let nobody = MoverProp {
            level: me.level,
            ..MoverProp::default()
        };
        let foe = data.mover(foe).unwrap_or(&nobody);
        match skill.map(|p| (p, row(data, p, level))) {
            None => average(rules, &who, foe, None),
            Some((p, Some(add))) => rate(data, rules, shared.motions.as_deref(), &who, foe, p, add),
            Some((_, None)) => 0.0,
        }
    });
    if skill.is_some() {
        return damage;
    }
    // what each weapon needs without haste, until it is measured
    let two = hand.is_some_and(|h| h.handed == HD_TWO);
    let usual = match hand.map(|h| h.item_kind3) {
        _ if left.is_some() => 10.0,
        Some(IK3_SWD | IK3_AXE) if two => 15.0,
        Some(IK3_WAND) => 24.0,
        Some(IK3_BOW) => 15.0,
        Some(IK3_YOYO) => 12.0,
        Some(IK3_STAFF) => 10.0,
        _ => 9.0,
    };
    let measured = casts.swing.filter(|(w, _)| *w == weapons);
    damage / measured.map_or(usual, |(_, ticks)| ticks).max(1.0)
}

/// Its attack skills that it can cast with what it holds.
fn strikes<'a>(data: &'a GameData, me: &Me, arms: &Arms) -> Vec<&'a ItemProp> {
    let learned = me.skills.iter().filter(|s| s.level > 0);
    learned
        .filter_map(|s| data.skill(s.skill))
        .filter(|p| use_of(data, p, arms) == Some(Use::Strike) && in_hand(data, me, p))
        .collect()
}

/// The attack skill to cast at `target`, a monster of the kind `foe`, and its reach: the one that does the most damage in a
/// second of those that are ready. `None`: none is, or plain hits are clearly better ([`WORTH`]).
///
/// **By turns:** with a second job, after a skill of an earlier one comes the best of its own, if that is worth its time too. A
/// Mercenary's skill of three hits does more than any that a Blade or a Knight learns, so else nobody would ever see those.
pub(super) fn strike(
    view: &View,
    mind: &mut Mind,
    target: ObjId,
    foe: u32,
) -> Option<(Action, f32)> {
    let shared = std::sync::Arc::clone(&mind.shared);
    let (data, me) = (&*shared.data, &view.me);
    let arms = Arms::of(data, me, mind.class, mind.index);
    let hits = plain(data, me, target).is_some();
    let plain = rate_of(&shared, &mut mind.casts, me, foe, None);
    let mut all: Vec<((f32, u32), &ItemProp)> = Vec::new();
    for p in strikes(data, me, &arms) {
        if ready(data, view, &mind.casts, p).is_none() {
            continue;
        }
        let good = rate_of(&shared, &mut mind.casts, me, foe, Some(p));
        if !hits || good > 0.0 && good >= WORTH * plain {
            // of equally good ones not every bot takes the same
            all.push(((good, (p.id + mind.index.0) % 5), p));
        }
    }
    let best = |own: bool| {
        let all = all
            .iter()
            .filter(|(_, p)| !own || p.item_kind1 == JTYPE_PRO);
        // (of two that are the same in both the first one)
        all.rev().max_by(|(a, _), (b, _)| {
            let taste = || a.1.cmp(&b.1);
            a.0.total_cmp(&b.0).then_with(taste)
        })
    };
    let own = if mind.casts.own_next {
        best(true)
    } else {
        None
    };
    let (_, p) = own.or_else(|| best(false))?;
    let action = Action::CastSkill {
        skill: p.id,
        target,
    };
    Some((action, reach(data, me, &action)?))
}

/// The attack skills that are worth drinks ([`WORTH_DRINKS`]) against its target, or else a monster of its level.
fn worth_drinks<'a>(shared: &'a Shared, view: &View, mind: &mut Mind) -> Vec<&'a ItemProp> {
    let (data, me) = (&*shared.data, &view.me);
    let arms = Arms::of(data, me, mind.class, mind.index);
    let target = mind.target.map(|t| t.id);
    let foe = view.monsters.iter().find(|m| Some(m.id) == target);
    let foe = foe.map_or(NULL_ID, |m| m.kind);
    let hit = rate_of(shared, &mut mind.casts, me, foe, None);
    let id = ObjId(0);
    let near = plain(data, me, id).is_none_or(|(_, reach)| reach < AFAR_M);
    let mut all = strikes(data, me, &arms);
    all.retain(|p| {
        let cast = Action::CastSkill {
            skill: p.id,
            target: id,
        };
        let far = reach(data, me, &cast).is_some_and(|reach| reach > AFAR_M);
        let least = if near && far {
            WORTH_DRINKS_AFAR
        } else {
            WORTH_DRINKS
        };
        // (against too much armour neither does anything)
        let good = rate_of(shared, &mut mind.casts, me, foe, Some(p));
        good > 0.0 && good >= least * hit
    });
    all
}

/// The attack without a skill with what it holds, and its reach. `None`: a bow without arrows.
pub(super) fn plain(data: &GameData, me: &Me, target: ObjId) -> Option<(Action, f32)> {
    [
        Action::Shoot { target },
        Action::WandAttack { target },
        Action::Attack { target },
    ]
    .into_iter()
    .find_map(|a| Some((a, reach(data, me, &a)?)))
}

/// Heals itself. `fights`: then only with what it holds; else it takes its stick out for it. `None`: it cannot, now.
pub(super) fn heal(view: &View, mind: &mut Mind, fights: bool) -> Option<Actions> {
    if casting(view) || arming(view) {
        return Some(Actions::none());
    }
    let shared = std::sync::Arc::clone(&mind.shared);
    let (data, me) = (&*shared.data, &view.me);
    let arms = Arms::of(data, me, mind.class, mind.index);
    let p = me
        .skills
        .iter()
        .filter_map(|s| data.skill(s.skill))
        .find(|p| use_of(data, p, &arms) == Some(Use::Heal))?;
    ready(data, view, &mind.casts, p)?;
    if in_hand(data, me, p) {
        return Some(Actions::one(Action::CastSkill {
            skill: p.id,
            target: me.id,
        }));
    }
    if fights {
        return None;
    }
    take_out(data, view, &mut mind.casts, p.link_kind)
}

/// The bag has room for the two things the stick takes the place of; and then for the stick itself when it goes back.
fn has_room(me: &Me) -> bool {
    me.bag.iter().filter(|b| !b.worn).count() + 2 <= BAG
}

/// Takes a weapon of `kind` out of the bag, and remembers what gives way to it.
fn take_out(data: &GameData, view: &View, casts: &mut Casts, kind: u32) -> Option<Actions> {
    if view.tick < casts.stick_at {
        return None;
    }
    let me = &view.me;
    if !has_room(me) {
        return None;
    }
    let stick = best(data, me, kind)?;
    let two = data.item(stick.item).is_some_and(|p| p.handed == HD_TWO);
    casts.off = me
        .bag
        .iter()
        .filter_map(|b| {
            let part = b.part?;
            let goes = part == PARTS_RWEAPON || part == PARTS_SHIELD && two;
            goes.then_some((b.storage_id, part))
        })
        .collect();
    Some(Actions::one(Action::Equip {
        storage_id: stick.storage_id,
        part: PARTS_RWEAPON,
    }))
}

/// The best item of `kind` in the bag that it can put on.
fn best(data: &GameData, me: &Me, kind: u32) -> Option<BagItem> {
    let fits = |b: &&BagItem| {
        let p = data.item(b.item);
        !b.worn
            && p.is_some_and(|p| {
                p.item_kind3 == kind && (p.limit_level1 == NULL_ID || p.limit_level1 <= me.level)
            })
    };
    let good = |b: &&BagItem| data.item(b.item).map_or(0, |p| p.ability_max);
    me.bag.iter().filter(fits).max_by_key(good).copied()
}

/// Puts the fighting weapon and the shield back on, when it holds the second weapon of its class. `None`: they are on, or it
/// is too early for the next try.
pub(super) fn rearm(view: &View, mind: &mut Mind) -> Option<Actions> {
    let shared = std::sync::Arc::clone(&mind.shared);
    let (data, me, now) = (&*shared.data, &view.me, view.tick);
    let spare = classes::spare_weapon(mind.class).filter(|_| me.job != JOB_VAGRANT)?;
    if arming(view) {
        return Some(Actions::none());
    }
    if now < mind.casts.rearm_at {
        return None;
    }
    let own = |part| {
        let was = mind.casts.off.iter().find(|(_, p)| *p == part);
        me.bag
            .iter()
            .find(|b| !b.worn && was.is_some_and(|(id, _)| *id == b.storage_id))
            .copied()
    };
    let hand = on(data, me, PARTS_RWEAPON);
    let (item, part) = if hand.is_none_or(|h| h.item_kind3 == spare) {
        // (after a new login nothing is remembered)
        let main = classes::weapon(mind.class, mind.index);
        (
            own(PARTS_RWEAPON).or_else(|| best(data, me, main))?,
            PARTS_RWEAPON,
        )
    } else if hand.is_some_and(|h| h.handed != HD_TWO)
        && classes::has_shield(mind.class)
        && on(data, me, PARTS_SHIELD).is_none()
    {
        (
            own(PARTS_SHIELD).or_else(|| best(data, me, IK3_SHIELD))?,
            PARTS_SHIELD,
        )
    } else {
        return None;
    };
    // whatever comes of it, not again at once
    mind.casts.rearm_at = now + REARM;
    let storage_id = item.storage_id;
    if !mind.casts.off.iter().any(|(id, _)| *id == storage_id) {
        mind.casts.off.push((storage_id, part));
    }
    Some(Actions::one(Action::Equip { storage_id, part }))
}

/// Drinks for MP or FP: when they run low, for a heal and for the attack skills that are worth it ([`WORTH_DRINKS`]); and
/// between fights when there is not enough for a buff that has run out.
///
/// It waits while the server would give only a part of the drink ([`restores`]). It can pay for each of its skills until then: the
/// smallest drink gives all below 250 MP or FP, and no skill costs as much (V15's data; a test compares them).
pub(super) fn drink(view: &View, mind: &mut Mind) -> Option<Action> {
    let (me, now) = (&view.me, view.tick);
    if now < mind.casts.drink_at || casting(view) {
        return None;
    }
    let low = |g: Gauge| (g.now as f32) < g.max as f32 * THIRSTY;
    let shared = std::sync::Arc::clone(&mind.shared);
    let data = &*shared.data;
    // MP and FP: what a drink would be for
    let mut wants = (false, false);
    if low(me.mp) || low(me.fp) {
        let arms = Arms::of(data, me, mind.class, mind.index);
        let known = me.skills.iter().filter(|s| s.level > 0);
        let mut uses: Vec<&ItemProp> = known
            .filter_map(|s| data.skill(s.skill))
            .filter(|p| use_of(data, p, &arms) == Some(Use::Heal))
            .collect();
        uses.extend(worth_drinks(&shared, view, mind));
        for add in uses
            .into_iter()
            .filter_map(|p| row(data, p, level_of(me, p.id)))
        {
            let (mp, fp) = cost(add);
            wants.0 |= mp > 0 && low(me.mp);
            wants.1 |= fp > 0 && low(me.fp);
        }
        if mind.target.is_none() {
            for add in unpaid(view, mind, &arms) {
                let (mp, fp) = cost(add);
                wants.0 |= mp > me.mp.now;
                wants.1 |= fp > me.fp.now;
            }
        }
    }
    let (b, ready) = [(DST_MP, me.mp, wants.0), (DST_FP, me.fp, wants.1)]
        .into_iter()
        .find_map(|(dst, gauge, uses)| {
            if !uses {
                return None;
            }
            let missing = gauge.max - gauge.now;
            let mut all: Vec<(i32, BagItem, u32)> = me
                .bag
                .iter()
                .filter_map(|b| {
                    let p = data.item(b.item)?;
                    let may = p.limit_level1 == NULL_ID || p.limit_level1 <= me.level;
                    let gives = gives(p, dst);
                    let whole = restores(p, dst, gauge) >= gives.min(missing);
                    (may && gives > 0 && whole).then_some((gives, *b, p.skill_ready))
                })
                .collect();
            all.sort_by_key(|(gives, b, _)| (*gives, b.storage_id));
            // the smallest that fills it up, else the biggest
            let fills = all.iter().find(|(gives, ..)| *gives >= missing);
            fills.or(all.last()).map(|(_, b, ready)| (*b, *ready))
        })?;
    let ready = if ready == NULL_ID { 0 } else { ready };
    let cooldown = (u64::from(ready) * SECOND).div_ceil(1000) + 1;
    mind.casts.drink_at = now + cooldown.clamp(SIP, LONGEST_SIP);
    mind.casts.drank = Some(b.storage_id);
    mind.tally.drinks += 1;
    Some(Action::UseItem {
        storage_id: b.storage_id,
    })
}

/// What a drink gives back at once of `dst` (`DST_MP`, `DST_FP`).
pub fn gives(p: &ItemProp, dst: u32) -> i32 {
    let drink = matches!(p.item_kind2, IK2_REFRESHER | IK2_POTION | IK2_FOOD);
    if !drink || p.circle_time != NULL_ID {
        return 0;
    }
    let slots = p.dest_param.iter().zip(&p.adj_param_val);
    slots
        .filter(|(d, v)| **d == dst && **v > 0)
        .map(|(_, v)| *v)
        .sum()
}

/// What the server really gives for the drink `p` with so much of `dst`: 30 % from its `ability_min` on, unless that fills the pool.
/// (With `features.remove_max_recover_rate` it always gives all. The brains do not know that setting; who waits loses nothing.)
fn restores(p: &ItemProp, dst: u32, of: Gauge) -> i32 {
    let least = p.ability_min.cast_signed();
    potion_restore(dst, of.now, gives(p, dst), of.max, least, false).0 - of.now
}

/// The buff `p` of its second job would end another one, or be ended by it, that is the better one to keep: the server lets a Jester have only one of the three
/// that do something with each of its hits. No row says so, but only those two of a weapon's buffs that change the same second
/// thing are like that. It keeps up the one that it could learn last.
fn gives_way(data: &GameData, me: &Me, p: &ItemProp, arms: &Arms) -> bool {
    let second =
        |p: &ItemProp| row(data, p, p.expert_max).and_then(|add| add.dest_param.get(1).copied());
    let thing = second(p).filter(|d| *d != NULL_ID);
    if p.item_kind1 != JTYPE_PRO || thing.is_none() {
        return false;
    }
    let learned = me.skills.iter().filter(|s| s.level > 0);
    learned.filter_map(|s| data.skill(s.skill)).any(|o| {
        (unlock(o), o.id) > (unlock(p), p.id)
            && (o.item_kind1, o.link_kind) == (p.item_kind1, p.link_kind)
            && second(o) == thing
            && use_of(data, o, arms) == Some(Use::Buff)
    })
}

/// A buff that runs out, or is not there.
struct Missing {
    skill: u32,
    link: u32,
    mp: i32,
    /// It can be cast with what it holds.
    held: bool,
    lasts: u32,
}

/// The buffs it should cast on itself now and could, the longest first. `soon`: also those that run out within this many
/// ticks.
fn missing(view: &View, mind: &Mind, arms: &Arms, soon: u64) -> Vec<Missing> {
    let (data, me) = (&*mind.shared.data, &view.me);
    let there = |id| {
        me.buffs.iter().any(|b| {
            let lasts = b.until.is_none_or(|t| t > view.tick + soon);
            b.kind == BuffKind::Skill && b.id == id && lasts
        })
    };
    let n = |v: u32| i32::try_from(v).unwrap_or(0);
    let stats = ReferStats {
        sta: n(me.stats.sta),
        dex: n(me.stats.dex),
        int: n(me.stats.int),
    };
    let mut all: Vec<Missing> = me
        .skills
        .iter()
        .filter(|s| s.level > 0 && !there(s.skill))
        .filter_map(|s| {
            let p = data.skill(s.skill)?;
            if use_of(data, p, arms) != Some(Use::Buff) || gives_way(data, me, p, arms) {
                return None;
            }
            let add = ready(data, view, &mind.casts, p)?;
            let lasts = lasts(p, add, s.level, stats);
            let enough = lasts >= SHORT_MS || me.mp.now * 2 >= me.mp.max;
            (lasts >= LASTING_MS && enough).then(|| Missing {
                skill: s.skill,
                link: p.link_kind,
                mp: cost(add).0,
                held: in_hand(data, me, p),
                lasts,
            })
        })
        .collect();
    all.sort_by_key(|b| std::cmp::Reverse(b.lasts));
    all
}

/// The buffs that have run out and that it could cast if it had the MP or FP: with what it holds, or with its stick.
fn unpaid<'a>(view: &View, mind: &'a Mind, arms: &Arms) -> Vec<&'a AddSkillProp> {
    let (data, me) = (&*mind.shared.data, &view.me);
    let on = |id| {
        let mut buffs = me.buffs.iter();
        buffs.any(|b| b.kind == BuffKind::Skill && b.id == id)
    };
    me.skills
        .iter()
        .filter(|s| s.level > 0 && !on(s.skill))
        .filter_map(|s| Some((data.skill(s.skill)?, s.level)))
        .filter(|(p, _)| use_of(data, p, arms) == Some(Use::Buff) && !gives_way(data, me, p, arms))
        .filter(|(p, _)| mind.casts.rested(p.id, view.tick))
        .filter(|(p, _)| {
            let stick = || {
                arms.spare == Some(p.link_kind)
                    && has_room(me)
                    && best(data, me, p.link_kind).is_some()
            };
            in_hand(data, me, p) || stick()
        })
        .filter_map(|(p, level)| row(data, p, level))
        .filter(|add| !can_pay(me, add))
        .collect()
}

/// See the module.
#[derive(Default)]
pub struct Skills {
    /// It spends its points at this tick.
    at: Option<u64>,
    /// With this level, job and points there was nothing to raise.
    nothing: Option<(u32, u32, u32)>,
    first: super::points::First,
}

impl Skills {
    fn spend(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let (me, now) = (&view.me, view.tick);
        let raise = |a: &Action| matches!(a, Action::RaiseSkill { .. });
        let failed = |e: &crate::types::Ended| raise(&e.action) && e.end != End::Done;
        if view.ended.iter().any(failed) {
            self.at = Some(now + AGAIN);
        }
        let state = (me.level, me.job, me.skill_points);
        let first = self.first.waits(me.skill_points, now);
        if me.skill_points == 0 || self.nothing == Some(state) {
            return None;
        }
        let wait = || first.then(Actions::none);
        if view.pending.iter().any(raise) {
            return wait();
        }
        if now < *self.at.get_or_insert_with(|| now + mind.dice.ticks(CLICK)) {
            return wait();
        }
        let shared = &mind.shared;
        let motions = shared.motions.as_deref();
        let plan = plan(
            &shared.data,
            &shared.rules,
            motions,
            me,
            mind.class,
            mind.index,
        );
        let first: Vec<_> = plan.into_iter().take(BURST).collect();
        if first.is_empty() || !valid(&shared.data, &shared.rules, me, &first) {
            self.nothing = Some(state);
            self.at = None;
            return None;
        }
        let mut actions = Actions::none();
        for (skill, level) in first {
            let _ = actions.push(Action::RaiseSkill { skill, level });
        }
        // the rest at once after these
        self.at = Some(now);
        Some(actions)
    }

    fn buff(view: &View, mind: &mut Mind) -> Option<Actions> {
        let shared = std::sync::Arc::clone(&mind.shared);
        let (data, me) = (&*shared.data, &view.me);
        let arms = Arms::of(data, me, mind.class, mind.index);
        let hand = on(data, me, PARTS_RWEAPON).map(|p| p.item_kind3);
        let stick = arms.spare.is_some() && hand == arms.spare;
        let all = missing(view, mind, &arms, if stick { RENEW } else { 0 });
        if let Some(b) = all.iter().find(|b| b.held) {
            return Some(Actions::one(Action::CastSkill {
                skill: b.skill,
                target: me.id,
            }));
        }
        // the others need the stick: not for one buff after the other
        let other = all.iter().find(|b| arms.spare == Some(b.link))?;
        // (one that lacks something else, a poster for example, cannot be cast then either)
        let with_it = all.iter().filter(|b| arms.spare == Some(b.link));
        let whole: i32 = with_it.map(|b| b.mp).sum();
        if me.mp.now < whole && (me.mp.now as f32) < me.mp.max as f32 * STICK_MP {
            return None;
        }
        let out = take_out(data, view, &mut mind.casts, other.link)?;
        mind.casts.stick_at = view.tick + RENEW;
        Some(out)
    }
}

impl Behaviour for Skills {
    fn name(&self) -> &'static str {
        "skills"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        if casting(view) || arming(view) {
            return Some(Actions::none());
        }
        self.spend(view, mind)
            .or_else(|| drink(view, mind).map(Actions::one))
            .or_else(|| Self::buff(view, mind))
            .or_else(|| rearm(view, mind))
    }
}
