// `OptionsAdvancedPage` (task ui-options, WP-UI-64): the code-built third tab of `APP_OPTIONEX`, a home for the web-only options of PL-125 /
// PL-138 / PL-166 that V15's two tabs have no room for (the graphics tier, the audio extras, fullscreen, the FPS display ...). No layout:
// the geometry is code. For every group with a visible row that no V15 page places (a row with a `slot` or a bind to `APP_OPTEX_AV12` /
// `APP_OPTEX_GAME12` is placed by its layout; a row of a standalone window never shows here) a title row, then the rows:
//
//   check = check button, button = push button (two per line, the columns at x = 8 and x = 252, 22 px apart);
//   choice = radios up to four choices else a combo box, slider = the V15 slider with a label, text = static lines (wrapped), each on a line
//   of its own.
//
// The page follows `ports.subscribe` (rebuilds when the set of rows changes, re-syncs the values otherwise) and scrolls with a vertical
// `ScrollBar` / the wheel when its rows do not fit, so siblings may add rows. Rows outside the view are not built.

import type { Button } from '../../controls/Button';
import type { ComboBox } from '../../controls/ComboBox';
import type { Control } from '../../wnd/Control';
import { ScrollBar } from '../../controls/ScrollBar';
import type { Static } from '../../controls/Static';
import type { Point, Rect } from '../../layout/geometry';
import { rectHeight, rectWidth } from '../../layout/geometry';
import {
  WBS_CAPTION,
  WBS_CHECK,
  WBS_NOFRAME,
  WBS_RADIO,
  WTYPE_BUTTON,
  WTYPE_COMBOBOX,
  WTYPE_STATIC,
  Wnm,
} from '../../layout/styles';
import type { Shortcut } from '../../dnd/shortcut';
import type { WidcKey } from '../../layout/registry';
import type { WndBase } from '../../wnd/WndBase';
import { CodePage } from '../char/CodePage';
import { SliderBank } from './OptionsBound';
import type { OptionRowView, OptionsPorts } from './ports';

/** The id the page has as a child of the tab control. */
export const ADVANCED_PAGE_ID = 0x7d00;
const ID_SCROLL = 0x7d01;
const ID_BASE = 0x7e00;

/** `Static` style of the layout statics (`0x2260000`): the group titles use it. */
const TITLE_STYLE = 0x2260000 | WBS_CAPTION | WBS_NOFRAME;
const LABEL_STYLE = WBS_CAPTION | WBS_NOFRAME;
/** Rows are 22 px apart; the columns start at 8 and 252. */
export const ROW_PITCH = 22;
export const COL_X = [8, 252] as const;
const MARGIN = 8;
const CELL_W = 228;
const LABEL_W = 156;
const CONTROL_X = 170;
const SLIDER_W = 178;
const TEXT_CHARS = 74;
const TEXT_LINE = 16;

/** Whether a row belongs on this page. */
export function flowsOnAdvanced(row: OptionRowView): boolean {
  if (!row.visible || row.standalone || row.slot !== null) return false;
  if (row.binds.some((b) => b.app === 'APP_OPTEX_AV12' || b.app === 'APP_OPTEX_GAME12'))
    return false;
  if (row.kind === 'text' && (typeof row.value !== 'string' || row.value === '')) return false;
  return true;
}

/** Wraps a text to lines of at most `width` characters (on spaces; a '\n' is a break). */
export function wrapText(text: string, width: number): string[] {
  const out: string[] = [];
  for (const para of text.split('\n')) {
    let line = '';
    for (const word of para.split(' ')) {
      if (line === '') line = word;
      else if (line.length + 1 + word.length <= width) line += ` ${word}`;
      else {
        out.push(line);
        line = word;
      }
    }
    out.push(line);
  }
  return out;
}

interface Built {
  readonly row: OptionRowView;
  readonly buttons: Button[];
  readonly combo: ComboBox | null;
  readonly slot: string | null;
  /** The centre of the control in page coordinates (virtual px). */
  readonly point: Point;
  readonly choicePoints: Point[];
}

interface Item {
  readonly kind: 'title' | 'row';
  readonly y: number;
  readonly height: number;
  readonly x: number;
  readonly title?: string;
  readonly row?: OptionRowView;
}

/** The page layout: items with their y in the unscrolled content (pure, tested). */
export function layoutAdvanced(rows: readonly OptionRowView[]): { items: Item[]; height: number } {
  const items: Item[] = [];
  let y = 0;
  let col = 0;
  let group: string | null = null;
  const closeHalfLine = (): void => {
    if (col === 1) {
      y += ROW_PITCH;
      col = 0;
    }
  };
  for (const row of rows) {
    if (row.group !== group) {
      closeHalfLine();
      if (group !== null) y += 6;
      group = row.group;
      items.push({ kind: 'title', y, height: ROW_PITCH, x: MARGIN, title: row.groupTitle });
      y += ROW_PITCH;
    }
    if (row.kind === 'check' || row.kind === 'button') {
      items.push({ kind: 'row', y, height: ROW_PITCH, x: COL_X[col] ?? MARGIN, row });
      if (col === 1) {
        y += ROW_PITCH;
        col = 0;
      } else col = 1;
    } else {
      closeHalfLine();
      const height =
        row.kind === 'text'
          ? Math.max(1, wrapText(String(row.value), TEXT_CHARS).length) * TEXT_LINE + 6
          : ROW_PITCH;
      items.push({ kind: 'row', y, height, x: MARGIN, row });
      y += height;
    }
  }
  closeHalfLine();
  return { items, height: y };
}

export class OptionsAdvancedPage extends CodePage {
  readonly #ports: () => OptionsPorts;
  #bank: SliderBank | null = null;
  #bar: ScrollBar | null = null;
  #off: (() => void) | null = null;
  #built: Built[] = [];
  #kids: Control[] = [];
  #slots: string[] = [];
  #ids = new Map<number, { rowId: string; index: number }>();
  #signature = '';
  #offset = 0;
  #contentHeight = 0;
  #nextId = ID_BASE;
  /** ours: room kept free above the rows (a subclass's header); the rows and the scroll bar start below it. */
  readonly #inset: number;

  constructor(ports: () => OptionsPorts, opts: { readonly top?: number } = {}) {
    super();
    this.#ports = ports;
    this.#inset = opts.top ?? 0; // ours: header room of the Upgrades tab (ours/graphics/tab.ts)
  }

  /** ours: the height the rows have (the client minus the top inset). */
  #viewHeight(): number {
    return rectHeight(this.getClientRect(false)) - this.#inset;
  }

  /** The rows the page shows now (tests, the probe). */
  get built(): readonly Readonly<Built>[] {
    return this.#built;
  }
  get scrollBar(): ScrollBar | null {
    return this.#bar;
  }
  get contentHeight(): number {
    return this.#contentHeight;
  }
  get scrollOffset(): number {
    return this.#offset;
  }
  get bank(): SliderBank | null {
    return this.#bank;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    const ports = this.#ports();
    this.#bank = new SliderBank(this, (id, step) => {
      ports.set(id, step);
    });
    const client = this.getClientRect(false);
    this.#bar = this.addControl(new ScrollBar(), ID_SCROLL, {
      l: rectWidth(client) - 15,
      t: this.#inset, // ours: below the header
      r: rectWidth(client),
      b: rectHeight(client),
    });
    this.#bar.setVisible(false);
    this.#bar.onScroll = (pos) => {
      this.#scrollTo(pos * ROW_PITCH);
    };
    this.#bar.forwardWheel = (n) => {
      this.onMouseWheel(n);
    };
    this.#refresh();
    this.#off = ports.subscribe(() => {
      this.#refresh();
    });
  }

  override onDestroy(): void {
    this.#off?.();
    this.#bank?.dispose();
    super.onDestroy();
  }

  // ---- building ------------------------------------------------------------------------------------------------------------

  #rows(): OptionRowView[] {
    return this.#ports().rows().filter(flowsOnAdvanced);
  }

  static signature(rows: readonly OptionRowView[]): string {
    return rows
      .map(
        (r) =>
          `${r.id}|${r.kind}|${String(r.choices.length)}|${String(r.steps)}|${r.group}|${r.label}|${r.kind === 'text' ? String(r.value) : ''}`,
      )
      .join(';');
  }

  #refresh(): void {
    const rows = this.#rows();
    const sig = OptionsAdvancedPage.signature(rows);
    if (sig !== this.#signature) {
      this.#signature = sig;
      this.#rebuild(rows);
    } else {
      this.#syncValues(rows);
    }
  }

  #clear(): void {
    for (const c of this.#kids) this.removeControl(c);
    for (const s of this.#slots) {
      this.removeCustomCanvas(s);
      this.#bank?.remove(s);
    }
    this.#kids = [];
    this.#slots = [];
    this.#ids.clear();
    this.#built = [];
    this.#nextId = ID_BASE;
  }

  #id(rowId: string, index: number): number {
    const id = this.#nextId++;
    this.#ids.set(id, { rowId, index });
    return id;
  }

  #make(kind: number, id: number, rect: Rect, style: number): Control {
    const c = this.createControl(kind as never, id, rect, style);
    this.#kids.push(c);
    return c;
  }

  #label(text: string, x: number, y: number, w: number, style = LABEL_STYLE): Static {
    const s = this.#make(
      WTYPE_STATIC,
      this.#nextId++,
      { l: x, t: y, r: x + w, b: y + 18 },
      style,
    ) as Static;
    s.setTitle(text);
    return s;
  }

  #rebuild(rows: readonly OptionRowView[]): void {
    this.#clear();
    const { items, height } = layoutAdvanced(rows);
    this.#contentHeight = height;
    const view = this.#viewHeight(); // ours: minus the top inset
    const maxOffset = Math.max(0, height - view);
    this.#offset = Math.min(this.#offset, Math.ceil(maxOffset / ROW_PITCH) * ROW_PITCH);
    const bar = this.#bar;
    if (bar) {
      const lines = Math.ceil(height / ROW_PITCH);
      const page = Math.floor(view / ROW_PITCH);
      bar.setVisible(maxOffset > 0);
      bar.setScrollRange(0, Math.max(0, lines));
      bar.setScrollPage(page);
      if (bar.getScrollPos() * ROW_PITCH !== this.#offset)
        bar.setScrollPos(this.#offset / ROW_PITCH);
    }
    for (const it of items) {
      const rel = it.y - this.#offset;
      if (rel < 0 || rel + it.height > view) continue; // not built outside the view
      const top = rel + this.#inset; // ours: below the header
      if (it.kind === 'title') {
        this.#label(
          it.title ?? '',
          it.x,
          top,
          rectWidth(this.getClientRect(false)) - MARGIN * 2,
          TITLE_STYLE,
        );
      } else if (it.row) {
        this.#buildRow(it.row, it.x, top);
      }
    }
    this.#syncValues(rows);
  }

  #buildRow(row: OptionRowView, x: number, top: number): void {
    const buttons: Button[] = [];
    let combo: ComboBox | null = null;
    let slot: string | null = null;
    let point: Point = { x: x + 10, y: top + 9 };
    const choicePoints: Point[] = [];
    switch (row.kind) {
      case 'check': {
        const b = this.#make(
          WTYPE_BUTTON,
          this.#id(row.id, 0),
          { l: x, t: top + 2, r: x + CELL_W, b: top + 18 },
          WBS_CHECK,
        ) as Button;
        b.setTitle(row.label);
        if (row.tooltip) b.setToolTip(row.tooltip);
        buttons.push(b);
        point = { x: x + 8, y: top + 10 };
        break;
      }
      case 'button': {
        const b = this.#make(
          WTYPE_BUTTON,
          this.#id(row.id, 0),
          { l: x, t: top, r: x + 150, b: top + 20 },
          0,
        ) as Button;
        b.setTitle(row.label);
        buttons.push(b);
        point = { x: x + 75, y: top + 10 };
        break;
      }
      case 'choice': {
        const label = this.#label(row.label, MARGIN, top + 2, LABEL_W);
        if (row.tooltip) label.setToolTip(row.tooltip); // ours: choices and sliders show their tooltip too
        const width = rectWidth(this.getClientRect(false)) - CONTROL_X - MARGIN - 15;
        if (row.style === 'combo' || row.choices.length > 4) {
          const c = this.#make(
            WTYPE_COMBOBOX,
            this.#id(row.id, -1),
            { l: CONTROL_X, t: top, r: CONTROL_X + Math.min(width, 150), b: top + 20 },
            0,
          ) as ComboBox;
          for (const ch of row.choices) c.addString(ch.label);
          combo = c;
          point = { x: CONTROL_X + 40, y: top + 10 };
        } else {
          const n = Math.max(1, row.choices.length);
          // one pitch for every radio set so that the columns line up (82 px fits "Medium" and the radio)
          const w = Math.min(Math.floor(width / n), 82);
          row.choices.forEach((ch, i) => {
            const b = this.#make(
              WTYPE_BUTTON,
              this.#id(row.id, i),
              { l: CONTROL_X + i * w, t: top + 2, r: CONTROL_X + i * w + w, b: top + 18 },
              WBS_RADIO,
            ) as Button;
            b.setTitle(ch.label);
            if (i === 0) b.setGroup(true);
            buttons.push(b);
            choicePoints.push({ x: CONTROL_X + i * w + 8, y: top + 10 });
          });
          point = choicePoints[0] ?? point;
        }
        break;
      }
      case 'slider': {
        const label = this.#label(row.label, MARGIN, top + 2, LABEL_W);
        if (row.tooltip) label.setToolTip(row.tooltip); // ours: as for choices
        slot = `adv.${row.id}`;
        const rect: Rect = { l: CONTROL_X, t: top + 3, r: CONTROL_X + SLIDER_W, b: top + 19 };
        this.addCustomCanvas(slot, rect, true);
        this.#slots.push(slot);
        this.#bank?.upsert(slot, rect, row);
        point = { x: CONTROL_X + 8, y: top + 11 };
        break;
      }
      case 'text': {
        const lines = wrapText(String(row.value), TEXT_CHARS);
        lines.forEach((line, i) => {
          this.#make(
            WTYPE_STATIC,
            this.#nextId++,
            {
              l: MARGIN,
              t: top + i * TEXT_LINE,
              r: MARGIN + 470,
              b: top + i * TEXT_LINE + TEXT_LINE,
            },
            LABEL_STYLE,
          ).setTitle(line);
        });
        break;
      }
    }
    this.#built.push({ row, buttons, combo, slot, point, choicePoints });
  }

  /** The values, the enabled and visible states of the built rows (no rebuild). */
  #syncValues(rows: readonly OptionRowView[]): void {
    const byId = new Map(rows.map((r) => [r.id, r]));
    this.#built = this.#built.map((b) => {
      const row = byId.get(b.row.id) ?? b.row;
      switch (row.kind) {
        case 'check':
          b.buttons[0]?.setCheck(row.value === true);
          b.buttons[0]?.enableWindow(row.enabled);
          break;
        case 'button':
          b.buttons[0]?.enableWindow(row.enabled);
          break;
        case 'choice':
          if (b.combo) {
            const sel = typeof row.value === 'number' ? row.value : -1;
            if (b.combo.getCurSel() !== sel) b.combo.setCurSel(sel);
            b.combo.enableWindow(row.enabled);
          } else {
            b.buttons.forEach((btn, i) => {
              btn.setCheck(row.value === i);
              btn.enableWindow(row.enabled && (row.choices[i]?.enabled ?? true));
            });
          }
          break;
        case 'slider':
          if (b.slot) this.#bank?.upsert(b.slot, this.#slotRect(b.slot), row);
          break;
        case 'text':
          break;
      }
      return { ...b, row };
    });
  }

  #slotRect(slot: string): Rect {
    // the slider keeps its rect; `upsert` of a known slot only updates the step
    const s = this.#bank?.all().find((x) => x.slot === slot);
    return s
      ? { l: s.left, t: s.top, r: s.left + s.width, b: s.top + s.height }
      : { l: 0, t: 0, r: SLIDER_W, b: 16 };
  }

  // ---- scrolling ---------------------------------------------------------------------------------------------------------------

  #scrollTo(offset: number): void {
    const view = this.#viewHeight(); // ours
    const max = Math.max(0, this.#contentHeight - view);
    const next = Math.min(Math.ceil(max / ROW_PITCH) * ROW_PITCH, Math.max(0, offset));
    if (next === this.#offset) return;
    this.#offset = next;
    this.#signature = '';
    this.#refresh();
  }

  override onMouseWheel(notches: number): void {
    // the wheel goes to the page under the pointer: three rows per notch, up is negative
    const bar = this.#bar;
    if (!bar?.isVisible()) return;
    const view = this.#viewHeight(); // ours
    const last = Math.max(0, Math.ceil((this.#contentHeight - view) / ROW_PITCH));
    bar.setScrollPos(Math.min(last, Math.max(0, bar.getScrollPos() - notches * 3)));
  }

  // ---- events ------------------------------------------------------------------------------------------------------------------

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    const hit = this.#ids.get(id);
    if (!hit) return false;
    const built = this.#built.find((b) => b.row.id === hit.rowId);
    if (!built) return false;
    const ports = this.#ports();
    if (msg === Wnm.SELCHANGE && built.combo) {
      const sel = built.combo.getCurSel();
      if (sel >= 0) ports.set(hit.rowId, sel);
      return true;
    }
    if (msg !== Wnm.CLICKED) return false;
    switch (built.row.kind) {
      case 'check':
        ports.set(hit.rowId, (src as Button | null)?.getCheck() === 1);
        return true;
      case 'choice':
        ports.set(hit.rowId, hit.index);
        return true;
      case 'button':
        ports.set(hit.rowId, true);
        return true;
      case 'slider':
      case 'text':
        return false;
    }
  }

  override onLButtonDown(pt: Point): void {
    this.#bank?.press(pt);
  }
  override onMouseMove(pt: Point): void {
    this.#bank?.move(pt);
  }
  override onLButtonUp(): void {
    if (this.#bank?.release()) this.#refresh();
  }
  override onPointerRelease(): void {
    if (this.#bank?.release()) this.#refresh();
  }
  override onDraw(id: WidcKey, g: CanvasRenderingContext2D): void {
    this.#bank?.draw(String(id), g);
  }
}
