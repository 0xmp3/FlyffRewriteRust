//! The `Text` messages the bot received (Plan/11 §10; WP-TEST-19): the server's resolved lines, a green system line (`TEXT_GENERAL`, 1) or a
//! modal message box (`TEXT_DIAG`, 2). The economy answers use them where the original used `AddDiagText` (the box of a sent letter, the refusals of
//! the post office, the legacy lines of the smelt). `DefinedText` (a text id) is the `FightLog`'s.

use flyff_proto::pb;

/// The most lines kept.
const CAP: usize = 256;

/// `TEXT_GENERAL`.
pub const GENERAL: u32 = 1;
/// `TEXT_DIAG` (a message box).
pub const DIAG: u32 = 2;

/// One received `Text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The global sequence number (`FightLog::stamp`).
    pub seq: u64,
    /// The local sim frame it was processed at.
    pub frame: u64,
    /// `TEXT_GENERAL` or `TEXT_DIAG`.
    pub kind: u32,
    /// The line.
    pub text: String,
}

/// The `Text` lines in order.
#[derive(Clone, Debug, Default)]
pub struct NoticeLog {
    /// Oldest first (at most 256).
    pub lines: Vec<Notice>,
    /// Lines received over the whole run.
    pub total: u64,
}

impl NoticeLog {
    /// A `Text` message.
    pub fn on_text(&mut self, seq: u64, frame: u64, m: &pb::Text) {
        self.total += 1;
        if self.lines.len() >= CAP {
            self.lines.drain(..CAP / 10);
        }
        self.lines.push(Notice {
            seq,
            frame,
            kind: m.kind,
            text: m.text.clone(),
        });
    }

    /// The lines after sequence number `seq`.
    pub fn since(&self, seq: u64) -> Vec<&Notice> {
        self.lines.iter().filter(|n| n.seq > seq).collect()
    }

    /// `true` when a line after `seq` contains `needle` (case-insensitive).
    pub fn mentions_since(&self, seq: u64, needle: &str) -> bool {
        let needle = needle.to_ascii_lowercase();
        self.since(seq)
            .iter()
            .any(|n| n.text.to_ascii_lowercase().contains(&needle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_kept_in_order_and_found_after_a_sequence_number() {
        let mut log = NoticeLog::default();
        let t = |kind, text: &str| pb::Text {
            kind,
            text: text.to_owned(),
        };
        log.on_text(3, 10, &t(DIAG, "Mail has been sent."));
        log.on_text(5, 12, &t(GENERAL, "You lack money."));
        assert_eq!(log.total, 2);
        assert!(log.mentions_since(0, "MAIL has been"));
        assert!(!log.mentions_since(3, "mail has been"));
        assert!(log.mentions_since(3, "lack money"));
        assert_eq!(log.since(4).len(), 1);
    }

    #[test]
    fn the_log_is_capped() {
        let mut log = NoticeLog::default();
        for i in 0..1000 {
            log.on_text(
                i,
                i,
                &pb::Text {
                    kind: GENERAL,
                    text: format!("line {i}"),
                },
            );
        }
        assert!(log.lines.len() <= CAP);
        assert_eq!(log.total, 1000);
        assert_eq!(log.lines.last().map(|n| n.seq), Some(999));
    }
}
