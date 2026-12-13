// Ours, not upstream's: the graphics upgrades of Phase 4b (`Documents\Flyff\notes\phase4b-graphics.md`).
//
//   store.ts     our settings (own storage key, all off by default) and the server gate (`GET /api/ours/client`)
//   options.ts   the "Graphics upgrades" group of Options -> Advanced
//   (one file per effect, added one feature per commit)
//
// Installed by ONE line in `features/options/optionsModule.ts` (marked `ours:`). Probe: `window.__flyffDebug.ours.graphics`.

/* eslint-disable @typescript-eslint/no-generated-empty-object-type -- FIELDS is empty until the first upgrade lands (Phase 4b step 1); remove then */

import type { ClientContext } from '../../app/context';
import { registerOursGraphicsOptions } from './options';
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
      },
    });
  }
}
