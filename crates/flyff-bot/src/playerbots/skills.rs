//! The skills a playerbot fights with (`Documents/Flyff/notes/playerbots.md`, session 33). In v6 a skill levels by being used (each
//! cast takes PXP, which kills fill; no skill points), so using them is the levelling. Each archetype has its attack skills, best
//! first, with the level the v6 data asks for (`req_dis_lv`); the bot casts the best one it has, has the level for and was not
//! refused lately (a skill behind another one's level, or no MP / FP: the server's `ClearUseSkill`). Assists heal themselves.

use super::names::Archetype;
use crate::bot::Bot;
use flyff_common::defs::itemkind::IK3_BOW;
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::skill::{
    SI_ACR_BOW_AIMEDSHOT, SI_ACR_BOW_JUNKBOW, SI_ACR_BOW_SILENTSHOT, SI_ACR_SUP_BOWMASTER,
    SI_ACR_SUP_SLOWSTEP, SI_ACR_SUP_YOYOMASTER, SI_ACR_YOYO_CROSSLINE, SI_ASS_CHEER_STONEHAND,
    SI_ASS_HEAL_HEALING, SI_ASS_KNU_BURSTCRACK, SI_ASS_KNU_TAMPINGHOLE, SI_MAG_EARTH_SPIKESTONE,
    SI_MAG_ELECTRICITY_LIGHTINGBALL, SI_MAG_FIRE_BOOMERANG, SI_MAG_MAG_MENTALSTRIKE,
    SI_MAG_WATER_ICEMISSILE, SI_MAG_WIND_SWORDWIND, SI_MER_ONE_BLINDSIDE, SI_MER_ONE_BLOODYSTRIKE,
    SI_MER_ONE_KEENWHEEL, SI_MER_ONE_SPLMASH, SI_VAG_ONE_BRANDISH, SI_VAG_ONE_CLEANHIT,
    SI_VAG_ONE_OVERCUTTER,
};

/// The vagrant's sword skills (Clean Hit 3, Brandish 5, Over Cutter 10).
const VAGRANT: &[(u32, u32)] = &[
    (SI_VAG_ONE_OVERCUTTER, 10),
    (SI_VAG_ONE_BRANDISH, 5),
    (SI_VAG_ONE_CLEANHIT, 3),
];
/// Mercenary (Splmash 15, Keenwheel 18, Bloody Strike 20, Blindside 24), then the vagrant's.
const MERCENARY: &[(u32, u32)] = &[
    (SI_MER_ONE_BLINDSIDE, 24),
    (SI_MER_ONE_BLOODYSTRIKE, 20),
    (SI_MER_ONE_KEENWHEEL, 18),
    (SI_MER_ONE_SPLMASH, 15),
    (SI_VAG_ONE_OVERCUTTER, 10),
    (SI_VAG_ONE_BRANDISH, 5),
    (SI_VAG_ONE_CLEANHIT, 3),
];
/// The yoyo (Slow Step 15, Cross Line 30).
const YOYO: &[(u32, u32)] = &[(SI_ACR_YOYO_CROSSLINE, 30), (SI_ACR_SUP_SLOWSTEP, 15)];
/// The bow (Junk Arrow 15, Silent Shot 30, Aimed Shot 35; v6 `propSkill.txt`). Arrow Rain (50, an area) and Auto Shot (45) later.
const BOW: &[(u32, u32)] = &[
    (SI_ACR_BOW_AIMEDSHOT, 35),
    (SI_ACR_BOW_SILENTSHOT, 30),
    (SI_ACR_BOW_JUNKBOW, 15),
];
/// The magician's bolts (Mental Strike 15; the elements at 18 and 20).
const MAGICIAN: &[(u32, u32)] = &[
    (SI_MAG_WATER_ICEMISSILE, 20),
    (SI_MAG_WIND_SWORDWIND, 20),
    (SI_MAG_FIRE_BOOMERANG, 18),
    (SI_MAG_ELECTRICITY_LIGHTINGBALL, 18),
    (SI_MAG_EARTH_SPIKESTONE, 18),
    (SI_MAG_MAG_MENTALSTRIKE, 15),
];
/// The fist (Tamping Hole 20, Burst Crack 28).
const FIST: &[(u32, u32)] = &[(SI_ASS_KNU_BURSTCRACK, 28), (SI_ASS_KNU_TAMPINGHOLE, 20)];

/// The attack skills for the weapon in hand: a Ranger's bow has its own, else those of [`attack_skills`].
pub fn attack_skills_with(
    job: u32,
    a: Archetype,
    held_kind3: Option<u32>,
) -> &'static [(u32, u32)] {
    if job != JOB_VAGRANT && a == Archetype::Ranger && held_kind3 == Some(IK3_BOW) {
        return BOW;
    }
    attack_skills(job, a)
}

/// The attack skills of a bot of `job` and archetype `a`, best first, with the level each needs (a Ranger's before its bow).
pub fn attack_skills(job: u32, a: Archetype) -> &'static [(u32, u32)] {
    if job == JOB_VAGRANT {
        return VAGRANT;
    }
    match a {
        Archetype::Blade | Archetype::Knight => MERCENARY,
        Archetype::Ranger | Archetype::Jester => YOYO,
        Archetype::Psykeeper | Archetype::Elementor => MAGICIAN,
        Archetype::Billposter => FIST,
        // a stick has no attack skill: the Ringmasters' skills are buffs and heals
        Archetype::Ringmaster | Archetype::FullAssist => &[],
    }
}

/// Skills the server refused lately: until which frame they are left alone.
#[derive(Default)]
pub struct Refusals(Vec<(u32, u64)>);

/// How long a refused skill is left alone (3 min: its prerequisite may level meanwhile, MP and FP come back).
const REFUSED_FRAMES: u64 = 3 * 60 * 60;

impl Refusals {
    /// `skill` was refused at frame `now`.
    pub fn note(&mut self, skill: u32, now: u64) {
        self.0.retain(|(s, _)| *s != skill);
        self.0.push((skill, now + REFUSED_FRAMES));
    }

    /// Every skill is tried again (MP or FP came back: the refusals were most likely for them).
    pub fn clear(&mut self) {
        self.0.clear();
    }

    fn refused(&self, skill: u32, now: u64) -> bool {
        self.0.iter().any(|(s, until)| *s == skill && *until > now)
    }
}

/// The attack skill the bot casts in its next fight: the best of its list that it has, has the level for and was not refused lately.
pub fn pick(b: &Bot, level: u32, a: Archetype, refused: &Refusals) -> Option<u32> {
    let job = u32::try_from(b.skills().job).unwrap_or(JOB_VAGRANT);
    let now = b.frame();
    attack_skills_with(job, a, super::gear::held_kind3(b))
        .iter()
        .find(|(id, need)| {
            *need <= level
                && b.skills().slot_of(*id).is_some()
                && prerequisite(*id).is_none_or(|(pre, lv)| b.skills().level_of(pre) >= lv)
                && !refused.refused(*id, now)
        })
        .map(|(id, _)| *id)
}

/// The skill (and its level) that `id` needs first (v6 `propSkill.txt` `dwReSkill1` / `dwReSkillLevel1`; none of these has a second).
/// Skills level by use, so the bot casts the one below until this opens; before (the user, 2026-12-06), a level-25 Magician picked
/// Ice Missile (Mental Strike 3) with every skill at 1, was refused fight after fight and only swung its staff.
fn prerequisite(id: u32) -> Option<(u32, u32)> {
    Some(match id {
        SI_VAG_ONE_BRANDISH => (SI_VAG_ONE_CLEANHIT, 3),
        SI_VAG_ONE_OVERCUTTER => (SI_VAG_ONE_BRANDISH, 3),
        SI_MER_ONE_KEENWHEEL => (SI_MER_ONE_SPLMASH, 4),
        SI_MER_ONE_BLOODYSTRIKE => (SI_MER_ONE_SPLMASH, 3),
        SI_MER_ONE_BLINDSIDE => (SI_MER_ONE_KEENWHEEL, 6),
        SI_ACR_YOYO_CROSSLINE => (SI_ACR_SUP_YOYOMASTER, 4),
        SI_ACR_BOW_SILENTSHOT => (SI_ACR_SUP_BOWMASTER, 4),
        SI_ACR_BOW_AIMEDSHOT => (SI_ACR_SUP_BOWMASTER, 5),
        SI_ASS_KNU_TAMPINGHOLE => (SI_ASS_HEAL_HEALING, 3),
        SI_ASS_KNU_BURSTCRACK => (SI_ASS_CHEER_STONEHAND, 4),
        SI_MAG_FIRE_BOOMERANG => (SI_MAG_MAG_MENTALSTRIKE, 3),
        SI_MAG_WIND_SWORDWIND => (SI_MAG_MAG_MENTALSTRIKE, 5),
        SI_MAG_WATER_ICEMISSILE => (SI_MAG_MAG_MENTALSTRIKE, 3),
        SI_MAG_ELECTRICITY_LIGHTINGBALL => (SI_MAG_MAG_MENTALSTRIKE, 5),
        SI_MAG_EARTH_SPIKESTONE => (SI_MAG_MAG_MENTALSTRIKE, 2),
        _ => return None,
    })
}

/// An Assist heals itself with Heal (level 15) when it has the skill and it was not refused lately.
pub fn heal_skill(b: &Bot, refused: &Refusals) -> Option<u32> {
    (b.skills().slot_of(SI_ASS_HEAL_HEALING).is_some()
        && !refused.refused(SI_ASS_HEAL_HEALING, b.frame()))
    .then_some(SI_ASS_HEAL_HEALING)
}
