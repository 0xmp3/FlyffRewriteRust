//! A text file held so that writing it back gives the same bytes: UTF-16 LE (with or without its byte order
//! mark) or a byte file read one byte per character (Latin-1, so CP949 comments and any other bytes come back
//! unchanged). Edits change ranges of the decoded text; everything outside them keeps its bytes.

use anyhow::{Result, bail};

/// How the file is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// UTF-16 little endian; `bom`: the file starts with `FF FE`.
    Utf16Le { bom: bool },
    /// One byte per character (decoded as Latin-1, a lossless byte map).
    Bytes,
}

impl Encoding {
    /// A short name for answers.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf16Le { .. } => "utf-16",
            Encoding::Bytes => "bytes",
        }
    }
}

/// A decoded text file.
#[derive(Clone, Debug)]
pub struct TextFile {
    /// How it was stored (and is written back).
    pub enc: Encoding,
    /// The decoded text, line ends included.
    pub text: String,
}

/// One line of a [`TextFile`]: byte offsets into `text`, without the line end (`\r\n` or `\n`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// 1-based line number.
    pub number: usize,
    /// Start offset.
    pub start: usize,
    /// End offset (before `\r` / `\n`).
    pub end: usize,
}

/// UTF-16 without a byte order mark: an even length with zero high bytes in most of the first characters.
fn looks_utf16_no_bom(b: &[u8]) -> bool {
    if b.len() < 4 || !b.len().is_multiple_of(2) {
        return false;
    }
    let n = (b.len() / 2).min(256);
    let zero_high = (0..n).filter(|i| b[i * 2 + 1] == 0).count();
    zero_high * 10 >= n * 9
}

impl TextFile {
    /// Decodes `bytes`; refuses a file that would not come back byte for byte.
    pub fn decode(bytes: &[u8]) -> Result<TextFile> {
        let (enc, body) = if bytes.starts_with(&[0xFF, 0xFE]) {
            (Encoding::Utf16Le { bom: true }, &bytes[2..])
        } else if looks_utf16_no_bom(bytes) {
            (Encoding::Utf16Le { bom: false }, bytes)
        } else {
            (Encoding::Bytes, bytes)
        };
        let text = match enc {
            Encoding::Utf16Le { .. } => {
                if !body.len().is_multiple_of(2) {
                    bail!("odd length for a UTF-16 file");
                }
                let units: Vec<u16> = body
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                match String::from_utf16(&units) {
                    Ok(s) => s,
                    Err(_) => bail!("the UTF-16 file holds unpaired surrogates"),
                }
            }
            Encoding::Bytes => body.iter().map(|&b| char::from(b)).collect(),
        };
        let f = TextFile { enc, text };
        if f.encode()? != bytes {
            bail!("the file does not round-trip through its decoding");
        }
        Ok(f)
    }

    /// The file's bytes. Fails when the text holds a character the encoding cannot store.
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(match self.enc {
            Encoding::Utf16Le { bom } => {
                let mut out = Vec::with_capacity(self.text.len() * 2 + 2);
                if bom {
                    out.extend_from_slice(&[0xFF, 0xFE]);
                }
                for u in self.text.encode_utf16() {
                    out.extend_from_slice(&u.to_le_bytes());
                }
                out
            }
            Encoding::Bytes => {
                let mut out = Vec::with_capacity(self.text.len());
                for c in self.text.chars() {
                    let Ok(b) = u8::try_from(u32::from(c)) else {
                        bail!("{c:?} cannot be stored in a byte file");
                    };
                    out.push(b);
                }
                out
            }
        })
    }

    /// Whether `s` may be written into this file: a byte file takes ASCII only (its own non-ASCII bytes are
    /// CP949 or another code page we do not write).
    pub fn check_value(&self, s: &str) -> Result<()> {
        if s.contains(['\r', '\n']) {
            bail!("a value cannot hold a line break");
        }
        if self.enc == Encoding::Bytes && !s.is_ascii() {
            bail!("{s:?}: this file is a byte file; only ASCII can be written into it");
        }
        Ok(())
    }

    /// The lines.
    pub fn lines(&self) -> Vec<Line> {
        let mut out = Vec::new();
        let mut start = 0;
        let b = self.text.as_bytes();
        let mut number = 1;
        while start < b.len() {
            let nl = b[start..]
                .iter()
                .position(|&c| c == b'\n')
                .map(|p| start + p);
            let line_end = nl.unwrap_or(b.len());
            let end = if line_end > start && b[line_end - 1] == b'\r' {
                line_end - 1
            } else {
                line_end
            };
            out.push(Line { number, start, end });
            number += 1;
            match nl {
                Some(p) => start = p + 1,
                None => break,
            }
        }
        out
    }

    /// The text of `l`.
    pub fn line_text(&self, l: Line) -> &str {
        &self.text[l.start..l.end]
    }

    /// The text with the ranges `edits` (`start`, `end`, new text; not overlapping) replaced.
    pub fn with_edits(&self, edits: &[(usize, usize, String)]) -> Result<TextFile> {
        let mut e: Vec<&(usize, usize, String)> = edits.iter().collect();
        e.sort_by_key(|x| x.0);
        for w in e.windows(2) {
            if w[0].1 > w[1].0 {
                bail!("overlapping edits");
            }
        }
        let mut text = String::with_capacity(self.text.len() + 64);
        let mut at = 0;
        for (s, en, new) in e {
            text.push_str(&self.text[at..*s]);
            text.push_str(new);
            at = *en;
        }
        text.push_str(&self.text[at..]);
        Ok(TextFile {
            enc: self.enc,
            text,
        })
    }
}
