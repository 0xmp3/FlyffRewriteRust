# The graphics upgrades: switch check and the 60 fps record

The graphics upgrades (Options -> Upgrades) were reviewed on screen when they were made, in eight batches on 2026-12-15, before
the PR workflow. This page holds what that left open (#84): an automated check of the **switches**, and the **frame rates** measured
back then.

## The switch check

`tools/agent/scenarios/graphics-switches.mjs`, a scenario of the [browser harness](../tools/agent/README.md). Parts (`--parts a,b`):

| Part | What must hold |
| --- | --- |
| `upstream` | Every upgrade off draws what upstream's own client draws: 7 views looking down (the Flaris plaza at 12, 18 and 23 h; 150 m above it at 12 and 23 h; Saint Morning at 12 and 20 h). Not the field, pond, lit house, sky or cliff: what moves there differs between two visits of upstream's own client (below) |
| `toggle` | Every setting, switched in game: on changes the picture, off gives the old picture back |
| `timing` | The settings no still picture shows: the frame limit (capped at 30), even pacing (the rate the limiter aims at, on vs off), the smooth camera (at 30 fps, walking: the camera against the character wobbles more without it), the fade of new monsters |
| `combos` | All on / all off, and the groups that share state (clouds + cloud shadows + cloud sea, night sky + night darkness, view distance + see far when high ...), on and off in both orders |
| `options` | The Upgrades tab: every setting has a row, and a real click on it arrives (check boxes switch, every radio, sliders move a step each way, the two buttons); the frame-rate list is set through the store only |
| `reload` | Every setting survives a reload; all off after all on draws what two untouched browsers draw (compared like `upstream`) |
| `console` | Five areas at day and night, walking, all off and all on (storm included): no error or warning upstream's client does not have |

A new setting without an entry in the scenario's `SETTINGS` fails the check.

How it compares (`tools/agent/clock.mjs`, `tools/agent/pixels.mjs`):

- **The clock stops.** The harness wraps the page's clocks before the client loads; frozen, the client keeps drawing and talking to
  the server, but no time passes for it. The clock only ever moves forward: one that went back stalled the client's simulation.
- **A view is photographed until it no longer changes**, then three more times. A pixel counts only where each side's pictures agree
  with each other: a sparkle or an eye blink that animates without the clock is left out (`stableDiff`).
- **Other characters are left out.** The server moves monsters, NPCs and birds whatever the page's clock does: their boxes (the
  overlay's for the near ones, a 2.4 x 3 m box projected through the test camera for the far ones) are masked. The own character is
  compared (rim light, shading and metal glint show on it).
- **Toggle and combos: exact, within the same page.** Off again must give back the picture from before, every compared pixel
  (tolerance 3 colour steps; in the cloud group 12, and up to 100 pixels beyond it: its clouds are dithered over frames and settle a
  few steps apart, now and then a handful of pixels further). What is left
  out (moving pixels, other characters' boxes) may be at most 40 % of the picture, so a leftover cannot hide there.
- **Reload: like upstream.** A new page is a new visit, so the reload pictures are compared like the upstream part (below): its first
  five views, the same masks, at most 0.3 % of the compared pixels.
- **Off = upstream: coarse, by design.** Upstream's water, painted sky, cloud layers and animated models move with every frame drawn,
  not with the clock, so two visits of upstream's own client never agree there; monsters and birds move on the server. The views
  look down at ground, props and buildings; what moves between two upstream visits is masked with an 8-pixel margin, and so is every
  character's box. Ours may differ on at most 0.3 % of the rest. A setting left on changes far more (fog, light, a layer); a single
  leftover prop is the toggle part's to find. The sky and the water are covered by the toggle part only.
- **Settings that ease over real time** (See far when high, Smooth sun movement) are read from the client's own values with the clock
  stepped by hand; the frame limit and Fade in monsters (timing, no still picture) likewise. Map effects restart their animation when
  switched back on: their picture is checked on, their counts back.

**The client's watchdog** restarts its game loop after a few seconds without a frame and reloads the page when that happens twice
within 30 s, counted in the page's own time. With the clock stopped most of the time, two real stalls minutes apart (shader compiles
after All upgrades on) count as one window. The check notices the reload and runs that step once more.

### Running it

Three processes: the game server, our client and upstream's client. Other ports than the game's, so a running game is left alone
(the home needs its own `bind` port and the harness account in `gfx-account.txt`):

```powershell
target\fasttest\flyff.exe serve --dev --home .dev --resource $env:FLYFF_RESOURCE_VS19 --bind 127.0.0.1:8184
```

```powershell
$env:FLYFF_DEV_PORT = '8184'; cd web; node node_modules/vite/bin/vite.js --port 5184
```

```powershell
$env:FLYFF_DEV_PORT = '8184'; node tools/agent/upstream-web.mjs --port 5185
```

The scenario refuses to run against :5173 / :8080, the ports of the user's game (it logs in, spawns monsters and creates items),
unless `--user-ports` is passed.

```powershell
$env:FLYFF_URL = 'http://127.0.0.1:5184'; $env:FLYFF_AGENT_PORT = '5299'; node tools/agent/harness.mjs scenario graphics-switches
```

`upstream-web.mjs` serves `web/` of the last upstream commit we merged, with our WASM rules, from `.dev/upstream-web`.

## The 60 fps record (2026-12-15)

Copied from the review's notes; **not measured again** for #84. The budget is 60 fps, 16.7 ms a frame: the user plays capped at 60
since the end of the review (2026-12-15); the 120 and 60 fps "in play" readings of batches 2 and 5 were taken uncapped, before that.

How it was measured: the harness at 3840x1950 (2560x1300 at DPR 1.5, a 4K window), shadow maps and MSAA 4x on, a current high-end
desktop GPU on a high-refresh display. `perf --spin` walks while the camera spins, the hardest case. Runs of different batches don't compare
with each other: the user's game and other load shared the GPU.

| Batch | Commits | Spots | All upgrades on |
| --- | --- | --- | --- |
| 1 sharpness, pacing, ranges | 78400af, 6cd7381 | Flaris plaza, noon, walking | 125 fps (all off: the display's full rate); GPU 6.7 ms, CPU 5.9 ms |
| 2 shadows, water | 4b6f813, 08b5647 | plaza; bridge pond | GPU 6.2 -> 5.1 ms; 10.4 -> 6.0 ms. The user in play: 120 fps |
| 3 light | 4e65e7a..4d05c4b, f509798 | bridge pond | 96 fps noon, 95 night; no frame over 25 ms |
| 4 characters | 7cba40a, ea58b99 | bridge pond; user-spot (6999, 3365) | 61 noon / 65 night; 68 / 66 (measured before the fixes, on a busy GPU; the three features themselves within noise) |
| 5 sky | 67390b3, b27bc30 | bridge pond, user-spot, noon and night | 61-68 fps (before the fixes). The user in play: 60 fps at the cloud sea (6300, 3500) |
| 6 nature | b099684, 7e0db1e, 8746bf5 | Aibatt field, noon | 133 fps with blades, 112 with clumps (before the fixes) |
| 7 outlines, map effects | a78a8ec, 8560658, 8d7b9be | user-spot, plaza, Aibatt field, noon and night | 108-124 fps (before the fixes). The user in play: 60 fps with no dips at the cliff, max settings |
| 8 view distance | 29c66d1, 32791c0 | user-spot, plaza, Aibatt field, noon and night | 72-115 fps at Game, Far and Max alike |

**One case below 60:** at night after rain, with an aurora, the user saw 50 fps on the plaza (batch 5). They accepted it as the worst
case; the cost of the auroras was never measured on its own.

Stutters were a separate matter: shader programs compiled while walking, fixed in 62ec88c (p99 267 -> 13 ms at the pond on a fresh
page, upgrades off), and compiled behind the loading screen since 72d1dd0.
