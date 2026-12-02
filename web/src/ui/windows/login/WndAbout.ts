// `WndAbout` (`CWndAbout`, v5 `WndCredit.cpp:399-530`): "About Flyff" of the login window before v7 (`APP_ABOUT`, 480 x 368, the
// picture `WndAboutFlyff.tga`) with the client's build text at (165, 143).

import { APP_ABOUT } from '../../../gen/defs/resdata';
import { TextLayer } from '../../controls/TextLayer';
import { WndNeuz } from '../../wnd/WndNeuz';

const ID_TEXT = 0x7a20;

export class WndAbout extends WndNeuz {
  readonly appId = APP_ABOUT;
  readonly #version: string;

  constructor(version: string) {
    super();
    this.#version = version;
    this.putRegInfo = false;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.tile = false;
    this.texture = 'WndAboutFlyff.tga';
    const text = this.addControl(new TextLayer(), ID_TEXT, this.getClientRect(false));
    text.setItems([{ x: 165, y: 143, text: this.#version, color: 0xffffffff, font: 'title' }]);
    this.moveParentCenter();
  }
}
