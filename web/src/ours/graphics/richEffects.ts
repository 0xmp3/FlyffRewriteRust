// Ours, not upstream's: "Rich effect colours" (the user, 2026-12-14, the Buff Pang screenshot: skills "a bit washed out").
//
// Why effects wash out: upstream draws the world into one 8-bit RGBA target (`RenderDevice.makeTarget`), and effects blend ONE / ONE
// (additive). Every channel clips at 1 on its own while they stack: a blue (0.3, 0.5, 1.0) drawn three times over grass is
// (1, 1, 1), white. The colour is lost at the blend, before any post effect could save it.
//
// The fix at the root: with the switch on, the world target is half-float (RGBA16F), so stacked effects keep their real sum
// (0.9, 1.5, 3.0), and the first step of our post chain (post.ts) brings the frame back into 0..1 with a soft clip that keeps the hue:
//   - every pixel with all channels <= 1 passes through unchanged (a frame without overflow looks exactly like upstream's);
//   - a mild overflow (max channel up to ~1.3, lit surfaces) behaves almost like upstream's per-channel clip;
//   - a strong overflow (stacked effects) keeps its colour: the pixel is scaled down to max 1 instead of clipped per channel;
//   - only a very hot core turns partly white, as light does.
//
// Hooks: two `ours:` lines in `render/device.ts` (`makeTarget` takes our type; `ensureTarget` re-makes the target when it changes).
// A device without `EXT_color_buffer_float` (no rendering into half-float) keeps the 8-bit target: the switch then does nothing.

import { HalfFloatType, type TextureDataType, UnsignedByteType, type WebGLRenderer } from 'three';
import { oursGraphics } from './store';

/** The world target's type: half-float while "Rich effect colours" is on and the device can render into it, else upstream's 8-bit. */
export function frameType(renderer: WebGLRenderer): TextureDataType {
  if (!oursGraphics().effective().richEffects) return UnsignedByteType;
  return renderer.extensions.has('EXT_color_buffer_float') ? HalfFloatType : UnsignedByteType;
}

/** The soft clip (post.ts runs it first when the world target is half-float). */
export const SOFT_CLIP_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uScene;
layout(location = 0) out highp vec4 fragColor;

vec3 softClip(vec3 c) {
  float m = max(c.r, max(c.g, c.b));
  if (m <= 1.0) return c;
  vec3 clipped = min(c, vec3(1.0));
  // the hue kept: scaled down to max 1; a very hot core turns partly white
  vec3 kept = mix(c / m, vec3(1.0), 0.5 * smoothstep(2.5, 8.0, m));
  return mix(clipped, kept, smoothstep(1.0, 1.6, m));
}

void main() {
  vec4 s = texelFetch(uScene, ivec2(gl_FragCoord.xy), 0);
  fragColor = vec4(softClip(max(s.rgb, vec3(0.0))), 1.0);
}
`;
