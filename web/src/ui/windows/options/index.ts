// `OptionsWindowsService` (`ui.options`): the options window APP_OPTIONEX (start menu "Option").
//
//   ui.options.setPorts(ports)    45 `features/options`: the option values, the writes and the packets of the two tabs
//   (applet)                      APP_OPTIONEX opens through the applet registry
//
// The factory reads the ports when the window is created, so ports installed later reach windows opened later.

import { APP_OPTIONEX } from '../../../gen/defs/resdata';
import type { WindowManager } from '../../wm/WindowManager';
import type { WndNeuz } from '../../wnd/WndNeuz';
import { NULL_OPTIONS_PORTS, type OptionsWindowPorts } from './ports';
import { WndTotalOption } from './WndTotalOption';

export type { OptionsWindowPorts, OptionsWindowView } from './ports';
export { NULL_OPTIONS_PORTS } from './ports';
export { WndOptionGame } from './WndOptionGame';
export { WndOptGraphics } from './WndOptGraphics';
export { WndOptVideo } from './WndOptVideo';
export { WndTotalOption } from './WndTotalOption';

export interface OptionsWindowDeps {
  readonly wm: WindowManager;
  readonly getText: (tid: number) => string;
}

export class OptionsWindowsService {
  #ports: OptionsWindowPorts = NULL_OPTIONS_PORTS;
  readonly #getText: (tid: number) => string;

  constructor(deps: OptionsWindowDeps) {
    this.#getText = deps.getText;
    deps.wm.applets.register({ app: APP_OPTIONEX, factory: () => this.create() });
  }

  setPorts(ports: OptionsWindowPorts): void {
    this.#ports = ports;
  }

  get ports(): OptionsWindowPorts {
    return this.#ports;
  }

  create(): WndNeuz {
    return new WndTotalOption({ ports: this.#ports, getText: this.#getText });
  }
}
