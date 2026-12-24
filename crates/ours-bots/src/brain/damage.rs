//! What a hit does to a monster, on average, by the server's own formulas (`flyff_rules::combat`): the attack without a
//! skill, and each attack skill.
//!
//! Its stats and weapon count, and the monster's armour, not the buffs and upgrades of the bot. The rolls (a miss, a
//! critical hit, a shot of four times the damage or of none) are averaged over [`ROLLS`] hits with a die of its own, always
//! the same one. The switches are those of retail V15.
//!
//! **With a weapon in each hand** every second swing of a combo hits with both, the left one for three quarters. Attack skills
//! hit with the right one only.

use crate::types::Stats;
use flyff_common::config;
use flyff_common::defs::attribute::KT_MAGIC;
use flyff_common::defs::itemkind::{IK3_BOW, IK3_WAND};
use flyff_common::rng::GameRng;
use flyff_data::props::item::ItemProp;
use flyff_data::props::mover::MoverProp;
use flyff_data::props::skill_add::AddSkillProp;
use flyff_rules::combat::{
    AtkFlags, AtkType, AttackInfo, AttributeTable, CombatConfig, CombatCx, Combatant,
    CombatantView, DamageParam, Hand, SkillRef, apply_dpc, attack_result, damage_multiplier,
    hit_power, magic_hit_power, magic_skill_power, melee_skill_power, post_calc_generic,
    post_calc_magic_skill,
};
use flyff_rules::data::RulesData;
use flyff_rules::dst::DstTable;
use flyff_rules::stats::{BaseStats, EquipCache, MonsterRates, StatInputs, WeaponView};

/// Hits that are averaged.
const ROLLS: u32 = 256;
/// The share of the swings that hit with the left hand too: the second and the fourth of a combo.
const LEFT_SWINGS: f32 = 0.5;

/// Who hits.
#[derive(Clone, Copy)]
pub struct Fighter<'a> {
    /// Its level.
    pub level: u32,
    /// Its job (`JOB_*`).
    pub job: u32,
    /// Its stats.
    pub stats: Stats,
    /// The weapon in its hand; `None`: its fists.
    pub weapon: Option<&'a ItemProp>,
    /// The second weapon in its left hand.
    pub left: Option<&'a ItemProp>,
}

/// The die (SplitMix64).
struct Die(u64);

impl GameRng for Die {
    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z >> 32) as u32
    }
}

/// The damage of one hit by `who` on a monster of the kind `foe`: with the skill (its row and the row of its level), or
/// without one: then of a swing, whatever is in the left hand too.
pub fn average(
    rules: &RulesData,
    who: &Fighter<'_>,
    foe: &MoverProp,
    skill: Option<(&ItemProp, &AddSkillProp)>,
) -> f32 {
    let right = by_hand(rules, who, foe, skill, Hand::Right);
    match (who.left, skill) {
        (Some(_), None) => right + by_hand(rules, who, foe, None, Hand::Left) * LEFT_SWINGS,
        _ => right,
    }
}

/// [`average`] of what the weapon in `hand` does.
fn by_hand(
    rules: &RulesData,
    who: &Fighter<'_>,
    foe: &MoverProp,
    skill: Option<(&ItemProp, &AddSkillProp)>,
    hand: Hand,
) -> f32 {
    let (weapon, other) = match hand {
        Hand::Right => (who.weapon, who.left),
        Hand::Left => (who.left, who.weapon),
    };
    let view = |p| WeaponView::new(p, 0, false);
    let n = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    let (none, table) = (DstTable::default(), AttributeTable::default());
    let config = CombatConfig::from_config(&config::RulesConfig::default());
    let cx = CombatCx::new(&config, &table);
    let me = StatInputs {
        is_player: true,
        level: n(who.level),
        job: n(who.job),
        base: BaseStats {
            str: n(who.stats.str),
            sta: n(who.stats.sta),
            dex: n(who.stats.dex),
            int: n(who.stats.int),
        },
        dst: &none,
        equip_cache: EquipCache::default(),
        weapon: weapon.map(view),
        left_weapon: other.map(view),
        mover_prop: foe,
        rates: MonsterRates::default(),
        sm_attack_up: false,
    };
    let it = StatInputs {
        is_player: false,
        level: n(foe.level),
        job: -1,
        base: BaseStats {
            str: n(foe.str),
            sta: n(foe.sta),
            dex: n(foe.dex),
            int: n(foe.int),
        },
        weapon: None,
        left_weapon: None,
        ..me
    };
    let (a, d) = (Combatant::new(me, rules), Combatant::new(it, rules));
    let kind = weapon.map(|p| p.item_kind3);
    let (flags, param, skill) = match skill {
        Some((p, add)) => (
            if p.skill_type == KT_MAGIC {
                AtkFlags::MAGICSKILL
            } else {
                AtkFlags::MELEESKILL
            },
            DamageParam::skill_attack(p.id, add.skill_lvl),
            SkillRef {
                prop: Some(p),
                add: Some(add),
            },
        ),
        None => (
            match kind {
                Some(IK3_BOW) => AtkFlags::GENERIC | AtkFlags::RANGE,
                Some(IK3_WAND) => AtkFlags::MAGIC,
                _ => AtkFlags::GENERIC,
            },
            DamageParam::default(),
            SkillRef::default(),
        ),
    };
    let mut die = Die(1);
    let mut sum = 0i64;
    for _ in 0..ROLLS {
        // only an arrow can miss
        if kind == Some(IK3_BOW)
            && flags.intersects(AtkFlags::GENERIC)
            && !attack_result(&a, &d, false, &mut die)
        {
            continue;
        }
        let mut info = AttackInfo::new(flags, param);
        info.skill = skill;
        info.hand = hand;
        sum += i64::from(once(&a, &d, &mut info, &cx, &mut die));
    }
    sum as f32 / ROLLS as f32
}

/// One hit, as `calc_atk` and `post_calc_damage` of the server's arbiter go through it.
fn once(
    a: &dyn CombatantView,
    d: &dyn CombatantView,
    info: &mut AttackInfo<'_>,
    cx: &CombatCx<'_>,
    die: &mut Die,
) -> i32 {
    let atk = match info.atk_type() {
        AtkType::Force => 0,
        AtkType::MeleeSkill => melee_skill_power(a, d, info, die),
        AtkType::MagicSkill => magic_skill_power(a, d, info, cx.cfg, die),
        AtkType::Magic => magic_hit_power(a, info.charge_level(), cx, die),
        AtkType::Generic => hit_power(a, d, info, cx, die),
    }
    .max(0);
    let damage = if info.flags.intersects(AtkFlags::MAGICSKILL) {
        post_calc_magic_skill(a, d, atk, info, cx)
    } else if info.flags.intersects(AtkFlags::GENERIC) {
        post_calc_generic(a, d, atk, info, cx, die)
    } else {
        apply_dpc(d, a, atk, info, cx, die)
    };
    if damage <= 0 {
        return 0;
    }
    (damage as f32 * damage_multiplier(a, d, info, cx, die)) as i32
}
