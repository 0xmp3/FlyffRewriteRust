// Ours, not upstream's: a full-resolution depth texture on upstream's frame target, while ink outlines "All" need it (outlines.ts).
//
// The ink line of mode "All" first read our half-resolution depth (viewDepth.ts): every line came out as 2 x 2 blocks, stair-stepped
// and fuzzy (the user, 2026-12-14). The old line read the frame's own depth, as here. Upstream's target keeps its depth in a
// renderbuffer; with a `DepthTexture` attached, three.js resolves the (multisampled) depth into it when the target is unbound, and our
// post chain reads it. Hooks: two `ours:` lines in `render/device.ts` (`makeTarget` attaches it, `ensureTarget` re-makes the target
// when the need changes). Without "All" the target is exactly upstream's.
//
// Kept apart from outlines.ts on purpose: device.ts imports this module, and outlines.ts imports upstream's material code.

import { DepthTexture, UnsignedIntType } from 'three';
import { oursGraphics } from './store';

/** Whether the frame target should carry a depth texture now. */
export function wantsFrameDepth(): boolean {
  return oursGraphics().effective().outlineMode >= 2;
}

/** `RenderDevice.makeTarget`: the depth texture to attach, or null (three's own default: `undefined` makes its setter throw). */
export function frameDepthTexture(w: number, h: number): DepthTexture | null {
  if (!wantsFrameDepth()) return null;
  const t = new DepthTexture(w, h);
  t.type = UnsignedIntType;
  return t;
}
