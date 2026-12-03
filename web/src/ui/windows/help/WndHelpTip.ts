// `WndHelpTip` (`CWndHelpTip`, `src:_Interface/WndHelp.cpp:495-590`): `APP_HELPER_TIP` (352 x 240), the tips of `tip.inc` one at a time; Next goes round,
// Close closes. The tick box "Do Not Open Again" closes the window too and has nothing to switch: the tip opened by itself at the login only before the
// guide system (`__YGUIDESYSTEM0923`, on in v5 and in V15).

import {
  APP_HELPER_TIP,
  WIDC_CHECK1,
  WIDC_CLOSE,
  WIDC_NEXT,
  WIDC_TEXT,
} from '../../../gen/defs/resdata';
import { type TextCtrl } from '../../controls/TextCtrl';
import type { Shortcut } from '../../dnd/shortcut';
import { WBS_NODRAWFRAME, WBS_NOFRAME, Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import type { HelpSource } from '.';

export class WndHelpTip extends WndNeuz {
  readonly appId = APP_HELPER_TIP;
  readonly #source: HelpSource;
  #tips: readonly string[] = [];
  #at = 0;

  constructor(source: HelpSource) {
    super();
    this.#source = source;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.getDlgItem<TextCtrl>(WIDC_TEXT)?.addWndStyle(WBS_NOFRAME | WBS_NODRAWFRAME);
    this.moveParentCenter();
    this.#source((data) => {
      this.#tips = data.tips;
      this.#show();
    });
  }

  #show(): void {
    this.getDlgItem<TextCtrl>(WIDC_TEXT)?.setString(this.#tips[this.#at] ?? '', 0xff000000);
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if (msg === Wnm.CLICKED) {
      if (id === WIDC_NEXT) {
        this.#at = this.#tips.length > 0 ? (this.#at + 1) % this.#tips.length : 0;
        this.#show();
        return true;
      }
      if (id === WIDC_CLOSE || id === WIDC_CHECK1) {
        this.destroy();
        return true;
      }
    }
    return super.onChildNotify(msg, id, src);
  }
}
