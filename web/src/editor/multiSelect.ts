// A group of static objects (multi-select; ATools' box select and copy / paste): Ctrl + click adds or removes an
// object, Shift + drag on empty ground selects the objects inside the box. The group moves by a drag on any of its
// marks or by an exact offset, turns each object, is deleted, duplicated, copied (Ctrl + C) and pasted at the mouse
// (Ctrl + V). Every change goes through the editor program's `objects_batch`: one undo step, every object named by
// its land and ordinal before the batch.

import type { EditorApi, StaticObject } from './api';
import { el, errText } from './dom';

/** One copied object: its model and its place relative to the copy's centre. */
interface ClipItem {
  readonly kind: 'object' | 'sfx';
  readonly model: number;
  readonly dx: number;
  readonly dy: number;
  readonly dz: number;
  readonly angle: number;
  readonly pitch: number;
  readonly roll: number;
  readonly scale: readonly [number, number, number];
}

export const keyOf = (o: StaticObject): string =>
  `${o.table ?? 'object'}:${String(o.land[0])}-${String(o.land[1])}:${String(o.ordinal)}`;

export class ObjectGroup {
  readonly items = new Map<string, StaticObject>();
  /** The pending move of the whole group (metres) and the turn added to each object (degrees). */
  offset: [number, number, number] = [0, 0, 0];
  turn = 0;
  private clip: ClipItem[] = [];
  private deleteArmed = false;
  private out: Node | null = null;

  constructor(
    private readonly api: EditorApi,
    private readonly world: () => number,
    /** Called after a save: the page reloads its objects and layer list. */
    private readonly saved: (status: string) => void,
    /** Redraw the right panel. */
    private readonly redraw: () => void,
  ) {}

  get size(): number {
    return this.items.size;
  }

  get pending(): boolean {
    return this.offset.some((v) => v !== 0) || this.turn !== 0;
  }

  toggle(o: StaticObject): void {
    const k = keyOf(o);
    if (this.items.has(k)) this.items.delete(k);
    else this.items.set(k, o);
    this.deleteArmed = false;
  }

  set(list: readonly StaticObject[]): void {
    this.items.clear();
    for (const o of list) this.items.set(keyOf(o), o);
    this.offset = [0, 0, 0];
    this.turn = 0;
    this.deleteArmed = false;
    this.out = null;
  }

  clear(): void {
    this.set([]);
  }

  /** The marks to draw: every object at its place plus the pending offset. */
  marks(): [number, number][] {
    return [...this.items.values()].map((o) => [
      o.pos[0] + this.offset[0],
      o.pos[2] + this.offset[2],
    ]);
  }

  /** The object of the group nearest `(x, z)` within `r` metres (for a group drag). */
  near(x: number, z: number, r: number): boolean {
    return this.marks().some(([mx, mz]) => Math.hypot(mx - x, mz - z) <= r);
  }

  /** Refresh the members from a new object list (after a reload); members gone are dropped. */
  refresh(list: readonly StaticObject[]): void {
    const by = new Map(list.map((o) => [keyOf(o), o]));
    for (const k of [...this.items.keys()]) {
      const o = by.get(k);
      if (o) this.items.set(k, o);
      else this.items.delete(k);
    }
  }

  private static centre(v: readonly StaticObject[]): [number, number, number] {
    const n = Math.max(1, v.length);
    return [
      v.reduce((s, o) => s + o.pos[0], 0) / n,
      v.reduce((s, o) => s + o.pos[1], 0) / n,
      v.reduce((s, o) => s + o.pos[2], 0) / n,
    ];
  }

  /** Copies `list` (default: the group) to the clipboard; answers how many. */
  copy(list: readonly StaticObject[] = [...this.items.values()]): number {
    const c = ObjectGroup.centre(list);
    this.clip = list
      .filter((o) => o.index !== undefined)
      .map((o) => ({
        kind: o.table === 'sfx' ? 'sfx' : 'object',
        model: o.index ?? 0,
        dx: o.pos[0] - c[0],
        dy: o.pos[1] - c[1],
        dz: o.pos[2] - c[2],
        angle: o.angle,
        pitch: o.pitch ?? 0,
        roll: o.roll ?? 0,
        scale: o.scale,
      }));
    return this.clip.length;
  }

  get clipboard(): number {
    return this.clip.length;
  }

  private async run(ops: unknown[], save: boolean, what: string): Promise<boolean> {
    try {
      const out = (await this.api.call('objects_batch', { world: this.world(), ops, save })) as {
        saved?: unknown;
        edited?: number;
        deleted?: number;
        added?: number;
        warnings?: string[];
      };
      const summary = `${what}: ${String(out.edited ?? 0)} moved / turned, ${String(out.deleted ?? 0)} deleted, ${String(out.added ?? 0)} added`;
      this.out = el(
        'pre',
        { class: 'diff' },
        [
          save ? `Saved (one undo step). ${summary}` : `Check passed (dry run). ${summary}`,
          ...(out.warnings ?? []),
        ].join('\n'),
      );
      if (save) this.saved(summary);
      this.redraw();
      return true;
    } catch (e) {
      this.out = el('pre', { class: 'error' }, errText(e));
      this.redraw();
      return false;
    }
  }

  /** Paste the clipboard with its centre at `(x, z)` (y on the ground, plus each item's height above the centre). */
  async paste(x: number, z: number): Promise<void> {
    if (!this.clip.length) return;
    const ops = this.clip.map((c) => ({
      op: 'add',
      kind: c.kind,
      model: c.model,
      x: Math.round((x + c.dx) * 100) / 100,
      z: Math.round((z + c.dz) * 100) / 100,
      angle: c.angle,
      pitch: c.pitch,
      roll: c.roll,
      scale: c.scale,
    }));
    if (await this.run(ops, true, `pasted ${String(ops.length)}`)) this.clear();
  }

  /** Copies of the group, `dx`, `dz` metres away. */
  async duplicate(dx: number, dz: number): Promise<void> {
    const ops = [...this.items.values()]
      .filter((o) => o.index !== undefined)
      .map((o) => ({
        op: 'add',
        kind: o.table === 'sfx' ? 'sfx' : 'object',
        model: o.index,
        x: o.pos[0] + dx,
        z: o.pos[2] + dz,
        y: o.pos[1],
        angle: o.angle,
        pitch: o.pitch ?? 0,
        roll: o.roll ?? 0,
        scale: o.scale,
      }));
    if (await this.run(ops, true, `duplicated ${String(ops.length)}`)) this.clear();
  }

  /** Copy, then delete (ATools' cut): answers how many went to the clipboard, 0 when the delete failed. */
  async cut(): Promise<number> {
    const n = this.copy();
    const ops = [...this.items.values()].map((o) => ({
      op: 'delete',
      kind: o.table === 'sfx' ? 'sfx' : 'object',
      land: o.land,
      ordinal: o.ordinal,
    }));
    if (!(await this.run(ops, true, `cut ${String(ops.length)}`))) return 0;
    this.clear();
    return n;
  }

  async remove(): Promise<void> {
    const ops = [...this.items.values()].map((o) => ({
      op: 'delete',
      kind: o.table === 'sfx' ? 'sfx' : 'object',
      land: o.land,
      ordinal: o.ordinal,
    }));
    if (await this.run(ops, true, `deleted ${String(ops.length)}`)) this.clear();
  }

  /** The pending move and turn: a dry run or the save. */
  async apply(save: boolean): Promise<void> {
    const ops = [...this.items.values()].map((o) => {
      const op: Record<string, unknown> = {
        op: 'edit',
        kind: o.table === 'sfx' ? 'sfx' : 'object',
        land: o.land,
        ordinal: o.ordinal,
      };
      if (this.offset.some((v) => v !== 0))
        op['pos'] = [0, 1, 2].map(
          (i) => Math.round(((o.pos[i] ?? 0) + (this.offset[i] ?? 0)) * 100) / 100,
        );
      if (this.turn !== 0) op['angle'] = (o.angle + this.turn + 360) % 360;
      return op;
    });
    if ((await this.run(ops, save, `moved ${String(ops.length)}`)) && save) this.clear();
  }

  panel(): HTMLElement {
    const num = (label: string, v: number, set: (n: number) => void, step = '0.5'): HTMLElement => {
      const i = el('input', { type: 'number', step, value: String(v) });
      i.addEventListener('change', () => {
        const n = Number(i.value);
        if (Number.isFinite(n)) set(n);
        this.redraw();
      });
      return el('label', {}, el('span', {}, label), i);
    };
    const button = (label: string, run: () => void, cls?: string): HTMLElement => {
      const b = el('button', cls ? { class: cls } : {}, label);
      b.addEventListener('click', run);
      return b;
    };
    const models = new Map<string, number>();
    for (const o of this.items.values()) models.set(o.model, (models.get(o.model) ?? 0) + 1);
    const dup = { dx: 5, dz: 5 };
    return el(
      'div',
      {},
      el('h2', {}, `${String(this.size)} objects selected`),
      el(
        'p',
        { class: 'meta' },
        [...models].map(([m, n]) => `${m}${n > 1 ? ` x${String(n)}` : ''}`).join(', '),
      ),
      el(
        'p',
        { class: 'help' },
        'Ctrl + click adds or removes one, Shift + drag on empty ground selects a box. Drag any white mark to move ' +
          'the group. Ctrl + C copies, Ctrl + X cuts, Ctrl + V pastes at the mouse, Ctrl + D duplicates, Delete ' +
          'deletes, L locks the selection, Esc clears. Every change is one undo step.',
      ),
      el('h3', {}, 'Move and turn'),
      el(
        'div',
        { class: 'grid3' },
        num('dx', this.offset[0], (n) => (this.offset[0] = n)),
        num('dy', this.offset[1], (n) => (this.offset[1] = n)),
        num('dz', this.offset[2], (n) => (this.offset[2] = n)),
      ),
      num('turn each (degrees)', this.turn, (n) => (this.turn = n), '15'),
      el(
        'div',
        { class: 'buttons' },
        button('Check', () => void this.apply(false)),
        button('Save', () => void this.apply(true), 'primary'),
        button('Reset', () => {
          this.offset = [0, 0, 0];
          this.turn = 0;
          this.redraw();
        }),
      ),
      el('h3', {}, 'Copy'),
      el(
        'div',
        { class: 'grid2' },
        num('duplicate dx', dup.dx, (n) => (dup.dx = n), '1'),
        num('dz', dup.dz, (n) => (dup.dz = n), '1'),
      ),
      el(
        'div',
        { class: 'buttons' },
        button('Duplicate', () => void this.duplicate(dup.dx, dup.dz)),
        button(`Copy (${String(this.size)})`, () => {
          const n = this.copy();
          this.out = el(
            'p',
            { class: 'help' },
            `copied ${String(n)}: Ctrl + V pastes at the mouse`,
          );
          this.redraw();
        }),
        button(`Cut (${String(this.size)})`, () => {
          void this.cut().then((n) => {
            if (n > 0)
              this.out = el(
                'p',
                { class: 'help' },
                `cut ${String(n)}: Ctrl + V pastes at the mouse`,
              );
            this.redraw();
          });
        }),
        button(this.deleteArmed ? `Really delete ${String(this.size)}?` : 'Delete', () => {
          if (!this.deleteArmed) {
            this.deleteArmed = true;
            this.redraw();
            return;
          }
          this.deleteArmed = false;
          void this.remove();
        }),
      ),
      ...(this.out ? [this.out] : []),
    );
  }
}
