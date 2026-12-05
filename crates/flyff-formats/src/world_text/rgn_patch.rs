//! Writing `.rgn` respawn records by line patching (`Documents/Flyff/notes/editor-tools.md`, "The shape": text
//! files are line-patched, unedited lines keep their bytes).
//!
//! - [`patch_respawn_line`] changes the tokens of the edited fields inside a record's own line and keeps every
//!   other byte (V15's control records have irregular spacing that a rewrite would lose).
//! - [`format_respawn`] writes a whole record as one line, in the version it was read in (for new records).
//! - [`replace_line`] swaps one line of the raw file bytes (UTF-16LE with BOM, or a single-byte text) and keeps
//!   the line ending and every other byte.
//!
//! Layout of a respawn line (`ReadRespawn`, src:_Common/WorldFile.cpp; ATools `SpawnObject.cpp:118-190`):
//! `respawnN type index x y z count time attack rect0 rect1 rect2 rect3`, then `dayMin dayMax hourMin hourMax
//! itemMin itemMax` (v2+), `aiState angle` (v4+), `patrolIndex` (v5+), `patrolCycle` (v6+), the control marker
//! (v3+) and the control payload. Floats are `%.6f` as the data has them; numbers above `i32::MAX` go out
//! signed (`-1`), which the original's `atoi` reads back to the same bits.

use std::fmt::Write as _;

use super::rgn::{RegionDef, RespawnDef};
use crate::objects::CtrlElemDef;

/// Token positions (0 = the keyword) of the fields every respawn version has.
const T_INDEX: usize = 2;
const T_POS: usize = 3;
const T_COUNT: usize = 6;
const T_TIME: usize = 7;
const T_ATTACK: usize = 8;
const T_RECT: usize = 9;
/// The tokens every version has: the keyword and fields up to the rect.
const T_COMMON: usize = 13;
/// v2+: `dayMin dayMax hourMin hourMax itemMin itemMax`.
const T_DAY: usize = 13;
const T_HOUR: usize = 15;
const T_ITEM: usize = 17;
/// v4+: `aiState angle`.
const T_AI_STATE: usize = 19;
const T_ANGLE: usize = 20;

/// The fields an edit may change; `None` keeps the field.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RespawnEdit {
    /// `vPos` (world units).
    pub pos: Option<[f32; 3]>,
    /// `m_nMaxcb`.
    pub max_count: Option<i32>,
    /// `m_uTime` (seconds, raw).
    pub time_s: Option<u32>,
    /// `m_nMaxAttackNum`.
    pub max_attack_num: Option<i32>,
    /// The spawn rect `[x1, z1, x2, z2]` (world units).
    pub rect: Option<[i32; 4]>,
    /// The monster (item, ctrl) index (`MI_*`).
    pub index: Option<u32>,
    /// `m_nDayMin..m_nDayMax` (v2+).
    pub day: Option<(u32, u32)>,
    /// `m_nHourMin..m_nHourMax` (v2+).
    pub hour: Option<(u32, u32)>,
    /// `m_nItemMin..m_nItemMax` (v2+).
    pub item: Option<(u32, u32)>,
    /// `m_dwAiState` (v4+): the AI state a single monster starts in (`STATE_STAND` 8, `STATE_PATROL` 9 pin it).
    pub ai_state: Option<u32>,
    /// `m_fAngle` (v4+): the yaw of a pinned single monster.
    pub angle: Option<f32>,
}

impl RespawnEdit {
    /// `true` when the edit changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == RespawnEdit::default()
    }

    /// `r` with this edit applied.
    pub fn apply(&self, r: &RespawnDef) -> RespawnDef {
        let mut o = r.clone();
        if let Some(v) = self.pos {
            o.pos = v;
        }
        if let Some(v) = self.max_count {
            o.max_count = v;
        }
        if let Some(v) = self.time_s {
            o.time_s = v;
        }
        if let Some(v) = self.max_attack_num {
            o.max_attack_num = v;
        }
        if let Some(v) = self.rect {
            o.rect = v;
        }
        if let Some(v) = self.index {
            o.index = v;
        }
        if let Some(v) = self.day {
            o.day = v;
        }
        if let Some(v) = self.hour {
            o.hour = v;
        }
        if let Some(v) = self.item {
            o.item = v;
        }
        if let Some(v) = self.ai_state {
            o.ai_state = v;
        }
        if let Some(v) = self.angle {
            o.angle = v;
        }
        o
    }
}

/// Why a line could not be patched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchError {
    /// The line does not start with a `respawn` keyword or has fewer tokens than every version has.
    NotARespawnLine(String),
    /// A token the edit replaces is not a plain number (a define, say): the patcher does not rewrite those.
    NotANumber {
        /// The field.
        field: &'static str,
        /// The token found.
        token: String,
    },
    /// The line number is past the end of the file.
    NoSuchLine(u32),
    /// The new line text cannot go into a single-byte file (not ASCII) or holds a line break.
    BadLineText,
    /// The line does not start with `region3` or lacks the fields up to the rect.
    NotARegionLine(String),
    /// The record's version has no such field (`aiState` before v4, the ranges before v2).
    NotInVersion {
        /// The field.
        field: &'static str,
        /// The record's version.
        version: u8,
    },
    /// A quoted string field's new value has a quote or a line break, is not ASCII, or is longer than the
    /// original's 31-character buffer.
    BadString {
        /// The field.
        field: &'static str,
        /// The value given.
        value: String,
    },
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PatchError::NotARespawnLine(l) => write!(f, "not a one-line respawn record: {l:?}"),
            PatchError::NotANumber { field, token } => {
                write!(f, "the {field} token {token:?} is not a plain number")
            }
            PatchError::NoSuchLine(n) => write!(f, "the file has no line {n}"),
            PatchError::BadLineText => write!(f, "the new line is not plain ASCII on one line"),
            PatchError::NotARegionLine(l) => write!(f, "not a region3 record line: {l:?}"),
            PatchError::NotInVersion { field, version } => write!(
                f,
                "a respawn{version} line has no {field} field (it came with a later version of the format)"
            ),
            PatchError::BadString { field, value } => write!(
                f,
                "the {field} {value:?} must be ASCII, without quotes or line breaks, at most 31 characters"
            ),
        }
    }
}

impl std::error::Error for PatchError {}

/// A float as the data writes it (`%.6f`).
pub fn fmt_float(v: f32) -> String {
    format!("{v:.6}")
}

/// A number the way `atoi` reads it back to the same 32 bits.
fn fmt_u32(v: u32) -> String {
    if v > i32::MAX as u32 {
        (v as i32).to_string()
    } else {
        v.to_string()
    }
}

/// One whole respawn record as a single line (no line ending), in version `r.version`. A record without a
/// control payload ends with a space, as every such line of both data sets does.
pub fn format_respawn(r: &RespawnDef) -> String {
    let mut s = String::with_capacity(160);
    let v = r.version;
    let kw = if v <= 1 {
        "respawn".to_owned()
    } else {
        format!("respawn{v}")
    };
    let _ = write!(
        s,
        "{kw} {} {} {} {} {} {} {} {} {} {} {} {}",
        fmt_u32(r.obj_type),
        fmt_u32(r.index),
        fmt_float(r.pos[0]),
        fmt_float(r.pos[1]),
        fmt_float(r.pos[2]),
        r.max_count,
        fmt_u32(r.time_s),
        r.max_attack_num,
        r.rect[0],
        r.rect[1],
        r.rect[2],
        r.rect[3],
    );
    if v >= 2 {
        for x in [r.day.0, r.day.1, r.hour.0, r.hour.1, r.item.0, r.item.1] {
            let _ = write!(s, " {}", fmt_u32(x));
        }
    }
    if v >= 4 {
        let _ = write!(s, " {} {}", fmt_u32(r.ai_state), fmt_float(r.angle));
    }
    if v >= 5 {
        let _ = write!(s, " {}", fmt_u32(r.patrol_index));
    }
    if v >= 6 {
        let _ = write!(s, " {}", u8::from(r.patrol_cycle));
    }
    if v >= 3 {
        match (&r.ctrl, r.ctrl_kind) {
            (Some(c), kind @ (1 | 2)) => {
                let _ = write!(s, " {kind}");
                for x in ctrl_values(c, kind == 2, v) {
                    let _ = write!(s, " {}", fmt_u32(x));
                }
            }
            _ => s.push_str(" 0 "),
        }
    } else {
        s.push(' ');
    }
    s
}

/// The control payload of a respawn line in file order (`ReadRespawn`): what follows the marker. `extended` is
/// marker 2 (the key item count, the two quests it advances and the teleport); `version` 7 has 32 jobs, older 16.
/// The element's two keys (`ctrl_key`, `link_ctrl_key`) are not in the text format.
pub fn ctrl_values(c: &CtrlElemDef, extended: bool, version: u8) -> Vec<u32> {
    let mut v = vec![c.set, c.set_item];
    if extended {
        v.push(c.set_item_count);
    }
    v.extend([c.set_level, c.set_quest_num, c.set_flag_num]);
    if extended {
        v.extend([
            c.set_quest_num1,
            c.set_flag_num1,
            c.set_quest_num2,
            c.set_flag_num2,
        ]);
    }
    v.push(c.set_gender);
    let jobs = if version <= 6 { 16 } else { 32 };
    v.extend(c.set_job.iter().take(jobs));
    v.extend([c.set_endu, c.min_item_num, c.max_item_num]);
    v.extend(
        c.inside_item_kind
            .iter()
            .chain(&c.inside_item_per)
            .chain(&c.mon_res_kind)
            .chain(&c.mon_res_num)
            .chain(&c.mon_act_attack),
    );
    v.extend([c.trap_oper_type, c.trap_random_per, c.trap_delay]);
    v.extend(c.trap_kind.iter().chain(&c.trap_level));
    if extended {
        v.extend([c.tele_world_id, c.tele_x, c.tele_y, c.tele_z]);
    }
    v
}

/// Changes the control payload of a respawn line from `old` to `new`: the payload is the line's last tokens (the
/// marker, then [`ctrl_values`]), and only the tokens whose value changed are rewritten; every other byte, the
/// data's irregular spacing included, stays. `old` must be what the line says.
pub fn patch_respawn_ctrl_line(
    line: &str,
    version: u8,
    extended: bool,
    old: &CtrlElemDef,
    new: &CtrlElemDef,
) -> Result<String, PatchError> {
    let toks = token_ranges(line);
    let before = ctrl_values(old, extended, version);
    let after = ctrl_values(new, extended, version);
    let n = before.len();
    if toks.len() < T_COMMON + n + 1 {
        return Err(PatchError::NotARespawnLine(line.to_owned()));
    }
    let first = toks.len() - n;
    let bad = || PatchError::NotARespawnLine(line.to_owned());
    let &(ma, mb) = toks.get(first - 1).ok_or_else(bad)?;
    if &line[ma..mb] != if extended { "2" } else { "1" } {
        return Err(PatchError::NotARespawnLine(line.to_owned()));
    }
    let mut out = String::with_capacity(line.len() + 16);
    let mut at = 0;
    for (k, (&o, &w)) in before.iter().zip(&after).enumerate() {
        let &(a, b) = toks.get(first + k).ok_or_else(bad)?;
        let tok = &line[a..b];
        if !is_plain_number(tok) {
            return Err(PatchError::NotANumber {
                field: "control payload",
                token: tok.to_owned(),
            });
        }
        if o == w {
            continue;
        }
        out.push_str(&line[at..a]);
        out.push_str(&fmt_u32(w));
        at = b;
    }
    out.push_str(&line[at..]);
    Ok(out)
}

/// `(start, end)` byte ranges of the whitespace-separated tokens of `line`.
fn token_ranges(line: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                out.push((s, i));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push((s, line.len()));
    }
    out
}

fn is_plain_number(t: &str) -> bool {
    let t = t.strip_prefix('-').unwrap_or(t);
    !t.is_empty()
        && t.chars().all(|c| c.is_ascii_digit() || c == '.')
        && t.chars().any(|c| c.is_ascii_digit())
}

/// Applies `edit` to one respawn line (no line ending): only the tokens of the edited fields change, every other
/// byte stays. A float token keeps `%.6f`; an unchanged value keeps its token even when listed in the edit.
pub fn patch_respawn_line(line: &str, edit: &RespawnEdit) -> Result<String, PatchError> {
    let toks = token_ranges(line);
    let kw_ok = toks.first().is_some_and(|&(a, b)| {
        let kw = &line[a..b];
        kw == "respawn"
            || (kw.starts_with("respawn")
                && kw[7..].parse::<u8>().is_ok_and(|n| (2..=7).contains(&n)))
    });
    if !kw_ok || toks.len() < T_COMMON {
        return Err(PatchError::NotARespawnLine(line.to_owned()));
    }
    let version = toks
        .first()
        .and_then(|&(a, b)| line[a..b][7..].parse::<u8>().ok())
        .unwrap_or(1);
    let need = |field: &'static str, min: u8| {
        if version < min {
            Err(PatchError::NotInVersion { field, version })
        } else {
            Ok(())
        }
    };
    let mut repl: Vec<(usize, &'static str, String)> = Vec::new();
    if let Some(v) = edit.index {
        repl.push((T_INDEX, "index", fmt_u32(v)));
    }
    for (range, at, field) in [
        (edit.day, T_DAY, "day range"),
        (edit.hour, T_HOUR, "hour range"),
        (edit.item, T_ITEM, "item range"),
    ] {
        if let Some((lo, hi)) = range {
            need(field, 2)?;
            repl.push((at, field, fmt_u32(lo)));
            repl.push((at + 1, field, fmt_u32(hi)));
        }
    }
    if let Some(v) = edit.ai_state {
        need("AI state", 4)?;
        repl.push((T_AI_STATE, "AI state", fmt_u32(v)));
    }
    if let Some(v) = edit.angle {
        need("angle", 4)?;
        repl.push((T_ANGLE, "angle", fmt_float(v)));
    }
    if let Some(p) = edit.pos {
        for (k, v) in p.iter().enumerate() {
            repl.push((T_POS + k, "position", fmt_float(*v)));
        }
    }
    if let Some(v) = edit.max_count {
        repl.push((T_COUNT, "count", v.to_string()));
    }
    if let Some(v) = edit.time_s {
        repl.push((T_TIME, "time", fmt_u32(v)));
    }
    if let Some(v) = edit.max_attack_num {
        repl.push((T_ATTACK, "attack", v.to_string()));
    }
    if let Some(r) = edit.rect {
        for (k, v) in r.iter().enumerate() {
            repl.push((T_RECT + k, "rect", v.to_string()));
        }
    }
    repl.sort_by_key(|r| r.0);
    let mut out = String::with_capacity(line.len() + 16);
    let mut at = 0;
    for (ti, field, new) in repl {
        let Some(&(a, b)) = toks.get(ti) else {
            return Err(PatchError::NotARespawnLine(line.to_owned()));
        };
        let old = &line[a..b];
        if !is_plain_number(old) {
            return Err(PatchError::NotANumber {
                field,
                token: old.to_owned(),
            });
        }
        // Keep the old token when it already says the new value (`55` vs `55`, `80.000000` vs `80.000000`).
        let same = if old.contains('.') || new.contains('.') {
            old.parse::<f32>().ok() == new.parse::<f32>().ok()
        } else {
            old == new
        };
        out.push_str(&line[at..a]);
        out.push_str(if same { old } else { &new });
        at = b;
    }
    out.push_str(&line[at..]);
    Ok(out)
}

/// How the bytes of a text file are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Units {
    /// UTF-16LE after a 2-byte BOM.
    Utf16Le,
    /// Bytes (ASCII-compatible: UTF-8, CP949, windows-1252), after a UTF-8 BOM if any.
    Bytes,
}

fn units_of(bytes: &[u8]) -> (Units, usize) {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        (Units::Utf16Le, 2)
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        (Units::Bytes, 3)
    } else {
        (Units::Bytes, 0)
    }
}

/// The units, the bytes before a line, the line and the rest.
type LineSplit<'a> = (Units, &'a [u8], &'a [u8], &'a [u8]);

/// The bytes before line `n`, the line itself (without its ending) and the rest.
fn split_at_line(bytes: &[u8], n: u32) -> Option<LineSplit<'_>> {
    let (u, a, b) = line_range(bytes, n)?;
    Some((u, bytes.get(..a)?, bytes.get(a..b)?, bytes.get(b..)?))
}

/// The byte range of line `n` (1-based) without its line ending (`\r\n` or `\n`).
fn line_range(bytes: &[u8], n: u32) -> Option<(Units, usize, usize)> {
    let (u, start) = units_of(bytes);
    let w = if u == Units::Utf16Le { 2 } else { 1 };
    let is = |i: usize, c: u8| {
        if w == 2 {
            bytes.get(i) == Some(&c) && bytes.get(i + 1) == Some(&0)
        } else {
            bytes.get(i) == Some(&c)
        }
    };
    let mut line = 1u32;
    let mut i = start;
    let mut begin = start;
    while line < n {
        if i + w > bytes.len() {
            return None;
        }
        if is(i, b'\n') {
            line += 1;
            begin = i + w;
        }
        i += w;
    }
    let mut end = begin;
    while end + w <= bytes.len() && !is(end, b'\n') {
        end += w;
    }
    if end >= w && end > begin && is(end - w, b'\r') {
        end -= w;
    }
    Some((u, begin, end))
}

/// The text of line `n` (1-based) of a raw file, without its line ending.
pub fn line_text(bytes: &[u8], n: u32) -> Option<String> {
    let (u, _, line, _) = split_at_line(bytes, n)?;
    Some(match u {
        Units::Utf16Le => {
            let cu: Vec<u16> = line
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            String::from_utf16_lossy(&cu)
        }
        Units::Bytes => String::from_utf8_lossy(line).into_owned(),
    })
}

/// `bytes` with line `n` (1-based) replaced by `text`; the line ending and every other byte stay. `text` must
/// not hold a line break, and must be ASCII in a single-byte file.
pub fn replace_line(bytes: &[u8], n: u32, text: &str) -> Result<Vec<u8>, PatchError> {
    if text.contains(['\r', '\n']) {
        return Err(PatchError::BadLineText);
    }
    let (u, before, _, after) = split_at_line(bytes, n).ok_or(PatchError::NoSuchLine(n))?;
    let mut out = Vec::with_capacity(bytes.len() + 64);
    out.extend_from_slice(before);
    match u {
        Units::Utf16Le => {
            for cu in text.encode_utf16() {
                out.extend_from_slice(&cu.to_le_bytes());
            }
        }
        Units::Bytes => {
            if !text.is_ascii() {
                return Err(PatchError::BadLineText);
            }
            out.extend_from_slice(text.as_bytes());
        }
    }
    out.extend_from_slice(after);
    Ok(out)
}

/// The line ending right after a line's content at `end`: `(length in bytes, is CRLF)`; `(0, true)` for the
/// last line without one.
fn ending_at(bytes: &[u8], u: Units, end: usize) -> (usize, bool) {
    let w = if u == Units::Utf16Le { 2 } else { 1 };
    let is = |i: usize, c: u8| {
        if w == 2 {
            bytes.get(i) == Some(&c) && bytes.get(i + 1) == Some(&0)
        } else {
            bytes.get(i) == Some(&c)
        }
    };
    if is(end, b'\r') && is(end + w, b'\n') {
        (2 * w, true)
    } else if is(end, b'\n') {
        (w, false)
    } else {
        (0, true)
    }
}

/// `text` in the file's units (UTF-16 LE or single bytes; ASCII only in a single-byte file).
fn encode_units(u: Units, text: &str, out: &mut Vec<u8>) -> Result<(), PatchError> {
    match u {
        Units::Utf16Le => {
            for cu in text.encode_utf16() {
                out.extend_from_slice(&cu.to_le_bytes());
            }
        }
        Units::Bytes => {
            if !text.is_ascii() {
                return Err(PatchError::BadLineText);
            }
            out.extend_from_slice(text.as_bytes());
        }
    }
    Ok(())
}

/// `bytes` with `text` as a new line after line `n` (1-based), ended like line `n`. When line `n` is the last
/// line and has no ending, a CRLF goes before the new line and the file still ends without one. Every other byte
/// stays.
pub fn insert_line_after(bytes: &[u8], n: u32, text: &str) -> Result<Vec<u8>, PatchError> {
    if text.contains(['\r', '\n']) {
        return Err(PatchError::BadLineText);
    }
    let (u, _, end) = line_range(bytes, n).ok_or(PatchError::NoSuchLine(n))?;
    let (len, crlf) = ending_at(bytes, u, end);
    let mut eol = Vec::new();
    encode_units(u, if crlf { "\r\n" } else { "\n" }, &mut eol)?;
    let mut line = Vec::new();
    encode_units(u, text, &mut line)?;
    let cut = end + len;
    let mut out = Vec::with_capacity(bytes.len() + line.len() + eol.len());
    out.extend_from_slice(bytes.get(..cut).ok_or(PatchError::NoSuchLine(n))?);
    if len == 0 {
        out.extend_from_slice(&eol);
        out.extend_from_slice(&line);
    } else {
        out.extend_from_slice(&line);
        out.extend_from_slice(&eol);
    }
    out.extend_from_slice(bytes.get(cut..).ok_or(PatchError::NoSuchLine(n))?);
    Ok(out)
}

/// `bytes` without line `n` (1-based) and its line ending (for a last line without one, the ending before it).
/// Every other byte stays.
pub fn remove_line(bytes: &[u8], n: u32) -> Result<Vec<u8>, PatchError> {
    let (u, begin, end) = line_range(bytes, n).ok_or(PatchError::NoSuchLine(n))?;
    let (len, _) = ending_at(bytes, u, end);
    let (from, to) = if len > 0 || n == 1 {
        (begin, end + len)
    } else {
        let (_, _, prev_end) = line_range(bytes, n - 1).ok_or(PatchError::NoSuchLine(n))?;
        (prev_end, end)
    };
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(bytes.get(..from).ok_or(PatchError::NoSuchLine(n))?);
    out.extend_from_slice(bytes.get(to..).ok_or(PatchError::NoSuchLine(n))?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "respawn3 5 651 3016.812256 71.095688 2479.061768 12 55 1 2964 2422 3045 2539 1 30 1 24 1 1 0 ";
    const CTRL: &str = "respawn7 2 38 1217.367065 84.902328 789.186707 5 300 0 1206 783 1222 795 1 30 1 24 1 1 2 23.000000 -1 0 2  0 0 0";

    fn utf16(s: &str) -> Vec<u8> {
        let mut b = vec![0xFF, 0xFE];
        for cu in s.encode_utf16() {
            b.extend_from_slice(&cu.to_le_bytes());
        }
        b
    }

    #[test]
    fn patch_changes_only_the_edited_tokens() {
        let e = RespawnEdit {
            max_count: Some(20),
            time_s: Some(30),
            ..RespawnEdit::default()
        };
        let out = patch_respawn_line(LINE, &e).unwrap();
        assert_eq!(
            out,
            "respawn3 5 651 3016.812256 71.095688 2479.061768 20 30 1 2964 2422 3045 2539 1 30 1 24 1 1 0 "
        );
        let r = RespawnEdit {
            rect: Some([1, 2, 3, 4]),
            ..RespawnEdit::default()
        };
        let out = patch_respawn_line(CTRL, &r).unwrap();
        assert_eq!(
            &out[..60],
            &CTRL.replace("1206 783 1222 795", "1 2 3 4")[..60]
        );
        assert!(
            out.ends_with(" -1 0 2  0 0 0"),
            "the ctrl spacing stays: {out}"
        );
    }

    #[test]
    fn same_value_keeps_the_token() {
        let e = RespawnEdit {
            pos: Some([3016.8123, 71.09569, 2479.0618]),
            ..RespawnEdit::default()
        };
        assert_eq!(patch_respawn_line(LINE, &e).unwrap(), LINE);
    }

    #[test]
    fn refuses_defines_and_other_lines() {
        let e = RespawnEdit {
            max_count: Some(1),
            ..RespawnEdit::default()
        };
        assert!(patch_respawn_line("region3 6 10 1 2 3", &e).is_err());
        let d = LINE.replace(" 12 55 ", " MAXC 55 ");
        assert!(matches!(
            patch_respawn_line(&d, &e),
            Err(PatchError::NotANumber { .. })
        ));
    }

    #[test]
    fn insert_and_remove_lines() {
        for text in ["// head\r\nrespawn3 a\r\nlast", "a\nb\n", "only"] {
            for bytes in [utf16(text), text.as_bytes().to_vec()] {
                let lines = text.split('\n').count() as u32;
                for n in 1..=lines {
                    let ins = insert_line_after(&bytes, n, "new").unwrap();
                    assert_eq!(
                        line_text(&ins, n + 1).as_deref(),
                        Some("new"),
                        "{text:?} after {n}"
                    );
                    assert_eq!(remove_line(&ins, n + 1).unwrap(), bytes, "{text:?} at {n}");
                }
            }
        }
        let t = "a\r\nb\r\nc";
        assert_eq!(remove_line(t.as_bytes(), 2).unwrap(), b"a\r\nc");
        assert_eq!(remove_line(t.as_bytes(), 3).unwrap(), b"a\r\nb");
        assert_eq!(remove_line(t.as_bytes(), 1).unwrap(), b"b\r\nc");
        assert!(insert_line_after(t.as_bytes(), 1, "x\ny").is_err());
    }

    #[test]
    fn replace_line_keeps_other_bytes() {
        let text = "// head\r\n\r\nrespawn3 a\r\nlast";
        for bytes in [utf16(text), text.as_bytes().to_vec()] {
            assert_eq!(line_text(&bytes, 3).as_deref(), Some("respawn3 a"));
            assert_eq!(line_text(&bytes, 4).as_deref(), Some("last"));
            let out = replace_line(&bytes, 3, "respawn3 bb").unwrap();
            let want = text.replace("respawn3 a", "respawn3 bb");
            let want = if bytes[0] == 0xFF {
                utf16(&want)
            } else {
                want.into_bytes()
            };
            assert_eq!(out, want);
            // The last line has no line ending; "last" -> "x" is three units shorter.
            let unit = if bytes[0] == 0xFF { 2 } else { 1 };
            assert_eq!(
                replace_line(&bytes, 4, "x").unwrap().len(),
                bytes.len() - 3 * unit
            );
            assert!(replace_line(&bytes, 9, "x").is_err());
        }
    }
}

// ---- regions ----------------------------------------------------------------------------------------------

/// Token positions (0 = `region3`) of a region line (`ReadRegion`, ATools `Region.cpp:32-80`): `type index x y z
/// attribute music directMusic "script" "sound" teleWorld tx ty tz rect0 rect1 rect2 rect3 "key" targetKey ...`.
const R_POS: usize = 3;
const R_ATTR: usize = 6;
const R_MUSIC: usize = 7;
const R_DIRECT_MUSIC: usize = 8;
const R_SCRIPT: usize = 9;
const R_SOUND: usize = 10;
const R_TELE_WORLD: usize = 11;
const R_TELE_POS: usize = 12;
const R_RECT: usize = 15;
/// The keyword and the fields up to the rect.
const R_COMMON: usize = 19;
const R_KEY: usize = 19;
const R_TARGET_KEY: usize = 20;
/// The entry requirements of a `region3` line, in file order (`RegionReq`).
const R_REQ: usize = 21;

/// The fields a region edit may change; `None` keeps the field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegionEdit {
    /// `vPos` (world units): the spawn point of a revival region.
    pub pos: Option<[f32; 3]>,
    /// `m_rect` `[x1, z1, x2, z2]` (world units).
    pub rect: Option<[i32; 4]>,
    /// `m_dwAttribute` (`RA_*` flags), written `0x..` as the data has it.
    pub attribute: Option<u32>,
    /// `m_dwIdTeleWorld` (0 = not a portal).
    pub tele_world: Option<u32>,
    /// `m_vTeleWorld`.
    pub tele_pos: Option<[f32; 3]>,
    /// `m_dwIdMusic` (a `BGM_*` id; 0 = none).
    pub music: Option<u32>,
    /// `m_bDirectMusic`.
    pub direct_music: Option<bool>,
    /// `m_szScript` (quoted on the line; at most 31 characters, no quote).
    pub script: Option<String>,
    /// `m_szSound`.
    pub sound: Option<String>,
    /// `m_szKey`: the region's key (a revival region's name, a lodestar target).
    pub key: Option<String>,
    /// `m_bTargetKey`.
    pub target_key: Option<bool>,
    /// The entry requirements (`region3` only), each `None` keeps the field: item, item count, min / max level
    /// (`u32::MAX` = none, written `-1` as the data has it), quest, quest flag, job, gender (-1 = none), party,
    /// guild and chao key flags. This one: `m_uItemId`.
    pub req_item: Option<u32>,
    /// `m_uiItemCount`.
    pub req_item_count: Option<u32>,
    /// `m_uiMinLevel`.
    pub req_min_level: Option<u32>,
    /// `m_uiMaxLevel`.
    pub req_max_level: Option<u32>,
    /// `m_iQuest`.
    pub req_quest: Option<i32>,
    /// `m_iQuestFlag`.
    pub req_quest_flag: Option<i32>,
    /// `m_iJob`.
    pub req_job: Option<i32>,
    /// `m_iGender`.
    pub req_gender: Option<i32>,
    /// `m_bCheckParty`.
    pub req_check_party: Option<bool>,
    /// `m_bCheckGuild`.
    pub req_check_guild: Option<bool>,
    /// `m_bChaoKey`.
    pub req_chao_key: Option<bool>,
}

impl RegionEdit {
    /// `true` when the edit changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == RegionEdit::default()
    }

    /// `r` with this edit applied.
    pub fn apply(&self, r: &RegionDef) -> RegionDef {
        let mut o = r.clone();
        if let Some(v) = self.pos {
            o.pos = v;
        }
        if let Some(v) = self.rect {
            o.rect = v;
        }
        if let Some(v) = self.attribute {
            o.attribute = v;
        }
        if let Some(v) = self.tele_world {
            o.tele_world = v;
        }
        if let Some(v) = self.tele_pos {
            o.tele_pos = v;
        }
        if let Some(v) = self.music {
            o.music = v;
        }
        if let Some(v) = self.direct_music {
            o.direct_music = v;
        }
        if let Some(v) = &self.script {
            o.script.clone_from(v);
        }
        if let Some(v) = &self.sound {
            o.sound.clone_from(v);
        }
        if let Some(v) = &self.key {
            o.key.clone_from(v);
        }
        if let Some(v) = self.target_key {
            o.target_key = v;
        }
        if let Some(q) = o.req.as_mut() {
            if let Some(v) = self.req_item {
                q.item = v;
            }
            if let Some(v) = self.req_item_count {
                q.item_count = v;
            }
            if let Some(v) = self.req_min_level {
                q.min_level = v;
            }
            if let Some(v) = self.req_max_level {
                q.max_level = v;
            }
            if let Some(v) = self.req_quest {
                q.quest = v;
            }
            if let Some(v) = self.req_quest_flag {
                q.quest_flag = v;
            }
            if let Some(v) = self.req_job {
                q.job = v;
            }
            if let Some(v) = self.req_gender {
                q.gender = v;
            }
            if let Some(v) = self.req_check_party {
                q.check_party = v;
            }
            if let Some(v) = self.req_check_guild {
                q.check_guild = v;
            }
            if let Some(v) = self.req_chao_key {
                q.chao_key = v;
            }
        }
        o
    }

    /// Whether the edit touches the entry requirements (fields 21-31 of a `region3` line).
    pub fn has_req(&self) -> bool {
        self.req_item.is_some()
            || self.req_item_count.is_some()
            || self.req_min_level.is_some()
            || self.req_max_level.is_some()
            || self.req_quest.is_some()
            || self.req_quest_flag.is_some()
            || self.req_job.is_some()
            || self.req_gender.is_some()
            || self.req_check_party.is_some()
            || self.req_check_guild.is_some()
            || self.req_chao_key.is_some()
    }
}

/// A quoted string field's new token; refused when it would break the line or the original's buffer.
fn quoted(field: &'static str, v: &str) -> Result<String, PatchError> {
    if v.contains(['"', '\r', '\n'])
        || v.chars().count() > super::ORIGINAL_STRING_MAX
        || !v.is_ascii()
    {
        return Err(PatchError::BadString {
            field,
            value: v.to_owned(),
        });
    }
    Ok(format!("\"{v}\""))
}

/// Token ranges like [`token_ranges`], but a token that starts with `"` runs to the next `"` (a quoted string
/// with spaces stays one token).
fn quoted_token_ranges(line: &str) -> Vec<(usize, usize)> {
    let b = line.as_bytes();
    let at = |i: usize| b.get(i).copied();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(c) = at(i) {
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if c == b'"' {
            i += 1;
            while at(i).is_some_and(|c| c != b'"') {
                i += 1;
            }
            i = (i + 1).min(b.len());
        } else {
            while at(i).is_some_and(|c| !c.is_ascii_whitespace()) {
                i += 1;
            }
        }
        out.push((start, i));
    }
    out
}

fn is_hex_number(t: &str) -> bool {
    t.strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Applies `edit` to the first line of a `region3` record (no line ending): only the tokens of the edited
/// fields change, every other byte stays (the title and description blocks are on later lines).
pub fn patch_region_line(line: &str, edit: &RegionEdit) -> Result<String, PatchError> {
    let toks = quoted_token_ranges(line);
    let kw_ok = toks.first().is_some_and(|&(a, b)| &line[a..b] == "region3");
    let quotes_ok = [9usize, 10].iter().all(|&k| {
        toks.get(k)
            .is_some_and(|&(a, b)| line[a..b].starts_with('"') && line[a..b].ends_with('"'))
    });
    if !kw_ok || !quotes_ok || toks.len() < R_COMMON {
        return Err(PatchError::NotARegionLine(line.to_owned()));
    }
    let mut repl: Vec<(usize, &'static str, String)> = Vec::new();
    if let Some(p) = edit.pos {
        for (k, v) in p.iter().enumerate() {
            repl.push((R_POS + k, "position", fmt_float(*v)));
        }
    }
    if let Some(v) = edit.attribute {
        repl.push((R_ATTR, "attribute", format!("{v:#x}")));
    }
    if let Some(v) = edit.tele_world {
        repl.push((R_TELE_WORLD, "teleport world", v.to_string()));
    }
    if let Some(p) = edit.tele_pos {
        for (k, v) in p.iter().enumerate() {
            repl.push((R_TELE_POS + k, "teleport position", fmt_float(*v)));
        }
    }
    if let Some(r) = edit.rect {
        for (k, v) in r.iter().enumerate() {
            repl.push((R_RECT + k, "rect", v.to_string()));
        }
    }
    if let Some(v) = edit.music {
        repl.push((R_MUSIC, "music", v.to_string()));
    }
    if let Some(v) = edit.direct_music {
        repl.push((R_DIRECT_MUSIC, "direct music", u8::from(v).to_string()));
    }
    if let Some(v) = edit.target_key {
        repl.push((R_TARGET_KEY, "target key", u8::from(v).to_string()));
    }
    let req: [(Option<String>, &'static str); 11] = [
        (edit.req_item.map(fmt_u32), "item"),
        (edit.req_item_count.map(fmt_u32), "item count"),
        (edit.req_min_level.map(fmt_u32), "min level"),
        (edit.req_max_level.map(fmt_u32), "max level"),
        (edit.req_quest.map(|v| v.to_string()), "quest"),
        (edit.req_quest_flag.map(|v| v.to_string()), "quest flag"),
        (edit.req_job.map(|v| v.to_string()), "job"),
        (edit.req_gender.map(|v| v.to_string()), "gender"),
        (
            edit.req_check_party.map(|v| u8::from(v).to_string()),
            "party",
        ),
        (
            edit.req_check_guild.map(|v| u8::from(v).to_string()),
            "guild",
        ),
        (
            edit.req_chao_key.map(|v| u8::from(v).to_string()),
            "chao key",
        ),
    ];
    if edit.has_req() && toks.len() < R_REQ + 11 {
        return Err(PatchError::NotARegionLine(line.to_owned()));
    }
    for (k, (v, field)) in req.into_iter().enumerate() {
        if let Some(v) = v {
            repl.push((R_REQ + k, field, v));
        }
    }
    // the quoted strings: their token is replaced whole (quotes included)
    let mut strings: Vec<(usize, String)> = Vec::new();
    if let Some(v) = &edit.script {
        strings.push((R_SCRIPT, quoted("script", v)?));
    }
    if let Some(v) = &edit.sound {
        strings.push((R_SOUND, quoted("sound", v)?));
    }
    if let Some(v) = &edit.key {
        let Some(&(a, b)) = toks.get(R_KEY) else {
            return Err(PatchError::NotARegionLine(line.to_owned()));
        };
        if !(line[a..b].starts_with('"') && line[a..b].ends_with('"') && b - a >= 2) {
            return Err(PatchError::NotARegionLine(line.to_owned()));
        }
        strings.push((R_KEY, quoted("key", v)?));
    }
    repl.sort_by_key(|r| r.0);
    // one ordered list of (token, field, new text, quoted)
    let mut all: Vec<(usize, &'static str, String, bool)> = repl
        .into_iter()
        .map(|(t, f, n)| (t, f, n, false))
        .chain(strings.into_iter().map(|(t, n)| (t, "string", n, true)))
        .collect();
    all.sort_by_key(|r| r.0);
    let mut out = String::with_capacity(line.len() + 16);
    let mut at = 0;
    for (ti, field, new, is_quoted) in all {
        if is_quoted {
            let Some(&(a, b)) = toks.get(ti) else {
                return Err(PatchError::NotARegionLine(line.to_owned()));
            };
            out.push_str(&line[at..a]);
            out.push_str(&new);
            at = b;
            continue;
        }
        let Some(&(a, b)) = toks.get(ti) else {
            return Err(PatchError::NotARegionLine(line.to_owned()));
        };
        let old = &line[a..b];
        let hex = ti == R_ATTR;
        if !(if hex {
            is_hex_number(old)
        } else {
            is_plain_number(old)
        }) {
            return Err(PatchError::NotANumber {
                field,
                token: old.to_owned(),
            });
        }
        let same = if hex {
            u32::from_str_radix(&old[2..], 16).ok() == u32::from_str_radix(&new[2..], 16).ok()
        } else if old.contains('.') || new.contains('.') {
            old.parse::<f32>().ok() == new.parse::<f32>().ok()
        } else {
            old == new
        };
        out.push_str(&line[at..a]);
        out.push_str(if same { old } else { &new });
        at = b;
    }
    out.push_str(&line[at..]);
    Ok(out)
}
