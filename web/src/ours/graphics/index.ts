// Ours, not upstream's: the graphics upgrades of Phase 4b (`Documents\Flyff\notes\phase4b-graphics.md`).
//
//   store.ts     our settings (own storage key, all off by default) and the server gate (`GET /api/ours/client`)
//   options.ts   the "Graphics upgrades" group of Options -> Advanced
//   (one file per effect, added one feature per commit)
//
// Installed by ONE line in `features/options/optionsModule.ts` (marked `ours:`). Probe: `window.__flyffDebug.ours.graphics`.

import { waterCrop, waterDebug, waterPatchReport } from './water';
import { warmupDebug } from './warmup';
import { cloudsDebug, cloudTune } from './clouds/skyClouds';
import { auroraTune, nightSkyDebug } from './clouds/nightSky';
import { cloudSeaDebug } from './clouds/cloudSea';
import { effectLightDebug } from './effectLight';
import { softPatchReport, softTune } from './softParticles';
import { richFormat, richTune } from './richEffects';
import { worldSfxDebug } from './worldSfx';
import { outlineDebug } from './outlines';
import { cameraTrace, frameLimitDebug } from './frameLimit';
import { windDebug } from './wind';
import { grassDebug } from './grass';
import { moverFadeDebug } from './moverFade';
import { sharpTextDebug } from './sharpText';
import { metalDebug, metalTune } from './metal';
import { viewDebug } from './viewDistance';
import { rainDebug } from './weather/rainStreaks';
import { puddleDebug } from './weather/puddleReflect';
import { rainTune } from './weather/rainMood';
import { setUpgradesCategory, upgradesCategory, upgradesPage } from './tab';
import { forceWeather, weatherDebug, type WeatherPreset } from './weather/state';
import { sourceDebug } from './weather/source';
import { lightningDebug, lightningHold, strikeNow } from './weather/lightning';
import { setThunderAudio, thunderDebug } from './weather/thunder';
import { rainAudioDebug } from './weather/rainAudio';
import { oursWetness } from './weather/rainState';
import type { ClientContext } from '../../app/context';
import { ALL_ON, registerOursGraphicsOptions } from './options';
import { snapEasing } from './ease';
import { setBakedMid } from './pixelLight';
import { modelDebug, patchReport } from './modelPatch';
import { terrainPatchReport } from './terrainPatch';
import { skyDebug } from './skyLight';
import { lightDebug } from './smoothSun';
import { pointDebug, pointModels, pointTune } from './pointLights';
import { aoDebug } from './ambientOcclusion';
import { gradeDebug } from './colourGrade';
import { bloomDebug } from './bloom';
import { setSunDebugLayers, sunDebug, sunLog, sunMapSnapshot } from './sunShadow';
import { peek, type PeekRegion, type PeekResult } from './post';
import { type OursGraphicsOptions, fetchGate, oursGraphics } from './store';

export { oursGraphics } from './store';

const installed = new WeakSet<object>();

export function installOursGraphics(ctx: ClientContext): void {
  if (installed.has(ctx)) return;
  installed.add(ctx);
  const store = oursGraphics();
  registerOursGraphicsOptions(ctx);
  setThunderAudio(ctx.audio); // the thunder plays on the game's SFX bus (weather/thunder.ts)
  void fetchGate().then((g) => {
    store.setGate(g);
    if (g === 'off')
      ctx.log.info('ours.graphics', 'graphics upgrades are turned off by the server');
  });
  const probe = ctx.probe as unknown as Record<string, unknown>;
  if (!('ours' in probe)) {
    ctx.probe.extend('ours', {
      graphics: {
        /** What the player stored, what the renderer uses, and the server gate (copies). */
        state: () => ({
          patch: [
            ...patchReport(),
            ...terrainPatchReport(),
            ...softPatchReport().map((k) => `soft.${k}`),
            ...waterPatchReport(),
          ],
          model: modelDebug(),
          sky: skyDebug(),
          sun: sunDebug(),
          light: lightDebug(),
          points: pointDebug(),
          effectLight: effectLightDebug(),
          worldSfx: worldSfxDebug(),
          outlines: outlineDebug(),
          frames: frameLimitDebug(),
          wind: windDebug(),
          grass: grassDebug(),
          moverFade: moverFadeDebug(),
          sharpText: sharpTextDebug(),
          metal: metalDebug(),
          view: viewDebug(),
          weather: {
            ...weatherDebug(),
            source: sourceDebug(),
            lightning: lightningDebug(),
            thunder: thunderDebug(),
            sound: rainAudioDebug(),
          },
          rain: {
            ...rainDebug(),
            wet: Math.round(oursWetness() * 1000) / 1000,
            puddles: puddleDebug(),
          },
          water: waterDebug(),
          clouds: cloudsDebug(),
          nightSky: nightSkyDebug(),
          cloudSea: cloudSeaDebug(),
          ao: aoDebug(),
          grade: gradeDebug(),
          bloom: bloomDebug(),
          gate: store.gate(),
          stored: { ...store.stored() },
          effective: { ...store.effective() },
        }),
        set: (patch: Partial<OursGraphicsOptions>) => {
          store.set(patch);
        },
        reset: () => {
          store.reset();
        },
        /** What the "All upgrades on" button does (the user plays so). */
        allOn: () => {
          store.set(ALL_ON);
        },
        /** The Upgrades tab: selects a category (when given) and lists what the open page shows (null when the window is closed). */
        tab: (category?: string) => {
          if (category !== undefined && !setUpgradesCategory(category))
            return { error: `unknown category ${category}` };
          const page = upgradesPage();
          if (!page) return { category: upgradesCategory(), open: false };
          return {
            category: upgradesCategory(),
            open: true,
            radios: page.header.radios.map((b) => ({
              text: b.getTitle(),
              checked: b.getCheck() === 1,
              enabled: b.isWindowEnabled(),
            })),
            buttons: page.header.buttons.map((b) => ({
              text: b.getTitle(),
              visible: b.isVisible(),
            })),
            rows: page.built.map((b) => ({
              id: b.row.id.replace('ours.graphics.', ''),
              kind: b.row.kind,
              group: b.row.groupTitle,
              label: b.row.label,
              choices: b.row.choices.map((c) => c.label),
            })),
            contentHeight: page.contentHeight,
            scroll: page.scrollOffset,
          };
        },
        /** Region of the next frame before / after our post effects: counts, and (with `show`) both crops magnified on the page. */
        peek: async (region: PeekRegion, show?: { scale?: number; keep?: string }) => {
          const r = await peek(region);
          if (show?.scale !== undefined) showPeek(r, show.scale);
          if (show?.keep !== undefined) kept.set(show.keep, r);
          return {
            region: r.region,
            changed: r.changed,
            maxDelta: r.maxDelta,
            pixels: r.region.w * r.region.h,
          };
        },
        /** Compares the world targets of two kept peeks (`keep: name`), e.g. one upgrade off and on; shows both crops with `scale`. */
        compare: (a: string, b: string, scale?: number) => {
          const ra = kept.get(a);
          const rb = kept.get(b);
          if (!ra || !rb) return null;
          const both: PeekResult = { ...ra, after: rb.before };
          const diff = countDiff(ra.before, rb.before);
          if (scale !== undefined) showPeek(both, scale);
          return diff;
        },
        /** Debug: our shadow map's depth as a grey picture on the page (darker = nearer the light; white = nothing). */
        sunMap: async (scale?: number) => {
          const m = await sunMapSnapshot();
          // the depth is packed in r, g, b (24 bits); white = nothing drawn. Stretched to the nearest .. farthest drawn depth.
          const n = m.size * m.size;
          const depth = new Float32Array(n);
          let lo = 1;
          let hi = 0;
          for (let i = 0; i < n; i++) {
            const r = m.pixels[i * 4] ?? 255;
            const g = m.pixels[i * 4 + 1] ?? 255;
            const b = m.pixels[i * 4 + 2] ?? 255;
            const v = r === 255 && g === 255 && b === 255 ? 1 : r / 255 + g / 65025 + b / 16581375;
            depth[i] = v;
            if (v < 1) {
              lo = Math.min(lo, v);
              hi = Math.max(hi, v);
            }
          }
          const grey = new Uint8Array(n * 4);
          for (let i = 0; i < n; i++) {
            const v = depth[i] ?? 1;
            const k = v >= 1 ? 255 : Math.round(((v - lo) / Math.max(hi - lo, 1e-6)) * 200);
            grey.set([k, k, k, 255], i * 4);
          }
          m.pixels.set(grey);
          const empty = new Uint8Array(m.pixels.length);
          showPeek(
            {
              region: { x: 0, y: 0, w: m.size, h: m.size },
              before: m.pixels,
              after: empty,
              changed: 0,
              maxDelta: 0,
            },
            scale ?? 2,
          );
          let covered = 0;
          for (let i = 0; i < m.pixels.length; i += 4) if ((m.pixels[i] ?? 255) < 250) covered++;
          return { size: m.size, covered, near: lo, far: hi };
        },
        /** The shadow recorder: one line every 250 ms for the last `seconds` (default 120), oldest first. */
        sunLog: (seconds?: number) => sunLog(seconds),
        pointModels: (grep?: string) => pointModels(grep),
        pointTune: (radius?: number, boost?: number) => pointTune(radius, boost),
        softTune: (mul: number) => softTune(mul),
        cloudTune: (cover?: number, dens?: number, sigma?: number, light?: number) =>
          cloudTune(cover, dens, sigma, light),
        auroraTune: (strength?: number, hue?: number) => auroraTune(strength, hue),
        cameraTrace: (frames?: number) => cameraTrace(frames),
        richTune: (white?: number, sat?: number) => richTune(white, sat),
        richFormat: (f?: 'rgba16f' | 'r11g11b10') => richFormat(f),
        /** The water mirror's crop to the water's screen rectangle (on by default; off = the whole view, for comparing). */
        waterCrop: (on?: boolean) => waterCrop(on),
        /** The shader warm-up behind the loading screen (warmup.ts): remembered variants, warmed, time, timed out. */
        warmup: () => warmupDebug(),
        /** Rain test knobs: a fixed rain amount and wetness 0..1 (`null` = follow the weather). */
        rainTune: (amount?: number | null, wet?: number | null) => rainTune(amount, wet),
        /** Lightning test: a strike now, `dist` metres away (default random; a bolt within 450 m). */
        strike: (dist?: number) => {
          strikeNow(dist);
        },
        /** Lightning test: hold every strike at `t` seconds into its flash (`null` = live), for screenshots. */
        lightningHold: (t: number | null) => {
          lightningHold(t);
        },
        /** Force a weather preset (clear, overcast, rain, storm, snow; `null` = the game's weather again); `snap` skips the easing. */
        weather: (p: WeatherPreset | null, snap?: boolean) => forceWeather(p, snap),
        metalTune: (
          spec?: number | null,
          sheen?: number | null,
          mask?: boolean | null,
          floor?: number | null,
        ) => metalTune(spec, sheen, mask, floor),
        /** Debug: draw only these three.js layers into our shadow map (`null` = normal). */
        sunLayers: (l: number[] | null) => {
          setSunDebugLayers(l);
        },
        /** Debug: the neutral value the baked ground light fades toward (default 0.5). */
        bakedMid: (v: number) => {
          setBakedMid(v);
        },
        /** The light's easing jumps to its target at the next frame (after a test sets the game clock). */
        snap: () => {
          snapEasing();
        },
        /** Removes the crops `peek` put on the page. */
        hidePeek: () => {
          document.getElementById(PEEK_ID)?.remove();
        },
      },
    });
  }
}

const PEEK_ID = 'ours-graphics-peek';
const kept = new Map<string, PeekResult>();

function countDiff(
  a: Uint8Array,
  b: Uint8Array,
): { changed: number; maxDelta: number; pixels: number } {
  let changed = 0;
  let maxDelta = 0;
  for (let i = 0; i < a.length; i += 4) {
    let d = 0;
    for (let c = 0; c < 3; c++) d = Math.max(d, Math.abs((a[i + c] ?? 0) - (b[i + c] ?? 0)));
    if (d > 0) changed++;
    maxDelta = Math.max(maxDelta, d);
  }
  return { changed, maxDelta, pixels: a.length / 4 };
}

/** Debug only: the two crops of a peek, side by side, magnified (nearest), on top of the page. */
function showPeek(r: PeekResult, scale: number): void {
  document.getElementById(PEEK_ID)?.remove();
  const box = document.createElement('div');
  box.id = PEEK_ID;
  box.style.cssText =
    'position:fixed;left:0;top:0;z-index:99999;display:flex;gap:6px;background:#000;padding:4px;pointer-events:none';
  for (const data of [r.before, r.after]) {
    const c = document.createElement('canvas');
    c.width = r.region.w;
    c.height = r.region.h;
    c.style.cssText = `width:${String(r.region.w * scale)}px;height:${String(r.region.h * scale)}px;image-rendering:pixelated`;
    const ctx = c.getContext('2d');
    if (!ctx) continue;
    const img = ctx.createImageData(r.region.w, r.region.h);
    // GL rows are bottom-up
    for (let y = 0; y < r.region.h; y++) {
      const src = (r.region.h - 1 - y) * r.region.w * 4;
      img.data.set(data.subarray(src, src + r.region.w * 4), y * r.region.w * 4);
    }
    for (let i = 3; i < img.data.length; i += 4) img.data[i] = 255;
    ctx.putImageData(img, 0, 0);
    box.appendChild(c);
  }
  document.body.appendChild(box);
}
