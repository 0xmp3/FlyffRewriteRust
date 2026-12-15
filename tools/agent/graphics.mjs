// Ours: the harness's graphics tools (Phase 4b, `Documents\Flyff\notes\harness.md` step 2). Merged into the harness commands by
// `harness.mjs` (`Object.assign(h, graphicsCommands(...))`), so scenarios use them as `h.compare(...)` too.
//
//   set <k=v,...>                 our upgrades (`sunShadows=on`, `sunLevel=7`) and upstream options by path (`render.shadow=0`)
//   time <h[:mm]> | time off      the game clock (upstream's test hook); `off` gives it back to the server
//   cam <yaw> <pitch> <dist> | cam off   the test camera around the character (DEGREES: pitch -30 looks down) | the game's own camera
//   compare --set <k=v,...> [--base k=v,...] [--name n] [--hud]
//                                 the same view with the base settings and with `--set`: one side-by-side PNG, the changed pixel count
//   motion [--frames 6] [--ms 200] [--key KeyW|forward] [--set ...] [--name n]
//                                 a short walk forward (or standing), a frame every `ms`: one strip PNG and the change from frame to frame,
//                                 so shadows that dance or crawl while moving show up
//   tour --set <k=v,...> [--spots a,b] [--hours 10,17,23] [--motion] [--name n]
//                                 every spot x hour: teleport, clock, compare (and a motion strip with `--motion`): one contact sheet PNG
//
// Every command puts the settings back as they were. Pictures land in `.dev/agent/shots/` as `<time>-<name>.png`.

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** `sunShadows=on,render.shadow=0` -> [{ key, value }] (on/off/true/false -> booleans, numbers -> numbers). */
export function parseSettings(text) {
  if (!text || text === true) return [];
  return String(text)
    .split(',')
    .map((p) => p.trim())
    .filter(Boolean)
    .map((p) => {
      const [k, raw = 'on'] = p.split('=');
      const v = raw.trim();
      const value = v === 'on' || v === 'true' ? true : v === 'off' || v === 'false' ? false : Number.isFinite(Number(v)) ? Number(v) : v;
      return { key: k.trim(), value };
    });
}

export function graphicsCommands({ page: getPage, probe, h, shotsDir, harnessDir, settle }) {
  const stamp = () => new Date().toISOString().replace(/[:.]/g, '-');

  /** Current values of these keys (ours: `ours.graphics.state().stored`; upstream: `render.quality().options` / the options store). */
  const read = (keys) =>
    probe((ks) => {
      const d = window.__flyffDebug;
      const ours = d.ours?.graphics?.state()?.stored ?? {};
      const opts = d.render?.quality?.()?.options ?? {};
      return ks.map((k) => (k.includes('.') ? (k.startsWith('render.') ? opts[k.slice(7)] : undefined) : ours[k]));
    }, keys);

  /** Applies settings; ours by key, upstream options by path. */
  const apply = (list) =>
    probe((l) => {
      const d = window.__flyffDebug;
      const ours = {};
      for (const { key, value } of l) {
        if (key.includes('.')) d.test.setOption(key, value);
        else ours[key] = value;
      }
      if (Object.keys(ours).length) d.ours.graphics.set(ours);
      d.ours.graphics.snap?.(); // eased values (light, night lights) jump to the new setting: a compare shows settled frames
    }, list);

  /** Runs `fn` with `list` applied, then puts every touched key back. */
  async function withSettings(list, fn) {
    const keys = list.map((s) => s.key);
    const before = await read(keys);
    try {
      await apply(list);
      return await fn();
    } finally {
      await apply(keys.map((key, i) => ({ key, value: before[i] })).filter((s) => s.value !== undefined));
    }
  }

  /** A few frames for a change to show (shader uniforms are set by the post stage of the next frame; textures may reload). */
  const frames = (n = 4) =>
    probe((k) => new Promise((r) => {
      let i = 0;
      const step = () => (++i >= k ? r(null) : requestAnimationFrame(step));
      requestAnimationFrame(step);
    }), n);

  const grab = async (hud) => {
    if (!hud) await probe(() => window.__flyffDebug.test.hideHud(true));
    await frames(3);
    const buf = await getPage().screenshot({ type: 'png' });
    if (!hud) await probe(() => window.__flyffDebug.test.hideHud(false));
    return buf;
  };

  /**
   * Composes rows of PNGs into one PNG in a page of its own (no image library): each row a label and its pictures side by side at `scale`,
   * plus the changed pixels of each picture against the first of its row. Returns { file, rows: [{ label, changed: [...] }] }.
   */
  async function compose(name, rows, scale = 0.5) {
    const pg = await getPage().context().newPage();
    try {
      await pg.setContent('<html><body style="margin:0;background:#111"></body></html>');
      const result = await pg.evaluate(
        async ({ rows: rs, scale: sc }) => {
          const load = (b64) =>
            new Promise((res, rej) => {
              const im = new Image();
              im.onload = () => res(im);
              im.onerror = rej;
              im.src = `data:image/png;base64,${b64}`;
            });
          const loaded = [];
          for (const r of rs) loaded.push({ label: r.label, prev: r.prev === true, imgs: await Promise.all(r.imgs.map(load)), captions: r.captions ?? [] });
          const w0 = loaded[0].imgs[0].width;
          const h0 = loaded[0].imgs[0].height;
          const cw = Math.round(w0 * sc);
          const ch = Math.round(h0 * sc);
          const cols = Math.max(...loaded.map((r) => r.imgs.length));
          const head = 22;
          const cv = document.createElement('canvas');
          cv.width = cols * (cw + 4) + 4;
          cv.height = loaded.length * (ch + head + 4) + 4;
          const g = cv.getContext('2d');
          g.fillStyle = '#111';
          g.fillRect(0, 0, cv.width, cv.height);
          g.font = '14px sans-serif';
          // full-size pixel diff against the row's first picture
          const px = (im) => {
            const c = document.createElement('canvas');
            c.width = im.width;
            c.height = im.height;
            const x = c.getContext('2d');
            x.drawImage(im, 0, 0);
            return x.getImageData(0, 0, im.width, im.height).data;
          };
          const out = [];
          loaded.forEach((r, ri) => {
            const y = 4 + ri * (ch + head + 4);
            let base = px(r.imgs[0]);
            const changed = [];
            r.imgs.forEach((im, ci) => {
              const x = 4 + ci * (cw + 4);
              g.drawImage(im, x, y + head, cw, ch);
              let n = 0;
              if (ci > 0) {
                const d = px(im);
                for (let i = 0; i < d.length; i += 4) {
                  if (Math.abs(d[i] - base[i]) + Math.abs(d[i + 1] - base[i + 1]) + Math.abs(d[i + 2] - base[i + 2]) > 6) n++;
                }
                // a motion strip compares each frame with the one before it
                if (r.prev) base = d;
              }
              changed.push(n);
              g.fillStyle = '#ddd';
              const cap = r.captions[ci] ?? '';
              g.fillText(`${ci === 0 ? r.label : ''}${cap ? `  ${cap}` : ''}${ci > 0 ? `  (${((100 * n) / (im.width * im.height)).toFixed(1)}% changed)` : ''}`, x + 2, y + 16);
            });
            out.push({ label: r.label, changed });
          });
          return { data: cv.toDataURL('image/png').split(',')[1], rows: out };
        },
        { rows: rows.map((r) => ({ label: r.label, prev: r.prev, captions: r.captions, imgs: r.imgs.map((b) => b.toString('base64')) })), scale },
      );
      mkdirSync(shotsDir, { recursive: true });
      const file = join(shotsDir, `${stamp()}-${name}.png`);
      writeFileSync(file, Buffer.from(result.data, 'base64'));
      return { file, rows: result.rows };
    } finally {
      await pg.close();
    }
  }

  /** The last `cam` pose (yaw, pitch, dist): re-aimed around the character after a teleport. */
  let lastCam = null;

  const cmds = {
    async set({ pos = [] } = {}) {
      const list = parseSettings(pos.join(','));
      await apply(list);
      await frames(3);
      return { set: list, now: await read(list.map((s) => s.key)) };
    },

    async time({ pos = [] } = {}) {
      if (pos[0] === 'off' || pos[0] === undefined) {
        await probe(() => window.__flyffDebug.test.setGameClock(null));
        return { clock: 'server' };
      }
      const [hh, mm = '0'] = String(pos[0]).split(':');
      await probe(([a, b]) => window.__flyffDebug.test.setGameClock(a, b), [Number(hh), Number(mm)]);
      // the light eases over real time (0.6-2.5 s): a jump of the clock snaps it, else the next frames show it mid-swing
      await probe(() => window.__flyffDebug.ours?.graphics?.snap?.());
      await frames(6);
      return { clock: `${hh}:${mm.padStart(2, '0')}` };
    },

    async cam({ pos = [] } = {}) {
      if (pos[0] === 'off' || pos[0] === undefined) {
        lastCam = null;
        await probe(() => window.__flyffDebug.test.setCamera(null));
        return { camera: 'game' };
      }
      const [yaw, pitch = -25, dist = 12] = pos.map(Number);
      lastCam = [yaw, pitch, dist];
      await probe(
        ([y, p, di]) => {
          const s = window.__flyffDebug.self().pos;
          window.__flyffDebug.test.setCamera({ pos: [s[0], s[1] + 1.2, s[2]], yaw: y, pitch: p, dist: di });
        },
        [yaw, pitch, dist],
      );
      await frames(4);
      return { camera: { yaw, pitch, dist } };
    },

    /** The same view with `--base` and with `--set`: one side-by-side PNG. */
    async compare({ flags = {} } = {}) {
      const on = parseSettings(flags.set);
      if (!on.length) throw new Error('compare --set <k=v,...> [--base k=v,...]');
      const off = flags.base ? parseSettings(flags.base) : on.map((s) => ({ key: s.key, value: typeof s.value === 'boolean' ? !s.value : 0 }));
      const hud = flags.hud === true;
      const imgs = await withSettings([...off, ...on], async () => {
        await apply(off);
        await frames(8);
        const a = await grab(hud);
        await apply(on);
        await frames(8);
        const b = await grab(hud);
        return [a, b];
      });
      const out = await compose(flags.name ?? 'compare', [{ label: await where(), captions: [`base ${fmt(off)}`, fmt(on)], imgs }], 0.5);
      return { file: out.file, changedPixels: out.rows[0].changed[1] };
    },

    /** A short walk (or standing still with `--key none`), a frame every `--ms`: a strip and the change from frame to frame. */
    async motion({ flags = {} } = {}) {
      const n = Number(flags.frames ?? 6);
      const ms = Number(flags.ms ?? 200);
      const key = flags.key ?? 'forward';
      const list = parseSettings(flags.set);
      const imgs = await withSettings(list, async () => {
        await frames(8);
        const shots = [];
        if (key === 'forward') await probe((t) => window.__flyffDebug.test.forceInput(1, t), n * ms + 400);
        for (let i = 0; i < n; i++) {
          shots.push(await grab(flags.hud === true));
          await sleep(ms);
        }
        return shots;
      });
      // the change between consecutive frames (not against the first): compose pairs
      const out = await compose(flags.name ?? 'motion', [{ label: `${await where()} ${fmt(list)} walk=${key} (change vs the frame before)`, prev: true, imgs }], 0.3);
      return { file: out.file, frames: n };
    },

    /** Every spot x hour: teleport, clock, compare (and a motion strip with `--motion`): one contact sheet. */
    async tour({ flags = {} } = {}) {
      const spots = JSON.parse(readFileSync(join(harnessDir, 'spots.json'), 'utf8'));
      const names = flags.spots ? String(flags.spots).split(',') : Object.keys(spots).filter((k) => !k.startsWith('_'));
      const hours = flags.hours ? String(flags.hours).split(',') : ['10', '17', '23'];
      const on = parseSettings(flags.set);
      const off = flags.base ? parseSettings(flags.base) : on.map((s) => ({ key: s.key, value: typeof s.value === 'boolean' ? !s.value : 0 }));
      const rows = [];
      const t0 = Date.now();
      await withSettings([...off, ...on], async () => {
        for (const name of names) {
          await h.spot({ pos: [name] });
          // the camera around the character at the new place: the spot's own, else the last `cam`, else the game's
          const pose = spots[name]?.cam ?? lastCam;
          if (pose) await cmds.cam({ pos: pose.map(String) });
          for (const hr of hours) {
            await cmds.time({ pos: [hr] });
            await apply(off);
            await frames(8);
            const a = await grab(false);
            await apply(on);
            await frames(8);
            const b = await grab(false);
            const row = { label: `${name} ${hr}h`, captions: ['base', fmt(on)], imgs: [a, b] };
            if (flags.motion) {
              await probe((t) => window.__flyffDebug.test.forceInput(1, t), 900);
              for (let i = 0; i < 3; i++) {
                await sleep(250);
                row.imgs.push(await grab(false));
                row.captions.push(`walking ${i + 1}`);
              }
            }
            rows.push(row);
          }
        }
        await cmds.time({ pos: ['off'] });
      });
      const out = await compose(flags.name ?? 'tour', rows, Number(flags.scale ?? 0.3));
      return { file: out.file, rows: out.rows.map((r) => `${r.label}: ${r.changed.slice(1).join(' / ')} px changed`), seconds: Math.round((Date.now() - t0) / 100) / 10 };
    },

    /**
     * Frame times while walking (or standing with `--stand`; `--spin [deg/s]` turns the camera around the character meanwhile, the
     * user's stress test near water): `perf [--spots a,b] [--ms 4000] [--extra k=v,...]` measures all
     * upgrades off and All upgrades on (+ `--extra`, e.g. rainLook=on); `--ablate` also measures All on minus each upgrade (that key
     * back to its off value), sorted by what it saves. `--only k1,k2` limits the ablation. Our settings are put back afterwards.
     */
    async perf({ flags = {} } = {}) {
      const ms = Number(flags.ms ?? 4000);
      const walk = flags.stand !== true;
      // --spin [deg/s]: the camera turns around the character while it walks (the user's test near water, 2026-12-15)
      const spin = flags.spin === undefined ? 0 : flags.spin === true ? 120 : Number(flags.spin);
      const spotList = flags.spots ? String(flags.spots).split(',') : [null];
      const extra = Object.fromEntries(parseSettings(flags.extra).map((s) => [s.key, s.value]));
      const { was, off, on: allOn } = await presets();
      const on = { ...allOn, ...extra };
      const t0 = Date.now();
      const out = { viewport: await probe(() => [innerWidth, innerHeight, devicePixelRatio]), walk, spin, ms, spots: [] };
      try {
        for (const sp of spotList) {
          const row = { spot: sp ?? (await where()) };
          await setOurs(off);
          row.off = await perfRun(sp, ms, walk, spin);
          await setOurs(on);
          row.on = await perfRun(sp, ms, walk, spin);
          if (flags.ablate) {
            const only = flags.only ? String(flags.only).split(',') : null;
            const keys = Object.keys(on).filter((k) => JSON.stringify(on[k]) !== JSON.stringify(off[k]) && (!only || only.includes(k)));
            const abl = [];
            for (const k of keys) {
              await setOurs({ ...on, [k]: off[k] });
              const r = await perfRun(sp, ms, walk, spin);
              abl.push({
                without: k,
                gpuP50: r.gpuP50,
                gpuP95: r.gpuP95,
                frameP95: r.frameP95,
                over25: r.over25,
                savesGpuP50: row.on.gpuP50 !== null && r.gpuP50 !== null ? Math.round((row.on.gpuP50 - r.gpuP50) * 100) / 100 : null,
                savesGpuP95: row.on.gpuP95 !== null && r.gpuP95 !== null ? Math.round((row.on.gpuP95 - r.gpuP95) * 100) / 100 : null,
              });
            }
            abl.sort((a, b) => (b.savesGpuP50 ?? 0) - (a.savesGpuP50 ?? 0));
            row.ablate = abl;
          }
          out.spots.push(row);
        }
      } finally {
        await setOurs(was);
      }
      out.seconds = Math.round((Date.now() - t0) / 100) / 10;
      return out;
    },

    /**
     * A CPU profile of the page while walking and spinning (B8): Chrome's sampling profiler over CDP for `--ms`, then the functions
     * with the most self time (`--top` 25) and the time per script file. `--file name` also saves the raw .cpuprofile in the shots
     * folder (open it in the browser's DevTools, Performance tab).
     */
    async profile({ flags = {} } = {}) {
      const ms = Number(flags.ms ?? 8000);
      const spin = flags.spin === undefined || flags.spin === true ? 120 : Number(flags.spin);
      const page = getPage();
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Profiler.enable');
      await cdp.send('Profiler.setSamplingInterval', { interval: 200 });
      await cdp.send('Profiler.start');
      await probe(
        async ([dur, sp]) => {
          const d = window.__flyffDebug;
          d.test.forceInput(1, dur + 200);
          const t0 = performance.now();
          await new Promise((res) => {
            const step = (t) => {
              const s = d.self()?.pos;
              if (s && sp) d.test.setCamera({ pos: [s[0], s[1] + 1.2, s[2]], yaw: ((t - t0) / 1000) * sp, pitch: -20, dist: 12 });
              if (t - t0 < dur) requestAnimationFrame(step);
              else res(null);
            };
            requestAnimationFrame(step);
          });
          d.test.setCamera(null);
        },
        [ms, spin],
      );
      const { profile } = await cdp.send('Profiler.stop');
      await cdp.detach();
      if (flags.file) {
        mkdirSync(shotsDir, { recursive: true });
        writeFileSync(join(shotsDir, `${stamp()}-${flags.file}.cpuprofile`), JSON.stringify(profile));
      }
      // self time per node: samples x interval (timeDeltas)
      const byId = new Map(profile.nodes.map((n) => [n.id, n]));
      const self = new Map();
      for (let i = 0; i < profile.samples.length; i++) {
        const dt = (profile.timeDeltas[i] ?? 0) / 1000;
        self.set(profile.samples[i], (self.get(profile.samples[i]) ?? 0) + dt);
      }
      const fn = new Map();
      const file = new Map();
      for (const [id, t] of self) {
        const n = byId.get(id);
        if (!n) continue;
        const cf = n.callFrame;
        const url = (cf.url || '(native)').replace(/^.*\/src\//, 'src/').replace(/\?.*$/, '');
        const key = `${cf.functionName || '(anonymous)'}  ${url}:${cf.lineNumber + 1}`;
        fn.set(key, (fn.get(key) ?? 0) + t);
        file.set(url, (file.get(url) ?? 0) + t);
      }
      const top = (m, k) => [...m].sort((a, b) => b[1] - a[1]).slice(0, k).map(([name, t]) => `${t.toFixed(0).padStart(6)} ms  ${name}`);
      const total = [...self.values()].reduce((a, b) => a + b, 0);
      return { ms, totalSampledMs: Math.round(total), functions: top(fn, Number(flags.top ?? 25)), files: top(file, 15) };
    },

    /**
     * What happens in the long frames (B8, 2026-12-15: stutters while walking and turning): walks and spins the camera (`--spin`,
     * default 120 deg/s) for `--ms`, and for every frame longer than `--over` ms (30) records the loop's slowest sections of that
     * iteration and what changed since the frame before: shader programs, textures, upload bytes, VRAM, lands, statics. `--set` first.
     */
    async hitches({ flags = {} } = {}) {
      const ms = Number(flags.ms ?? 8000);
      const spin = flags.spin === undefined || flags.spin === true ? 120 : Number(flags.spin);
      const over = Number(flags.over ?? 30);
      const list = parseSettings(flags.set);
      return withSettings(list, async () => {
        await frames(10);
        return probe(
          async ([dur, sp, ov]) => {
            const d = window.__flyffDebug;
            d.test.forceInput(1, dur + 200);
            const t0 = performance.now();
            const snap = () => {
              const s = d.render.stats();
              const l = d.loop();
              return {
                frames: s.frames,
                programs: s.programs,
                textures: s.textures,
                vram: s.vramMb,
                upload: s.uploadBytes,
                lands: s.landsResident,
                statics: s.visibleStatics,
                movers: s.visibleMovers,
                cpuDraw: s.cpuDrawMs,
                sections: Object.fromEntries(Object.entries(l.sections ?? {}).map(([k, v]) => [k, v.last])),
              };
            };
            let prev = snap();
            let last = Number.NaN;
            const long = [];
            let n = 0;
            const gaps = [];
            await new Promise((res) => {
              const step = (t) => {
                const s = d.self()?.pos;
                if (s && sp) d.test.setCamera({ pos: [s[0], s[1] + 1.2, s[2]], yaw: ((t - t0) / 1000) * sp, pitch: -20, dist: 12 });
                const cur = snap();
                if (cur.frames !== prev.frames) {
                  if (!Number.isNaN(last)) {
                    const gap = t - last;
                    gaps.push(gap);
                    if (gap > ov) {
                      const secs = Object.entries(cur.sections).sort((a, b) => b[1] - a[1]).slice(0, 3).map(([k, v]) => `${k} ${v.toFixed(1)}`);
                      long.push({
                        at: Math.round(t - t0),
                        gap: Math.round(gap),
                        slowest: secs.join(', '),
                        cpuDraw: Math.round(cur.cpuDraw * 10) / 10,
                        newPrograms: cur.programs - prev.programs,
                        newTextures: cur.textures - prev.textures,
                        uploadKb: Math.round((cur.upload ?? 0) / 1024),
                        vramMb: Math.round((cur.vram - prev.vram) * 10) / 10,
                        lands: cur.lands - prev.lands,
                        statics: cur.statics - prev.statics,
                      });
                    }
                  }
                  last = t;
                  n++;
                }
                prev = cur;
                if (t - t0 < dur) requestAnimationFrame(step);
                else res(null);
              };
              requestAnimationFrame(step);
            });
            d.test.setCamera(null);
            const sorted = [...gaps].sort((a, b) => a - b);
            return {
              frames: n,
              p50: Math.round(sorted[Math.floor(sorted.length / 2)] ?? 0),
              p99: Math.round(sorted[Math.floor(sorted.length * 0.99)] ?? 0),
              over: long.length,
              long,
            };
          },
          [ms, spin, over],
        );
      });
    },

    /**
     * The GPU / CPU cost of each upgrade, robust to drift (another game on the same GPU, clocks): standing, the camera fixed, it
     * alternates All on (+ `--extra`) and All on minus one key `--reps` times (`--ms` each) and reports the median of the paired
     * differences, sorted by cost. `perfcost [--spot name] [--cam yaw,pitch,dist] [--reps 5] [--ms 500] [--only k1,k2] [--extra k=v] [--offval k=v] [--hour 23]`
     */
    async perfcost({ flags = {} } = {}) {
      const reps = Number(flags.reps ?? 5);
      const ms = Number(flags.ms ?? 500);
      const extra = Object.fromEntries(parseSettings(flags.extra).map((s) => [s.key, s.value]));
      const { was, off: offBase, on: allOn } = await presets();
      const on = { ...allOn, ...extra };
      // --offval k=v: the value a key is ablated to (for keys whose default is on, like worldEffects, or a slider: outlineWidth=2)
      const off = { ...offBase, ...Object.fromEntries(parseSettings(flags.offval).map((s) => [s.key, s.value])) };
      const t0 = Date.now();
      if (flags.spot) {
        await h.spot({ pos: [String(flags.spot)] });
        const spots = JSON.parse(readFileSync(join(harnessDir, 'spots.json'), 'utf8'));
        const pose = flags.cam ? String(flags.cam).split(',') : spots[String(flags.spot)]?.cam;
        if (pose) await cmds.cam({ pos: pose.map(String) });
      } else if (flags.cam) await cmds.cam({ pos: String(flags.cam).split(',') });
      if (flags.hour !== undefined) await cmds.time({ pos: [String(flags.hour)] });
      const med = (a) => {
        const s = a.filter((x) => x !== null).sort((x, y) => x - y);
        return s.length ? Math.round(s[Math.floor(s.length / 2)] * 100) / 100 : null;
      };
      const measure = async (patch) => {
        await setOurs(patch);
        await frames(20);
        return sample(ms, false);
      };
      const only = flags.only ? String(flags.only).split(',') : null;
      const keys = Object.keys(on).filter((k) => JSON.stringify(on[k]) !== JSON.stringify(off[k]) && (!only || only.includes(k)));
      const rows = [];
      let base = null;
      try {
        // the whole set, for scale
        const tot = { gpu: [], cpu: [] };
        for (let i = 0; i < reps; i++) {
          const a = await measure(on);
          const b = await measure(off);
          tot.gpu.push(a.gpuP50 - b.gpuP50);
          tot.cpu.push(a.cpuP50 - b.cpuP50);
          base = { on: a, off: b };
        }
        rows.push({ key: 'ALL', gpuMs: med(tot.gpu), cpuMs: med(tot.cpu), spread: [Math.min(...tot.gpu), Math.max(...tot.gpu)].map((x) => Math.round(x * 100) / 100) });
        for (const k of keys) {
          const d = { gpu: [], cpu: [], calls: [] };
          for (let i = 0; i < reps; i++) {
            const a = await measure(on);
            const b = await measure({ ...on, [k]: off[k] });
            if (a.gpuP50 !== null && b.gpuP50 !== null) d.gpu.push(a.gpuP50 - b.gpuP50);
            if (a.cpuP50 !== null && b.cpuP50 !== null) d.cpu.push(a.cpuP50 - b.cpuP50);
            d.calls.push(a.drawCalls - b.drawCalls);
          }
          rows.push({
            key: k,
            gpuMs: med(d.gpu),
            cpuMs: med(d.cpu),
            drawCalls: med(d.calls),
            spread: d.gpu.length ? [Math.min(...d.gpu), Math.max(...d.gpu)].map((x) => Math.round(x * 100) / 100) : null,
          });
        }
      } finally {
        await setOurs(was);
        if (flags.hour !== undefined) await cmds.time({ pos: ['off'] });
      }
      rows.sort((a, b) => (b.gpuMs ?? 0) - (a.gpuMs ?? 0));
      return {
        at: await where(),
        viewport: await probe(() => [innerWidth, innerHeight, devicePixelRatio]),
        base: base && { onGpu: base.on.gpuP50, offGpu: base.off.gpuP50, onCpu: base.on.cpuP50, offCpu: base.off.cpuP50, onCalls: base.on.drawCalls, offCalls: base.off.drawCalls },
        rows,
        seconds: Math.round((Date.now() - t0) / 100) / 10,
      };
    },
  };

  // ---- perf: frame times while walking ----------------------------------------------------------------------------------------

  /** Samples every frame for `ms`: the rAF interval, the GPU time (`render.stats().gpuMs`, the timer query of a recent frame) and the
   * CPU draw time; walking forward when `walk`. Returns the summary (ms). */
  const sample = (ms, walk, spin = 0) =>
    probe(
      async ([dur, w, sp]) => {
        const d = window.__flyffDebug;
        if (w) d.test.forceInput(1, dur + 200);
        // the user's stress test: the camera spins around the character while it walks (sp degrees a second), pitched a little down
        const t0spin = performance.now();
        const spinCam = () => {
          if (!sp) return;
          const s = d.self()?.pos;
          if (!s) return;
          const yaw = ((performance.now() - t0spin) / 1000) * sp;
          d.test.setCamera({ pos: [s[0], s[1] + 1.2, s[2]], yaw, pitch: -20, dist: 12 });
        };
        const gaps = [];
        const gpu = [];
        const cpu = [];
        let calls = 0;
        let tris = 0;
        let n = 0;
        await new Promise((res) => {
          const t0 = performance.now();
          // a frame counts when the renderer drew one (`stats().frames` moved): with a frame cap, rAF also fires on skipped refreshes
          let last = Number.NaN;
          let drawn = d.render.stats().frames;
          const step = (t) => {
            spinCam();
            const s = d.render.stats();
            if (s.frames !== drawn) {
              drawn = s.frames;
              if (!Number.isNaN(last)) gaps.push(t - last);
              last = t;
            }
            if (typeof s.gpuMs === 'number') gpu.push(s.gpuMs);
            if (typeof s.cpuDrawMs === 'number') cpu.push(s.cpuDrawMs);
            calls += s.drawCallsTotal ?? 0;
            tris += s.triangles ?? 0;
            n++;
            if (t - t0 < dur) requestAnimationFrame(step);
            else res(null);
          };
          requestAnimationFrame(step);
        });
        const q = (a, p) => {
          if (!a.length) return null;
          const s = [...a].sort((x, y) => x - y);
          return Math.round(s[Math.min(s.length - 1, Math.floor(p * s.length))] * 100) / 100;
        };
        const sum = gaps.reduce((a, b) => a + b, 0);
        return {
          fps: Math.round((gaps.length * 1000) / Math.max(1, sum)),
          frameP50: q(gaps, 0.5),
          frameP95: q(gaps, 0.95),
          frameP99: q(gaps, 0.99),
          frameMax: q(gaps, 1),
          over25: gaps.filter((g) => g > 25).length,
          over50: gaps.filter((g) => g > 50).length,
          gpuP50: q(gpu, 0.5),
          gpuP95: q(gpu, 0.95),
          gpuMax: q(gpu, 1),
          cpuP50: q(cpu, 0.5),
          cpuP95: q(cpu, 0.95),
          drawCalls: Math.round(calls / Math.max(1, n)),
          triangles: Math.round(tris / Math.max(1, n)),
          frames: gaps.length,
        };
      },
      [ms, walk, spin],
    ).finally(() => (spin ? probe(() => window.__flyffDebug.test.setCamera(null)) : null));

  /** One run: back to the spot (walks drift), warm up walking, then measure. */
  async function perfRun(spotName, ms, walk, spin = 0) {
    if (spotName) await h.spot({ pos: [spotName] });
    await frames(10);
    await sample(1200, walk, spin); // warm: models, shaders, lands along the path
    if (spotName) await h.spot({ pos: [spotName] });
    await frames(10);
    return sample(ms, walk, spin);
  }

  /** Our stored settings: all on (`allOn()`, plus extras) and all off (`reset()`), read back from the page. */
  const presets = () =>
    probe(() => {
      const g = window.__flyffDebug.ours.graphics;
      const was = { ...g.state().stored };
      g.reset();
      const off = { ...g.state().stored };
      g.allOn();
      const on = { ...g.state().stored };
      g.set(was);
      return { was, off, on };
    });
  const setOurs = (patch) =>
    probe((p) => {
      const g = window.__flyffDebug.ours.graphics;
      g.reset();
      g.set(p);
    }, patch);

  const fmt = (list) => list.map((s) => `${s.key}=${s.value}`).join(',');
  const where = async () => {
    const p = await probe(() => window.__flyffDebug.self()?.pos ?? [0, 0, 0]);
    return `@${Math.round(p[0])},${Math.round(p[2])}`;
  };

  return cmds;
}
