// Ours, not upstream's: the passes from the game camera that our upgrades share, run from our shadow pass hook (sunShadow.ts) right
// after the shadow map: the frame's depth (viewDepth.ts) while ambient occlusion, bloom or soft particles is on, then bloom's glow
// into its colour.
// Nothing runs (and the targets go) while both are off.

import type { PassContext } from '../../render/passes';
import { aoRelease } from './ambientOcclusion';
import { bloomRelease, drawGlow } from './bloom';
import { oursGraphics } from './store';
import { viewDepth } from './viewDepth';
import { updateSoftParticles } from './softParticles';
import { cloudSeaWantsDepth } from './clouds/cloudSea';
import { waterNearLately } from './water';

export function viewPasses(ctx: PassContext, caster: { value: number } | null): void {
  const o = oursGraphics().effective();
  if (!o.ambientOcclusion) aoRelease();
  if (!o.bloom) bloomRelease();
  // Better water wants the depth only while water is near (its shore; review 2026-12-15: it ran everywhere)
  const water = o.betterWater && waterNearLately();
  if (!o.ambientOcclusion && !o.bloom && !o.softParticles && !water && !cloudSeaWantsDepth()) {
    viewDepth.release();
    updateSoftParticles(null);
    return;
  }
  viewDepth.draw(ctx, caster);
  updateSoftParticles(ctx);
  if (o.bloom) drawGlow(ctx);
}
