//! Step 2 of the world tools: every binary world file (`.lnd`, `.dyo`) of both data sets parsed and written back
//! must give the original bytes, before any editor writes one (`notes/world-tools.md`, "For step 2"). Skips a
//! data set that is not on this machine. Prints the first differing offset of each failing file.
//! `cargo test --profile fasttest -p flyff-editor --test round_trip -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::{default_profiles, repo_root};
use flyff_formats::lnd::{LandOptions, LayerMode};
use flyff_formats::writer::{write_dyo, write_lnd};
use std::path::{Path, PathBuf};

fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, ext, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case(ext))
        {
            out.push(p);
        }
    }
}

/// Zeroes the bytes after the first NUL of every fixed `char[N]` field of a `.dyo` (mover name, dialog, key;
/// ctrl link and ctrl keys). The Korean editor left the tails of older, longer names there ("세이프\0도우미");
/// the game reads up to the NUL only, and the writer pads with zeros (as ATools does). Returns how many fields had
/// such a tail.
fn zero_string_tails(b: &mut [u8]) -> usize {
    use flyff_formats::objects::{CTRL_VERSION_FULL, CTRL_VERSION_JOBS16, OT_CTRL, OT_MOVER};
    let u32_at = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let mut tails = 0;
    let mut clear = |b: &mut [u8], at: usize, n: usize| {
        let f = &mut b[at..at + n];
        if let Some(z) = f.iter().position(|&c| c == 0)
            && f[z..].iter().any(|&c| c != 0)
        {
            f[z..].fill(0);
            tails += 1;
        }
    };
    let mut at = 0usize;
    while at + 4 <= b.len() {
        let t = u32_at(b, at);
        match t {
            OT_MOVER => {
                clear(b, at + 64, 64);
                clear(b, at + 128, 32);
                clear(b, at + 160, 32);
                at += 64 + 136;
            }
            OT_CTRL => {
                let v = u32_at(b, at + 64);
                let p = at + 68;
                // file offset of image offset o, per on-disk variant
                let (map, len): (Box<dyn Fn(usize) -> usize>, usize) = match v {
                    CTRL_VERSION_FULL => (Box::new(move |o| p + o), 432),
                    CTRL_VERSION_JOBS16 => (Box::new(move |o| p + 88 + (o - 152)), 88 + 280),
                    _ => (Box::new(move |o| p + o - 4), 392),
                };
                clear(b, map(268), 64);
                clear(b, map(332), 64);
                at = p + len;
            }
            0 | 3 | 4 | 7 => at += 64,
            _ => break,
        }
    }
    tails
}

/// `(files, bytes, failures)` of one extension under `world_dir`.
fn round_trip(world_dir: &Path, ext: &str) -> (usize, u64, Vec<String>) {
    let mut list = Vec::new();
    files(world_dir, ext, &mut list);
    list.sort();
    let mut fails = Vec::new();
    let mut bytes = 0u64;
    for p in &list {
        let mut orig = std::fs::read(p).unwrap();
        if ext == "dyo" {
            zero_string_tails(&mut orig);
        }
        bytes += orig.len() as u64;
        let out = match ext {
            "lnd" => flyff_formats::lnd::parse(
                &orig,
                &LandOptions {
                    layers: LayerMode::Load,
                },
            )
            .map_err(|e| format!("parse: {e}"))
            .and_then(|l| write_lnd(&l.value).map_err(|e| format!("write: {e}"))),
            _ => flyff_formats::dyo::parse(&orig)
                .map_err(|e| format!("parse: {e}"))
                .and_then(|d| write_dyo(&d.value).map_err(|e| format!("write: {e}"))),
        };
        match out {
            Err(e) => fails.push(format!("{}: {e}", p.display())),
            Ok(out) if out != orig => {
                let at = out
                    .iter()
                    .zip(&orig)
                    .position(|(a, b)| a != b)
                    .unwrap_or(out.len().min(orig.len()));
                fails.push(format!(
                    "{}: differs at byte {at} (written {} bytes, original {})",
                    p.display(),
                    out.len(),
                    orig.len()
                ));
            }
            Ok(_) => {}
        }
    }
    (list.len(), bytes, fails)
}

#[test]
fn world_files_round_trip() {
    let repo = repo_root(None);
    let mut checked = 0;
    let mut all_fails = Vec::new();
    for p in default_profiles(&repo) {
        let world = p.resource.join("World");
        if !world.is_dir() {
            eprintln!("skipped {}: no {}", p.name, world.display());
            continue;
        }
        for ext in ["dyo", "lnd"] {
            let (n, bytes, fails) = round_trip(&world, ext);
            println!(
                "{} .{ext}: {n} files, {} MB, {} differ",
                p.name,
                bytes / 1_000_000,
                fails.len()
            );
            for f in fails.iter().take(10) {
                println!("  {f}");
            }
            checked += n;
            all_fails.extend(fails);
        }
    }
    if checked == 0 {
        return;
    }
    assert!(
        all_fails.is_empty(),
        "{} files do not round-trip",
        all_fails.len()
    );
}
