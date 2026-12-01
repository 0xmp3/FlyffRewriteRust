//! `KarmaProp` and `LoadPropKarma` (the karma grades of the pre-v8 PK system, `__NPP_050308`; v5
//! src:_Common/ProjectCmn.cpp:984-1094, `Project.h:478-509, 982-1016`; V15 keeps the same table and loader for its
//! `__VER < 8` code, `Project.cpp:5058-5101`).
//!
//! `propKarma.txt` is UTF-16, 13 rows sorted by descending threshold (6 Glorious .. -6 Death). V15's layout: grade,
//! name (IDS key), 15 numbers, comment (IDS key); the v6 profile's converter writes v6's table in this layout.
//! A `=` cell loads as -1 (`GetNumber` gives `NULL_ID`, `GetFloat` -1.0): the Death row's two price rates are -1, which
//! is how the original blocks NPC trade for that grade.

use serde::{Deserialize, Serialize};

/// `MAX_KARMAPROP`: the loader keeps at most 13 rows.
pub const MAX_KARMAPROP: usize = 13;

/// One karma grade (`KarmaProp`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct KarmaProp {
    /// `nGrade` (6 .. -6).
    pub grade: i32,
    /// `szName` (English: Glorious .. Death).
    pub name: String,
    /// `nKarmaPoint`: the lowest karma of the grade (the last row's is never read).
    pub point: i32,
    /// `dwKarmaGrade`: 0 normal, 1 semi-chaotic, 2 chaotic (`SLAUGHTER_GRADE`).
    pub kind: u32,
    /// `dwColor`: the name colour (ARGB).
    pub color: u32,
    /// `dwKarmaRecoverPoint`: seconds per +1 karma of the natural recovery (0 = none).
    pub recover_secs: u32,
    /// `fDiscountRate`: factor on NPC shop buy prices (-1 = no trade).
    pub discount_rate: f32,
    /// `fSellPenaltyRate`: factor on NPC shop sell prices (-1 = no trade).
    pub sell_penalty_rate: f32,
    /// `bGuardReaction`: loaded, never read by the original (guards use fixed thresholds).
    pub guard_reaction: u32,
    /// `nSubtractExpRate`: percent added to the death EXP loss.
    pub subtract_exp_rate: i32,
    /// `nDropGoldPercent`: percent of the purse a chaotic PK victim drops.
    pub drop_gold_percent: i32,
    /// `nDropItem`: item-drop attempts of a chaotic PK victim.
    pub drop_item: i32,
    /// `nDropPercent`: percent chance of each attempt.
    pub drop_percent: i32,
    /// `nKarmaRecoverNum`: karma given back at the end of the trial mode.
    pub karma_recover_num: i32,
    /// `dwStatLimitTime`: the trial debuff's duration.
    pub stat_limit_time: u32,
    /// `nStatLimitNum`: how many stats the trial debuffs.
    pub stat_limit_num: i32,
    /// `nStatLimitRate`: percent cut of a debuffed stat.
    pub stat_limit_rate: i32,
}

/// `SLAUGHTER_GRADE` of a karma row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlaughterKind {
    /// `SLAUGHTER_NORMAL` (karma 0 and above).
    Normal = 0,
    /// `SLAUGHTER_SEMI_CHAOTIC` (Rude, Unsavory, Scoundrel: -1 .. -1999).
    Semi = 1,
    /// `SLAUGHTER_CHAOTIC` (ColdHearted, Brutal, Death: -2000 and below).
    Chaotic = 2,
}

impl SlaughterKind {
    /// From `dwKarmaGrade` (anything other than 1 or 2 is normal).
    pub fn from_kind(kind: u32) -> SlaughterKind {
        match kind {
            1 => SlaughterKind::Semi,
            2 => SlaughterKind::Chaotic,
            _ => SlaughterKind::Normal,
        }
    }
}

/// `GetKarmaProp(karma)` (`Project.h:996-1005`): the first of the first 12 rows (file order) whose threshold is at
/// or below `karma`, else row 12. `None` only when the table is empty.
pub fn karma_prop(rows: &[KarmaProp], karma: i32) -> Option<&KarmaProp> {
    rows.iter()
        .take(MAX_KARMAPROP - 1)
        .find(|r| karma >= r.point)
        .or_else(|| rows.get(MAX_KARMAPROP - 1))
        .or_else(|| rows.last())
}

/// `GetKarmaPropByGrade(grade)`: a linear search on `nGrade`.
pub fn karma_prop_by_grade(rows: &[KarmaProp], grade: i32) -> Option<&KarmaProp> {
    rows.iter().find(|r| r.grade == grade)
}

/// `GetSlaughterGrade()` of a karma value (normal with an empty table).
pub fn slaughter_kind(rows: &[KarmaProp], karma: i32) -> SlaughterKind {
    karma_prop(rows, karma).map_or(SlaughterKind::Normal, |r| SlaughterKind::from_kind(r.kind))
}

#[cfg(feature = "load")]
pub(crate) use parse::parse_karma_file;

#[cfg(feature = "load")]
mod parse {
    use super::{KarmaProp, MAX_KARMAPROP};
    use flyff_script::{DiagCode, Diagnostics, ScannerOptions, Script, ScriptCtx, Severity};
    use std::sync::Arc;

    /// `CProject::LoadPropKarma` over decoded `text` (V15 layout). Rows past the 13th are reported and dropped.
    pub(crate) fn parse_karma_file(
        text: &str,
        file: &Arc<str>,
        sctx: &ScriptCtx,
        diags: &mut Diagnostics,
    ) -> Vec<KarmaProp> {
        let mut rows = Vec::new();
        let mut sc = Script::new(
            text,
            Arc::clone(file),
            ScannerOptions::default(),
            sctx,
            diags,
        );
        let mut grade = sc.get_number_i32();
        while !sc.finished() {
            sc.get_token();
            let name = sc.token().to_owned();
            let row = KarmaProp {
                grade,
                name,
                point: sc.get_number_i32(),
                kind: sc.get_number(),
                color: sc.get_number(),
                recover_secs: sc.get_number(),
                discount_rate: sc.get_float(),
                sell_penalty_rate: sc.get_float(),
                guard_reaction: sc.get_number(),
                subtract_exp_rate: sc.get_number_i32(),
                drop_gold_percent: sc.get_number_i32(),
                drop_item: sc.get_number_i32(),
                drop_percent: sc.get_number_i32(),
                karma_recover_num: sc.get_number_i32(),
                stat_limit_time: sc.get_number(),
                stat_limit_num: sc.get_number_i32(),
                stat_limit_rate: sc.get_number_i32(),
            };
            sc.get_token(); // the comment
            if rows.len() < MAX_KARMAPROP {
                rows.push(row);
            } else {
                let msg =
                    format!("{file}: more than {MAX_KARMAPROP} karma rows; grade {grade} ignored");
                sc.report(Severity::Error, DiagCode::CapacityExceeded, msg);
            }
            grade = sc.get_number_i32();
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(grade: i32, point: i32, kind: u32) -> KarmaProp {
        KarmaProp {
            grade,
            point,
            kind,
            ..KarmaProp::default()
        }
    }

    /// The v6 thresholds (`propKarma.txt`).
    pub(crate) fn v6_rows() -> Vec<KarmaProp> {
        [
            (6, 50000, 0),
            (5, 30000, 0),
            (4, 10000, 0),
            (3, 5000, 0),
            (2, 1000, 0),
            (1, 100, 0),
            (0, 0, 0),
            (-1, -5, 1),
            (-2, -99, 1),
            (-3, -1999, 1),
            (-4, -9999, 2),
            (-5, -49999, 2),
            (-6, 0, 2),
        ]
        .into_iter()
        .map(|(g, p, k)| row(g, p, k))
        .collect()
    }

    #[test]
    fn grades_by_threshold() {
        let rows = v6_rows();
        let g = |k| karma_prop(&rows, k).unwrap().grade;
        assert_eq!(g(60000), 6);
        assert_eq!(g(99), 0);
        assert_eq!(g(0), 0);
        assert_eq!(g(-1), -1);
        assert_eq!(g(-5), -1);
        assert_eq!(g(-6), -2);
        assert_eq!(g(-100), -3);
        assert_eq!(g(-2000), -4);
        assert_eq!(g(-10000), -5);
        assert_eq!(g(-50000), -6);
        assert_eq!(slaughter_kind(&rows, -1), SlaughterKind::Semi);
        assert_eq!(slaughter_kind(&rows, -1999), SlaughterKind::Semi);
        assert_eq!(slaughter_kind(&rows, -2000), SlaughterKind::Chaotic);
        assert_eq!(slaughter_kind(&rows, 0), SlaughterKind::Normal);
        assert_eq!(slaughter_kind(&[], -5000), SlaughterKind::Normal);
    }
}
