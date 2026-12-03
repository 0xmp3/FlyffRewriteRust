// `WndHelpFaq` (`CWndHelpFAQ`, `src:_Interface/WndHelp.cpp:172-420`): `APP_HELPER_FAQ` (560 x 368; 2006: 496 x 352), the questions of `faq.inc` ("Q." in
// front) on the left, the answer on the right. From V15 the bold question stands over the answer in the same text; the 2006 layout has a field for it
// (`WIDC_TEXT2`), where v5 wrote it with `TextOut`.

import { APP_HELPER_FAQ, WIDC_LIST1, WIDC_TEXT1, WIDC_TEXT2 } from '../../../gen/defs/resdata';
import type { ListBox } from '../../controls/ListBox';
import { type TextCtrl } from '../../controls/TextCtrl';
import { TextLayer } from '../../controls/TextLayer';
import type { Shortcut } from '../../dnd/shortcut';
import { rectWidth } from '../../layout/geometry';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import type { HelpData, HelpSource } from '.';

export class WndHelpFaq extends WndNeuz {
  readonly appId = APP_HELPER_FAQ;
  readonly #source: HelpSource;
  #faq: HelpData['faq'] = [];
  #title: TextLayer | null = null;
  #shown = -1;

  constructor(source: HelpSource) {
    super();
    this.#source = source;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.#title = this.addControl(new TextLayer(), 0x7b12, this.getClientRect(false));
    this.moveParentCenter();
    this.#source((data) => {
      const list = this.getDlgItem<ListBox>(WIDC_LIST1);
      if (!list || this.#faq.length > 0) return;
      this.#faq = data.faq.filter((f) => f.key.trim() !== '');
      for (const f of this.#faq) list.addString(`Q.${f.key}`);
    });
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if (id === WIDC_LIST1) {
      const i = this.getDlgItem<ListBox>(WIDC_LIST1)?.getCurSel() ?? -1;
      const f = this.#faq[i];
      if (f && i !== this.#shown) {
        this.#shown = i;
        const text = this.getDlgItem<TextCtrl>(WIDC_TEXT1);
        if (this.getWndCtrl(WIDC_TEXT2)) {
          text?.setString(f.text);
          const left = Math.trunc(rectWidth(this.getClientRect(false)) / 2) + 15;
          this.#title?.setItems([{ x: left, y: 15, text: f.key, color: 0xff000000 }]);
        } else {
          text?.setString(`#b#cff8080ff${f.key}#nc#nb\n\n`);
          text?.addString(f.text);
        }
        text?.scrollBar?.setScrollPos(0);
      }
      return true;
    }
    return super.onChildNotify(msg, id, src);
  }
}
