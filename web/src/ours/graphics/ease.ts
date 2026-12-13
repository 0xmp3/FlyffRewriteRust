// Ours, not upstream's: easing of the light over real time (Phase 4b step 4e). A light that changes at once (a continent border, where
// upstream blends the colours over 2 s but switches the direction instantly; a seam of the original's sun angle; our sun handing over
// to the moon) turns over about a second instead. A pause longer than SNAP_MS (loading, a hidden tab) snaps to the target.

/** Time constant of the easing: ~63 % of a change after this, ~95 % after three times this. */
export const EASE_MS = 600;
const SNAP_MS = 2000;

const now = (): number => performance.now();

/** Bumped by `snapEasing()`: every eased value jumps to its next target once (the harness after it sets the game clock). */
let generation = 0;
export function snapEasing(): void {
  generation++;
}

/** A direction eased toward its target (normalised); `null` until the first target. */
export class EasedDirection {
  private x = 0;
  private y = -1;
  private z = 0;
  private last = -Infinity;
  private gen = 0;

  /** The eased direction now (without a step). */
  current(): [number, number, number] {
    return [this.x, this.y, this.z];
  }

  /** Moves toward `t` by the time passed since the last call and returns the eased direction (in `out`). */
  step(
    t: readonly [number, number, number],
    out: [number, number, number],
    ms: number = EASE_MS,
  ): [number, number, number] {
    const n = now();
    const dt = this.gen !== generation ? Infinity : n - this.last;
    this.gen = generation;
    this.last = n;
    const k = dt > SNAP_MS ? 1 : 1 - Math.exp(-dt / ms);
    const x = this.x + (t[0] - this.x) * k;
    const y = this.y + (t[1] - this.y) * k;
    const z = this.z + (t[2] - this.z) * k;
    const l = Math.hypot(x, y, z) || 1;
    this.x = x / l;
    this.y = y / l;
    this.z = z / l;
    out[0] = this.x;
    out[1] = this.y;
    out[2] = this.z;
    return out;
  }
}

/** A number eased toward its target. */
export class EasedValue {
  private v = 0;
  private last = -Infinity;
  private gen = 0;

  step(t: number): number {
    const n = now();
    const dt = this.gen !== generation ? Infinity : n - this.last;
    this.gen = generation;
    this.last = n;
    const k = dt > SNAP_MS ? 1 : 1 - Math.exp(-dt / EASE_MS);
    this.v += (t - this.v) * k;
    return this.v;
  }
}
