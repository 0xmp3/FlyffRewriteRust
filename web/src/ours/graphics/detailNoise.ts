// Ours, not upstream's (Phase 4b step 1d, ported from the old line): the ground detail texture, a fine greyscale noise generated
// here (no art) that the splat shader blends over the ground up close (`terrainPatch.ts`). Its mean is 0.5,
// and the shader maps it to a factor with mean 1, so the average colour of the painted ground is unchanged; with its
// mip chain it fades to flat grey with distance by itself.

import {
  DataTexture,
  LinearFilter,
  LinearMipmapLinearFilter,
  NoColorSpace,
  RedFormat,
  RepeatWrapping,
  UnsignedByteType,
} from 'three';

export const DETAIL_SIZE = 256;

/** Integer hash -> 0..1 (deterministic: the same texture on every start). */
function hash(x: number, y: number, seed: number): number {
  let h = (x * 374761393 + y * 668265263 + seed * 2147483647) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  h ^= h >>> 16;
  return (h >>> 0) / 4294967295;
}

/** Tileable value noise of `cells` cells across the texture, smoothstep-interpolated, 0..1. */
function valueNoise(u: number, v: number, cells: number, seed: number): number {
  const x = u * cells;
  const y = v * cells;
  const x0 = Math.floor(x);
  const y0 = Math.floor(y);
  const fx = x - x0;
  const fy = y - y0;
  const sx = fx * fx * (3 - 2 * fx);
  const sy = fy * fy * (3 - 2 * fy);
  const wrap = (n: number): number => ((n % cells) + cells) % cells;
  const a = hash(wrap(x0), wrap(y0), seed);
  const b = hash(wrap(x0 + 1), wrap(y0), seed);
  const c = hash(wrap(x0), wrap(y0 + 1), seed);
  const d = hash(wrap(x0 + 1), wrap(y0 + 1), seed);
  return a + (b - a) * sx + (c - a) * sy + (a - b - c + d) * sx * sy;
}

/** The noise texels: four octaves (16 to 128 cells), normalised to mean 0.5. */
export function detailNoiseData(size = DETAIL_SIZE): Uint8Array {
  const octaves: readonly (readonly [number, number])[] = [
    [16, 0.4],
    [32, 0.3],
    [64, 0.2],
    [128, 0.1],
  ];
  const values = new Float32Array(size * size);
  let sum = 0;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let n = 0;
      octaves.forEach(([cells, weight], i) => {
        n += valueNoise(x / size, y / size, cells, i + 1) * weight;
      });
      values[y * size + x] = n;
      sum += n;
    }
  }
  const mean = sum / values.length;
  // spread to use the byte range: deviation x2.5 around 0.5
  const out = new Uint8Array(size * size);
  for (let i = 0; i < values.length; i++) {
    const v = 0.5 + ((values[i] ?? mean) - mean) * 2.5;
    out[i] = Math.max(0, Math.min(255, Math.round(v * 255)));
  }
  return out;
}

let shared: DataTexture | null = null;

/** The shared detail texture (made on first use; R8, repeat, trilinear with its mip chain). */
export function detailTexture(): DataTexture {
  if (shared) return shared;
  const t = new DataTexture(
    detailNoiseData(),
    DETAIL_SIZE,
    DETAIL_SIZE,
    RedFormat,
    UnsignedByteType,
  );
  t.internalFormat = 'R8';
  t.wrapS = RepeatWrapping;
  t.wrapT = RepeatWrapping;
  t.minFilter = LinearMipmapLinearFilter;
  t.magFilter = LinearFilter;
  t.generateMipmaps = true;
  t.unpackAlignment = 1;
  t.colorSpace = NoColorSpace;
  t.needsUpdate = true;
  shared = t;
  return t;
}
