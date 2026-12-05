//! Where the editable values sit in a [`TextFile`]: the cells of a prop table, the texts of a string table and
//! the values of a define header. Only positions are found here; the game's own loaders (`flyff-data`,
//! `flyff-script`) still decide what the values mean, and every edit is checked through them (`check.rs`).

use super::text::{Line, TextFile};

/// What kind of editable text file a path is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A prop table (`propItem.txt`, `propMover.txt`, `propSkillAdd.csv` ...): one row per line.
    Table,
    /// A string table (`*.txt.txt`): `IDS_KEY<whitespace>text` per line.
    Strings,
    /// A define header (`*.h`): `#define NAME VALUE`.
    Defines,
}

impl Kind {
    /// The kind of `path` by its name, `None` for a file these editors do not handle.
    pub fn of(path: &str) -> Option<Kind> {
        let lower = path.to_ascii_lowercase();
        let name = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
        if name.ends_with(".txt.txt") {
            Some(Kind::Strings)
        } else if name.ends_with(".h") {
            Some(Kind::Defines)
        } else if name.starts_with("prop") && (name.ends_with(".txt") || name.ends_with(".csv")) {
            Some(Kind::Table)
        } else {
            None
        }
    }

    /// The word for answers.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Table => "table",
            Kind::Strings => "strings",
            Kind::Defines => "defines",
        }
    }
}

/// A byte range of the decoded text.
pub type Span = (usize, usize);

/// One data row of a table.
#[derive(Clone, Debug)]
pub struct Row {
    /// The row's line.
    pub line: Line,
    /// The cells, in order.
    pub cells: Vec<Span>,
}

/// A parsed prop table.
#[derive(Clone, Debug)]
pub struct Table {
    /// Cells are separated by commas (`.csv`) instead of white space.
    pub comma: bool,
    /// The column names of the header comment (`//dwID<tab>szName ...`) that matches the rows' cell count
    /// best; `None` when there is no header.
    pub header: Option<Vec<String>>,
    /// The column that names a row (`dwID` when the header has it, else the first).
    pub key_col: usize,
    /// The data rows.
    pub rows: Vec<Row>,
    /// How many cells most rows have.
    pub width: usize,
}

/// For each line: whether it starts inside a `/* ... */` block comment (the game's scanner skips those). `//`
/// comments and quoted runs are respected while looking for the block marks.
pub fn block_starts(f: &TextFile, lines: &[Line]) -> Vec<bool> {
    let mut out = Vec::with_capacity(lines.len());
    let mut inb = false;
    for l in lines {
        out.push(inb);
        let b = f.line_text(*l).as_bytes();
        let mut i = 0;
        while i < b.len() {
            if inb {
                if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    inb = false;
                    i += 2;
                    continue;
                }
            } else if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
                break;
            } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                inb = true;
                i += 2;
                continue;
            } else if b[i] == b'"' {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
            }
            i += 1;
        }
    }
    out
}

/// The cells of `s` (a line's text starting at offset `base`) separated by white space; a `"` opens a quoted
/// run in which white space does not split; `//` or `/*` outside quotes ends the cells (a comment).
fn ws_cells(s: &str, base: usize) -> Vec<Span> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
        if i >= b.len() || (b[i] == b'/' && matches!(b.get(i + 1), Some(b'/' | b'*'))) {
            break;
        }
        let start = i;
        let mut quoted = false;
        while i < b.len() {
            let c = b[i];
            if c == b'"' {
                quoted = !quoted;
            } else if !quoted && (c == b' ' || c == b'\t') {
                break;
            }
            i += 1;
        }
        out.push((base + start, base + i));
    }
    out
}

/// The cells of a comma separated line (each trimmed of white space; an empty cell is an empty span).
fn comma_cells(s: &str, base: usize) -> Vec<Span> {
    let mut out = Vec::new();
    let mut at = 0;
    for part in s.split(',') {
        let lead = part.len() - part.trim_start().len();
        let trimmed = part.trim();
        let st = base + at + lead;
        out.push((st, st + trimmed.len()));
        at += part.len() + 1;
    }
    out
}

/// The names of a header comment line (after `//`; each name loses its own leading `//`).
fn header_names(s: &str, comma: bool) -> Vec<String> {
    let body = s.trim_start().trim_start_matches('/');
    let parts: Vec<&str> = if comma {
        body.split(',').collect()
    } else {
        body.split(['\t', ' ']).filter(|p| !p.is_empty()).collect()
    };
    parts
        .into_iter()
        .map(|p| p.trim().trim_start_matches('/').to_owned())
        .collect()
}

/// Parses a prop table.
pub fn table(f: &TextFile, comma: bool) -> Table {
    let mut rows = Vec::new();
    let mut headers: Vec<Vec<String>> = Vec::new();
    let lines = f.lines();
    let blocked = block_starts(f, &lines);
    for (&l, &inb) in lines.iter().zip(&blocked) {
        let s = f.line_text(l);
        let t = s.trim();
        if inb || t.is_empty() || t.starts_with("/*") {
            continue;
        }
        if t.starts_with("//") {
            if rows.is_empty() {
                headers.push(header_names(t, comma));
            }
            continue;
        }
        let cells = if comma {
            comma_cells(s, l.start)
        } else {
            ws_cells(s, l.start)
        };
        if !cells.is_empty() {
            rows.push(Row { line: l, cells });
        }
    }
    let mut counts = std::collections::BTreeMap::<usize, usize>::new();
    for r in &rows {
        *counts.entry(r.cells.len()).or_default() += 1;
    }
    let width = counts
        .iter()
        .max_by_key(|(_, n)| **n)
        .map(|(w, _)| *w)
        .unwrap_or(0);
    let header = headers
        .into_iter()
        .filter(|h| h.len() >= 2)
        .min_by_key(|h| h.len().abs_diff(width));
    let key_col = header
        .as_ref()
        .and_then(|h| h.iter().position(|n| n.eq_ignore_ascii_case("dwID")))
        .unwrap_or(0);
    Table {
        comma,
        header,
        key_col,
        rows,
        width,
    }
}

impl Table {
    /// The name of column `i`: the header's when the header has exactly as many names as the rows have cells,
    /// else `c<i>`.
    pub fn column_name(&self, i: usize) -> String {
        match &self.header {
            Some(h) if h.len() == self.width => h[i].clone(),
            _ => format!("c{i}"),
        }
    }

    /// The header names may be used: they match the rows' width.
    pub fn named(&self) -> bool {
        self.header.as_ref().is_some_and(|h| h.len() == self.width)
    }

    /// Column `name`: a header name (case-insensitive), `c<i>` or a plain index.
    pub fn column(&self, name: &str) -> Option<usize> {
        let n = name.trim();
        if let Some(i) = n
            .strip_prefix('c')
            .or(Some(n))
            .and_then(|d| d.parse::<usize>().ok())
            && i < self.width
        {
            return Some(i);
        }
        if self.named() {
            return self
                .header
                .as_ref()?
                .iter()
                .position(|h| h.eq_ignore_ascii_case(n));
        }
        None
    }

    /// The key of `r` (its `key_col` cell).
    pub fn key<'a>(&self, f: &'a TextFile, r: &Row) -> &'a str {
        r.cells
            .get(self.key_col)
            .map(|&(s, e)| &f.text[s..e])
            .unwrap_or("")
    }
}

/// One entry of a string table.
#[derive(Clone, Debug)]
pub struct StringEntry {
    /// Its line.
    pub line: Line,
    /// The key (`IDS_...`).
    pub key: Span,
    /// The text: the rest of the line after the key and its white space, trimmed at the end. Empty at the
    /// line's end when there is no text.
    pub value: Span,
    /// White space separates key and text (else a new text needs a tab before it).
    pub has_sep: bool,
}

/// Parses a string table (one entry per line, as `CStringTable::LoadText` reads it).
pub fn strings(f: &TextFile) -> Vec<StringEntry> {
    let mut out = Vec::new();
    let lines = f.lines();
    let blocked = block_starts(f, &lines);
    for (&l, &inb) in lines.iter().zip(&blocked) {
        let s = f.line_text(l);
        let lead = s.len() - s.trim_start().len();
        let rest = &s[lead..];
        if inb || rest.is_empty() || rest.starts_with("//") || rest.starts_with("/*") {
            continue;
        }
        let key_len = rest.find([' ', '\t']).unwrap_or(rest.len());
        let key = (l.start + lead, l.start + lead + key_len);
        let after = &rest[key_len..];
        let sep = after.len() - after.trim_start().len();
        let v = after.trim();
        let vs = key.1 + sep;
        out.push(StringEntry {
            line: l,
            key,
            value: (vs, vs + v.len()),
            has_sep: sep > 0,
        });
    }
    out
}

/// One `#define NAME VALUE` line.
#[derive(Clone, Debug)]
pub struct DefineEntry {
    /// Its line.
    pub line: Line,
    /// The name.
    pub name: Span,
    /// The value token.
    pub value: Span,
}

/// Parses a define header: every `#define NAME VALUE` line (guards without a value are skipped).
pub fn defines(f: &TextFile) -> Vec<DefineEntry> {
    let mut out = Vec::new();
    let lines = f.lines();
    let blocked = block_starts(f, &lines);
    for (&l, &inb) in lines.iter().zip(&blocked) {
        if inb {
            continue;
        }
        let s = f.line_text(l);
        let lead = s.len() - s.trim_start().len();
        let Some(rest) = s[lead..].strip_prefix("#define") else {
            continue;
        };
        let cells = ws_cells(rest, l.start + lead + "#define".len());
        if cells.len() >= 2 {
            out.push(DefineEntry {
                line: l,
                name: cells[0],
                value: cells[1],
            });
        }
    }
    out
}
