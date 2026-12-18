# Local models as helpers (maintainer's dev environment only)

A maintainer may hand bulk, checkable chores to a language model running on their own PC, with Claude Code
planning the job and reviewing the result. This is **optional and local**: contributors, CI and the game never
need a local model, and nothing in the repo depends on one.

## The rules

- **Only the official `claude` program uses a Claude subscription.** Helper scripts talk to the local model
  only, never to Anthropic with a Claude login or token
  ([Anthropic's rules](https://code.claude.com/docs/en/legal-and-compliance)).
- **Localhost only.** The local model is served on this PC (an OpenAI-compatible endpoint on `127.0.0.1`); the
  helper refuses any other host. No game data, accounts or `.dev` contents leave the machine.
- **Nothing it writes lands unreviewed.** Every result is read by Claude or the maintainer and goes through the
  normal issue -> PR -> review flow. A PR built on a local model's first pass says so under "Evidence".
- **It is never evidence.** Retail behaviour comes from VS19's data and C++, not from a model's opinion.

## When to use one

Good jobs are bulk work whose output a script or a review can check:

- a first proofreading pass over dialogue and UI text (the textlint chunks)
- summarising long server or test logs
- pulling fields out of text into a fixed format, then validating it
- drafting tests that a runner then confirms

Poor jobs: anything that needs judgment with no check behind it, rule changes, and anything it would have to verify
on its own. In the pilot below its known weakness showed again: it changes things confidently without checking
that the change is right.

## Pilot: textlint grammar pass (2026-12-19)

Qwen4-35B-A3B (UD-Q4_K_XL) on a local inference server, about 100 tok/s, against the 12 textlint dialogue chunks
(2,771 lines) that Claude had already proofread:

| | |
| --- | --- |
| Claude's fixes it also found | 490 of 874 (56 %), 216 word for word |
| Fixes Claude's pass missed, after review | 108 accepted (76 real slips + 32 missing final periods) |
| Rejected in review | 5 (deliberate speech styles and jokes "fixed", meanings guessed) |
| Left to the names batch | 8 (spellings of place and monster names) |
| Markup broken (caught by the checks) | 4 lines |
| Time | about a minute per 250-line chunk |

So it is a cheap second reader, not a replacement: it misses about half of what Claude finds, and finds a
useful extra set that still needs a reviewer. None of these fixes is applied yet; that is the textlint fixes pass.

## Pitfalls

- **CPU contention.** Some local inference engines (the one used here among them) keep every CPU core busy while
  generating. A 6-core load in the middle of a run halved its speed (~110 -> ~45 tok/s). Before a long batch:
  no builds, test runs or other agent sessions testing in parallel, and no video in a browser without hardware
  acceleration.
- **Thinking budget.** On the server used here a reasoning budget of `0` means "no limit", not "off"; thinking off is
  its own switch (`reasoning_effort: "none"`). A budget of ~4k tokens helped a little on proofreading (55 -> 63 %
  on the same chunk) at about twice the time.
- **The first request after loading** can run slowly for a minute while the engine settles.

## Where the helpers live

The helper scripts (send one job, monitor GPU / CPU / RAM, score a pass against Claude's) stay in the
maintainer's local tools folder for now, outside the repo. Bringing them in would be its own issue, with paths
and model names made configurable.
