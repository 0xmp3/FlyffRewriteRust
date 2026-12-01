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
// Env: FLYFF_URL (http://127.0.0.1:5173), FLYFF_AGENT_PORT (5199), FLYFF_AGENT_HEADED=1, FLYFF_AGENT_BROWSER (msedge|chrome)

import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { createServer, request as httpRequest } from 'node:http';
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

  // The admin API (`/admin/api/*`, through the Vite proxy) with a staff session of the harness account: the pwhash is
  // `md5(salt + password)` like the admin page sends it. The cookie is kept and renewed once on a 401.
  let adminCookie = null;
  const desyncs = [];
  async function adminLogin() {
    const { account, password } = testAccount();
    if (!account || !password) throw new Error('admin API: no credentials in .dev/agent-account.txt');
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
      if (!adminCookie) await adminLogin();
      const r = await fetch(`${BASE}${path}`, {
        method,
        // changes need the admin page's marker header (a CSRF guard)
        headers: {
          cookie: adminCookie,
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

  // ---- commands (also the API of scenarios: `h.login()`, `h.state()`, ...) ----

  const h = {
    /** The admin API for scenarios: `h.admin('PUT', '/admin/api/events/pk', { state: 0 })` (staff session). */
    admin(method, path, body) {
      return adminCall(method, path, body);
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

    /**
     * Scenario helper: a second player in its own browser context (its own session and storage), logged in with the
     * account file `file` (`user:` / `password:` lines, relative to the home of FLYFF_AGENT_ACCOUNT_FILE); a character
     * named `name` is created when the account has none. Then `as2(fn)` runs harness calls as that player.
     */
    async second({ file, name }) {
      const f = join(dirname(join(DEV, process.env.FLYFF_AGENT_ACCOUNT_FILE ?? 'agent-account.txt')), file);
      const txt = readFileSync(f, 'utf8');
      const account = /user:\s*(\S+)/.exec(txt)?.[1];
      const password = /password:\s*(\S+)/.exec(txt)?.[1];
      if (second) await second.context.close().catch(() => {});
      const ctx2 = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: 1 });
      const page2 = await ctx2.newPage();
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
      await probe(() => window.__flyffDebug.overlay?.questMarks?.());
      await sleep(60);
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
        if (!hits.length) {
          lastErr = `goto: no live hit for "${pos.join(' ')}"`;
          await sleep(5000);
          continue;
        }
        const sorted = pickIdx === null ? [...hits].sort((a, b) => (a.dist ?? 1e9) - (b.dist ?? 1e9)) : hits;
        const t = sorted[pickIdx ?? 0];
        if (!t) throw new Error(`goto: no hit #${pickIdx} (${hits.length} hits)`);
        await h.gm({ pos: ['teleport', String(t.world), String(t.x), String(t.z - off)] });
        const match = (list) => list.find((e) => e.id === t.id) ?? list.find((e) => e.name === t.name && e.dist < 40) ?? null;
        let entry = null;
        const until = Date.now() + 15_000;
        while (Date.now() < until && !entry) {
          await sleep(300);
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
          await sleep(1500);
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
          await sleep(1500);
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
      const entryOf = async () => (await h.near({ flags: { n: 500 } })).find((e) => e.id === id) ?? null;
      let e = await entryOf();
      if (!e) throw new Error(`pick: object ${id} is not near (not in the client's view range)`);
      for (let i = 0; i < 20 && !e?.screen; i++) {
        await page.keyboard.down('ArrowLeft');
        await sleep(200);
        await page.keyboard.up('ArrowLeft');
        await sleep(150);
        e = await entryOf();
      }
      if (!e?.screen) throw new Error(`pick: ${e?.name ?? id} is not drawn on screen after turning the camera`);
      // the target may walk: aim at its rect of the current frame, hover (the picker highlights on the next frame), act
      const aim = async () => {
        const cur = await entryOf();
        if (!cur?.screen) throw new Error(`pick: ${e.name} left the screen`);
        const [ax, ay] = cur.screen.click;
        await page.mouse.move(ax, ay);
        await sleep(120);
        return [ax, ay];
      };
      const targeting = () => probe(() => window.__flyffDebug.input?.targeting?.() ?? {});
      let [x, y] = await aim();
      await page.mouse.click(x, y);
      await sleep(150);
      let t = await targeting();
      if (t.focus !== id) throw new Error(`pick: clicked ${x},${y} on ${e.name}, but the target is ${t.focus}`);
      if (flags.attack || flags.talk) {
        [x, y] = await aim();
        await page.mouse.dblclick(x, y);
        await sleep(200);
        t = await targeting();
        if (flags.attack && !t.autoAttack)
          throw new Error(`pick --attack: double-clicked ${x},${y}, but no attack started (focus ${t.focus})`);
      }
      const focus = t.focus;
      return { picked: id, name: e.name, at: [x, y], focus, action: flags.attack ? 'attack' : flags.talk ? 'talk' : 'select' };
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
        // none drawn: turn the camera (left arrow, as `pick` does) until one is
        for (let turn = 0; turn < 20 && !items.some((e) => e.screen); turn++) {
          await page.keyboard.down('ArrowLeft');
          await sleep(200);
          await page.keyboard.up('ArrowLeft');
          await sleep(150);
          items = await nearItems();
        }
        const it = items.find((e) => e.screen) ?? items[0];
        tried.add(it.id);
        if (!it.screen) {
          left.push({ id: it.id, name: it.name, why: 'not on screen' });
          continue;
        }
        const [x, y] = it.screen.click;
        await page.mouse.move(x, y);
        await sleep(100);
        // a held press, like a player's: the pickup runs on the input tick while the button is down
        await page.mouse.down();
        await sleep(150);
        await page.mouse.up();
        let gone = false;
        for (let t = 0; t < 30 && !gone; t++) {
          await sleep(200);
          gone = !(await probe((id) => window.__flyffDebug.entities('item').some((e) => e.objId === id), it.id));
        }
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
      if (flags.hold) {
        await page.mouse.move(x, y);
        await sleep(120);
        await page.mouse.down();
        await sleep(Number(flags.hold));
        await page.mouse.up();
      } else await page.mouse.click(x, y, { button: flags.right ? 'right' : 'left', clickCount: flags.double ? 2 : 1 });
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
            get page() {
              return page;
            },
          },
          { pos: pos.slice(1), flags },
        );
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
