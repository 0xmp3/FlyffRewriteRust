// Ours, not upstream's: the passes from the game camera that our upgrades share, run from our shadow pass hook (sunShadow.ts) right
// after the shadow map: the frame's depth (viewDepth.ts) while ambient occlusion or bloom is on, then bloom's glow into its colour.
// Nothing runs (and the targets go) while both are off.

import type { PassContext } from '../../render/passes';
import { aoRelease } from './ambientOcclusion';
import { bloomRelease, drawGlow } from './bloom';
import { oursGraphics } from './store';
import { viewDepth } from './viewDepth';

export function viewPasses(ctx: PassContext, caster: { value: number } | null): void {
  const o = oursGraphics().effective();
  if (!o.ambientOcclusion) aoRelease();
  if (!o.bloom) bloomRelease();
  if (!o.ambientOcclusion && !o.bloom) {
    viewDepth.release();
    return;
  }
  viewDepth.draw(ctx, caster);
  if (o.bloom) drawGlow(ctx);
}
