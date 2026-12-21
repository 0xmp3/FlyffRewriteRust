# The break driver

A test proves something only if it goes red when the rule it checks is broken. A **break** is one exact text
replacement in the code (usually upstream's `flyff-*` crates); a **set** is the breaks for one test. The driver
applies them, runs the set's test and reports each break as **RED** (caught, good) or **GREEN** (not caught: a
finding about the break or the test, never a reason to delete the break).

## Run

```powershell
$env:FLYFF_RESOURCE_VS19 = '<VS19 Resource folder>'
$env:FLYFF_RESOURCE = '<VS22 Resource folder>'
python -I tools/breaks/breaks.py --list
python -I tools/breaks/breaks.py housing
python -I tools/breaks/breaks.py housing "<break name>"
```

| Option | Does |
| --- | --- |
| `--list` | every set, its break count and test |
| `--plan` | which break runs behind a runtime guard and which needs its own build (no build) |
| `--show` | `--plan` plus the guarded text |
| `--check` | apply the guards and build once, report the ones that do not compile (no tests). Run it on a new set |
| `--rebuild` | one build per break |
| `--clean` | remove the driver's build folders of free worktree slots |

By default all of a set's breaks are compiled into ONE build, each behind a guard that the env var
`OURS_BREAK` switches on; the details are in the docstring of `breaks_fast.py`.

| Env var | Meaning |
| --- | --- |
| `FLYFF_RESOURCE_VS19`, `FLYFF_RESOURCE` | required to run tests |
| `BREAKS_ROOT` | the checkout to break (default: the one the script is in) |
| `BREAKS_JOBS` | test runs in parallel (default 4) |
| `BREAKS_TARGET` | `own` (default: `worktrees/.breaks/<slot>`, outside the checkout) or `shared` (its `target/`) |
| `BREAKS_INCREMENTAL` | `0` turns incremental builds off |
| `BREAKS_PROFILE` | cargo profile (default `fasttest`) |
| `BREAKS_TIMES_JSON` | file to save the run's timings to |

## Rules

- **Do not build in the checkout while the driver runs** (no `cargo check`, clippy or tests): the breaks are in its
  files. Do not edit the actor crate either.
- One break run per checkout at a time. Do not kill a run mid-build. A killed run leaves `*.bakbrk` files: copy
  each back over its file.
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

`G`, `R`, `ROOT` and the other path prefixes come from `paths.py`. Put `@BRK` in the new text to place the guard
yourself (`"if !@BRK && own.master() != .."`). Prefer breaking the use of a constant over its definition: a
`const` break needs its own build.

`python -I tools/breaks/check.py` (CI runs it) checks without a build that every target is still found exactly
once and every set names an existing test. When a change moves code that a break targets, update the break in the
same PR.
