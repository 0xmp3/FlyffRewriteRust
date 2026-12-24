//! `ours-sysinfo`: the process and disk figures of the admin dashboard on Windows.
//!
//! Ours, not upstream's. Upstream reads them from Linux only (`metrics::ProcStats::read` from `/proc/self`,
//! `flyff_db::backup::free_bytes` from `statvfs`), so on Windows the dashboard showed "0 B resident" and no free
//! disk (the user's screenshot, 2026-12-07, old line commit 47c93dc). Here they come from the system:
//! `GetProcessMemoryInfo` (working set), `GetProcessTimes` (user + kernel CPU), `GetProcessHandleCount` and
//! `GetDiskFreeSpaceExW`.
//!
//! On every other system both functions return `None`, so upstream's own figures stay as they are.
//!
//! Hooks (marked `ours:`): `ProcStats::read` in `flyff-server/src/metrics.rs`, and the two `free_bytes` calls of the
//! dashboard (`admin/history.rs`) and the backups page (`admin/api/server/backups.rs`).

// The Windows calls are FFI: each `unsafe` block carries its SAFETY note.
#![cfg_attr(windows, allow(unsafe_code))]

use std::path::Path;

/// The figures of this process.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcessFigures {
    /// Resident memory (the working set), bytes.
    pub rss_bytes: u64,
    /// CPU time, user + kernel, seconds.
    pub cpu_seconds: f64,
    /// Open handles.
    pub handles: u64,
}

/// The figures of this process on Windows; `None` elsewhere (upstream reads `/proc`).
#[cfg(windows)]
pub fn process_figures() -> Option<ProcessFigures> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessHandleCount, GetProcessTimes,
    };
    // SAFETY: `GetCurrentProcess` returns a pseudo handle that needs no closing and is valid for the whole call.
    let me = unsafe { GetCurrentProcess() };
    // SAFETY: `PROCESS_MEMORY_COUNTERS` is a plain C struct of integers; the all-zero value is valid storage that the
    // call fills in, and `cb` says how large it is.
    let mut mem: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    mem.cb = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).unwrap_or(0);
    // SAFETY: `mem` is valid, exclusively borrowed storage of `mem.cb` bytes.
    let rss_bytes = if unsafe { GetProcessMemoryInfo(me, &mut mem, mem.cb) } != 0 {
        mem.WorkingSetSize as u64
    } else {
        0
    };
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: the four `FILETIME` values are valid, exclusively borrowed storage the call writes.
    let cpu_seconds =
        if unsafe { GetProcessTimes(me, &mut created, &mut exited, &mut kernel, &mut user) } != 0 {
            let secs = |t: FILETIME| {
                ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 1e7
            };
            secs(kernel) + secs(user)
        } else {
            0.0
        };
    let mut count = 0u32;
    // SAFETY: `count` is a valid, exclusively borrowed `u32` the call writes.
    let handles = if unsafe { GetProcessHandleCount(me, &mut count) } != 0 {
        u64::from(count)
    } else {
        0
    };
    Some(ProcessFigures {
        rss_bytes,
        cpu_seconds,
        handles,
    })
}

/// `None` outside Windows: upstream's `/proc` reading stays in charge.
#[cfg(not(windows))]
pub fn process_figures() -> Option<ProcessFigures> {
    None
}

/// Free bytes available to this process on the volume of `dir` on Windows (`None` when unknown or not Windows).
#[cfg(windows)]
pub fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call; `available` is valid, exclusively
    // borrowed storage; the two other outputs may be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

/// `None` outside Windows: upstream's `statvfs` stays in charge.
#[cfg(not(windows))]
pub fn free_bytes(_dir: &Path) -> Option<u64> {
    None
}

#[cfg(all(test, windows))]
mod windows_tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn the_process_figures_are_read() {
        // busy until some CPU time shows: Windows counts it in steps of 15.6 ms, and on a full PC a process may wait
        // longer than that for its first one (#200)
        let t = std::time::Instant::now();
        let mut x = 0u64;
        let p = loop {
            for _ in 0..100_000 {
                x = std::hint::black_box(x.wrapping_add(1));
            }
            let p = super::process_figures().unwrap();
            if p.cpu_seconds > 0.0 || t.elapsed() > std::time::Duration::from_secs(10) {
                break p;
            }
        };
        assert!(p.rss_bytes > 1_000_000, "resident {}", p.rss_bytes);
        assert!(p.cpu_seconds > 0.0, "cpu {}", p.cpu_seconds);
        assert!(p.handles > 0, "handles {}", p.handles);
    }

    #[test]
    fn the_free_disk_space_is_known() {
        let free = super::free_bytes(&std::env::temp_dir()).unwrap();
        assert!(free > 0);
        assert!(super::free_bytes(std::path::Path::new(r"Q:\no\such\drive")).is_none());
    }
}
