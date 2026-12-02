// `WndReWanted` (`CWndReWanted`, v5 src:_Interface/WndField.cpp:8806-8933): `APP_REWARD_INPUT` (368 x 224), the bounty on the player's
// last killer. The killer's name sits in `WIDC_STATIC_TARGETNAME`, the amount in `WIDC_EDIT1` (focused), the message in `WIDC_EDIT2`;
// Yes (`WIDC_BUTTON1`) or Enter hands both to the request (the feature checks them, asks `TID_PK_INPUT_TIMEWARN` and sends), No
// (`WIDC_BUTTON2`) closes. The window opens centred.

import {
  APP_REWARD_INPUT,
  WIDC_BUTTON1,
  WIDC_BUTTON2,
  WIDC_EDIT1,
  WIDC_EDIT2,
  WIDC_STATIC_TARGETNAME,
} from '../../../gen/defs/resdata';
import type { EditCtrl } from '../../controls/EditCtrl';
import type { Shortcut } from '../../dnd/shortcut';
import { WTBID_CLOSE, Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import type { RewardInputRequest } from './ports';

/** `WANTED_MSG_MAX`. */
export const WANTED_MSG_MAX = 20;

export class WndReWanted extends WndNeuz {
  readonly appId = APP_REWARD_INPUT;
  readonly #request: RewardInputRequest;

  constructor(request: RewardInputRequest) {
    super();
    this.#request = request;
    this.putRegInfo = false;
  }

  get goldEdit(): EditCtrl | null {
    return this.getDlgItem<EditCtrl>(WIDC_EDIT1);
  }
  get msgEdit(): EditCtrl | null {
    return this.getDlgItem<EditCtrl>(WIDC_EDIT2);
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.getDlgItem(WIDC_STATIC_TARGETNAME)?.setTitle(this.#request.wanted);
    this.msgEdit?.setMaxStringNumber(WANTED_MSG_MAX);
    this.goldEdit?.setFocus();
    this.moveParentCenter();
  }

  /** Yes / Enter: the amount and the message to the request; it says whether the window goes. */
  ok(): void {
    const gold = this.goldEdit?.getString() ?? '';
    if (gold.trim() === '') return;
    if (this.#request.ok(gold, this.msgEdit?.getString() ?? '')) this.destroy();
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if ((msg === Wnm.CLICKED && id === WIDC_BUTTON1) || msg === Wnm.EN_RETURN) {
      this.ok();
      return true;
    }
    if (msg === Wnm.CLICKED && (id === WIDC_BUTTON2 || id === WTBID_CLOSE)) {
      this.destroy();
      return true;
    }
    return super.onChildNotify(msg, id, src);
  }

  override onDestroy(): void {
    this.#request.closed?.();
    super.onDestroy();
  }
}
