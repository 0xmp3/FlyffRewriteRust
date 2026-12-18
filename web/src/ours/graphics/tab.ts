// Ours, not upstream's: the "Upgrades" tab of the options window (the user, 2026-12-14: our rows were "cramped together on a single
// page"; 2026-12-15: reorganised, notes/options-reorg.md). It is upstream's own code-built page class (`OptionsAdvancedPage`: title rows,
// two columns, sliders, scrolling) shown with only our rows, and upstream's Advanced page gets every row but ours.
//
// The page has a header of its own (`UpgradesPage`): one radio per category (`CATEGORIES` in options.ts) and the All upgrades on / off
// buttons; below it the page shows only the selected category's sections. The header controls are children of the page itself (a
// nested page would not get its controls' skins baked: `TabCtrl.skinOps` walks only the page's own controls); upstream's page keeps
// room for them through its `top` inset (an `ours:` hook).
//
// Hooks in `ui/windows/options/WndTotalOption.ts` (each marked ours:): the Advanced page is built with `withoutOurRows(ports)`, and
// `addUpgradesTab(tab, ports)` adds our page after his three tabs.

import type { Button } from '../../ui/controls/Button';
import type { TabCtrl } from '../../ui/controls/TabCtrl';
import { rectWidth } from '../../ui/layout/geometry';
import { WBS_RADIO, WTYPE_BUTTON, Wnm } from '../../ui/layout/styles';
import type { Shortcut } from '../../ui/dnd/shortcut';
import type { WndBase } from '../../ui/wnd/WndBase';
import { OptionsAdvancedPage, ROW_PITCH } from '../../ui/windows/options/OptionsAdvancedPage';
import type { OptionRowView, OptionsPorts } from '../../ui/windows/options/ports';
import { safeStorage } from '../../platform/storage';
import { OURS_GROUP_PREFIX } from './ids';
import { CATEGORIES, GROUP_ID } from './options';

/** The page's id as a child of the tab control (upstream's Advanced page is 0x7d00). */
export const UPGRADES_PAGE_ID = 0x7c00;
export const UPGRADES_TAB_TEXT = 'Upgrades';

/** Ids of the header controls (upstream's page uses 0x7d01 and 0x7e00 up). */
const ID_CATEGORY = 0x7a00;
const ID_ALL_ON = 0x7a40;
const ID_ALL_OFF = 0x7a41;
/** The header: a line of category radios, a line of the two buttons, a little air. */
const HEADER_H = ROW_PITCH * 2 + 8;
const STORAGE_KEY = 'ours.graphics.upgradesCategory';

const ours = (r: OptionRowView): boolean => r.group.startsWith(OURS_GROUP_PREFIX);

function filtered(
  ports: () => OptionsPorts,
  keep: (r: OptionRowView) => boolean,
  extraListeners?: Set<() => void>,
): () => OptionsPorts {
  return () => {
    const p = ports();
    return new Proxy(p, {
      get(target, key, receiver) {
        if (key === 'rows') return () => target.rows().filter(keep);
        if (key === 'subscribe' && extraListeners) {
          // the page also refreshes when the category changes
          return (fn: () => void) => {
            const off = target.subscribe(fn);
            extraListeners.add(fn);
            return () => {
              off();
              extraListeners.delete(fn);
            };
          };
        }
        const v: unknown = Reflect.get(target, key, receiver);
        return typeof v === 'function' ? (v as (...a: unknown[]) => unknown).bind(target) : v;
      },
    });
  };
}

/** Upstream's Advanced page without our rows. */
export function withoutOurRows(ports: () => OptionsPorts): () => OptionsPorts {
  return filtered(ports, (r) => !ours(r));
}

// ---- the selected category (one per client, remembered in this browser) ------------------------------------------------------

function loadCategory(): string {
  const v = safeStorage.local.get(STORAGE_KEY); // null when storage is blocked: the first category
  if (v && CATEGORIES.some((c) => c.id === v)) return v;
  return CATEGORIES[0]?.id ?? '';
}

let category = loadCategory();
const categoryListeners = new Set<() => void>();

/** The category the Upgrades tab shows. */
export function upgradesCategory(): string {
  return category;
}

/** Selects the category the Upgrades tab shows (the radios, the probe); unknown ids are ignored. */
export function setUpgradesCategory(id: string): boolean {
  if (!CATEGORIES.some((c) => c.id === id)) return false;
  if (id !== category) {
    category = id;
    safeStorage.local.set(STORAGE_KEY, id); // in memory when storage is blocked
    for (const fn of [...categoryListeners]) fn();
  }
  return true;
}

/** Whether a row shows on the Upgrades tab now: the head's About line (only when the server turns upgrades off), else the
 * selected category's sections. The All on / off rows are the header's buttons. */
function onUpgrades(r: OptionRowView): boolean {
  if (!ours(r)) return false;
  if (r.group === GROUP_ID) return r.kind === 'text';
  return r.group.startsWith(`${GROUP_ID}.${category}.`);
}

// ---- the page ----------------------------------------------------------------------------------------------------------------

export class UpgradesPage extends OptionsAdvancedPage {
  readonly #all: () => OptionsPorts;
  #radios: Button[] = [];
  #buttons: Button[] = [];
  #offPorts: (() => void) | null = null;
  #offCategory: (() => void) | null = null;

  constructor(ports: () => OptionsPorts) {
    super(filtered(ports, onUpgrades, categoryListeners), { top: HEADER_H });
    this.#all = ports;
  }

  /** The category radios and the two buttons (tests, the probe). */
  get header(): { radios: readonly Button[]; buttons: readonly Button[] } {
    return { radios: this.#radios, buttons: this.#buttons };
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    // each radio as wide as its label (the 14 px box + ~7 px a letter), the room left spread as even gaps
    const width = rectWidth(this.getClientRect(false)) - 16;
    const widths = CATEGORIES.map((c) => 22 + c.label.length * 7);
    const gap = Math.max(
      4,
      Math.floor((width - widths.reduce((a, w) => a + w, 0)) / Math.max(1, CATEGORIES.length - 1)),
    );
    let x = 8;
    this.#radios = CATEGORIES.map((c, i) => {
      const w = widths[i] ?? 60;
      const b = this.createControl<Button>(
        WTYPE_BUTTON,
        ID_CATEGORY + i,
        { l: x, t: 2, r: x + w, b: 18 },
        WBS_RADIO,
      );
      x += w + gap;
      b.setTitle(c.label);
      b.setToolTip(c.tooltip);
      if (i === 0) b.setGroup(true);
      return b;
    });
    const mk = (id: number, x: number, text: string): Button => {
      const b = this.createControl<Button>(
        WTYPE_BUTTON,
        id,
        { l: x, t: ROW_PITCH + 2, r: x + 150, b: ROW_PITCH + 22 },
        0,
      );
      b.setTitle(text);
      return b;
    };
    this.#buttons = [
      mk(ID_ALL_ON, 8, rowLabel(this.#all(), 'ours.graphics.allOn', 'All upgrades on')),
      mk(ID_ALL_OFF, 166, rowLabel(this.#all(), 'ours.graphics.allOff', 'All upgrades off')),
    ];
    this.#syncHeader();
    this.#offPorts = this.#all().subscribe(() => {
      this.#syncHeader();
    });
    const onCat = (): void => {
      this.#syncHeader();
      // a new category starts at its top
      this.scrollBar?.setScrollPos(0);
    };
    categoryListeners.add(onCat);
    this.#offCategory = () => categoryListeners.delete(onCat);
  }

  override onDestroy(): void {
    this.#offPorts?.();
    this.#offCategory?.();
    super.onDestroy();
  }

  #syncHeader(): void {
    const rows = this.#all().rows();
    const allowed = rows.some((r) => r.id === 'ours.graphics.allOn' && r.visible);
    this.#radios.forEach((b, i) => {
      b.setCheck(CATEGORIES[i]?.id === category ? 1 : 0);
      b.enableWindow(allowed);
    });
    for (const b of this.#buttons) b.setVisible(allowed);
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if (msg === Wnm.CLICKED) {
      const i = id - ID_CATEGORY;
      const cat = CATEGORIES[i];
      if (i >= 0 && cat) {
        setUpgradesCategory(cat.id);
        return true;
      }
      if (id === ID_ALL_ON) {
        this.#all().set('ours.graphics.allOn', true);
        return true;
      }
      if (id === ID_ALL_OFF) {
        this.#all().set('ours.graphics.allOff', true);
        return true;
      }
    }
    return super.onChildNotify(msg, id, src);
  }
}

function rowLabel(ports: OptionsPorts, id: string, fallback: string): string {
  return ports.rows().find((r) => r.id === id)?.label ?? fallback;
}

let current: UpgradesPage | null = null;

/** The Upgrades page of the open options window, if any (the probe). */
export function upgradesPage(): UpgradesPage | null {
  return current && !current.destroyed ? current : null;
}

/** Builds our page and adds it as the last tab. */
export function addUpgradesTab(tab: TabCtrl, ports: () => OptionsPorts): OptionsAdvancedPage {
  const page = new UpgradesPage(ports);
  page.attach(tab, UPGRADES_PAGE_ID);
  tab.insertItem(tab.getItemCount(), { text: UPGRADES_TAB_TEXT, page });
  current = page;
  return page;
}
