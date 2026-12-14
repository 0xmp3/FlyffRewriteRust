// Ours, not upstream's: "Sharp text" (the user, 2026-12-14: names and window numbers looked soft and a little pixelated at 4K;
// notes in Documents\Flyff\notes\sharp-text.md).
//
// The cause is the OUTLINE, not the glyph resolution: the original (`CD3DFont::DrawText`, d3dfont.cpp:333-356) outlines a string by
// drawing it eight times offset by +-2 px. At 1x the antialiased 1.3 px Verdana strokes nearly close the gaps; at a device pixel ratio
// or UI scale of 1.5 the copies sit 3 device px apart around 2 px strokes, so the outline falls apart into ghost copies with gaps.
//
// With the switch on the outline is continuous at any scale:
// - canvas text (the world overlay's names, `GlyphAtlas.drawOutlinedText`): one round-join stroke of width 2 x outline under the fill;
// - DOM text (`fonts.ts outlineShadow`, the HUD's centre messages and target frame): copies on a circle of radius `outline` (16 for
//   outline 2, 12 for 1) plus an inner ring at half the radius that closes the gap next to thin strokes.
// Metrics stay the original's (advances, cells, outline distance in virtual px), so no layout moves.
//
// Live without re-rendering React: `outlineShadow` returns `var(--ours-ol-<key>, <the original eight copies>)`. The variable is defined
// only under `:root.ours-sharp-text` (a rule per outline size and colour, added the first time a pair is seen), so with the switch off
// the fallback, upstream's own string, is what the browser draws.
//
// Hooks (each marked ours:) in `ui/text/fonts.ts`, `render/overlay/GlyphAtlas.ts`, `features/hud/HudOverlay.tsx`,
// `features/hud/targetFrame/TargetFrame.tsx`. This module imports nothing from upstream (fonts.ts imports it: no cycle).

import { oursGraphics } from './store';

const ROOT_CLASS = 'ours-sharp-text';
const STYLE_ID = 'ours-sharp-text-rules';

let on = false;
let installed = false;
const keys = new Map<string, string>();

/** Whether Sharp text is on now (canvas drawers read it per draw). */
export function sharpTextOn(): boolean {
  install();
  return on;
}

/** The offsets of the continuous outline for DOM text: a ring at `o` and, for `o >= 2`, an inner ring at `o / 2`. */
export function ringOffsets(o: number): [number, number][] {
  const out: [number, number][] = [];
  const ring = (r: number, n: number): void => {
    for (let i = 0; i < n; i += 1) {
      const a = (i / n) * Math.PI * 2;
      out.push([round2(Math.cos(a) * r), round2(Math.sin(a) * r)]);
    }
  };
  ring(o, o >= 2 ? 16 : 12);
  if (o >= 2) ring(o / 2, 8);
  return out;
}

function round2(v: number): number {
  const r = Math.round(v * 100) / 100;
  return Object.is(r, -0) ? 0 : r;
}

/** The `text-shadow` of the continuous outline. */
export function ringShadow(o: number, color: string): string {
  return ringOffsets(o)
    .map(([x, y]) => `${String(x)}px ${String(y)}px 0 ${color}`)
    .join(', ');
}

/**
 * The hook of `outlineShadow` (and the HUD's copies): wraps upstream's `text-shadow` string `orig` so Sharp text can replace it live.
 * Outside a browser (tests, Node) it returns `orig` unchanged.
 */
export function sharpOutline(o: number, color: string, orig: string): string {
  if (typeof document === 'undefined' || !(o > 0)) return orig;
  install();
  color = quantizeAlpha(color);
  const id = `${String(o)}|${color}`;
  let key = keys.get(id);
  if (key === undefined) {
    key = `ours-ol-${String(keys.size)}`;
    keys.set(id, key);
    addRule(`:root.${ROOT_CLASS} { --${key}: ${ringShadow(o, color)}; }`);
  }
  return `var(--${key}, ${orig})`;
}

/** `rgba(r,g,b,a)` with its alpha rounded to 1/16: a fading HUD line passes a new alpha every frame, and each distinct colour adds a
 * CSS rule (an insertRule restyles the document; review 2026-12-15). Other colour forms pass unchanged. */
export function quantizeAlpha(color: string): string {
  const m = /^rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([\d.]+)\s*\)$/.exec(color);
  if (!m) return color;
  const a = Math.round(Math.min(1, Math.max(0, Number(m[4]))) * 16) / 16;
  return `rgba(${m[1] ?? '0'},${m[2] ?? '0'},${m[3] ?? '0'},${String(a)})`;
}

/** The canvas outline: a round-join stroke of width `2 * o` (the caller draws the fill afterwards). */
export function strokeOutline(
  ctx: {
    strokeStyle: string | CanvasGradient | CanvasPattern;
    lineWidth: number;
    lineJoin: CanvasLineJoin;
    strokeText(text: string, x: number, y: number): void;
  },
  text: string,
  x: number,
  y: number,
  o: number,
  color: string,
): void {
  ctx.strokeStyle = color;
  ctx.lineWidth = 2 * o;
  ctx.lineJoin = 'round';
  ctx.strokeText(text, x, y);
}

function addRule(rule: string): void {
  let el = document.getElementById(STYLE_ID) as HTMLStyleElement | null;
  if (!el) {
    el = document.createElement('style');
    el.id = STYLE_ID;
    document.head.appendChild(el);
  }
  el.sheet?.insertRule(rule, el.sheet.cssRules.length);
}

function apply(): void {
  on = oursGraphics().effective().sharpText;
  if (typeof document !== 'undefined') document.documentElement.classList.toggle(ROOT_CLASS, on);
}

function install(): void {
  if (installed) return;
  installed = true;
  apply();
  oursGraphics().subscribe(apply);
}

/** `ours.graphics.state().sharpText`. */
export function sharpTextDebug(): { on: boolean; rules: number; rootClass: boolean } {
  return {
    on,
    rules: keys.size,
    rootClass:
      typeof document !== 'undefined' && document.documentElement.classList.contains(ROOT_CLASS),
  };
}
