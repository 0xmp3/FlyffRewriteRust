// `WndQuestEarly` (`CWndQuest`, v5 `_Interface/WndQuest.cpp:61-1318`): the quest window before v7, the 2006 `APP_QUEST` (432 x 368, "Quest Diary"),
// written under V15's `APP_QUEST_EX_LIST` by the v6 converter. ONE window: the tree of chapters (completed quests grey) with Remove and the rewards
// below it on the left, the description and the conditions on the right. The four blue headers have no text in 2006. No tabs, no list filter, no ticks,
// no tracker and no detail window: those are V15's.
//
//   * a new or finished quest opens its chapter and is selected (`Update( nNewQuestId )`);
//   * Remove: never for a completed quest, state 14 or `SetRemove( 0 )`; always for a game master;
//   * FIX: a quest without a chapter (the 2006 event quests) shows its texts too (the original asks for a parent element).

import {
  APP_QUEST_EX_LIST,
  WIDC_REMOVE,
  WIDC_TEXT1,
  WIDC_TEXT2,
  WIDC_TEXT3,
  WIDC_TREECTRL1,
} from '../../../gen/defs/resdata';
import { TID_GAME_QUEST_DELCONFIRM } from '../../../gen/defs/text';
import type { Button } from '../../controls/Button';
import type { TextCtrl } from '../../controls/TextCtrl';
import type { TreeCtrl } from '../../controls/TreeCtrl';
import type { Shortcut } from '../../dnd/shortcut';
import { Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import { COMPLETED_COLOR } from './colors';
import type { QuestHost, QuestListPorts } from './ports';
import type { QuestRegInfo } from './WndQuest';

const DESCRIPTION_COLOR = 0xff000000;
const CONDITION_COLOR = 0xff404040;

export interface QuestEarlyDeps {
  readonly host: QuestHost;
  readonly ports: () => QuestListPorts;
}

export class WndQuestEarly extends WndNeuz {
  readonly appId = APP_QUEST_EX_LIST;
  readonly #deps: QuestEarlyDeps;
  /** `m_aOpenTree`: the open chapters. */
  readonly #open = new Set<number>();
  /** `m_idSelQuest`. */
  #selected = -1;
  /** The quests listed by the last `update` (id -> completed), to tell a new one; `null` before the first. */
  #listed: ReadonlyMap<number, boolean> | null = null;
  #offs: (() => void)[] = [];

  constructor(deps: QuestEarlyDeps) {
    super();
    this.#deps = deps;
  }

  get tree(): TreeCtrl | null {
    return this.getDlgItem<TreeCtrl>(WIDC_TREECTRL1);
  }
  get selectedQuest(): number {
    return this.#selected;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    const tree = this.tree;
    if (tree) {
      // v5 `CWndTreeCtrl::PaintTree`: a level is `GetFontHeight()` wide, the keyword starts 2 px after that
      tree.setTreeTabWidth(tree.pitch());
      tree.setCategoryTextSpace(tree.pitch() + 2);
    }
    this.update();
    const ports = this.#deps.ports();
    this.#offs = [
      ports.subscribe(() => {
        this.update();
      }),
      // the item counts of the conditions follow the bag
      ports.detail(-1).subscribe(() => {
        this.updateText();
      }),
    ];
    this.moveParentCenter();
  }

  /** The chapters the player opened or closed since the last call. */
  #rememberOpen(): void {
    for (const node of this.tree?.roots ?? []) {
      if (node.open) this.#open.add(node.data);
      else this.#open.delete(node.data);
    }
  }

  /** `Update( nNewQuestId )`: the tree again, then the texts. */
  update(): void {
    const tree = this.tree;
    if (!tree) return;
    this.#rememberOpen();
    const nodes = this.#deps.ports().earlyTree() ?? [];
    const listed = new Map<number, boolean>();
    for (const root of nodes) {
      for (const q of [root, ...root.children]) {
        if (!q.isQuest) continue;
        listed.set(q.id, q.completed);
        if (this.#listed && this.#listed.get(q.id) !== q.completed) {
          this.#selected = q.id;
          this.#open.add(root.id);
        }
      }
    }
    this.#listed = listed;
    tree.deleteAllItems();
    for (const root of nodes) {
      const node = tree.insertItem(null, root.label, root.id);
      if (root.completed) node.color = COMPLETED_COLOR;
      for (const q of root.children) {
        const leaf = tree.insertItem(node, q.label, q.id);
        if (q.completed) leaf.color = COMPLETED_COLOR;
      }
      if (this.#open.has(root.id)) tree.setOpen(node, true);
    }
    tree.setCurSel(this.#selected);
    this.updateText();
  }

  /** `UpdateText()`: the three texts and the Remove button of the selected quest. */
  updateText(): void {
    const ports = this.#deps.ports();
    const id = this.tree?.getCurSel()?.data ?? -1;
    const facts = ports.quest(id);
    const view = facts ? ports.detail(id).view() : null;
    this.getDlgItem<TextCtrl>(WIDC_TEXT1)?.setString(view?.description ?? '', DESCRIPTION_COLOR);
    this.getDlgItem<TextCtrl>(WIDC_TEXT2)?.setString(
      (view?.lines ?? []).map((l) => `${l.text}\n`).join(''),
      CONDITION_COLOR,
    );
    this.getDlgItem<TextCtrl>(WIDC_TEXT3)?.setString(view?.reward ?? '');
    this.getDlgItem<Button>(WIDC_REMOVE)?.enableWindow(
      facts !== null &&
        (ports.isGm() || (!facts.completed && facts.state !== 14 && !facts.noRemove)),
    );
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    const node = this.tree?.getCurSel() ?? null;
    if (node) this.#selected = node.data;
    if (msg === Wnm.CLICKED && id === WIDC_REMOVE) {
      const questId = this.#selected;
      this.#deps.host.confirm(this.#deps.host.text(TID_GAME_QUEST_DELCONFIRM), () => {
        this.#deps.ports().remove(questId);
      });
    } else if (id === WIDC_TREECTRL1) {
      this.updateText();
    }
    return super.onChildNotify(msg, id, src);
  }

  override serializeRegInfo(): unknown {
    this.#rememberOpen();
    const v: QuestRegInfo = { selected: this.#selected, open: [...this.#open] };
    return v;
  }

  override restoreRegInfo(v: unknown, version: number): void {
    if (version === 0) return;
    const r = v as Partial<QuestRegInfo> | null;
    if (typeof r?.selected !== 'number' || !Array.isArray(r.open)) return;
    this.#selected = r.selected;
    this.tree?.deleteAllItems();
    this.#open.clear();
    for (const id of r.open) if (typeof id === 'number') this.#open.add(id);
    this.update();
  }

  override onDestroy(): void {
    for (const off of this.#offs) off();
    this.#offs = [];
    super.onDestroy();
  }
}
