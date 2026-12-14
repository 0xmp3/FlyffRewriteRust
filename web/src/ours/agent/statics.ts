// Ours, not upstream's: the static objects around a point, for the harness's surroundings view (`agent.statics(x, z, r)`): a bridge, a
// lamp post, a signpost by model file and position, so a test can find "the end of the bridge" in one call. Upstream's `StaticObjects`
// hands us its model map in its constructor (one ours: line); nothing here changes it.

interface ObjLike {
  readonly px: number;
  readonly py: number;
  readonly pz: number;
  readonly r: number;
}
interface ModelLike {
  readonly path: string;
  readonly objects: readonly ObjLike[];
}

let models: WeakRef<Map<number, ModelLike>> | null = null;
let instance: WeakRef<object> | null = null;

/** `StaticObjects`' constructor: its model map (the latest world's). */
export function registerStatics(map: Map<number, ModelLike>, statics?: object): void {
  models = new WeakRef(map);
  instance = statics ? new WeakRef(statics) : null;
}

/** The registered `StaticObjects` itself (ours/graphics/grass.ts adds its grass clumps as a land of its own), `null` before a world. */
export function staticObjects(): unknown {
  return instance?.deref() ?? null;
}

/** The registered model map itself (ours/graphics/pointLights.ts reads its light objects), `null` before a world. */
export function staticModels(): Map<number, unknown> | null {
  return (models?.deref() as Map<number, unknown> | undefined) ?? null;
}

export interface StaticNear {
  /** The model file (`obj_bridge01.o3d`...), the last part of its path. */
  readonly model: string;
  /** LH metres (the server's and `self().pos`'s space). */
  readonly pos: readonly [number, number, number];
  readonly dist: number;
  readonly radius: number;
}

/** Static objects within `r` metres of (x, z) (LH), nearest first; `grep` filters the model file name (a regular expression). */
export function staticsNear(x: number, z: number, r: number, grep?: string, n = 40): StaticNear[] {
  const map = models?.deref();
  if (!map) return [];
  const re = grep ? new RegExp(grep, 'i') : null;
  const out: StaticNear[] = [];
  for (const m of map.values()) {
    const file = m.path.split('/').pop() ?? m.path;
    if (re && !re.test(file)) continue;
    for (const o of m.objects) {
      // three.js space mirrors z
      const dx = o.px - x;
      const dz = -o.pz - z;
      const d = Math.hypot(dx, dz);
      if (d <= r + o.r) {
        out.push({
          model: file,
          pos: [
            Math.round(o.px * 10) / 10,
            Math.round(o.py * 10) / 10,
            Math.round(-o.pz * 10) / 10,
          ],
          dist: Math.round(d * 10) / 10,
          radius: Math.round(o.r * 10) / 10,
        });
      }
    }
  }
  return out.sort((a, b) => a.dist - b.dist).slice(0, n);
}
