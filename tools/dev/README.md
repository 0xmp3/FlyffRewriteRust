# Local build cache and worktree slots (#17, #42)

How a developer PC is set up so that every parallel session (one issue = one branch = one worktree = one PR)
builds fast. Nothing here is in the repo's own cargo config: CI and other clones don't need it.
`setup-build-cache.ps1` (next to this file) writes the first two settings below, removes an old third one, and checks them.

## What it does

| Setting | Where | Why |
|---|---|---|
| `[build] rustc-wrapper = "sccache"` | `~/.cargo/config.toml` (user level) | one compiler cache shared by every checkout and worktree |
| `[cache.disk] size` (40 GiB) | sccache's own config: `%APPDATA%\Mozilla\sccache\config\config` | the default is 10 GiB; an `[env]` line in the cargo config does **not** reach the sccache server |
| **no** `[build] incremental` | `<parent of the checkout>\worktrees\.cargo\config.toml` | the slots build like the main checkout: `dev` and `fasttest` incrementally by cargo's default (a change builds in about 30 s instead of 2.5 to 4 minutes, #200, below), `release` as its profile says. Until 2026-12-24 the script wrote `false` there; now it takes the key out. A key there would go before every profile's own setting |

Plus one rule: **worktrees are reused slots**, `worktrees\slot-1` … `slot-16` (the first free one), never a new
folder name per issue. The issue number lives in the branch name (`fix/5-...`), the claim comment and the board.
`slots.py` (next to this file, #42) hands them out:

```powershell
python -I tools/dev/slots.py status                    # every slot: free / taken by which branch and holder, prebuilt, free disk
python -I tools/dev/slots.py add fix/42-something      # git fetch, the first free slot, the branch off origin/vs19-base, marked yours
# ... work, PR, merge ...
python -I tools/dev/slots.py remove 2 --delete-branch  # YOUR slot only: the folder goes (long paths too); the NAME is reused
python -I tools/dev/slots.py prebuild                  # once per PC: warm every slot never built (below)
python -I tools/dev/slots.py --self-test               # its tests (a throwaway repo, races included; CI runs them)
```

Options: `add --base REF` (default `origin/vs19-base`), `prebuild [N ...] [--base REF]`, `remove N --force` (also
with uncommitted changes, which are lost). `remove --delete-branch` deletes the branch only when git calls it
merged or its tip is on a remote branch (a PR merged on GitHub); a branch with commits nowhere else is **kept**
(exit 1), to push or delete by hand.

**When every slot is taken** (`add` exits 2), or the drive has less than 50 GB free (exit 3): a session does not
make up `slot-17` and does not poll. It asks the user: wait for a merge, free a slot that is done, or raise the limit
(`MAX_SLOTS` / `MIN_FREE_GB` at the top of `slots.py`). Exit 1 is an error, e.g. the branch exists already (no slot
is touched then).

What `status` shows per slot: `taken` (branch), `free`, `stale` (git still lists it, its folder was deleted by
hand: `add` prunes and reuses it), `leftover` (a folder git no longer knows: `add` and `remove` delete an EMPTY one silently once nothing holds
it, e.g. after a `remove` whose folder was still a session's working directory, WinError 32, #63; one with files
in it `add` skips and `remove N` cleans),
and `OVER THE LIMIT` for a slot above `MAX_SLOTS`. Under each taken slot: its holder, or `no owner marker`.

**Who holds a slot (#65).** On 2026-12-18 a session ran `remove 5` on the review lead's slot after promising the
user it would not; the lead's watcher lost its script. So the tool enforces it now. `add` writes `.slot-owner`
into the slot (git-ignored): the holder (`--holder`, default the branch name), the role (`--role author`, or
`review-lead`), the pid of the session's own process (the nearest `claude` ancestor: the shell and `slots.py`
itself end after every command) with its start time, and timestamps. `remove` reads it:

| The slot | Another session's `remove` | The holder's own `remove` |
| --- | --- | --- |
| held by a running session | refused (exit 4, the holder named), `--force` too | done |
| its holder's session has ended | refused without `--force`, done with it | done |
| marked `review-lead` | refused, always, `--force` or not, running or ended | only with `--release-lead` |
| no marker (made before #65) | as before | as before |

`claim N` marks a slot that is already yours (one made before #65, or the lead's) or renews the marker; it does
not take over a running holder's slot, an ended holder's only with `--force`, and an ended lead's only as a new
lead (`--role review-lead --force`). If no `claude` process is found (a plain terminal), the marker has no pid
and counts as held for 12 h after the last `add` / `claim`; its holder removes it with `--holder <name>`. If a
lead is gone for good, the user deletes the slot's `.slot-owner` by hand.

Limits, said plainly: the marker is a guard against mistakes, not a lock against a session that wants past it.
- **`SLOTS_SESSION_PID=<pid>`** (`none`: no pid) is the self-test's hook to run as another session. It decides
  who the caller is, so it **bypasses the owner check**: never set it in a session.
- **Without a `claude` process** (a plain terminal; and on Linux / macOS if the CLI shows up as `node`, not checked
  there yet) the marker has no pid, and the holder is known only by `--holder`, which defaults to the branch name
  and can be guessed.
- **Pid reuse** is caught by the process's start time; when that can't be read (another user's process), a
  running pid counts as the holder (the safe side).
- `add` writes the marker and `remove` reads it under the same lock as the slot changes, so `remove` never sees a
  new slot before its marker exists.

**Several sessions at once:** `add` claims a slot by creating its folder (atomic), then adds the worktree
**detached** and makes the branch inside it. A session that loses a slot to another moves on to the next free one
and leaves no branch behind; two sessions asking for the same branch name: one gets it, the other gives its slot
back (exit 1). Plain `git worktree add` is not safe for this: it accepts an empty existing folder, so two sessions
could both land in the same path. Since #62 every change to the worktrees (prune, taking a slot, removing one) runs
under one OS file lock, `worktrees/.slots.lock` (the OS releases it if a process dies, so it never goes stale; a
wait over 2 min stops with a message): a failed `git worktree add` deletes its own folder, and without the lock
another session could claim that folder in between, then lose it to the first one's retry. Reads (`git worktree
list`) stay outside the lock and retry git's transient "failed to read .git/worktrees/slot-N/..." instead.

The same by hand: `git fetch origin`, `git worktree list`, `git worktree add ../worktrees/slot-2 -b <branch>
origin/vs19-base`, and after the merge `git worktree remove --force ../worktrees/slot-2`.

On Windows, `git worktree remove` fails once the slot has a `web\node_modules` (pnpm): paths longer than 260
characters. `slots.py remove` falls back to this by itself; by hand, remove the folder through the long-path prefix
and let git forget it:

```powershell
Remove-Item -LiteralPath "\\?\<parent of the main checkout>\worktrees\slot-2" -Recurse -Force
git worktree prune
```

## Incremental builds (#200, measured 2026-12-24)

The build of [`tools/test/fast.py`](../test/README.md) (the whole workspace with all tests), 12 threads, nobody else on the PC:

| Setup | One line in `ours-bots` | One line in `flyff-game` | First build, empty folder | `target\` |
|---|---|---|---|---|
| non-incremental (until 2026-12-24) | 148 s | 206 s | 338 s | 2.6 GB |
| **incremental** | **37 s** | **29 s** | 340 s | 6.7 GB, 9 GB after some changes |
| `rust-lld` as the linker | 147 s | 206 s | 377 s | 2.6 GB |
| no debug info | 134 s | 188 s | 360 s | 1.8 GB |
| incremental, no debug info | 34 s | 30 s | 318 s | 5.1 GB, then 7.1 GB |

- The line was a comment. Changed code with incremental builds: 23 to 27 s in `ours-bots`, 33 to 36 s in `flyff-game`, a constant in
  `flyff-rules` 32 s.
- **What it costs:** sccache cannot keep incrementally built crates, so our own crates are compiled anew in every fresh worktree. The same
  commit in the same slot folder took 130 s non-incremental (267 hits, 1 miss) and takes about 340 s now. Two changes make up for
  it. The outside crates still come from sccache (211 hits). And the disk, see "How many slots".
- **Not every build is short.** Taking in a new `vs19-base` took 5 min once (PRs 205 and 206, while others built): one of them gave a
  crate a new dependency, which probably makes everything above it compile in full. The next one-line change took 39 s again.
- Debug info stays: without it backtraces have no line numbers, and on top of incremental it gains nothing.
- **Changing the setting** makes every slot compile our own crates once more at its next build (285 s): cargo reads the file at every
  call, also for sessions that are at work. Change it when nobody is.

**The way back:** `[build]` with `incremental = false` in `worktrees\.cargo\config.toml`. `setup-build-cache.ps1` takes that
line out again when it is run, so whoever goes back for good changes the script too. **A single build without:** the environment variable
`CARGO_INCREMENTAL=0`, for example when an incremental build looks wrong. (`CARGO_INCREMENTAL=1` is refused by sccache unless
`SCCACHE_ALLOW_INCREMENTAL=1` is set too.) For the break driver: `BREAKS_INCREMENTAL=0`.

The first measurements (2026-12-18, `flyff-server` bin + `ours-actor` tests), when a fresh worktree was the common case: no cache 418 s,
sccache with incremental 379 s, without 403 s in a new folder and **103 s** in a reused slot. An edit in `flyff-game` took 49 s with and
72 s without. The workspace and its tests have grown since, and sessions stay in a slot for many builds.

**Why the folder name matters:** crates with bundled C code (`libsqlite3-sys`, `mlua-sys`, `libmimalloc-sys`,
`blake3`) build to different bytes in a different folder (different SHA-256 at the same commit; pure Rust crates
like `serde` are byte-identical). sccache keys every crate on its dependencies' bytes, so `rusqlite`, `flyff-db`,
`flyff-game`, `flyff-server` and the `ours-*` crates all miss in a new folder. `SCCACHE_BASEDIRS` fixes the path
in the key, but not those bytes (tested: the `flyff-server` bin alone still took 198 s). A reused path gives the same bytes, so everything that sccache holds hits (since #200 only the outside crates).

## How many slots

**The limit is 16** (#65, 2026-12-19: parallel and nested sessions ran out of the 8 that #42 set on 2026-12-18,
when five sessions had already gone past the old 1..4, one by making up `slot-5`), and a new slot still needs
50 GB free on the drive (all worktrees together used 15.2 GB on 2026-12-19, with 416 GB free). Slots are only names; what each one costs:

- **A first build** in a worktree: 5 to 6 min for the whole workspace (measured 340 s), more in a slot folder never used before, where the
  crates with C code and those above them are new to sccache too.
  **`slots.py prebuild` pays it up front**, outside any PR: for each free slot never built it makes a detached
  worktree, builds the server binary and every test target (`cargo test --workspace --no-run`), then removes the
  worktree again. The build stays in sccache under that path (since #200 only the outside crates, so it saves less than the times
  here say, which are from before); `worktrees\.slots.json` records it (`status` shows
  it). Measured 2026-12-18 (server binary + every test target, other sessions building at the same time):
  slot-6 prebuilt in 657 s, slot-8 in 881 s, then a new worktree in slot-6 at the same commit built in
  **164 s**. `prebuild`
  checks each slot again right before it takes it: a session that grabs a slot meanwhile wins, and that slot is
  skipped (it happened with slot-7 on the first run).
- **Disk:** count on **10 to 15 GB per active worktree, and up to 25 GB when it also runs break sets.** On 2026-12-24 slot-6 had 11 GB and
  slot-9 15.5 GB. About 9 GB of that is the fixed build of `fast.py` with its incremental data, which does not grow much with more changes
  (9.1 GB after two, 9.2 GB after seven); the rest of slot-9 is left over from builds with other packages (`-p ...`), another reason to
  use the one build. The break driver keeps another 4 to 11 GB per slot in `worktrees\.breaks`. Removing the slot after the merge frees
  its `target\`, not the driver's (below). So the 50 GB that a new slot needs are room for two full slots, and 16 full ones would need
  400 GB: `status` and `add` say so when the drive has under 100 GB free. The sccache cache is shared and capped at 40 GiB (39 of it used on
  2026-12-24); every slot path adds its own copy of the crates above the C code.
- **The real limit is the PC, not the slot count:** every cargo build uses all CPU cores. Sessions don't build all
  the time (they read, write, wait for CI or review), but several building at once slow each other down. 16 slots
  is room for sessions waiting on CI or review, not 16 builds at once: move work to cloud sessions when the PC is
  the bottleneck.

## Setting up a PC

1. Install sccache (a download from crates.io; it compiles locally in ~6 min): `cargo install sccache --locked`.
2. From the checkout: `powershell -ExecutionPolicy Bypass -File tools\dev\setup-build-cache.ps1`
   (`-DryRun` shows what it would do). It never overwrites a setting that's already there with another value,
   and it only adds a table to a file that has it in no form at all: a table spelled any other way (a dotted
   key, an inline table, a related table) is reported for a manual edit. Before replacing a file, cargo parses
   the new text in a throwaway project, so the script can't leave a config cargo refuses (a broken
   `~/.cargo/config.toml` stops every cargo command on the PC). Its tests:
   `powershell -ExecutionPolicy Bypass -File tools\dev\test-setup-build-cache.ps1` (22 cases, temp folders only).
3. Restart the sccache server so it reads its config: `sccache --stop-server` (it starts again on the next build).
4. Check: `sccache --show-stats` shows `Max cache size 40 GiB`; after two builds in the same slot, hits.

Turning it off: delete the `rustc-wrapper` line in `~/.cargo/config.toml`. On Linux the same settings apply, with
sccache's config in `~/.config/sccache/config`.

## The break driver's targets (`worktrees\.breaks`, #77)

The break driver ([`tools/breaks/`](../breaks/README.md)) builds its guarded code in its own
**incremental** target per slot folder, `worktrees\.breaks\slot-N`, never in the slot's `target\`: the session's
own build stays untouched, and the target outlives `slots.py remove`, so the next PR in that slot starts warm
(measured on `housing`, under load: 234 s plus a ~5 min rebuild of `flyff-game` afterwards in the slot's own target,
67 s in its own). **The first run per slot folder pays one full build** (~5-8 min under load; 278 s measured),
every later one only the guarded crates. `slots.py` only looks at `slot-N` names and ignores the folder. **Disk:**
~5.4 GB per slot that ran breaks (slot-2 after two sets, 2026-12-19). Cleanup: a target whose checkout folder is
gone (the one its `.last-run` names) and unused for 7 days goes at the driver's next run, all of those at once when
the drive has under 50 GB free, and `python -I tools/breaks/breaks.py --clean` by hand; a live slot's target is never
removed.

**Don't build in the slot while the driver builds** (no `cargo check`, clippy or tests there until it prints `[build]
done`): the guards are in the slot's files then. It puts the files and their old mtimes back right after its build, so a
build from that window would be trusted afterwards; it notices a build in the slot's `target\` since it started, keeps
new mtimes instead (the next build recompiles) and says so, but the build made meanwhile still tested guarded code.
Until the run's `SUMMARY`, don't switch the slot's branch or edit `content/`: the tests read it.

## Not covered

- CI has its own cache setup (`.github/workflows/ci.yml`, #32): `rust-cache` for dependencies, sccache through the
  GitHub Actions cache for workspace crates, `.tools/` cached.
- Eviction behaviour once the 40 GiB fill up has not been observed yet.
