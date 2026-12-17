// Ours, not upstream's: copies of the frame's own depth, at full resolution, for the ink line of outlines "All" (outlines.ts, post.ts)
// and for Better water's shore (water.ts).
//
// The ink line of mode "All" first read our half-resolution depth (viewDepth.ts): every line came out as 2 x 2 blocks, stair-stepped and
// fuzzy (the user, 2026-12-14). It then read a depth texture attached to upstream's frame target, which three resolves after every render
// into the target: the depth of the END of the frame, with effects and the translucent pass in it, so a `trans` tree fading between the
// camera and the player drew its leaf cards as black wire lines (BUGS.md B59). Now one blit copies the frame's depth right after the water
// pass (one `ours:` line in `render/world/WorldScene.ts`): the opaque world, the hulls, blended blocks and the water's surface are in it,
// effects and fading objects (passes 12 and 13) are not. Upstream's frame target is exactly his again.
//
// A leaf module (three and our store only): water.ts and post.ts import it.

import {
  DepthTexture,
  NearestFilter,
  RedFormat,
  UnsignedByteType,
  UnsignedIntType,
  WebGLRenderTarget,
  type WebGLRenderer,
} from 'three';
import { oursGraphics } from './store';

/** A depth-only target of ours (a small colour attachment: WebGL wants one) of the given size. */
function depthTarget(w: number, h: number): WebGLRenderTarget {
  const depth = new DepthTexture(w, h, UnsignedIntType); // DEPTH_COMPONENT24, as three's depth renderbuffer: the blit needs the same format
  depth.minFilter = NearestFilter;
  depth.magFilter = NearestFilter;
  return new WebGLRenderTarget(w, h, {
    format: RedFormat,
    type: UnsignedByteType,
    depthBuffer: true,
    depthTexture: depth,
    generateMipmaps: false,
  });
}

/** Releases a target made by `copyFrameDepth` (its depth texture too). */
export function releaseDepthCopy(t: WebGLRenderTarget | null): null {
  t?.depthTexture?.dispose();
  t?.dispose();
  return null;
}

/**
 * Copies the depth of the render target bound now (the frame) into `dst` (made or re-sized as needed) with one blit. Returns the target
 * the caller keeps from now on (the same, a new one, or null) and whether this frame's depth is in it (not when no frame target is bound
 * or its framebuffer is not there yet). The frame is bound again afterwards.
 */
export function copyFrameDepth(
  r: WebGLRenderer,
  dst: WebGLRenderTarget | null,
): { target: WebGLRenderTarget | null; copied: boolean } {
  const frame = r.getRenderTarget();
  if (!frame) return { target: dst, copied: false };
  const w = frame.width;
  const h = frame.height;
  if (dst?.width !== w || dst.height !== h) {
    releaseDepthCopy(dst);
    dst = depthTarget(w, h);
    r.setRenderTarget(dst); // three makes its framebuffer
  }
  const gl = r.getContext() as WebGL2RenderingContext;
  const props = r.properties.get(frame) as {
    __webglMultisampledFramebuffer?: WebGLFramebuffer;
    __webglFramebuffer?: WebGLFramebuffer;
  };
  const dstProps = r.properties.get(dst) as { __webglFramebuffer?: WebGLFramebuffer };
  const src = frame.samples > 0 ? props.__webglMultisampledFramebuffer : props.__webglFramebuffer;
  const out = dstProps.__webglFramebuffer;
  if (!src || !out) {
    r.setRenderTarget(frame);
    return { target: dst, copied: false };
  }
  r.state.bindFramebuffer(gl.READ_FRAMEBUFFER, src);
  r.state.bindFramebuffer(gl.DRAW_FRAMEBUFFER, out);
  gl.blitFramebuffer(0, 0, w, h, 0, 0, w, h, gl.DEPTH_BUFFER_BIT, gl.NEAREST);
  r.setRenderTarget(frame); // three binds the frame again (its cache saw the draw binding change)
  return { target: dst, copied: true };
}

// ---- the ink line's depth (outlines "All") ------------------------------------------------------------------------------------------

let inkTarget: WebGLRenderTarget | null = null;
/** Whether the copy was made THIS frame (post.ts draws no ink from an old one; reset by `inkDepthFrameEnd`). */
let inkFresh = false;

/** `WorldScene`'s water pass, after the water and our cloud sea (one `ours:` line): the ink line's depth, while outlines "All" are on. */
export function oursInkDepth(r: WebGLRenderer): void {
  if (oursGraphics().effective().outlineMode < 2) {
    inkTarget = releaseDepthCopy(inkTarget);
    inkFresh = false;
    return;
  }
  const { target, copied } = copyFrameDepth(r, inkTarget);
  inkTarget = target;
  inkFresh = copied;
}

/** post.ts: the depth the ink line reads this frame, or null (no copy this frame: no water pass ran, or outlines below "All"). */
export function inkDepth(): DepthTexture | null {
  return inkFresh ? (inkTarget?.depthTexture ?? null) : null;
}

/** post.ts, once a frame after everything is drawn. */
export function inkDepthFrameEnd(): void {
  inkFresh = false;
}
