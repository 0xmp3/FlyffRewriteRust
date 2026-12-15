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
| `perfcost [--spot s] [--cam yaw,pitch,dist] [--hour h] [--reps 4] [--only k1,k2] [--offval k=v]` | Cost of each upgrade: standing, alternates All on and All on minus one key (`--offval` sets the value a key is ablated to: keys on by default such as `worldEffects=off`, or a slider such as `outlineWidth=2`), median of the paired GPU / CPU / draw-call differences (robust to another game on the GPU). Measure at `--cam 0,-8,12` (a horizon), after `set render.shadow=0,render.msaa=4`; `Documents/Flyff/notes/graphics-review.md` |
| `login [--slot N] [--force]` | Logs in and enters the world, waits until assets settle, returns `state` |
| `relog` | A fresh page + login (what a real relog does; the server reloads the character) |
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
| `shot [name] [--nohud]` | 1280×800 PNG into `.dev/agent/shots/` |
| `console [N] [--errors]` | Browser console lines |
| `sends [N]` | Last messages the client sent to the server |
| `serverlog [N] [--grep re]` | Tail of `.dev-server.log` |
| `scenario <name> [args]` / `scenarios` | Runs `scenarios/<name>.mjs`; pass/fail with steps, screenshot on failure. Each step is also appended to `.dev/agent/scenario.log` as it happens (`Get-Content .dev/agent/scenario.log -Wait` to follow a long run: the daemon answers nothing else while a scenario runs) |

Screen setup: `FLYFF_AGENT_VIEWPORT=2560x1300` (CSS px) and `FLYFF_AGENT_DPR=1.5` (Windows 150 % on a 4K monitor, the user's setup) in the
environment of the FIRST call (the daemon keeps them; `stop` to change). Shots come out DPR times larger.

On Git Bash, a leading `/` in an argument is rewritten into a Windows path: use `gm`, not `chat /…`.

## Scenarios

The old line's scenarios were mostly v6 rules and are not ported (`scenarios/` starts empty); rules are bot tests (`ours-testbot`).


A scenario is `export default async function (h, { pos })` in `scenarios/`, using the commands above as `h.login()`,
`h.state()`, `h.gm({ pos: [...] })`, … plus `h.log(msg, data)` and `h.page` (Playwright). Throwing fails it.

- `stat-persists-relog [stat] [value]`: a GM stat change survives a relog.
- `npc-structure-labels`: NPC role lines read `[General]`, not `[8]` or `[]`, after login and after a reload.
- `render-options-live`: object range, object detail and terrain view change the frame live and apply at start.
- `options-window`: both tabs of the options window with real clicks (store, mode bits, drawn names).
- `options-privacy` (V15): the privacy rows of the Game tab against the server's settings.
- `options-sliders`: the seven sliders with drags and bar clicks (render options, audio engine).
- `kill-timing [maxMs] [job] [level] [monster] [x z]`: attacks an on-screen monster with real clicks and records
  HP, Damage messages, swing requests and the drop every 30 ms; fails when the drop comes later than `maxMs` after
  HP 0. Turn GM `onekill` off first; `FLYFF_KILL_STR=n` in the daemon's environment lowers STR for longer fights.
- `jobchange-v6-first mercenary|assist|magician` (v6 profile, `FLYFF_GAMEDATA=<repo>/.dev-v6/agent/gamedata`): the
  old dialog job changes (Juria, then Valin / Rooney / Mule) through text links and key buttons, with the quest drops
  farmed (`--give`: by `/createitem`, about 1 minute instead of 6 to 9); resets to a level 15 vagrant first.
- `dialog-v6` (v6): the 2006 conversation window at Mikyel's: size, offers as keys, a running quest first. Half a minute.
- `jobchange-v6-second knight|blade|billposter|ringmaster|psykeeper|elementor [--full-drops]` (v6): "Path of Heroes"
  (quests 41-45: Brodeay, SgRadion, Venken, Luellui, Dien, Kheymerhan, the Clr* NPC, Ollien/Bulrox/Losha, the
  guardian) through the real dialogs, about 5 minutes. The 12 Traces of Hero come by `/ci` (Ancimys drops them inside
  her chest, where `loot` cannot click them); the other drops as in `quest-run`'s fast mode. Jester/Ranger:
  `jobchange-second 57` / `62`.
- `skill-exp-v6 [--monster Mushpang]` (v6): the skill EXP rules: a mercenary's skills at level 1 with no points after
  `/level mercenary 20`, kills filling PXP, Clean Hit cast on monsters (probe `skillUse(slot)`, an F-key press on the
  current target) until level 2 with the hits landing, the PXP cost at level 6, skill EXP and PXP over a relog. About
  2 minutes. It rebuilds the character, so it runs only on `--char` (default VSixTest) and refuses any other.
- `trial-offer-v6` (v6): a chaotic's death and revival, no trial offer (the profile has it off); `--on` for a server with `FLYFF__GAMEPLAY__KARMA_TRIAL=true`.
- `trial-v6` (v6, **needs that switch on**): the karma trial with VSixTest: karma -2050, a death by a Criminal Luia on Kebaras (GM `/kill`
  lands only part of a player's HP), the offer after the revival (probe `features.trial()`), Yes, one 8 h stat timer
  and its 7 % cut in the own numbers, a relog, no second offer, `/RemoveBuff` ends the timer: -2050 + 2000 = -50, the
  stat back, no offer to a semi-chaotic. About 2 minutes.
- `bounty-v6` (v6): the bounty board with **two players** (the `pk-karma-v6` setup): the partner kills VSixTest; VSixTest at
  the Guardian Master (Flaris) sets 10 000 on the partner through the real input window (`type`, Yes, the lapse warning
  OK: 11 000 paid), opens the board (the partner listed), locates the partner (probe `features.bountyLocate(row)` = the
  double click; Yes: 1 000 penya, "same world"), kills the now chaotic partner: a P.K Reward lies there, the payout notice
  reaches the chat, the reward (picked up after the partner revives: the corpse takes the click) pays the bounty, the
  board is empty. About 3 minutes. Deposits add up over runs (a bounty never paid stays on the board).
- `teleport-back` (v6 accounts, any version's bug): VSixTest teleports out of the partner's view and back after 0 / 300 / 700 /
  1500 ms (`--gaps`); the partner's client must show it where it stands. About 1 minute.
- `pk-ctrl-hidden` (v6, two players): one Ctrl click keeps attacking with Ctrl released; the fight goes on in a hidden tab
  whose page draws no frames. About 1 minute.
- `pk-arena-v6` (v6, two players): the client's attack gate in the Saint Morning arena (Ctrl), for a Vagrant and for a party member, and the
  party colour of a name (pictures `pk-arena-alone`, `pk-arena-party`). About 40 s.
- `pk-extras-v6` (v6): the extras of the karma PK system with **two players** (the `pk-karma-v6` setup): the PK session on both
  clients and the hit back without Ctrl, "automatic P.K", a dropped connection (10 s in the world), a duel outside the
  towns and its fame, no first strike for 10 s after a duel, a kill 80+ levels apart, the Scroll of Forgiveness, the
  10 s logout. Shots `pk-flag`, `pk-options`. Probes `features.pkEnemies()`, `features.attackable(id)`. About 5 minutes.
- `stat-cooldown-v6` (v6): each `+` of the character window asks its own question and prints the 2006 line; the cooldown radar of a food on the
  taskbar moves and goes away. About 16 s. It puts a Biscuit on F1 of VSixTest.
- `durability-v6` (v6): the shown attack at 100 and 40 %, the smith's menu, the repair window with a real drag, the tooltip line. About 20 s. The rules
  are the bot test `tests/tests/v6_durability.rs`.
- `collector-v6` (v6): a MineCatcher by GM command, killed; the tool in the hand, the click on the corpse, the motion, one Mineral a second, the effect and
  the shrinking (shots), walking ends it. The rules are the bot test `tests/tests/v6_collector.rs`.
- `select-tooltip` (both versions): the tooltip of the character selection, the name in colour and the stats. Looks only.
- `click-target` (both versions): a click on a second monster during the auto-attack (v6: selected, the attack stops; V15: queued), and the battle music (v6: plays; V15: off by default). About 30 s.
- `cast-times` (v6): a Heap Up in the real client: the moments of the client's and the server's effect, and a picture during the cast. Rebuilds the character. About 20 s.
- `target-buffs` (v6; V15 with `--none`): Holy Cross on a Giant Aibatt, the icon under the target bar. Rebuilds the character. About 30 s.
- `guard-chaotic-v6` (v6): a guard by GM command: a normal character cannot hit it, a chaotic one (karma -2050) can. About 25 s.
- `bank-v6` (v6): the bank's password windows, refusals, the bank beside the inventory, 100 penya in. VSixTest fetches a fresh character that the scenario makes and deletes on
  PkVictim's account (its password is still "0000"). About 40 s.
- `beauty-v6` (v6; on V15 it checks that V15's window and price are as before): the 2006 hair shop at Iske: every style's price, the colour bars, two purchases, saved after a relog. Changes VSixTest's hair colour. About 25 s.
- `create-char-v6` (v6, **with `FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/pk-account.txt`**): the 2006 character creation; makes a character and deletes it again. It refuses
  an account with a character it does not know: the account of VSixTest also holds the user's own one. About 20 s.
- `guild-ranking-v6` (v6): the banker's three ranking entries and their windows. Makes a guild and disbands it. About 45 s.
- `playerbots-window-v6` (v6, needs the user's bots running): the Playerbots window (a custom addition): the client learns the bots, a summoned bot, the player menu's "Playerbot", the four lists, Follow, the applet registry, the start menu entry. About 60 s.
- `guild-v6` (v6): the 2006 guild windows with two players, the guild bank and the PXP contribution. Makes a guild and disbands it. About 40 s.
- `help-v6` (v6; on V15 all but the first topic, which V15's data lacks): the help, FAQ and tip windows, the quest marks over Heron and Juria (shots), the EXP bar after a change of world. About 25 s.
- `options-v6` (v6): the 2006 options window, every switch by a click (the privacy rows against the server's settings), the volume sliders, the old and new
  mouse interface, the monster name key. About 30 s.
- `piercing-v6` (v6): the 2006 piercing window with real drags, the price, the question, one socket. Empties the bag of VSixTest. About 20 s.
- `vendor-v6` (v6): the player shop with two players: price window, chat, a visitor who buys one biscuit. Empties the bag of VSixTest. About 25 s.
- `quest-window-v6` (v6): the 2006 quest window with quests 500, 4001, 54 and 70 by GM command (begun and removed again on VSixTest): size, chapters,
  karma lines, hidden rewards, Remove. About 25 s. The strike-through is for the eye (shot `2006-quest-items`).
- `pk-karma-v6` (v6): the karma PK system with **two players**: VSixTest and the partner account `pkvictim`
  (character PkVictim; `.dev-v6/pk-account.txt`, made with `flyff account create pkvictim`). The partner gets admin
  rights for its setup through the server CLI (`account set-auth`) and plays as a normal player (staff drop nothing).
  Checks: with `events.pk` switched off live (admin API) a Ctrl attack lands nothing and costs no karma; then, PK
  on again, the first PK hit (Ctrl held) costs 50 karma, the kill makes it -2050 (ColdHearted) and VSixTest sees it;
  VSixTest revives in Madrigal; VSixTest kills the chaotic partner without Ctrl, the partner drops 20 % of its penya
  as a gold seed and VSixTest gains the grade gap (+4); the partner revives on Kebaras (world 2); karma -500 recovers
  1 per 6 s. Both end at karma 0. About 2 minutes. Staff characters start invincible (`/noundying` first).
  Scenario API for this: `h.admin(method, path, body)` calls the admin API as the harness account (changes carry
  the `X-Flyff-Admin: 1` header); `h.second({ file, name })` logs a second player in (its own browser context; creates the
  character when missing), `h.as2(fn)` runs harness calls as that player, `h.closeSecond()` logs it out.
- `kebaras-quests-v6 [--kills N]` (v6): Heron's quests on Kebaras (`PropQuest-DungeonandPK.inc` 4000-4037) with
  VSixTest (level 27-31; refuses any other character): what Heron offers by karma (0: the key quest 4035 only; -2050:
  4001 "+2000" and 4035; -50: 4018 "back to 0" and 4035), 4001 played out (200 Criminal MrPumpkin by `/aroundkill`,
  karma +2000), 4018 (50 kills, karma set to 0), 4035 (Beads of Sin picked up from their ground spawn west of the camp,
  the rest by `/ci`, listed in `topUps`; 30 Beads taken, a Key of Kebaras Island given) and the Flaris warp ctrl with
  the key (world 1, the key eaten). About 12 minutes; `--kills N` caps the kill goals (dialog check only).
- `level-cap-v6 [--char VSixTest]` (v6): the 15 / 60 / 120 caps of Vagrant, first and second job with `/addexp` (fork GM
  command: `AddExperience(n)` without the rate) past each cap: the level stays, no EXP; at 120 the PXP still fills
  (developer decision: a Clean Hit spends one, `/addexp` refills it); kills at 120 give no EXP.
  About 1 minute; only on `--char`.
- `npc-talk <npc key> [answer:X|link:X|key:X|quest:N|next|close]... [--quests 41,42] [--items DEFINE,id]`: one NPC
  dialog step by step, with the dialog, the New / Current Quest lists (`id=title`), the quest states, job, gold and
  item counts after each click; `quest:N` clicks quest N in either list. For exploring
  dialog-driven chains before writing a scenario.
- `jobchange-mercenary`: the retail Mercenary job-change quest chain through the real NPC dialogs (needs
  `features.fast_jobchange = false`, as in `profiles/retail-v15`); resets the character to a level 15 vagrant first.
  NPC dialogs are driven with `d.features.npcMenuRun(0, npcId)`, `d.features.dialog()` and
  `d.features.dialogAct({ kind: 'answer' | 'key' | 'quest' | 'link' | 'next', ... })`.

## Quests

- `node tools/agent/quest-audit.mjs` checks all 585 quests against the exported game data (`gamedata.mjs` runs
  `flyff export gamedata-json` once into `.dev/agent/gamedata`; delete that folder after data changes) and the live
  server (where NPCs stand, which monsters spawn, monster `DropItem`s, shops). Errors = the quest cannot work (a giver
  or end NPC placed nowhere, a kill target that never spawns); warnings = unproven (an item with no known source).
  On v6: `FLYFF_URL=http://127.0.0.1:18089 FLYFF_DEV_HOME=.dev-v6 FLYFF_AGENT_ACCOUNT_FILE=.dev-v6/test-account.txt
  node tools/agent/quest-audit.mjs --data .dev-v6/agent/gamedata` (196 quests). It does not know ground spawns: the
  Beads of Sin of 4034 / 4035 lie on Kebaras (`WdKebaras.rgn`) though the audit warns "no source".
  Report: `.dev/agent/quest-audit.json`.
- `scenario quest-run <id> [--job J --level N] [--keep] [--real] [--full-drops]`: plays one quest from its propQuest definition
  through the real dialogs (begin at the giver, kills with `/aroundkill` + `loot`, quest drops, patrol, hand-in) and
  reports `pass`, `pass-with-gm` (a GM stand-in was needed, listed in `gmHelp`) or the failure. The setup resets the
  character (`/level`, `/RemoveAllQuest`, `/InvenClear`, a Wooden Sword equipped) and completes the previous quests.
  Quest drops (1-10 %, not scaled by `/rates`) are farmed until the first real piece, which proves the drop path, and
  the rest comes by `/ci` (listed in `topUps`; the verdict stays `pass`). `--full-drops` farms every piece.
- `scenario jobchange-second <first quest>`: a whole second job chain plus the job change (163 Knight, 168 Blade,
  57 Jester, 62 Ranger, 173 Billposter, 178 Ringmaster, 183 Psykeeper, 188 Elementor).
- `scenario master-change [--hero] [--job Knight] [--drop 10] [--rounds N] [--gm-items]`: the master change (quest
  5022; `--hero`: the hero change, quest 5023, from the master at 120, gems from Meteonyker and Cyclops X) at 120: farms the
  10 Rincruets and 5 Popshifts from real Muffrins and Popcranks (drop rate x10 unless `--drop 1`; only the gems are
  picked up, by teleporting next to each), reaches 99.99% EXP at EXP rate x1000, plays 5022 with `quest-run --keep`
  and checks job, level 60, stats 15, 118 GP and the gems taken. `/rates` refuses values above 1000 without a reply.
- `scenario quest-batch <ids…> | --audit [--levels 1-60] [--limit N] [--resume]`: many quests, verdicts kept in
  `.dev/agent/quest-batch.json` after each one.
- v6 profile (`FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt`):
  `scenario dice-upgrade [--attempts 40]` (power-dice refine and element cards through the upgrade cursor) and
  `scenario dice-piercing [--attempts 40]` (Die 8 / 10 through the piercing window: probe `piercingWindow()`,
  `piercingPlace(slot, objId)` = a drop from the bag, `piercingOk()` = OK and the confirm box's OK).
  `scenario early-death [--levels 1,8,13,20]`: the pre-v8/v9 death penalty and revival HP by level (lodestar and
  Resurrection scroll; EXP from passive monsters spawned with `/cn` at EXP rate x1000). The first standing
  regeneration can land in the revival's tick, so the HP is checked with and without the next HP step.
  `scenario monster-speed [--monster MI_AIBATT1] [--speed 0.075] [--version 6] [--trace]`: the monster speed model
  (v6: full speed, no factors; V15: half, x2 chase, x2.66 home) timed from positions while a `/cn` monster strolls,
  chases (one blow at STR 1, then a 15 m teleport) and walks home (drawn away by 20 m teleports until it gives up,
  then watched from halfway). Start it in an open field (e.g. `gm teleport 1 6980 3350`): a monster nobody sees
  stops thinking, and the chase click sometimes does not engage (a note, not a failure).
  `scenario vendor-early [--cost 60]`: the pre-v8 shop window as the owner (`APP_VENDOREX` from the start menu, 30
  Wooden Swords into the 30 slots through the price window, which must start at the NPC price; OK opens and Cancel
  closes without a box). Probe hook `vendorPlace(slot, objId)` = a bag item dropped on a free shop slot.
- Probe helpers these use: `d.features.dialog()` now has `newQuestIds` / `currentQuestIds`; `d.features.inventoryUse(slot)`
  is a bag double-click (equip, use) without pixel hunting.
- GM `/teleport <world> <x> <y> <z>` (fork extension) keeps the height; `goto` uses it for NPCs on structures (the hero
  altars), which the plain teleport puts 70 m below.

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

Game rules are tested faster without a browser: `tests/` (`cargo test --profile fasttest -p flyff-e2e`).
