//! `ours-sysinfo` through the real server: the admin dashboard's process and disk figures (loopback requests act as
//! the owner, `admin.owner_loopback`, so no sign-in is needed).

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use ours_testbot::{get_json, get_text};
use ours_testkit::{TestServer, TestServerOptions};

/// One gauge of the Prometheus text.
fn gauge(text: &str, name: &str) -> f64 {
    text.lines()
        .find(|l| l.starts_with(name) && !l.starts_with('#'))
        .and_then(|l| l.split_whitespace().last())
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("{name} missing in /metrics"))
}

#[test]
fn process_and_disk_figures_are_reported() {
    // No game data needed: the figures are the process's own.
    let fake = tempfile::tempdir().unwrap();
    std::fs::write(fake.path().join("Masquerade.prj"), b"").unwrap();
    let server = TestServer::start(TestServerOptions {
        resource: Some(fake.path().to_path_buf()),
        load_data: false,
        ..Default::default()
    })
    .unwrap();

    let (status, metrics) = get_text(server.addr(), "/metrics").unwrap();
    assert_eq!(status, 200, "{metrics}");
    let rss = gauge(&metrics, "process_resident_memory_bytes");
    let fds = gauge(&metrics, "process_open_fds");
    let cpu = gauge(&metrics, "process_cpu_seconds_total");
    let (status, backups) = get_json(server.addr(), "/admin/api/backups").unwrap();
    assert_eq!(status, 200, "{backups}");
    let free = backups["free_bytes"].as_u64();
    eprintln!("rss {rss} B, open handles/fds {fds}, cpu {cpu} s, free disk {free:?} B");

    // Upstream's own figures (Linux /proc, statvfs) or ours (Windows): either way, never empty.
    assert!(rss > 1_000_000.0, "resident memory {rss}");
    assert!(fds > 0.0, "open handles {fds}");
    assert!(free.is_some_and(|f| f > 0), "free disk {free:?}");
    assert_eq!(server.shutdown(), 0);
}
