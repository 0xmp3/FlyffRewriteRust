// The sliders of the option tabs: `GetStepPos`, `GetSliderStep` and `GetRangeSlider` of `CWndOptVideo` / `CWndOptionGame`
// (`src:_Interface/WndOption.cpp`, `WndOptionGame.cpp`). A slider is a WTYPE_CUSTOM placeholder of the layout (only its rect is used):
// the bar `WndVolumeBar.tga` stretched over the rect and the 16 x 16 knob `ButtSpin.tga` at the step's position, painted by the window
// (`OnDraw`). A press on the knob starts a drag (`SetCapture`); a press elsewhere on the bar moves ONE step towards the pointer.
//
// Two deliberate differences: a bar press is clamped to `0..division` (the original stepped past the end, and for brightness then read
// `m_nBrightTable` out of bounds); a drag moves the knob all the way to the pointer in one mouse move (the original moved one step per
// `WM_MOUSEMOVE`, so a fast drag lagged behind the cursor). The steps themselves are the original's.

import type { SpriteEntry } from '../../controls/SpriteLayer';
import { rectWidth, type Point, type Rect } from '../../layout/geometry';
import type { WidcKey } from '../../layout/registry';
import type { WndNeuz } from '../../wnd/WndNeuz';

export const SLIDER_BAR = 'theme/WndVolumeBar.tga';
export const SLIDER_KNOB = 'theme/ButtSpin.tga';
/** `MAX_SLIDER`. */
export const MAX_SLIDER = 10;
const KNOB = 16;

/** `GetStepPos(nStep, nWidth, nDivision).x`: the knob's offset from the left of the bar. */
export function stepPos(step: number, width: number, division: number): number {
  if (division === 1 && step !== 0) return step * width - KNOB;
  return step * Math.trunc(width / (division + 1));
}

/** One step of `GetRangeSlider` (no clamp) followed by its clamp; returns the new step. */
function rangeStep(rect: Rect, step: number, x: number, division: number): number {
  const w = rectWidth(rect);
  let s = step;
  if (x > rect.l + stepPos(s, w, division)) s += 1;
  if (x < rect.l + stepPos(s, w, division)) s -= 1;
  return Math.min(division, Math.max(0, s));
}

/** `GetRangeSlider` repeated until the step no longer changes (at most `division + 1` times). */
export function dragStep(rect: Rect, step: number, x: number, division: number): number {
  let s = step;
  for (let i = 0; i <= division + 1; i += 1) {
    const next = rangeStep(rect, s, x, division);
    if (next === s) break;
    s = next;
  }
  return s;
}

const inside = (r: Rect, p: Point): boolean => p.x >= r.l && p.x < r.r && p.y >= r.t && p.y < r.b;

export interface SliderDef {
  /** The WTYPE_CUSTOM placeholder (`WIDC_CUSTOM1`, ...). */
  readonly id: WidcKey;
  /** The last step (`nDivision`): 5 for the effect level, 1 for the BG effects, `MAX_SLIDER` otherwise. */
  readonly division: number;
  /** The current step. */
  read(): number;
  /** A new step (already clamped). */
  write(step: number): void;
}

/** The sliders of one tab: their pictures and the press / drag / release of the window. */
export class SliderSet {
  readonly #wnd: WndNeuz;
  readonly #defs: readonly SliderDef[];
  #drag: SliderDef | null = null;

  constructor(wnd: WndNeuz, defs: readonly SliderDef[]) {
    this.#wnd = wnd;
    this.#defs = defs;
  }

  get dragging(): boolean {
    return this.#drag !== null;
  }

  #rect(d: SliderDef): Rect | null {
    return this.#wnd.getWndCtrl(d.id)?.rect ?? null;
  }

  /** The bars and knobs in client coordinates (`OnDraw`). */
  sprites(): SpriteEntry[] {
    const out: SpriteEntry[] = [];
    for (const d of this.#defs) {
      const r = this.#rect(d);
      if (!r) continue;
      const w = rectWidth(r);
      out.push({ key: `bar-${String(d.id)}`, path: SLIDER_BAR, x: r.l, y: r.t, w, h: r.b - r.t });
      out.push({
        key: `knob-${String(d.id)}`,
        path: SLIDER_KNOB,
        x: r.l + stepPos(d.read(), w, d.division),
        y: r.t,
        w: KNOB,
        h: KNOB,
      });
    }
    return out;
  }

  /** `OnLButtonDown`: `true` when the press hit a slider (a knob press starts the drag). */
  press(pt: Point): boolean {
    for (const d of this.#defs) {
      const r = this.#rect(d);
      if (!r) continue;
      const knobX = r.l + stepPos(d.read(), rectWidth(r), d.division);
      if (inside({ l: knobX, t: r.t, r: knobX + KNOB, b: r.b }, pt)) {
        this.#drag = d;
        this.#wnd.setCapture();
        return true;
      }
      if (inside(r, pt)) {
        const step = Math.min(d.division, Math.max(0, d.read() + (pt.x > knobX ? 1 : -1)));
        if (step !== d.read()) d.write(step);
        return true;
      }
    }
    return false;
  }

  /** `OnMouseMove` while a knob is held. */
  move(pt: Point): void {
    const d = this.#drag;
    if (!d) return;
    const r = this.#rect(d);
    if (!r) return;
    const step = dragStep(r, d.read(), pt.x, d.division);
    if (step !== d.read()) d.write(step);
  }

  /** `OnLButtonUp`: the drag ends. */
  release(): void {
    if (!this.#drag) return;
    this.#drag = null;
    this.#wnd.releaseCapture();
  }
}
