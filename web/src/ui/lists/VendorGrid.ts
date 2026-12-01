// `VendorGrid` (`CWndVendorCtrl`, WndVendorCtrl.cpp; `__S8_VENDOR_REVISION` layout; WP-UI-23): the item list of a personal
// shop. 20 slots (`MAX_VENDOR_REVISION`) in two columns: the left icon at x = 15, the right one at x = 235, rows 36 px
// apart from y = 8, each slot a 180 x 32 hit rect whose first 32 px are the icon. Beside the icon the grid prints the item
// name (`+n` for an upgraded item, cut to 108 px with an ellipsis) at (icon + 50, +3) and the price with thousands
// separators at (icon + 50, +17) in a colour that grows with the amount. The cells carry everything the window knows (the
// vendor owner decides prices and names); the grid decides nothing:
//   * a press selects (cyan rectangle) and arms a drag of the item (the owner's own grid only: `delegate.shortcutOf`);
//   * a double click on somebody else's shop opens the purchase box (`delegate.dblClick`), a right click on the own shop
//     unregisters the item (`delegate.rightClick`);
//   * a drop on an EMPTY slot registers the item there (`delegate.drop(sc, slot)`; the shell asks for the price).
// Before v8 (`early`): 30 icons in six columns (`EARLY_VENDOR_LAYOUT`), no text beside them.
// Deviations: the 1.15 enlargement of the hovered icon is the 36 px of every `IconCell`; the stack count uses the shared
// cell count (the original prints it in blue at a hand-tuned offset).

import type { Point, Rect } from '../layout/geometry';
import type { IconCellData } from '../icons/IconCell';
import { FONT, textWidth } from '../text/fonts';
import { viewOf } from '../controls/bind';
import { ellipsize, type SlotLayout } from './geometry';
import { SlotGrid, type SlotGridDelegate } from './SlotGrid';
import { VendorGridView } from './VendorGridView';

/** `MAX_VENDOR_REVISION` and the geometry of the original (`OnDraw`, `HitTest`, `OnDropIcon`). */
export const VENDOR_SLOTS = 20;
export const VENDOR_NAME_EXTENT = 108;

export const VENDOR_LAYOUT: SlotLayout = {
  count: VENDOR_SLOTS,
  columns: 2,
  rowPitch: 36,
  origin: (slot): Point => ({ x: slot % 2 === 0 ? 15 : 235, y: Math.floor(slot / 2) * 36 + 8 }),
  hit: (slot): Rect => {
    const x = slot % 2 === 0 ? 15 : 235;
    const y = Math.floor(slot / 2) * 36 + 8;
    return { l: x, t: y, r: x + 180, b: y + 32 };
  },
};

/**
 * Before v8 (`__S8_VENDOR_REVISION` off, the v6 profile): `MAX_VENDITEM` (30) icons, six to a row on a 32 px pitch, the icon
 * at (x * 32 + 6, y * 32 + 10), the hit rect (x * 32 + 7, y * 32 + 11) - (x * 32 + 37, y * 32 + 41); no name or price
 * beside the icon (the price is in the tooltip).
 */
export const EARLY_VENDOR_SLOTS = 30;
export const EARLY_VENDOR_COLUMNS = 6;

export const EARLY_VENDOR_LAYOUT: SlotLayout = {
  count: EARLY_VENDOR_SLOTS,
  columns: EARLY_VENDOR_COLUMNS,
  rowPitch: 32,
  origin: (slot): Point => ({
    x: (slot % EARLY_VENDOR_COLUMNS) * 32 + 6,
    y: Math.floor(slot / EARLY_VENDOR_COLUMNS) * 32 + 10,
  }),
  hit: (slot): Rect => {
    const x = (slot % EARLY_VENDOR_COLUMNS) * 32 + 7;
    const y = Math.floor(slot / EARLY_VENDOR_COLUMNS) * 32 + 11;
    return { l: x, t: y, r: x + 30, b: y + 30 };
  },
};

/** One registered item of the shop. */
export interface VendorCell extends IconCellData {
  readonly name: string;
  /** `GetAbilityOption()`: shown as `name +n` when not 0. */
  readonly option?: number;
  /** The price of one piece (`m_nCost`). */
  readonly price: number;
}

/** The text of the name line: `Name +3`, cut to 108 px (`OnDrawItemInfo`). */
export function vendorNameText(cell: VendorCell): string {
  const full =
    cell.option !== undefined && cell.option !== 0
      ? `${cell.name} +${String(cell.option)}`
      : cell.name;
  return ellipsize(full, VENDOR_NAME_EXTENT, (s) => textWidth(FONT.text, s));
}

export class VendorGrid extends SlotGrid<VendorCell> {
  /** `frame = false` is the vendor window (`WBS_NODRAWFRAME`: the grid sits on the window's own picture, `PaintFrame` does not run). */
  /** `early`: the icon grid of the versions before v8 ([`EARLY_VENDOR_LAYOUT`]), drawn by the plain slot grid. */
  constructor(delegate: SlotGridDelegate = {}, newFontColor = true, frame = true, early = false) {
    super(
      {
        layout: early ? EARLY_VENDOR_LAYOUT : VENDOR_LAYOUT,
        frame,
        scrolls: false,
        selectColor: '#00ffff',
        selectRect: early ? [1, 1, 30, 30] : [0, 0, 32, 32],
        dropOnEmptyOnly: true,
        newFontColor,
      },
      delegate,
    );
    if (!early) this.view = viewOf<SlotGrid>(VendorGridView);
  }
}
