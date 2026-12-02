// `WndWanted` (`CWndWanted`, v5 src:_Interface/WndField.cpp:9022-9230): `APP_WANTED` (608 x 432), the bounty board. The layout's four
// statics are the column captions (Name, Penya, Date, Message); the rows are drawn by hand: 20 per page, 18 px apart from y = 35, the
// rank at x = 4, the name at 33, the bounty at 190 (thousands separated), the end date at 268 and the message at 350, in black; the
// selected row gets a dark fill (`D3DCOLOR_ARGB(64, 0, 0, 0)`). A double click on the selected row opens the position query. The title
// carries the time the list was made (`TID_PK_DATA_SHOWTIME`). Here the rows are the shared hand-drawn row list (`HouseList`).

import { APP_WANTED } from '../../../gen/defs/resdata';
import { rectHeight, rectWidth } from '../../layout/geometry';
import { WndNeuz } from '../../wnd/WndNeuz';
import { HouseList, type HouseRow } from '../housing/HouseList';
import type { WantedListRequest, WantedRow } from './ports';

/** `MAX_WANTED_PER_PAGE`. */
export const WANTED_PER_PAGE = 20;
const ROW_PITCH = 18;
const FIRST_ROW_Y = 35;
const LEFT = 8;
const BLACK = 0xff000000;
const LIST_ID = 0x7e10;

/** `GetNumberFormatEx`: thousands separated by commas. */
export function groupThousands(n: number): string {
  return Math.trunc(n).toLocaleString('en-US');
}

/** The board's rows as the row list draws them (a pure function, for the tests). */
export function wantedRows(rows: readonly WantedRow[]): HouseRow[] {
  return rows.map((r, i) => ({
    key: i,
    color: BLACK,
    cells: [
      { x: 4, y: 0, text: String(i + 1).padStart(3, ' ') },
      { x: 33, y: 0, text: r.name },
      { x: 190, y: 0, text: groupThousands(r.gold) },
      { x: 268, y: 0, text: r.date },
      { x: 350, y: 0, text: r.msg },
    ],
  }));
}

export class WndWanted extends WndNeuz {
  readonly appId = APP_WANTED;
  readonly #request: WantedListRequest;
  #list: HouseList | null = null;

  constructor(request: WantedListRequest) {
    super();
    this.#request = request;
    this.putRegInfo = false;
  }

  get list(): HouseList | null {
    return this.#list;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.setTitle(this.getTitle() + this.#request.titleSuffix);
    const c = this.getClientRect(false);
    this.#list = this.addControl(
      new HouseList(
        {
          pitch: ROW_PITCH,
          top: FIRST_ROW_Y,
          page: WANTED_PER_PAGE,
          selectFill: { color: 'rgba(0, 0, 0, 0.25)', yOffset: -4, height: 20, left: 0, right: 0 },
        },
        {
          activate: (_row, index) => {
            const row = this.#request.rows[index];
            if (row) this.#request.locate(row);
          },
        },
      ),
      LIST_ID,
      { l: LEFT, t: 0, r: LEFT + rectWidth(c) - LEFT - 4, b: rectHeight(c) - 4 },
    );
    this.#list.setRows(wantedRows(this.#request.rows));
    this.moveParentCenter();
  }

  override onDestroy(): void {
    this.#request.closed?.();
    super.onDestroy();
  }
}
