//! The skills a playerbot fights with (`Documents/Flyff/notes/playerbots.md`, session 33). In v6 a skill levels by being used (each
//! cast takes PXP, which kills fill; no skill points), so using them is the levelling. Each archetype has its attack skills, best
//! first, with the level the v6 data asks for (`req_dis_lv`); the bot casts the best one it has, has the level for and was not
//! refused lately (a skill behind another one's level, or no MP / FP: the server's `ClearUseSkill`). Assists heal themselves.

use super::names::Archetype;
use crate::bot::Bot;
use flyff_common::defs::itemkind::{IK3_AXE, IK3_BOW, IK3_CHEERSTICK, IK3_SWD, IK3_WAND, IK3_YOYO};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_common::defs::skill::{
    SI_ACR_BOW_AIMEDSHOT, SI_ACR_BOW_JUNKBOW, SI_ACR_BOW_SILENTSHOT, SI_ACR_SUP_BOWMASTER,
    SI_ACR_SUP_SLOWSTEP, SI_ACR_SUP_YOYOMASTER, SI_ACR_YOYO_CROSSLINE, SI_ASS_CHEER_ACCURACY,
    SI_ASS_CHEER_BEEFUP, SI_ASS_CHEER_CANNONBALL, SI_ASS_CHEER_CATSREFLEX,
    SI_ASS_CHEER_CIRCLEHEALING, SI_ASS_CHEER_HASTE, SI_ASS_CHEER_HEAPUP, SI_ASS_CHEER_MENTALSIGN,
    SI_ASS_CHEER_QUICKSTEP, SI_ASS_CHEER_STONEHAND, SI_ASS_HEAL_HEALING, SI_ASS_HEAL_PATIENCE,
    SI_ASS_HEAL_PREVENTION, SI_ASS_HEAL_RESURRECTION, SI_ASS_KNU_BURSTCRACK,
    SI_ASS_KNU_TAMPINGHOLE, SI_BIL_KNU_BELIALSMESHING, SI_BIL_KNU_BLOODFIST,
    SI_BIL_KNU_PIERCINGSERPENT, SI_BIL_KNU_SONICHAND, SI_BIL_PST_ASALRAALAIKUM,
    SI_BIL_PST_BARAQIJALESNA, SI_BIL_PST_BGVURTIALBOLD, SI_BLD_DOUBLE_ARMORPENETRATE,
    SI_BLD_DOUBLE_CROSSSTRIKE, SI_BLD_DOUBLE_SONICBLADE, SI_BLD_DOUBLEAX_HAWKATTACK,
    SI_BLD_DOUBLEAX_SPRINGATTACK, SI_BLD_DOUBLESW_BLADEDANCE, SI_BLD_DOUBLESW_SILENTSTRIKE,
    SI_BLD_SUP_BERSERK, SI_ELE_EARTH_EARTHMASTER, SI_ELE_EARTH_STONESPEAR,
    SI_ELE_ELECTRICITY_LIGHTINGMASTER, SI_ELE_FIRE_FIREBIRD, SI_ELE_FIRE_FIREMASTER,
    SI_ELE_WATER_ICESHARK, SI_ELE_WATER_WATERMASTER, SI_ELE_WIND_WINDMASTER, SI_JST_SUP_POISON,
    SI_JST_YOYO_BACKSTAB, SI_JST_YOYO_CRITICALSWING, SI_JST_YOYO_VATALSTAB, SI_KNT_SUP_GUARD,
    SI_KNT_SUP_PAINREFLECTION, SI_KNT_SUP_RAGE, SI_KNT_TWO_POWERSWING, SI_KNT_TWOAX_PAINDEALER,
    SI_KNT_TWOAX_POWERSTUMP, SI_KNT_TWOSW_CHARGE, SI_KNT_TWOSW_EARTHDIVIDER,
    SI_MAG_EARTH_SPIKESTONE, SI_MAG_ELECTRICITY_LIGHTINGBALL, SI_MAG_FIRE_BOOMERANG,
    SI_MAG_MAG_MENTALSTRIKE, SI_MAG_WATER_ICEMISSILE, SI_MAG_WIND_SWORDWIND, SI_MER_ONE_BLINDSIDE,
    SI_MER_ONE_BLOODYSTRIKE, SI_MER_ONE_KEENWHEEL, SI_MER_ONE_SPLMASH, SI_MER_SUP_AXEMASTER,
    SI_MER_SUP_BLAZINGSWORD, SI_MER_SUP_SMITEAXE, SI_MER_SUP_SWORDMASTER, SI_PSY_NLG_CRUCIOSPELL,
    SI_PSY_NLG_DEMONOLGY, SI_PSY_PSY_PSYCHICBOMB, SI_PSY_PSY_SPRITBOMB, SI_RAG_BOW_FLAMEARROW,
    SI_RAG_BOW_ICEARROW, SI_RAG_BOW_PIRCINGARROW, SI_RAG_BOW_POISONARROW, SI_RAG_BOW_SILENTARROW,
    SI_RAG_BOW_TRIPLESHOT, SI_RAG_SUP_FASTATTACK, SI_RAG_SUP_NATURE, SI_RIN_SUP_HOLYGUARD,
    SI_RIN_SUP_PROTECT, SI_RIN_SUP_SPIRITUREFORTUNE, SI_VAG_ONE_BRANDISH, SI_VAG_ONE_CLEANHIT,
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

// The second jobs (level 60, v6 `propSkill.txt`: `dwReqDisLV`, `dwHanded`, `dwLinkKind`). Single-target attacks only (`dwExeTarget`
// 17 melee, 14 at range); the areas (Psychic Wall, Thunder Strike, Meteo Shower, ...) and the debuffs (Holy Cross, Satanolgy)
// later. Each ends with its first job's list: those work on (none of them asks for a hand count).

/// Knight with a two-handed sword (every Knight skill needs two hands): Power Swing 75, Earth Divider 65, Charge 60.
const KNIGHT_SWORD: &[(u32, u32)] = &[
    (SI_KNT_TWO_POWERSWING, 75),
    (SI_KNT_TWOSW_EARTHDIVIDER, 65),
    (SI_KNT_TWOSW_CHARGE, 60),
    (SI_MER_ONE_BLINDSIDE, 24),
    (SI_MER_ONE_BLOODYSTRIKE, 20),
    (SI_MER_ONE_KEENWHEEL, 18),
    (SI_MER_ONE_SPLMASH, 15),
];
/// Knight with a two-handed axe: Power Swing 75, Power Stump 65, Pain Dealer 60.
const KNIGHT_AXE: &[(u32, u32)] = &[
    (SI_KNT_TWO_POWERSWING, 75),
    (SI_KNT_TWOAX_POWERSTUMP, 65),
    (SI_KNT_TWOAX_PAINDEALER, 60),
    (SI_MER_ONE_BLINDSIDE, 24),
    (SI_MER_ONE_BLOODYSTRIKE, 20),
    (SI_MER_ONE_KEENWHEEL, 18),
    (SI_MER_ONE_SPLMASH, 15),
];
/// Blade with two swords (every Blade skill needs both hands full): Cross Strike 75, Sonic Blade 70, Blade Dance 65, Armor
/// Penetrate 62, Silent Strike 60.
const BLADE_SWORD: &[(u32, u32)] = &[
    (SI_BLD_DOUBLE_CROSSSTRIKE, 75),
    (SI_BLD_DOUBLE_SONICBLADE, 70),
    (SI_BLD_DOUBLESW_BLADEDANCE, 65),
    (SI_BLD_DOUBLE_ARMORPENETRATE, 62),
    (SI_BLD_DOUBLESW_SILENTSTRIKE, 60),
    (SI_MER_ONE_BLINDSIDE, 24),
    (SI_MER_ONE_BLOODYSTRIKE, 20),
    (SI_MER_ONE_KEENWHEEL, 18),
    (SI_MER_ONE_SPLMASH, 15),
];
/// Blade with an axe in the right hand: Cross Strike 75, Sonic Blade 70, Hawk Attack 65, Armor Penetrate 62, Spring Attack 60.
const BLADE_AXE: &[(u32, u32)] = &[
    (SI_BLD_DOUBLE_CROSSSTRIKE, 75),
    (SI_BLD_DOUBLE_SONICBLADE, 70),
    (SI_BLD_DOUBLEAX_HAWKATTACK, 65),
    (SI_BLD_DOUBLE_ARMORPENETRATE, 62),
    (SI_BLD_DOUBLEAX_SPRINGATTACK, 60),
    (SI_MER_ONE_BLINDSIDE, 24),
    (SI_MER_ONE_BLOODYSTRIKE, 20),
    (SI_MER_ONE_KEENWHEEL, 18),
    (SI_MER_ONE_SPLMASH, 15),
];
/// Jester (yoyo): Vatal Stab 80, Back Step 70 (Hit of Penya 75 is left out: it pays with penya).
const JESTER: &[(u32, u32)] = &[
    (SI_JST_YOYO_VATALSTAB, 80),
    (SI_JST_YOYO_BACKSTAB, 70),
    (SI_ACR_YOYO_CROSSLINE, 30),
    (SI_ACR_SUP_SLOWSTEP, 15),
];
/// Ranger (bow, arrows): Triple Shot 80, Silent Arrow 75, Piercing Arrow 70, Flame / Ice / Poison Arrow 60.
const RANGER_BOW: &[(u32, u32)] = &[
    (SI_RAG_BOW_TRIPLESHOT, 80),
    (SI_RAG_BOW_SILENTARROW, 75),
    (SI_RAG_BOW_PIRCINGARROW, 70),
    (SI_RAG_BOW_FLAMEARROW, 60),
    (SI_RAG_BOW_ICEARROW, 60),
    (SI_RAG_BOW_POISONARROW, 60),
    (SI_ACR_BOW_AIMEDSHOT, 35),
    (SI_ACR_BOW_SILENTSHOT, 30),
    (SI_ACR_BOW_JUNKBOW, 15),
];
/// Psykeeper (wand): Spirit Bomb 65, Psychic Bomb 60, Demonolgy 60.
const PSYKEEPER: &[(u32, u32)] = &[
    (SI_PSY_PSY_SPRITBOMB, 65),
    (SI_PSY_PSY_PSYCHICBOMB, 60),
    (SI_PSY_NLG_DEMONOLGY, 60),
    (SI_MAG_WATER_ICEMISSILE, 20),
    (SI_MAG_WIND_SWORDWIND, 20),
    (SI_MAG_FIRE_BOOMERANG, 18),
    (SI_MAG_ELECTRICITY_LIGHTINGBALL, 18),
    (SI_MAG_EARTH_SPIKESTONE, 18),
    (SI_MAG_MAG_MENTALSTRIKE, 15),
];
/// Elementor (staff): Iceshark, Firebird, Stone Spear 60.
const ELEMENTOR: &[(u32, u32)] = &[
    (SI_ELE_WATER_ICESHARK, 60),
    (SI_ELE_FIRE_FIREBIRD, 60),
    (SI_ELE_EARTH_STONESPEAR, 60),
    (SI_MAG_WATER_ICEMISSILE, 20),
    (SI_MAG_WIND_SWORDWIND, 20),
    (SI_MAG_FIRE_BOOMERANG, 18),
    (SI_MAG_ELECTRICITY_LIGHTINGBALL, 18),
    (SI_MAG_EARTH_SPIKESTONE, 18),
    (SI_MAG_MAG_MENTALSTRIKE, 15),
];
/// Billposter (knuckles): Asalraalaikum 80, Sonichand 75, Bgvur Tialbold 70, Piercing Serpent 70, Baraqijal Esna 65, Blood Fist
/// 65, Belial Smeshing 60. The three poster skills (`SI_BIL_PST_*`) need a Skill Poster worn ([`super::gear::ammo_kind`]).
const BILLPOSTER: &[(u32, u32)] = &[
    (SI_BIL_PST_ASALRAALAIKUM, 80),
    (SI_BIL_KNU_SONICHAND, 75),
    (SI_BIL_PST_BGVURTIALBOLD, 70),
    (SI_BIL_KNU_PIERCINGSERPENT, 70),
    (SI_BIL_PST_BARAQIJALESNA, 65),
    (SI_BIL_KNU_BLOODFIST, 65),
    (SI_BIL_KNU_BELIALSMESHING, 60),
    (SI_ASS_KNU_BURSTCRACK, 28),
    (SI_ASS_KNU_TAMPINGHOLE, 20),
];

/// The attack skills for the weapon in hand: a Ranger's bow has its own, a Knight's and a Blade's sword or axe theirs, else those
/// of [`attack_skills`].
pub fn attack_skills_with(
    job: u32,
    a: Archetype,
    held_kind3: Option<u32>,
) -> &'static [(u32, u32)] {
    let pro = super::jobs::is_pro(job);
    match (a, held_kind3) {
        (Archetype::Ranger, Some(IK3_BOW)) if job != JOB_VAGRANT => {
            if pro {
                RANGER_BOW
            } else {
                BOW
            }
        }
        (Archetype::Knight, Some(IK3_AXE)) if pro => KNIGHT_AXE,
        (Archetype::Blade, Some(IK3_AXE)) if pro => BLADE_AXE,
        _ => attack_skills(job, a),
    }
}

/// The attack skills of a bot of `job` and archetype `a`, best first, with the level each needs (a Ranger's before its bow; a
/// Knight's and a Blade's with a sword).
pub fn attack_skills(job: u32, a: Archetype) -> &'static [(u32, u32)] {
    if job == JOB_VAGRANT {
        return VAGRANT;
    }
    if super::jobs::is_pro(job) {
        return match a {
            Archetype::Knight => KNIGHT_SWORD,
            Archetype::Blade => BLADE_SWORD,
            Archetype::Jester => JESTER,
            Archetype::Ranger => YOYO,
            Archetype::Psykeeper => PSYKEEPER,
            Archetype::Elementor => ELEMENTOR,
            Archetype::Billposter => BILLPOSTER,
            Archetype::Ringmaster | Archetype::FullAssist => &[],
        };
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

    /// `skill` was refused at frame `now` for a passing reason: left alone only `frames` (a heal is wanted again soon).
    pub fn note_for(&mut self, skill: u32, now: u64, frames: u64) {
        self.0.retain(|(s, _)| *s != skill);
        self.0.push((skill, now + frames));
    }

    /// Every skill is tried again (MP or FP came back: the refusals were most likely for them).
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// `skill` was refused lately.
    pub fn refused(&self, skill: u32, now: u64) -> bool {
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

/// A buff a bot keeps on itself: the skill, the level the v6 data asks for (`dwReqDisLV`), and the weapon kind it needs
/// (`dwLinkKind`), if any.
type Buff = (u32, u32, Option<u32>);

/// The Mercenary line (Blade, Knight): the weapon's own (Blazing Sword / Smite Axe 25, the masteries 30); Knight Guard 62, Rage
/// 65, Pain Reflection 70; Blade Berserk 65. Impower Weapon is left out (it needs an element-enchanted weapon).
const MERCENARY_BUFFS: &[Buff] = &[
    (SI_MER_SUP_BLAZINGSWORD, 25, Some(IK3_SWD)),
    (SI_MER_SUP_SMITEAXE, 25, Some(IK3_AXE)),
    (SI_MER_SUP_SWORDMASTER, 30, Some(IK3_SWD)),
    (SI_MER_SUP_AXEMASTER, 30, Some(IK3_AXE)),
    (SI_KNT_SUP_GUARD, 62, None),
    (SI_KNT_SUP_RAGE, 65, None),
    (SI_KNT_SUP_PAINREFLECTION, 70, None),
    (SI_BLD_SUP_BERSERK, 65, None),
];
/// The Acrobat line (Ranger, Jester): the weapon's mastery 20 (not Fast Walker: a 15 s sprint, measured 2026-12-06, recast before
/// every fight); Jester Enchant Poison 60 (one enchant: they
/// replace each other), Critical Swing 65 (a self buff, `dwExeTarget` 1); Ranger Fast Shot 65, Nature 70.
const ACROBAT_BUFFS: &[Buff] = &[
    (SI_ACR_SUP_YOYOMASTER, 20, Some(IK3_YOYO)),
    (SI_ACR_SUP_BOWMASTER, 20, Some(IK3_BOW)),
    (SI_JST_SUP_POISON, 60, Some(IK3_YOYO)),
    (SI_JST_YOYO_CRITICALSWING, 65, Some(IK3_YOYO)),
    (SI_RAG_SUP_FASTATTACK, 65, Some(IK3_BOW)),
    (SI_RAG_SUP_NATURE, 70, None),
];
/// The Magician line: none at the first job; Psykeeper Crucio Spell 60 (wand); Elementor the five element masters 70.
const MAGICIAN_BUFFS: &[Buff] = &[
    (SI_PSY_NLG_CRUCIOSPELL, 60, Some(IK3_WAND)),
    (SI_ELE_FIRE_FIREMASTER, 70, None),
    (SI_ELE_WATER_WATERMASTER, 70, None),
    (SI_ELE_WIND_WINDMASTER, 70, None),
    (SI_ELE_EARTH_EARTHMASTER, 70, None),
    (SI_ELE_ELECTRICITY_LIGHTINGMASTER, 70, None),
];
/// The Assist line (Ringmaster, full Assist; the user, 2026-12-06: every Assist buffs itself, and again when a buff runs out): the
/// cheers 18-35, each with a cheer stick in hand (v6 `dwLinkKind`); Prevention 30 (a self buff in v6 that heals before a death;
/// the user, 2026-12-07); Ringmaster Protect 60, Holyguard and Spiriture Fortune 65 (with a Bless Poster worn).
const ASSIST_BUFFS: &[Buff] = &[
    (SI_ASS_HEAL_PATIENCE, 18, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_MENTALSIGN, 18, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_HEAPUP, 20, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_QUICKSTEP, 20, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_BEEFUP, 25, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_HASTE, 25, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_CATSREFLEX, 28, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_ACCURACY, 30, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_CANNONBALL, 35, Some(IK3_CHEERSTICK)),
    (SI_ASS_HEAL_PREVENTION, 30, Some(IK3_CHEERSTICK)),
    (SI_RIN_SUP_PROTECT, 60, Some(IK3_CHEERSTICK)),
    (SI_RIN_SUP_HOLYGUARD, 65, Some(IK3_CHEERSTICK)),
    (SI_RIN_SUP_SPIRITUREFORTUNE, 65, Some(IK3_CHEERSTICK)),
];
/// The Billposter: the same cheers, cast with the stick it keeps in its bag (it fights with knuckles: the brain swaps and swaps
/// back), and Stonehand, a cheer for knuckle fighters (the user, 2026-12-06: not for a stick's Assist); Asmodeus: see below.
const BILLPOSTER_BUFFS: &[Buff] = &[
    (SI_ASS_HEAL_PATIENCE, 18, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_MENTALSIGN, 18, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_HEAPUP, 20, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_QUICKSTEP, 20, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_BEEFUP, 25, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_HASTE, 25, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_STONEHAND, 25, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_CATSREFLEX, 28, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_ACCURACY, 30, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_CANNONBALL, 35, Some(IK3_CHEERSTICK)),
    (SI_ASS_HEAL_PREVENTION, 30, Some(IK3_CHEERSTICK)),
    // Asmodeus 60 (knuckles and a Skill Poster) is left out for now: in a grind, after one cast the server dropped every
    // later action of the bot (`ACT_DROP`, step 20 of the skill start) for the rest of the run, 0 kills; without it the same
    // Billposter with its poster made 754 (2026-12-07, `notes/known-issues.md`). Back in once that is understood.
    // (SI_BIL_PST_ASMODEUS, 60, Some(IK3_KNUCKLEHAMMER)),
];

/// The cheers a Billposter casts on its party (the user, 2026-12-09: "bps should also be able to buff but not as good as rms"):
/// five of the Assist's, against a Ringmaster's whole list, and practised at half a Ringmaster's pace ([`practised`]). Claude's
/// pick: the stats and speeds a fighter feels (HP, STR, STA, walk, attack speed).
const BILLPOSTER_PARTY_BUFFS: &[Buff] = &[
    (SI_ASS_HEAL_PATIENCE, 18, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_HEAPUP, 20, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_QUICKSTEP, 20, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_BEEFUP, 25, Some(IK3_CHEERSTICK)),
    (SI_ASS_CHEER_HASTE, 25, Some(IK3_CHEERSTICK)),
];

/// The weapon kind a skill must be cast with, for the Assist line (the January 2006 `propSkill.txt`: Heal, Resurrection, Circle
/// Healing and every cheer need `IK3_CHEERSTICK`); `None` for the others. A Billposter fights with knuckles: it puts its stick on
/// first (the user's play test of 2026-12-09: "bps should also res"; the server refused its Resurrection and Heal).
pub fn weapon_for(id: u32) -> Option<u32> {
    if matches!(
        id,
        SI_ASS_HEAL_HEALING | SI_ASS_HEAL_RESURRECTION | SI_ASS_CHEER_CIRCLEHEALING
    ) {
        return Some(IK3_CHEERSTICK);
    }
    ASSIST_BUFFS
        .iter()
        .chain(BILLPOSTER_BUFFS)
        .find(|(b, _, _)| *b == id)
        .and_then(|(_, _, w)| *w)
}

/// The buffs archetype `a` keeps on itself (the second job's included: a bot without that job has none of its skills).
pub fn buffs_of(a: Archetype) -> &'static [Buff] {
    match a {
        Archetype::Blade | Archetype::Knight => MERCENARY_BUFFS,
        Archetype::Ranger | Archetype::Jester => ACROBAT_BUFFS,
        Archetype::Psykeeper | Archetype::Elementor => MAGICIAN_BUFFS,
        Archetype::Ringmaster | Archetype::FullAssist => ASSIST_BUFFS,
        Archetype::Billposter => BILLPOSTER_BUFFS,
    }
}

/// The buffs the bot should cast on itself now, with the weapon kind each needs: of its archetype's, those it has the level and
/// the skill for, whose weapon it holds or has in its bag, that are not on it and were not refused lately. A vagrant has none.
pub fn missing_buffs(
    b: &Bot,
    level: u32,
    a: Archetype,
    refused: &Refusals,
) -> Vec<(u32, Option<u32>)> {
    if u32::try_from(b.skills().job).unwrap_or(JOB_VAGRANT) == JOB_VAGRANT {
        return Vec::new();
    }
    let held = super::gear::held_kind3(b);
    let job = u32::try_from(b.skills().job).unwrap_or(JOB_VAGRANT);
    let now = b.frame();
    buffs_of(a)
        .iter()
        .filter(|(id, need, weapon)| {
            *need <= level
                && b.skills().slot_of(*id).is_some()
                && prerequisites_met(b, *id)
                // a buff of the weapon in hand; one of another weapon only when the bot does not fight with that kind (the
                // Billposter's stick): a mastery goes when its weapon is put away, so a Knight with a sword and an axe swapped back
                // and forth and kept neither (the user, 2026-12-07)
                && weapon.is_none_or(|w| {
                    held == Some(w)
                        || (!super::gear::fights_with(job, a, w)
                            && super::gear::bag_weapon(b, w).is_some())
                })
                && !b.buffs().has(crate::bot::buffs::BUFF_SKILL, *id)
                && !refused.refused(*id, now)
        })
        .map(|(id, _, weapon)| (*id, *weapon))
        .collect()
}

/// The bot has the skills (at their levels) that skill `id` needs first (the data's `dwReSkill1/2`; the server refuses the cast
/// at step 14 otherwise, with a plain text the bot does not read as a reason: a party buffer cast Patience 146 times, session 46).
pub fn prerequisites_met(b: &Bot, id: u32) -> bool {
    b.shared.skill(id).is_none_or(|row| {
        row.needs.iter().all(|&(need, level)| {
            need == 0 || need == crate::bot::skills::NULL_ID || b.skills().level_of(need) >= level
        })
    })
}

/// Skill `id` if the bot has it and it was not refused lately (Resurrection, Circle Healing: the party's support skills).
pub fn known(b: &Bot, id: u32, refused: &Refusals) -> Option<u32> {
    (b.skills().slot_of(id).is_some()
        && prerequisites_met(b, id)
        && !refused.refused(id, b.frame()))
    .then_some(id)
}

/// The buffs of `a`'s list that work only on the caster (v6 `dwExeTarget` `EXT_SELFCHGPARAMET` / `EXT_OBJCHGPARAMET`): Prevention
/// and Stonehand. The rest of the Assists' list is `EXT_ANOTHERWITH`, for any member (the January 2006 `propSkill.txt`).
pub fn self_only(id: u32) -> bool {
    matches!(id, SI_ASS_HEAL_PREVENTION | SI_ASS_CHEER_STONEHAND)
}

/// The buffs a party Assist (Ringmaster, Full Assist) casts on its members and itself (session 46): of its list, those it has the
/// level and the skill for, whose weapon is in hand (no swap for a party buff: these fight with the stick), not refused lately. The
/// `bool` says the buff is for the caster only ([`self_only`]).
pub fn party_buffs(b: &Bot, level: u32, a: Archetype, refused: &Refusals) -> Vec<(u32, bool)> {
    let list = match a {
        Archetype::Ringmaster | Archetype::FullAssist => ASSIST_BUFFS,
        Archetype::Billposter => BILLPOSTER_PARTY_BUFFS,
        _ => return Vec::new(),
    };
    if u32::try_from(b.skills().job).unwrap_or(JOB_VAGRANT) == JOB_VAGRANT {
        return Vec::new();
    }
    let held = super::gear::held_kind3(b);
    let now = b.frame();
    list.iter()
        .filter(|(id, need, weapon)| {
            *need <= level
                && b.skills().slot_of(*id).is_some()
                && prerequisites_met(b, *id)
                // in hand, or in the bag to put on for the cast (the Billposter's stick)
                && weapon.is_none_or(|w| held == Some(w) || super::gear::bag_weapon(b, w).is_some())
                && !refused.refused(*id, now)
        })
        .map(|(id, _, _)| (*id, self_only(*id)))
        .collect()
}

/// Character levels per level of a practised skill ([`practised`]).
pub const PRACTICE_LEVELS: u32 = 4;
/// The level Heal becomes usable (v6 `propSkill.txt`, `dwReqDisLV`).
const HEAL_LEVEL: u32 = 15;

/// The skills a bot of `job` and archetype `a` is taken to have practised at character level `level`, with the skill level each has
/// reached: `1 + (level - the skill's level) / PRACTICE_LEVELS` (the server keeps it within the skill's maximum and the skills the
/// character has). Its attack skills (the bow's too for a Ranger, the axe's for a Knight or Blade), its buffs and, on the Assist
/// line, Heal. v6 levels a skill by use (1 skill EXP a cast; Heal 3 -> 4 takes 138 casts); a 2006 player spammed its skills, a bot
/// casts only what a fight needs and does not play at all out of every player's sight, so every bot of 60+ in the user's world sat
/// at exactly the levels the prerequisites asked (session 48: Heal 3 in every Ringmaster, the second jobs' skills at 2-7).
/// The curve is Claude's call, confirmed by the user (2026-12-09): Heal 12 at 60, 16 at 75, 20 from 91; extended to every
/// archetype the same day (the user: "apply to most bots"). A vagrant: none.
pub fn practised(level: u32, job: u32, a: Archetype) -> Vec<(u32, u32)> {
    if job == JOB_VAGRANT {
        return Vec::new();
    }
    let heal = matches!(
        a,
        Archetype::Ringmaster | Archetype::FullAssist | Archetype::Billposter
    )
    .then_some((SI_ASS_HEAL_HEALING, HEAL_LEVEL));
    let attacks = [
        attack_skills(job, a),
        attack_skills_with(job, a, Some(IK3_BOW)),
        attack_skills_with(job, a, Some(IK3_AXE)),
    ];
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (id, need) in heal
        .into_iter()
        .chain(attacks.into_iter().flatten().copied())
        .chain(buffs_of(a).iter().map(|(id, need, _)| (*id, *need)))
    {
        if need > level || out.iter().any(|(o, _)| *o == id) {
            continue;
        }
        // a Billposter's cheers at half the pace: "not as good as rms" (the user, 2026-12-09)
        let pace = if a == Archetype::Billposter && weapon_for(id) == Some(IK3_CHEERSTICK) {
            2 * PRACTICE_LEVELS
        } else {
            PRACTICE_LEVELS
        };
        let to = 1 + (level - need) / pace;
        if to > 1 {
            out.push((id, to));
        }
    }
    out
}

/// The buff level of a buff seller of `level` ([`super::seller`]): 8 at 45 to 20 at 105 (the user, 2026-12-09: a level 45
/// seller "should give better buffs" than the buff pang, which gives every buff at level 7). A seller lives from its buffs, so
/// it has practised them far beyond a hunter ([`practised`]).
pub fn seller_buff_level(level: u32) -> u32 {
    8 + level.saturating_sub(45).min(60) / 5
}

/// The skills a buff seller of `level` has practised: [`practised`], its buffs raised to [`seller_buff_level`].
pub fn seller_practised(level: u32, job: u32, a: Archetype) -> Vec<(u32, u32)> {
    let to = seller_buff_level(level);
    let mut out = practised(level, job, a);
    for (id, need, _) in buffs_of(a) {
        if *need > level {
            continue;
        }
        match out.iter_mut().find(|(o, _)| o == id) {
            Some(e) => e.1 = e.1.max(to),
            None => out.push((*id, to)),
        }
    }
    out
}

/// An Assist heals itself with Heal (level 15) when it has the skill and it was not refused lately.
pub fn heal_skill(b: &Bot, refused: &Refusals) -> Option<u32> {
    (b.skills().slot_of(SI_ASS_HEAL_HEALING).is_some()
        && !refused.refused(SI_ASS_HEAL_HEALING, b.frame()))
    .then_some(SI_ASS_HEAL_HEALING)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flyff_common::defs::job::{JOB_BLADE, JOB_RANGER, JOB_RINGMASTER};

    #[test]
    fn sellers_buff_above_the_buff_pang() {
        use flyff_common::defs::job::JOB_ASSIST;
        assert_eq!(seller_buff_level(45), 8);
        assert_eq!(seller_buff_level(75), 14);
        assert_eq!(seller_buff_level(105), 20);
        let l = seller_practised(45, JOB_ASSIST, Archetype::FullAssist);
        let haste = l.iter().find(|(id, _)| *id == SI_ASS_CHEER_HASTE);
        assert_eq!(haste, Some(&(SI_ASS_CHEER_HASTE, 8)), "{l:?}");
        // Cannonball (35) too, though a hunter of 45 has it at 3
        assert!(
            l.iter()
                .any(|(id, to)| *id == SI_ASS_CHEER_CANNONBALL && *to == 8)
        );
    }

    #[test]
    fn assists_have_practised_heal_by_their_level() {
        let heal = |level, a| {
            practised(level, JOB_RINGMASTER, a)
                .into_iter()
                .find(|(id, _)| *id == SI_ASS_HEAL_HEALING)
                .map(|(_, l)| l)
        };
        assert_eq!(
            heal(15, Archetype::Ringmaster),
            None,
            "level 1 needs no raise"
        );
        assert_eq!(heal(60, Archetype::Ringmaster), Some(12));
        assert_eq!(heal(75, Archetype::FullAssist), Some(16));
        assert_eq!(heal(91, Archetype::Ringmaster), Some(20));
        assert!(practised(10, JOB_VAGRANT, Archetype::Blade).is_empty());
        // the other archetypes: their attack skills (the bow's too) and buffs
        let blade = practised(70, JOB_BLADE, Archetype::Blade);
        assert!(
            blade.iter().any(|(id, _)| *id == SI_MER_ONE_SPLMASH),
            "{blade:?}"
        );
        assert!(
            practised(70, JOB_RANGER, Archetype::Ranger)
                .iter()
                .any(|(id, _)| *id == SI_ACR_BOW_JUNKBOW)
        );
        assert!(
            practised(60, JOB_RINGMASTER, Archetype::Ringmaster)
                .iter()
                .any(|(id, l)| *id == SI_ASS_HEAL_PATIENCE && *l == 11),
            "the cheers practised too"
        );
    }
}
