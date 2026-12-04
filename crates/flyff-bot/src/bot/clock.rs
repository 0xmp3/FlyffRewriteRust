//! The server-frame estimator of the bot (Plan/60 §11.2 item 3, Plan/11 §8.1): the same algorithm as the browser's
//! `web/src/net/clock.ts`. One sample is `offset = server_frame - client_frame_echo - rtt_frames / 2`; the
//! estimate is the median of the last five samples, so one delayed reply per five does not move it.

/// Number of samples the medians are taken over.
pub const CLOCK_WINDOW: usize = 5;
/// One 60 Hz sim frame in milliseconds.
pub const FRAME_MS: f64 = 1000.0 / 60.0;

/// One `ServerTime` (or `HelloAck`) reply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockSample {
    /// `client_frame_echo` of the reply: the client frame at which the request was sent.
    pub client_frame_echo: u32,
    /// The client frame when the reply was received.
    pub client_frame_now: u32,
    /// `server_frame` of the reply.
    pub server_frame: u64,
    /// The exact send time of the request (`client_perf_ms_echo`) and the receive time on the same clock (ms); gives
    /// a millisecond-precise round trip. `None`: the round trip is measured in client frames.
    pub perf_ms: Option<(f64, f64)>,
}

/// The median-of-five offset estimator.
#[derive(Clone, Debug, Default)]
pub struct ClockEstimator {
    offsets: Vec<f64>,
    rtts: Vec<f64>,
    count: u64,
}

fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let mid = v.len() / 2;
    let hi = v.get(mid).copied().unwrap_or(0.0);
    if v.len() % 2 == 1 {
        hi
    } else {
        let lo = v.get(mid.saturating_sub(1)).copied().unwrap_or(hi);
        (lo + hi) / 2.0
    }
}

impl ClockEstimator {
    /// An estimator without samples.
    pub fn new() -> ClockEstimator {
        ClockEstimator::default()
    }

    /// Adds one sample.
    pub fn add_sample(&mut self, s: ClockSample) {
        let rtt_ms = match s.perf_ms {
            Some((sent, received)) => (received - sent).max(0.0),
            None => f64::from(s.client_frame_now.wrapping_sub(s.client_frame_echo)) * FRAME_MS,
        };
        let rtt_frames = rtt_ms / FRAME_MS;
        let offset = s.server_frame as f64 - f64::from(s.client_frame_echo) - rtt_frames / 2.0;
        push(&mut self.offsets, offset);
        push(&mut self.rtts, rtt_ms);
        self.count += 1;
    }

    /// Median offset `server frame - client frame` of the last samples, in frames (0 before any sample).
    pub fn offset(&self) -> f64 {
        if self.offsets.is_empty() {
            0.0
        } else {
            median(&self.offsets)
        }
    }

    /// `offset()` rounded to a whole frame: the `SET_CLOCK` value of the sim.
    pub fn offset_frames(&self) -> i64 {
        self.offset().round() as i64 // BOUNDS: a frame offset is far below 2^53
    }

    /// Median round trip in ms (0 before any sample).
    pub fn rtt_ms(&self) -> f64 {
        if self.rtts.is_empty() {
            0.0
        } else {
            median(&self.rtts)
        }
    }

    /// `true` once a sample arrived.
    pub fn synced(&self) -> bool {
        self.count > 0
    }

    /// Samples received so far.
    pub fn samples(&self) -> u64 {
        self.count
    }

    /// The estimated server frame at the client frame `client_frame` (`N` of the plan).
    pub fn server_frame_at(&self, client_frame: u64) -> f64 {
        client_frame as f64 + self.offset()
    }

    /// Forgets every sample (a new session).
    pub fn reset(&mut self) {
        *self = ClockEstimator::default();
    }
}

fn push(window: &mut Vec<f64>, v: f64) {
    window.push(v);
    if window.len() > CLOCK_WINDOW {
        window.remove(0);
    }
}

/// When the next `ServerTimeReq` is due: every second for the first five seconds, then every ten (Plan/60 §11.2).
pub fn next_request_after(requests_sent: u32) -> std::time::Duration {
    if requests_sent < 5 {
        std::time::Duration::from_secs(1)
    } else {
        std::time::Duration::from_secs(10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scripted sample: the client sent at frame `sent`, the one-way delay is `d_ms` each way, the server stamps
    /// `server_at_send + d` frames.
    fn sample(sent: u32, true_offset: f64, d_ms: f64, extra_back_ms: f64) -> ClockSample {
        let d_frames = d_ms / FRAME_MS;
        // the server answers when the request arrives: its frame is `sent + offset + d`
        let server_frame = (f64::from(sent) + true_offset + d_frames).round() as u64;
        let rtt_ms = 2.0 * d_ms + extra_back_ms;
        ClockSample {
            client_frame_echo: sent,
            client_frame_now: sent + (rtt_ms / FRAME_MS).round() as u32,
            server_frame,
            perf_ms: Some((
                1000.0 * f64::from(sent) / 60.0,
                1000.0 * f64::from(sent) / 60.0 + rtt_ms,
            )),
        }
    }

    #[test]
    fn five_scripted_echoes_give_the_true_frame_within_one() {
        let true_offset = 1234.0;
        let mut c = ClockEstimator::new();
        assert!(!c.synced());
        assert_eq!(c.offset_frames(), 0);
        for (i, d) in [40.0, 60.0, 50.0, 45.0, 55.0].into_iter().enumerate() {
            c.add_sample(sample(60 * (i as u32 + 1), true_offset, d, 0.0));
        }
        assert_eq!(c.samples(), 5);
        let client_now = 400u64;
        let estimate = c.server_frame_at(client_now);
        let truth = client_now as f64 + true_offset;
        assert!((estimate - truth).abs() <= 1.0, "{estimate} vs {truth}");
        assert!((c.rtt_ms() - 100.0).abs() <= 20.0, "{}", c.rtt_ms());
    }

    #[test]
    fn one_delayed_reply_does_not_move_the_median() {
        let true_offset = -50.0;
        let mut c = ClockEstimator::new();
        for i in 0..4 {
            c.add_sample(sample(60 * (i + 1), true_offset, 50.0, 0.0));
        }
        // a reply that spent 400 ms in the queue on its way back
        c.add_sample(sample(300, true_offset, 50.0, 400.0));
        assert!((c.offset() - true_offset).abs() <= 1.0, "{}", c.offset());
        // the window slides: after five more good samples the bad one is gone
        for i in 0..5 {
            c.add_sample(sample(400 + 60 * i, true_offset, 50.0, 0.0));
        }
        assert_eq!(c.samples(), 10);
        assert!((c.offset() - true_offset).abs() <= 1.0);
    }

    #[test]
    fn without_a_perf_echo_the_round_trip_is_measured_in_frames() {
        let mut c = ClockEstimator::new();
        c.add_sample(ClockSample {
            client_frame_echo: 100,
            client_frame_now: 106,
            server_frame: 1_000,
            perf_ms: None,
        });
        // rtt = 6 frames: offset = 1000 - 100 - 3
        assert!((c.offset() - 897.0).abs() < 1e-9);
        c.reset();
        assert!(!c.synced());
    }

    #[test]
    fn the_request_cadence_is_one_second_then_ten() {
        assert_eq!(next_request_after(0), std::time::Duration::from_secs(1));
        assert_eq!(next_request_after(4), std::time::Duration::from_secs(1));
        assert_eq!(next_request_after(5), std::time::Duration::from_secs(10));
    }
}
