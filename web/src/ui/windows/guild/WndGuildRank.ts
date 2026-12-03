// The guild ranking windows before v7 (v5 `wndrankguild.cpp`, `wndrankwar.cpp`, `wndrankinfo.cpp`; opened at a banker): `APP_RANK_GUILD` (best guild, unity,
// penya), `APP_RANK_WAR` (won, lost, given up) and `APP_RANK_INFO` (average level, playing time), 384 x 368. A board is the 2006 page with its headers and ten
// rows, 25 px apart: the mark of the place, the place, the logo, the guild, its master and the value of the board (unity, penya and playing time show none).
// The wheel steps three rows.

import {
  APP_RANK_GUILD,
  APP_RANK_GUILDTABBEST,
  APP_RANK_GUILDTABPENYA,
  APP_RANK_GUILDTABUNITED,
  APP_RANK_INFO,
  APP_RANK_INFOTABLEVEL,
  APP_RANK_INFOTABPLAYTIME,
  APP_RANK_WAR,
  APP_RANK_WARTABGIVEUP,
  APP_RANK_WARTABLOSE,
  APP_RANK_WARTABWIN,
  WIDC_TABCTRL1,
} from '../../../gen/defs/resdata';
import {
  TID_GAME_TOOLTIP_RANKBEST,
  TID_GAME_TOOLTIP_RANKGIVEUP,
  TID_GAME_TOOLTIP_RANKLEVEL,
  TID_GAME_TOOLTIP_RANKLOSE,
  TID_GAME_TOOLTIP_RANKPENYA,
  TID_GAME_TOOLTIP_RANKPLAYTIME,
  TID_GAME_TOOLTIP_RANKUNITED,
  TID_GAME_TOOLTIP_RANKWIN,
} from '../../../gen/defs/text';
import { SpriteLayer, type SpriteEntry } from '../../controls/SpriteLayer';
import type { TabCtrl } from '../../controls/TabCtrl';
import { type TextItem, TextLayer } from '../../controls/TextLayer';
import type { UiAtlases } from '../../skin/atlas';
import { WndNeuz } from '../../wnd/WndNeuz';
import { CodePage } from '../char/CodePage';
import { MESSENGER_ICON_ATLAS, RANK_MARK_BASE } from './GuildAppPage';
import { guildLogoPath, guildLogoSize } from './logoPath';

const ID_SPRITES = 0x7f51;
const ID_TEXT = 0x7f52;
const SX = 8;
const SY = 32;
const PITCH = 25;
const VISIBLE = 10;
const WHEEL_ROWS = 3;
const BLACK = 0xff000000;

export interface GuildRankRowView {
  readonly logo: number;
  readonly guild: string;
  readonly master: string;
  readonly win: number;
  readonly lose: number;
  readonly surrender: number;
  readonly avgLevel: number;
}

/** The eight boards (`R1` .. `R8`), the best guild first. */
export type GuildRankBoards = readonly (readonly GuildRankRowView[])[];

type Value = 'score' | 'surrender' | 'level' | null;

interface TabSpec {
  readonly page: number;
  readonly tid: number;
  readonly board: number;
  readonly value: Value;
}

/** The tabs of each window. */
export const RANK_TABS: ReadonlyMap<number, readonly TabSpec[]> = new Map([
  [
    APP_RANK_GUILD,
    [
      { page: APP_RANK_GUILDTABBEST, tid: TID_GAME_TOOLTIP_RANKBEST, board: 0, value: 'score' },
      { page: APP_RANK_GUILDTABUNITED, tid: TID_GAME_TOOLTIP_RANKUNITED, board: 4, value: 'score' },
      { page: APP_RANK_GUILDTABPENYA, tid: TID_GAME_TOOLTIP_RANKPENYA, board: 5, value: null },
    ],
  ],
  [
    APP_RANK_WAR,
    [
      { page: APP_RANK_WARTABWIN, tid: TID_GAME_TOOLTIP_RANKWIN, board: 1, value: 'score' },
      { page: APP_RANK_WARTABLOSE, tid: TID_GAME_TOOLTIP_RANKLOSE, board: 2, value: 'score' },
      {
        page: APP_RANK_WARTABGIVEUP,
        tid: TID_GAME_TOOLTIP_RANKGIVEUP,
        board: 3,
        value: 'surrender',
      },
    ],
  ],
  [
    APP_RANK_INFO,
    [
      { page: APP_RANK_INFOTABLEVEL, tid: TID_GAME_TOOLTIP_RANKLEVEL, board: 6, value: 'level' },
      {
        page: APP_RANK_INFOTABPLAYTIME,
        tid: TID_GAME_TOOLTIP_RANKPLAYTIME,
        board: 7,
        value: null,
      },
    ],
  ],
]);

/** The mark of a place: 1, 2-3, 4-7, 8-12, the rest. */
export function placeMark(place: number): number {
  const i = [2, 4, 8, 13].findIndex((n) => place < n);
  return RANK_MARK_BASE + (i < 0 ? 4 : i);
}

/** The value of a row: its x from `SX` and its text. */
function valueOf(row: GuildRankRowView, value: Value): readonly [number, string] | null {
  const five = (n: number): string => String(n).padStart(5);
  if (value === 'score') return [260, `${five(row.win)} / ${five(row.lose)}`];
  if (value === 'surrender') return [280, String(row.surrender)];
  if (value === 'level') return [280, String(row.avgLevel)];
  return null;
}

class RankPage extends CodePage {
  readonly #atlases: UiAtlases;
  readonly #value: Value;
  #sprites: SpriteLayer | null = null;
  #texts: TextLayer | null = null;
  #rows: readonly GuildRankRowView[] = [];
  #top = 0;

  constructor(atlases: UiAtlases, value: Value) {
    super();
    this.#atlases = atlases;
    this.#value = value;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    const all = this.getClientRect(false);
    this.#sprites = this.addControl(new SpriteLayer(), ID_SPRITES, all);
    this.#texts = this.addControl(new TextLayer(), ID_TEXT, all);
    this.#paint();
  }

  setRows(rows: readonly GuildRankRowView[]): void {
    this.#rows = rows;
    this.#top = 0;
    this.#paint();
  }

  override onMouseWheel(notches: number): void {
    const last = Math.max(0, this.#rows.length - VISIBLE);
    this.#top = Math.min(last, Math.max(0, this.#top - Math.sign(notches) * WHEEL_ROWS));
    this.#paint();
  }

  #paint(): void {
    const dto = this.#atlases.info(MESSENGER_ICON_ATLAS);
    const sprites: SpriteEntry[] = [];
    const texts: TextItem[] = [];
    this.#rows.slice(this.#top, this.#top + VISIBLE).forEach((row, i) => {
      const place = this.#top + i + 1;
      const y = SY + i * PITCH;
      const cut = dto?.sprites[placeMark(place)];
      if (dto && cut)
        sprites.push({
          key: `mark${String(place)}`,
          path: dto.texture,
          x: SX,
          y: y - 3,
          w: cut.w,
          h: cut.h,
          src: { x: cut.x, y: cut.y },
        });
      const logo = guildLogoPath(row.logo);
      if (logo !== null)
        sprites.push({
          key: `logo${String(place)}`,
          path: logo,
          x: SX + 45,
          y: y - 5,
          w: guildLogoSize(row.logo),
          h: guildLogoSize(row.logo),
        });
      const put = (x: number, text: string): void => {
        texts.push({ x: SX + x, y, text, color: BLACK });
      };
      put(20, String(place));
      put(80, row.guild);
      put(170, row.master);
      const v = valueOf(row, this.#value);
      if (v) put(v[0], v[1]);
    });
    this.#sprites?.setEntries(sprites);
    this.#texts?.setItems(texts);
  }
}

export interface GuildRankDeps {
  readonly atlases: UiAtlases;
  readonly getText: (tid: number) => string;
}

export class WndGuildRank extends WndNeuz {
  readonly appId: number;
  readonly #deps: GuildRankDeps;
  readonly #pages: { readonly board: number; readonly page: RankPage }[] = [];

  constructor(appId: number, deps: GuildRankDeps) {
    super();
    this.appId = appId;
    this.#deps = deps;
    this.putRegInfo = false;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    const tab = this.getDlgItem<TabCtrl>(WIDC_TABCTRL1);
    if (tab) {
      (RANK_TABS.get(this.appId) ?? []).forEach((t, i) => {
        const page = new RankPage(this.#deps.atlases, t.value);
        page.attach(tab, t.page);
        tab.insertItem(i, { text: this.#deps.getText(t.tid), page });
        this.#pages.push({ board: t.board, page });
      });
      tab.setCurSel(0);
    }
    this.moveParentCenter();
  }

  setBoards(boards: GuildRankBoards): void {
    for (const p of this.#pages) p.page.setRows(boards[p.board] ?? []);
  }
}
