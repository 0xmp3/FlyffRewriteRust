// `HelpWindowsService` (`ui.help`): the three windows of the start menu's "Helper" folder, Help, Tip and FAQ (`WndHelp.cpp`).
//
//   ui.help.setSource(fn)   the feature gives the `help` bundle: `fn` calls back with the data once it is loaded
//   (applets)               APP_HELPER_HELP, APP_HELPER_TIP, APP_HELPER_FAQ open through the applet registry

import type { HelpBundle } from '../../../gen/bundles';
import { APP_HELPER_FAQ, APP_HELPER_HELP, APP_HELPER_TIP } from '../../../gen/defs/resdata';
import type { WindowManager } from '../../wm/WindowManager';
import { WndHelp } from './WndHelp';
import { WndHelpFaq } from './WndHelpFaq';
import { WndHelpTip } from './WndHelpTip';

export type HelpData = Pick<HelpBundle, 'topics' | 'tree' | 'faq' | 'tips'>;
/** Calls `use` with the help data (at once, or when the lazy bundle has arrived). */
export type HelpSource = (use: (data: HelpData) => void) => void;

export class HelpWindowsService {
  #source: HelpSource = () => undefined;

  constructor(deps: { readonly wm: WindowManager }) {
    const source: HelpSource = (use) => {
      this.#source(use);
    };
    const { applets } = deps.wm;
    applets.register({ app: APP_HELPER_HELP, factory: () => new WndHelp(source) });
    applets.register({ app: APP_HELPER_TIP, factory: () => new WndHelpTip(source) });
    applets.register({ app: APP_HELPER_FAQ, factory: () => new WndHelpFaq(source) });
  }

  setSource(source: HelpSource): void {
    this.#source = source;
  }
}
