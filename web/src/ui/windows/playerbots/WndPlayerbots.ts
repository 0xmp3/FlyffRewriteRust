// The Playerbots window (a custom addition of the fork, session 49; `Documents/Flyff/notes/playerbots.md`, "Session 49"): the bots near
// you, online, your bot friends and your party, and the orders a player gives them by whisper (follow, stay, attack...), plus the summon.
// No `resdata.inc` block: the layout is defined here (`PLAYERBOTS_LAYOUT`, the 2006 tile frame of the party window) and registered by
// code, so the window is the same on both profiles. The controls are created by code: four radio buttons for the list, a list of rows
// (a text layer over a highlight layer, the wheel scrolls), the selected bot's line, two rows of order buttons, the outcome line.

import { WBS_RADIO, WTYPE_BUTTON } from '../../../gen/defs/wndstyle';
import type { Button } from '../../controls/Button';
import { type RectEntry, RectLayer } from '../../controls/RectLayer';
import { type TextItem, TextLayer } from '../../controls/TextLayer';
import type { Point } from '../../layout/geometry';
import type { AppletLayout } from '../../layout/registry';
import { Wnm } from '../../layout/styles';
import type { Shortcut } from '../../dnd/shortcut';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';

/** The window's APP id: none of the data's (they end at 2031). */
export const APP_PLAYERBOTS = 2100;

/** The code layout: `WndTile07.tga` as `APP_PARTY`, caption and close button (`0x2410000`). */
export const PLAYERBOTS_LAYOUT: AppletLayout = {
  id: APP_PLAYERBOTS,
  name: 'APP_PLAYERBOTS',
  title: 'Playerbots',
  texture: 'WndTile07.tga',
  tile: true,
  w: 420,
  h: 404,
  style: 0x2410000,
  help: '',
  controls: [],
};

/** One bot as the window shows it (`BotRow`). */
export interface BotRowView {
  readonly name: string;
  readonly level: number;
  readonly className: string;
  readonly kind: string;
  readonly online: boolean;
  readonly place: string;
  readonly inParty: boolean;
  readonly friend: boolean;
  readonly partyMin: number;
  /** Metres, -1 unknown. */
  readonly distance: number;
}

/** The lists (`BotListReq.scope`). */
export const SCOPES = [
  { scope: 0, label: 'Near' },
  { scope: 1, label: 'Online' },
  { scope: 2, label: 'Friends' },
  { scope: 3, label: 'Party' },
] as const;

/** The order buttons: the label and what the window does. */
export const ORDERS = [
  { label: 'Summon', words: 'summon' },
  { label: 'Invite', words: 'inv' },
  { label: 'Follow', words: 'follow' },
  { label: 'Stay', words: 'stay' },
  { label: 'Attack', words: 'attack' },
  { label: 'Buff me', words: 'buff me' },
  { label: 'Heal me', words: 'heal' },
  { label: 'Rez me', words: 'rez' },
  { label: 'Leave', words: 'leave' },
  { label: 'Add friend', words: '#friend' },
  { label: 'Whisper', words: '#whisper' },
  { label: 'Refresh', words: '#refresh' },
] as const;

export interface PlayerbotsDeps {
  /** Asks for the list `scope` (and, with `order`, gives the order first). */
  readonly ask: (scope: number, order?: { bots: string[]; words: string }) => void;
  /** The messenger's friend request by name. */
  readonly addFriend: (name: string) => void;
  /** Starts a whisper to `name` in the chat window. */
  readonly whisper: (name: string) => void;
}

const ID_RADIO = 0x7e10;
const ID_ORDER = 0x7e20;
const ID_ROWS = 0x7e40;
const ID_TEXT = 0x7e41;

const X = 8;
const HEAD_Y = 30;
const ROW_Y = 48;
const PITCH = 18;
const VISIBLE = 12;
const INFO_Y = ROW_Y + VISIBLE * PITCH + 6;
const BUTTON_Y = INFO_Y + 22;
const BUTTON_W = 62;
const BUTTON_H = 20;
const NOTE_Y = BUTTON_Y + 2 * (BUTTON_H + 4) + 4;
const LIST_W = 392;

const BLACK = 0xff000000;
const GREY = 0xff808080;
const BLUE = 0xff1040a0;
const GREEN = 0xff107010;

/** The columns: name, level, class, place, distance. */
const COLS = [0, 110, 138, 222, 350] as const;
/** The longest place shown (a ground's name; longer ones end in ".."). */
const PLACE_CHARS = 19;

/** A row's columns as text. */
export function rowTexts(r: BotRowView): [string, string, string, string, string] {
  const full = r.online ? r.place : `${r.place} (away)`;
  const place = full.length > PLACE_CHARS ? `${full.slice(0, PLACE_CHARS - 2)}..` : full;
  const dist = r.distance >= 0 && r.online ? `${String(Math.round(r.distance))} m` : '-';
  return [r.name, String(r.level), r.className, place, dist];
}

/** The selected bot's line. */
export function infoLine(r: BotRowView | undefined): string {
  if (!r) return 'Select a bot, then an order.';
  const parts = [`${r.name}: a ${r.kind} ${r.className}, level ${String(r.level)}`];
  parts.push(r.online ? 'online' : 'out of sight');
  if (r.inParty) parts.push('in a party');
  if (r.friend) parts.push('your friend');
  if (r.partyMin > 0) parts.push(`${String(r.partyMin)} min together`);
  return parts.join(' - ');
}

export class WndPlayerbots extends WndNeuz {
  readonly appId = APP_PLAYERBOTS;
  readonly #deps: PlayerbotsDeps;
  readonly #radios: Button[] = [];
  #rects: RectLayer | null = null;
  #texts: TextLayer | null = null;
  #rows: readonly BotRowView[] = [];
  #scope = 0;
  #top = 0;
  #selected: string | null = null;
  #note = '';

  constructor(deps: PlayerbotsDeps) {
    super();
    this.#deps = deps;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    SCOPES.forEach((s, i) => {
      const x = X + i * 80;
      const b = this.createControl<Button>(
        WTYPE_BUTTON,
        ID_RADIO + i,
        { l: x, t: 6, r: x + 76, b: 22 },
        WBS_RADIO,
      );
      b.setTitle(s.label);
      if (i === 0) b.setGroup(true);
      b.setCheck(s.scope === this.#scope);
      this.#radios.push(b);
    });
    const list = { l: 0, t: 0, r: LIST_W + 2 * X, b: NOTE_Y + 20 };
    this.#rects = this.addControl(new RectLayer(), ID_ROWS, list);
    this.#texts = this.addControl(new TextLayer(), ID_TEXT, list);
    ORDERS.forEach((o, i) => {
      const x = X + (i % 6) * (BUTTON_W + 4);
      const y = BUTTON_Y + Math.floor(i / 6) * (BUTTON_H + 4);
      const b = this.createControl<Button>(WTYPE_BUTTON, ID_ORDER + i, {
        l: x,
        t: y,
        r: x + BUTTON_W,
        b: y + BUTTON_H,
      });
      b.setTitle(o.label);
    });
    this.moveParentCenter();
    this.#paint();
    this.#deps.ask(this.#scope);
  }

  /** The list shown (a `BotListNtf`): a list of another scope than the window's is ignored. */
  setList(scope: number, rows: readonly BotRowView[], note: string): void {
    if (scope !== this.#scope) return;
    this.#rows = rows;
    if (note !== '') this.#note = note;
    this.#top = Math.min(this.#top, Math.max(0, rows.length - VISIBLE));
    this.#paint();
  }

  /** Selects a bot by name (the player menu's "Playerbot"), switching to the online list when needed. */
  select(name: string): void {
    this.#selected = name;
    if (!this.#rows.some((r) => r.name === name)) this.#setScope(1);
    this.#paint();
  }

  get scope(): number {
    return this.#scope;
  }

  get selected(): string | null {
    return this.#selected;
  }

  get rows(): readonly BotRowView[] {
    return this.#rows;
  }

  #setScope(scope: number): void {
    this.#scope = scope;
    this.#top = 0;
    this.#radios.forEach((b, i) => {
      b.setCheck(SCOPES[i]?.scope === scope);
    });
    this.#deps.ask(scope);
  }

  /** Runs the order button `i` for the selected bot. */
  order(i: number): void {
    const o = ORDERS[i];
    if (!o) return;
    if (o.words === '#refresh') {
      this.#deps.ask(this.#scope);
      return;
    }
    const name = this.#selected;
    if (name === null) {
      this.#note = 'Select a bot first.';
      this.#paint();
      return;
    }
    if (o.words === '#friend') {
      this.#deps.addFriend(name);
      this.#note = `Friend request sent to ${name}.`;
      this.#paint();
      return;
    }
    if (o.words === '#whisper') {
      this.#deps.whisper(name);
      return;
    }
    this.#deps.ask(this.#scope, { bots: [name], words: o.words });
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if (msg === Wnm.CLICKED && id >= ID_RADIO && id < ID_RADIO + SCOPES.length) {
      const s = SCOPES[id - ID_RADIO];
      if (s) this.#setScope(s.scope);
      return true;
    }
    if (msg === Wnm.CLICKED && id >= ID_ORDER && id < ID_ORDER + ORDERS.length) {
      this.order(id - ID_ORDER);
      return true;
    }
    return super.onChildNotify(msg, id, src);
  }

  override onLButtonDown(pt: Point): void {
    const row = Math.floor((pt.y - ROW_Y) / PITCH);
    if (pt.y < ROW_Y || row < 0 || row >= VISIBLE) return;
    const r = this.#rows[this.#top + row];
    if (!r) return;
    this.#selected = r.name;
    this.#paint();
  }

  override onMouseWheel(notches: number): void {
    const last = Math.max(0, this.#rows.length - VISIBLE);
    this.#top = Math.min(last, Math.max(0, this.#top - Math.sign(notches) * 3));
    this.#paint();
  }

  #paint(): void {
    const texts: TextItem[] = [];
    const rects: RectEntry[] = [];
    const head = ['Name', 'Lv', 'Class', 'Place', 'Away'];
    COLS.forEach((x, i) => {
      texts.push({ x: X + x, y: HEAD_Y, text: head[i] ?? '', color: BLACK });
    });
    rects.push({
      key: 'frame',
      x: X - 2,
      y: ROW_Y - 2,
      w: LIST_W + 4,
      h: VISIBLE * PITCH + 4,
      fill: 'rgba(255, 255, 255, 0.35)',
      outline: { color: 'rgba(0, 0, 0, 0.45)', width: 1 },
    });
    this.#rows.slice(this.#top, this.#top + VISIBLE).forEach((r, i) => {
      const y = ROW_Y + i * PITCH;
      if (r.name === this.#selected)
        rects.push({
          key: `sel${r.name}`,
          x: X - 1,
          y: y - 1,
          w: LIST_W + 2,
          h: PITCH,
          fill: 'rgba(255, 220, 80, 0.55)',
        });
      const color = !r.online ? GREY : r.friend ? BLUE : r.inParty ? GREEN : BLACK;
      rowTexts(r).forEach((t, c) => {
        texts.push({ x: X + (COLS[c] ?? 0), y: y + 2, text: t, color });
      });
    });
    if (this.#rows.length === 0)
      texts.push({ x: X + 4, y: ROW_Y + 4, text: 'No bots in this list.', color: GREY });
    if (this.#rows.length > VISIBLE)
      texts.push({
        x: X + 4 * 80 + 8,
        y: 8,
        text: `${String(this.#top + 1)}-${String(Math.min(this.#rows.length, this.#top + VISIBLE))} / ${String(this.#rows.length)}`,
        color: GREY,
      });
    const sel = this.#rows.find((r) => r.name === this.#selected);
    const info =
      sel || this.#selected === null ? infoLine(sel) : `${this.#selected} (not in this list)`;
    texts.push({ x: X, y: INFO_Y, text: info, color: BLACK });
    texts.push({ x: X, y: NOTE_Y, text: this.#note, color: BLUE });
    this.#rects?.setEntries(rects);
    this.#texts?.setItems(texts);
  }
}
