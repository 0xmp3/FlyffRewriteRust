//! The karma rules of the pre-v8 PK system ("new PK policy", `__NPP_050308`, on in every v5 build; V15 keeps it in its
//! `#if __VER < 8 // __S8_PK` branches). Pure functions over the `propKarma.txt` rows ([`KarmaProp`]); the server
//! applies them only when `gameplay.game_version < 8`. Research notes: `Documents\Flyff\v6-research\karma-catalog.md`.
//!
//! * **Karma** (`m_nSlaughter`) starts at 0. Its row in `propKarma.txt` gives the grade (Glorious 6 .. Death -6), the
//!   name colour and the penalties. Rows of kind 1 (Rude, Unsavory, Scoundrel: -1 .. -1999) are *semi-chaotic*, rows
//!   of kind 2 (ColdHearted, Brutal, Death: -2000 and below) *chaotic*; `IsChaotic()` is true for both.
//! * **Attack** ([`attack_karma`]): the first hit of a PK session in a penalty-PK zone costs a normal attacker 50, a
//!   semi-chaotic one 30 (`IncSlaughterPoint2`, v5 src:_Common/MoverParam.cpp:634-670).
//! * **Kill** ([`kill_karma`], `IncSlaughterPoint`, MoverParam.cpp:675-740): a normal killing a normal goes to -2000
//!   in a penalty-PK zone (-50 in a free-PK zone); a semi-chaotic loses 2000 (50); a chaotic killing a normal in a
//!   penalty-PK zone loses 5 / 3 / 1 by grade; a normal killing a chaotic gains the grade gap (not from a victim in
//!   the after-death state). A semi-chaotic victim moves one grade up ([`upgrade_karma`]).
//! * **Recovery** ([`recover_secs`]): Rude +1 per 120 s, Unsavory per 12 s, Scoundrel per 6 s; chaotic grades never
//!   recover on their own (`ProcessRecovery`, Mover.cpp:7796-7818).
//! * **Death** ([`death_exp_factor`]): the death EXP loss times `1 + nSubtractExpRate / 100` (x0.7 Glorious .. x1.3
//!   Death), for every death that costs EXP (`SubDieDecExp`, Mover.cpp:6799-6807).

pub use flyff_data::props::karma::{
    KarmaProp, SlaughterKind, karma_prop, karma_prop_by_grade, slaughter_kind,
};

/// `GetPKPVPRegionAttr()` reduced to the three PK zone kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PkZone {
    /// `RA_SAFETY` (or no PK class at all): no PK.
    Safety,
    /// `RA_PENALTY_PK`: PK with karma penalties (all of Madrigal outside the towns in v6).
    Penalty,
    /// `RA_PK`: free PK (Kebaras island in v6).
    Free,
}

/// `PK_TYPE`: the attacker's and the defender's slaughter kinds (`GetPKCase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PkCase {
    /// The attacker (semi-chaotic while in the trial mode).
    pub attacker: SlaughterKind,
    /// The defender.
    pub defender: SlaughterKind,
}

/// `GetPKCase(attacker, defender)`: an attacker in the trial mode (`RECOVERCHAO_MODE`) counts as semi-chaotic.
pub fn pk_case(attacker: SlaughterKind, attacker_trial: bool, defender: SlaughterKind) -> PkCase {
    PkCase {
        attacker: if attacker_trial {
            SlaughterKind::Semi
        } else {
            attacker
        },
        defender,
    }
}

/// `IsChaotic()`: any grade other than normal (semi-chaotic included).
pub fn is_chaotic(rows: &[KarmaProp], karma: i32) -> bool {
    slaughter_kind(rows, karma) != SlaughterKind::Normal
}

/// `IncSlaughterPoint2`: the karma change of starting a PK session (the first hit, or the first after 60 s), by the
/// attacker's zone. Only a penalty-PK zone costs: normal -> normal -50, semi-chaotic -> normal -30.
pub fn attack_karma(case: PkCase, attacker_zone: PkZone) -> i32 {
    use SlaughterKind::{Normal, Semi};
    if attacker_zone != PkZone::Penalty {
        return 0;
    }
    match (case.attacker, case.defender) {
        (Normal, Normal) => -50,
        (Semi, Normal) => -30,
        _ => 0,
    }
}

/// `IncSlaughterPoint(dead)`: the attacker's new karma after a PK kill. `defender_after_death`: the victim is in the
/// after-death state (`IsAfterDeath`), which gives a normal killer of a chaotic nothing.
pub fn kill_karma(
    rows: &[KarmaProp],
    attacker_karma: i32,
    defender_karma: i32,
    case: PkCase,
    attacker_zone: PkZone,
    defender_after_death: bool,
) -> i32 {
    use SlaughterKind::{Chaotic, Normal, Semi};
    let grade = |k| karma_prop(rows, k).map_or(0, |r| r.grade);
    let k = attacker_karma;
    match (case.attacker, case.defender) {
        (Normal, Normal) => match attacker_zone {
            PkZone::Penalty => -2000,
            PkZone::Free => k.saturating_sub(50),
            PkZone::Safety => k,
        },
        (Normal, Chaotic) => {
            // only a bigger gap of the absolute grades gives karma
            if defender_after_death {
                return k;
            }
            let delta = grade(defender_karma).abs() - grade(k).abs();
            if delta > 0 {
                k.saturating_add(delta)
            } else {
                k
            }
        }
        (Semi, Normal) => match attacker_zone {
            PkZone::Penalty => k.saturating_sub(2000),
            PkZone::Free => k.saturating_sub(50),
            PkZone::Safety => k,
        },
        (Chaotic, Normal) if attacker_zone == PkZone::Penalty => match grade(k) {
            -4 => k.saturating_sub(5),
            -5 => k.saturating_sub(3),
            -6 => k.saturating_sub(1),
            _ => k,
        },
        _ => k,
    }
}

/// `UpgradeKarma()`: the threshold of the next grade up (`GetKarmaPropByGrade(grade + 1)->nKarmaPoint`); `None` at
/// the top grade or with an empty table.
pub fn upgrade_karma(rows: &[KarmaProp], karma: i32) -> Option<i32> {
    let grade = karma_prop(rows, karma)?.grade;
    karma_prop_by_grade(rows, grade + 1).map(|r| r.point)
}

/// `dwKarmaRecoverPoint` of the current grade: seconds per +1 karma, `None` when the grade does not recover (or the
/// karma is not negative: `CHANGE_SLAUGHTER_RECOVERY` only adds below 0).
pub fn recover_secs(rows: &[KarmaProp], karma: i32) -> Option<u32> {
    if karma >= 0 {
        return None;
    }
    karma_prop(rows, karma)
        .map(|r| r.recover_secs)
        .filter(|s| *s != 0)
}

/// The death EXP loss factor of the grade: `1 + nSubtractExpRate / 100` (1 with an empty table).
pub fn death_exp_factor(rows: &[KarmaProp], karma: i32) -> f64 {
    karma_prop(rows, karma).map_or(1.0, |r| 1.0 + f64::from(r.subtract_exp_rate) / 100.0)
}

/// The NPC shop price factors of the grade, `(buy, sell)`; `None` when the grade may not trade (the Death row's
/// `=` loads as -1). A factor of 0 leaves the price as it is (`if( fRate != 0 )`, `DPSrvr.cpp:4413, 4598`).
pub fn shop_rates(rows: &[KarmaProp], karma: i32) -> Option<(f32, f32)> {
    let Some(r) = karma_prop(rows, karma) else {
        return Some((1.0, 1.0));
    };
    if r.discount_rate < 0.0 || r.sell_penalty_rate < 0.0 {
        return None;
    }
    let f = |x: f32| if x == 0.0 { 1.0 } else { x };
    Some((f(r.discount_rate), f(r.sell_penalty_rate)))
}

/// `IsGuardReactionChao()`: `MI_GUARDIAN` (town guards) attack players at -2000 karma and below
/// (`Mover.h:896-901`; the table's `bGuardReaction` column is never read).
pub fn guard_attacks_chaotic(karma: i32) -> bool {
    karma <= -2000
}

/// `IsGuardReactionNormal()`: `MI_CHAOGUARDIAN` (the Kebaras camp guards) attack players with positive karma
/// (`Mover.h:903-909`).
pub fn chao_guard_attacks(karma: i32) -> bool {
    karma > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<KarmaProp> {
        // (grade, point, kind, recover, buy, sell, exp%)
        [
            (6, 50000, 0, 0, 0.95, 1.05, -30),
            (5, 30000, 0, 0, 0.97, 1.03, -20),
            (4, 10000, 0, 0, 1.0, 1.0, -10),
            (3, 5000, 0, 0, 1.0, 1.0, -5),
            (2, 1000, 0, 0, 1.0, 1.0, -3),
            (1, 100, 0, 0, 1.0, 1.0, -1),
            (0, 0, 0, 0, 1.0, 1.0, 0),
            (-1, -5, 1, 120, 1.0, 1.0, 0),
            (-2, -99, 1, 12, 1.0, 1.0, 3),
            (-3, -1999, 1, 6, 1.0, 1.0, 5),
            (-4, -9999, 2, 0, 2.0, 0.5, 10),
            (-5, -49999, 2, 0, 5.0, 0.2, 20),
            (-6, 0, 2, 0, -1.0, -1.0, 30),
        ]
        .into_iter()
        .map(|(grade, point, kind, rec, buy, sell, exp)| KarmaProp {
            grade,
            point,
            kind,
            recover_secs: rec,
            discount_rate: buy,
            sell_penalty_rate: sell,
            subtract_exp_rate: exp,
            ..KarmaProp::default()
        })
        .collect()
    }

    const N: SlaughterKind = SlaughterKind::Normal;
    const S: SlaughterKind = SlaughterKind::Semi;
    const C: SlaughterKind = SlaughterKind::Chaotic;

    #[test]
    fn attack_costs_only_in_penalty_zones() {
        assert_eq!(attack_karma(pk_case(N, false, N), PkZone::Penalty), -50);
        assert_eq!(attack_karma(pk_case(S, false, N), PkZone::Penalty), -30);
        assert_eq!(attack_karma(pk_case(N, true, N), PkZone::Penalty), -30);
        assert_eq!(attack_karma(pk_case(N, false, C), PkZone::Penalty), 0);
        assert_eq!(attack_karma(pk_case(N, false, N), PkZone::Free), 0);
    }

    #[test]
    fn kill_rules() {
        let r = rows();
        // a normal killing a normal: -2000 flat in a penalty zone, -50 on Kebaras
        assert_eq!(
            kill_karma(&r, 3000, 0, pk_case(N, false, N), PkZone::Penalty, false),
            -2000
        );
        assert_eq!(
            kill_karma(&r, 3000, 0, pk_case(N, false, N), PkZone::Free, false),
            2950
        );
        // semi-chaotic: -2000 more
        assert_eq!(
            kill_karma(&r, -10, 0, pk_case(S, false, N), PkZone::Penalty, false),
            -2010
        );
        // chaotic killing a normal: by grade
        assert_eq!(
            kill_karma(&r, -2000, 0, pk_case(C, false, N), PkZone::Penalty, false),
            -2005
        );
        assert_eq!(
            kill_karma(&r, -10000, 0, pk_case(C, false, N), PkZone::Penalty, false),
            -10003
        );
        assert_eq!(
            kill_karma(&r, -60000, 0, pk_case(C, false, N), PkZone::Penalty, false),
            -60001
        );
        assert_eq!(
            kill_karma(&r, -2000, 0, pk_case(C, false, N), PkZone::Free, false),
            -2000
        );
        // a normal killing a chaotic: the gap of the absolute grades (Kind 1 vs Brutal -5: +4)
        assert_eq!(
            kill_karma(
                &r,
                100,
                -10000,
                pk_case(N, false, C),
                PkZone::Penalty,
                false
            ),
            104
        );
        assert_eq!(
            kill_karma(&r, 100, -10000, pk_case(N, false, C), PkZone::Penalty, true),
            100
        );
        assert_eq!(
            kill_karma(
                &r,
                60000,
                -2000,
                pk_case(N, false, C),
                PkZone::Penalty,
                false
            ),
            60000
        );
        // a normal killing a semi-chaotic: nothing
        assert_eq!(
            kill_karma(&r, 0, -50, pk_case(N, false, S), PkZone::Penalty, false),
            0
        );
    }

    #[test]
    fn upgrade_recovery_death_shops() {
        let r = rows();
        assert_eq!(upgrade_karma(&r, -60000), Some(-49999));
        assert_eq!(upgrade_karma(&r, -2000), Some(-1999));
        assert_eq!(upgrade_karma(&r, -3), Some(0));
        assert_eq!(upgrade_karma(&r, 60000), None);
        assert_eq!(recover_secs(&r, -3), Some(120));
        assert_eq!(recover_secs(&r, -50), Some(12));
        assert_eq!(recover_secs(&r, -500), Some(6));
        assert_eq!(recover_secs(&r, -2000), None);
        assert_eq!(recover_secs(&r, 0), None);
        assert!((death_exp_factor(&r, 60000) - 0.7).abs() < 1e-9);
        assert!((death_exp_factor(&r, -60000) - 1.3).abs() < 1e-9);
        assert_eq!(shop_rates(&r, -60000), None);
        assert_eq!(shop_rates(&r, -2000), Some((2.0, 0.5)));
        assert!(is_chaotic(&r, -1));
        assert!(!is_chaotic(&r, 0));
    }
}
