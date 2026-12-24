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

/// A bot as [`deal`] sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    /// Which bot.
    pub index: BotIndex,
    /// The level it lives at.
    pub level: u32,
    /// The class it has and keeps.
    pub class: Option<Class>,
    /// What its character is already (`JOB_*`): with a first job only that job's classes are left.
    pub job: u32,
}

/// The class of every bot, in the order of `seats`: who has one keeps it, the others are dealt around them.
///
/// First how many there are of each class: by the shares, never a whole bot off (unless those who keep theirs are too many).
/// Then who gets which, from the lowest level to the highest, so that **each class is spread over all levels**. Dealt by the
/// bots' numbers alone a class could be missing on twenty levels in a row (#210).
pub fn deal(seats: &[Seat], shares: &Shares) -> Vec<Class> {
    let mut all: Vec<Option<Class>> = seats.iter().map(|s| s.class).collect();
    let mut counts = Counts::default();
    for class in all.iter().flatten() {
        add(&mut counts, *class);
    }
    // who has a job already takes what is left of it
    for (seat, class) in seats.iter().zip(&mut all) {
        if class.is_none() && seat.job != JOB_VAGRANT {
            let c = shortest(&counts, shares, seats.len(), |c| first_job(c) == seat.job);
            add(&mut counts, c);
            *class = Some(c);
        }
    }
    let mut left = Counts::default();
    for _ in all.iter().filter(|c| c.is_none()) {
        let c = shortest(&counts, shares, seats.len(), |_| true);
        add(&mut counts, c);
        add(&mut left, c);
    }
    // from the lowest level up: always the class that is furthest behind its part of the bots so far
    let mut order: Vec<usize> = (0..seats.len()).collect();
    order.sort_by_key(|i| {
        seats
            .get(*i)
            .map(|s| (s.level, mix(s.index, SALT_ORDER), s.index))
    });
    let mut met = Counts::default();
    let n = whole(seats.len());
    for (at, i) in (1..).zip(order) {
        let (Some(seat), Some(class)) = (seats.get(i), all.get_mut(i)) else {
            continue;
        };
        let next = class.or_else(|| {
            Class::ALL
                .into_iter()
                .filter(|c| of(&left, *c) > 0)
                .max_by_key(|c| {
                    let behind = of(&counts, *c) * at - of(&met, *c) * n;
                    // of equal ones another each time, not always the last of the list
                    (behind, mix(seat.index, SALT_TIE + *c as u64))
                })
        });
        if let Some(c) = next {
            if class.is_none()
                && let Some(n) = left.get_mut(c as usize)
            {
                *n -= 1;
            }
            add(&mut met, c);
            *class = next;
        }
    }
    all.into_iter().map(|c| c.unwrap_or(Class::Blade)).collect()
}

fn whole(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn of(counts: &Counts, class: Class) -> i64 {
    i64::from(counts.get(class as usize).copied().unwrap_or(0))
}

fn add(counts: &mut Counts, class: Class) {
    if let Some(n) = counts.get_mut(class as usize) {
        *n += 1;
    }
}

/// The class among the `open` ones that has the most bots too few, of `n` in all.
fn shortest(counts: &Counts, shares: &Shares, n: usize, open: impl Fn(Class) -> bool) -> Class {
    let total = i64::from(shares.total());
    Class::ALL
        .into_iter()
        .filter(|c| open(*c))
        .max_by_key(|c| {
            let share = i64::from(shares.of(*c));
            // One of share 0 comes last. Equal ones always in the same order: so the numbers do not depend on who has a
            // class already, and a bot that is dealt again gets the same one while nothing has changed
            let missing = share * whole(n) - total * of(counts, *c);
            (share > 0, missing, mix(BotIndex(0), SALT_TIE + *c as u64))
        })
        // no class has this job: not one of ours
        .unwrap_or(Class::Blade)
}

const SALT_WEAPON: u64 = 0x5745_4150;
const SALT_TIE: u64 = 0x4445_414C;
const SALT_ORDER: u64 = 0x4F52_4452;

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
    use crate::roster::levels::level_between;

    /// `n` new bots, spread over the levels from 1 to 60 as the roster does.
    fn seats(n: u32) -> Vec<Seat> {
        let seat = |i| Seat {
            index: BotIndex(i),
            level: level_between(BotIndex(i), 1, 60),
            class: None,
            job: JOB_VAGRANT,
        };
        (0..n).map(seat).collect()
    }

    fn count(all: &[Class]) -> [i64; 9] {
        Class::ALL.map(|c| whole(all.iter().filter(|d| **d == c).count()))
    }

    #[test]
    fn any_number_of_bots_has_the_classes_by_their_shares() {
        let shares = Shares::default();
        for n in 1..=300 {
            let counts = count(&deal(&seats(n), &shares));
            assert_eq!(counts.iter().sum::<i64>(), i64::from(n));
            for (c, has) in Class::ALL.into_iter().zip(counts) {
                // never a whole bot too many or too few
                let off = i64::from(shares.of(c) * n) - i64::from(shares.total()) * has;
                assert!(off.abs() < i64::from(shares.total()), "{n}: {counts:?}");
            }
        }
        // as many of each second job: a Full Assist becomes a Ringmaster too
        let counts = count(&deal(&seats(96), &shares));
        assert_eq!(counts, [12, 12, 12, 12, 12, 12, 12, 8, 4]);
    }

    /// The play test's complaint: of 100 bots no Billposter had a level from 25 to 43.
    #[test]
    fn each_class_is_spread_over_all_levels() {
        for n in [50, 100, 200, 500] {
            let seats = seats(n);
            let all = deal(&seats, &Shares::default());
            for c in &Class::ALL[..7] {
                let mut levels: Vec<u32> = vec![1, 60];
                let own = seats.iter().zip(&all).filter(|(_, d)| *d == c);
                levels.extend(own.map(|(s, _)| s.level));
                levels.sort_unstable();
                let gap = levels.windows(2).map(|w| w[1] - w[0]).max().unwrap();
                // twice as far apart as when they were set by hand, at most
                let most = 2 * 60 * 8 / n + 2;
                assert!(gap <= most, "{n} bots, {c:?}: {gap} levels, {levels:?}");
            }
        }
    }

    #[test]
    fn who_has_a_class_keeps_it_and_the_others_are_dealt_around() {
        let shares = Shares::default();
        let mut some = seats(100);
        let all = deal(&some, &shares);
        // again, when some have played meanwhile: everybody gets the same
        for i in [0, 3, 17, 50, 51, 52, 99] {
            some[i].class = Some(all[i]);
        }
        assert_eq!(deal(&some, &shares), all);
        // half of them are Blades for good: the others are all the rest
        for s in &mut some[..50] {
            s.class = Some(Class::Blade);
        }
        for s in &mut some[50..] {
            s.class = None;
        }
        let all = deal(&some, &shares);
        assert_eq!(all[..50], [Class::Blade; 50]);
        assert!(!all[50..].contains(&Class::Blade));
        let counts = count(&all);
        assert!(
            counts[1..7].iter().all(|n| (6..=8).contains(n)),
            "{counts:?}"
        );
    }

    #[test]
    fn a_share_of_0_is_nobody_and_any_sum_will_do() {
        let mut shares = Shares::default();
        for c in Class::ALL {
            shares.set(c, 0);
        }
        shares.set(Class::Ranger, 3);
        shares.set(Class::Knight, 1);
        assert_eq!(
            count(&deal(&seats(40), &shares)),
            [0, 10, 30, 0, 0, 0, 0, 0, 0]
        );
        // also when those who have a class are too many of the only ones left
        let mut some = seats(41);
        for s in &mut some[..40] {
            s.class = Some(Class::Ranger);
        }
        shares.set(Class::Knight, 0);
        assert_eq!(deal(&some, &shares)[40], Class::Ranger);
        assert_eq!(deal(&[], &shares), []);
    }

    #[test]
    fn who_has_a_job_gets_a_class_of_it() {
        let mut shares = Shares::default();
        shares.set(Class::Ranger, 0);
        shares.set(Class::Psykeeper, 0);
        shares.set(Class::Elementor, 0);
        let mut all = seats(51);
        all[50].job = JOB_ACROBAT;
        assert_eq!(deal(&all, &shares)[50], Class::Jester);
        // also when there are more than enough of the only one that has a share
        for s in &mut all[..50] {
            s.class = Some(Class::Jester);
        }
        assert_eq!(deal(&all, &shares)[50], Class::Jester);
        // no share is left for its job: all the same
        all[50].job = JOB_MAGICIAN;
        assert_eq!(first_job(deal(&all, &shares)[50]), JOB_MAGICIAN);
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
