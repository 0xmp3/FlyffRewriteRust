// `WndMessengerEarly` (`CWndMessenger`, v5 `WndMessenger.cpp`): the messenger before v7, the 2006 `APP_MESSENGER` (160 x 288, at least 176 x 160;
// resizable), hotkey E, bottom right. On top the own hat with the state badge, the arrow of the state menu, the name and the state; the tabs Friend,
// Party and Guild; below them Add, Find (which says it does not work yet) and the notes.

import {
  APP_MESSENGER_EX,
  WIDC_ADD,
  WIDC_BUTTON1,
  WIDC_BUTTON2,
  WIDC_FIND,
  WIDC_TABCTRL1,
} from '../../../gen/defs/resdata';
import {
  TID_APP_COMMUNITY_FRIEND,
  TID_APP_COMPANY,
  TID_APP_PARTY,
  TID_DIAG_0027,
  TID_FRS_ABSENT,
  TID_FRS_EAT,
  TID_FRS_HARDPLAY,
  TID_FRS_MOVE,
  TID_FRS_OFFLINE,
  TID_FRS_ONLINE,
  TID_FRS_REST,
} from '../../../gen/defs/text';
import { SpriteLayer, type SpriteEntry } from '../../controls/SpriteLayer';
import type { TabCtrl } from '../../controls/TabCtrl';
import { TextLayer } from '../../controls/TextLayer';
import type { Shortcut } from '../../dnd/shortcut';
import { type FrameRects, type Rect, rectHeight, rectWidth } from '../../layout/geometry';
import { WBS_THICKFRAME, Wnm } from '../../layout/styles';
import { MessageBoxService } from '../../msgbox/MessageBoxService';
import type { UiAtlases } from '../../skin/atlas';
import { adjustMinRect } from '../../wm/dragMath';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import { MoverMenu } from '../npc/MoverMenu';
import { badgeSprite, earlyStateText, hatSprite, OFFLINE_TINT } from './earlyIcons';
import { EarlyMessengerPage } from './EarlyMessengerPage';
import { HEADER_TEXT_COLOR, MESSENGER_ICON_ATLAS } from './icons';
import {
  type EarlyMessengerPorts,
  type EarlyPartyRow,
  FRS,
  type MessengerPorts,
  type MessengerView,
} from './ports';

const MIN_W = 16 * 11;
const MIN_H = 16 * 10;
const ID_SPRITES = 0x7e61;
const ID_TEXTS = 0x7e62;
const ID_PAGE0 = 0x7e63;

/** The state menu in the order of v5 (`m_menuState`). */
const STATE_MENU = [
  [FRS.ONLINE, TID_FRS_ONLINE],
  [FRS.OFFLINE, TID_FRS_OFFLINE],
  [FRS.ABSENT, TID_FRS_ABSENT],
  [FRS.HARDPLAY, TID_FRS_HARDPLAY],
  [FRS.EAT, TID_FRS_EAT],
  [FRS.REST, TID_FRS_REST],
  [FRS.MOVE, TID_FRS_MOVE],
] as const;

export interface EarlyMessengerDeps {
  readonly ports: MessengerPorts;
  readonly early: EarlyMessengerPorts;
  readonly atlases: UiAtlases;
  readonly getText: (tid: number) => string;
}

export class WndMessengerEarly extends WndNeuz {
  readonly appId = APP_MESSENGER_EX;
  override readonly processEveryFrame = true;
  readonly #deps: EarlyMessengerDeps;
  #tab: TabCtrl | null = null;
  #pages: readonly EarlyMessengerPage[] = [];
  #sprites: SpriteLayer | null = null;
  #texts: TextLayer | null = null;
  #stateMenu: MoverMenu | null = null;
  #friendMenu: MoverMenu | null = null;
  #view: MessengerView | null = null;
  #party: readonly EarlyPartyRow[] | null = null;
  #restoreTab = 0;

  constructor(deps: EarlyMessengerDeps) {
    super();
    this.#deps = deps;
  }

  get tabIndex(): number {
    return this.#tab?.getCurSel() ?? this.#restoreTab;
  }
  get friendMenu(): MoverMenu | null {
    return this.#friendMenu;
  }

  override initialize(parent: WndBase, extraStyle = 0): boolean {
    return super.initialize(parent, WBS_THICKFRAME | extraStyle);
  }

  /** `SetWndRect`: `AdjustMinRect( &rectWnd, 16 * 11, 16 * 10 )`. */
  protected override computeRects(window: Rect): FrameRects {
    return super.computeRects(adjustMinRect(window, this.rectWindowValue, MIN_W, MIN_H));
  }
  override constrainResize(next: Rect, current: Rect): Rect {
    return adjustMinRect(next, current, MIN_W, MIN_H);
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    const { ports, early, getText } = this.#deps;
    const stateMenu = new MoverMenu();
    stateMenu.attach(this);
    stateMenu.onPick = (state) => {
      ports.actions.setState(state);
    };
    this.#stateMenu = stateMenu;
    const friendMenu = new MoverMenu();
    friendMenu.attach(this);
    this.#friendMenu = friendMenu;
    const tab = this.getDlgItem<TabCtrl>(WIDC_TABCTRL1);
    if (tab) {
      this.#tab = tab;
      this.#pages = (['friend', 'party', 'guild'] as const).map((kind, i) => {
        const page = new EarlyMessengerPage({
          kind,
          actions: ports.actions,
          getText,
          menu: kind === 'friend' ? friendMenu : null,
          activateParty: (id) => {
            early.activateParty(id);
          },
          focusParty: (id) => {
            early.focusParty(id);
          },
        });
        page.attach(tab, ID_PAGE0 + i);
        return page;
      });
      [TID_APP_COMMUNITY_FRIEND, TID_APP_PARTY, TID_APP_COMPANY].forEach((tid, i) => {
        tab.insertItem(i, { text: getText(tid), page: this.#pages[i] ?? null });
      });
      tab.setCurSel(this.#restoreTab);
    }
    const client = this.getClientRect(false);
    this.#sprites = this.addControl(new SpriteLayer(), ID_SPRITES, client);
    this.#texts = this.addControl(new TextLayer(), ID_TEXTS, client);
    this.#place();
    this.#refresh();
    const root = this.env.wm.layoutRect;
    this.move({
      x: root.r - rectWidth(this.rectWindow),
      y: root.b - rectHeight(this.rectWindow),
    });
    ports.actions.refreshFriends();
  }

  override onSize(type: number, cx: number, cy: number): void {
    super.onSize(type, cx, cy);
    this.#place();
  }

  /** `OnSize`: the tabs fill the window, the three buttons sit below them. */
  #place(): void {
    if (!this.#tab) return;
    const c = this.getClientRect(false);
    const bottom = c.b - 20;
    this.#tab.setWndRect({ l: 4, t: 32, r: c.r, b: bottom }, true);
    for (const page of this.#pages) page.fitList();
    this.#sprites?.setWndRect(c, true);
    this.#texts?.setWndRect(c, true);
    this.getDlgItem(WIDC_ADD)?.move({ x: 9, y: bottom + 2 });
    this.getDlgItem(WIDC_FIND)?.move({ x: 29, y: bottom + 2 });
    this.getDlgItem(WIDC_BUTTON2)?.move({ x: 49, y: bottom + 2 });
    // the bake of `super.onSize` had the old place of the tabs
    this.requestBake();
  }

  override process(now: number): void {
    this.#refresh();
    super.process(now);
  }

  #refresh(): void {
    const v = this.#deps.ports.view.get();
    if (v !== this.#view) {
      this.#view = v;
      this.#pages[0]?.setMembers(v.friends);
      this.#pages[2]?.setMembers(v.guild);
    }
    const party = this.#deps.early.party();
    if (party !== this.#party) {
      this.#party = party;
      this.#pages[1]?.setParty(party);
    }
    this.#paintHeader(v);
  }

  /** `OnDraw`: the own hat (tinted while offline), the badge of the state, the name (twice, fake bold) and the state. */
  #paintHeader(v: MessengerView): void {
    const me = this.#deps.early.self();
    const state = v.myState === FRS.AUTOABSENT ? FRS.ABSENT : v.myState;
    const dto = this.#deps.atlases.info(MESSENGER_ICON_ATLAS);
    const sprites: SpriteEntry[] = [];
    const put = (key: string, index: number | null, x: number, y: number, tint?: string): void => {
      const s = index === null ? undefined : dto?.sprites[index];
      if (!dto || !s) return;
      sprites.push({
        key,
        path: dto.texture,
        x,
        y,
        w: s.w,
        h: s.h,
        src: { x: s.x, y: s.y },
        ...(tint === undefined ? {} : { tint }),
      });
    };
    const offline = state === FRS.OFFLINE;
    put('hat', hatSprite(me.job, me.sex, true), 5, 0, offline ? OFFLINE_TINT : undefined);
    put('badge', badgeSprite(state, true), 23, 16);
    this.#sprites?.setEntries(sprites);
    const color = HEADER_TEXT_COLOR;
    this.#texts?.setItems([
      { x: 70, y: 2, text: v.myName, color },
      { x: 71, y: 2, text: v.myName, color },
      { x: 70, y: 18, text: earlyStateText(state, this.#deps.getText), color },
    ]);
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    const a = this.#deps.ports.actions;
    if (msg === Wnm.SELCHANGE && id === WIDC_TABCTRL1) {
      if (this.tabIndex === 0) a.refreshFriends();
      return true;
    }
    if (msg === Wnm.CLICKED) {
      switch (id) {
        case WIDC_ADD:
          a.openAddFriend();
          return true;
        case WIDC_FIND:
          new MessageBoxService(this.env.wm).open(this.#deps.getText(TID_DIAG_0027));
          return true;
        case WIDC_BUTTON2:
          a.openNotes();
          return true;
        case WIDC_BUTTON1: {
          const r = this.getDlgItem(WIDC_BUTTON1)?.getScreenRect();
          if (r) {
            this.#stateMenu?.show(
              STATE_MENU.map(([state, tid]) => ({ id: state, text: this.#deps.getText(tid) })),
              { x: r.l, y: r.b },
            );
          }
          return true;
        }
        default:
          break;
      }
    }
    return super.onChildNotify(msg, id, src);
  }

  override serializeRegInfo(): unknown {
    return { tab: this.tabIndex };
  }
  override restoreRegInfo(v: unknown): void {
    const tab = (v as { tab?: unknown } | null)?.tab;
    if (tab !== 0 && tab !== 1 && tab !== 2) return;
    this.#restoreTab = tab;
    this.#tab?.setCurSel(tab);
  }
}
