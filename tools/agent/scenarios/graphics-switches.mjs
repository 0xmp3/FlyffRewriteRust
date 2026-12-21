// Ours: do the switches of the graphics upgrades behave (issue #84)? Not how they look or what they cost: those were reviewed on
// screen (docs/graphics-checks.md). How to run it: docs/graphics-checks.md.
//
//   upstream   every upgrade off = the picture of upstream's own client (`upstream-web.mjs`) at the same views, hours and clock
//   toggle     every setting, in game: on changes the picture, off again gives back the picture from before, pixel by pixel
//   timing     the settings no picture shows: the frame limit, the fade of new monsters
//   combos     all on / all off, and the groups that share state, switched on and off in every order
//   options    the Upgrades tab itself: every setting has a row, and a real click on each check box and radio arrives in the store
//   reload     what is set survives a reload, and nothing is left on after a reload with everything off
//   console    a walk through a few areas at day and night, all on and all off: no error or warning upstream's client does not have
//
// Flags: `--parts a,b` (default all), `--only key,key` (the toggle part), `--upstream <url>`.
//
// Pictures are compared with the client's clock stopped (clock.mjs), the HUD hidden. A view is photographed until two pictures in a row
// are the same, so loading and the clouds' frame history have settled.

import { diffPng, maskedDiff, stableDiff } from '../pixels.mjs';

const UPSTREAM = 'http://127.0.0.1:5185';
/** Colour steps (of 255) a pixel may differ by: the clouds are dithered over frames and settle to within a step or two. */
const TOLERANCE = 3;
/** The share of a picture the exact checks may leave out (moving pixels, other characters' boxes; the crowded plaza masks ~30 %):
 * beyond it a leftover could hide there, so the check fails. The upstream and reload checks compare at least 60 % likewise. */
const UNSTABLE_MAX = 0.4;

// ---- what each setting needs to show ------------------------------------------------------------------------------------------
// `on`: the value that must change the picture (default: true, or 10 / 0 for a slider away from its default); `with`: settings it
// depends on; `view`: where it shows. `state`: no picture can show it (timing), its effect is read from the probe instead.

const VIEWS = {
  plaza: { spot: 'flaris-plaza', cam: [0, -8, 12], hour: 12 },
  plazaNight: { spot: 'flaris-plaza', cam: [0, -8, 12], hour: 23 },
  // the character close up where nobody walks by (a passer-by's box would cover it)
  close: { spot: 'user-cliff', cam: [30, -10, 4], hour: 10 },
  closeNight: { spot: 'user-cliff', cam: [30, -10, 4], hour: 23 },
  ground: { spot: 'flaris-bridge-north', cam: [200, -30, 12], hour: 10 },
  field: { spot: 'flaris-aibatt-field', cam: [180, -12, 14], hour: 10 },
  lamps: { spot: 'flaris-house-lights', cam: [180, -15, 10], hour: 23 },
  pond: { spot: 'flaris-bridge-pond', cam: [270, -25, 10], hour: 12 },
  sky: { spot: 'user-spot', cam: [0, 20, 12], hour: 12 },
  skyNight: { spot: 'user-spot', cam: [0, 20, 12], hour: 23 },
  cliff: { spot: 'user-cliff', cam: [270, -8, 12], hour: 12 },
  high: { spot: 'flaris-plaza', cam: [0, -20, 12], hour: 12, up: 150 },
  lodestar: { spot: 'saintmorning-lodestar', cam: [0, -10, 16], hour: 12 },
};

// `eased`: the setting eases over real time, which a stopped clock never runs; checked through the client's own values (`easedCheck`).
// `restarts`: switched back on, its effects start their animation anew, so only "on shows" is a picture; the rest the counts.
// `wet`: the ground fully wet at once (`rainTune`; it dries and wets over minutes).
// `cover`: the sky clouds' cover for the view (`cloudTune`), so there are clouds to cast shadows.
const SETTINGS = {
  anisotropy: { view: 'ground', on: 16 },
  trilinear: { view: 'ground' },
  fxaa: { view: 'plaza' },
  alphaToCoverage: { view: 'field' },
  groundDetail: { view: 'ground' },
  rimLight: { view: 'close' },
  rimLevel: { view: 'close', on: 10, with: { rimLight: true } },
  charShade: { view: 'close' },
  charShadeLevel: { view: 'close', on: 10, with: { charShade: true } },
  metalGlint: { view: 'close', weapon: true },
  metalLevel: { view: 'close', on: 10, with: { metalGlint: true }, weapon: true },
  skyLight: { view: 'plaza' },
  skyLevel: { view: 'plaza', on: 10, with: { skyLight: true } },
  softShadows: { view: 'field' },
  sunShadows: { view: 'ground' },
  sunLevel: { view: 'ground', on: 0, with: { sunShadows: true } },
  smoothSun: { eased: 'sun' },
  oneSun: { view: 'ground' },
  moonLevel: { view: 'plazaNight', on: 10, with: { oneSun: true } },
  pixelLight: { view: 'ground' },
  bakedLevel: { view: 'ground', on: 0 },
  pointLights: { view: 'lamps' },
  pointLevel: { view: 'lamps', on: 10, with: { pointLights: true } },
  ambientOcclusion: { view: 'plaza' },
  aoLevel: { view: 'plaza', on: 10, with: { ambientOcclusion: true } },
  colourGrade: { view: 'plazaNight' },
  gradeLevel: { view: 'plazaNight', on: 10, with: { colourGrade: true } },
  bloom: { view: 'lamps' },
  bloomLevel: { view: 'lamps', on: 10, with: { bloom: true } },
  softParticles: { view: 'close', sfx: 281 },
  effectLight: { view: 'closeNight', sfx: 281 },
  effectLevel: { view: 'closeNight', sfx: 281, on: 10, with: { effectLight: true } },
  richEffects: { view: 'close', sfx: 281 },
  outlineMode: { view: 'plaza', on: 2 },
  outlineWidth: { view: 'plaza', on: 10, with: { outlineMode: 2 } },
  windSway: { view: 'field' },
  windLevel: { view: 'field', on: 10, with: { windSway: true } },
  grassTest: { view: 'field' },
  grassHeight: { view: 'field', on: 10, with: { grassTest: true } },
  grassStyle: { view: 'field', on: 1, with: { grassTest: true } },
  worldEffects: { view: 'lodestar', on: false, restarts: true },
  betterWater: { view: 'pond' },
  waterReflect: { view: 'pond', on: 2, with: { betterWater: true } },
  modelDetail: { view: 'plaza', on: 2 },
  objectRange: { view: 'plaza', on: 2 },
  rangeFade: { view: 'plaza', with: { objectRange: 1 } },
  sharpText: { view: 'close', hud: true },
  viewDistance: { view: 'cliff', on: 2 },
  viewHeight: { eased: 'height' },
  skyClouds: { view: 'sky', on: 2 },
  skyBackdrop: { view: 'sky', on: 1 },
  nightSky: { view: 'skyNight', on: 1 },
  nightDark: { view: 'plazaNight', on: 10 },
  cloudShadows: { view: 'ground', with: { skyClouds: 2 }, cover: 0.6 },
  cloudSea: { view: 'cliff', on: 1 },
  rainLook: { view: 'plaza', weather: 'rain' },
  rainLevel: { view: 'plaza', weather: 'rain', on: 10, with: { rainLook: true } },
  wetGround: { view: 'plaza', weather: 'rain', with: { rainLook: true }, wet: true },
  // timing only
  frameCap: { state: true, on: 30 },
  // both on by default: switched OFF and back (timingPart)
  evenPacing: { state: true, on: false },
  cameraSpan: { state: true, on: false },
  moverFade: { state: true },
};

/** The groups that share state: every member, and the order they are switched in does not matter. */
const COMBOS = [
  // the clouds are dithered over frames: switched on in another order they settle a few colour steps apart, and now and then a
  // handful of pixels further (4 px at 16 steps once, 2026-12-21): up to `slack` pixels may differ. A real leftover is far more (the
  // painted dome left hidden: 357,000 px)
  { name: 'sky clouds + cloud shadows + cloud sea', view: 'cliff', set: { skyClouds: 2, cloudShadows: true, cloudSea: 1 }, tolerance: 12, slack: 100 },
  { name: 'night sky + night darkness', view: 'skyNight', set: { nightSky: 1, nightDark: 10 } },
  { name: 'view distance + see far when high', view: 'high', set: { viewDistance: 2, viewHeight: true } },
  { name: 'object range + edge fade', view: 'plaza', set: { objectRange: 1, rangeFade: true } },
  { name: 'one sun + smooth sun + shadows from everything', view: 'ground', set: { oneSun: true, smoothSun: true, sunShadows: true } },
  { name: 'better water + reflections', view: 'pond', set: { betterWater: true, waterReflect: 2 } },
  { name: 'rich effects + glow + outlines', view: 'lamps', set: { richEffects: true, bloom: true, outlineMode: 2 } },
];

/**
 * The chat box takes the focus by a click into its edit line: that also closes a menu or a dialog that held the focus (an NPC's dialog
 * a walk opened, the start menu; an Escape could open the start menu itself, 2026-12-21).
 */
async function focusChat(h) {
  const input = h.page.locator('.wnd[aria-label="Chatting"] input, .wnd[aria-label="Chatting"] textarea').filter({ visible: true }).first();
  if (await input.count()) await input.click({ force: true }).catch(() => {});
  await h.sleep(300);
}

/** A GM command; once in a while the chat box does not take the focus at once: once more after a click into it. */
async function gm(h, ...words) {
  return h.gm({ pos: words }).catch(async () => {
    await focusChat(h);
    return h.gm({ pos: words });
  });
}

/** A GM teleport to a spot; a dialog a walk opened (an NPC's), the start menu or a slow chat box can hold the focus: once more. */
async function travel(h, spot) {
  return h.spot({ pos: [spot] }).catch(async () => {
    await focusChat(h);
    return h.spot({ pos: [spot] });
  });
}

export default async function graphicsSwitches(h, { flags = {} }) {
  // it logs in, spawns monsters and creates items: never on the user's game (:5173 / :8080) unless asked with --user-ports
  const here = new URL(h.page.url()).port;
  if (['5173', '8080'].includes(here) && !flags['user-ports'])
    throw new Error(`the harness points at :${here}, the user's game: run it on a test home (FLYFF_URL, docs/graphics-checks.md) or pass --user-ports`);
  const parts = flags.parts ? String(flags.parts).split(',') : ['upstream', 'toggle', 'timing', 'combos', 'options', 'reload', 'console'];
  const only = flags.only ? new Set(String(flags.only).split(',')) : null;
  const upstream = flags.upstream ?? UPSTREAM;
  const failures = [];
  const result = {};
  const check = (ok, what, data) => {
    if (!ok) failures.push(what);
    h.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`, data);
  };

  // ---- the page -----------------------------------------------------------------------------------------------------------------
  const ev = (fn, arg) => h.page.evaluate(fn, arg);
  const reset = () => ev(() => window.__flyffDebug.ours?.graphics.reset());
  const set = (patch) =>
    ev((p) => {
      const g = window.__flyffDebug.ours.graphics;
      g.set(p);
      g.snap();
    }, patch);
  const stored = () => ev(() => window.__flyffDebug.ours.graphics.state().stored);
  const frames = (n) =>
    ev((k) => new Promise((r) => {
      let i = 0;
      const step = () => (++i >= k ? r(null) : requestAnimationFrame(step));
      requestAnimationFrame(step);
    }), n);

  /** Upstream's own options for every page: a shadow map and MSAA, else some upgrades have nothing to act on. */
  const base = () =>
    ev(() => {
      const t = window.__flyffDebug.test;
      t.setOption('render.shadow', 0);
      t.setOption('render.msaa', 4);
    });

  /** In the world and no loading screen up (the client stays `InGame` while it loads a new area behind its loading screen). */
  const loaded = () =>
    h.page.waitForFunction(
      () => window.__flyffDebug.state() === 'InGame' && ![...document.querySelectorAll('[data-testid="loading-screen"]')].some((e) => e.getBoundingClientRect().width > 0),
      undefined,
      { timeout: 60_000, polling: 200 },
    ).catch(async (e) => {
      const why = await ev(() => ({ state: window.__flyffDebug.state(), clock: window.__oursClock.frozen(), now: performance.now(), loop: window.__flyffDebug.loop() })).catch(() => null);
      throw new Error(`still loading after 60 s: ${JSON.stringify(why)?.slice(0, 600)} (${e.message.split('\n')[0]})`);
    });
  let at = null;
  /** Stands at a view with the clock stopped. `scenery`: the camera in front of the character, so only the world is in the picture. */
  async function stand(view, { scenery = false, hour = view.hour, fresh = false } = {}) {
    await h.thaw();
    if (fresh || at !== view.spot) {
      await ev(() => window.__flyffDebug.test.hideHud(false));
      await travel(h, view.spot);
    }
    const moved = at !== view.spot;
    at = view.spot;
    await loaded();
    // the arrival effect of a teleport plays a few seconds: on a stopped clock it would stay in the picture
    if (moved) await h.sleep(3000);
    await ev(([a]) => window.__flyffDebug.test.setGameClock(a, 0), [hour]);
    const aim = async () => {
      await ev(
        ([yaw, pitch, dist, up, ahead]) => {
          const s = window.__flyffDebug.self().pos;
          const r = (yaw * Math.PI) / 180;
          const k = ahead ? dist + 4 : 0;
          window.__flyffDebug.test.setCamera({ pos: [s[0] + Math.sin(r) * k, s[1] + 1.2 + up, s[2] + Math.cos(r) * k], yaw, pitch, dist });
        },
        [...view.cam, view.up ?? 0, scenery],
      );
      await frames(10);
      await h.settle();
    };
    await aim();
    await ev(() => window.__oursClock.freeze());
    await ev(() => window.__flyffDebug.ours?.graphics.snap());
    await frames(5);
  }

  /** The picture once it no longer changes (at most `tries` pictures); `noise` = how the last two differ. */
  async function shoot({ hud = false, tries = 12 } = {}) {
    await loaded();
    if (!hud) await ev(() => window.__flyffDebug.test.hideHud(true));
    // with the HUD: the windows that change by themselves (the minimap's dots, new chat lines) closed
    else await ev(() => ['APP_NAVIGATOR', 'APP_COMMUNICATION_CHAT', 'APP_INFO_NOTICE'].forEach((a) => window.__flyffDebug.ui.close(a)));
    await frames(8);
    await h.settle();
    let prev = await h.page.screenshot({ type: 'png' });
    let noise = null;
    for (let i = 0; i < tries; i++) {
      await frames(8);
      const next = await h.page.screenshot({ type: 'png' });
      noise = diffPng(prev, next, TOLERANCE);
      prev = next;
      if (noise.changed === 0) break;
    }
    // two more: what still changes without the clock (sparkles, eye blinks) shows up and is left out (`stableDiff`)
    const pngs = [prev];
    for (let i = 0; i < 2; i++) {
      await frames(8);
      pngs.push(await h.page.screenshot({ type: 'png' }));
    }
    // where the characters are drawn (the own one with room for its effects), in picture pixels: the overlay's boxes of the near ones,
    // and for every character 8 m and more from the camera a box of 2.4 x 3 m around its feet, projected through the test camera (the far
    // ones have no overlay box)
    const rects = await ev(() => {
      const d = window.__flyffDebug;
      const self = d.self()?.objId;
      const list = d.entities();
      const ids = list.map((e) => e.objId);
      const k = devicePixelRatio;
      const out = (d.overlay?.bounds?.(ids) ?? [])
        .map((b, i) => (b && b.w > 0 ? { b, own: ids[i] === self, pad: ids[i] === self ? Math.max(b.w, b.h) : 24 } : null))
        .filter(Boolean)
        .map(({ b, own, pad }) => ({ own, r: [(b.x - pad) * k, (b.y - pad) * k, (b.w + 2 * pad) * k, (b.h + 2 * pad) * k] }));
      const pose = d.qa?.camera?.();
      if (!pose) return out;
      // the test camera as qaHooks.ts cameraFromPose builds it (LH, 45 degrees vertical field of view)
      const R = Math.PI / 180;
      const cy = Math.cos(pose.pitch * R);
      const f = [Math.sin(pose.yaw * R) * cy, Math.sin(pose.pitch * R), Math.cos(pose.yaw * R) * cy];
      const eye = pose.pos.map((v, i) => v - f[i] * pose.dist);
      const rl = Math.hypot(f[2], f[0]) || 1;
      const r = [f[2] / rl, 0, -f[0] / rl];
      const u = [f[1] * r[2] - f[2] * r[1], f[2] * r[0] - f[0] * r[2], f[0] * r[1] - f[1] * r[0]];
      const W = innerWidth;
      const H = innerHeight;
      const t = Math.tan(Math.PI / 8);
      const project = (p) => {
        const q = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
        const z = q[0] * f[0] + q[1] * f[1] + q[2] * f[2];
        // near ones have the overlay's box; a box projected from close by would cover the screen
        if (z < 8) return null;
        const x = (q[0] * r[0] + q[1] * r[1] + q[2] * r[2]) / (z * t * (W / H));
        const y = (q[0] * u[0] + q[1] * u[1] + q[2] * u[2]) / (z * t);
        return [((x + 1) / 2) * W, ((1 - y) / 2) * H];
      };
      for (const e of list) {
        if (e.objId === self) continue;
        const p = e.drawnPos ?? e.pos;
        const pts = [];
        for (const dx of [-1.2, 1.2]) for (const dy of [-0.3, 2.8]) for (const dz of [-1.2, 1.2]) pts.push(project([p[0] + dx, p[1] + dy, p[2] + dz]));
        if (pts.some((x) => x === null)) continue;
        const xs = pts.map((x) => x[0]);
        const ys = pts.map((x) => x[1]);
        const x0 = Math.min(...xs) - 4;
        const y0 = Math.min(...ys) - 4;
        out.push({ own: false, r: [x0 * k, y0 * k, (Math.max(...xs) + 4 - x0) * k, (Math.max(...ys) + 4 - y0) * k] });
      }
      return out;
    });
    const others = rects.filter((x) => !x.own).map((x) => x.r);
    if (!hud) await ev(() => window.__flyffDebug.test.hideHud(false));
    return { png: prev, pngs, noise, rects: rects.map((x) => x.r), others };
  }
  // the characters other than the own one are left out: the server moves them whatever the page's clock does
  const diff = (a, b, tolerance = TOLERANCE) => stableDiff(a.pngs, b.pngs, tolerance, [...a.others, ...b.others]);

  async function enter(url) {
    at = null;
    await h.openAt(url);
    // a first visit can enter the world before the client's data bundles are in ("the client data ... is not loaded", seen once on
    // upstream's client, 2026-12-21): one more visit
    await h
      .login()
      .catch(async (e) => {
      h.log(`     login failed (${String(e.message).slice(0, 80)}), once more`);
      await h.openAt(url);
      return h.login();
    });
    await ev(() => (window.__oursCheckPage = true));
    // the same character state in every client: `login` toggles undying by the mode it reads, which upstream's client cannot show it
    await gm(h, 'noundying');
    await base();
    // the lines over the character after a login ("Current Level", "Playtime") stay forever on a stopped clock
    await h.page
      .waitForFunction(() => !(window.__flyffDebug.overlay?.texts() ?? []).some((t) => /Current Level|Playtime/.test(t.text)), undefined, { timeout: 30_000, polling: 500 })
      .catch(() => h.log('the level lines over the character did not go'));
  }

  /**
   * `fn` once more after the client reloaded its page: a real stall of a few seconds (shader compiles after All upgrades on) restarts the
   * game loop, and the client's watchdog counts its 30 s window in the page's own time, which stands still while the clock is stopped,
   * so two such stalls minutes apart reload the page (2026-12-21). The page comes back by itself, logged in, settings kept.
   */
  async function step(name, fn) {
    try {
      return await fn();
    } catch (e) {
      const back = await h.page
        .waitForFunction(() => window.__flyffDebug?.state?.() === 'InGame', undefined, { timeout: 60_000, polling: 500 })
        .then(() => true, () => false);
      // the page carries a mark from `enter`: a page without it was loaded again
      const reloaded = back && (await ev(() => window.__oursCheckPage !== true).catch(() => false));
      if (!reloaded) throw e;
      h.log(`     ${name}: the client reloaded its page (${String(e.message).slice(0, 80)}); once more`);
      at = null;
      await ev(() => (window.__oursCheckPage = true));
      await h.settle();
      await base();
      return fn();
    }
  }

  const ctx = { forget: () => (at = null), step, flags, h, ev, reset, set, stored, frames, base, stand, shoot, diff, enter, check, upstream, only, result, log: h.log };
  if (parts.includes('upstream')) await upstreamPart(ctx);
  if (parts.some((p) => p !== 'upstream' && p !== 'console')) await enter(undefined);
  if (parts.includes('toggle')) await togglePart(ctx);
  if (parts.includes('timing')) await timingPart(ctx);
  if (parts.includes('combos')) await combosPart(ctx);
  if (parts.includes('options')) await optionsPart(ctx);
  if (parts.includes('reload')) await reloadPart(ctx);
  if (parts.includes('console')) await consolePart(ctx);
  await h.thaw();
  await reset();
  if (failures.length) throw new Error(`${failures.length} failed: ${failures.join(' | ')}`);
  return result;
}

// ---- off = upstream ---------------------------------------------------------------------------------------------------------------

// Upstream's water, painted sky and flat cloud layers move with every frame drawn, not with the clock: their phase depends on each visit's
// history, so no two visits agree there (2026-12-21). Stopping the clock at the same time in every visit does not help (and a jump ahead
// once left upstream's client on a loading screen that a stopped clock never ends). These views look down at the ground, props and buildings only; the sky and the
// water are covered by the toggle part (each setting on and off again gives the same picture back). Not the monster field: monsters walk on
// the server whatever the page's clock does. Not the bridge: its river agrees between two upstream visits now and then by chance. Not
// the lit house: Flaris' flower house animates per frame too, and three visits show three frames.
/** The share of the compared pixels that may differ from upstream: birds and small critters the server moves. A setting left on
 * changes far more (the fog, the light, a whole layer); a leftover of a single prop is the toggle part's to find, pixel by pixel. */
const UPSTREAM_SLACK = 0.003;
const UPSTREAM_VIEWS = [
  ['plaza', 12], ['plaza', 18], ['plaza', 23], ['high', 12], ['high', 23], ['lodestar', 12], ['lodestar', 20],
].map(([v, hour]) => [v, hour, { ...VIEWS[v], cam: [VIEWS[v].cam[0], -45, VIEWS[v].cam[2] + 6] }]);

async function upstreamPart({ h, ev, enter, stand, shoot, diff, reset, set, upstream, check, result, flags }) {
  const round = async (url, prepare) => {
    await enter(url);
    await prepare?.();
    const out = [];
    for (const [i, [, hour, view]] of UPSTREAM_VIEWS.entries()) {
      h.log(`     ${url ?? 'ours'}: view ${i}`);
      await stand(view, { scenery: true, hour });
      out.push(await shoot());
    }
    await h.thaw();
    return out;
  };
  // upstream against itself first: what two visits of the same client differ by
  const ref = await round(upstream);
  if (await ev(() => 'ours' in window.__flyffDebug)) throw new Error(`${upstream} serves our client, not upstream's`);
  const again = await round(upstream);
  // the two that are on by default are not upstream's picture: the map effects (he drops them); off here like the rest
  const ours = await round(undefined, async () => {
    await reset();
    await set({ worldEffects: false });
  });
  // what moves between visits (water, animated models) and the characters are left out with a margin: ours must match upstream everywhere else
  result.upstream = UPSTREAM_VIEWS.map(([v, hour], i) => ({
    view: `${v} ${hour}h`,
    control: diff(ref[i], again[i]),
    ours: maskedDiff([...ref[i].pngs, ...again[i].pngs], ours[i].pngs, TOLERANCE, 8, [...ref[i].rects, ...again[i].rects, ...ours[i].rects]),
  }));
  for (const [i, r] of result.upstream.entries()) {
    // and most of the picture is compared at all
    const compared = 1280 * 800 - r.ours.masked;
    const ok = r.ours.changed <= UPSTREAM_SLACK * compared && compared > 0.4 * 1280 * 800;
    check(ok, `off = upstream: ${r.view}`, r);
    if (!ok || flags.save) for (const [n, x] of [['upstream', ref[i]], ['upstream2', again[i]], ['ours', ours[i]]]) await h.savePng(`upstream-${r.view.replace(' ', '-')}-${n}`, x.png);
  }
}

// ---- runtime toggles --------------------------------------------------------------------------------------------------------------

async function togglePart(ctx) {
  const { h, ev, stand, shoot, diff, reset, stored, check, only, result } = ctx;
  // the forced weather again after each change: a preset forced while Living weather was off would ease in from nothing
  const set = async (patch, s) => {
    await ctx.set(patch);
    if (s?.weather) await ev((w) => window.__flyffDebug.ours.graphics.weather(w, true), s.weather);
  };
  await reset();
  const all = await stored();
  for (const k of Object.keys(all)) if (!(k in SETTINGS)) check(false, `the setting ${k} has no check (SETTINGS)`);
  result.toggle = {};
  for (const [key, s] of Object.entries(SETTINGS)) {
    if (s.state || (only && !only.has(key))) continue;
    await ctx.step(key, () => toggleOne(ctx, set, key, s, all));
  }
}

async function toggleOne(ctx, set, key, s, all, attempt = 1) {
  const { h, ev, stand, shoot, diff, reset, check, result } = ctx;
  {
    if (s.eased) {
      await easedCheck(ctx, key, s);
      return;
    }
    const view = VIEWS[s.view];
    const off = all[key];
    const on = s.on ?? true;
    await reset();
    if (s.with) await set(s.with, s);
    if (s.weather) await ev((w) => window.__flyffDebug.ours.graphics.weather(w, true), s.weather);
    if (s.cover !== undefined) await ev((c) => window.__flyffDebug.ours.graphics.cloudTune(c), s.cover);
    if (s.wet) await ev(() => window.__flyffDebug.ours.graphics.rainTune(null, 1));
    if (s.weapon) await steel(h);
    await stand(view, { hour: s.hour ?? view.hour });
    if (s.sfx) {
      await ev((x) => window.__flyffDebug.agent.sfx(x), s.sfx);
      for (let i = 0; i < 12; i++) {
        await ev(() => window.__oursClock.step(50));
        await ev(() => new Promise((r) => requestAnimationFrame(r)));
      }
      await h.settle();
    }
    const a = await shoot(s);
    const sfx = () => ev(() => window.__flyffDebug.ours.graphics.state().worldSfx);
    const sfxBefore = await sfx();
    await set({ [key]: on }, s);
    const b = await shoot(s);
    await set({ [key]: off }, s);
    const c = await shoot(s);
    if (s.weather) await ev(() => window.__flyffDebug.ours.graphics.weather(null, true));
    if (s.cover !== undefined) await ev(() => window.__flyffDebug.ours.graphics.cloudTune(0));
    if (s.wet) await ev(() => window.__flyffDebug.ours.graphics.rainTune(null, null));
    if (s.restarts) {
      const sfxAfter = await sfx();
      const row = { on: diff(a, b), effects: [sfxBefore, sfxAfter] };
      result.toggle[key] = row;
      check(row.on.changed > 50, `${key}: on shows`, row);
      check(sfxAfter.shown === sfxBefore.shown && sfxAfter.effects === sfxBefore.effects && sfxBefore.shown > 0, `${key}: back on, the same effects again`, row);
      return;
    }
    const row = { on: diff(a, b), back: diff(a, c), noise: [a.noise.changed, b.noise.changed, c.noise.changed] };
    // a character setting that showed nothing: once more from a fresh teleport (the full run of 2026-12-21 once photographed the
    // cliff close-ups without a change three settings in a row, and the same settings showed alone)
    if (row.on.changed <= 50 && attempt === 1 && (s.view === 'close' || s.view === 'closeNight')) {
      h.log(`     ${key}: no change on the first attempt; once more`, row);
      ctx.forget();
      return toggleOne(ctx, set, key, s, all, 2);
    }
    result.toggle[key] = row;
    check(row.on.changed > 50, `${key}: on shows`, row);
    // what is left out (moving pixels, other characters' boxes) cannot hide a leftover: at most UNSTABLE_MAX of the picture
    check(row.back.changed === 0 && row.back.unstable <= UNSTABLE_MAX * 1280 * 800, `${key}: off leaves nothing`, row);
    // the pictures of a leftover, to look at (.dev/agent/shots)
    if (row.back.changed > 0 || row.on.changed <= 50) for (const [n, x] of [['before', a], ['on', b], ['after', c]]) await h.savePng(`toggle-${key}-${n}`, x.png);
  }
}

/** A steel Long Sword in the hand (`II_WEA_SWO_LONG` 23): Metal glint leaves the Wooden Sword's wood alone, so it shows little. */
async function steel(h) {
  const inHand = () => h.page.evaluate(() => window.__flyffDebug.features.inventory().equip.some((e) => e.part === 10 && e.itemId === 23));
  if (await inHand()) return;
  const inBag = () => h.page.evaluate(() => window.__flyffDebug.features.inventory().bag.find((i) => i.itemId === 23)?.objId ?? null);
  // the first item after a bag change can stay invisible to the client (harness.mjs `arm`): two
  if ((await inBag()) === null) {
    await gm(h, 'createitem', '23', '1');
    await gm(h, 'createitem', '23', '1');
    await h.pageUntil(() => window.__flyffDebug.features.inventory().bag.some((i) => i.itemId === 23), null, 3000);
  }
  const obj = await inBag();
  if (obj === null) throw new Error('steel: no Long Sword in the bag');
  await h.page.evaluate((x) => window.__flyffDebug.agent.useItem(x), obj);
  if (!(await h.pageUntil(() => window.__flyffDebug.features.inventory().equip.some((e) => e.part === 10 && e.itemId === 23), null, 3000)))
    throw new Error('steel: the Long Sword could not be equipped');
}

/** A setting that eases over real time: the client's own values, with the clock stepped on by hand. */
async function easedCheck({ h, ev, stand, reset, set, check, result }, key, s) {
  const step = async (ms) => {
    for (let t = 0; t < ms; t += 50) {
      await ev(() => window.__oursClock.step(50));
      await ev(() => new Promise((r) => requestAnimationFrame(r)));
    }
  };
  await reset();
  if (s.eased === 'height') {
    // the fog and the far plane grow with the camera's height over the own ground (eased over 0.35 s)
    await stand(VIEWS.high);
    const read = async () => {
      await step(1200);
      return ev(() => window.__flyffDebug.ours.graphics.state().view);
    };
    const off1 = await read();
    await set({ viewHeight: true });
    const on = await read();
    await set({ viewHeight: false });
    const off2 = await read();
    const row = { off1, on, off2 };
    result.toggle[key] = row;
    check(on.far > off1.far, `${key}: on shows (far plane)`, row);
    check(off2.far === off1.far && off2.steps === off1.steps, `${key}: off leaves nothing`, row);
  } else {
    // the light turns over a few seconds at 18:00 instead of jumping
    await stand(VIEWS.ground, { hour: 17 });
    const turn = async () => {
      await ev(() => window.__flyffDebug.test.setGameClock(17, 59));
      await ev(() => window.__flyffDebug.ours.graphics.snap());
      await step(500);
      await ev(() => window.__flyffDebug.test.setGameClock(18, 0));
      await step(150);
      const soon = await ev(() => window.__flyffDebug.ours.graphics.state().light.dir);
      await step(6000);
      const later = await ev(() => window.__flyffDebug.ours.graphics.state().light.dir);
      return { soon, later, moving: JSON.stringify(soon) !== JSON.stringify(later) };
    };
    const off1 = await turn();
    await set({ smoothSun: true });
    const on = await turn();
    await set({ smoothSun: false });
    const off2 = await turn();
    const row = { off1, on, off2 };
    result.toggle[key] = row;
    check(!off1.moving && on.moving, `${key}: on shows (the light still turning after the jump)`, row);
    check(!off2.moving, `${key}: off leaves nothing (the light jumps again)`, row);
  }
}

// ---- combinations ----------------------------------------------------------------------------------------------------------------

async function combosPart({ step, h, ev, stand, shoot, diff, reset, set, stored, check, result }) {
  result.combos = [];
  const note = (name, data, ok, pictures) => {
    if (!ok && pictures) for (const [n, x] of Object.entries(pictures)) void h.savePng(`combo-${name.replace(/\W+/g, '-')}-${n}`, x.png);
    result.combos.push({ name, ...data });
    check(ok, name, data);
  };
  await reset();
  const all = await stored();
  // everything on and off again at once, by what the two buttons do
  for (const v of ['plaza', 'lamps', 'pond', 'field', 'cliff', 'high']) await step(`all on, all off: ${v}`, async () => {
    await reset();
    await stand(VIEWS[v]);
    const a = await shoot();
    await ev(() => {
      const g = window.__flyffDebug.ours.graphics;
      g.allOn();
      g.snap();
    });
    const b = await shoot();
    await reset();
    await ev(() => window.__flyffDebug.ours.graphics.snap());
    const c = await shoot();
    const row = { on: diff(a, b), back: diff(a, c) };
    note(`all on, all off: ${v}`, row, row.on.changed > 50 && row.back.changed === 0 && row.back.unstable <= UNSTABLE_MAX * 1280 * 800, { before: a, after: c });
  });
  for (const c of COMBOS) await step(c.name, async () => {
    const keys = Object.keys(c.set);
    const orders = [keys, [...keys].reverse()];
    await reset();
    await stand(VIEWS[c.view]);
    const a = await shoot();
    const full = [];
    for (const order of orders) {
      for (const k of order) {
        await set({ [k]: c.set[k] });
        await shoot({ tries: 1 });
      }
      full.push(await shoot());
      // off one by one in the same order: so each member is also the first and the last to go
      for (const k of order) {
        await set({ [k]: all[k] });
        await shoot({ tries: 1 });
      }
      full.push(await shoot());
    }
    const [on1, off1, on2, off2] = full;
    const t = c.tolerance ?? TOLERANCE;
    const row = { shows: diff(a, on1, t), orders: diff(on1, on2, t), back: [diff(a, off1, t), diff(a, off2, t)] };
    const slack = c.slack ?? 0;
    note(c.name, row, row.shows.changed > 50 && row.orders.changed <= slack && row.back.every((d) => d.changed <= slack && d.unstable <= UNSTABLE_MAX * 1280 * 800));
    // each member off while the others stay = the others alone
    for (const k of keys) {
      const others = Object.fromEntries(Object.entries(c.set).filter(([n]) => n !== k));
      await reset();
      await set(others);
      const alone = await shoot();
      await set({ [k]: c.set[k] });
      await shoot({ tries: 1 });
      await set({ [k]: all[k] });
      const after = await shoot();
      const d = diff(alone, after, c.tolerance ?? TOLERANCE);
      note(`${c.name}: ${k} off, the others on`, { back: d }, d.changed <= (c.slack ?? 0) && d.unstable <= UNSTABLE_MAX * 1280 * 800);
    }
  });
  await reset();
  await h.thaw();
}

// ---- the Upgrades tab --------------------------------------------------------------------------------------------------------------

/** The mouse on a control of the options window by the text it shows; `near` = the row's label, for radios with common names. */
const controlAt = (h, text, near) =>
  h.page.evaluate(
    ([t, n]) => {
      const shown = (e) => !e.closest('[data-visible="false"]') && e.getBoundingClientRect().width > 0;
      const all = [...document.querySelectorAll('.wnd .ctrl')].filter(shown);
      const mid = (e) => {
        const r = e.getBoundingClientRect();
        return { x: r.x, y: r.y + r.height / 2, h: r.height };
      };
      // a button shows its title twice in its element (the face and the pressed face)
      const is = (e, s) => [s, s + s].includes((e.textContent ?? '').trim());
      const label = n === undefined ? null : all.find((e) => is(e, n));
      if (n !== undefined && !label) return null;
      const e = all.find((c) => is(c, t) && c !== label && (!label || Math.abs(mid(c).y - mid(label).y) < 8));
      return e ? [mid(e).x + mid(e).h / 2, mid(e).y] : null;
    },
    [text, near],
  );

async function optionsPart({ step, h, ev, reset, set, stored, check, result }) {
  await h.thaw();
  await ev(() => window.__flyffDebug.test.setCamera(null));
  await reset();
  const off = await stored();
  const seen = new Set();
  const click = async (at) => {
    await h.page.mouse.click(at[0], at[1]);
    await h.sleep(80);
  };
  const openTab = async () => {
    await h.applet({ pos: ['APP_OPTIONEX'] });
    await h.tab({ pos: ['Upgrades'] });
  };
  for (const cat of ['detail', 'light', 'sky', 'world', 'look', 'frames']) await step(`options ${cat}`, async () => {
    // after a reload of the page the window is closed again
    if (!(await ev(() => window.__flyffDebug.ours.graphics.tab().open))) await openTab();
    await reset();
    // every parent on, so the sliders that hide without it are there
    await ev(() => window.__flyffDebug.ours.graphics.set({ rimLight: true, charShade: true, metalGlint: true, rainLook: true, skyLight: true, sunShadows: true, oneSun: true, outlineMode: 2, windSway: true, grassTest: true, betterWater: true, effectLight: true, bloom: true, colourGrade: true, ambientOcclusion: true, pointLights: true, skyClouds: 2 }));
    const open = () => ev((c) => window.__flyffDebug.ours.graphics.tab(c), cat);
    await open();
    for (let page = 0; page < 6; page++) {
      await h.sleep(120);
      const t = await open();
      let fresh = 0;
      for (const r of t.rows) {
        if (seen.has(r.id) || r.kind === 'text') continue;
        seen.add(r.id);
        fresh++;
        const before = (await stored())[r.id];
        if (r.kind === 'check') {
          const at = await controlAt(h, r.label);
          if (!at) {
            check(false, `options: ${r.id} has no check box`);
            continue;
          }
          await click(at);
          const mid = (await stored())[r.id];
          await click(await controlAt(h, r.label));
          const end = (await stored())[r.id];
          check(mid === !before && end === before, `options: a click switches ${r.id}`, { before, mid, end });
        } else if (r.kind === 'choice' && r.choices.length <= 4) {
          const got = [];
          for (const c of r.choices) {
            const at = await controlAt(h, c, r.label);
            if (at) await click(at);
            got.push((await stored())[r.id]);
          }
          check(JSON.stringify(got) === JSON.stringify(r.id === 'anisotropy' ? [0, 8, 16] : r.choices.map((_, i) => i)), `options: every radio of ${r.id} arrives`, { got });
          await set({ [r.id]: before });
        } else if (r.kind === 'slider') {
          // the slider is a canvas of the page on the line of its label: pressed and dragged to each end
          const bar = await h.page.evaluate((label) => {
            const shown = (e) => !e.closest('[data-visible="false"]') && e.getBoundingClientRect().width > 0;
            const l = [...document.querySelectorAll('.wnd-page .ctrl')].filter(shown).find((e) => (e.textContent ?? '').trim() === label);
            if (!l) return null;
            const ly = l.getBoundingClientRect().y + l.getBoundingClientRect().height / 2;
            const c = [...document.querySelectorAll('.wnd-page canvas')].filter(shown).find((e) => Math.abs(e.getBoundingClientRect().y + e.getBoundingClientRect().height / 2 - ly) < 10);
            if (!c) return null;
            const b = c.getBoundingClientRect();
            return { x: b.x, y: b.y + b.height / 2, w: b.width };
          }, r.label);
          if (!bar) {
            check(false, `options: ${r.id} has no slider`);
            continue;
          }
          // a press beside the knob moves it one step that way (the original's sliders)
          const press = async (x) => {
            await h.page.mouse.click(x, bar.y);
            await h.sleep(150);
            return (await stored())[r.id];
          };
          const hi = await press(bar.x + bar.w - 2);
          const lo = await press(bar.x + 2);
          check((hi > before || before === 10) && lo < hi, `options: the slider of ${r.id} moves both ways`, { before, hi, lo });
          await set({ [r.id]: before });
        } else h.log(`     options: ${r.id} is a list, set through the store only`);
      }
      // the next screenful (the wheel over the rows)
      if (fresh === 0 || t.scroll + 1 >= t.contentHeight) break;
      const at = await controlAt(h, t.rows.at(-1)?.label ?? '');
      if (!at) break;
      await h.page.mouse.move(at[0], at[1]);
      await h.page.mouse.wheel(0, 400);
    }
  });
  for (const k of Object.keys(off)) check(seen.has(k), `options: ${k} has a row`);
  // the two buttons
  await reset();
  await click(await controlAt(h, 'All upgrades on'));
  const on = await stored();
  await click(await controlAt(h, 'All upgrades off'));
  const none = await stored();
  check(on.sunShadows === true && on.cloudSea === 1, 'options: All upgrades on');
  check(JSON.stringify(none) === JSON.stringify(off), 'options: All upgrades off = the defaults');
  await ev(() => window.__flyffDebug.ui.close('APP_OPTIONEX'));
  result.options = { rows: seen.size };
}

// ---- the settings only timing shows -------------------------------------------------------------------------------------------------

async function timingPart({ h, ev, reset, set, stand, check, result }) {
  await reset();
  await stand(VIEWS.plaza);
  await h.thaw();
  const fps = async () => {
    await h.sleep(1500);
    return ev(async () => {
      const a = window.__flyffDebug.render.stats().frames;
      const t = performance.now();
      await new Promise((r) => setTimeout(r, 2000));
      return Math.round(((window.__flyffDebug.render.stats().frames - a) * 1000) / (performance.now() - t));
    });
  };
  // three samples each: the PC may be busy (other builds), so a slow sample says nothing; a capped one over 31 does
  const fps3 = async () => [await fps(), await fps(), await fps()];
  const free = await fps3();
  await set({ frameCap: 30 });
  const capped = await fps3();
  await set({ frameCap: 0 });
  const back = await fps3();
  check(Math.max(...capped) <= 31 && Math.max(...back) > 40, 'frameCap: 30 caps the frames, off frees them', { free, capped, back });
  // even pacing (on by default): at a cap the display's rate does not divide, it rounds the aim down to whole display frames
  const pacing = () => ev(() => window.__flyffDebug.ours.graphics.state().frames);
  const hz = (await pacing()).displayHz;
  const cap = [30, 60, 90, 120, 144].find((c) => c < hz && Math.abs(hz / c - Math.round(hz / c)) > 0.05) ?? 90;
  await set({ frameCap: cap });
  await h.sleep(500);
  const evenOn = (await pacing()).paced;
  await set({ evenPacing: false });
  await h.sleep(500);
  const evenOff = (await pacing()).paced;
  await set({ evenPacing: true });
  await h.sleep(500);
  const evenBack = (await pacing()).paced;
  await set({ frameCap: 0 });
  check(evenOn < evenOff && Math.abs(evenOff - cap) < 1 && evenBack === evenOn, 'evenPacing: off aims at the cap itself, on again rounds it down', { hz, cap, evenOn, evenOff, evenBack });

  // smooth camera at low fps (on by default): at 30 fps, walking, the camera's look-at against the character wobbles more without it
  const wobble = async () => {
    await ev(() => window.__flyffDebug.test.forceInput(1, 3500));
    await h.sleep(700);
    await ev(() => window.__flyffDebug.ours.graphics.cameraTrace(60));
    await h.sleep(2500);
    const t = await ev(() => window.__flyffDebug.ours.graphics.cameraTrace(0));
    // the offset's spread along the walk (frame to frame): the character sliding against the camera
    const d = t.slice(1).map((r, i) => Math.hypot(r[1] - t[i][1], r[2] - t[i][2]));
    return Math.round((d.reduce((a, b) => a + b, 0) / Math.max(1, d.length)) * 1000) / 1000;
  };
  await set({ frameCap: 30 });
  const spanOn = await wobble();
  await set({ cameraSpan: false });
  const spanOff = await wobble();
  await set({ cameraSpan: true });
  const spanBack = await wobble();
  await set({ frameCap: 0 });
  check(spanOff > 1.5 * spanOn && spanOff > 1.5 * spanBack, 'cameraSpan: off, the camera wobbles against the walking character; on again, it does not', { spanOn, spanOff, spanBack });

  // fade in monsters: new monsters fade with it on, none without it
  const started = () => ev(() => window.__flyffDebug.ours.graphics.state().moverFade.started);
  // three monsters spawned next to the character, the game's camera on them
  await ev(() => window.__flyffDebug.test.setCamera(null));
  const visit = async () => {
    const n = await started();
    await gm(h, 'cn', 'MI_AIBATT1', '3');
    await h.sleep(2000);
    return (await started()) - n;
  };
  const offFades = await visit();
  await set({ moverFade: true });
  const onFades = await visit();
  await set({ moverFade: false });
  const offAgain = await visit();
  check(offFades === 0 && onFades > 0 && offAgain === 0, 'moverFade: new characters fade only while it is on', { offFades, onFades, offAgain });
  result.timing = { free, capped, back, evenOn, evenOff, evenBack, spanOn, spanOff, spanBack, offFades, onFades, offAgain };
}

// ---- a reload ----------------------------------------------------------------------------------------------------------------------

async function reloadPart({ h, ev, base, reset, set, stored, stand, shoot, diff, check, result }) {
  await reset();
  const off = await stored();
  // every setting away from its default
  const flipped = Object.fromEntries(Object.entries(SETTINGS).map(([k, s]) => [k, s.on ?? true]));
  await set(flipped);
  await h.reload();
  await ev(() => (window.__oursCheckPage = true));
  const kept = await stored();
  const effective = await ev(() => window.__flyffDebug.ours.graphics.state().effective);
  const lost = Object.keys(flipped).filter((k) => kept[k] !== flipped[k] || effective[k] !== flipped[k]);
  check(lost.length === 0, 'reload: every setting is kept', { settings: Object.keys(flipped).length, lost });
  // and off stays off: after a visit with everything on, a page loaded with everything off draws what an untouched browser draws
  await reset();
  await h.reload();
  await ev(() => (window.__oursCheckPage = true));
  check(JSON.stringify(await stored()) === JSON.stringify(off), 'reload: all off is kept');
  result.reload = {};
  const pictures = async () => {
    await base();
    const out = {};
    // the views of the upstream part: pages of separate visits differ in what animates per frame (see UPSTREAM_VIEWS)
    for (const [v, hour, view] of UPSTREAM_VIEWS.slice(0, 5)) out[`${v} ${hour}h`] = await (async () => {
      await stand(view, { scenery: true, hour, fresh: true });
      return shoot();
    })();
    await h.thaw();
    return out;
  };
  const a = await pictures();
  await h.relog({ flags: { fresh: true } });
  await ev(() => (window.__oursCheckPage = true));
  const b = await pictures();
  await h.relog({ flags: { fresh: true } });
  await ev(() => (window.__oursCheckPage = true));
  const c = await pictures();
  for (const v of Object.keys(a)) {
    // two untouched browsers are the reference; the page after all on is compared where they agree (`maskedDiff`, as upstream)
    const row = { control: diff(b[v], c[v]), afterOn: maskedDiff([...b[v].pngs, ...c[v].pngs], a[v].pngs, TOLERANCE, 8, [...a[v].rects, ...b[v].rects, ...c[v].rects]) };
    result.reload[v] = row;
    const compared = 1280 * 800 - row.afterOn.masked;
    check(row.afterOn.changed <= UPSTREAM_SLACK * compared && compared > 0.4 * 1280 * 800, `reload: all off after all on = an untouched browser: ${v}`, row);
  }
}

// ---- the console ---------------------------------------------------------------------------------------------------------------------

/** Console lines of ours that are known and have their issue: listed in the result, not failed on. Take a line out with its fix. */
const KNOWN = [
  // #127 (B164): our shadow GLSL returns early before its result is set; D3D warns, the look is unaffected
  /potentially uninitialized variable \(f_oursSunVisible#\)/,
];

async function consolePart({ step, h, ev, enter, reset, upstream, check, result }) {
  const AREAS = ['flaris-plaza', 'flaris-bridge-pond', 'user-cliff', 'saintmorning-lodestar', 'darken-lodestar'];
  /** One line per kind of message: numbers and addresses out. */
  const kind = (r) => `${r.type}: ${r.text.replace(/https?:\/\/[^\s/]+/g, '').replace(/0x[0-9a-f]+/gi, '#').replace(/\d+(\.\d+)?/g, '#').slice(0, 220)}`;
  const sweep = async (url, prepare) => {
    const rows = [];
    const stop = h.onConsole((r) => {
      if (['error', 'pageerror', 'warning', 'warn'].includes(r.type)) rows.push(r);
    });
    try {
      await enter(url);
      await prepare?.();
      for (const hour of [12, 23])
        for (const a of AREAS) {
          await travel(h, a);
          await ev((x) => window.__flyffDebug.test.setGameClock(x, 0), hour);
          await ev(() => window.__flyffDebug.test.setCamera(null));
          await ev(() => window.__flyffDebug.test.forceInput(1, 4000));
          await h.sleep(4300);
        }
    } finally {
      stop();
    }
    const count = {};
    for (const r of rows) count[kind(r)] = (count[kind(r)] ?? 0) + 1;
    return count;
  };
  const his = await step('console upstream', () => sweep(upstream));
  const off = await step('console all off', () => sweep(undefined, reset));
  const on = await step('console all on', () => sweep(undefined, () =>
    ev(() => {
      const g = window.__flyffDebug.ours.graphics;
      g.allOn();
      // not in All on
      g.set({ rainLook: true, wetGround: true });
      g.weather('storm', true);
    }),
  ));
  const isNew = (c) => Object.fromEntries(Object.entries(c).filter(([k]) => !(k in his) && !KNOWN.some((re) => re.test(k))));
  const known = (c) => Object.fromEntries(Object.entries(c).filter(([k]) => !(k in his) && KNOWN.some((re) => re.test(k))));
  result.console = { upstream: his, newAllOff: isNew(off), newAllOn: isNew(on), known: { allOff: known(off), allOn: known(on) } };
  if (Object.keys(known(off)).length + Object.keys(known(on)).length) h.log('     console: known lines (their issues are open)', result.console.known);
  check(Object.keys(isNew(off)).length === 0, 'console: nothing new with everything off', { upstream: his, new: isNew(off) });
  check(Object.keys(isNew(on)).length === 0, 'console: nothing new with everything on', { new: isNew(on) });
}
