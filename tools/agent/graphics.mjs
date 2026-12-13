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
  };

  const fmt = (list) => list.map((s) => `${s.key}=${s.value}`).join(',');
  const where = async () => {
    const p = await probe(() => window.__flyffDebug.self()?.pos ?? [0, 0, 0]);
    return `@${Math.round(p[0])},${Math.round(p[2])}`;
  };

  return cmds;
}
