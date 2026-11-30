// `CWndTotalOption` (`src:_Interface/WndOption.cpp`, V15 `__UPDATE_OPT`): the options window `APP_OPTIONEX` ("Option" in the start
// menu), a tab control with the "Video / Audio" tab (`APP_OPTEX_AV12`, `WndOptVideo`) and the "Game" tab (`APP_OPTEX_GAME12`,
// `WndOptionGame`), centred on the screen.

import { APP_OPTIONEX, WIDC_TABCTRL1 } from '../../../gen/defs/resdata';
import { TID_TOOLTIP_OPT_GAME, TID_TOOLTIP_OPT_VIDEOAUDIO } from '../../../gen/defs/text';
import type { TabCtrl } from '../../controls/TabCtrl';
import { WBS_CHILD, WBS_NODRAWFRAME } from '../../layout/styles';
import { WndNeuz } from '../../wnd/WndNeuz';
import type { OptionsWindowPorts } from './ports';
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
    if (tab) {
      this.#tab = tab;
      const video = new WndOptVideo(this.#deps.ports);
      video.initialize(tab, WBS_CHILD | WBS_NODRAWFRAME);
      const game = new WndOptionGame(this.#deps.ports);
      game.initialize(tab, WBS_CHILD | WBS_NODRAWFRAME);
      this.#video = video;
      this.#game = game;
      tab.insertItem(0, { text: this.#deps.getText(TID_TOOLTIP_OPT_VIDEOAUDIO), page: video });
      tab.insertItem(1, { text: this.#deps.getText(TID_TOOLTIP_OPT_GAME), page: game });
      tab.setCurSel(0);
    }
    this.moveParentCenter();
  }
}
