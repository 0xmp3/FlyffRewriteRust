// `WndWantedConfirm` (`CWndWantedConfirm`, v5 src:_Interface/WndField.cpp:8935-9020): `APP_WANTED_CONFIRM` (336 x 160, modal), the
// position query of a wanted player: the name in `WIDC_STATIC1`, "Do you want to check the position information? (consuming 1000
// Penya)" in `WIDC_STATIC2`; Yes (`WIDC_BUTTON1`) asks the server, No (`WIDC_BUTTON2`) closes. Centred over the board.

import {
  APP_WANTED_CONFIRM,
  WIDC_BUTTON1,
  WIDC_BUTTON2,
  WIDC_STATIC1,
  WIDC_STATIC2,
} from '../../../gen/defs/resdata';
import type { Shortcut } from '../../dnd/shortcut';
import { WBS_MODAL, WTBID_CLOSE, Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import type { WantedConfirmRequest } from './ports';

export class WndWantedConfirm extends WndNeuz {
  readonly appId = APP_WANTED_CONFIRM;
  readonly #request: WantedConfirmRequest;
  #answered = false;

  constructor(request: WantedConfirmRequest) {
    super();
    this.#request = request;
    this.putRegInfo = false;
  }

  override initialize(parent: WndBase, extraStyle = 0): boolean {
    return super.initialize(parent, WBS_MODAL | extraStyle);
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.getDlgItem(WIDC_STATIC1)?.setTitle(this.#request.name);
    this.getDlgItem(WIDC_STATIC2)?.setTitle(this.#request.question);
    this.moveParentCenter();
  }

  /** Yes: the query (once). */
  yes(): void {
    if (this.#answered) return;
    this.#answered = true;
    this.#request.yes();
    this.destroy();
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if (msg === Wnm.CLICKED) {
      if (id === WIDC_BUTTON1) {
        this.yes();
        return true;
      }
      if (id === WIDC_BUTTON2 || id === WTBID_CLOSE) {
        this.destroy();
        return true;
      }
    }
    return super.onChildNotify(msg, id, src);
  }

  override onDestroy(): void {
    this.#request.closed?.();
    super.onDestroy();
  }
}
