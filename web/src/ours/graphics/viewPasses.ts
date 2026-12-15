// Ours, not upstream's: the passes from the game camera that our upgrades share, run from our shadow pass hook (sunShadow.ts) right
// after the shadow map: the frame's depth (viewDepth.ts) while ambient occlusion, bloom or soft particles is on, then bloom's glow
// into its colour.
// Nothing runs (and the targets go) while all of them are off. While only Glow is on and nothing glows, the pass waits and its target is
// kept: `viewDepth.fresh` tells the consumers that read it every frame (the cloud sea) whether it was drawn this frame.

import type { PassContext } from '../../render/passes';
import { aoRelease } from './ambientOcclusion';
import { bloomRelease, drawGlow, glowStrength } from './bloom';
import { glowsNow } from './pointLights';
import { oursGraphics } from './store';
import { viewDepth } from './viewDepth';
import { updateSoftParticles } from './softParticles';
import { cloudSeaWantsDepth } from './clouds/cloudSea';

export function viewPasses(ctx: PassContext, caster: { value: number } | null): void {
  viewDepth.fresh = false;
  const o = oursGraphics().effective();
  if (!o.ambientOcclusion) aoRelease();
  if (!o.bloom) bloomRelease();
  // Better water copies the frame's own depth for its shore (water.ts oursWaterBefore): it no longer needs this pass
  if (!o.ambientOcclusion && !o.bloom && !o.softParticles && !cloudSeaWantsDepth(ctx)) {
    viewDepth.release();
    updateSoftParticles(null);
    return;
  }
  // the glow only while something glows: by day upstream's night-only meshes are culled in his vertex shader, so the scene draw, the
  // blur and the composite worked on black (review batch 3); nor at strength 0. With nothing else wanting the depth, it waits too (its
  // target is kept: no churn at dusk)
  const glow = o.bloom && glowStrength(o.bloomLevel) > 0 && glowsNow();
  if (!glow && !o.ambientOcclusion && !o.softParticles && !cloudSeaWantsDepth(ctx)) {
    updateSoftParticles(null);
    return;
  }
  viewDepth.draw(ctx, caster);
  viewDepth.fresh = true;
  updateSoftParticles(ctx);
  if (glow) drawGlow(ctx);
}
