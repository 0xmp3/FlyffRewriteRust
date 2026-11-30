# Agent harness

A headless browser session that an agent (or you) drives with short commands. Answers are JSON read from the client's
debug probe (`window.__flyffDebug`), so checking a change rarely needs a screenshot. Fork-only tooling.

## Setup (once)

```bash
pnpm --dir tools/agent install          # playwright-core only; it uses the installed Edge, no browser download
```

The dev server must be running (`cargo xtask dev --resource …`, or `start-flyff-rust.ps1`). The harness logs in as its
**own** account, so it never kicks you off yours: credentials are in `.dev/agent-account.txt` (create the account with
`flyff account create agent --auth admin --password-stdin --home .dev`, then `newchar` once).

## Use

```bash
node tools/agent/harness.mjs <command> [args] [--flags]
```

The first call starts the daemon (one Edge page, kept between calls); `stop` ends it.

| Command | What it does |
| --- | --- |
| `status` | Client state, network, session |
| `login [--slot N] [--force]` | Logs in and enters the world, waits until assets settle, returns `state` |
| `relog` | A fresh page + login (what a real relog does; the server reloads the character) |
| `reload` | Reloads the page and waits for the resumed session (a player's F5) |
| `newchar --name X [--pin 1234]` | Creates a character from character select |
| `state [--near N]` | Self, base stats, gold, nearest entities with distance, open windows, recent chat, net, render counters |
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
| `shot [name] [--nohud]` | 1280×800 PNG into `.dev/agent/shots/` |
| `console [N] [--errors]` | Browser console lines |
| `sends [N]` | Last messages the client sent to the server |
| `serverlog [N] [--grep re]` | Tail of `.dev-server.log` |
| `scenario <name> [args]` / `scenarios` | Runs `scenarios/<name>.mjs`; pass/fail with steps, screenshot on failure |

On Git Bash, a leading `/` in an argument is rewritten into a Windows path: use `gm`, not `chat /…`.

## Scenarios

A scenario is `export default async function (h, { pos })` in `scenarios/`, using the commands above as `h.login()`,
`h.state()`, `h.gm({ pos: [...] })`, … plus `h.log(msg, data)` and `h.page` (Playwright). Throwing fails it.

- `stat-persists-relog [stat] [value]`: a GM stat change survives a relog.
- `npc-structure-labels`: NPC role lines read `[General]`, not `[8]` or `[]`, after login and after a reload.
- `render-options-live`: object range, object detail and terrain view change the frame live and apply at start.
- `options-window`: both tabs of the options window with real clicks (store, mode bits, drawn names).
- `options-sliders`: the seven sliders with drags and bar clicks (render options, audio engine).
- `kill-timing [maxMs] [job] [level] [monster] [x z]`: attacks an on-screen monster with real clicks and records
  HP, Damage messages, swing requests and the drop every 30 ms; fails when the drop comes later than `maxMs` after
  HP 0. Turn GM `onekill` off first; `FLYFF_KILL_STR=n` in the daemon's environment lowers STR for longer fights.
- `jobchange-mercenary`: the retail Mercenary job-change quest chain through the real NPC dialogs (needs
  `features.fast_jobchange = false`, as in `profiles/retail-v15`); resets the character to a level 15 vagrant first.
  NPC dialogs are driven with `d.features.npcMenuRun(0, npcId)`, `d.features.dialog()` and
  `d.features.dialogAct({ kind: 'answer' | 'key' | 'quest' | 'link' | 'next', ... })`.

## Notes

- The page is opened as `/index.html?e2e=1`: the Vite dev proxy forwards `/?e2e=1` to the Rust server instead of
  serving the client.
- Headless Edge renders WebGL2 on the real GPU (ANGLE/D3D11); screenshots match what a player sees.
- `FLYFF_AGENT_HEADED=1` shows the browser window; `FLYFF_URL`, `FLYFF_AGENT_PORT` (5199) and `FLYFF_AGENT_BROWSER`
  (`msedge`/`chrome`) override the defaults.
