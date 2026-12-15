// Ours: keeps every model shader program alive once it has been compiled (BUGS.md B8, 2026-12-15: stutters while walking and turning).
//
// three.js deletes a program as soon as the last material using it is disposed. Objects fading in and out at the edge of the view (and
// characters fading in) make and dispose alpha-blended materials all the time, so their program was deleted and compiled again over and
// over: a walk with the camera spinning linked one variant 145 times in 8 s, a few of them blocking a frame for 200+ ms (the browser waits
// for the compile when three reads the program's log). Here the FIRST material of each program (by name: MaterialFactory names a model
// material by its defines) that has been drawn is never really disposed: its program keeps a user, so three never deletes it. One
// material per variant stays in memory (a few dozen at most); its texture is the cache's to free.
//
// Hook: `modelPatch.oursMaterial` (every model material) calls `pinProgram`. A module of its own that imports nothing of ours.

import type { Material, WebGLRenderer } from 'three';

/** The variants that have a kept material, by material name. */
const pinned = new Map<string, Material>();
let renderer: WebGLRenderer | null = null;

/** Our shadow pass hook gives the renderer (to tell whether a material has been drawn). */
export function setPinRenderer(r: WebGLRenderer): void {
  renderer = r;
}

/** Whether three has made a program for `m` (it has been drawn or compiled). */
function hasProgram(m: Material): boolean {
  if (!renderer) return false;
  const p = renderer.properties.get(m) as { currentProgram?: unknown } | undefined;
  return p?.currentProgram !== undefined && p.currentProgram !== null;
}

/** A new model material: the candidate keeper of its program until one of its kind has been drawn and disposed. */
export function pinProgram(m: Material): void {
  const name = m.name;
  if (name === '' || pinned.has(name)) return;
  const dispose = m.dispose.bind(m);
  m.dispose = () => {
    // drawn: kept (its program stays); never drawn: there is no program to keep, so it goes and the next one of its kind may be kept
    if (pinned.get(name) === m) return;
    if (!pinned.has(name) && hasProgram(m)) {
      pinned.set(name, m);
      return;
    }
    dispose();
  };
}

/** Probe: the variants kept. */
export function pinnedPrograms(): string[] {
  return [...pinned.keys()];
}
