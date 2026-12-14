// Ours, not upstream's: sharper world textures (Phase 4b step 1, the "Sharpness" group).
//
//   * `anisotropy` 0 / 8 / 16: 0 leaves upstream's own choice (Off / 4x on the Advanced page); 8 and 16 raise it, never lower it.
//   * `trilinear`: world textures (models, ground, water) filter between mip levels (`LINEAR_MIPMAP_LINEAR`) instead of upstream's
//     original point mip filter (`LINEAR_MIPMAP_NEAREST`, the hard bands where one mip level meets the next), and load their whole
//     mip chain (as upstream's own "Full mip chain" does: far ground no longer shimmers).
//
// Upstream's texture code already applies anisotropy and the full chain live; these functions are called from a few marked lines:
//   render/WorldRenderer.ts      `textureOptions(...)` wraps the options both texture caches read; a store change re-applies them
//   render/gl/dds.ts             `worldMinFilter(...)` in `filtersOf` (the plan of every newly uploaded texture)
//   render/gl/textures.ts        `refreshMinFilter(...)` in `refresh` (resident 2D textures, in place)
//   render/terrain/terrainTexturePool.ts   `worldMinFilter(...)` at bucket allocation, `refreshMinFilter(...)` in `reapplyAnisotropy`
// Switch off = every function returns upstream's value unchanged.

import { GL } from '../../render/gl/glConsts';
import { oursGraphics } from './store';

/** The texture options upstream's caches read, raised by ours (never lowered). */
export function textureOptions(base: { fullMips: boolean; anisotropy: number }): {
  fullMips: boolean;
  anisotropy: number;
} {
  const o = oursGraphics().effective();
  return {
    fullMips: base.fullMips || o.trilinear,
    anisotropy: Math.max(base.anisotropy, o.anisotropy),
  };
}

/** The min filter of a world texture with `levels` mip levels: upstream's `min`, or trilinear when ours is on. */
export function worldMinFilter(presetName: string, min: number, levels: number): number {
  if (presetName !== 'world' || levels <= 1 || min !== GL.LINEAR_MIPMAP_NEAREST) return min;
  return oursGraphics().effective().trilinear ? GL.LINEAR_MIPMAP_LINEAR : min;
}

/** What `refreshMinFilter` needs of three's renderer (the binding cache must stay right). */
export interface TextureHostLike {
  getContext(): WebGL2RenderingContext;
  readonly state: {
    bindTexture(target: number, tex: WebGLTexture | null): void;
    unbindTexture(): void;
  };
}

/**
 * Sets the live min filter in place on a resident texture (no re-upload). `current` is the filter it has; returns the filter it has
 * afterwards (the caller keeps it in its plan). `original` is upstream's filter for it (what switch off goes back to).
 */
export function refreshMinFilter(
  host: TextureHostLike,
  target: number,
  tex: WebGLTexture,
  presetName: string,
  original: number,
  current: number,
  levels: number,
): number {
  const wanted = worldMinFilter(presetName, original, levels);
  if (wanted === current) return current;
  const gl = host.getContext();
  host.state.bindTexture(target, tex);
  try {
    gl.texParameteri(target, GL.TEXTURE_MIN_FILTER, wanted);
  } finally {
    host.state.unbindTexture();
  }
  return wanted;
}

/** `TextureCache.refresh`: a resident 2D texture's plan with its live min filter (set in place when it changed). */
export function refreshPlanMinFilter<
  P extends { readonly minFilter: number; readonly levels: readonly unknown[] },
>(host: TextureHostLike, tex: WebGLTexture, presetName: string, plan: P): P {
  // a single-level texture has no mips to filter between: left as planned (review 2026-12-15: the world preset's mip filter was set on
  // it, and upstream's anisotropy then treated it as mipped)
  if (plan.levels.length <= 1) return plan;
  const original = presetName === 'world' ? GL.LINEAR_MIPMAP_NEAREST : plan.minFilter;
  const minFilter = refreshMinFilter(
    host,
    GL.TEXTURE_2D,
    tex,
    presetName,
    original,
    plan.minFilter,
    plan.levels.length,
  );
  return minFilter === plan.minFilter ? plan : { ...plan, minFilter };
}

/** The terrain pool's bucket arrays: upstream's filter, or trilinear when ours is on. */
export function bucketMinFilter(levels: number): number {
  return worldMinFilter('world', GL.LINEAR_MIPMAP_NEAREST, levels);
}

/** The terrain pool's `reapplyAnisotropy`: every allocated bucket gets the live min filter in place. */
export function refreshBucketMinFilters(
  host: TextureHostLike,
  buckets: readonly { readonly tex: WebGLTexture | null; readonly levels: number }[],
): void {
  for (const b of buckets) {
    if (b.tex !== null) {
      refreshMinFilter(
        host,
        GL.TEXTURE_2D_ARRAY,
        b.tex,
        'world',
        GL.LINEAR_MIPMAP_NEAREST,
        -1,
        b.levels,
      );
    }
  }
}

/** Calls `fn` after every change of our settings that touches textures (the renderer re-applies its texture options). */
export function onTextureSettings(fn: () => void): () => void {
  let last = key();
  return oursGraphics().subscribe(() => {
    const now = key();
    if (now === last) return;
    last = now;
    fn();
  });
}

function key(): string {
  const o = oursGraphics().effective();
  return `${String(o.anisotropy)}/${String(o.trilinear)}`;
}
