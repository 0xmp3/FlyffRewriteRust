## What and why

<!-- One or two sentences. Link the issue: "Fixes #12" closes it on merge. -->

Fixes #

## Evidence

<!-- Retail V15 = VS19 data + C++. Quote the file / function the change follows.
     Inferred (Flyff Universe, fan site, memory)? Say so. A developer decision? Link DECISIONS.md. -->

## Kind

- [ ] Retail correction (plain change, no switch)
- [ ] Custom feature (behind a switch in `ours.toml`, off by default)
- [ ] Tests / harness only
- [ ] Tooling / CI / docs

## Checks

- [ ] Tests with VS19 data green: the `data-tests` status on the head commit. Command run (the status says
      `ALL` or `SUBSET`; a subset must cover the test files this PR touches or depends on):
      `python -I tools/ci/data_tests.py ...`
- [ ] Every new check broken once on purpose and seen red (`tools/breaks.py` set: `...`)
- [ ] Our code in `ours-*` crates; upstream touched only by short `ours:` lines
- [ ] Client change looked at on screen (or: not looked at, said here)
- [ ] Review: brief from `review-brief.md`, findings fixed or listed below

## Not checked

<!-- Be honest: what was not run, not looked at, not covered. -->

## Found along the way

<!-- New bugs: open an issue each, label `caught-by:*`. -->
