// The pages of the messenger before v7: friends and guild (the characters that are online first, then the others), and the party with its HP gauges.

import { Gauge } from '../../controls/Gauge';
import type { Point } from '../../layout/geometry';
import type { MemberRow } from '../../lists/memberModel';
import { CodePage } from '../char/CodePage';
import type { MoverMenu } from '../npc/MoverMenu';
import { STATUS_COLOR } from '../party/partyGeometry';
import {
  badgeSprite,
  channelDigit,
  earlyRowState,
  earlyRowText,
  hatSprite,
  OFFLINE_TINT,
} from './earlyIcons';
import { EARLY_PARTY_ROW, EarlyMessengerList } from './EarlyMessengerList';
import { ROWS_TOP, spriteRef } from './icons';
import { type EarlyPartyRow, FRS, type MessengerActions, type MessengerRow } from './ports';

const ID_LIST = 0x7e71;
const ID_GAUGE0 = 0x7e80;
const MAX_PARTY = 8;
const GAUGE_STEPS = 1000;

/** The cells of a friend or guild member. */
export function earlyMemberRow(r: MessengerRow, getText: (tid: number) => string): MemberRow {
  const state = earlyRowState(r);
  const offline = state === FRS.OFFLINE;
  return {
    key: r.id,
    cells: {
      hat: {
        icon: spriteRef(hatSprite(r.job, r.sex ?? 0, false)),
        text: offline ? OFFLINE_TINT : '',
      },
      badge: { icon: spriteRef(offline ? null : badgeSprite(state, false)) },
      channel: { icon: spriteRef(offline ? null : channelDigit(r.channel)) },
      name: { text: earlyRowText(r, getText) },
    },
  };
}

/** The cells of a party member: the level is known in view only ("??"), the name has the colour of the member's state. */
export function earlyPartyRow(r: EarlyPartyRow): MemberRow {
  return {
    key: r.id,
    cells: {
      hat: { icon: spriteRef(hatSprite(r.job, r.sex, false)), text: '' },
      name: {
        text: `${r.inView ? r.levelText : '??'} ${r.name}`,
        ...(r.status === 'ok' ? {} : { color: STATUS_COLOR[r.status] }),
      },
    },
  };
}

export interface EarlyPageDeps {
  readonly kind: 'friend' | 'party' | 'guild';
  readonly actions: MessengerActions;
  readonly getText: (tid: number) => string;
  /** The popup of the friend page. */
  readonly menu: MoverMenu | null;
  readonly activateParty: (id: number) => void;
  readonly focusParty: (id: number) => void;
}

export class EarlyMessengerPage extends CodePage {
  readonly #deps: EarlyPageDeps;
  #list: EarlyMessengerList | null = null;
  readonly #gauges: Gauge[] = [];
  #party: readonly EarlyPartyRow[] = [];
  #rows: readonly MemberRow[] = [];
  #scroll = 0;

  constructor(deps: EarlyPageDeps) {
    super();
    this.#deps = deps;
  }

  get list(): EarlyMessengerList | null {
    return this.#list;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    const d = this.#deps;
    const list = new EarlyMessengerList(d.kind === 'party', {
      activate: (row) => {
        const id = Number(row.key);
        if (d.kind === 'party') d.activateParty(id);
        else d.actions.activate(d.kind, id);
      },
      context: (row, at) => {
        if (d.kind === 'friend') this.#openMenu(Number(row.key), at);
      },
      select: (keys) => {
        const key = keys[0];
        if (d.kind === 'party' && key !== undefined) d.focusParty(Number(key));
      },
    });
    this.#list = this.addControl(list, ID_LIST, this.getClientRect(false));
    if (d.kind === 'party') {
      for (let i = 0; i < MAX_PARTY; i += 1) {
        const g = new Gauge({
          background: 'GauEmptySmall.bmp',
          fill: 'GauFillSmall.bmp',
          color: 0x64ff0000,
        });
        this.addControl(g, ID_GAUGE0 + i, { l: 0, t: 0, r: 0, b: 0 });
        this.#gauges.push(g);
      }
    }
    list.setRows(this.#rows);
    this.#placeGauges();
  }

  #openMenu(id: number, at: Point): void {
    const menu = this.#deps.menu;
    const entries = this.#deps.actions.friendMenu(id);
    if (!menu || entries.length === 0) return;
    menu.onPick = (entry) => {
      this.#deps.actions.pickFriendMenu(id, entry);
    };
    menu.show(
      entries.map((e) => ({ id: e.id, text: e.text })),
      at,
    );
  }

  /** The list fills the page (the tab control sizes its pages without `OnSize`: the window calls this after it moved the tabs). */
  fitList(): void {
    this.#list?.setWndRect(this.getClientRect(false), true);
    this.#placeGauges();
  }

  /** The gauges scroll with the rows. */
  override process(now: number): void {
    super.process(now);
    const scroll = this.#list?.state.get().scroll ?? 0;
    if (scroll !== this.#scroll) this.#placeGauges();
  }

  setMembers(rows: readonly MessengerRow[]): void {
    const online = (r: MessengerRow): boolean => earlyRowState(r) !== FRS.OFFLINE;
    this.#rows = [...rows.filter(online), ...rows.filter((r) => !online(r))].map((r) =>
      earlyMemberRow(r, this.#deps.getText),
    );
    this.#list?.setRows(this.#rows);
  }

  setParty(rows: readonly EarlyPartyRow[]): void {
    this.#party = rows;
    this.#rows = rows.map(earlyPartyRow);
    this.#list?.setRows(this.#rows);
    this.#placeGauges();
  }

  /** `rect.SetRect( x + 20, pt.y + 18, x + nWidth - 10, pt.y + 30 )`. */
  #placeGauges(): void {
    const list = this.#list;
    if (!list || this.#gauges.length === 0) return;
    const { scroll, page } = list.state.get();
    this.#scroll = scroll;
    const right = list.rectClient.r - 10;
    this.#gauges.forEach((g, i) => {
      const m = this.#party[i];
      const row = i - scroll;
      const y = ROWS_TOP + row * EARLY_PARTY_ROW + 18;
      g.setVisible(m !== undefined && row >= 0 && row < page);
      g.setWndRect({ l: 20, t: y, r: right, b: y + 12 }, true);
      g.set(Math.round((m?.hp ?? 0) * GAUGE_STEPS), GAUGE_STEPS);
    });
  }
}
