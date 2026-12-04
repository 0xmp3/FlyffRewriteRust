//! The bot's upgrade results (Plan/19 §12.1, `SmeltSafetyNtf`; WP-TEST-19 `upgrade_refine`): the answer codes of the safe smelt in order. The level the item
//! reached is the `ItemMirror`'s (`UpdateItem{UI_AO}`); this log is only "what did the server say" so that a script can tell a refusal from a failed roll.

use flyff_proto::pb;

/// `SmeltSafetyNtf.result`: invalid or refused, nothing consumed.
pub const REFUSED: u32 = 0;
/// `SmeltSafetyNtf.result`: success.
pub const SUCCESS: u32 = 1;
/// `SmeltSafetyNtf.result`: the roll failed, the target is kept.
pub const FAILED: u32 = 2;
/// `SmeltSafetyNtf.result`: the target is already at the maximum, nothing consumed.
pub const AT_MAX: u32 = 3;

/// One `SmeltSafetyNtf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmeltResult {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// `REFUSED` / `SUCCESS` / `FAILED` / `AT_MAX`.
    pub result: u32,
}

/// The `SmeltSafetyNtf` messages in order.
#[derive(Clone, Debug, Default)]
pub struct SmeltLog {
    /// Oldest first.
    pub results: Vec<SmeltResult>,
}

impl SmeltLog {
    /// A `SmeltSafetyNtf`.
    pub fn on_result(&mut self, m: &pb::SmeltSafetyNtf, seq: u64, frame: u64) {
        if self.results.len() >= 512 {
            self.results.remove(0);
        }
        self.results.push(SmeltResult {
            seq,
            frame,
            result: m.result,
        });
    }

    /// The results after sequence number `seq`.
    pub fn since(&self, seq: u64) -> Vec<SmeltResult> {
        self.results
            .iter()
            .filter(|r| r.seq > seq)
            .copied()
            .collect()
    }

    /// How many results of `code` came after `seq`.
    pub fn count_since(&self, seq: u64, code: u32) -> usize {
        self.since(seq).iter().filter(|r| r.result == code).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_are_kept_in_order_and_counted_after_a_sequence_number() {
        let mut log = SmeltLog::default();
        for (i, code) in [SUCCESS, FAILED, SUCCESS, AT_MAX].into_iter().enumerate() {
            log.on_result(&pb::SmeltSafetyNtf { result: code }, i as u64 + 1, 0);
        }
        assert_eq!(log.count_since(0, SUCCESS), 2);
        assert_eq!(log.count_since(2, SUCCESS), 1);
        assert_eq!(log.count_since(0, REFUSED), 0);
        assert_eq!(log.since(3).len(), 1);
    }
}
