// `WndRepair` (`CWndRepairItem` and `CWndRepairItemCtrl`, v5 `_Interface/wndrepairitem.cpp`): `APP_REPAIR` (192 x 304), the smith's window before v7.
// 25 slots (5 x 5) over `WIDC_EDIT1`, the cost in `WIDC_STATIC3`, OK and Cancel. It opens beside the inventory.
//   * a bag item dropped on an empty slot goes in when the request takes it (it says why not) and is reserved;
//   * OK sends every item. FIX: the list and the cost start again after it (the original kept showing the repaired items);
//   * FIX: a right click gives an item back (the original had no way to).

import {
  APP_INVENTORY,
  APP_REPAIR,
  WIDC_CANCEL,
  WIDC_EDIT1,
  WIDC_OK,
  WIDC_STATIC3,
} from '../../../gen/defs/resdata';
import type { Static } from '../../controls/Static';
import { SC } from '../../dnd/shortcut';
import type { Point } from '../../layout/geometry';
import { Wnm } from '../../layout/styles';
import { TRADE_SLOTS, TradeGrid } from '../../lists/TradeGrid';
import { itemHover } from '../../tooltip/itemHover';
import type { TooltipService } from '../../tooltip/TooltipService';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import type { DialogItem } from '../dialogs/ports';
import type { Shortcut } from '../../dnd/shortcut';
import type { RepairRequest } from './ports';

class RepairGrid extends TradeGrid {
  onPull: ((slot: number) => void) | null = null;
  override onRButtonUp(pt?: Point): void {
    if (pt) this.onPull?.(this.slotAt(pt));
  }
}

export interface RepairDeps {
  readonly request: RepairRequest;
  readonly tooltip: TooltipService;
}

export class WndRepair extends WndNeuz {
  readonly appId = APP_REPAIR;
  readonly #deps: RepairDeps;
  readonly #items: (DialogItem | null)[] = Array.from({ length: TRADE_SLOTS }, () => null);
  #grid: RepairGrid | null = null;

  constructor(deps: RepairDeps) {
    super();
    this.#deps = deps;
    this.putRegInfo = false;
  }

  get items(): readonly (DialogItem | null)[] {
    return this.#items;
  }
  get costText(): string {
    return this.getDlgItem<Static>(WIDC_STATIC3)?.getTitle() ?? '';
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.getDlgItem(WIDC_EDIT1)?.enableWindow(false);
    const grid = new RepairGrid(
      {
        drop: (sc, slot) => this.#drop(sc, slot),
        hover: itemHover({
          tooltip: this.#deps.tooltip,
          owner: this,
          flag: APP_REPAIR,
          itemAt: (slot) => this.#items[slot] ?? null,
        }),
      },
      true,
      false,
    );
    grid.onPull = (slot) => {
      this.take(slot);
    };
    // `m_wndItemCtrl.Create( .., CRect( 6, 24, 174, 192 ), this, 11 )`, the icons at (6, 10) in it
    this.#grid = this.addControl(grid, 11, { l: 12, t: 34, r: 172, b: 194 });
    this.#refresh();
    const inv = this.env.wm.get(APP_INVENTORY);
    if (inv) {
      const r = inv.rectWindow;
      const root = this.env.wm.layoutRect;
      const w = this.rectWindow.r - this.rectWindow.l;
      const left = r.l > (root.r - root.l) / 2;
      this.move({ x: left ? r.l - w : r.r, y: r.t });
    } else this.moveParentCenter();
  }

  #drop(sc: Shortcut, slot: number): boolean {
    if (sc.kind !== SC.ITEM || (sc.from?.getFrameWnd()?.id ?? 0) !== APP_INVENTORY) return false;
    return this.place(slot, sc.id);
  }

  /** The bag item `objId` into `slot` (also the debug probe's entry). */
  place(slot: number, objId: number): boolean {
    const req = this.#deps.request;
    const free = slot >= 0 && slot < TRADE_SLOTS && this.#items[slot] === null;
    if (!free || this.#items.some((it) => it?.objId === objId)) return false;
    const item = req.accept(objId, this.#ids());
    if (!item) return false;
    req.reserve(objId, true);
    this.#items[slot] = item;
    this.#refresh();
    return true;
  }

  /** Gives the item of `slot` back. */
  take(slot: number): void {
    const item = this.#items[slot];
    if (!item) return;
    this.#deps.request.reserve(item.objId, false);
    this.#items[slot] = null;
    this.#refresh();
  }

  #ids(): number[] {
    return this.#items.flatMap((it) => (it ? [it.objId] : []));
  }

  #clear(): void {
    for (let i = 0; i < TRADE_SLOTS; i += 1) this.take(i);
  }

  ok(): void {
    if (this.#deps.request.send(this.#ids())) this.#clear();
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if (msg === Wnm.CLICKED && id === WIDC_OK) {
      this.ok();
      return true;
    }
    if (msg === Wnm.CLICKED && id === WIDC_CANCEL) {
      this.destroy();
      return true;
    }
    return super.onChildNotify(msg, id, src);
  }

  override onDestroy(): void {
    for (const it of this.#items) if (it) this.#deps.request.reserve(it.objId, false);
    this.#items.fill(null);
    super.onDestroy();
  }

  #refresh(): void {
    const ids = this.#ids();
    const cost = ids.length === 0 ? '' : String(this.#deps.request.cost(ids));
    this.getDlgItem<Static>(WIDC_STATIC3)?.setTitle(cost);
    this.#grid?.setCells(this.#items.map((it) => (it ? { icon: it.icon } : null)));
  }
}
