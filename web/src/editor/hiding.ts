// Seeing into interiors from above (the user, 2026-12-05): hiding static objects on the page only, nothing is written.
// Three ways, as ATools' WorldEditor has them ("Cacher", "Cacher les objets au dessus", "Afficher tout",
// `WorldEditor/ObjectEdition.cpp` `CObjectHideCommand`) plus a height cut of our own:
// - a **height cut**: nothing is drawn above y = h, cut through the models themselves (`editorCut` of the model
//   shader): the DuDaDk prison's tunnels carry their ceiling in the same model as their floor (pivot y 85, ceiling at
//   101), so only a cut through the geometry opens them; objects whose pivot is above h are not picked either;
// - **hide the selection** (the picked object or the group) until "Show all";
// - **hide the objects above the selection**: ATools hides every object within 100 m (x / z) of the selection's
//   centre whose pivot is at or above the centre's height, the selection included. Ours keeps the selection and what
//   stands on its level visible: only pivots more than `ABOVE_MARGIN` higher go (the roof over a floor you picked).
// Hiding by hand and "above" test the object's pivot (game coordinates), like ATools'; one model that holds both
// the walls and the roof needs the height cut.

import { el } from './dom';
import type { StaticObject } from './api';
import { editorCut } from '../render/gl/materials/modelShader';

/** ATools' radius of "the objects above" (`D3DXVec2Length(...) > 100.0f`). */
const ABOVE_RADIUS = 100;
/** How much higher than the selection's centre a pivot must be to count as "above" (ours; ATools: 0, inclusive). */
const ABOVE_MARGIN = 0.5;
/** Two pivots closer than this are the same object (the page's numbers and the renderer's float32 copies). */
const SAME = 0.05;

type V3 = readonly [number, number, number];

export class ObjectHiding {
  /** The height cut (game y), or null when off. */
  private cut: number | null = null;
  private cutValue = 0;
  /** Hidden objects by pivot, bucketed by whole metres of x / z. */
  private readonly hidden = new Map<string, V3[]>();
  private hiddenCount = 0;
  /** "The objects above": hide pivots above `y` within `ABOVE_RADIUS` of `(x, z)`. */
  private readonly above: { x: number; z: number; y: number }[] = [];
  private readonly cutBox = el('input', { type: 'checkbox' });
  private readonly cutInput = el('input', { type: 'number', step: '1' });
  private readonly cutRange = el('input', { type: 'range', step: '0.5' });
  private readonly info = el('div', { class: 'help' });

  constructor(
    /** Called after every change: the page hands the new filter to the renderer and redraws its marks. */
    private readonly changed: () => void,
    /** The selected objects (the single selection or the group). */
    private readonly selection: () => readonly StaticObject[],
    /** The height of the view's centre (where the camera looks), for the cut's slider range. */
    private readonly viewY: () => number,
  ) {
    const setCut = (v: number): void => {
      if (!Number.isFinite(v)) return;
      this.cutValue = Math.round(v * 2) / 2;
      this.cutInput.value = String(this.cutValue);
      this.cutRange.value = String(this.cutValue);
      if (this.cutBox.checked) this.cut = this.cutValue;
      this.update();
    };
    this.cutBox.addEventListener('change', () => {
      if (this.cutBox.checked && this.cut === null && this.cutInput.value === '') {
        this.recentre();
        setCut(this.viewY() + 3);
      }
      this.cut = this.cutBox.checked ? this.cutValue : null;
      this.update();
    });
    this.cutInput.addEventListener('change', () => {
      setCut(Number(this.cutInput.value));
    });
    this.cutRange.addEventListener('input', () => {
      setCut(Number(this.cutRange.value));
    });
    this.cutRange.addEventListener('pointerdown', () => {
      if (!this.cutBox.checked) {
        this.cutBox.checked = true;
        this.cut = this.cutValue;
      }
    });
  }

  /** True when the object at pivot `(x, y, z)` (game coordinates) is hidden, or its pivot is above the cut. */
  hides(x: number, y: number, z: number): boolean {
    if (this.cut !== null && y > this.cut) return true;
    return this.hiddenByHand(x, y, z);
  }

  /** Hidden by hand or as "above" (the renderer's filter; the cut is the shader's). */
  private hiddenByHand(x: number, y: number, z: number): boolean {
    for (const a of this.above) {
      if (y > a.y && Math.hypot(x - a.x, z - a.z) <= ABOVE_RADIUS) return true;
    }
    if (this.hiddenCount === 0) return false;
    const bx = Math.floor(x);
    const bz = Math.floor(z);
    for (let i = -1; i <= 1; i++) {
      for (let j = -1; j <= 1; j++) {
        for (const p of this.hidden.get(`${String(bx + i)},${String(bz + j)}`) ?? []) {
          if (Math.abs(p[0] - x) < SAME && Math.abs(p[1] - y) < SAME && Math.abs(p[2] - z) < SAME)
            return true;
        }
      }
    }
    return false;
  }

  /** `hides` of a page object (its stored pivot). */
  hidesObject(o: StaticObject): boolean {
    return this.hides(o.pos[0], o.pos[1], o.pos[2]);
  }

  /** The renderer's filter, or null when nothing is hidden (the renderer then skips the test). */
  filter(): ((x: number, y: number, z: number) => boolean) | null {
    if (this.above.length === 0 && this.hiddenCount === 0) return null;
    return (x, y, z) => this.hiddenByHand(x, y, z);
  }

  /** Hides `list` (the selection) until "Show all". */
  hideObjects(list: readonly StaticObject[]): number {
    for (const o of list) {
      const k = `${String(Math.floor(o.pos[0]))},${String(Math.floor(o.pos[2]))}`;
      const bucket = this.hidden.get(k) ?? [];
      bucket.push([o.pos[0], o.pos[1], o.pos[2]]);
      this.hidden.set(k, bucket);
      this.hiddenCount++;
    }
    this.update();
    return list.length;
  }

  /** Hides what stands above the centre of `list` (ATools' "hide the objects above"). */
  hideAbove(list: readonly StaticObject[]): boolean {
    if (list.length === 0) return false;
    const n = list.length;
    const x = list.reduce((s, o) => s + o.pos[0], 0) / n;
    const y = list.reduce((s, o) => s + o.pos[1], 0) / n;
    const z = list.reduce((s, o) => s + o.pos[2], 0) / n;
    this.above.push({ x, z, y: y + ABOVE_MARGIN });
    this.update();
    return true;
  }

  /** Shows every hidden object again; the height cut stays as its switch says. */
  showAll(): void {
    this.hidden.clear();
    this.hiddenCount = 0;
    this.above.length = 0;
    this.update();
  }

  /** Puts the cut slider's range around the view's height (60 m below to 60 m above). */
  private recentre(): void {
    const y = Math.round(this.viewY());
    this.cutRange.min = String(y - 60);
    this.cutRange.max = String(y + 60);
  }

  private update(): void {
    editorCut.y.value = this.cut ?? 1e9;
    const parts: string[] = [];
    if (this.cut !== null) parts.push(`cut at y ${String(this.cut)}`);
    if (this.above.length > 0)
      parts.push(`${String(this.above.length)} "above" area${this.above.length > 1 ? 's' : ''}`);
    if (this.hiddenCount > 0) parts.push(`${String(this.hiddenCount)} hidden by hand`);
    this.info.textContent = parts.length > 0 ? parts.join(', ') : 'Nothing hidden.';
    this.changed();
  }

  /** The panel: the height cut and the hide buttons (the View section). */
  panel(): HTMLElement {
    this.recentre();
    const btn = (label: string, title: string, act: () => void): HTMLElement => {
      const b = el('button', { type: 'button', title }, label);
      b.addEventListener('click', act);
      return b;
    };
    const fromSel = btn('to the selection', 'Set the cut just above the selected object', () => {
      const s = this.selection();
      if (s.length === 0) return;
      const y = Math.max(...s.map((o) => o.pos[1])) + 2;
      this.recentre();
      this.cutBox.checked = true;
      this.cutValue = Math.round(y * 2) / 2;
      this.cutInput.value = String(this.cutValue);
      this.cutRange.value = String(this.cutValue);
      this.cut = this.cutValue;
      this.update();
    });
    const recentre = btn('↻', 'Centre the slider on the view’s height', () => {
      this.recentre();
    });
    this.update();
    return el(
      'div',
      { class: 'hiding' },
      el('label', { class: 'check' }, this.cutBox, ' cut away all above y', this.cutInput),
      el('div', { class: 'cutline' }, this.cutRange, recentre),
      el(
        'div',
        { class: 'buttons' },
        fromSel,
        btn('Hide selection', 'Hide the selected objects (H)', () => {
          this.hideObjects(this.selection());
        }),
        btn(
          'Hide above',
          'Hide the objects above the selection, within 100 m (Shift + H; ATools’ “objects above”)',
          () => {
            this.hideAbove(this.selection());
          },
        ),
        btn('Show all', 'Show every hidden object again (Alt + H)', () => {
          this.showAll();
        }),
      ),
      this.info,
    );
  }
}
