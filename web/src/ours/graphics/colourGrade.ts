// Ours, not upstream's: L4 of the lighting plan (Documents/Flyff/notes/phase4b-graphics.md, "Lighting engine"): colour grading.
//
// A gentle mood per hour, on the finished frame (post stage, after the ambient occlusion, before FXAA): a pink-gold dawn, a clear
// slightly richer day, a golden evening, a blue dusk and a cool, a little desaturated night. Outdoors only (indoors and dungeons
// keep their own light: neutral). The hours glide into each other (smooth steps between keys), and a slider scales the whole grade
// (0 = upstream's colours, default 5). Per continent later.
//
// Per pixel:  c = mix(luma, c, saturation);  c = c * gain + lift * (1 - c);  c = (c - 0.5) * contrast + 0.5

import { Vector3 } from 'three';
import { oursGraphics } from './store';

interface Grade {
  readonly sat: number;
  readonly gain: readonly [number, number, number];
  readonly lift: readonly [number, number, number];
  readonly contrast: number;
}

const NEUTRAL: Grade = { sat: 1, gain: [1, 1, 1], lift: [0, 0, 0], contrast: 1 };
const NIGHT: Grade = {
  sat: 0.86,
  gain: [0.93, 0.97, 1.08],
  lift: [0, 0.006, 0.022],
  contrast: 1.05,
};
const DAWN: Grade = {
  sat: 1.0,
  gain: [1.06, 0.99, 0.95],
  lift: [0.02, 0.004, 0.012],
  contrast: 1.0,
};
const DAY: Grade = { sat: 1.08, gain: [1.0, 1.0, 0.99], lift: [0, 0, 0], contrast: 1.04 };
const GOLDEN: Grade = {
  sat: 1.12,
  gain: [1.08, 1.0, 0.9],
  lift: [0.012, 0.004, 0],
  contrast: 1.05,
};
const DUSK: Grade = {
  sat: 0.95,
  gain: [0.97, 0.96, 1.05],
  lift: [0.012, 0, 0.026],
  contrast: 1.03,
};

/** Keys by hour (0..24, wrapping); between two keys a smooth step. */
const KEYS: readonly (readonly [number, Grade])[] = [
  [0, NIGHT],
  [4.5, NIGHT],
  [6.5, DAWN],
  [9, DAY],
  [16, DAY],
  [18.5, GOLDEN],
  [20.5, DUSK],
  [22, NIGHT],
  [24, NIGHT],
];

function mixGrade(a: Grade, b: Grade, t: number): Grade {
  const m = (x: number, y: number): number => x + (y - x) * t;
  return {
    sat: m(a.sat, b.sat),
    gain: [m(a.gain[0], b.gain[0]), m(a.gain[1], b.gain[1]), m(a.gain[2], b.gain[2])],
    lift: [m(a.lift[0], b.lift[0]), m(a.lift[1], b.lift[1]), m(a.lift[2], b.lift[2])],
    contrast: m(a.contrast, b.contrast),
  };
}

/** The grade of an hour (0..24). */
export function gradeAt(hour: number): Grade {
  const h = ((hour % 24) + 24) % 24;
  for (let i = 1; i < KEYS.length; i++) {
    const [h1, g1] = KEYS[i] ?? [24, NIGHT];
    const [h0, g0] = KEYS[i - 1] ?? [0, NIGHT];
    if (h <= h1) {
      const t = h1 > h0 ? (h - h0) / (h1 - h0) : 0;
      return mixGrade(g0, g1, t * t * (3 - 2 * t));
    }
  }
  return NIGHT;
}

/** The slider step 0..10 to the grade's share (step 5 = 0.75, 10 = 1.5: a stronger mood than the keys). */
export function gradeStrength(level: number): number {
  return 0.15 * Math.min(10, Math.max(0, Math.round(level)));
}

export const GRADE_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uScene;
uniform float uSat;
uniform vec3 uGain;
uniform vec3 uLift;
uniform float uContrast;
layout(location = 0) out highp vec4 fragColor;

void main() {
  vec3 c = texelFetch(uScene, ivec2(gl_FragCoord.xy), 0).rgb;
  float l = dot(c, vec3(0.299, 0.587, 0.114));
  c = mix(vec3(l), c, uSat);
  c = c * uGain + uLift * (1.0 - c);
  c = (c - 0.5) * uContrast + 0.5;
  fragColor = vec4(clamp(c, 0.0, 1.0), 1.0);
}
`;

let hour: number | null = null;

/** `oursEnvironment`: the outdoor clock (hours), `null` indoors / in dungeons (neutral). */
export function setGradeClock(h: number | null): void {
  hour = h;
}

export const gradeUniforms = {
  uSat: { value: 1 },
  uGain: { value: new Vector3(1, 1, 1) },
  uLift: { value: new Vector3() },
  uContrast: { value: 1 },
};

/** From the post stage: the uniforms of this frame, or false when the grade is off. */
let gradeOn = false;

export function updateGrade(): boolean {
  const o = oursGraphics().effective();
  gradeOn = false;
  // indoors (no hour) or at strength 0 the grade is neutral: no full-screen pass for nothing (review batch 3)
  if (!o.colourGrade || hour === null || gradeStrength(o.gradeLevel) <= 0) return false;
  const g = mixGrade(NEUTRAL, gradeAt(hour), gradeStrength(o.gradeLevel));
  gradeUniforms.uSat.value = g.sat;
  gradeUniforms.uGain.value.set(g.gain[0], g.gain[1], g.gain[2]);
  gradeUniforms.uLift.value.set(g.lift[0], g.lift[1], g.lift[2]);
  gradeUniforms.uContrast.value = g.contrast;
  gradeOn = true;
  return true;
}

/** Probe. */
export function gradeDebug(): {
  hour: number | null;
  /** false: the pass is skipped this frame (the values below are from the last frame it ran). */
  on: boolean;
  sat: number;
  gain: number[];
  lift: number[];
  contrast: number;
} {
  const r = (v: number): number => Math.round(v * 1000) / 1000;
  return {
    hour: hour === null ? null : r(hour),
    on: gradeOn,
    sat: r(gradeUniforms.uSat.value),
    gain: gradeUniforms.uGain.value.toArray().map(r),
    lift: gradeUniforms.uLift.value.toArray().map(r),
    contrast: r(gradeUniforms.uContrast.value),
  };
}
