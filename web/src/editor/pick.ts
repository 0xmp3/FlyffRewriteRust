// Picking on the editor page: where a mouse ray meets the terrain, and which respawn rect or handle lies there. Pure
// functions over a height lookup (the renderer's CPU height field, `Terrain.field.heightAt`), so the specs run without
// WebGL. All coordinates are the game's (left-handed: x east, z north, y up), like the editor program's.
//
// The ray march is ATools' `CWorld::PickTerrain` idea (steps along the ray, the first sample below the ground), refined by
// bisection; static objects are not hit (an object stands on the terrain the rect is drawn on).

export type V3 = readonly [number, number, number];
export type Rect = readonly [number, number, number, number];

/** The first point where the ray `origin + t * dir` (dir normalised) goes below `height(x, z)`, or `null` within `maxDist`. */
export function rayTerrain(
  origin: V3,
  dir: V3,
  height: (x: number, z: number) => number,
  maxDist = 1500,
  step = 1,
): [number, number, number] | null {
  const at = (t: number): [number, number, number] => [
    origin[0] + dir[0] * t,
    origin[1] + dir[1] * t,
    origin[2] + dir[2] * t,
  ];
  const below = (p: readonly number[]): boolean => (p[1] ?? 0) <= height(p[0] ?? 0, p[2] ?? 0);
  if (below(origin)) return null;
  let prev = 0;
  for (let t = step; t <= maxDist; t += step) {
    if (!below(at(t))) {
      prev = t;
      continue;
    }
    let lo = prev;
    let hi = t;
    for (let i = 0; i < 20; i += 1) {
      const mid = (lo + hi) / 2;
      if (below(at(mid))) hi = mid;
      else lo = mid;
    }
    const p = at(hi);
    return [p[0], height(p[0], p[2]), p[2]];
  }
  return null;
}

/** `rect` with min / max ordered: `[x0, z0, x1, z1]`. */
export function normRect(r: Rect): [number, number, number, number] {
  return [Math.min(r[0], r[2]), Math.min(r[1], r[3]), Math.max(r[0], r[2]), Math.max(r[1], r[3])];
}

export function rectContains(r: Rect, x: number, z: number): boolean {
  const n = normRect(r);
  return x >= n[0] && x <= n[2] && z >= n[1] && z <= n[3];
}

/** Of the rects that contain `(x, z)`, the one with the smallest area (a small spawn inside a large one stays clickable). */
export function pickRect<T extends { readonly rect: Rect }>(
  items: readonly T[],
  x: number,
  z: number,
): T | null {
  let best: T | null = null;
  let bestArea = Infinity;
  for (const it of items) {
    if (!rectContains(it.rect, x, z)) continue;
    const n = normRect(it.rect);
    const area = (n[2] - n[0]) * (n[3] - n[1]);
    if (area < bestArea) {
      best = it;
      bestArea = area;
    }
  }
  return best;
}

/** The four corners of a rect, `[x, z]`, in the order of {@link moveCorner}: 0 (x0,z0), 1 (x1,z0), 2 (x1,z1), 3 (x0,z1). */
export function corners(r: Rect): [number, number][] {
  const n = normRect(r);
  return [
    [n[0], n[1]],
    [n[2], n[1]],
    [n[2], n[3]],
    [n[0], n[3]],
  ];
}

/** The corner of `r` within `radius` of `(x, z)` (nearest), or `-1`. */
export function pickCorner(r: Rect, x: number, z: number, radius: number): number {
  let best = -1;
  let bestD = radius * radius;
  corners(r).forEach(([cx, cz], i) => {
    const d = (cx - x) ** 2 + (cz - z) ** 2;
    if (d <= bestD) {
      best = i;
      bestD = d;
    }
  });
  return best;
}

/** Snaps to the world grid of `mpu` metres, as ATools' rect handles do (`(int)(p + MPU/2) / MPU * MPU`). */
export function snap(v: number, mpu: number): number {
  return Math.round(v / mpu) * mpu;
}

/** `r` with corner `i` moved to `(x, z)` (the opposite corner stays), normalised, integer metres. */
export function moveCorner(
  r: Rect,
  i: number,
  x: number,
  z: number,
): [number, number, number, number] {
  const n = normRect(r);
  const opp = corners(n)[(i + 2) % 4] ?? [n[0], n[1]];
  return normRect([Math.round(x), Math.round(z), opp[0], opp[1]]);
}

/** `r` moved by `(dx, dz)` (whole metres). */
export function moveRect(r: Rect, dx: number, dz: number): [number, number, number, number] {
  const ix = Math.round(dx);
  const iz = Math.round(dz);
  const n = normRect(r);
  return [n[0] + ix, n[1] + iz, n[2] + ix, n[3] + iz];
}
