// Ours, not upstream's: the harness plays an effect on demand (`agent.sfx(xi)`), so a graphics test of effects (soft particles,
// effect light) does not need a skill, a buff NPC or a GM right: the effect system registers itself here (one `ours:` line in
// `render/sfx/SfxSystem.ts`'s constructor), and the probe asks it for `CreateSfx` like a buff would. Effect light
// (ours/graphics/effectLight.ts) reads its live effects through the same registration.

interface SfxLike {
  create(xi: number, o: { src?: number; pos?: readonly [number, number, number] }): number;
}

let system: WeakRef<SfxLike> | null = null;

/** `SfxSystem`'s constructor (the latest world's). */
export function registerSfxSystem(s: SfxLike): void {
  system = new WeakRef(s);
}

/** The registered effect system (ours/graphics/effectLight.ts reads its live effects), `null` before a world. */
export function sfxSystem(): unknown {
  return system?.deref() ?? null;
}

let parts: WeakRef<object> | null = null;

/** `Effects`' constructor (one `ours:` line): its `PartsFx`, whose lightning quads (ELEC weapons) effect light reads. */
export function registerPartsFx(p: object): void {
  parts = new WeakRef(p);
}

/** The registered `PartsFx` (read only), `null` before a world. */
export function partsFx(): unknown {
  return parts?.deref() ?? null;
}

/** Plays effect `xi` on mover `src` (the character for a buff); the handle, or null without an effect system. */
export function playSfx(xi: number, src: number): number | null {
  const s = system?.deref();
  return s ? s.create(xi, { src }) : null;
}
