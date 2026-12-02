//! The movement-quality KPIs of Plan/60 §11.5 (D9 correction-rate KPI): `KpiCollector` per bot, `KpiReport` per run
//! (JSON and markdown).
//!
//! | # | metric | threshold |
//! |---|---|---|
//! | K1 | NPC re-base rate: keyframes whose error `|key.pos - hist(F)|` exceeds 0.5 units, per moving-NPC minute | <= 1 |
//! | K2 | keyframe error p50/p99 over all keyframes | p99 < 0.25 m with 200 +- 50 ms latency |
//! | K3 | peer divergence: observer's extrapolated position of a walker minus the walker's own, every 500 ms | <= 0.25 m / 1.0 m with latency |
//! | K4 | self corrections (`SetPos` / forced state of the own mover) per player minute | 0 while walking |
//! | K6 | keyframe-free agreement: an intent's start position against the bot's own simulation of that NPC | <= 0.05 m |
//! | K7 | input -> observer latency (ms) | reported |
//! | K8 | downstream bytes per second | warn > 40 KB/s |
//!
//! K5 (server counters from `/metrics`) is WP-TEST-14's.

use serde_json::{Value, json};

/// The re-base threshold of the keyframe rule (Plan/18 §5.8 rule 3, `KEYFRAME_SNAP_DIST`).
pub const REBASE_DIST: f32 = 0.5;
/// K3 is sampled every 500 ms = 30 sim frames.
pub const PEER_SAMPLE_FRAMES: u64 = 30;
/// One 60 Hz frame in seconds.
const FRAME_S: f64 = 1.0 / 60.0;

/// A seeded-free sampler: `due(frame)` is true once per `every` frames.
#[derive(Clone, Copy, Debug)]
pub struct PeerSampler {
    every: u64,
    next: Option<u64>,
}

impl PeerSampler {
    /// The K3 cadence (every 500 ms).
    pub fn k3() -> PeerSampler {
        PeerSampler::every(PEER_SAMPLE_FRAMES)
    }

    /// A sampler firing every `frames` frames.
    pub fn every(frames: u64) -> PeerSampler {
        PeerSampler {
            every: frames.max(1),
            next: None,
        }
    }

    /// `true` when a sample is due at `frame` (the first call arms it and samples at once).
    pub fn due(&mut self, frame: u64) -> bool {
        match self.next {
            Some(n) if frame < n => false,
            _ => {
                self.next = Some(frame + self.every);
                true
            }
        }
    }
}

/// One self correction (K4).
#[derive(Clone, Debug, PartialEq)]
pub struct SelfCorrection {
    /// Local sim frame.
    pub frame: u64,
    /// What it was (`SetPos`, `MoverStateNtf`).
    pub kind: &'static str,
}

/// The raw observations of one bot.
#[derive(Clone, Debug, Default)]
pub struct KpiCollector {
    /// K2: errors of the keyframes that found their frame in the history, in units.
    pub keyframe_errors: Vec<f32>,
    /// Keyframes received (with or without history).
    pub keyframes: u64,
    /// Keyframes stamped after the bot's own frame (the sim holds them until their frame; no history yet).
    pub keyframes_future: u64,
    /// K1: keyframes that forced a re-base (error above 0.5 or the frame not in the history).
    pub rebases: u64,
    /// Frames summed over moving NPCs in view (K1 denominator).
    pub npc_moving_frames: u64,
    /// K3: divergence samples in meters.
    pub peer_errors: Vec<f32>,
    /// K4: the corrections of the own mover.
    pub self_corrections: Vec<SelfCorrection>,
    /// Frames the own mover was in the world (K4 denominator).
    pub player_frames: u64,
    /// K6: start-position errors of NPC intents.
    pub intent_errors: Vec<f32>,
    /// K7: send-to-relay latencies in ms.
    pub relay_latency_ms: Vec<f64>,
    /// K8: downstream bytes after the join batch and the seconds they took.
    pub bytes_down: u64,
    /// Seconds of steady state behind `bytes_down`.
    pub bytes_secs: f64,
    /// The age of the player relays when they arrived: `ServerBatch.server_frame - MoverStateNtf.server_frame`
    /// in frames (an extra metric: a healthy loopback relay is a few frames old, a relay stamped with a wrong clock
    /// offset is ~37 frames old).
    pub relay_age_frames: Vec<i64>,
}

impl KpiCollector {
    /// An empty collector.
    pub fn new() -> KpiCollector {
        KpiCollector::default()
    }

    /// A keyframe arrived: `error` is `|key.pos - hist(F)|` or `None` when `F` is not in the history.
    pub fn keyframe(&mut self, error: Option<f32>) {
        self.keyframes += 1;
        match error {
            Some(e) => {
                self.keyframe_errors.push(e);
                if e > REBASE_DIST {
                    self.rebases += 1;
                }
            }
            None => self.rebases += 1,
        }
    }

    /// An NPC intent arrived: `error` is its start position against the bot's own history (K6).
    pub fn intent(&mut self, error: Option<f32>) {
        if let Some(e) = error {
            self.intent_errors.push(e);
        }
    }

    /// `n` moving NPCs were in view during one frame.
    pub fn moving_npcs(&mut self, n: u64) {
        self.npc_moving_frames += n;
    }

    /// One K3 sample.
    pub fn peer(&mut self, error_m: f32) {
        self.peer_errors.push(error_m);
    }

    /// A correction of the own mover (K4).
    pub fn self_correction(&mut self, kind: &'static str, frame: u64) {
        self.self_corrections.push(SelfCorrection { frame, kind });
    }

    /// One frame with the own mover in the world.
    pub fn player_frame(&mut self) {
        self.player_frames += 1;
    }

    /// A relay latency (K7).
    pub fn relay_latency(&mut self, ms: f64) {
        self.relay_latency_ms.push(ms);
    }

    /// Adds the observations of `other` (the run aggregate).
    pub fn merge(&mut self, other: &KpiCollector) {
        self.keyframe_errors
            .extend_from_slice(&other.keyframe_errors);
        self.keyframes += other.keyframes;
        self.rebases += other.rebases;
        self.npc_moving_frames += other.npc_moving_frames;
        self.peer_errors.extend_from_slice(&other.peer_errors);
        self.self_corrections
            .extend_from_slice(&other.self_corrections);
        self.player_frames += other.player_frames;
        self.intent_errors.extend_from_slice(&other.intent_errors);
        self.relay_latency_ms
            .extend_from_slice(&other.relay_latency_ms);
        self.bytes_down += other.bytes_down;
        self.bytes_secs += other.bytes_secs;
        self.relay_age_frames
            .extend_from_slice(&other.relay_age_frames);
    }

    /// The summary of everything observed.
    pub fn report(&self) -> KpiReport {
        let npc_minutes = self.npc_moving_frames as f64 * FRAME_S / 60.0;
        let player_minutes = self.player_frames as f64 * FRAME_S / 60.0;
        let sorted = |v: &[f32]| -> Vec<f32> {
            let mut s = v.to_vec();
            s.sort_by(f32::total_cmp);
            s
        };
        let k2 = sorted(&self.keyframe_errors);
        let k3 = sorted(&self.peer_errors);
        let k6 = sorted(&self.intent_errors);
        let mut k7 = self.relay_latency_ms.clone();
        k7.sort_by(f64::total_cmp);
        KpiReport {
            keyframes: self.keyframes,
            k1_rebases: self.rebases,
            k1_npc_minutes: npc_minutes,
            k1_per_npc_minute: (npc_minutes > 0.0).then(|| self.rebases as f64 / npc_minutes),
            k2_p50: percentile(&k2, 0.50),
            k2_p99: percentile(&k2, 0.99),
            k3_samples: k3.len() as u64,
            k3_p50: percentile(&k3, 0.50),
            k3_max: k3.last().copied(),
            k4_count: self.self_corrections.len() as u64,
            k4_per_player_minute: (player_minutes > 0.0)
                .then(|| self.self_corrections.len() as f64 / player_minutes),
            k6_samples: k6.len() as u64,
            k6_max: k6.last().copied(),
            k7_p50_ms: percentile_f64(&k7, 0.50),
            k7_p99_ms: percentile_f64(&k7, 0.99),
            k8_bytes_per_s: (self.bytes_secs > 0.0)
                .then(|| self.bytes_down as f64 / self.bytes_secs),
        }
    }
}

/// Nearest-rank percentile of a sorted slice.
fn percentile(sorted: &[f32], p: f64) -> Option<f32> {
    if sorted.is_empty() {
        return None;
    }
    let rank = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted.get(rank - 1).copied()
}

fn percentile_f64(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted.get(rank - 1).copied()
}

/// The numbers of §11.5 (`None` = nothing observed).
#[derive(Clone, Debug, PartialEq)]
pub struct KpiReport {
    /// Keyframes received.
    pub keyframes: u64,
    /// K1: re-bases.
    pub k1_rebases: u64,
    /// K1: moving-NPC minutes observed.
    pub k1_npc_minutes: f64,
    /// K1: re-bases per NPC minute.
    pub k1_per_npc_minute: Option<f64>,
    /// K2: median keyframe error (units).
    pub k2_p50: Option<f32>,
    /// K2: 99th percentile.
    pub k2_p99: Option<f32>,
    /// K3: samples.
    pub k3_samples: u64,
    /// K3: median.
    pub k3_p50: Option<f32>,
    /// K3: worst divergence.
    pub k3_max: Option<f32>,
    /// K4: self corrections.
    pub k4_count: u64,
    /// K4: per player minute.
    pub k4_per_player_minute: Option<f64>,
    /// K6: samples.
    pub k6_samples: u64,
    /// K6: worst start-position error.
    pub k6_max: Option<f32>,
    /// K7: median latency.
    pub k7_p50_ms: Option<f64>,
    /// K7: 99th percentile.
    pub k7_p99_ms: Option<f64>,
    /// K8: downstream bytes per second.
    pub k8_bytes_per_s: Option<f64>,
}

impl KpiReport {
    /// JSON (`null` = not observed).
    pub fn to_json(&self) -> Value {
        json!({
            "keyframes": self.keyframes,
            "k1": { "rebases": self.k1_rebases, "npc_minutes": self.k1_npc_minutes, "per_npc_minute": self.k1_per_npc_minute },
            "k2": { "p50": self.k2_p50, "p99": self.k2_p99 },
            "k3": { "samples": self.k3_samples, "p50": self.k3_p50, "max": self.k3_max },
            "k4": { "count": self.k4_count, "per_player_minute": self.k4_per_player_minute },
            "k6": { "samples": self.k6_samples, "max": self.k6_max },
            "k7": { "p50_ms": self.k7_p50_ms, "p99_ms": self.k7_p99_ms },
            "k8": { "bytes_per_s": self.k8_bytes_per_s },
        })
    }

    /// A markdown table.
    pub fn to_markdown(&self) -> String {
        fn f<T: std::fmt::Display>(v: Option<T>, unit: &str) -> String {
            v.map_or_else(|| "n/a".to_owned(), |x| format!("{x:.3}{unit}"))
        }
        let mut s = String::from("| KPI | value | threshold |\n|---|---|---|\n");
        s += &format!(
            "| K1 re-base rate | {} re-bases / {:.2} NPC-min = {} | <= 1 per NPC-minute |\n",
            self.k1_rebases,
            self.k1_npc_minutes,
            f(self.k1_per_npc_minute, "")
        );
        s += &format!(
            "| K2 keyframe error | p50 {} p99 {} ({} keyframes) | p99 < 0.25 m with latency |\n",
            f(self.k2_p50, " m"),
            f(self.k2_p99, " m"),
            self.keyframes
        );
        s += &format!(
            "| K3 peer divergence | p50 {} max {} ({} samples) | <= 0.25 m, <= 1.0 m with latency |\n",
            f(self.k3_p50, " m"),
            f(self.k3_max, " m"),
            self.k3_samples
        );
        s += &format!(
            "| K4 self corrections | {} ({} per player-min) | 0 while walking |\n",
            self.k4_count,
            f(self.k4_per_player_minute, "")
        );
        s += &format!(
            "| K6 keyframe-free agreement | max {} ({} samples) | <= 0.05 m |\n",
            f(self.k6_max, " m"),
            self.k6_samples
        );
        s += &format!(
            "| K7 input to observer | p50 {} p99 {} | reported |\n",
            f(self.k7_p50_ms, " ms"),
            f(self.k7_p99_ms, " ms")
        );
        s += &format!(
            "| K8 downstream | {} B/s | warn > 40 KB/s |\n",
            f(self.k8_bytes_per_s, "")
        );
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_keyframe_errors_give_exact_k1_and_k2() {
        let mut k = KpiCollector::new();
        // 0.3 m and 0.6 m, ten of each, plus one keyframe whose frame left the history
        for _ in 0..10 {
            k.keyframe(Some(0.3));
            k.keyframe(Some(0.6));
        }
        k.keyframe(None);
        // two NPCs moving for one minute each
        k.moving_npcs(2 * 60 * 60);
        let r = k.report();
        assert_eq!(r.keyframes, 21);
        assert_eq!(r.k1_rebases, 11, "ten above 0.5 and the missing history");
        assert!((r.k1_npc_minutes - 2.0).abs() < 1e-9);
        assert!((r.k1_per_npc_minute.unwrap() - 5.5).abs() < 1e-9);
        // 20 recorded errors: ranks 10 and 20 (nearest rank)
        assert_eq!(r.k2_p50, Some(0.3));
        assert_eq!(r.k2_p99, Some(0.6));
    }

    #[test]
    fn no_observation_reports_none_not_zero() {
        let r = KpiCollector::new().report();
        assert_eq!(r.k1_per_npc_minute, None);
        assert_eq!(r.k2_p50, None);
        assert_eq!(r.k3_max, None);
        assert_eq!(r.k4_per_player_minute, None);
        assert_eq!(r.k8_bytes_per_s, None);
        assert!(r.to_markdown().contains("n/a"));
        assert!(r.to_json()["k2"]["p50"].is_null());
    }

    #[test]
    fn k3_is_sampled_every_500_ms() {
        let mut s = PeerSampler::k3();
        let due: Vec<u64> = (100..400).filter(|f| s.due(*f)).collect();
        assert_eq!(due, vec![100, 130, 160, 190, 220, 250, 280, 310, 340, 370]);
        assert!(due.windows(2).all(|w| w[1] - w[0] == 30));
    }

    #[test]
    fn k4_k6_k7_and_the_merge() {
        let mut a = KpiCollector::new();
        a.self_correction("SetPos", 10);
        a.player_frame();
        a.intent(Some(0.01));
        a.intent(Some(0.04));
        a.relay_latency(30.0);
        a.relay_latency(90.0);
        a.bytes_down = 4000;
        a.bytes_secs = 2.0;
        let mut b = KpiCollector::new();
        b.peer(0.1);
        b.peer(0.2);
        b.relay_latency(60.0);
        for _ in 0..3599 {
            b.player_frame();
        }
        a.merge(&b);
        let r = a.report();
        assert_eq!(r.k4_count, 1);
        assert!(
            (r.k4_per_player_minute.unwrap() - 1.0).abs() < 1e-9,
            "3600 frames = one minute"
        );
        assert_eq!(r.k6_max, Some(0.04));
        assert_eq!(r.k3_samples, 2);
        assert_eq!(r.k3_max, Some(0.2));
        assert_eq!(r.k7_p50_ms, Some(60.0));
        assert_eq!(r.k7_p99_ms, Some(90.0));
        assert_eq!(r.k8_bytes_per_s, Some(2000.0));
    }

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let v: Vec<f32> = (1..=100).map(|i| i as f32).collect();
        assert_eq!(percentile(&v, 0.5), Some(50.0));
        assert_eq!(percentile(&v, 0.99), Some(99.0));
        assert_eq!(percentile(&[7.0], 0.99), Some(7.0));
        assert_eq!(percentile(&[], 0.5), None);
    }
}

/// Send times of the movement states of every bot of a run, for K7: the bot notes the position bits of each `PlayerMoveState` it sends under its
/// own object id, an observer that receives a relay of that object with the same position reads the time that passed (same process clock). Relays
/// carry the reported position unchanged (Plan/18 §4.2). The key holds the SENDER: two bots that stand at one position (the spawn point, an
/// obstacle) must not be mistaken for each other, and a relay of a bot of another process (a shard of the load harness) finds nothing and gives no
/// sample instead of one as old as a stranger's last send at that position.
#[derive(Debug, Default)]
pub struct KpiHub {
    sends: std::sync::Mutex<std::collections::HashMap<HubKey, std::time::Instant>>,
}

/// `(object id of the sender, position bits)`.
type HubKey = (u32, [u32; 3]);

impl KpiHub {
    /// An empty hub.
    pub fn new() -> std::sync::Arc<KpiHub> {
        std::sync::Arc::new(KpiHub::default())
    }

    fn lock(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::HashMap<HubKey, std::time::Instant>> {
        self.sends
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The bot with object id `sender` is sending a state at `(x, y, z)` now.
    pub fn note_send(&self, sender: u32, x: f32, y: f32, z: f32) {
        let mut m = self.lock();
        if m.len() > 4096 {
            m.clear();
        }
        m.insert(
            (sender, [x.to_bits(), y.to_bits(), z.to_bits()]),
            std::time::Instant::now(),
        );
    }

    /// The latency in ms of the relay of `sender` at `(x, y, z)`, when this process's bot of that object id sent that position.
    pub fn latency_of(&self, sender: u32, x: f32, y: f32, z: f32) -> Option<f64> {
        let m = self.lock();
        let at = m.get(&(sender, [x.to_bits(), y.to_bits(), z.to_bits()]))?;
        Some(at.elapsed().as_secs_f64() * 1000.0)
    }
}

#[cfg(test)]
mod hub_tests {
    use super::KpiHub;
    use std::time::Duration;

    #[test]
    fn the_hub_matches_a_relay_to_the_send_of_the_same_object_only() {
        let hub = KpiHub::new();
        hub.note_send(7, 1.0, 2.0, 3.0);
        std::thread::sleep(Duration::from_millis(5));
        let ms = hub
            .latency_of(7, 1.0, 2.0, 3.0)
            .expect("the send of object 7");
        assert!((5.0..2000.0).contains(&ms), "{ms}");
        // another object that stands at the same position (the spawn point, an obstacle) or a bot of another process: no sample
        assert_eq!(hub.latency_of(8, 1.0, 2.0, 3.0), None);
        // another position of the same object
        assert_eq!(hub.latency_of(7, 1.0, 2.0, 3.5), None);
        // a newer send of the same position replaces the time
        std::thread::sleep(Duration::from_millis(20));
        hub.note_send(7, 1.0, 2.0, 3.0);
        let fresh = hub.latency_of(7, 1.0, 2.0, 3.0).expect("the newer send");
        assert!(fresh < 20.0, "{fresh}");
    }

    #[test]
    fn the_hub_forgets_everything_beyond_4096_positions() {
        let hub = KpiHub::new();
        for i in 0..5000u32 {
            hub.note_send(1, f32::from(u16::try_from(i).unwrap_or(0)), 0.0, 0.0);
        }
        assert!(
            hub.latency_of(1, 4999.0, 0.0, 0.0).is_some(),
            "the newest survives"
        );
        assert_eq!(
            hub.latency_of(1, 0.0, 0.0, 0.0),
            None,
            "the oldest went with the clear"
        );
    }
}

/// One position of a bot, published for the observers of the run (K3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PosSample {
    /// Wall time of the step.
    pub at: std::time::Instant,
    /// Lockstep: the server ticks completed when the step ran; real time: 0.
    pub tick: u64,
    /// The bot's sim frame after the step.
    pub frame: u64,
    /// The bot's own position.
    pub pos: flyff_sim::num::Vec3,
    /// The own mover is in a move state (walking).
    pub moving: bool,
    /// The own yaw in degrees (a change of heading is a transition for the observers too).
    pub yaw: f32,
    /// The bot's estimate of the server frame at the step (`frame + clock offset`): the observers compare by this
    /// time base, which does not depend on how evenly the walker's own loop was scheduled.
    pub server_frame: f64,
}

/// The positions a walker publishes after every step (a bounded ring), read by the observer that measures the peer
/// divergence K3: in lockstep by tick, in real time interpolated at the observer's wall time.
#[derive(Debug, Default)]
pub struct PosSink {
    samples: std::sync::Mutex<std::collections::VecDeque<PosSample>>,
}

/// Samples kept (one per step: two minutes at 60 Hz).
const SINK_CAP: usize = 7_500;

impl PosSink {
    /// An empty sink.
    pub fn new() -> std::sync::Arc<PosSink> {
        std::sync::Arc::new(PosSink::default())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, std::collections::VecDeque<PosSample>> {
        self.samples
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Publishes one sample.
    pub fn push(&self, s: PosSample) {
        let mut q = self.lock();
        if q.len() >= SINK_CAP {
            q.pop_front();
        }
        q.push_back(s);
    }

    /// The latest sample.
    pub fn latest(&self) -> Option<PosSample> {
        self.lock().back().copied()
    }

    /// The position published by the step that ran with `tick` server ticks completed (the last such step).
    pub fn at_tick(&self, tick: u64) -> Option<flyff_sim::num::Vec3> {
        self.lock()
            .iter()
            .rev()
            .find(|s| s.tick == tick)
            .map(|s| s.pos)
    }

    /// The position the walker had at (its estimate of) server frame `s`, linearly interpolated between the two
    /// samples around it.
    pub fn at_server_frame(&self, s: f64) -> Option<flyff_sim::num::Vec3> {
        let q = self.lock();
        let mut prev: Option<&PosSample> = None;
        for p in q.iter() {
            if p.server_frame >= s {
                return Some(match prev {
                    Some(a) if p.server_frame > a.server_frame => {
                        let k = ((s - a.server_frame) / (p.server_frame - a.server_frame))
                            .clamp(0.0, 1.0) as f32; // BOUNDS: [0, 1]
                        a.pos + (p.pos - a.pos) * k
                    }
                    _ => p.pos,
                });
            }
            prev = Some(p);
        }
        prev.map(|p| p.pos)
    }

    /// The position at wall time `t`, linearly interpolated between the two samples around it.
    pub fn at_time(&self, t: std::time::Instant) -> Option<flyff_sim::num::Vec3> {
        let q = self.lock();
        let mut prev: Option<&PosSample> = None;
        for s in q.iter() {
            if s.at >= t {
                return Some(match prev {
                    Some(p) if s.at > p.at => {
                        let a = (t.saturating_duration_since(p.at).as_secs_f32()
                            / s.at.saturating_duration_since(p.at).as_secs_f32())
                        .clamp(0.0, 1.0);
                        p.pos + (s.pos - p.pos) * a
                    }
                    _ => s.pos,
                });
            }
            prev = Some(s);
        }
        prev.map(|p| p.pos)
    }

    /// `true` when the walker neither started, stopped nor turned (more than 10 degrees) within the last `window`
    /// (wall time) before `t`: K3 is measured on steady walking (or steady standing); the relay delay of a start,
    /// stop or turn (about two ticks plus the round trip, i.e. up to a few meters at running speed under 200 ms of
    /// latency) is not a correction.
    pub fn steady_since(&self, t: std::time::Instant, window: std::time::Duration) -> bool {
        let q = self.lock();
        let from = t.checked_sub(window).unwrap_or(t);
        Self::steady(q.iter().filter(|s| s.at >= from && s.at <= t))
    }

    /// The same for lockstep: no change within the samples of the last `ticks` ticks up to `tick`.
    pub fn steady_ticks(&self, tick: u64, ticks: u64) -> bool {
        let q = self.lock();
        Self::steady(
            q.iter()
                .filter(|s| s.tick + ticks >= tick && s.tick <= tick),
        )
    }

    fn steady<'a>(samples: impl Iterator<Item = &'a PosSample>) -> bool {
        let mut first: Option<&PosSample> = None;
        for s in samples {
            match first {
                None => first = Some(s),
                Some(f) => {
                    let d = ((s.yaw - f.yaw + 540.0) % 360.0 - 180.0).abs();
                    if f.moving != s.moving || (s.moving && d > 10.0) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Samples published so far.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// `true` while nothing was published.
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// A copy of the ring, oldest sample first (the crash drill judges a stored position against the whole track, `scenarios::crash`).
    pub fn samples(&self) -> Vec<PosSample> {
        self.lock().iter().copied().collect()
    }
}

#[cfg(test)]
mod sink_tests {
    use super::*;
    use flyff_sim::num::Vec3;
    use std::time::{Duration, Instant};

    #[test]
    fn lookup_by_tick_and_interpolation_by_time() {
        let sink = PosSink::new();
        let t0 = Instant::now();
        for i in 0..10u64 {
            sink.push(PosSample {
                at: t0 + Duration::from_millis(100 * i),
                tick: i / 2,
                frame: i * 4,
                pos: Vec3::new(i as f32, 0.0, 0.0),
                moving: i >= 6,
                yaw: if i == 8 { 90.0 } else { 0.0 },
                server_frame: 1000.0 + (i * 4) as f64,
            });
        }
        assert_eq!(
            sink.at_tick(3).map(|p| p.x),
            Some(7.0),
            "the last step of tick 3"
        );
        assert_eq!(sink.at_tick(99), None);
        let at = sink.at_server_frame(1010.0).unwrap();
        assert!((at.x - 2.5).abs() < 1e-3, "{at:?}");
        let mid = sink.at_time(t0 + Duration::from_millis(250)).unwrap();
        assert!((mid.x - 2.5).abs() < 1e-3, "{mid:?}");
        assert_eq!(
            sink.at_time(t0 + Duration::from_secs(10)).map(|p| p.x),
            Some(9.0)
        );
        assert_eq!(sink.latest().map(|s| s.frame), Some(36));
        // the walker started at sample 6 (600 ms): a window around it is not steady, before and after it is
        assert!(sink.steady_since(t0 + Duration::from_millis(400), Duration::from_millis(250)));
        assert!(!sink.steady_since(t0 + Duration::from_millis(650), Duration::from_millis(250)));
        // samples 7 and 8 (700 and 800 ms) differ in heading by 90 degrees: a turn within the window of 900 ms
        assert!(!sink.steady_since(t0 + Duration::from_millis(900), Duration::from_millis(250)));
        // after the start (sample 6) and before the turn (sample 8): steady walking
        assert!(sink.steady_since(t0 + Duration::from_millis(750), Duration::from_millis(100)));
        assert!(
            !sink.steady_ticks(3, 1),
            "tick 3 holds samples 6 and 7 (moving) but tick 2 holds 5 (standing)"
        );
        assert!(
            sink.steady_ticks(1, 0) && sink.steady_ticks(3, 0),
            "standing, then walking straight"
        );
        assert!(
            !sink.steady_ticks(4, 0),
            "tick 4 holds the turn of sample 8"
        );
    }
}
