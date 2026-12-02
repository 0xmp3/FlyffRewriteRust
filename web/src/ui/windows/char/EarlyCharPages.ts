// The three panes of the character window before v7 (`APP_CHARACTER`, 192 x 192: Base, Detail, PvP), as the v5 client draws them
// (`WndField.cpp:2169-2586`, `WndPvp.cpp` the branch without `__NPP_050308`, whose rows are the ones of the picture). The labels are painted in
// the January 2006 English pictures ("A.Rt.", "D.Rt.", "Ev", "Res", "R.CP Point", "Dual Repu."...): the project owner's choice. "Job Level" and
// "Travel Exp" stay empty: v5 has their values commented out or not at all. Each `+` asks and then adds one point.

import {
  TID_DIAG_0076,
  TID_DIAG_0077,
  TID_DIAG_0078,
  TID_DIAG_0079,
  TID_DIAG_0082,
} from '../../../gen/defs/text';
import type { Button } from '../../controls/Button';
import { TextLayer, type TextItem } from '../../controls/TextLayer';
import { type Point, rectOffset } from '../../layout/geometry';
import { WTYPE_BUTTON, Wnm } from '../../layout/styles';
import type { Shortcut } from '../../dnd/shortcut';
import type { WndBase } from '../../wnd/WndBase';
import type { CharInfoDeps } from './CharInfoPage';
import { charInfoTip, COLOR_VALUE, NO_PENDING, statColor } from './charInfoLayout';
import { CodePage } from './CodePage';
import type { CharacterView } from './ports';

const ID_TEXTS = 0x7b11;
/** `m_wndStr` .. `m_wndInt`. */
const ID_PLUS = [100, 101, 102, 103] as const;
const STATS = ['str', 'sta', 'dex', 'int'] as const;
/** The question of each stat (`CWndStateConfirm`): "Are you going to increase Strength?" ... */
const QUESTIONS = [TID_DIAG_0076, TID_DIAG_0077, TID_DIAG_0078, TID_DIAG_0079] as const;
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
    this.draw(put, this.deps.view.get());
    this.#texts?.setItems(items);
    super.process(now);
  }

  protected abstract draw(put: Put, view: CharacterView): void;
}

/** `CWndCharacterBase` (`WndCharacter1.tga`). */
export class EarlyBasePage extends EarlyCharPage {
  constructor(deps: CharInfoDeps) {
    super(deps, 'WndCharacter1.tga');
  }

  protected override draw(put: Put, view: CharacterView): void {
    [view.name, view.job, String(view.level)].forEach((s, i) => {
      put(65, 10 + i * 15, s);
    });
    put(96, 81, String(view.flightLevel));
    put(90, 96, `${(view.flightPercentX100 / 100).toFixed(2).padStart(5, ' ')}%`);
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

  protected override draw(put: Put, view: CharacterView): void {
    put(50, 10, String(view.derived.atk));
    put(50, 25, String(view.parry));
    put(125, 10, String(view.derived.def));
    put(125, 25, String(view.resistMagic));
    STATS.forEach((key, i) => {
      const y = STAT_Y + i * 15;
      put(65, y, String(view[key].total), statColor(view[key]));
      put(135, y, '1');
      this.#plus[i]?.enableWindow(view.remainGp > 0);
    });
    put(105, STAT_Y + 60, String(view.remainGp));
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    const stat = ID_PLUS.findIndex((p) => p === id);
    const question = QUESTIONS[stat];
    if (msg !== Wnm.CLICKED || question === undefined) return super.onChildNotify(msg, id, src);
    const view = this.deps.view.get();
    if (view.remainGp <= 0) return true;
    const t = this.deps.getText;
    this.deps.openStateConfirm({
      text: [t(question), ...(view.baseJob ? [t(TID_DIAG_0082)] : [])].join('\n'),
      yes: () => {
        this.deps.actions.incStatLevel(stat);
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
    if (tip?.rect.l !== 10) {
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

/** `CWndPvpBase` (`WndPVP.tga`): the fame title and the karma grade, then the fame, the karma and the kills. */
export class EarlyPvpPage extends EarlyCharPage {
  constructor(deps: CharInfoDeps) {
    super(deps, 'WndPVP.tga');
  }

  protected override draw(put: Put, view: CharacterView): void {
    put(95, 22, view.fameName === '' ? '-' : view.fameName);
    put(95, 37, view.karmaName === '' ? '-' : view.karmaName);
    [view.fame, view.karmaPoints, view.pkValue].forEach((n, i) => {
      put(95, 65 + i * 15, String(n));
    });
  }
}
