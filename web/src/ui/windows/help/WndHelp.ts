// `WndHelp` (`CWndHelp`, `src:_Interface/WndHelp.cpp:1-170`): `APP_HELPER_HELP` (560 x 368; 2006: 496 x 352), the tree of `treeHelp.inc` on the left,
// the topic of `help.inc` with the same name on the right, its name above it (`TextOut`, 10 px into the right half; a pixel row lower in 2006).
// A tree entry without a topic shows an empty page, as in the original.

import type { HelpTreeNode } from '../../../gen/bundles';
import { APP_HELPER_HELP, WIDC_TEXT1, WIDC_TREE1 } from '../../../gen/defs/resdata';
import { type TextCtrl } from '../../controls/TextCtrl';
import { TextLayer } from '../../controls/TextLayer';
import type { TreeCtrl, TreeNode } from '../../controls/TreeCtrl';
import type { Shortcut } from '../../dnd/shortcut';
import { rectWidth } from '../../layout/geometry';
import { WBS_VSCROLL } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import type { HelpSource } from '.';

export class WndHelp extends WndNeuz {
  readonly appId = APP_HELPER_HELP;
  readonly #source: HelpSource;
  readonly #topics = new Map<string, string>();
  #title: TextLayer | null = null;
  #shown: TreeNode | null = null;

  constructor(source: HelpSource) {
    super();
    this.#source = source;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.getDlgItem<TextCtrl>(WIDC_TEXT1)?.addWndStyle(WBS_VSCROLL);
    this.#title = this.addControl(new TextLayer(), 0x7b11, this.getClientRect(false));
    this.moveParentCenter();
    this.#source((data) => {
      for (const t of data.topics) this.#topics.set(t.key, t.text);
      const tree = this.getDlgItem<TreeCtrl>(WIDC_TREE1);
      if (!tree || tree.roots.length > 0) return;
      const add = (parent: TreeNode | null, nodes: readonly HelpTreeNode[]): void => {
        for (const n of nodes) add(tree.insertItem(parent, n.key), n.children);
      };
      add(null, data.tree);
    });
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if (id === WIDC_TREE1) {
      const node = this.getDlgItem<TreeCtrl>(WIDC_TREE1)?.getCurSel() ?? null;
      if (node && node !== this.#shown) {
        this.#shown = node;
        const text = this.getDlgItem<TextCtrl>(WIDC_TEXT1);
        text?.setString(this.#topics.get(node.keyword) ?? '');
        text?.scrollBar?.setScrollPos(0);
        const left = Math.trunc(rectWidth(this.getClientRect(false)) / 2) + 15;
        this.#title?.setItems([{ x: left, y: 14, text: node.keyword, color: 0xff000000 }]);
      }
      return true;
    }
    return super.onChildNotify(msg, id, src);
  }
}
