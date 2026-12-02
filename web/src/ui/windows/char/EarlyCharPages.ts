// The three panes of the character window before v7 (`APP_CHARACTER`, 192 x 192: Base, Detail, PvP): `CWndCharacterBase`,
// `CWndCharacterDetail` (V15 `src:_Interface/WndField.cpp:4527-5150`, the classes v9 replaced) and the `__VER < 8` branch of `CWndPvpBase`
// (`WndPvp.cpp`). The pictures are V15's (lines only, the code prints the labels); the January 2006 files have the labels of an older text
// revision painted in. Each `+` asks and then adds one point (the 2006 window has no pending allocation).

import { TID_DIAG_0082, TID_GAME_CHARSTATUS_APPLY_Q } from '../../../gen/defs/text';
import {
  TID_APP_CHARACTER_JOB,
  TID_GAME_CHARACTER_01,
  TID_GAME_CHARACTER_02,
  TID_GAME_CHARACTER_04,
  TID_GAME_CHARACTER_05,
  TID_GAME_CHARACTER_08,
  TID_GAME_CHARACTER_09,
  TID_GAME_CHARACTER_10,
  TID_GAME_CHARACTER_11,
  TID_GAME_CHARACTER_12,
  TID_GAME_CHARACTER_13,
  TID_GAME_CHARACTER_14,
  TID_GAME_CHARACTER_15,
  TID_GAME_CHAR_SERVER,
  TID_TOOLTIP_DEFENCE,
  TID_TOOLTIP_DEX,
  TID_TOOLTIP_INT,
  TID_TOOLTIP_STA,
  TID_TOOLTIP_STR,
} from '../../../gen/defs/text';
import type { Button } from '../../controls/Button';
import { TextLayer, type TextItem } from '../../controls/TextLayer';
import { type Point, rectOffset } from '../../layout/geometry';
import { WTYPE_BUTTON, Wnm } from '../../layout/styles';
import type { Shortcut } from '../../dnd/shortcut';
import type { WndBase } from '../../wnd/WndBase';
import type { CharInfoDeps } from './CharInfoPage';
import {
  blinkOn,
  charInfoTip,
  COLOR_LABEL,
  COLOR_RED,
  COLOR_VALUE,
  NO_PENDING,
  statColor,
} from './charInfoLayout';
import { CodePage } from './CodePage';
import type { CharacterView } from './ports';

const ID_TEXTS = 0x7b11;
/** `m_wndStr` .. `m_wndInt`. */
const ID_PLUS = [100, 101, 102, 103] as const;
const STATS = ['str', 'sta', 'dex', 'int'] as const;
/** The stat rows: 15 px apart from here, the buttons 14 px apart. */
const STAT_Y = 52;
/** `charInfoTip` knows the rows of the V15 page, which sit this much lower. */
const TIP_SHIFT = 121;

type Put = (x: number, y: number, text: string, color?: number) => void;

abstract class EarlyCharPage extends CodePage {
  protected readonly deps: CharInfoDeps;
  readonly #texture: string;
  #texts: TextLayer | null = null;

  constructor(deps: CharInfoDeps, texture: string) {
    super();
    this.deps = deps;
    this.#texture = texture;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.texture = this.#texture;
    this.tile = false;
    this.#texts = this.addControl(new TextLayer(), ID_TEXTS, this.getClientRect(false));
    this.requestBake();
  }

  /** A hidden page bakes no picture: the tab that shows it asks again. */
  override setVisible(visible: boolean): void {
    super.setVisible(visible);
    if (visible) this.requestBake();
  }

  override process(now: number): void {
    const items: TextItem[] = [];
    const put: Put = (x, y, text, color = COLOR_VALUE) => {
      items.push({ x, y, text, color });
    };
    this.draw(put, this.deps.view.get(), now);
    this.#texts?.setItems(items);
    super.process(now);
  }

  protected abstract draw(put: Put, view: CharacterView, now: number): void;
}

/** `CWndCharacterBase` (`WndCharacter1.tga`). */
export class EarlyBasePage extends EarlyCharPage {
  constructor(deps: CharInfoDeps) {
    super(deps, 'WndCharacter1.tga');
  }

  protected override draw(put: Put, view: CharacterView): void {
    const t = this.deps.getText;
    [view.name, view.job, String(view.level), view.server].forEach((s, i) => {
      put(50, 10 + i * 15, s);
    });
    put(96, 96, String(view.flightLevel));
    put(90, 111, `${(view.flightPercentX100 / 100).toFixed(2).padStart(5, ' ')}%`);
    const labels = [
      TID_GAME_CHARACTER_01,
      TID_APP_CHARACTER_JOB,
      TID_GAME_CHARACTER_02,
      TID_GAME_CHAR_SERVER,
    ];
    labels.forEach((tid, i) => {
      put(7, 10 + i * 15, t(tid), COLOR_LABEL);
    });
    put(7, 96, t(TID_GAME_CHARACTER_04), COLOR_LABEL);
    put(7, 111, t(TID_GAME_CHARACTER_05), COLOR_LABEL);
  }
}

/** `CWndCharacterDetail` (`WndCharacter2.tga`). */
export class EarlyDetailPage extends EarlyCharPage {
  readonly #plus: Button[] = [];
  #lastTip = '';

  constructor(deps: CharInfoDeps) {
    super(deps, 'WndCharacter2.tga');
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    ID_PLUS.forEach((id, i) => {
      const y = STAT_Y + i * 14;
      const b = this.createControl<Button>(WTYPE_BUTTON, id, { l: 100, t: y, r: 165, b: y + 16 });
      b.setTexture('ButtCharPlus.bmp');
      this.#plus.push(b);
    });
  }

  protected override draw(put: Put, view: CharacterView, now: number): void {
    const t = this.deps.getText;
    const d = view.derived;
    put(50, 10, String(d.atk));
    put(50, 25, String(d.def));
    put(130, 10, `${String(d.critical)}%`);
    put(130, 25, `${String(d.attackSpeed)}%`);
    put(7, 10, t(TID_GAME_CHARACTER_13), COLOR_LABEL);
    put(75, 10, t(TID_GAME_CHARACTER_14), COLOR_LABEL);
    put(7, 25, t(TID_TOOLTIP_DEFENCE), COLOR_LABEL);
    put(75, 25, t(TID_GAME_CHARACTER_15), COLOR_LABEL);
    const tids = [TID_TOOLTIP_STR, TID_TOOLTIP_STA, TID_TOOLTIP_DEX, TID_TOOLTIP_INT];
    STATS.forEach((key, i) => {
      const y = STAT_Y + i * 15;
      put(65, y, String(view[key].total), statColor(view[key]));
      put(135, y, '1');
      put(7, y, t(tids[i] ?? 0), COLOR_LABEL);
      this.#plus[i]?.enableWindow(view.remainGp > 0);
    });
    const warn = view.remainGp !== 0 && blinkOn(now);
    put(105, STAT_Y + 60, String(view.remainGp), warn ? COLOR_RED : COLOR_VALUE);
    // the stills have the short label; V15's text is "Stat Points"
    put(7, STAT_Y + 60, 'GP', COLOR_LABEL);
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    const key = STATS[ID_PLUS.findIndex((p) => p === id)];
    if (msg !== Wnm.CLICKED || !key) return super.onChildNotify(msg, id, src);
    const view = this.deps.view.get();
    if (view.remainGp <= 0) return true;
    const t = this.deps.getText;
    this.deps.openStateConfirm({
      text: [t(TID_GAME_CHARSTATUS_APPLY_Q), ...(view.baseJob ? [t(TID_DIAG_0082)] : [])].join(
        '\n',
      ),
      yes: () => {
        this.deps.actions.modifyStatus({ ...NO_PENDING, [key]: 1 });
      },
      no: () => undefined,
    });
    return true;
  }

  override onMouseMove(pt: Point): void {
    if (this.env.wm.isDraggingShortcut()) return;
    const tip = charInfoTip(
      { x: pt.x, y: pt.y + TIP_SHIFT },
      this.deps.view.get(),
      NO_PENDING,
      this.deps.getText,
    );
    // only the rows of the stats: the other areas of the V15 page belong to its edits
    if (!tip || tip.rect.l !== 10) {
      this.#lastTip = '';
      return;
    }
    const key = String(tip.rect.t);
    if (this.#lastTip === key) return;
    this.#lastTip = key;
    const s = this.getScreenClientRect();
    this.deps.tooltip.put(this, tip.runs, rectOffset(tip.rect, s.l, s.t - TIP_SHIFT), 3);
  }

  override onMouseLeave(): void {
    this.#lastTip = '';
  }
}

/** `CWndPvpBase` before v8 (`WndPVP.tga`): the fame title, the fame, the kills, the karma grade and the karma. */
export class EarlyPvpPage extends EarlyCharPage {
  constructor(deps: CharInfoDeps) {
    super(deps, 'WndPVP.tga');
  }

  protected override draw(put: Put, view: CharacterView): void {
    const rows: readonly [number, string][] = [
      [TID_GAME_CHARACTER_08, view.fameName === '' ? '-' : view.fameName],
      [TID_GAME_CHARACTER_09, String(view.fame)],
      [TID_GAME_CHARACTER_10, String(view.pkValue)],
      [TID_GAME_CHARACTER_11, view.karmaName === '' ? '-' : view.karmaName],
      [TID_GAME_CHARACTER_12, String(view.karmaPoints)],
    ];
    rows.forEach(([tid, value], i) => {
      put(90, i === 0 ? 15 : 14 + i * 19, value);
      put(7, 13 + i * 19, this.deps.getText(tid), COLOR_LABEL);
    });
  }
}
