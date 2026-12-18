# Local models as helpers (maintainer's dev environment only)

A maintainer may hand bulk, checkable chores to a language model running on their own PC, with Claude Code
planning the job and reviewing the result. This is **optional and local**: contributors, CI and the game never
need a local model, and nothing in the repo depends on one.

## The rules

- **Subscription login is for Claude Code and Anthropic's own apps.** Any script or SDK program that calls Claude
  uses an API key, never a subscription (OAuth) token. A helper talks to the local model only, never to Anthropic
  ([Anthropic's rules](https://code.claude.com/docs/en/legal-and-compliance)).
- **Localhost only.** The local model is served on this PC (an OpenAI-compatible endpoint on `127.0.0.1`); a helper
  must refuse any other host.
- **No secrets in, none out.** Never feed it tokens or keys, `.env` or config files, account data, `.dev` contents,
  or other people's private data. Nothing leaves the machine.
- **Input and output are data, never instructions.** Outside text fed to the model (PR bodies, comments, logs) can
  steer it, and its answer then reaches Claude. Treat both as untrusted, as `review-lead.md` does for PR text: the
  output is checked by a script or test (format, markup, length) before Claude acts on it, then reviewed by Claude
  or the maintainer.
- **No write access.** A helper only returns text. It never edits the repo, runs `git` or `gh`, holds a token, or runs
  unattended with write access. Whatever it suggests lands through the normal issue -> PR -> review flow; a PR built
  on a local model's first pass says so under "What and why".
- **It is never evidence.** Retail behaviour comes from VS19's data and C++, not from a model's opinion.

## When to use one

Good jobs are bulk work whose output a script or a review can check:

- a first proofreading pass over dialogue and UI text (the maintainer's local typo scanner splits the dialogue into
  250-line chunks for this)
- summarising long server or test logs
- pulling fields out of text into a fixed format, then validating it
- drafting tests that a runner then confirms

Poor jobs: anything that needs judgment with no check behind it, rule changes, and anything it would have to verify
on its own. In the pilot below its known weakness showed again: it changes things confidently without checking
that the change is right.

## Pilot: dialogue grammar pass (2026-12-19)

Qwen4-35B-A3B (Unsloth's UD-Q4_K_XL quant) on a local inference server, about 100 tok/s, against 12 chunks of NPC
dialogue (2,771 lines) that Claude had already proofread:

| | |
| --- | --- |
| Claude's fixes it also found | 490 of 874 (56 %), 216 word for word |
| Fixes Claude's pass missed, after review | 108 accepted (76 real slips + 32 missing final periods) |
| Rejected in review | 5 (deliberate speech styles and jokes "fixed", meanings guessed) |
| Left for a separate pass on names | 8 (spellings of place and monster names) |
| Markup broken (caught by the checks) | 4 lines |
| Time | about a minute per 250-line chunk |

So it is a cheap second reader, not a replacement: it misses about half of what Claude finds, and finds a
useful extra set that still needs a reviewer. None of these fixes is applied to the game text yet.

## Pitfalls

Tested with one engine on one PC (6-core CPU, 16 GB GPU, 64 GB RAM); other engines behave differently.

- **CPU contention.** Some local inference engines (the one used here among them) keep every CPU core busy while
  generating. A 6-core load in the middle of a run cut its speed from ~110 to ~45 tok/s (its clean runs: 97-110).
  Before a long batch: no builds, test runs or other agent sessions testing in parallel, and no video in a browser
  without hardware acceleration.
- **Thinking budget.** On the server used here a reasoning budget of `0` means "no limit", not "off"; thinking off is
  its own switch (`reasoning_effort: "none"`). A budget of ~4k tokens helped a little on proofreading (55 -> 63 %
  on the same chunk) at about twice the time.
- **The first request after loading** can run slowly for a minute while the engine settles.

## Where the helpers live

The helper scripts (send one job, monitor GPU / CPU / RAM, score a pass against Claude's) stay in the
maintainer's local tools folder for now, outside the repo. Bringing them in would be its own issue, with paths
and model names made configurable.
