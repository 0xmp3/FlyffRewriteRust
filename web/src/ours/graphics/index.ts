// Ours, not upstream's: the graphics upgrades of Phase 4b (`Documents\Flyff\notes\phase4b-graphics.md`).
//
//   store.ts     our settings (own storage key, all off by default) and the server gate (`GET /api/ours/client`)
//   options.ts   the "Graphics upgrades" group of Options -> Advanced
//   (one file per effect, added one feature per commit)
//
// Installed by ONE line in `features/options/optionsModule.ts` (marked `ours:`). Probe: `window.__flyffDebug.ours.graphics`.

import type { ClientContext } from '../../app/context';
import { registerOursGraphicsOptions } from './options';
import { peek, type PeekRegion, type PeekResult } from './post';
import { type OursGraphicsOptions, fetchGate, oursGraphics } from './store';

export { oursGraphics } from './store';

const installed = new WeakSet<object>();

export function installOursGraphics(ctx: ClientContext): void {
  if (installed.has(ctx)) return;
  installed.add(ctx);
  const store = oursGraphics();
  registerOursGraphicsOptions(ctx);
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
        /** Region of the next frame before / after our post effects: counts, and (with `show`) both crops magnified on the page. */
        peek: async (region: PeekRegion, show?: { scale?: number }) => {
          const r = await peek(region);
          if (show) showPeek(r, show.scale ?? 4);
          return {
            region: r.region,
            changed: r.changed,
            maxDelta: r.maxDelta,
            pixels: r.region.w * r.region.h,
          };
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
