# The break driver

A test proves something only if it goes red when the rule it checks is broken. A **break** is one exact text
replacement in the code (usually upstream's `flyff-*` crates); a **set** is the breaks for one test. The driver
applies them, runs the set's test and reports each break as **RED** (caught, good) or **GREEN** (not caught: a
finding about the break or the test, never a reason to delete the break).

This is the slow path, together with the data tests: once before a review. For "what did my change break?" after each change there is
the fast one, [`tools/test/README.md`](../test/README.md).

## Run

```powershell
$env:FLYFF_RESOURCE_VS19 = '<VS19 Resource folder>'
$env:FLYFF_RESOURCE = '<VS22 Resource folder>'
python -I tools/breaks/breaks.py --list
python -I tools/breaks/breaks.py housing
python -I tools/breaks/breaks.py guilds economy lord_el
python -I tools/breaks/breaks.py housing "<break name>"
```

Name sets, or a test file for all its sets: everything named shares **one build**. **A PR runs the sets of the test
files it touches, not `--all`.** CI checks on every PR that all targets still match the code; a full run is for a change
to the driver or a review of the whole suite.

| Option | Does |
| --- | --- |
| `--list` | every set, its break count and test |
| `--all` | every set |
| `--plan` | which breaks go into the shared build and which need their own, and why (no build) |
| `--show` | `--plan` plus the guarded text |
| `--check` | build once, report the guards that do not compile (no tests). Run it on a new set |
| `--rebuild` | with one set, or breaks of one: a build per break (to double-check a guard). With more: also run the breaks that need their own build when they are over 5 |
| `--json <file>` | save every verdict, time and panic line |
| `--clean` | remove the driver's build folders of free worktree slots |

| Env var | Meaning |
| --- | --- |
| `FLYFF_RESOURCE_VS19`, `FLYFF_RESOURCE` | required to run tests |
| `BREAKS_ROOT` | the checkout to break (default: the one the script is in) |
| `BREAKS_JOBS` | test runs at once: `auto` (default, by the machine's load) or a fixed number |
| `BREAKS_TARGET` | `own` (default: `worktrees/.breaks/<slot>`, outside the checkout) or `shared` (its `target/`) |
| `BREAKS_INCREMENTAL` | `0` turns incremental builds off (with the `shared` target they always are) |
| `BREAKS_PROFILE` | cargo profile (default `fasttest`) |

## How it works

1. **One build.** Every chosen break goes into the code behind a guard that the env var `OURS_BREAK` switches on: the
   function starts with `if this break is on, return { its body with the break }`. A changed constant gets a twin
   that its uses switch to. The source files are put back right after the build.
2. **Many runs.** The built test program runs each test once with no break (the baseline, must be GREEN) and once per
   break. With `auto`, a further run starts only while the CPU is under 85 % and 6 GB of memory are free: 2 at once
   on a full machine, up to the number of threads minus 2 on a quiet one.

Measured on 2026-12-22 (12 threads, 64 GB):

| Run | Before #130 | Now |
| --- | --- | --- |
| all 787 breaks, quiet machine | 3.5-4 h (on a shared machine) | **30 min** (build 40 s; 142 s the first time) |
| `guild_house` (22 breaks), 12 other busy processes | 599 s | **255 s** |
| `guild_house`, quiet machine | - | **70 s** |

## Rules

- **Until the line `[build] done`, do not build in the checkout or edit it** (no `cargo check`, clippy or tests): the
  breaks are in its files. A file edited meanwhile is kept as `<file>.edited`.
- **After it, until `SUMMARY`: do not switch branch and do not edit `content/`** (the tests read the NPC scripts from the
  checkout; the driver fails the run if they changed). Rust code may be edited and built, unless a break has a build of
  its own: that one changes the files again, after the shared runs.
- One break run per checkout at a time. Do not kill a run mid-build. A killed build leaves `*.bakbrk` files: copy
  each back over its file.
- A verdict can depend on the load where a test does (#133): repeat a single surprising one before you believe it.
- Redirect a long run's output to a file; the summary is longer than a `tail`.
- A red counts only with a panic line at the targeted check. A break that overflows or does not compile proves
  nothing.

## Add a set

Put it in `sets/<test file>.py` (the name of the file in `crates/ours-actor/tests/`):

```python
SETS = {
    "set_name": ("test_file", "a_test_name_in_it", [
        ("what is broken", G + "path/in/flyff_game.rs", "old text, found exactly once", "new text"),
    ]),
}
```

`G`, `R`, `ROOT` and the other path prefixes come from `paths.py`. Write the plain replacement: the guard is made for
you. Only what sits outside every function (a table, a Lua file) needs a build of its own: break it where it is
read instead. Keep a set small: about one break per rule the test claims.

`python -I tools/breaks/check.py` (CI runs it) checks without a build that every target is still found exactly
once, every set names an existing test, and the breaks can go into the shared build (whether each guard compiles, only `--check` says). `test_driver.py` tests the driver's own parts. When a change moves code that a break targets, update the break in the
same PR.
