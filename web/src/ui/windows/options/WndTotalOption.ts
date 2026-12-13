// `WndTotalOption` (`CWndTotalOption`, `WndOption.cpp:23-153`; `APP_OPTIONEX`, 412, 512 x 416; task ui-options, WP-UI-64): the options window,
// an applet toggled by the start-menu entry "Options" and `/open WndOption`. `__VER >= 12` builds ONLY two tabs, `APP_OPTEX_AV12` ("Video") and
// `APP_OPTEX_GAME12` ("Game / Audio"); the web adds the code-built "Advanced" tab (the web-only options of PL-125 / PL-138 / PL-166 need a home).
// The sound sits on the game page, the chat filters have their own window (`APP_CHAT_FILTER`). A page that is not selected does not render;
// the selected tab is not persisted (V15 did not). The window closes with the world (`closeField`) and claims the pointer like every window.

import { addUpgradesTab, withoutOurRows } from '../../../ours/graphics/tab'; // ours: Phase 4b
import {
  APP_OPTEX_AV12,
  APP_OPTEX_GAME12,
  APP_OPTIONEX,
  WIDC_TABCTRL1,
} from '../../../gen/defs/resdata';
import {
  TID_APP_OPTION,
  TID_TOOLTIP_OPT_GAME,
  TID_TOOLTIP_OPT_VIDEOAUDIO,
} from '../../../gen/defs/text';
import type { TabCtrl } from '../../controls/TabCtrl';
import { WndNeuz } from '../../wnd/WndNeuz';
import { OptionsAdvancedPage, ADVANCED_PAGE_ID } from './OptionsAdvancedPage';
import { APP_AV12, APP_GAME12, OptionsBoundPage } from './OptionsBoundPage';
import type { OptionsPorts } from './ports';

/** The tab header of the web-only page (a web-only English literal). */
export const ADVANCED_TAB_TEXT = 'Advanced';

export class WndTotalOption extends WndNeuz {
  readonly appId = APP_OPTIONEX;
  readonly #ports: () => OptionsPorts;
  #tab: TabCtrl | null = null;
  #video: OptionsBoundPage | null = null;
  #game: OptionsBoundPage | null = null;
  #advanced: OptionsAdvancedPage | null = null;

  constructor(ports: () => OptionsPorts) {
    super();
    this.#ports = ports;
  }

  get tab(): TabCtrl | null {
    return this.#tab;
  }
  get videoPage(): OptionsBoundPage | null {
    return this.#video;
  }
  get gamePage(): OptionsBoundPage | null {
    return this.#game;
  }
  get advancedPage(): OptionsAdvancedPage | null {
    return this.#advanced;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    const ports = this.#ports();
    this.setTitle(ports.text(TID_APP_OPTION) || this.getTitle());
    const tab = this.getDlgItem<TabCtrl>(WIDC_TABCTRL1);
    if (tab) {
      this.#tab = tab;
      const video = new OptionsBoundPage(APP_AV12, this.#ports);
      video.attach(tab, APP_OPTEX_AV12);
      const game = new OptionsBoundPage(APP_GAME12, this.#ports);
      game.attach(tab, APP_OPTEX_GAME12);
      const advanced = new OptionsAdvancedPage(withoutOurRows(this.#ports)); // ours: our rows live on our Upgrades tab
      advanced.attach(tab, ADVANCED_PAGE_ID);
      this.#video = video;
      this.#game = game;
      this.#advanced = advanced;
      tab.insertItem(0, { text: ports.text(TID_TOOLTIP_OPT_VIDEOAUDIO) || 'Video', page: video });
      tab.insertItem(1, { text: ports.text(TID_TOOLTIP_OPT_GAME) || 'Game', page: game });
      tab.insertItem(2, { text: ADVANCED_TAB_TEXT, page: advanced });
      addUpgradesTab(tab, this.#ports); // ours: the Upgrades tab (ours/graphics/tab.ts)
      tab.setCurSel(0);
    }
    this.moveParentCenter();
  }
}
