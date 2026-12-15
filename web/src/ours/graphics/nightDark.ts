// Ours, not upstream's: the "Night darkness" value of this frame (the user, 2026-12-14: "night time reads as night, but it just isnt
// dark... i want to keep that moonlight look"). Set by smoothSun.ts `oursEnvLight` (slider x the sky schedule's night weight), read by
// the sky (clouds/backdrop.ts, clouds/nightSky.ts). Kept in a module of its own with no imports: backdrop.ts is imported by upstream's
// sky shaders, and smoothSun.ts pulls in the shadow code (an import cycle breaks the boot).

/** How much of each part goes at full darkness (slider 10, deep night). */
export const DARK_AMBIENT = 0.68;
export const DARK_FOG = 0.72;
export const DARK_DIRECT = 0.15;
export const DARK_SKY = 0.7;

let value = 0;

/** 0..1: how dark the night is now; 0 by day, indoors and with the slider at 0. */
export function oursNightDark(): number {
  return value;
}

export function setNightDark(v: number): void {
  value = Math.min(1, Math.max(0, v));
}

let outdoor = false;

/** Whether the frame's world is outdoors with its own sky (light case 3; set by skyLight.ts `oursEnvironment`): the cloud sea reads it
 * (here because this module imports nothing: cloudSea.ts is reached from the shadow pass, and skyLight.ts imports that). */
export function outdoorSky(): boolean {
  return outdoor;
}

export function setOutdoorSky(v: boolean): void {
  outdoor = v;
}
