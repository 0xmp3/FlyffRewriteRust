//! The cost of many protocol bots (playerbots investigation, `Documents/Flyff/notes/playerbots.md`): one real-time v6 server in this
//! process, `FLYFF_LOAD_BOTS` bots (default 50) that grind low monsters spread over the fields of Flaris. It measures the game thread's
//! tick time (the server's cost) and the process's CPU and memory (server + bots). Not a rule test: `#[ignore]`, run it by hand:
//!
//! ```text
//! FLYFF_LOAD_BOTS=100 cargo test --profile fasttest -p flyff-e2e --test bot_load -- --ignored --nocapture
//! ```
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing,
    clippy::cast_precision_loss
)]

use anyhow::{Context, Result};
use flyff_common::rt::TickPhase;
use flyff_e2e::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_e2e::bot::{Bot, ChatKind};
use flyff_e2e::rig::Rig;
use flyff_server::runtime::TickDriverKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Low monsters of Flaris; each bot is sent to one of their spawns.
const MONSTERS: &[&str] = &[
    "Aibatt",
    "Mushpang",
    "Burudeng",
    "Pukepuke",
    "Fefern",
    "Lawolf",
    "Peakyturtle",
    "Doridoma",
    "Nyangnyang",
    "Bang",
];

#[derive(Default)]
struct Counts {
    in_world: AtomicU64,
    kills: AtomicU64,
    swings: AtomicU64,
    errors: AtomicU64,
    /// Movers in the bots' sims and how many of them moved, summed at the end.
    movers: AtomicU64,
    moving: AtomicU64,
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// CPU seconds and working set (MB) of this process, read through PowerShell (no extra crate for a test run by hand).
fn process_usage() -> (f64, f64) {
    let pid = std::process::id();
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("$p = Get-Process -Id {pid}; \"$($p.TotalProcessorTime.TotalSeconds) $($p.WorkingSet64)\""),
        ])
        .output();
    let Ok(out) = out else {
        return (f64::NAN, f64::NAN);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut it = text.split_whitespace();
    let cpu = it
        .next()
        .and_then(|v| v.replace(',', ".").parse().ok())
        .unwrap_or(f64::NAN);
    let ws: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(f64::NAN);
    (cpu, ws / 1_048_576.0)
}

async fn grind(
    rig: Arc<Rig>,
    i: usize,
    spot: (u64, f64, f64),
    stop: Arc<AtomicBool>,
    n: Arc<Counts>,
) -> Result<()> {
    let mut b: Bot = rig.bot(i).await.context("login")?;
    n.in_world.fetch_add(1, Ordering::Relaxed);
    for line in ["level Mercenary 20", "undying"] {
        b.chat(ChatKind::Say, &format!("/{line}")).await?;
        b.run_frames(20).await?;
    }
    let (w, x, z) = spot;
    b.expect_teleport();
    b.chat(ChatKind::Say, &format!("/teleport {w} {x:.0} {z:.0}"))
        .await?;
    b.wait_until(Duration::from_secs(60), |b| b.world_ready())
        .await?;
    let mut idle = 0;
    let stand = std::env::var_os("FLYFF_LOAD_IDLE").is_some();
    while !stop.load(Ordering::Relaxed) {
        if stand {
            b.run_frames(60).await?;
            continue;
        }
        let target = monsters_in_view(&b)
            .into_iter()
            .find(|m| m.dist < 30.0 && !m.flying && m.killable);
        let Some(m) = target else {
            idle += 1;
            if idle % 20 == 0 {
                // the field is empty (others took it): back to the spot
                b.expect_teleport();
                b.chat(ChatKind::Say, &format!("/teleport {w} {x:.0} {z:.0}"))
                    .await?;
            }
            b.run_frames(30).await?;
            continue;
        };
        idle = 0;
        let mut opts = AttackOpts::melee();
        opts.within = Duration::from_secs(40);
        let out = b.attack_until_dead(m.id, m.pos, opts).await?;
        n.swings.fetch_add(u64::from(out.swings), Ordering::Relaxed);
        if out.killed {
            n.kills.fetch_add(1, Ordering::Relaxed);
        }
        b.run_frames(20).await?;
    }
    n.movers
        .fetch_add(b.world().sim.movers().len() as u64, Ordering::Relaxed);
    n.moving
        .fetch_add(b.world().moving_npc_count(), Ordering::Relaxed);
    Ok(())
}

#[test]
#[ignore = "a load measurement, run by hand"]
fn bot_load() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(run()).unwrap();
    rt.shutdown_background();
}

async fn run() -> Result<()> {
    let bots = env_u64("FLYFF_LOAD_BOTS", 50) as usize;
    let measure_s = env_u64("FLYFF_LOAD_SECONDS", 60);
    let t = Instant::now();
    let mark = |what: &str| println!("{:7.1}s  {what}", t.elapsed().as_secs_f64());
    let (cpu0, mem0) = process_usage();
    let mut rig = Rig::v6_with(bots, bots, |o| {
        o.tick_driver = TickDriverKind::RealTime;
        // every bot is made a GM (level, teleport): more admin changes than the shipped 30 a second
        o.config_overrides.push((
            "admin.mutations_per_s".to_owned(),
            toml::Value::Integer(10_000),
        ));
    })
    .await?;
    rig.lean = std::env::var_os("FLYFF_LOAD_LEAN").is_some();
    let rig = Arc::new(rig);
    let (cpu1, mem1) = process_usage();
    mark(&format!(
        "server up, {bots} accounts: process {mem1:.0} MB (was {mem0:.0}), {:.1} CPU s",
        cpu1 - cpu0
    ));

    let mut spots = Vec::new();
    for m in MONSTERS {
        if let Ok(hits) = rig.find_all(m).await {
            spots.extend(hits.into_iter().map(|(_, w, x, z)| (w, x, z)));
        }
    }
    anyhow::ensure!(!spots.is_empty(), "no monster of the list is alive");
    mark(&format!("{} monster spawns to spread over", spots.len()));

    let stop = Arc::new(AtomicBool::new(false));
    let n = Arc::new(Counts::default());
    let mut tasks = Vec::new();
    for i in 0..bots {
        // spread: every bot on its own spawn while there are enough; `FLYFF_LOAD_CROWD=N`: all on N spawns (the user's world of
        // 2026-12-07: 100 bots of level 60 on one ground, the O(n²) case)
        let spread = std::env::var("FLYFF_LOAD_CROWD")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .map_or(spots.len(), |n| n.clamp(1, spots.len()));
        let spot = spots[(i * spread / bots.max(1)) % spread];
        let (rig, stop, n) = (Arc::clone(&rig), Arc::clone(&stop), Arc::clone(&n));
        tasks.push(tokio::spawn(async move {
            if let Err(e) = grind(rig, i, spot, stop, Arc::clone(&n)).await {
                n.errors.fetch_add(1, Ordering::Relaxed);
                println!("bot {i}: {e:#}");
            }
        }));
        // a login every 50 ms: hundreds of `BotShared` loads at once only measure the login
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let deadline = Instant::now() + Duration::from_secs(120);
    while n.in_world.load(Ordering::Relaxed) + n.errors.load(Ordering::Relaxed) < bots as u64
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    mark(&format!(
        "{} bots in the world, {} failed",
        n.in_world.load(Ordering::Relaxed),
        n.errors.load(Ordering::Relaxed)
    ));
    tokio::time::sleep(Duration::from_secs(20)).await; // warm up: levels, teleports, first fights
    mark("warmed up, measuring");

    let tel = rig.server.telemetry();
    let phases = |p: TickPhase| -> (u64, u64) {
        let c = &tel.phase_ns[p as usize];
        (
            c.sum.load(Ordering::Relaxed),
            c.count.load(Ordering::Relaxed),
        )
    };
    let all = [
        TickPhase::Input,
        TickPhase::Worlds,
        TickPhase::Timers,
        TickPhase::Flush,
        TickPhase::Post,
    ];
    let p0: Vec<_> = all.iter().map(|p| phases(*p)).collect();
    let tick0 = tel.tick.load(Ordering::Relaxed);
    let (k0, s0) = (
        n.kills.load(Ordering::Relaxed),
        n.swings.load(Ordering::Relaxed),
    );
    let (cpu_a, _) = process_usage();
    let cost0 = flyff_e2e::bot::cost::totals();
    let wall = Instant::now();
    let mut p99_max = 0u64;
    while wall.elapsed() < Duration::from_secs(measure_s) {
        tokio::time::sleep(Duration::from_secs(1)).await;
        p99_max = p99_max.max(tel.tick_p99_ns.load(Ordering::Relaxed));
    }
    let secs = wall.elapsed().as_secs_f64();
    let (cpu_b, mem_b) = process_usage();
    let cost1 = flyff_e2e::bot::cost::totals();
    let ticks = tel.tick.load(Ordering::Relaxed) - tick0;
    let p1: Vec<_> = all.iter().map(|p| phases(*p)).collect();
    let busy_ns: u64 = p0.iter().zip(&p1).map(|(a, b)| b.0 - a.0).sum();
    println!("---- {bots} bots, {secs:.0} s ----");
    println!("ticks: {ticks} ({:.1}/s of 15)", ticks as f64 / secs);
    println!(
        "game thread busy: {:.1} % of one core, {:.2} ms per tick, p50 {:.2} ms, p99 {:.2} ms (max seen {:.2})",
        busy_ns as f64 / (secs * 1e7),
        busy_ns as f64 / ticks.max(1) as f64 / 1e6,
        tel.tick_p50_ns.load(Ordering::Relaxed) as f64 / 1e6,
        tel.tick_p99_ns.load(Ordering::Relaxed) as f64 / 1e6,
        p99_max as f64 / 1e6
    );
    for (i, p) in all.iter().enumerate() {
        let d = p1[i].0 - p0[i].0;
        println!(
            "  {p:?}: {:.3} ms per tick",
            d as f64 / ticks.max(1) as f64 / 1e6
        );
    }
    println!(
        "process (server + bots): {:.2} cores, {mem_b:.0} MB",
        (cpu_b - cpu_a) / secs
    );
    for (i, part) in [
        "step (60 Hz sim)",
        "ingest (decode, apply)",
        "terrain chunks",
        "  of step: the sim itself",
    ]
    .iter()
    .enumerate()
    {
        println!(
            "  bots' {part}: {:.2} cores",
            (cost1[i] - cost0[i]) as f64 / 1e9 / secs
        );
    }
    println!(
        "bots: {} kills, {} swings in {secs:.0} s",
        n.kills.load(Ordering::Relaxed) - k0,
        n.swings.load(Ordering::Relaxed) - s0
    );

    stop.store(true, Ordering::Relaxed);
    for t in tasks {
        let _ = tokio::time::timeout(Duration::from_secs(60), t).await;
    }
    println!(
        "per bot at the end: {:.1} movers in its sim, {:.1} of them moving",
        n.movers.load(Ordering::Relaxed) as f64 / bots as f64,
        n.moving.load(Ordering::Relaxed) as f64 / bots as f64
    );
    Ok(())
}
