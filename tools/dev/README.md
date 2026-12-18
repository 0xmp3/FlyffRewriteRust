# Local build cache and worktree slots (#17)

How a developer PC is set up so that every parallel session (one issue = one branch = one worktree = one PR)
builds fast. Nothing here is in the repo's own cargo config: CI and other clones don't need it.
`setup-build-cache.ps1` (next to this file) writes the three settings below and checks them.

## What it does

| Setting | Where | Why |
|---|---|---|
| `[build] rustc-wrapper = "sccache"` | `~/.cargo/config.toml` (user level) | one compiler cache shared by every checkout and worktree |
| `[cache.disk] size` (40 GiB) | sccache's own config: `%APPDATA%\Mozilla\sccache\config\config` | the default is 10 GiB; an `[env]` line in the cargo config does **not** reach the sccache server |
| `[build] incremental = false` | `<parent of the checkout>\worktrees\.cargo\config.toml` | sccache can't cache incrementally built crates; cargo reads this file for every worktree below `worktrees\`, and the main checkout (not below it) keeps incremental builds |

Plus one rule: **worktrees are reused slots**, `worktrees\slot-1`, `slot-2`, … (the first free one), never a new
folder name per issue. The issue number lives in the branch name (`fix/5-...`), the claim comment and the board.

```powershell
git fetch origin
git worktree list                     # which slots are taken, and by which branch
git worktree add ../worktrees/slot-2 -b fix/42-something origin/vs19-base
# ... work, PR, merge ...
git worktree remove --force ../worktrees/slot-2   # the folder goes; the slot's NAME is reused next time
```

## Measured (2026-12-18, Windows, `flyff-server` bin + `ours-actor` tests, fasttest)

| Setup | Fresh worktree |
|---|---|
| no cache | 418 s |
| sccache, incremental (cargo's default) | 379 s |
| sccache + non-incremental, a **new folder name** each time | 198–240 s |
| sccache + non-incremental, a **reused slot** | **103 s** (238 hits, 1 miss) |

The price of non-incremental builds, per edit in a warm worktree: a test file 3 s → 6 s, `flyff-game` 49 s → 72 s.
That's why it's on for worktrees only.

**Why the folder name matters:** crates with bundled C code (`libsqlite3-sys`, `mlua-sys`, `libmimalloc-sys`,
`blake3`) build to different bytes in a different folder (different SHA-256 at the same commit; pure Rust crates
like `serde` are byte-identical). sccache keys every crate on its dependencies' bytes, so `rusqlite`, `flyff-db`,
`flyff-game`, `flyff-server` and the `ours-*` crates all miss in a new folder. `SCCACHE_BASEDIRS` fixes the path
in the key, but not those bytes (tested: 198 s). A reused path gives the same bytes, so everything hits.

## How many slots

Slots are only names: a fifth or tenth slot is `slot-5`, `slot-10`. What each one costs:

- **A first build** in a slot that has never been used: ~7 min, once. Every later worktree in that slot: ~1.7 min.
- **Disk:** ~10 GB per *active* worktree (its `target\`), freed when it's removed. The sccache cache is shared and
  capped at 40 GiB.
- **The real limit is the PC, not the slot count:** every cargo build uses all CPU cores. Sessions don't build all
  the time (they read, write, wait for CI or review), but several building at once slow each other down. Raise the
  number of slots when there are more parallel sessions; move work to cloud sessions when the PC is the bottleneck.

## Setting up a PC

1. Install sccache (a download from crates.io; it compiles locally in ~6 min): `cargo install sccache --locked`.
2. From the checkout: `powershell -ExecutionPolicy Bypass -File tools\dev\setup-build-cache.ps1`
   (`-DryRun` shows what it would do). It never overwrites a setting that's already there with another value:
   it reports it and leaves it to you.
3. Restart the sccache server so it reads its config: `sccache --stop-server` (it starts again on the next build).
4. Check: `sccache --show-stats` shows `Max cache size 40 GiB`; after two builds in the same slot, hits.

Turning it off: delete the `rustc-wrapper` line in `~/.cargo/config.toml`. On Linux the same settings apply, with
sccache's config in `~/.config/sccache/config`.

## Not covered

- CI has its own cache setup (`.github/workflows/ci.yml`, #32): `rust-cache` for dependencies, sccache through the
  GitHub Actions cache for workspace crates, `.tools/` cached.
- Eviction behaviour once the 40 GiB fill up has not been observed yet.
