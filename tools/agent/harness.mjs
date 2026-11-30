#!/usr/bin/env node
// Agent harness for FlyffRewriteRust (fork-only). One long-lived headless browser session (the daemon) that an agent drives
// with short CLI calls; every answer is JSON read from `window.__flyffDebug` instead of pixels. Screenshots only on request.
//
//   node tools/agent/harness.mjs <command> [args] [--flags]      (the daemon starts on the first call)
//
// Commands: status | login [--slot N] [--account A --password P] | relog | reload | labels [--grep re] | state [--near N] | store <name> | stores
//           chat <text> | key <Key> [Key...] | eval <js expression> | shot [name] [--nohud] | console [N] [--errors]
//           sends [N] | serverlog [N] [--grep re] | wait <ms> | scenario <name> | scenarios | stop
// Env: FLYFF_URL (http://127.0.0.1:5173), FLYFF_AGENT_PORT (5199), FLYFF_AGENT_HEADED=1, FLYFF_AGENT_BROWSER (msedge|chrome)

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..', '..');
const DEV = join(REPO, '.dev');
const SHOTS = join(DEV, 'agent', 'shots');
const BASE = (process.env.FLYFF_URL ?? 'http://127.0.0.1:5173').replace(/\/$/, '');
const PORT = Number(process.env.FLYFF_AGENT_PORT ?? 5199);
const VIEWPORT = { width: 1280, height: 800 };

// ---- CLI -----------------------------------------------------------------------------------------------------------

function parseArgs(argv) {
  const pos = [];
  const flags = {};
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a.startsWith('--')) {
      const k = a.slice(2);
      const next = argv[i + 1];
      if (next !== undefined && !next.startsWith('--')) {
        flags[k] = next;
        i += 1;
      } else flags[k] = true;
    } else pos.push(a);
  }
  return { pos, flags };
}

async function call(cmd, args) {
  const res = await fetch(`http://127.0.0.1:${PORT}/cmd`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ cmd, args }),
  });
  return res.json();
}

async function daemonUp() {
  try {
    const r = await fetch(`http://127.0.0.1:${PORT}/ping`, { signal: AbortSignal.timeout(1000) });
    return r.ok;
  } catch {
    return false;
  }
}

async function cli() {
  const [cmd = 'status', ...rest] = process.argv.slice(2);
  if (cmd === 'serve') return serve();
  if (!(await daemonUp())) {
    if (cmd === 'stop') return print({ ok: true, note: 'daemon was not running' });
    const child = spawn(process.execPath, [fileURLToPath(import.meta.url), 'serve'], {
      detached: true,
      stdio: 'ignore',
      env: process.env,
      windowsHide: true,
    });
    child.unref();
    const until = Date.now() + 30_000;
    while (!(await daemonUp())) {
      if (Date.now() > until) return print({ ok: false, error: 'daemon did not start (try: node tools/agent/harness.mjs serve)' }, 1);
      await sleep(300);
    }
  }
  const out = await call(cmd, parseArgs(rest));
  print(out, out.ok === false ? 1 : 0);
}

function print(v, code = 0) {
  process.stdout.write(`${JSON.stringify(v, null, 2)}\n`);
  process.exitCode = code;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- daemon --------------------------------------------------------------------------------------------------------

async function serve() {
  const { chromium } = await import('playwright-core');
  const channel = process.env.FLYFF_AGENT_BROWSER ?? 'msedge';
  const browser = await chromium.launch({
    channel,
    headless: process.env.FLYFF_AGENT_HEADED !== '1',
    // WebGL2 on the real GPU in headless mode (falls back to SwiftShader when there is none)
    args: ['--use-angle=d3d11', '--ignore-gpu-blocklist', '--enable-unsafe-swiftshader'],
  });
  let context;
  let page;
  const consoleBuf = [];

  async function openPage() {
    if (context) await context.close().catch(() => {});
    context = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: 1 });
    page = await context.newPage();
    page.on('console', (m) => pushConsole(m.type(), m.text()));
    page.on('pageerror', (e) => pushConsole('pageerror', String(e?.stack ?? e)));
    // `/index.html`: the Vite dev proxy forwards `/?e2e=1` to the Rust server (only a bare `/` is served by Vite)
    await page.goto(`${BASE}/index.html?e2e=1`, { waitUntil: 'domcontentloaded' });
    await waitFor(() => page.evaluate(() => typeof window.__flyffDebug?.state === 'function'), 30_000, 'probe');
  }
  function pushConsole(type, text) {
    consoleBuf.push({ t: new Date().toISOString().slice(11, 23), type, text: text.slice(0, 2000) });
    if (consoleBuf.length > 500) consoleBuf.splice(0, consoleBuf.length - 500);
  }

  async function waitFor(fn, ms, what) {
    const until = Date.now() + ms;
    for (;;) {
      if (await fn().catch(() => false)) return;
      if (Date.now() > until) throw new Error(`timeout waiting for ${what}`);
      await sleep(200);
    }
  }
  const probe = (fn, arg) => page.evaluate(fn, arg);
  /** The control `name` (`WIDC_*`) in a visible window; `app` narrows it to one window (`data-app`). */
  const ctrlLocator = (name, app) => {
    if (!name) throw new Error('control name (WIDC_*) required; `ui` lists them');
    const wnd = app ? `.wnd[data-app="${app}"]` : '.wnd:not([data-visible="false"])';
    // the same WIDC name can exist on several tab pages: only the visible one counts
    return page.locator(`${wnd} .ctrl[data-name="${name}"]:not([data-visible="false"])`).filter({ visible: true }).last();
  };
  const gameState = () => probe(() => window.__flyffDebug.state());

  /** Assets idle for 1 s (models, textures and lands requested by the new world are loaded). */
  async function settle(ms = 60_000) {
    let quietSince = 0;
    await waitFor(
      async () => {
        const a = await probe(() => window.__flyffDebug.assets());
        const busy = a.inflight > 0 || a.queued > 0;
        if (busy) quietSince = 0;
        else if (quietSince === 0) quietSince = Date.now();
        return quietSince !== 0 && Date.now() - quietSince > 1000;
      },
      ms,
      'assets to settle',
    );
  }

  function testAccount() {
    const f = join(DEV, process.env.FLYFF_AGENT_ACCOUNT_FILE ?? 'agent-account.txt');
    if (!existsSync(f)) return {};
    const txt = readFileSync(f, 'utf8');
    return {
      account: /user:\s*(\S+)/.exec(txt)?.[1],
      password: /password:\s*(\S+)/.exec(txt)?.[1],
    };
  }

  // ---- commands (also the API of scenarios: `h.login()`, `h.state()`, ...) ----

  const h = {
    async status() {
      return {
        url: page.url(),
        state: await gameState(),
        net: await probe(() => window.__flyffDebug.net()),
        session: await probe(() => window.__flyffDebug.session()),
      };
    },

    async login({ flags = {} } = {}) {
      const def = testAccount();
      const account = flags.account ?? def.account;
      const password = flags.password ?? def.password;
      const slot = Number(flags.slot ?? 0);
      if (!account || !password) throw new Error('no credentials: pass --account/--password or create .dev/agent-account.txt');
      if ((await gameState()) === 'InGame' && !flags.force) return { note: 'already in game', ...(await h.state()) };
      await waitFor(async () => ['Title', 'Login', 'Boot'].includes(await gameState()) || true, 1000, 'title');
      await probe(([a, p]) => window.__flyffDebug.test.login(a, p, true), [account, password]);
      await waitFor(async () => (await gameState()) === 'CharSelect', 30_000, 'character select');
      const chars = (await probe(() => window.__flyffDebug.session())).characters;
      if (chars.length === 0) return { state: 'CharSelect', note: 'the account has no character: run `newchar --name X`, then `login`' };
      const useSlot = flags.slot !== undefined ? slot : chars[0].slot;
      await probe((s) => window.__flyffDebug.test.enterWorld(s), useSlot);
      await waitFor(async () => (await gameState()) === 'InGame', 60_000, 'InGame');
      await settle();
      return h.state();
    },

    /** A fresh page (empty session storage) and a new login: what a player sees after logging out and in again. */
    async relog(args = {}) {
      await openPage();
      return h.login(args);
    },

    async state({ flags = {} } = {}) {
      const near = Number(flags.near ?? 12);
      return probe((n) => {
        const d = window.__flyffDebug;
        const self = d.self();
        const st = d.agent?.store('self');
        const dist = (p) => (self ? Math.hypot(p[0] - self.pos[0], p[2] - self.pos[2]) : 0);
        const feats = d.features ?? {};
        return {
          state: d.state(),
          self,
          stats: st && {
            level: st.level,
            base: st.base,
            statPoints: st.statPoints,
            skillPoints: st.skillPoints,
            gold: st.gold,
            hp: [st.hp, st.maxHp],
            mp: [st.mp, st.maxMp],
            fp: [st.fp, st.maxFp],
            worldId: st.worldId,
          },
          near: d
            .entities()
            .filter((e) => !self || e.objId !== self.objId)
            .map((e) => ({ id: e.objId, kind: e.kind, name: e.name, dist: Math.round(dist(e.pos)) }))
            .sort((a, b) => a.dist - b.dist)
            .slice(0, n),
          windows: [...document.querySelectorAll('.wnd')]
            .filter((w) => w.dataset.visible !== 'false')
            .map((w) => w.getAttribute('aria-label') || `app ${w.dataset.app}`),
          chat: (feats.chatLines?.() ?? d.chat()).slice(-8),
          hud: feats.hudMessages?.()?.slice?.(-5),
          net: { connected: d.net().connected, rttMs: Math.round(d.net().rttMs) },
          render: d.render?.(),
        };
      }, near);
    },

    /**
     * The visible windows and their controls by the original control names (`WIDC_*` of resdata.inc), with the text of
     * edit boxes and statics. `--all` includes unnamed controls.
     */
    async ui({ flags = {} } = {}) {
      return probe((all) => {
        const vis = (e) => e.dataset.visible !== 'false';
        return [...document.querySelectorAll('.wnd')].filter(vis).map((w) => ({
          app: Number(w.dataset.app),
          title: w.getAttribute('aria-label'),
          focused: w.dataset.focused === 'true',
          // message boxes and other windows without named controls: their visible text
          ...(w.querySelector('.ctrl[data-name]:not([data-visible="false"])')
            ? {}
            : { text: (w.innerText ?? '').replace(w.getAttribute('aria-label') ?? '', '').trim().slice(0, 300) }),
          controls: [...w.querySelectorAll('.ctrl')]
            // a control of a hidden tab page (`.wnd-page[data-visible=false]`) or hidden itself is left out
            .filter((c) => !c.closest('[data-visible="false"]') && (all || c.dataset.name))
            .map((c) => {
              const input = c.querySelector('input,textarea');
              const btn = c.querySelector('[role=button],[role=checkbox],[role=radio]');
              const text = (input ? input.value : c.textContent ?? '').trim();
              return {
                name: c.dataset.name || undefined,
                id: Number(c.dataset.id),
                wtype: Number(c.dataset.wtype),
                ...(input ? { input: input.type } : {}),
                ...(btn?.getAttribute('aria-disabled') === 'true' ? { disabled: true } : {}),
                ...(btn?.getAttribute('aria-checked') === 'true' || btn?.dataset.checked === 'true' ? { checked: true } : {}),
                ...(text ? { text: text.slice(0, 120) } : {}),
              };
            }),
        }));
      }, Boolean(flags.all));
    },

    /**
     * The visible sliders (the bar / knob pictures of the option tabs: `WndVolumeBar.tga` + `ButtSpin.tga`) in screen coordinates, in
     * page order, with the knob's position as a 0..1 fraction of the bar.
     */
    async sliders() {
      return probe(() => {
        const box = (e) => e.getBoundingClientRect();
        const shown = (e) => !e.closest('[data-visible="false"]') && box(e).width > 0;
        const of = (re) => [...document.querySelectorAll('.wnd-page [style]')].filter((e) => re.test(e.getAttribute('style')) && shown(e));
        const bars = of(/wndvolumebar/i);
        const knobs = of(/buttspin/i);
        return bars.map((b, i) => {
          const r = box(b);
          const k = knobs[i] ? box(knobs[i]) : null;
          return {
            index: i,
            bar: { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) },
            knobX: k ? Math.round(k.x) : null,
            at: k ? Math.round(((k.x - r.x) / Math.max(1, r.width - 16)) * 100) / 100 : null,
          };
        });
      });
    },

    /** Drags slider `index` (see `sliders`) with the mouse to `fraction` of its bar (0 = left end, 1 = right end); `--click` presses the bar instead. */
    async slide({ pos, flags = {} }) {
      const list = await h.sliders();
      const s = list[Number(pos[0])];
      if (!s || s.knobX === null) throw new Error(`no visible slider ${pos[0]} (${list.length} visible)`);
      const f = Math.min(1, Math.max(0, Number(pos[1] ?? 1)));
      const y = s.bar.y + s.bar.h / 2;
      // the pointer like a player's: 0 = the left end of the bar, 1 = the right end
      const tx = s.bar.x + 2 + f * (s.bar.w - 4);
      if (flags.click) {
        await page.mouse.click(tx, y);
      } else {
        await page.mouse.move(s.knobX + 8, y);
        await page.mouse.down();
        await page.mouse.move(tx, y, { steps: 8 });
        await page.mouse.up();
      }
      await sleep(300);
      return (await h.sliders())[Number(pos[0])];
    },

    /** A raw mouse click at screen coordinates (`--right`, `--double`), for things drawn without a DOM handle. */
    async mouse({ pos, flags = {} }) {
      const [x, y] = pos.map(Number);
      await page.mouse.click(x, y, { button: flags.right ? 'right' : 'left', clickCount: flags.double ? 2 : 1 });
      await sleep(Number(flags.wait ?? 300));
      return { clicked: [x, y] };
    },

    /** Selects a tab by its label (`tab "Game / Audio"`) with a real click. */
    async tab({ pos }) {
      const name = pos.join(' ');
      // the tab list lies over its captions and hit-tests the click itself (like `CWndTabCtrl`): a real click at the caption's position
      await page.getByRole('tab', { name, exact: true }).filter({ visible: true }).last().click({ force: true });
      await sleep(300);
      return { tab: name, ui: await h.ui() };
    },

    /** Opens a window through the applet registry like the start menu (`applet APP_OPTIONEX`), so its controller runs. */
    async applet({ pos }) {
      const ok = await probe((a) => {
        const d = window.__flyffDebug;
        const id = /^\d+$/.test(a) ? Number(a) : d.ui?.catalog()[a]?.id;
        // the start menu toggles: a window that is already open stays open
        if (id !== undefined && document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`)) return true;
        return d.agent?.openApplet(id ?? a);
      }, pos[0]);
      if (!ok) throw new Error(`could not open ${pos[0]} (unknown APP name, or the UI is not up)`);
      await sleep(400);
      return { opened: pos[0], ui: await h.ui() };
    },

    /** Clicks a control by its `WIDC_*` name (in the window `--app N`, else the topmost visible one that has it). */
    async click({ pos, flags = {} }) {
      const loc = ctrlLocator(pos[0], flags.app);
      const inner = loc.locator('[role=button],[role=checkbox],[role=radio],input,textarea').first();
      const target = (await inner.count()) > 0 ? inner : loc;
      // a real mouse click at the control: the UI hit-tests windows itself (`isPickupSpace`), so a sprite layer lying over a control
      // in the DOM does not take the click from a player; skip Playwright's "another element is on top" check
      await target.click({ clickCount: flags.double ? 2 : 1, force: true });
      await sleep(Number(flags.wait ?? 300));
      return { clicked: pos[0], ui: await h.ui() };
    },

    /** Replaces the text of an edit control by its `WIDC_*` name. */
    async type({ pos, flags = {} }) {
      const input = ctrlLocator(pos[0], flags.app).locator('input,textarea').first();
      await input.click();
      await input.press('Control+A');
      await page.keyboard.type(pos.slice(1).join(' '), { delay: 5 });
      return { typed: pos[0] };
    },

    /** Creates a character in the first free slot (`--name`, default `Agent<n>`), with bank PIN `--pin` (default 1234; the game rejects 0000). */
    async newchar({ flags = {} } = {}) {
      if ((await gameState()) !== 'CharSelect') throw new Error('go to character select first (login stops there when the account has no character)');
      const name = String(flags.name ?? `Agent${Date.now() % 10000}`);
      await h.click({ pos: ['WIDC_CREATE'], flags: { wait: 800 } });
      const created = await h.ui();
      const edits = created.flatMap((w) => w.controls.filter((c) => c.input).map((c) => c.name));
      await h.type({ pos: [edits[0], name] });
      for (const pin of edits.slice(1)) await h.type({ pos: [pin, String(flags.pin ?? '1234')] });
      await h.click({ pos: ['WIDC_OK'], flags: { wait: 1500 } });
      const box = (await h.ui()).find((w) => w.app === 500);
      if (box) throw new Error(`character creation refused: ${box.text}`);
      return { name, session: await probe(() => window.__flyffDebug.session()) };
    },

    /** The texts the overlay drew last frame (names, `[structure]` lines, balloons) with screen positions; `--grep re` filters. */
    async labels({ flags = {} } = {}) {
      await probe(() => window.__flyffDebug.overlay?.texts()); // the first call switches the recording on
      await sleep(250);
      let texts = await probe(() => window.__flyffDebug.overlay?.texts() ?? []);
      if (flags.grep) texts = texts.filter((t) => new RegExp(flags.grep, 'i').test(t.text));
      return texts.map((t) => ({ text: t.text, x: Math.round(t.x), y: Math.round(t.y) }));
    },

    /** Reloads the page and waits for the resumed session (what a player gets after F5). */
    async reload() {
      await page.reload({ waitUntil: 'domcontentloaded' });
      await waitFor(() => page.evaluate(() => typeof window.__flyffDebug?.state === 'function'), 30_000, 'probe');
      await waitFor(async () => (await gameState()) === 'InGame', 60_000, 'InGame after reload');
      await settle();
      return h.state();
    },

    async stores() {
      return probe(() => window.__flyffDebug.agent?.stores() ?? 'agent probe missing (dev build or ?e2e=1 needed)');
    },
    async store({ pos }) {
      return probe((n) => window.__flyffDebug.agent?.store(n), pos[0]);
    },

    /** Types a chat line (also GM commands, e.g. `/teleport 1 6968 3328`) like a player: Enter, text, Enter. */
    async chat({ pos }) {
      const text = pos.join(' ');
      await page.keyboard.press('Enter');
      await sleep(150);
      await page.keyboard.type(text, { delay: 5 });
      await page.keyboard.press('Enter');
      await sleep(800);
      return { sent: text, chat: (await h.state()).chat };
    },

    /** A GM command without its slash (`gm stat str 30`); Git Bash on Windows rewrites a leading `/` into a path. */
    async gm({ pos }) {
      const count = () => probe(() => window.__flyffDebug.chat().length);
      const before = await count();
      const res = await h.chat({ pos: [`/${pos.join(' ')}`] });
      const replies = await probe((n) => window.__flyffDebug.chat().slice(n), before);
      return { sent: res.sent, replies: replies.map((r) => r.text ?? r) };
    },

    async key({ pos, flags = {} }) {
      for (const k of pos) {
        if (flags.hold) {
          await page.keyboard.down(k);
          await sleep(Number(flags.hold));
          await page.keyboard.up(k);
        } else await page.keyboard.press(k);
        await sleep(100);
      }
      return { pressed: pos };
    },

    async eval({ pos }) {
      const expr = pos.join(' ');
      return page.evaluate(`(async () => { const d = window.__flyffDebug; return (${expr}); })()`);
    },

    async shot({ pos, flags = {} }) {
      mkdirSync(SHOTS, { recursive: true });
      const name = `${new Date().toISOString().replace(/[:.]/g, '-')}${pos[0] ? `-${pos[0]}` : ''}.png`;
      const file = join(SHOTS, name);
      if (flags.nohud) await probe(() => window.__flyffDebug.test.hideHud(true));
      await page.screenshot({ path: file });
      if (flags.nohud) await probe(() => window.__flyffDebug.test.hideHud(false));
      return { file };
    },

    async console({ pos, flags = {} }) {
      const n = Number(pos[0] ?? 30);
      const rows = flags.errors ? consoleBuf.filter((r) => r.type === 'error' || r.type === 'pageerror') : consoleBuf;
      return rows.slice(-n);
    },

    async sends({ pos }) {
      return probe((n) => window.__flyffDebug.test.sentLog(n), Number(pos[0] ?? 10));
    },

    /** The tail of the server log written by the launcher (`.dev-server.log`, UTF-8 or UTF-16). */
    async serverlog({ pos, flags = {} }) {
      const f = process.env.FLYFF_SERVER_LOG ?? join(REPO, '.dev-server.log');
      if (!existsSync(f)) return { error: `no server log at ${f}` };
      const raw = readFileSync(f);
      const txt = raw[0] === 0xff && raw[1] === 0xfe ? raw.toString('utf16le') : raw.toString('utf8');
      // eslint-disable-next-line no-control-regex
      let lines = txt.replace(/\x1b\[[0-9;]*m/g, '').split(/\r?\n/).filter(Boolean);
      if (flags.grep) lines = lines.filter((l) => new RegExp(flags.grep, 'i').test(l));
      return lines.slice(-Number(pos[0] ?? 40));
    },

    async wait({ pos }) {
      await sleep(Number(pos[0] ?? 1000));
      return { waited: Number(pos[0] ?? 1000) };
    },

    async scenarios() {
      return readdirSync(join(HERE, 'scenarios')).filter((f) => f.endsWith('.mjs')).map((f) => f.slice(0, -4));
    },
    async scenario({ pos }) {
      const file = join(HERE, 'scenarios', `${pos[0]}.mjs`);
      if (!existsSync(file)) throw new Error(`no scenario ${pos[0]}`);
      const mod = await import(`${pathToFileURL(file).href}?t=${Date.now()}`);
      const steps = [];
      const log = (msg, data) => steps.push(data === undefined ? msg : { msg, data });
      const started = Date.now();
      try {
        const result = await mod.default({ ...h, log, sleep, settle, page }, { pos: pos.slice(1) });
        return { scenario: pos[0], pass: true, ms: Date.now() - started, steps, result };
      } catch (e) {
        const shot = await h.shot({ pos: [`fail-${pos[0]}`] }).catch(() => null);
        return { scenario: pos[0], pass: false, ms: Date.now() - started, steps, error: String(e?.message ?? e), shot };
      }
    },

    async stop() {
      setTimeout(async () => {
        await browser.close().catch(() => {});
        process.exit(0);
      }, 50);
      return { stopping: true };
    },
  };

  await openPage();

  let queue = Promise.resolve();
  createServer((req, res) => {
    if (req.url === '/ping') return res.end('ok');
    let body = '';
    req.on('data', (c) => (body += c));
    req.on('end', () => {
      // one command at a time: the page is shared
      queue = queue.then(async () => {
        let out;
        try {
          const { cmd, args } = JSON.parse(body);
          const fn = h[cmd];
          out = fn ? { ok: true, cmd, result: await fn(args ?? { pos: [], flags: {} }) } : { ok: false, error: `unknown command ${cmd}` };
        } catch (e) {
          out = { ok: false, error: String(e?.message ?? e) };
        }
        res.setHeader('content-type', 'application/json');
        res.end(JSON.stringify(out));
      });
    });
  }).listen(PORT, '127.0.0.1');
}

cli().catch((e) => print({ ok: false, error: String(e?.stack ?? e) }, 1));
