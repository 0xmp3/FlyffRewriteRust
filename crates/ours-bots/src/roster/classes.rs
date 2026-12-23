//! The nine classes: first job, weapon and stat split of each, and which bot gets which by the shares (#179).
//!
//! The builds are those of the old line's playerbots, a decision of the project like the shares. No retail rule.

use crate::types::{BotIndex, Class, Shares};
use flyff_common::defs::itemkind::{
    IK3_AXE, IK3_BOW, IK3_CHEERSTICK, IK3_KNUCKLEHAMMER, IK3_STAFF, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::job::{
    JOB_ACROBAT, JOB_ASSIST, JOB_MAGICIAN, JOB_MERCENARY, JOB_VAGRANT, MAX_JOB_LEVEL,
};

/// The level of the first job change: a bot that starts at it or above starts with its first job.
pub const FIRST_JOB_LEVEL: u32 = MAX_JOB_LEVEL;

/// How many bots there are of each class, by the order of [`Class::ALL`].
pub type Counts = [u32; Class::ALL.len()];

/// The first job of `class` (`JOB_*`).
pub fn first_job(class: Class) -> u32 {
    match class {
        Class::Blade | Class::Knight => JOB_MERCENARY,
        Class::Ranger | Class::Jester => JOB_ACROBAT,
        Class::Psykeeper | Class::Elementor => JOB_MAGICIAN,
        Class::Billposter | Class::Ringmaster | Class::FullAssist => JOB_ASSIST,
    }
}

/// The job a bot of `class` has at `level`, up to the second job.
pub fn job_at(class: Class, level: u32) -> u32 {
    if level < FIRST_JOB_LEVEL {
        JOB_VAGRANT
    } else {
        first_job(class)
    }
}

/// How the server's GM lines call `job`, the Vagrant or a first job.
pub fn job_name(job: u32) -> &'static str {
    match job {
        JOB_MERCENARY => "Mercenary",
        JOB_ACROBAT => "Acrobat",
        JOB_ASSIST => "Assist",
        JOB_MAGICIAN => "Magician",
        _ => "Vagrant",
    }
}

/// What bot `index` of `class` fights with from its first job on (`IK3_*`). Half of the Mercenaries take a sword, the
/// others an axe: the axes of the data are a little better at every level, and else nobody would have a sword.
pub fn weapon(class: Class, index: BotIndex) -> u32 {
    match class {
        Class::Blade | Class::Knight if mix(index, SALT_WEAPON).is_multiple_of(2) => IK3_SWD,
        Class::Blade | Class::Knight => IK3_AXE,
        Class::Ranger => IK3_BOW,
        Class::Jester => IK3_YOYO,
        Class::Psykeeper => IK3_WAND,
        Class::Elementor => IK3_STAFF,
        Class::Billposter => IK3_KNUCKLEHAMMER,
        Class::Ringmaster | Class::FullAssist => IK3_CHEERSTICK,
    }
}

/// A second weapon it carries in its bag from the first job on: the Assist's buffs and heals need a stick in hand, and a
/// Billposter fights with knuckles.
pub fn spare_weapon(class: Class) -> Option<u32> {
    (class == Class::Billposter).then_some(IK3_CHEERSTICK)
}

/// It wears a shield beside its weapon from the first job on.
pub fn has_shield(class: Class) -> bool {
    matches!(class, Class::Knight | Class::Psykeeper | Class::Billposter)
}

/// The share of each stat (STR, STA, DEX, INT) in the points of `class`, out of 100.
pub fn build(class: Class) -> [u32; 4] {
    match class {
        Class::Blade => [60, 20, 20, 0],
        Class::Knight => [30, 60, 10, 0],
        Class::Ranger => [0, 20, 80, 0],
        Class::Jester => [40, 20, 40, 0],
        Class::Psykeeper => [0, 20, 0, 80],
        Class::Elementor => [0, 40, 0, 60],
        Class::Billposter => [50, 30, 20, 0],
        Class::Ringmaster => [0, 30, 0, 70],
        Class::FullAssist => [0, 0, 0, 100],
    }
}

/// The class for bot `index`, which has none yet: the one furthest below its share among the bots so far (`counts`).
/// `job` is what its character is already: with a first job only that job's classes are left, whatever their shares.
pub fn deal(index: BotIndex, counts: &Counts, shares: &Shares, job: u32) -> Class {
    let open = |c: Class| job == JOB_VAGRANT || first_job(c) == job;
    let total: u32 = Class::ALL.iter().map(|c| shares.of(*c)).sum();
    let next = i64::from(counts.iter().sum::<u32>()) + 1;
    Class::ALL
        .into_iter()
        .zip(counts)
        .filter(|(c, _)| open(*c))
        .max_by_key(|(c, count)| {
            let share = shares.of(*c);
            let missing = i64::from(share) * next - i64::from(total) * i64::from(**count);
            // one of share 0 comes last; of equal ones another each time, not always the first of the list
            (share > 0, missing, mix(index, SALT_TIE + *c as u64))
        })
        // no class has this job: not one of ours
        .map_or(Class::Blade, |(c, _)| c)
}

const SALT_WEAPON: u64 = 0x5745_4150;
const SALT_TIE: u64 = 0x4445_414C;

/// A number for a question about a bot, always the same (SplitMix64's last step).
fn mix(index: BotIndex, salt: u64) -> u64 {
    let z = u64::from(index.0) ^ (salt << 32);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dealt(n: u32, shares: &Shares) -> Vec<Class> {
        let mut counts = Counts::default();
        (0..n)
            .map(|i| {
                let c = deal(BotIndex(i), &counts, shares, JOB_VAGRANT);
                counts[c as usize] += 1;
                c
            })
            .collect()
    }

    #[test]
    fn any_number_of_bots_has_the_classes_by_their_shares() {
        let shares = Shares::default();
        let mut counts = Counts::default();
        for (n, c) in (1..).zip(dealt(1000, &shares)) {
            counts[c as usize] += 1;
            for c in Class::ALL {
                // never a whole bot too many or too few
                let off = i64::from(shares.of(c)) * n - 100 * i64::from(counts[c as usize]);
                assert!(off.abs() < 100, "{n} bots: {counts:?}");
            }
        }
        assert_eq!(counts, [110, 110, 110, 110, 110, 110, 110, 190, 40]);
    }

    #[test]
    fn a_share_of_0_is_nobody_and_any_sum_will_do() {
        let mut shares = Shares::default();
        for c in Class::ALL {
            shares.set(c, 0);
        }
        shares.set(Class::Ranger, 3);
        shares.set(Class::Knight, 1);
        let all = dealt(40, &shares);
        let of = |class| all.iter().filter(|c| **c == class).count();
        assert_eq!((of(Class::Ranger), of(Class::Knight)), (30, 10));
    }

    #[test]
    fn who_has_a_job_gets_a_class_of_it() {
        let mut shares = Shares::default();
        shares.set(Class::Ranger, 0);
        shares.set(Class::Psykeeper, 0);
        shares.set(Class::Elementor, 0);
        let deal = |job| deal(BotIndex(0), &Counts::default(), &shares, job);
        assert_eq!(deal(JOB_ACROBAT), Class::Jester);
        // also when there are more than enough of the only one that has a share
        let mut many = Counts::default();
        many[Class::Jester as usize] = 50;
        let class = super::deal(BotIndex(0), &many, &shares, JOB_ACROBAT);
        assert_eq!(class, Class::Jester);
        // no share is left for its job: all the same
        assert_eq!(first_job(deal(JOB_MAGICIAN)), JOB_MAGICIAN);
    }

    #[test]
    fn each_class_has_its_job_weapon_and_build() {
        let all = Class::ALL.map(|c| (job_name(first_job(c)), build(c), has_shield(c)));
        assert_eq!(
            all,
            [
                ("Mercenary", [60, 20, 20, 0], false),
                ("Mercenary", [30, 60, 10, 0], true),
                ("Acrobat", [0, 20, 80, 0], false),
                ("Acrobat", [40, 20, 40, 0], false),
                ("Magician", [0, 20, 0, 80], true),
                ("Magician", [0, 40, 0, 60], false),
                ("Assist", [50, 30, 20, 0], true),
                ("Assist", [0, 30, 0, 70], false),
                ("Assist", [0, 0, 0, 100], false),
            ]
        );
        for c in Class::ALL {
            assert_eq!(build(c).iter().sum::<u32>(), 100, "{c:?}");
            assert_eq!(job_name(job_at(c, 14)), "Vagrant");
            assert_eq!(job_at(c, 15), first_job(c));
        }
        let swords = (0..1000).filter(|i| weapon(Class::Blade, BotIndex(*i)) == IK3_SWD);
        assert!((450..550).contains(&swords.count()));
        assert_eq!(
            Class::ALL.map(|c| spare_weapon(c).is_some()),
            Class::ALL.map(|c| c == Class::Billposter)
        );
    }
}
