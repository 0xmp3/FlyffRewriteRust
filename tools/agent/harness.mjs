#!/usr/bin/env node
// Agent harness for FlyffRewriteRust (fork-only). One long-lived headless browser session (the daemon) that an agent drives
// with short CLI calls; every answer is JSON read from `window.__flyffDebug` instead of pixels. Screenshots only on request.
//
//   node tools/agent/harness.mjs <command> [args] [--flags]      (the daemon starts on the first call)
//
// Commands: status | login [--slot N] [--account A --password P] | relog | reload | labels [--grep re] | state [--near N] | store <name> | stores
//           near [re] [--kind K] [--range m] | find <name> | goto <name> [--index N] | pick <objId> [--attack|--talk]
//           chat <text> | key <Key> [Key...] | eval <js expression> | shot [name] [--nohud] | console [N] [--errors]
//           sends [N] | serverlog [N] [--grep re] | wait <ms> | scenario <name> | scenarios | stop
//           events [N] [--since seq] [--kind send,chat] | hit <x> <y> | until <js expression> [--ms N]
// `click`, `mouse`, `key`, `tab`, `chat` and `gm` end when their effect is there and report it (`effects`); `--full` adds the window list.
// Env: FLYFF_URL (http://127.0.0.1:5173), FLYFF_AGENT_PORT (5199), FLYFF_AGENT_HEADED=1, FLYFF_AGENT_BROWSER (msedge|chrome)

import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { createServer, request as httpRequest } from 'node:http';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { CLOCK_INIT } from './clock.mjs';
import { graphicsCommands } from './graphics.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..', '..');
const DEV = join(REPO, '.dev');
const SHOTS = join(DEV, 'agent', 'shots');
const BASE = (process.env.FLYFF_URL ?? 'http://127.0.0.1:5173').replace(/\/$/, '');
const PORT = Number(process.env.FLYFF_AGENT_PORT ?? 5199);
// FLYFF_AGENT_VIEWPORT=WxH (e.g. 3840x2160) measures at another size; shots keep it
const VIEWPORT = (() => {
  const m = /^(\d+)x(\d+)$/.exec(process.env.FLYFF_AGENT_VIEWPORT ?? '');
  return m ? { width: Number(m[1]), height: Number(m[2]) } : { width: 1280, height: 800 };
})();
// FLYFF_AGENT_DPR=1.5 emulates a high-DPI screen (Windows 150 % on a 4K monitor): the viewport stays in CSS px, shots come out DPR times larger
const DPR = (() => {
  const v = Number(process.env.FLYFF_AGENT_DPR ?? 1);
  return Number.isFinite(v) && v > 0 ? v : 1;
})();
/**
 * The harness's own account (`user:` / `password:` lines in `.dev/<file>`). Never the user's: `agent-account.txt` is the account the user plays
 * on (RepackVee), and a second login kicks the first. `gfx-account.txt` is the test account `gfxtest` (made 2026-12-14 with the user's OK).
 */
const HARNESS_ACCOUNT_FILE = 'gfx-account.txt';
/** The account file in use (`FLYFF_AGENT_ACCOUNT_FILE` picks another one in `.dev`). */
const accountFileName = () => process.env.FLYFF_AGENT_ACCOUNT_FILE ?? HARNESS_ACCOUNT_FILE;
/** How long `applet` waits for its window to show (a window may open a frame or a server answer later). */
const APPLET_WAIT_MS = 2000;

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

// `node:http`, not `fetch`: fetch gives up after 5 minutes without response headers, and a scenario (a job change
// chain, a quest batch) runs much longer than that
function call(cmd, args) {
  const body = JSON.stringify({ cmd, args });
  return new Promise((resolve, reject) => {
    const req = httpRequest(
      { host: '127.0.0.1', port: PORT, path: '/cmd', method: 'POST', headers: { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body) } },
      (res) => {
        let data = '';
        res.setEncoding('utf8');
        res.on('data', (c) => (data += c));
        res.on('end', () => {
          try {
            resolve(JSON.parse(data));
          } catch (e) {
            reject(e);
          }
        });
      },
    );
    req.on('error', reject);
    req.end(body);
  });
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
  // the next command must start a new daemon, not reach the one that is closing
  if (cmd === 'stop') for (let i = 0; i < 100 && (await daemonUp()); i++) await sleep(100);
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
  let second = null; // the second player of `second()` / `as2()`: { context, page }
  let page;
  const consoleBuf = [];
  /** Scenarios that want every console line, not the last 500 (`h.onConsole`). */
  const consoleListeners = new Set();

  /**
   * A new page. `fresh`: in a new browser context too (empty HTTP cache, cookies and localStorage: a first visit);
   * otherwise in the same context, as a player's relog in the same browser (cache and localStorage kept, session
   * storage empty: the new page logs in anew, it does not resume). Measured 2026-12-16: a relog in a fresh context
   * downloads the client and every asset again.
   */
  async function openPage({ fresh = true, base = BASE } = {}) {
    if (fresh || !context) {
      if (context) await context.close().catch(() => {});
      context = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: DPR });
      await context.addInitScript(CLOCK_INIT); // `freeze` / `thaw` (clock.mjs)
    } else if (page) {
      await page.close().catch(() => {});
    }
    page = await context.newPage();
    page.setDefaultTimeout(8000);
    page.setDefaultNavigationTimeout(30_000);
    page.on('console', (m) => pushConsole(m.type(), m.text()));
    page.on('pageerror', (e) => pushConsole('pageerror', String(e?.stack ?? e)));
    // `/index.html`: the Vite dev proxy forwards `/?e2e=1` to the Rust server (only a bare `/` is served by Vite)
    await page.goto(`${base}/index.html?e2e=1`, { waitUntil: 'domcontentloaded' });
    await waitFor(() => page.evaluate(() => typeof window.__flyffDebug?.state === 'function'), 30_000, 'probe');
  }
  function pushConsole(type, text) {
    const row = { t: new Date().toISOString().slice(11, 23), type, text: text.slice(0, 2000) };
    consoleBuf.push(row);
    for (const fn of consoleListeners) fn(row);
    if (consoleBuf.length > 500) consoleBuf.splice(0, consoleBuf.length - 500);
  }

  async function waitFor(fn, ms, what) {
    const until = Date.now() + ms;
    for (;;) {
      if (await fn().catch(() => false)) return;
      if (Date.now() > until) throw new Error(`timeout waiting for ${what}`);
      await sleep(50);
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

  // ---- the event recorder of the page (web/src/debug/agentRecorder.ts): waiting for effects and reporting them ----

  /** What the last press was aimed at and hit (the failure report shows it). */
  let lastPress = null;
  const seqNow = () => probe(() => window.__flyffDebug.agent?.seq?.() ?? 0);
  const eventsSince = (since) => probe((s) => window.__flyffDebug.agent?.events?.(s) ?? [], since);
  /** Steady trickle that is no effect of a command: regeneration, the focus moving between windows. */
  const BACKGROUND = /^(hp|mp|fp) \d+ -> \d+$/;
  /** Events as short lines; the steps of one value in a row (`hp 10 -> 12`, `hp 12 -> 15`) become one. */
  function lines(events, n = 40) {
    const out = [];
    for (const e of events) {
      const v = e.kind === 'self' ? /^(\w+) (.+) -> (.+)$/.exec(e.text) : null;
      const prev = out[out.length - 1];
      if (v && prev?.key === v[1]) prev.text = `self: ${v[1]} ${prev.from} -> ${v[3]}`;
      else if (prev && prev.text === `${e.kind}: ${e.text}`) prev.n = (prev.n ?? 1) + 1;
      else out.push({ key: v?.[1], from: v?.[2], text: `${e.kind}: ${e.text}` });
    }
    return out.slice(-n).map((x) => (x.n ? `${x.text} (x${x.n})` : x.text));
  }
  /**
   * Runs `act`, then waits until its effect has come and nothing more followed for `quiet` ms, at most `max` ms in all. With `need` (a kind of event
   * or a function over the new events) the wait goes on until that came. Returns the events as lines.
   */
  async function withEffects(act, { max = 300, quiet = 120, need = null } = {}) {
    const since = await seqNow();
    await act();
    const from = Date.now();
    let events = [];
    let last = from;
    for (;;) {
      const now = await eventsSince(since);
      const real = now.filter((e) => e.kind !== 'focus' && !(e.kind === 'self' && BACKGROUND.test(e.text)));
      if (real.length !== events.length) {
        events = real;
        last = Date.now();
      }
      const came = need === null ? events.length > 0 : typeof need === 'function' ? need(events) : events.some((e) => e.kind === need);
      if ((came && Date.now() - last >= quiet) || Date.now() - from >= max) return lines(now);
      await sleep(25);
    }
  }
  /** The next frame was drawn (the picker and the hover state follow the pointer once per frame). */
  const nextFrame = () => probe(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(null)))));
  /** A press point of the entity that the client's own hit test gives to it; `{ ok: false, why }` otherwise. */
  const aimAt = (id) => probe((i) => window.__flyffDebug.agent.aimEntity(i), id);
  async function notePress(what, x, y) {
    lastPress = { what, hit: await probe(([a, b]) => window.__flyffDebug.agent?.hit?.(a, b)?.what ?? null, [x, y]).catch(() => null) };
    lastPress.at = [x, y];
  }
  /** Turns the camera (the left arrow, like a player) until `ok()` says so; false after a full turn. */
  async function turnUntil(ok, ms = 8000) {
    if (await ok()) return true;
    const until = Date.now() + ms;
    await page.keyboard.down('ArrowLeft');
    try {
      while (Date.now() < until) {
        await sleep(30);
        if (await ok()) return true;
      }
    } finally {
      await page.keyboard.up('ArrowLeft');
      await nextFrame();
    }
    return ok();
  }
  /** Waits for a condition over the page (checked on every frame), at most `ms`; returns whether it came. */
  const pageUntil = (fn, arg, ms) => page.waitForFunction(fn, arg, { polling: 'raf', timeout: ms }).then(() => true, () => false);

  /** Assets idle for half a second (models, textures and lands requested by the new world are loaded). */
  async function settle(ms = 60_000) {
    let quietSince = 0;
    await waitFor(
      async () => {
        const a = await probe(() => window.__flyffDebug.assets());
        const busy = a.inflight > 0 || a.queued > 0;
        if (busy) quietSince = 0;
        else if (quietSince === 0) quietSince = Date.now();
        return quietSince !== 0 && Date.now() - quietSince > 500;
      },
      ms,
      'assets to settle',
    );
  }

  function testAccount() {
    const f = join(DEV, accountFileName());
    if (!existsSync(f)) return {};
    const txt = readFileSync(f, 'utf8');
    return {
      account: /user:\s*(\S+)/.exec(txt)?.[1],
      password: /password:\s*(\S+)/.exec(txt)?.[1],
    };
  }

  // The admin API (`/admin/api/*`, through the Vite proxy) with a staff session of the harness account: the pwhash is
  // `md5(salt + password)` like the admin page sends it. The cookie is kept and renewed once on a 401.
  let adminCookie = null;
  const desyncs = [];
  async function adminLogin() {
    const { account, password } = testAccount();
    if (!account || !password) throw new Error(`admin API: no credentials in .dev/${accountFileName()} (the harness account, never the user's agent-account.txt)`);
    const boot = await fetch(`${BASE}/api/bootstrap`).then((r) => r.json());
    const salt = boot?.auth?.md5_salt || 'kikugalanet';
    const pwhash = createHash('md5').update(salt + password).digest('hex');
    const r = await fetch(`${BASE}/admin/api/session`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ kind: 'staff', account, pwhash }),
    });
    if (!r.ok) throw new Error(`admin sign-in: HTTP ${r.status} ${await r.text()}`);
    adminCookie = r.headers
      .getSetCookie()
      .map((c) => c.split(';')[0])
      .join('; ');
  }
  async function adminCall(method, path, body) {
    for (let attempt = 0; attempt < 2; attempt++) {
      // a loopback request acts as the owner (upstream's `admin.owner_loopback`, default on): no sign-in; a 401 signs in once
      if (!adminCookie && attempt === 1) await adminLogin();
      const r = await fetch(`${BASE}${path}`, {
        method,
        // changes need the admin page's marker header (a CSRF guard)
        headers: {
          ...(adminCookie ? { cookie: adminCookie } : {}),
          ...(method === 'GET' ? {} : { 'x-flyff-admin': '1' }),
          ...(body === undefined ? {} : { 'content-type': 'application/json' }),
        },
        ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      });
      if (r.status === 401 && attempt === 0) {
        adminCookie = null;
        continue;
      }
      if (!r.ok) throw new Error(`${method} ${path}: HTTP ${r.status} ${await r.text()}`);
      return r.json();
    }
  }
  const adminGet = (path) => adminCall('GET', path);

  /** Where the server of this profile writes its log: next to the account file's home for v6, the launcher's log for V15. */
  const serverLogFile = () => {
    if (process.env.FLYFF_SERVER_LOG) return process.env.FLYFF_SERVER_LOG;
    const home = dirname(join(DEV, process.env.FLYFF_AGENT_ACCOUNT_FILE ?? HARNESS_ACCOUNT_FILE));
    const own = join(home, 'serve.err.log');
    return existsSync(own) ? own : join(REPO, '.dev-server.log');
  };
  function serverLines() {
    const f = serverLogFile();
    if (!existsSync(f)) return null;
    const raw = readFileSync(f);
    const txt = raw[0] === 0xff && raw[1] === 0xfe ? raw.toString('utf16le') : raw.toString('utf8');
    // eslint-disable-next-line no-control-regex
    return txt.replace(/\x1b\[[0-9;]*m/g, '').split(/\r?\n/).filter(Boolean);
  }
  /** What one needs to understand a failure without a picture. */
  async function report() {
    const page_ = await probe(() => {
      const d = window.__flyffDebug;
      const s = d.agent?.store('self');
      return {
        screen: d.state(),
        self: s && { name: s.name, level: s.level, job: s.job, hp: [s.hp, s.maxHp], dead: s.dead, world: s.worldId, pos: d.self()?.pos?.map(Math.round) },
        target: d.input?.targeting?.() ?? null,
        windows: [...document.querySelectorAll('.wnd')]
          .filter((w) => w.dataset.visible !== 'false')
          .map((w) => {
            const named = w.querySelector('.ctrl[data-name]:not([data-name=""])');
            const title = w.getAttribute('aria-label') || `app ${w.dataset.app}`;
            return named ? title : `${title}: ${(w.innerText ?? '').replace(title, '').replace(/\s+/g, ' ').trim().slice(0, 120)}`;
          }),
      };
    }).catch((e) => ({ screen: `the page does not answer: ${e.message.split('\n')[0]}`, windows: [] }));
    return {
      ...page_,
      lastPress,
      lastEvents: lines(await eventsSince(0).catch(() => []), 25),
      consoleErrors: consoleBuf.filter((r) => r.type === 'error' || r.type === 'pageerror').slice(-5).map((r) => `${r.t} ${r.text.slice(0, 300)}`),
      serverErrors: (serverLines() ?? []).filter((l) => /\b(ERROR|panicked)\b/.test(l)).slice(-5).map((l) => l.slice(0, 300)),
    };
  }

  // ---- commands (also the API of scenarios: `h.login()`, `h.state()`, ...) ----

  const h = {
    /** The admin API for scenarios: `h.admin('PUT', '/admin/api/events/pk', { state: 0 })` (staff session). */
    admin(method, path, body) {
      return adminCall(method, path, body);
    },

    /** Scenario helper: a first visit (new browser context) of the client served at `base` (default: ours), without a login. */
    async openAt(base) {
      await openPage({ fresh: true, base: base?.replace(/\/$/, '') });
      return { url: page.url() };
    },

    /** Scenario helper: writes a PNG into the shots folder; returns its path. */
    savePng(name, buf) {
      mkdirSync(SHOTS, { recursive: true });
      const file = join(SHOTS, `${new Date().toISOString().replace(/[:.]/g, '-')}-${name}.png`);
      writeFileSync(file, buf);
      return file;
    },

    /** Scenario helper: `fn` gets every console line from now on; returns the function that stops it. */
    onConsole(fn) {
      consoleListeners.add(fn);
      return () => consoleListeners.delete(fn);
    },

    /** Stops the client's clock (at `ms` of the page's time, default now): it keeps drawing, but nothing moves (clock.mjs). */
    async freeze({ pos = [] } = {}) {
      return { frozen: await probe((t) => window.__oursClock.freeze(t ?? undefined), pos[0] === undefined ? null : Number(pos[0])) };
    },
    async thaw() {
      await probe(() => window.__oursClock.thaw());
      return { frozen: null };
    },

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
      if (!account || !password) throw new Error(`no credentials: pass --account/--password or create .dev/${accountFileName()} (the harness account, never the user's agent-account.txt)`);
      if ((await gameState()) === 'InGame' && !flags.force) return { note: 'already in game', ...(await h.state()) };
      // where the time goes (ms per phase, in the answer): the login, character select, the world, the assets settling
      const t0 = Date.now();
      const phases = {};
      const mark = (name) => (phases[name] = Date.now() - t0 - Object.values(phases).reduce((a, b) => a + b, 0));
      await waitFor(async () => ['Title', 'Login', 'Boot'].includes(await gameState()) || true, 1000, 'title');
      await probe(([a, p]) => window.__flyffDebug.test.login(a, p, true), [account, password]);
      await waitFor(async () => (await gameState()) === 'CharSelect', 30_000, 'character select');
      mark('login');
      const chars = (await probe(() => window.__flyffDebug.session())).characters;
      if (chars.length === 0) return { state: 'CharSelect', note: 'the account has no character: run `newchar --name X`, then `login`' };
      const useSlot = flags.slot !== undefined ? slot : chars[0].slot;
      await probe((s) => window.__flyffDebug.test.enterWorld(s), useSlot);
      await waitFor(async () => (await gameState()) === 'InGame', 60_000, 'InGame');
      mark('enterWorld');
      await settle();
      mark('assets');
      // the beta notice window covers the view of every shot
      await probe(() => window.__flyffDebug.ui?.close?.('APP_INFO_NOTICE')).catch(() => {});
      // the test character takes no damage (aggressive monsters at the test spots): /undying toggles, so only when MATCHLESS_MODE (0x1) is off
      const mode = await probe(() => window.__flyffDebug.agent?.store('self')?.modeFlags ?? 0);
      if ((mode & 1) === 0) await h.gm({ pos: ['undying'] }).catch(() => {});
      mark('setup');
      return { phases, ...(await h.state()) };
    },

    /**
     * Scenario helper: a second player in its own browser context (its own session and storage), logged in with the
     * account file `file` (`user:` / `password:` lines, relative to the home of FLYFF_AGENT_ACCOUNT_FILE); a character
     * named `name` is created when the account has none. Then `as2(fn)` runs harness calls as that player.
     */
    async second({ file, name }) {
      const f = join(dirname(join(DEV, process.env.FLYFF_AGENT_ACCOUNT_FILE ?? HARNESS_ACCOUNT_FILE)), file);
      const txt = readFileSync(f, 'utf8');
      const account = /user:\s*(\S+)/.exec(txt)?.[1];
      const password = /password:\s*(\S+)/.exec(txt)?.[1];
      if (second) await second.context.close().catch(() => {});
      const ctx2 = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: DPR });
      const page2 = await ctx2.newPage();
      page2.setDefaultTimeout(8000);
      page2.setDefaultNavigationTimeout(30_000);
      page2.on('pageerror', (e) => pushConsole('pageerror(2)', String(e?.stack ?? e)));
      await page2.goto(`${BASE}/index.html?e2e=1`, { waitUntil: 'domcontentloaded' });
      await waitFor(() => page2.evaluate(() => typeof window.__flyffDebug?.state === 'function'), 30_000, 'probe (2)');
      second = { context: ctx2, page: page2 };
      return h.as2(async () => {
        const first = await h.login({ flags: { account, password } });
        if (first.state !== 'CharSelect') return first;
        await h.newchar({ flags: { name } });
        return h.login({ flags: { account, password } });
      });
    },

    /** Runs `fn` with every harness call acting on the second player's page (see `second`). */
    async as2(fn) {
      if (!second) throw new Error('no second player: call second() first');
      const main = page;
      page = second.page;
      try {
        return await fn(second.page);
      } finally {
        page = main;
      }
    },

    /** Closes the second player's browser context (it logs out). */
    async closeSecond() {
      if (second) await second.context.close().catch(() => {});
      second = null;
    },

    /**
     * A fresh page (empty session storage) and a new login: what a player sees after logging out and in again in
     * the same browser (HTTP cache and localStorage kept). `--fresh`: a new browser context (a first visit: nothing
     * cached, localStorage empty).
     */
    async relog(args = {}) {
      // `openPage` replaces the MAIN page; inside `as2` the current page is the second player's
      if (second && page === second.page) throw new Error('relog acts on the main player: call it outside as2()');
      await openPage({ fresh: Boolean(args.flags?.fresh) });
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
     * What the client sees around the own character, nearest first: id, kind, name, prop id, HP, distance and offset
     * (`delta` = [dx, dz] in metres), and where it is on the screen (`screen.click` is the centre of its drawn rect, the
     * point `pick` clicks; `null` when it is not drawn this frame). `questMark` is the NPC's quest emoticon index.
     * Flags: `--kind npc|monster|player|item`, `--grep re` (name), `--range m`, `--n N` (20).
     */
    async near({ pos = [], flags = {} } = {}) {
      const opts = {
        kind: flags.kind ?? null,
        grep: flags.grep ?? pos[0] ?? null,
        range: flags.range ? Number(flags.range) : null,
        n: Number(flags.n ?? 20),
      };
      // the quest emoticons are recorded from the first call on: switch it on and let a frame draw
      if (!(await probe(() => window.__agentMarks === true))) {
        await probe(() => {
          window.__flyffDebug.overlay?.questMarks?.();
          window.__agentMarks = true;
        });
        await nextFrame();
      }
      return probe((o) => {
        const d = window.__flyffDebug;
        const self = d.self();
        const sp = self?.pos ?? [0, 0, 0];
        const re = o.grep ? new RegExp(o.grep, 'i') : null;
        const r1 = (v) => Math.round(v * 10) / 10;
        const list = d
          .entities()
          // `mover` tells monsters, NPCs and pets apart (the client's own kind is `npc` for all of them)
          .map((e) => ({ ...e, kind: e.mover && e.mover !== 'player' ? e.mover : e.kind }))
          .filter((e) => (!self || e.objId !== self.objId) && (!o.kind || e.kind === o.kind) && (!re || re.test(e.name)))
          .map((e) => {
            const p = e.drawnPos ?? e.pos;
            return { e, p, dx: p[0] - sp[0], dz: p[2] - sp[2] };
          })
          .map((x) => ({ ...x, dist: Math.hypot(x.dx, x.dz) }))
          .filter((x) => o.range === null || x.dist <= o.range)
          .sort((a, b) => a.dist - b.dist)
          .slice(0, o.n);
        const bounds = d.overlay?.bounds?.(list.map((x) => x.e.objId)) ?? [];
        const marks = new Map((d.overlay?.questMarks?.() ?? []).map((m) => [m.id, m.index]));
        const W = window.innerWidth;
        const H = window.innerHeight;
        return list.map(({ e, p, dx, dz, dist }, i) => {
          const b = bounds[i];
          const visible = b && b.w > 0 && b.h > 0 && b.x + b.w > 0 && b.y + b.h > 0 && b.x < W && b.y < H;
          const cx = visible ? Math.min(W - 2, Math.max(2, b.x + b.w / 2)) : 0;
          const cy = visible ? Math.min(H - 2, Math.max(2, b.y + b.h / 2)) : 0;
          return {
            id: e.objId,
            kind: e.kind,
            name: e.name,
            ...(e.propId !== undefined ? { prop: e.propId } : {}),
            ...(e.hp && e.hp[1] < 2 ** 31 ? { hp: e.hp } : {}), // NPCs carry a sentinel max HP
            ...(e.activeAttack ? { aggressive: true } : {}),
            ...(marks.has(e.objId) ? { questMark: marks.get(e.objId) } : {}),
            dist: r1(dist),
            delta: [r1(dx), r1(dz)],
            pos: [r1(p[0]), r1(p[1]), r1(p[2])],
            screen: visible
              ? { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.w), h: Math.round(b.h), click: [Math.round(cx), Math.round(cy)] }
              : null,
          };
        });
      }, opts);
    },

    /**
     * Server-wide search (the admin "Find on map", `GET /admin/api/world/find`): live NPCs by the name players see,
     * monsters by name or prop id, online players, then titled regions and teleport places. Every hit carries its
     * distance from the own character (same world only) and the `gm` teleport that goes there. `--kind npc|monster|…`
     * filters, `--n N` (10) caps. Signs in to the admin API with the harness account (cached cookie).
     */
    async find({ pos = [], flags = {} } = {}) {
      const q = pos.join(' ').trim();
      if (q.length < 2) throw new Error('find <name>: at least 2 characters');
      const res = await adminGet(`/admin/api/world/find?q=${encodeURIComponent(q)}`);
      const self = await probe(() => {
        const d = window.__flyffDebug;
        return { pos: d.self()?.pos ?? null, world: d.agent?.store('self')?.worldId ?? null };
      });
      let hits = res.hits ?? [];
      if (flags.kind) hits = hits.filter((x) => x.kind === flags.kind);
      // live hits nearest first (same world), then the places in the server's order
      const far = (x) => (self.pos && self.world === x.world ? Math.hypot(x.x - self.pos[0], x.z - self.pos[2]) : 1e9);
      const live = hits.filter((x) => x.obj_id).sort((a, b) => far(a) - far(b));
      hits = [...live, ...hits.filter((x) => !x.obj_id)];
      return hits.slice(0, Number(flags.n ?? 10)).map((x) => ({
        kind: x.kind,
        name: x.name.replace(/\r?\n/g, ' '),
        ...(x.obj_id ? { id: x.obj_id } : {}),
        ...(x.prop ? { prop: x.prop } : {}),
        ...(x.level && x.level < 100000 ? { level: x.level } : {}), // NPCs carry a sentinel level
        ...(x.detail ? { detail: x.detail } : {}),
        world: x.world,
        x: Math.round(x.x),
        z: Math.round(x.z),
        dist: self.pos && self.world === x.world ? Math.round(Math.hypot(x.x - self.pos[0], x.z - self.pos[2])) : null,
        teleport: `gm teleport ${x.world} ${Math.round(x.x)} ${Math.round(x.z)}`,
      }));
    },

    /**
     * Walks to `x z` (LH metres) like a player clicking the ground (the input layer's own destination, probe `agent.walkTo`), in legs of at
     * most `--leg` (25) metres. When a leg makes no progress for 3 s it tries a step to the left or the right of the line (an obstacle).
     * Ends within `--near` (2.5) metres, or fails after `--ms` (180000) with the path walked. No GM rights needed.
     */
    async walkto({ pos = [], flags = {} } = {}) {
      const tx = Number(pos[0]);
      const tz = Number(pos[1]);
      if (!Number.isFinite(tx) || !Number.isFinite(tz)) throw new Error('walkto <x> <z>');
      const leg = Number(flags.leg ?? 25);
      const near = Number(flags.near ?? 2.5);
      const until = Date.now() + Number(flags.ms ?? 180_000);
      const self = () => probe(() => window.__flyffDebug.self()?.pos ?? null);
      const send = (x, y, z) => probe(([a, b, c]) => window.__flyffDebug.agent.walkTo(a, b, c), [x, y, z]);
      let p = await self();
      if (!p) throw new Error('walkto: not in the world');
      const t0 = Date.now();
      const legs = [];
      // the explorer's memory: 4 m cells visited (a penalty) and directions that were blocked from a cell
      const cell = (x, z) => `${Math.floor(x / 4)},${Math.floor(z / 4)}`;
      const visits = new Map();
      const blocked = new Set();
      /** Walks toward (wx, wz) until there, or no progress for `stallMs`; returns the metres covered. */
      const go = async (wx, wz, stallMs) => {
        const start = p;
        await send(wx, p[1], wz);
        let best = Math.hypot(wx - p[0], wz - p[2]);
        let lastGain = Date.now();
        for (;;) {
          await sleep(200);
          const q = await self();
          if (!q) throw new Error('walkto: left the world');
          p = q;
          const d = Math.hypot(wx - p[0], wz - p[2]);
          if (d < best - 0.3) {
            best = d;
            lastGain = Date.now();
          }
          if (d <= 1.5 || Date.now() - lastGain > stallMs || Date.now() > until) break;
        }
        legs.push([Math.round(p[0]), Math.round(p[2])]);
        return Math.hypot(p[0] - start[0], p[2] - start[2]);
      };
      while (Date.now() < until) {
        const dx = tx - p[0];
        const dz = tz - p[2];
        const dist = Math.hypot(dx, dz);
        if (dist <= near) break;
        // 1. straight toward the target, a long leg
        const k = Math.min(1, leg / dist);
        const before = dist;
        await go(p[0] + dx * k, p[2] + dz * k, 1500);
        if (Math.hypot(tx - p[0], tz - p[2]) < before - 3) continue;
        // 2. blocked: explore. Short steps in 16 directions, best first by (distance left + 8 m per earlier visit of the cell)
        for (let n = 0; n < 12 && Date.now() < until; n++) {
          const here = cell(p[0], p[2]);
          visits.set(here, (visits.get(here) ?? 0) + 1);
          const cands = [];
          for (let i = 0; i < 16; i++) {
            const a = (i / 16) * Math.PI * 2;
            const sx = p[0] + Math.cos(a) * 7;
            const sz = p[2] + Math.sin(a) * 7;
            if (blocked.has(`${here}/${i}`)) continue;
            cands.push({ i, sx, sz, score: Math.hypot(tx - sx, tz - sz) + 8 * (visits.get(cell(sx, sz)) ?? 0) });
          }
          cands.sort((u, v) => u.score - v.score);
          let moved = false;
          for (const c of cands.slice(0, 8)) {
            if ((await go(c.sx, c.sz, 900)) >= 3) {
              moved = true;
              break;
            }
            blocked.add(`${here}/${c.i}`);
          }
          if (!moved) break; // boxed in: the straight leg again
        }
      }
      const left = Math.hypot(tx - p[0], tz - p[2]);
      const out = { pos: p.map((v) => Math.round(v * 10) / 10), left: Math.round(left * 10) / 10, seconds: Math.round((Date.now() - t0) / 100) / 10, steps: legs.length };
      if (left <= near) return { ok: true, ...out };
      return { ok: false, error: `walkto: ${out.left} m short after ${out.seconds} s`, ...out, lastSteps: legs.slice(-12) };
    },

    /** Walks to the nearest live `find` hit (`walk Small Aibatt`), `--offset m` (4) short of it. */
    async walk({ pos = [], flags = {} } = {}) {
      const hits = (await h.find({ pos, flags: { ...flags, n: 50 } })).filter((x) => x.id);
      const t = [...hits].sort((a, b) => (a.dist ?? 1e9) - (b.dist ?? 1e9))[0];
      if (!t) throw new Error(`walk: no live hit for "${pos.join(' ')}"`);
      const off = Number(flags.offset ?? 4);
      const r = await h.walkto({ pos: [String(t.x), String(t.z - off)], flags });
      return { target: { name: t.name, id: t.id, x: t.x, z: t.z }, ...r };
    },

    /**
     * Teleports next to a live NPC, monster or player found by `find` (the nearest hit, or `--index N` of the list;
     * `--kind` narrows), `--offset m` (4) short of it so it is not inside the own model, and waits until the client
     * has it. Returns its `near` entry (with the screen rect when it is in view).
     */
    async goto({ pos = [], flags = {} } = {}) {
      const off = Number(flags.offset ?? 4);
      const pickIdx = flags.index !== undefined ? Number(flags.index) : null;
      let lastErr = null;
      // two attempts: the hit of the search can die or despawn before the client gets it (a unique boss someone just
      // killed); then any live one with the same name next to it will do, else search again
      for (let attempt = 0; attempt < 2; attempt++) {
        let hits = (await h.find({ pos, flags: { ...flags, n: 50 } })).filter((x) => x.id);
        // the server also matches the prop's name, and NPCs share props (v6: the prop of Juria is named "Juria", and
        // Is, Iske, Isruel... use it too): a hit with exactly the asked name wins over the nearer ones
        const exact = hits.filter((x) => x.name.toLowerCase() === pos.join(' ').trim().toLowerCase());
        if (exact.length) hits = exact;
        // the server still lists a corpse for some seconds: not one the client knows as dead, unless there is nothing else
        const dead = new Set((await h.near({ flags: { n: 200 } })).filter((e) => e.hp?.[0] === 0).map((e) => e.id));
        const live = hits.filter((x) => !dead.has(x.id));
        if (live.length && pickIdx === null) hits = live;
        if (!hits.length) {
          lastErr = `goto: no live hit for "${pos.join(' ')}"`;
          await sleep(5000);
          continue;
        }
        const sorted = pickIdx === null ? [...hits].sort((a, b) => (a.dist ?? 1e9) - (b.dist ?? 1e9)) : hits;
        const t = sorted[pickIdx ?? 0];
        if (!t) throw new Error(`goto: no hit #${pickIdx} (${hits.length} hits)`);
        await h.gm({ pos: ['teleport', String(t.world), String(t.x), String(t.z - off)] });
        const match = (list) => list.find((e) => e.id === t.id) ?? list.find((e) => e.name === t.name && e.dist < 40 && e.hp?.[0] !== 0) ?? null;
        let entry = null;
        const until = Date.now() + 15_000;
        while (Date.now() < until && !entry) {
          await sleep(60);
          entry = match(await h.near({ flags: { n: 200 } }));
        }
        if (!entry) {
          lastErr = `goto: teleported to ${t.x} ${t.z}, but ${t.name} (object ${t.id}) did not appear`;
          continue;
        }
        // the plain teleport lands on the terrain: a target on a structure (an altar, a tower) is far above, out of
        // talking range; go again at its height (`/teleport <world> <x> <y> <z>`, a fork extension)
        const myY = await probe(() => window.__flyffDebug.self()?.pos?.[1] ?? 0);
        if (Math.abs(entry.pos[1] - myY) > 8) {
          await h.gm({ pos: ['teleport', String(t.world), String(t.x), String(Math.round(entry.pos[1] + 1)), String(t.z - off)] });
          await pageUntil((y) => Math.abs((window.__flyffDebug.self()?.pos?.[1] ?? 1e9) - y) < 5, entry.pos[1], 1500);
        }
        await settle(20_000).catch(() => {});
        // the server's and the client's idea of where the character is must agree (a desync makes every NPC request
        // fail the server's range check silently); seen once after long runs on the hero altars, not yet explained
        const drift = await h.desync();
        if (drift > 10) {
          // evidence for the root cause: both positions and the client's last messages to the server
          const me = await probe(() => window.__flyffDebug.self());
          const srv = await adminGet(`/admin/api/objects/${me.objId}`).catch(() => null);
          const sent = await probe(() =>
            window.__flyffDebug.test.sentLog(15).map((m) => {
              const v = Object.values(m.json)[0] ?? {};
              const p = v.pos ?? v.start?.pos;
              return `${m.case}${v.reason !== undefined ? `(${v.reason})` : ''}${p ? ` @${Math.round(p.x)},${Math.round(p.y)},${Math.round(p.z)}` : ''}${v.target ? ` ->${v.target}` : ''}`;
            }),
          );
          desyncs.push({
            at: new Date().toISOString(),
            target: t.name,
            drift: Math.round(drift),
            client: me.pos.map(Math.round),
            server: srv && [srv.x, srv.y, srv.z].map(Math.round),
            sent,
          });
          await page.keyboard.down('KeyW');
          await sleep(300);
          await page.keyboard.up('KeyW');
          await sleep(500);
          await h.gm({ pos: ['teleport', String(t.world), String(t.x), String(Math.round(entry.pos[1] + 1)), String(t.z - off)] });
          await pageUntil((y) => Math.abs((window.__flyffDebug.self()?.pos?.[1] ?? 1e9) - y) < 5, entry.pos[1], 1500);
        }
        return match(await h.near({ flags: { n: 200 } })) ?? entry;
      }
      throw new Error(lastErr);
    },

    /** Metres between where the server has the own character (admin API) and where the client draws it; `desyncs` lists the ones `goto` repaired. */
    async desync() {
      const me = await probe(() => window.__flyffDebug.self());
      if (!me) return 0;
      const o = await adminGet(`/admin/api/objects/${me.objId}`);
      return Math.hypot(o.x - me.pos[0], o.y - me.pos[1], o.z - me.pos[2]);
    },
    async adminObject(id) {
      return adminGet(`/admin/api/objects/${id}`);
    },
    async desyncs() {
      return desyncs;
    },

    /**
     * Clicks an entity on the screen with the real mouse (what a player does): hovers and clicks the centre of its drawn
     * rect and checks that it became the target. Off screen, the camera turns (left arrow) until it is drawn.
     * `--attack` double-clicks it (melee/attack on a monster), `--talk` double-clicks an NPC; the id comes from `near`.
     */
    async pick({ pos, flags = {} }) {
      const id = Number(pos[0]);
      if (!Number.isFinite(id)) throw new Error('pick <objId> [--attack]: the id comes from `near`');
      const known = await probe((i) => {
        const e = window.__flyffDebug.entities().find((x) => x.objId === i);
        return e ? { name: e.name } : null;
      }, id);
      if (!known) throw new Error(`pick: object ${id} is not near (not in the client's view range)`);
      // a point of it that the client's own hit test gives to it. Off the screen the camera turns; covered, it fails at once and says by what
      // (`--turn`: look for a free view then too)
      let a = await aimAt(id);
      if (!a.ok && (flags.turn || /not drawn/.test(a.why))) {
        await turnUntil(async () => (a = await aimAt(id)).ok);
        // it may have walked since the camera stopped
        if (!a.ok) a = await aimAt(id);
      }
      for (let i = 0; i < 6 && !a.ok; i++) {
        await sleep(50);
        a = await aimAt(id);
      }
      if (!a.ok) throw new Error(`pick: ${known.name || id}: ${a.why}`);
      const focusIs = (i) => window.__flyffDebug.input?.targeting?.()?.focus === i;
      /** Presses where the target is in this frame (it may walk); answers the point. */
      const press = async (double) => {
        let cur = await aimAt(id);
        for (let i = 0; i < 10 && !cur.ok; i++) {
          await sleep(50);
          cur = await aimAt(id);
        }
        if (!cur.ok) throw new Error(`pick: ${known.name || id}: ${cur.why}`);
        await page.mouse.move(...cur.at);
        await nextFrame();
        const again = await aimAt(id);
        const at = again.ok ? again.at : cur.at;
        await notePress(`${known.name} ${id}`, ...at);
        if (double) await page.mouse.dblclick(...at);
        else await page.mouse.click(...at);
        return at;
      };
      const since = await seqNow();
      let at = await press(false);
      // a press on a walking target can miss by a frame: once more before it counts as a failure
      if (!(await pageUntil(focusIs, id, 400))) {
        at = await press(false);
        if (!(await pageUntil(focusIs, id, 500))) {
          const t = await probe(() => window.__flyffDebug.input?.targeting?.() ?? {});
          throw new Error(`pick: pressed ${at} on ${known.name}, but the target is ${t.focus}; the press hit ${lastPress?.hit}`);
        }
      }
      let t = {};
      if (flags.attack || flags.talk) {
        // past the double-click time (500 ms, `input/pointer.ts`): else the select press and the first press of the double click pair
        // up, and the third press is a plain click that ends the attack again (v5 `OnLButtonDown`: `m_bAutoAttack = FALSE`)
        await sleep(520);
        at = await press(true);
        if (flags.attack) await pageUntil(() => window.__flyffDebug.input?.targeting?.()?.autoAttack === true, null, 500);
        else await sleep(100);
      }
      t = await probe(() => window.__flyffDebug.input?.targeting?.() ?? {});
      if (flags.attack && !t.autoAttack)
        throw new Error(`pick --attack: double-clicked ${at}, but no attack started (focus ${t.focus}; the press hit ${lastPress?.hit})`);
      return {
        picked: id,
        name: known.name,
        at,
        focus: t.focus,
        action: flags.attack ? 'attack' : flags.talk ? 'talk' : 'select',
        effects: lines(await eventsSince(since), 12),
      };
    },

    /**
     * Picks up the items on the ground around the own character like a player: clicks each one on the screen (the
     * character walks there and takes it) and waits until it is gone. `--range m` (20), `--max N` (20). Returns what was
     * taken, what stayed (not drawn, someone else's loot, a full inventory) and the inventory count of each taken prop.
     * `--props 6001,6002` takes only those items (the quest drops among the junk: each click costs a walk and a wait).
     */
    async loot({ flags = {} } = {}) {
      const range = Number(flags.range ?? 20);
      const only = flags.props ? new Set(String(flags.props).split(',').map(Number)) : null;
      const taken = [];
      const left = [];
      const tried = new Set();
      for (let i = 0; i < Number(flags.max ?? 20); i++) {
        const nearItems = async () =>
          (await h.near({ flags: { kind: 'item', range, n: 50 } })).filter((e) => !tried.has(e.id) && (!only || only.has(e.prop)));
        let items = await nearItems();
        if (!items.length) break;
        // one that the pointer can reach; else turn the camera (as `pick` does) until there is one
        const free = async () => {
          for (const e of items) {
            const a = await aimAt(e.id);
            if (a.ok) return { e, at: a.at };
          }
          return null;
        };
        let got = await free();
        if (!got) await turnUntil(async () => (got = await free()) !== null);
        const it = got?.e ?? items[0];
        tried.add(it.id);
        if (!got) {
          left.push({ id: it.id, name: it.name, why: (await aimAt(it.id)).why });
          continue;
        }
        const now = await aimAt(it.id);
        const [x, y] = now.ok ? now.at : got.at;
        await page.mouse.move(x, y);
        await nextFrame();
        await notePress(`item ${it.name} ${it.id}`, x, y);
        // a held press, like a player's: the pickup runs on the input tick while the button is down
        await page.mouse.down();
        await sleep(150);
        await page.mouse.up();
        const gone = await pageUntil((id) => !window.__flyffDebug.entities('item').some((e) => e.objId === id), it.id, 6000);
        (gone ? taken : left).push({ id: it.id, name: it.name, prop: it.prop, ...(gone ? {} : { why: 'still on the ground' }) });
      }
      const counts = await probe((props) => {
        const inv = window.__flyffDebug.agent.store('inventory').container.items;
        return Object.fromEntries(props.map((p) => [p, inv.filter((s) => s?.itemId === p).reduce((n, s) => n + s.num, 0)]));
      }, [...new Set(taken.map((t) => t.prop).filter(Boolean))]);
      return { taken, left, inventory: counts };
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

    /**
     * A raw mouse click at screen coordinates (`--right`, `--double`), for things drawn without a DOM handle.
     * `--hold ms` keeps the button down that long (the world input reads a press only across a frame: ground items
     * and ctrls such as warp pads are used on a held click).
     */
    async mouse({ pos, flags = {} }) {
      const [x, y] = pos.map(Number);
      await notePress('mouse', x, y);
      const effects = await withEffects(
        async () => {
          if (flags.hold) {
            await page.mouse.move(x, y);
            await sleep(120);
            await page.mouse.down();
            await sleep(Number(flags.hold));
            await page.mouse.up();
          } else await page.mouse.click(x, y, { button: flags.right ? 'right' : 'left', clickCount: flags.double ? 2 : 1 });
        },
        { max: Number(flags.wait ?? 300) },
      );
      return { clicked: [x, y], hit: lastPress.hit, effects };
    },

    /** Selects a tab by its label (`tab "Game / Audio"`) with a real click. */
    async tab({ pos }) {
      const name = pos.join(' ');
      // the tab list lies over its captions and hit-tests the click itself (like `CWndTabCtrl`): a real click at the caption's position
      const effects = await withEffects(() => page.getByRole('tab', { name, exact: true }).filter({ visible: true }).last().click({ force: true }), { max: 150 });
      await nextFrame();
      return { tab: name, effects, ui: await h.ui() };
    },

    /** Opens a window through the applet registry like the start menu (`applet APP_OPTIONEX`), so its controller runs. */
    async applet({ pos }) {
      let ok = false;
      const effects = await withEffects(
        async () => {
          ok = await probe((a) => {
            const d = window.__flyffDebug;
            const id = /^\d+$/.test(a) ? Number(a) : d.ui?.catalog()[a]?.id;
            // the start menu toggles: a window that is already open stays open
            if (id !== undefined && document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`)) return true;
            return d.agent?.openApplet(id ?? a);
          }, pos[0]);
        },
        { max: 400, quiet: 60, need: 'window' },
      );
      if (!ok) throw new Error(`could not open ${pos[0]} (unknown APP name, or the UI is not up)`);
      // the start menu's answer is not proof: a name the version does not use (V15's character window is
      // APP_CHARACTER3) is accepted and opens nothing. Is it visible? A window that opens late (a server answer,
      // a lazy layout) gets up to APPLET_WAIT_MS, checked every frame
      const visible = (a) => {
        const cat = window.__flyffDebug.ui?.catalog() ?? {};
        const id = /^\d+$/.test(a) ? Number(a) : cat[a]?.id;
        return Boolean(document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`));
      };
      const opened = await pageUntil(visible, pos[0], APPLET_WAIT_MS);
      const seen = opened
        ? { ok: true }
        : await probe((a) => {
            const cat = window.__flyffDebug.ui?.catalog() ?? {};
            const stem = String(a).replace(/\d+$/, '');
            return { ok: false, similar: Object.keys(cat).filter((n) => n !== a && n.startsWith(stem)).slice(0, 8) };
          }, pos[0]);
      if (!seen.ok) {
        throw new Error(`${pos[0]} was accepted but no window opened${seen.similar.length ? `; similar: ${seen.similar.join(', ')}` : ''}`);
      }
      return { opened: pos[0], effects, ui: await h.ui() };
    },

    /** A weapon in the hand: equips a Wooden Sword (from the bag, else created) when there is none. Scenarios empty the gear of the test character. */
    async arm() {
      const inv = () => probe(() => window.__flyffDebug.features.inventory());
      const armed = () => pageUntil(() => window.__flyffDebug.features.inventory().equip.some((e) => e.part === 10), null, 2500);
      if ((await inv()).equip.some((e) => e.part === 10)) return { weapon: 'already there' };
      const sword = async () => (await inv()).bag.find((i) => i.itemId === 21);
      if (!(await sword())) {
        await h.gm({ pos: ['createitem', '3207', '1'] }); // after /InvenClear the first item is invisible (known client bug)
        await h.gm({ pos: ['createitem', '21', '1'] });
        await pageUntil(() => window.__flyffDebug.features.inventory().bag.some((i) => i.itemId === 21), null, 2500);
      }
      const s = await sword();
      if (!s) throw new Error('arm: no Wooden Sword in the bag (is it full?)');
      await probe((slot) => window.__flyffDebug.features.inventoryUse(slot), s.slot);
      if (!(await armed())) throw new Error('arm: the Wooden Sword could not be equipped');
      return { weapon: 'Wooden Sword' };
    },

    /** Leaves the party, if in one (members cannot attack each other, and a party outlives the scenario that made it). */
    async leaveparty() {
      const id = () => probe(() => window.__flyffDebug.agent.store('self').partyId);
      if (!(await id())) return { party: 0 };
      await h.applet({ pos: ['APP_PARTY'] });
      await h.click({ pos: ['WIDC_LEAVE'] });
      const yes = (await h.ui()).at(-1).controls.map((c) => c.name).find((n) => /^WIDC_(YES|OK)$/.test(n));
      await h.click({ pos: [yes ?? 'WIDC_YES'], flags: { wait: 1500 } });
      if (!(await pageUntil(() => !window.__flyffDebug.agent.store('self').partyId, null, 3000))) throw new Error('leaveparty: still in the party');
      // the applet toggles: this closes the window again
      await probe(() => {
        const d = window.__flyffDebug;
        const app = d.ui?.catalog().APP_PARTY?.id;
        if (document.querySelector(`.wnd[data-app="${app}"]:not([data-visible="false"])`)) d.agent.openApplet(app);
      });
      return { left: true };
    },

    /**
     * Clicks a control by its `WIDC_*` name (in the window `--app N`, else the topmost visible one that has it). It waits for the control (`--timeout`
     * 3000 ms), checks with the client's own hit test that the window under the pointer is the right one, and says what is in the way if not.
     * `--clear` closes message boxes that cover it. Ends when the effect is there (`--wait` ms at most, 300) and reports it.
     */
    async click({ pos, flags = {} }) {
      const name = pos[0];
      if (!name) throw new Error('control name (WIDC_*) required; `ui` lists them');
      const app = flags.app === undefined ? undefined : Number(flags.app);
      const aim = () => probe(([n, a]) => window.__flyffDebug.agent.aimControl(n, a), [name, app]);
      const until = Date.now() + Number(flags.timeout ?? 3000);
      let a = await aim();
      while (!a.ok && Date.now() < until) {
        if (flags.clear && a.blocker?.app === 'APP_MESSAGEBOX') {
          await page.keyboard.press('Enter');
          await nextFrame();
        }
        await sleep(50);
        a = await aim();
      }
      if (!a.ok) throw new Error(`click: ${a.why}`);
      const [x, y] = a.at;
      const effects = await withEffects(
        async () => {
          await notePress(name, x, y);
          await page.mouse.click(x, y, { clickCount: flags.double ? 2 : 1 });
        },
        { max: Number(flags.wait ?? 300) },
      );
      return { clicked: name, hit: lastPress.hit, effects, ui: await h.ui() };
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

    /** Types a chat line (also GM commands, e.g. `/teleport 1 6968 3328`) like a player: Enter, text, Enter. Ends when the effect is there (`--wait` 800 ms at most). */
    async chat({ pos, flags = {} }) {
      const text = pos.join(' ');
      const typing = () => ['INPUT', 'TEXTAREA'].includes(document.activeElement?.tagName ?? '');
      if (!(await probe(typing))) await page.keyboard.press('Enter');
      if (!(await pageUntil(typing, null, 500))) throw new Error(`chat: no edit took the focus (${(await report()).windows.join(', ')})`);
      await page.keyboard.insertText(text);
      const effects = await withEffects(() => page.keyboard.press('Enter'), { max: Number(flags.wait ?? 800), quiet: 150, need: (ev) => ev.some((e) => e.kind !== 'send') });
      return { sent: text, effects, chat: (await h.state()).chat };
    },

    /** A GM command without its slash (`gm stat str 30`); Git Bash on Windows rewrites a leading `/` into a path. */
    async gm({ pos, flags = {} }) {
      const count = () => probe(() => window.__flyffDebug.chat().length);
      const before = await count();
      const res = await h.chat({ pos: [`/${pos.join(' ')}`], flags });
      const replies = await probe((n) => window.__flyffDebug.chat().slice(n), before);
      return { sent: res.sent, replies: replies.map((r) => r.text ?? r), effects: res.effects };
    },

    /**
     * GM teleport to `x z` (LH metres, world 1 unless `--world`), waits until the client stands there and the assets settled. Needs GM rights
     * (the harness account `gfxtest` is gm3 since 2026-12-14).
     */
    /** Back to life at the Lodestar when dead (the Revive window's button, as a player does); nothing when alive. */
    async revive() {
      const dead = () => probe(() => (window.__flyffDebug.self()?.hp ?? 1) <= 0);
      if (!(await dead())) return { alive: true };
      await probe(() => window.__flyffDebug.agent.openApplet('APP_REVIVAL'));
      await h.click({ pos: ['WIDC_REVIVAL_TO_LODESTAR'], flags: {} });
      const ok = await pageUntil(() => (window.__flyffDebug.self()?.hp ?? 0) > 0, undefined, 10_000);
      await settle(20_000).catch(() => {});
      return { alive: ok, revived: true };
    },

    /** Teleports to a named place of `tools/agent/spots.json` (`spot` alone lists them). */
    async spot({ pos = [] } = {}) {
      const spots = JSON.parse(readFileSync(join(HERE, 'spots.json'), 'utf8'));
      const name = pos[0];
      if (!name) return Object.fromEntries(Object.entries(spots).filter(([k]) => !k.startsWith('_')).map(([k, v]) => [k, v.note ?? '']));
      const s = spots[name];
      if (!s) throw new Error(`spot: no "${name}" in spots.json`);
      return { spot: name, ...(await h.tp({ pos: [String(s.x), String(s.z)], flags: { world: s.world ?? 1 } })) };
    },

    async tp({ pos = [], flags = {} } = {}) {
      const x = Number(pos[0]);
      const z = Number(pos[1]);
      if (!Number.isFinite(x) || !Number.isFinite(z)) throw new Error('tp <x> <z> [--world N]');
      const world = String(flags.world ?? 1);
      const t0 = Date.now();
      if ((await gameState()) !== 'InGame') await h.login();
      await h.revive();
      const res = await h.gm({ pos: ['teleport', world, String(x), String(z)] });
      const there = await pageUntil(
        ([a, b]) => {
          const p = window.__flyffDebug.self()?.pos;
          return !!p && Math.hypot(p[0] - a, p[2] - b) < 3;
        },
        [x, z],
        10_000,
      );
      if (!there) return { ok: false, error: 'tp: not there after 10 s', replies: res.replies };
      await settle(20_000).catch(() => {});
      return { ok: true, pos: await probe(() => window.__flyffDebug.self().pos.map((v) => Math.round(v * 10) / 10)), ms: Date.now() - t0 };
    },

    /**
     * What is around: the entities the client sees (`near`) and the static objects (bridge, lamp, sign... by model file) within `--r` (25) m,
     * nearest first. `--grep re` filters the static models; `--at x,z` looks around another point (the loaded area only).
     */
    async around({ flags = {} } = {}) {
      const r = Number(flags.r ?? 25);
      const self = await probe(() => window.__flyffDebug.self()?.pos ?? null);
      if (!self) throw new Error('around: not in the world');
      const [x, z] = flags.at ? String(flags.at).split(',').map(Number) : [self[0], self[2]];
      const statics = await probe(
        ([a, b, c, g]) => window.__flyffDebug.agent.statics(a, b, c, g),
        [x, z, r, flags.grep ? String(flags.grep) : undefined],
      );
      const entities = (await h.near({ flags: { range: r, n: Number(flags.n ?? 15) } })).map((e) => `${e.kind} ${e.name} #${e.id} ${e.dist} m`);
      return {
        at: [Math.round(x), Math.round(z)],
        statics: statics.map((s) => `${s.model} @${s.pos[0]},${s.pos[2]} ${s.dist} m`),
        entities,
      };
    },

    /** The recorded events (`--since seq`, `--kind send,recv,chat,window,self,item,target,hud,error`), the last N (40). */
    async events({ pos = [], flags = {} } = {}) {
      const kinds = flags.kind ? String(flags.kind).split(',') : null;
      const list = (await eventsSince(Number(flags.since ?? 0))).filter((e) => !kinds || kinds.includes(e.kind));
      return { seq: await seqNow(), events: list.slice(-Number(pos[0] ?? 40)).map((e) => `${(e.t / 1000).toFixed(2)} #${e.seq} ${e.kind}: ${e.text}`) };
    },

    /** What a press at `x y` would hit: the window and control, the entity, or the ground. */
    async hit({ pos }) {
      return probe(([x, y]) => window.__flyffDebug.agent.hit(x, y), pos.map(Number));
    },

    /** Waits until a JS expression over `d` (`window.__flyffDebug`) is true, checked on every frame; `--ms` (10000) at most. Fails with the report. */
    async until({ pos, flags = {} }) {
      const expr = pos.join(' ');
      const ms = Number(flags.ms ?? 10_000);
      const from = Date.now();
      const ok = await page.waitForFunction(`(() => { const d = window.__flyffDebug; return Boolean(${expr}); })()`, undefined, { polling: 'raf', timeout: ms }).then(() => true, () => false);
      if (!ok) throw new Error(`until: not true after ${ms} ms: ${expr}\n${JSON.stringify(await report(), null, 1)}`);
      return { after: Date.now() - from };
    },

    /** The state a failure report shows, at any time. */
    async report() {
      return report();
    },

    async key({ pos, flags = {} }) {
      const effects = await withEffects(
        async () => {
          for (const k of pos) {
            if (flags.hold) {
              await page.keyboard.down(k);
              await sleep(Number(flags.hold));
              await page.keyboard.up(k);
            } else await page.keyboard.press(k);
            await nextFrame();
          }
        },
        { max: Number(flags.wait ?? 150), quiet: 80 },
      );
      return { pressed: pos, effects };
    },

    async eval({ pos }) {
      const expr = pos.join(' ');
      return page.evaluate(`(async () => { const d = window.__flyffDebug; return (${expr}); })()`);
    },

    async shot({ pos, flags = {} }) {
      mkdirSync(SHOTS, { recursive: true });
      const name = `${new Date().toISOString().replace(/[:.]/g, '-')}${pos[0] ? `-${pos[0]}` : ''}.png`;
      const file = join(SHOTS, name);
      // `--app X`: only that window (APP_ name, title or app id), a few pixels around it: a window check needs no
      // whole frame (at 3840x1950 a full PNG takes ~1.9 s)
      let clip;
      if (flags.app !== undefined) {
        const found = await probe((want) => {
          const d = window.__flyffDebug;
          const ids = Object.fromEntries(Object.entries(d.ui.catalog()).map(([n, c]) => [n, c.id]));
          const wins = [...document.querySelectorAll('.wnd')].filter((w) => w.dataset.visible !== 'false');
          const key = String(want);
          const w = wins.find(
            (w) =>
              w.dataset.app === key ||
              (ids[key] !== undefined && Number(w.dataset.app) === ids[key]) ||
              (w.getAttribute('aria-label') ?? '').toLowerCase() === key.toLowerCase(),
          );
          if (!w) return { open: wins.map((w) => w.getAttribute('aria-label') || `app ${w.dataset.app}`) };
          const r = w.getBoundingClientRect();
          return { rect: [r.x, r.y, r.width, r.height] };
        }, flags.app);
        if (!found.rect) throw new Error(`no visible window ${flags.app}; open: ${found.open.join(', ') || 'none'}`);
        // the window and a few pixels around it, cut to the viewport (a window near an edge keeps its own rect)
        const [x, y, w, hgt] = found.rect;
        const m = 4;
        const vp = page.viewportSize() ?? VIEWPORT;
        const x0 = Math.max(0, x - m);
        const y0 = Math.max(0, y - m);
        const x1 = Math.min(vp.width, x + w + m);
        const y1 = Math.min(vp.height, y + hgt + m);
        if (x1 <= x0 || y1 <= y0) throw new Error(`window ${flags.app} is off screen (${found.rect.map(Math.round).join(', ')})`);
        clip = { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
      }
      if (flags.nohud) await probe(() => window.__flyffDebug.test.hideHud(true));
      // `--css`: CSS pixels (1/DPR of the device pixels): smaller and faster at the user's DPR 1.5
      await page.screenshot({ path: file, ...(clip ? { clip } : {}), ...(flags.css ? { scale: 'css' } : {}) });
      if (flags.nohud) await probe(() => window.__flyffDebug.test.hideHud(false));
      return { file, ...(clip ? { clip: Object.values(clip).map(Math.round) } : {}) };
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
      let list = serverLines();
      if (!list) return { error: `no server log at ${serverLogFile()}` };
      if (flags.grep) list = list.filter((l) => new RegExp(flags.grep, 'i').test(l));
      return list.slice(-Number(pos[0] ?? 40));
    },

    async wait({ pos }) {
      await sleep(Number(pos[0] ?? 1000));
      return { waited: Number(pos[0] ?? 1000) };
    },

    async scenarios() {
      // no `scenarios/` yet (the old line's were not ported): an empty list, not ENOENT
      const dir = join(HERE, 'scenarios');
      if (!existsSync(dir)) return [];
      return readdirSync(dir).filter((f) => f.endsWith('.mjs')).map((f) => f.slice(0, -4));
    },
    async scenario({ pos, flags = {} }) {
      const file = join(HERE, 'scenarios', `${pos[0]}.mjs`);
      if (!existsSync(file)) throw new Error(`no scenario ${pos[0]}`);
      const mod = await import(`${pathToFileURL(file).href}?t=${Date.now()}`);
      const steps = [];
      // every step also goes to .dev/agent/scenario.log as it happens (tail it to follow a long run)
      const liveLog = join(DEV, 'agent', 'scenario.log');
      const started = Date.now();
      writeFileSync(liveLog, `${new Date().toISOString()} scenario ${pos.join(' ')}\n`);
      const log = (msg, data) => {
        steps.push(data === undefined ? msg : { msg, data });
        const t = ((Date.now() - started) / 1000).toFixed(0).padStart(5);
        appendFileSync(liveLog, `${t}s ${msg}${data === undefined ? '' : ' ' + JSON.stringify(data)}\n`);
      };
      try {
        // `page` is a getter: `relog` opens a fresh page, and a scenario that relogs must see the new one
        const result = await mod.default(
          {
            ...h,
            log,
            sleep,
            settle,
            withEffects,
            /** `await h.pageUntil((a) => ..., arg, ms)`: a condition over the page, checked on every frame; true when it came. */
            pageUntil,
            get page() {
              return page;
            },
          },
          { pos: pos.slice(1), flags },
        );
        return { scenario: pos[0], pass: true, ms: Date.now() - started, steps, result };
      } catch (e) {
        const why = await report().catch((x) => ({ error: String(x?.message ?? x) }));
        const shot = await h.shot({ pos: [`fail-${pos[0]}`] }).catch(() => null);
        // the whole event log of the page (and of the second player's): the report shows only its end
        const events = [];
        const save = async (who) => {
          const file = join(DEV, 'agent', `fail-${pos[0]}${who}-${started}.events.txt`);
          const all = await eventsSince(0).catch(() => []);
          writeFileSync(file, all.map((e) => `${(e.t / 1000).toFixed(2)}s ${e.kind}: ${e.text}`).join('\n'));
          events.push(file);
        };
        await save('');
        if (second) {
          why.second = await h.as2(async () => {
            await save('-second');
            return report();
          }).catch((x) => ({ error: String(x?.message ?? x) }));
          if (why.second) await h.as2(() => h.shot({ pos: [`fail-${pos[0]}-second`] })).catch(() => {});
        }
        // the GM modes it left on would break the next scenario (undying: `/kill` does nothing)
        const mode = await probe(() => window.__flyffDebug.agent.store('self').modeFlags).catch(() => 0);
        if (mode & 1) await h.gm({ pos: ['noundying'] }).catch(() => {});
        if (mode & 4) await h.gm({ pos: ['noonekill'] }).catch(() => {});
        // where in the scenario it happened
        const at = /scenarios[\\/]([\w-]+\.mjs)\?t=\d+:(\d+)/.exec(String(e?.stack ?? ''));
        return { scenario: pos[0], pass: false, ms: Date.now() - started, steps, error: String(e?.message ?? e), ...(at ? { line: `${at[1]}:${at[2]}` } : {}), report: why, events, shot };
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
  // ours: the graphics tools (set, time, cam, compare, motion, tour): tools/agent/graphics.mjs
  Object.assign(h, graphicsCommands({ page: () => page, probe, h, shotsDir: SHOTS, harnessDir: HERE, settle }));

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
          // a command answers with its effects; the whole window list only with `--full` (scenarios always get it)
          if (fn && !args?.flags?.full && out.result?.effects && out.result.ui) delete out.result.ui;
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
