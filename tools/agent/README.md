# Agent harness (ours, ported from the old line 2026-12-14)

A headless browser session that an agent (or you) drives with short commands. Answers are JSON read from the client's
debug probe (`window.__flyffDebug`), so checking a change rarely needs a screenshot. Fork-only tooling.

## Setup (once)

```bash
pnpm --dir tools/agent install          # playwright-core only; it uses the installed Edge, no browser download
```

The dev server must be running (`cargo xtask dev --resource ...` or the launcher). The harness logs in as its **own** account, never the
user's (a second login kicks the first): `.dev/gfx-account.txt` (`user:` / `password:` lines; the test account `gfxtest`, GM level gm3,
character GfxTest). The script reads the file; nobody needs to see the password. `FLYFF_AGENT_ACCOUNT_FILE` picks another file in `.dev`.
`login` closes the beta notice and turns `/undying` on (the test spots have aggressive monsters).

Page side (ours): `web/src/ours/agent/` (`probe.ts`: `window.__flyffDebug.agent`; `recorder.ts` events; `hit.ts`; `tap.ts`; `statics.ts`),
hooked by `ours:` lines in `app/boot.ts`, `app/context.ts` and `render/objects/StaticObjects.ts`. Only `?e2e=1` pages record.

## Use

```bash
node tools/agent/harness.mjs <command> [args] [--flags]
```

The first call starts the daemon (one Edge page, kept between calls); `stop` ends it.

| Command | What it does |
| --- | --- |
| `status` | Client state, network, session |
| `spot [name]` | Teleports to a named place of `spots.json` (alone: the list). Warm: about 1 s |
| `tp <x> <z> [--world N]` | GM teleport (LH metres), waits until there and settled; logs in and revives first when needed |
| `around [--r 25] [--grep re] [--at x,z]` | The entities and the **static objects** (bridge `prbr`, lamp `prla`, sign `prsi`... by model file) around, nearest first |
| `walkto <x> <z>` / `walk <name>` | Walks like a ground click (no GM), in legs; explores around obstacles. Slow (minutes): for "does walking work", not travel |
| `revive` | Back to life at the Lodestar (the Revive window's button) |
| `set <k=v,...>` | Our graphics upgrades by key (`sunShadows=on,sunLevel=7`) and upstream options by path (`render.shadow=0`) |
| `time <h[:mm]>` / `time off` | The game clock (upstream's test hook) / back to the server's |
| `cam <yaw> <pitch> <dist>` / `cam off` | The test camera around the character, **degrees** (pitch -30 looks down) / the game's camera |
| `compare --set <k=v,...> [--base ...] [--hud]` | The same view with the base and with `--set`: one side-by-side PNG and the changed pixels (~2 s) |
| `motion [--frames 6] [--ms 200] [--set ...]` | Walks forward (or `--key none`) under a fixed camera, a frame every `ms`: one strip, each frame against the one before (dancing / crawling shadows show as extra change) |
| `tour --set <k=v,...> [--spots a,b] [--hours 10,18,23] [--motion]` | Every spot x hour: teleport, the spot's `cam`, clock, compare (+3 walking frames): one contact sheet. 3 spots x 3 hours with motion: ~31 s |
| `perf [--spots a,b] [--ms 4000] [--stand] [--spin [deg/s]] [--extra k=v] [--ablate]` | `--spin`: the camera turns around the character while it walks (the user's stress test near water; the hardest case for mirrors and shadow maps). Walks with the game camera, samples every frame: fps, frame p50/p95/p99/max, frames over 25/50 ms, GPU (`gpuMs`) and CPU draw ms, draw calls; all upgrades off vs All on. `--ablate` is noisy: prefer `perfcost` |
| `perfcost [--spot s] [--cam yaw,pitch,dist] [--hour h] [--reps 4] [--only k1,k2] [--offval k=v]` | Cost of each upgrade: standing, alternates All on and All on minus one key (`--offval` sets the value a key is ablated to: keys on by default such as `worldEffects=off`, or a slider such as `outlineWidth=2`), median of the paired GPU / CPU / draw-call differences (robust to another game on the GPU). Measure at `--cam 0,-8,12` (a horizon), after `set render.shadow=0,render.msaa=4`; `notes/graphics-review.md` |
| `login [--slot N] [--force]` | Logs in and enters the world, waits until assets settle, returns `state` and `phases` (ms: login, enterWorld, assets, setup) |
| `relog [--fresh]` | A new page + login in the same browser (HTTP cache and localStorage kept, session storage empty: a real relog; the server reloads the character), ~6 s. Settings kept in localStorage (options, UI scale, keymap, our graphics upgrades set by `set`) carry over: use `--fresh` for defaults. `--fresh`: a new browser context too (a first visit, nothing cached), ~7 s |
| `reload` | Reloads the page and waits for the resumed session (a player's F5) |
| `newchar --name X [--pin 1234]` | Creates a character from character select |
| `state [--near N]` | Self, base stats, gold, nearest entities with distance, open windows, recent chat, net, render counters |
| `near [re] [--kind npc\|monster\|player\|item] [--range m] [--n N]` | What the client sees, nearest first: id, kind (monsters and NPCs told apart), name, prop, HP, distance, `delta` [dx, dz], position, quest emoticon, and `screen` (its drawn rect and the `click` point; `null` off screen) |
| `find <name> [--kind K]` | Server-wide search (the admin "Find on map"): live NPCs by the name players see, monsters by name or prop id, online players, then regions and teleport places; each hit has its distance and the `gm teleport` that goes there |
| `events [N] [--since seq] [--kind send,chat]` | The last events of the page: messages, windows, focus, target, own values, items, chat, errors (`web/src/debug/agentRecorder.ts`) |
| `hit <x> <y>` | What a press at this point would hit: a window and its control, an entity, the ground |
| `until <js expression> [--ms N]` | Waits until the expression is true in the page |
| `arm` / `leaveparty` | A Wooden Sword in the hand / out of the party: what other scenarios left behind |
| `goto <name> [--index N] [--offset m]` | Teleports `--offset` (4) metres short of the nearest live `find` hit, waits until the client has it, returns its `near` entry |
| `pick <id> [--attack\|--talk]` | Real mouse click on the entity's drawn rect (turns the camera when it is off screen) and checks it became the target; `--attack` double-clicks and checks the attack started |
| `loot [--range m] [--max N] [--props a,b]` | Picks up the ground items around the character with real held clicks (only the props listed, if given; the camera turns when none is drawn); reports what was taken and the inventory counts |
| `stores` / `store <name>` | Any client store as JSON (`self`, `party`, `events`, …) |
| `labels [--grep re]` | Texts the overlay drew last frame (names, `[structure]` lines, balloons) with screen positions |
| `ui [--all]` | Visible windows and their controls by the original `WIDC_*` names, with texts, disabled/checked flags |
| `applet <APP_NAME>` | Opens a window like the start menu does (its controller runs); an open window stays open |
| `tab <label>` | Selects a tab of the visible window (`tab "Game / Audio"`) |
| `click <WIDC_NAME> [--app N]` | Real mouse click on a visible control |
| `sliders` / `slide <n> <0..1> [--click]` | The visible option sliders and their knob positions; drag slider `n` to a fraction of its bar (or press the bar) |
| `mouse <x> <y> [--right] [--double]` | A raw click at screen coordinates |
| `type <WIDC_NAME> <text>` | Replaces an edit box's text |
| `chat <text>` | Types a chat line like a player |
| `gm <command>` | GM command without the slash (`gm stat str 30`, `gm teleport 1 6968 3328`); returns the replies |
| `key <Key>… [--hold ms]` | Keyboard input (`Escape`, `KeyW --hold 800`, `F1`) |
| `eval <js>` | Any expression in the page; `d` is `window.__flyffDebug` |
| `eval "d.agent.sfx(281)"` | Plays an effect (`XI_*` id) on the own character like a buff: effect tests without a skill or GM right (281 = Patience: a column and a ring). Graphics test knobs: `d.ours.graphics.softTune(30)`, `pointTune(r, boost)`, `bakedMid(v)` |
| `shot [name] [--nohud] [--app X] [--css]` | PNG of the page into `.dev/agent/shots/` (the viewport times DPR). `--app X`: only window X (`APP_` name, title or app id; an unknown one lists what is open), 0.3 s at 4K instead of 1.9; `--css`: CSS pixels (1/DPR) |
| `console [N] [--errors]` | Browser console lines |
| `freeze [ms]` / `thaw` | Stops the client's clock (it keeps drawing, nothing moves: pictures compare pixel by pixel) / lets it run on. The clock never runs backwards: `freeze ms` only moves it forward (`clock.mjs`) |
| `sends [N]` | Last messages the client sent to the server |
| `serverlog [N] [--grep re]` | Tail of `.dev-server.log` |
| `scenario <name> [args]` / `scenarios` | Runs `scenarios/<name>.mjs`; pass/fail with steps, screenshot on failure. Each step is also appended to `.dev/agent/scenario.log` as it happens (`Get-Content .dev/agent/scenario.log -Wait` to follow a long run: the daemon answers nothing else while a scenario runs) |

Screen setup: `FLYFF_AGENT_VIEWPORT=2560x1300` (CSS px) and `FLYFF_AGENT_DPR=1.5` (Windows 150 % on a 4K monitor, the user's setup) in the
environment of the FIRST call (the daemon keeps them; `stop` to change). Shots come out DPR times larger.

On Git Bash, a leading `/` in an argument is rewritten into a Windows path: use `gm`, not `chat /…`.

## What this harness is for (since 2026-12-16)

The browser harness is for **what the client draws**: windows, looks, effects, performance. Game rules and
playing things through run without a browser, much faster:

- **Headless actor tests** (`crates/ours-actor`, the everyday form): a player inside the server, a quest chain in
  0.3 s. `cargo nextest run --cargo-profile fasttest -p ours-actor -p ours-presets -p ours-agent`.
- **The live MCP harness** (`crates/ours-agent`, in-game tests on a running home with `[agent] on`): actors that
  spawn next to a player, walk, fight, party, chat and read what they heard. `python -I tools/mcp/call.py --list`.

Plan and history: `notes/harness-basics-plan.md` (outside the repo).

**A window check in under a second** (measured 2026-12-16 at the user's size, 2560x1300 at DPR 1.5): `applet
APP_INVENTORY` 0.3 s, then `shot inv --app APP_INVENTORY` 0.3 s (only that window; a full 4K frame is ~1.9 s, `--css`
~1.2 s). `ui` reads the window's controls as JSON first (0.2 s). `login` takes ~7-10 s and `relog` ~6 s: the
client entering a world and its assets settling (the answer's `phases` say where the time went); avoid relogs a
check does not need.

## Scenarios

`scenarios/` does not exist yet: the old line's scenarios (v6 rules, quest runs, PK, bank, guild ...) were not
ported; rules are actor tests now (above). The command stays: a scenario is `export default async function (h, {
pos })` in `scenarios/<name>.mjs`, using the commands above as `h.login()`, `h.state()`, `h.gm({ pos: [...] })`, ...
plus `h.log(msg, data)` and `h.page` (Playwright); throwing fails it. Two-player helpers: `h.second({ file, name })`
(a second player in its own browser context), `h.as2(fn)`, `h.closeSecond()`; the admin API: `h.admin(method, path,
body)`.

## The graphics switch check

`scenario graphics-switches` checks the switches of our graphics upgrades: off = upstream's own client, every setting on and off in
game, the groups that share state, the Upgrades tab, a reload and the console. How to run it (our client, upstream's client from
`upstream-web.mjs`, a test home on other ports): `docs/graphics-checks.md`. Scenario helpers it added: `h.openAt(url)` (a first visit of
another client), `h.onConsole(fn)` (every console line), `h.freeze()` / `h.thaw()`; `pixels.mjs` compares PNGs in Node (`diffPng`, and
`stableDiff`, which leaves out what still moves with the clock stopped).

## The target's buffs

`scenario target-buffs` checks the buff icons under a selected target's gauge (retail's place and order, the tooltip, a player and a
monster, the pulse, Dark Illusion for a game master). It needs a test home on other ports, as above, and a second administrator account
in `second-account.txt`. About a minute. `--hidden` is Dark Illusion for a plain player: the scenario's header says how.

## Finding things

`near` only knows what the server streamed to the client (its view range; an NPC 74 m away was still listed). For anything further, `find`
asks the server (`GET /admin/api/world/find`, signed in with the harness account; the cookie is cached in the daemon).
A typical flow: `goto Mustang`, then `pick <id> --talk`, or `near --kind monster --n 1`, then `pick <id> --attack`.
In a scenario: `const e = await h.goto({ pos: ['Mustang'] })`, `await h.pick({ pos: [e.id], flags: { attack: true } })`.

## Notes

- The page is opened as `/index.html?e2e=1`: the Vite dev proxy forwards `/?e2e=1` to the Rust server instead of
  serving the client.
- Headless Edge renders WebGL2 on the real GPU (ANGLE/D3D11); screenshots match what a player sees.
- `FLYFF_AGENT_HEADED=1` shows the browser window; `FLYFF_URL`, `FLYFF_AGENT_PORT` (5199) and `FLYFF_AGENT_BROWSER`
  (`msedge`/`chrome`) override the defaults.

`click`, `mouse`, `key`, `tab`, `chat` and `gm` end when their effect is there and report it (`effects`). `click` and `pick` ask the client's own hit test
first and say what is in the way. A failed scenario carries a `report`: screen, character, windows, the last press, the last events, errors.

Game rules are tested faster without a browser: see "What this harness is for" above.
