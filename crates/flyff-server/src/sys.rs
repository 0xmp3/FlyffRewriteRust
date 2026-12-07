//! The one `unsafe` corner of the executable (everything else in this crate is safe Rust): two small libc calls
//! that have no safe wrapper in the dependencies we already have.
//!
//! * [`reset_sigpipe`]: Rust's runtime starts a program with `SIGPIPE` ignored, so `println!` into a closed pipe
//!   (`flyff check | head`) panics with `failed printing to stdout` and exits 101. A CLI command restores the
//!   default disposition, which ends it quietly like every Unix tool. `serve` never calls it (a server must see
//!   `EPIPE` as an error value, not die from a closed socket).
//! * [`install_startup_handlers`]: `SIGINT`/`SIGTERM` during the start-up (before tokio owns the signals) only
//!   record the signal number, so `serve` can stop the start-up gracefully (Plan/10 §15.2: a shutdown requested
//!   before S12 aborts the remaining steps, shuts the persistence down gracefully and exits 0). `SIGHUP` is
//!   ignored then and not recorded: the start reads `flyff.toml` anyway, and a reload request must neither kill
//!   the process nor abort the start.
//! * [`read_line_no_echo`]: the password prompt of `flyff account create|passwd` (12 §5.5) reads a line from the
//!   terminal with `ECHO` off and restores the terminal afterwards.

#![allow(unsafe_code)]

use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicI32, Ordering};

/// Restores the default `SIGPIPE` disposition for this process (call once, at the start of a CLI command).
#[cfg(unix)]
pub fn reset_sigpipe() {
    // SAFETY: `signal(2)` with `SIG_DFL` only changes the disposition of one signal; no handler function is
    // installed and no memory is read or written. It runs before the command starts any thread.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

/// `true` when standard input is a terminal.
#[cfg(unix)]
pub fn stdin_is_tty() -> bool {
    // SAFETY: `isatty(3)` only inspects a file descriptor number.
    unsafe { libc::isatty(libc::STDIN_FILENO) == 1 }
}

/// Prints `prompt` to stderr and reads one line from standard input with the terminal's echo switched off; the
/// trailing line break is removed. `Err(Unsupported)` when standard input is not a terminal.
#[cfg(unix)]
pub fn read_line_no_echo(prompt: &str) -> io::Result<String> {
    if !stdin_is_tty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "standard input is not a terminal",
        ));
    }
    // SAFETY: `termios` is a plain C struct of integers and arrays; the all-zero value is valid storage that
    // `tcgetattr` then fills in completely.
    let mut saved: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: `saved` is a valid, exclusively borrowed `termios`; fd 0 stays open for the whole call.
    if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut saved) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut quiet = saved;
    quiet.c_lflag &= !libc::ECHO;
    // SAFETY: `quiet` is a valid `termios` derived from the one `tcgetattr` returned.
    if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &quiet) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let _ = write!(io::stderr(), "{prompt}");
    let _ = io::stderr().flush();
    let mut line = String::new();
    let read = io::stdin().lock().read_line(&mut line);
    // SAFETY: `saved` is the unmodified `termios` of this terminal; restoring it undoes `quiet` even on an error.
    let _ = unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &saved) };
    let _ = writeln!(io::stderr());
    read?;
    while line.ends_with(['\n', '\r']) {
        line.pop();
    }
    Ok(line)
}

/// The signal that arrived during the start-up (`0` = none).
static STARTUP_SIGNAL: AtomicI32 = AtomicI32::new(0);

/// The handler: stores the signal number and does nothing else (a lock-free atomic store is async-signal-safe).
#[cfg(unix)]
extern "C" fn record_startup_signal(sig: libc::c_int) {
    STARTUP_SIGNAL.store(sig, Ordering::SeqCst);
}

/// Makes `SIGINT` and `SIGTERM` record themselves instead of killing the process (`SIGHUP` is ignored: it is not
/// recorded, so it never aborts the start); [`take_startup_signal`] reads the record. Call once, early in `serve`,
/// before any thread exists. Tokio's own handlers replace these when the runtime installs them.
#[cfg(unix)]
pub fn install_startup_handlers() {
    let handler = record_startup_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for sig in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: `signal(2)` installs a handler that only performs an atomic store, which is
        // async-signal-safe; no memory is shared with the interrupted code besides that atomic.
        unsafe {
            libc::signal(sig, handler);
        }
    }
    // SAFETY: `signal(2)` with `SIG_IGN` only changes the disposition of one signal; no handler function is
    // installed and no memory is read or written.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
}

/// The signal recorded since [`install_startup_handlers`] (and clears it), if any.
pub fn take_startup_signal() -> Option<i32> {
    match STARTUP_SIGNAL.swap(0, Ordering::SeqCst) {
        0 => None,
        sig => Some(sig),
    }
}

/// Windows: no `SIGPIPE`.
#[cfg(not(unix))]
pub fn reset_sigpipe() {}

/// `true` when standard input is a terminal.
#[cfg(not(unix))]
pub fn stdin_is_tty() -> bool {
    use std::io::IsTerminal;
    io::stdin().is_terminal()
}

/// Windows fallback: reads the line with echo on (local development only).
#[cfg(not(unix))]
pub fn read_line_no_echo(prompt: &str) -> io::Result<String> {
    if !stdin_is_tty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "standard input is not a terminal",
        ));
    }
    let _ = write!(io::stderr(), "{prompt}");
    let _ = io::stderr().flush();
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    while line.ends_with(['\n', '\r']) {
        line.pop();
    }
    Ok(line)
}

/// Windows: Ctrl-C during start-up keeps its default behaviour.
#[cfg(not(unix))]
pub fn install_startup_handlers() {}

// ---- Windows: the process and disk figures of the admin dashboard ------------------------------------------------
// Linux reads them from /proc (`metrics::ProcStats::read`) and statvfs (`flyff_db::backup::free_bytes`); Windows has no such
// files, so the dashboard showed "0 B resident" and no free disk (the user's screenshot, 2026-12-07).

/// The resident memory (the working set), the CPU time (user + kernel, seconds) and the open handles of this process.
#[cfg(windows)]
pub fn process_figures() -> (u64, f64, u64) {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessHandleCount, GetProcessTimes,
    };
    // SAFETY: `GetCurrentProcess` returns a pseudo handle that needs no closing and is valid for the whole call.
    let me = unsafe { GetCurrentProcess() };
    // SAFETY: `PROCESS_MEMORY_COUNTERS` is a plain C struct of integers; the all-zero value is valid storage that the call fills
    // in, and `cb` says how large it is.
    let mut mem: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    mem.cb = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).unwrap_or(0);
    // SAFETY: `mem` is valid, exclusively borrowed storage of `mem.cb` bytes.
    let rss = if unsafe { GetProcessMemoryInfo(me, &mut mem, mem.cb) } != 0 {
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
    let cpu =
        if unsafe { GetProcessTimes(me, &mut created, &mut exited, &mut kernel, &mut user) } != 0 {
            let s = |t: FILETIME| {
                ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 1e7
            };
            s(kernel) + s(user)
        } else {
            0.0
        };
    let mut handles = 0u32;
    // SAFETY: `handles` is a valid, exclusively borrowed `u32` the call writes.
    let handles = if unsafe { GetProcessHandleCount(me, &mut handles) } != 0 {
        u64::from(handles)
    } else {
        0
    };
    (rss, cpu, handles)
}

/// Free bytes available to this process on the volume of `dir` (`None` when unknown).
#[cfg(windows)]
pub fn free_bytes(dir: &std::path::Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call; `available` is valid, exclusively borrowed storage;
    // the two other outputs may be null.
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

/// Free bytes on the volume of `dir` (`flyff_db::backup::free_bytes` on Unix).
#[cfg(not(windows))]
pub fn free_bytes(dir: &std::path::Path) -> Option<u64> {
    flyff_db::backup::free_bytes(dir)
}

#[cfg(all(test, windows))]
mod windows_tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn the_process_figures_are_read() {
        // 100 ms of busy work: Windows counts CPU time in 15.6 ms steps
        let t = std::time::Instant::now();
        let mut x = 0u64;
        while t.elapsed() < std::time::Duration::from_millis(100) {
            x = std::hint::black_box(x.wrapping_add(1));
        }
        assert!(x > 0);
        let (rss, cpu, handles) = super::process_figures();
        assert!(rss > 1_000_000, "resident {rss}");
        assert!(cpu > 0.0, "cpu {cpu}");
        assert!(handles > 0, "handles {handles}");
    }

    #[test]
    fn the_database_layer_measures_free_space_through_the_probe() {
        flyff_db::backup::set_free_bytes_probe(super::free_bytes);
        assert!(flyff_db::backup::free_bytes(&std::env::temp_dir()).is_some_and(|f| f > 0));
    }

    #[test]
    fn the_free_disk_space_is_known() {
        let free = super::free_bytes(&std::env::temp_dir()).unwrap();
        assert!(free > 0);
        assert!(super::free_bytes(std::path::Path::new(r"Q:\no\such\drive")).is_none());
    }
}
