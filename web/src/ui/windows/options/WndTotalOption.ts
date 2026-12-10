// `CWndTotalOption` (`src:_Interface/WndOption.cpp`, V15 `__UPDATE_OPT`): the options window `APP_OPTIONEX` ("Option" in the start
// menu), a tab control with the "Video / Audio" tab (`APP_OPTEX_AV12`, `WndOptVideo`) and the "Game" tab (`APP_OPTEX_GAME12`,
// `WndOptionGame`), centred on the screen. Before v7 the three tabs of 2006 (`EarlyOptionPages.ts`).

import { APP_OPTIONEX, WIDC_TABCTRL1 } from '../../../gen/defs/resdata';
import {
  TID_TOOLTIP_OPT_ETC,
  TID_TOOLTIP_OPT_GAME,
  TID_TOOLTIP_OPT_VIDEOAUDIO,
} from '../../../gen/defs/text';
import type { TabCtrl } from '../../controls/TabCtrl';
import { WBS_CHILD, WBS_NODRAWFRAME } from '../../layout/styles';
import { WndNeuz } from '../../wnd/WndNeuz';
import { EARLY_OPTION_PAGES, EarlyOptionPage } from './EarlyOptionPages';
import type { OptionsWindowPorts } from './ports';
import { WndOptGraphics } from './WndOptGraphics';
import { WndOptTuning } from './WndOptTuning';
import { WndOptionGame } from './WndOptionGame';
import { WndOptVideo } from './WndOptVideo';

export interface TotalOptionDeps {
  readonly ports: OptionsWindowPorts;
  readonly getText: (tid: number) => string;
}

export class WndTotalOption extends WndNeuz {
  readonly appId = APP_OPTIONEX;
  readonly #deps: TotalOptionDeps;
  #tab: TabCtrl | null = null;
  #video: WndOptVideo | null = null;
  #game: WndOptionGame | null = null;
  #graphics: WndOptGraphics | null = null;
  #tuning: WndOptTuning | null = null;

  constructor(deps: TotalOptionDeps) {
    super();
    this.#deps = deps;
  }

  get tab(): TabCtrl | null {
    return this.#tab;
  }
  get videoPage(): WndOptVideo | null {
    return this.#video;
  }
  get gamePage(): WndOptionGame | null {
    return this.#game;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    const tab = this.getDlgItem<TabCtrl>(WIDC_TABCTRL1);
    if (tab && this.#deps.ports.view().early) {
      this.#tab = tab;
      const pages = [
        [TID_TOOLTIP_OPT_VIDEOAUDIO, EARLY_OPTION_PAGES.video],
        [TID_TOOLTIP_OPT_ETC, EARLY_OPTION_PAGES.etc],
        [TID_TOOLTIP_OPT_GAME, EARLY_OPTION_PAGES.game],
      ] as const;
      pages.forEach(([tid, spec], i) => {
        const page = new EarlyOptionPage(this.#deps.ports, spec);
        page.initialize(tab, WBS_CHILD | WBS_NODRAWFRAME);
        tab.insertItem(i, { text: this.#deps.getText(tid), page });
      });
      this.#addGraphics(tab, pages.length);
      tab.setCurSel(0);
    } else if (tab) {
      this.#tab = tab;
      const video = new WndOptVideo(this.#deps.ports);
      video.initialize(tab, WBS_CHILD | WBS_NODRAWFRAME);
      const game = new WndOptionGame(this.#deps.ports);
      game.initialize(tab, WBS_CHILD | WBS_NODRAWFRAME);
      this.#video = video;
      this.#game = game;
      tab.insertItem(0, { text: this.#deps.getText(TID_TOOLTIP_OPT_VIDEOAUDIO), page: video });
      tab.insertItem(1, { text: this.#deps.getText(TID_TOOLTIP_OPT_GAME), page: game });
      this.#addGraphics(tab, 2);
      tab.setCurSel(0);
    }
    this.moveParentCenter();
  }

  get graphicsPage(): WndOptGraphics | null {
    return this.#graphics;
  }

  get tuningPage(): WndOptTuning | null {
    return this.#tuning;
  }

  /**
   * The custom "Graphics" and "Tuning" tabs after the original ones (`WndOptGraphics`, `WndOptTuning`,
   * `notes/graphics.md`); neither when the server turned the upgrades off (`features.graphics_upgrades`: exact parity).
   */
  #addGraphics(tab: TabCtrl, index: number): void {
    if (!this.#deps.ports.view().graphics.enabled) return;
    const page = new WndOptGraphics(this.#deps.ports);
    page.initialize(tab, WBS_CHILD | WBS_NODRAWFRAME);
    tab.insertItem(index, { text: 'Graphics', page });
    this.#graphics = page;
    const tuning = new WndOptTuning(this.#deps.ports);
    tuning.initialize(tab, WBS_CHILD | WBS_NODRAWFRAME);
    tab.insertItem(index + 1, { text: 'Tuning', page: tuning });
    this.#tuning = tuning;
  }
}
