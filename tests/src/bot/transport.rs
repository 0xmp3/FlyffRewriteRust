//! The bot's transport (Plan/60 §11.1, §11.3): the WebSocket as a pair of channels with optional latency injection,
//! and small async wrappers around the blocking HTTP client of [`crate::http`].
//!
//! `LatencySpec{base_ms, jitter_ms, seed}` delays each frame per direction by `base ± jitter` (uniform, seeded) while
//! preserving order: the release time is `max(previous release, arrival + sample)`, which keeps every delay inside
//! `[base - jitter, base + jitter]` (the previous release is at most `previous arrival + previous sample`).

use crate::http;
use anyhow::{Context, Result};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

/// Latency injection of one bot (RealTime pace only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LatencySpec {
    /// Mean one-way delay in ms.
    pub base_ms: u32,
    /// Uniform jitter around it in ms.
    pub jitter_ms: u32,
    /// Seed of the delay samples.
    pub seed: u64,
}

/// SplitMix64: a tiny seeded generator (the delay samples must be reproducible, not strong).
#[derive(Clone, Debug)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The delay queue of one direction: order-preserving, seeded.
#[derive(Clone, Debug)]
pub struct DelayQueue {
    spec: LatencySpec,
    rng: SplitMix64,
    last_release_ns: u64,
}

impl DelayQueue {
    /// A queue for direction `dir` (0 = upstream, 1 = downstream): the directions use independent streams.
    pub fn new(spec: LatencySpec, dir: u64) -> DelayQueue {
        DelayQueue {
            spec,
            rng: SplitMix64(spec.seed ^ dir.wrapping_mul(0xD6E8_FEB8_6659_FD93)),
            last_release_ns: 0,
        }
    }

    /// One delay sample in nanoseconds: uniform in `[base - jitter, base + jitter]`, never negative.
    pub fn sample_ns(&mut self) -> u64 {
        let base = f64::from(self.spec.base_ms);
        let jitter = f64::from(self.spec.jitter_ms);
        let ms = (base + (self.rng.unit() * 2.0 - 1.0) * jitter).max(0.0);
        (ms * 1e6) as u64 // BOUNDS: a delay of hours is far below 2^63 ns
    }

    /// The release time (ns on the caller's clock) of a frame that arrived at `now_ns`.
    pub fn release_at(&mut self, now_ns: u64) -> u64 {
        let release = self
            .last_release_ns
            .max(now_ns.saturating_add(self.sample_ns()));
        self.last_release_ns = release;
        release
    }
}

/// What the reader task delivers.
#[derive(Debug)]
pub enum Inbound {
    /// One binary WebSocket message (a `ServerBatch`), with its receive time at the socket.
    Frame {
        /// The bytes.
        raw: Vec<u8>,
        /// When the socket received it (before any injected delay).
        received: Instant,
    },
    /// The connection ended; the close code when a close frame came.
    Closed(Option<u16>),
}

/// A connected socket as channels (two tasks). Dropping it closes the socket without a close frame.
pub struct Link {
    rx: mpsc::UnboundedReceiver<Inbound>,
    tx: mpsc::UnboundedSender<Vec<u8>>,
    tasks: Vec<JoinHandle<()>>,
    /// Frames sent / received and their bytes (at the bot's side of the injected delay).
    pub stats: LinkStats,
}

/// Counters of one link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkStats {
    /// Messages sent.
    pub sent: u64,
    /// Bytes sent.
    pub sent_bytes: u64,
    /// Messages delivered to the bot.
    pub received: u64,
    /// Bytes delivered to the bot.
    pub received_bytes: u64,
}

fn since(t0: Instant, t: Instant) -> u64 {
    u64::try_from(t.saturating_duration_since(t0).as_nanos()).unwrap_or(u64::MAX)
}

impl Link {
    /// Connects to `url` (`ws://host:port/ws`).
    pub async fn connect(url: &str, latency: Option<LatencySpec>) -> Result<Link> {
        let (ws, _resp) = tokio_tungstenite::connect_async(url)
            .await
            .with_context(|| format!("connect {url}"))?;
        let (mut sink, mut stream) = ws.split();
        let (in_tx, in_rx) = mpsc::unbounded_channel::<Inbound>();
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let t0 = Instant::now();
        // downstream: socket -> (reader stamps the arrival) -> (deliverer sleeps until the release) -> the bot
        let (stage_tx, mut stage_rx) = mpsc::unbounded_channel::<(Instant, Inbound)>();
        let reader = tokio::spawn(async move {
            loop {
                let item = match stream.next().await {
                    Some(Ok(Message::Binary(b))) => Inbound::Frame {
                        raw: b.to_vec(),
                        received: Instant::now(),
                    },
                    Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => continue,
                    Some(Ok(Message::Text(_))) => continue,
                    Some(Ok(Message::Close(f))) => Inbound::Closed(f.map(|f| u16::from(f.code))),
                    Some(Err(_)) | None => Inbound::Closed(None),
                };
                let last = matches!(item, Inbound::Closed(_));
                if stage_tx.send((Instant::now(), item)).is_err() || last {
                    break;
                }
            }
        });
        let mut down = latency.map(|l| DelayQueue::new(l, 1));
        let deliverer = tokio::spawn(async move {
            while let Some((arrived, item)) = stage_rx.recv().await {
                if let Some(q) = down.as_mut() {
                    let release = q.release_at(since(t0, arrived));
                    tokio::time::sleep_until((t0 + Duration::from_nanos(release)).into()).await;
                }
                if in_tx.send(item).is_err() {
                    break;
                }
            }
        });
        // upstream: the bot -> (writer sleeps until the release) -> socket
        let mut up = latency.map(|l| DelayQueue::new(l, 0));
        let writer = tokio::spawn(async move {
            while let Some(bytes) = out_rx.recv().await {
                if let Some(q) = up.as_mut() {
                    let release = q.release_at(since(t0, Instant::now()));
                    tokio::time::sleep_until((t0 + Duration::from_nanos(release)).into()).await;
                }
                if sink
                    .send(Message::Binary(Bytes::from(bytes)))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            let _ = sink.close().await;
        });
        Ok(Link {
            rx: in_rx,
            tx: out_tx,
            tasks: vec![reader, deliverer, writer],
            stats: LinkStats::default(),
        })
    }

    /// Queues one encoded `ClientEnvelope`; `false` when the socket is gone.
    pub fn send(&mut self, bytes: Vec<u8>) -> bool {
        self.stats.sent += 1;
        self.stats.sent_bytes += bytes.len() as u64;
        self.tx.send(bytes).is_ok()
    }

    /// The next inbound item when one is ready.
    pub fn try_recv(&mut self) -> Option<Inbound> {
        let item = self.rx.try_recv().ok()?;
        self.note(&item);
        Some(item)
    }

    /// Waits for the next inbound item (`None`: every task ended).
    pub async fn recv(&mut self) -> Option<Inbound> {
        let item = self.rx.recv().await?;
        self.note(&item);
        Some(item)
    }

    fn note(&mut self, item: &Inbound) {
        if let Inbound::Frame { raw, .. } = item {
            self.stats.received += 1;
            self.stats.received_bytes += raw.len() as u64;
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

// ---- HTTP -------------------------------------------------------------------------------------------------

/// `GET path` on the blocking client, off the async workers.
pub async fn http_get(addr: SocketAddr, path: &str) -> Result<http::Response> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        http::get_with(addr, &path, &[("Accept-Encoding", "identity")])
    })
    .await
    .context("http task")?
}

/// `POST path` with a JSON body and extra headers, off the async workers.
pub async fn http_post_json(
    addr: SocketAddr,
    path: &str,
    body: &str,
    extra: &[(&str, &str)],
) -> Result<http::Response> {
    let path = path.to_owned();
    let body = body.to_owned();
    let extra: Vec<(String, String)> = extra
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    tokio::task::spawn_blocking(move || {
        let refs: Vec<(&str, &str)> = extra
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        http::post_json_with(addr, &path, &body, &refs)
    })
    .await
    .context("http task")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_stay_within_base_plus_minus_jitter_and_keep_the_order() {
        let spec = LatencySpec {
            base_ms: 200,
            jitter_ms: 50,
            seed: 7,
        };
        let mut q = DelayQueue::new(spec, 0);
        let mut rng = SplitMix64(99);
        let mut now = 0u64;
        let mut last = 0u64;
        let (lo, hi) = (150_000_000u64, 250_000_000u64);
        let mut seen_low = u64::MAX;
        let mut seen_high = 0u64;
        for _ in 0..10_000 {
            // frames arrive 0..40 ms apart (bursts and gaps)
            now += (rng.unit() * 40e6) as u64;
            let release = q.release_at(now);
            assert!(release >= last, "order is preserved");
            last = release;
            let delay = release - now;
            assert!((lo..=hi).contains(&delay), "delay {delay} ns out of range");
            seen_low = seen_low.min(delay);
            seen_high = seen_high.max(delay);
        }
        // the whole band is used
        assert!(seen_low < 160_000_000, "{seen_low}");
        assert!(seen_high > 240_000_000, "{seen_high}");
    }

    #[test]
    fn the_same_seed_gives_the_same_delays_and_directions_differ() {
        let spec = LatencySpec {
            base_ms: 100,
            jitter_ms: 30,
            seed: 1,
        };
        let a: Vec<u64> = {
            let mut q = DelayQueue::new(spec, 0);
            (0..20).map(|i| q.release_at(i * 1_000_000_000)).collect()
        };
        let b: Vec<u64> = {
            let mut q = DelayQueue::new(spec, 0);
            (0..20).map(|i| q.release_at(i * 1_000_000_000)).collect()
        };
        let c: Vec<u64> = {
            let mut q = DelayQueue::new(spec, 1);
            (0..20).map(|i| q.release_at(i * 1_000_000_000)).collect()
        };
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn zero_jitter_is_a_constant_delay() {
        let mut q = DelayQueue::new(
            LatencySpec {
                base_ms: 80,
                jitter_ms: 0,
                seed: 3,
            },
            0,
        );
        for i in 0..10u64 {
            let now = i * 5_000_000;
            assert_eq!(q.release_at(now) - now, 80_000_000);
        }
    }
}
