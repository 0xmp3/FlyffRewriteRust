// Ours, not upstream's (ported from the old line, 2026-12-14). The event recorder of the agent harness (tools/agent; `window.__flyffDebug.agent.events()`, `?e2e=1` pages only). It writes down what
// happens on the page, one line per event with a time and a running number, so that a harness command can wait for its effect and report
// what it caused, and a failure can show the last events without a screenshot:
//
//   send / recv   the messages (without the steady streams of movement, time and other movers' fights)
//   window        a window opened or closed (a message box with its text), the window that has the focus
//   screen        the state of the client (Login, InGame, ...)
//   target        the focused object          self   hp, mp, fp, level, exp, pxp, gold, points, mode, party, death, world, teleports
//   item          the bag and the equipment, by item id
//   chat / hud    the new chat lines, centre messages and captions          error  uncaught errors
//
// Messages and errors come in at once, the rest is compared once per frame. Reading never changes the client.

import { toJson } from '@bufbuild/protobuf';
import type { ClientContext } from '../../app/context';
import { fullUi } from '../../features/common/module';
import { ServerMsgSchema } from '../../gen/proto/flyff/v1/envelope_pb';
import type { InputInstance } from '../../input/input';
import { envelopeJson } from '../../net/sender';
import { WINDOW_CATALOG } from '../../ui/catalog';
import { agentTap } from './tap';

export interface AgentEvent {
  readonly seq: number;
  /** `performance.now()`. */
  readonly t: number;
  readonly kind: string;
  readonly text: string;
}

const MAX_EVENTS = 4000;
const MAX_TEXT = 180;
/** A jump of the own position within one frame that is no walk. */
const JUMP_M = 8;

/** The steady streams: they say nothing about the effect of a command. */
const NOISE =
  /^(playerMoveState|destPos|setDestObj|moverState|moverKeyframe|motion|serverTime|destAngle|setMovePattern|setPos$|ping|pong|clientStats|moverCorr|angle|spawn(Npc|Item|Ctrl)|despawn|updateTarget|environment|setPointParam)/;
const clip = (s: string): string => (s.length > MAX_TEXT ? `${s.slice(0, MAX_TEXT)}...` : s);

const APP_NAMES = new Map(Object.values(WINDOW_CATALOG).map((e) => [e.id, e.name]));
/** `APP_PARTY` for a window id (`app 12` without a layout name). */
export const appName = (id: number): string => APP_NAMES.get(id) ?? `app ${String(id)}`;

interface StoreLike {
  getState(): unknown;
}

export class AgentRecorder {
  readonly #ctx: ClientContext;
  readonly #events: AgentEvent[] = [];
  #seq = 0;
  #screen = '';
  #windows = new Map<string, string>();
  /** Windows that opened in the last frames: the text is read when their DOM is there. */
  #opening = new Map<string, number>();
  #focusWnd = '';
  #target: number | null = null;
  #self: Record<string, string | number | boolean> = {};
  #pos: readonly [number, number, number] | null = null;
  #lastChat: unknown = null;
  #hud: ReadonlySet<string> = new Set();
  #inventory: unknown = null;
  #items = new Map<string, number>();

  constructor(ctx: ClientContext) {
    this.#ctx = ctx;
  }

  start(): void {
    agentTap.onSend = (msg) => {
      const name = msg.case ?? '';
      if (NOISE.test(name)) return;
      const json = envelopeJson(msg) as Record<string, unknown>;
      this.add('send', `${name} ${JSON.stringify(json[name] ?? json)}`);
    };
    agentTap.onBatch = (batch) => {
      const self = this.#ctx.stores.selfStore.getState().objId;
      for (const m of batch.msgs) {
        const name = m.msg.case ?? '';
        const own = m.objId === 0 || m.objId === self;
        if (NOISE.test(name) || !(own || m.objId === this.#target)) continue;
        const json = toJson(ServerMsgSchema, m) as Record<string, unknown>;
        this.add('recv', `${name}${own ? '' : ' (target)'} ${JSON.stringify(json[name] ?? json)}`);
      }
    };
    window.addEventListener('error', (e) => {
      this.add('error', e.message);
    });
    window.addEventListener('unhandledrejection', (e) => {
      this.add('error', `unhandled: ${String(e.reason)}`);
    });
    const frame = (): void => {
      try {
        this.#compare();
      } catch (e) {
        this.add('error', `recorder: ${String(e)}`);
      }
      requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  }

  add(kind: string, text: string): void {
    this.#seq += 1;
    this.#events.push({ seq: this.#seq, t: Math.round(performance.now()), kind, text: clip(text) });
    if (this.#events.length > MAX_EVENTS) this.#events.splice(0, MAX_EVENTS / 4);
  }

  get seq(): number {
    return this.#seq;
  }

  /** The events after `since`, oldest first. */
  list(since = 0): AgentEvent[] {
    return this.#events.filter((e) => e.seq > since).map((e) => ({ ...e }));
  }

  // ---- what changed since the last frame --------------------------------------------------------------------------------------------

  #compare(): void {
    const ctx = this.#ctx;
    const screen = ctx.machine.screen.s;
    if (screen !== this.#screen) {
      this.add('screen', `${this.#screen || 'start'} -> ${screen}`);
      this.#screen = screen;
    }
    this.#compareWindows();
    const target = (ctx.input as Partial<InputInstance>).targeting?.focus() ?? null;
    if (target !== this.#target) {
      this.add('target', target === null ? 'none' : `${String(target)} ${this.#nameOf(target)}`);
      this.#target = target;
    }
    this.#compareSelf();
    this.#compareItems();
    this.#compareLines();
  }

  #nameOf(id: number): string {
    return this.#ctx.probe.entities().find((e) => e.objId === id)?.name ?? '';
  }

  #compareWindows(): void {
    const wm = fullUi(this.#ctx)?.wm;
    if (!wm) return;
    const now = new Map<string, string>();
    let focus = '';
    for (const r of wm.rects()) {
      if (!r.visible) continue;
      const key = `${String(r.app)}/${r.key}`;
      now.set(key, appName(r.app));
      if (r.focused) focus = key;
      if (!this.#windows.has(key)) this.#opening.set(key, 0);
    }
    for (const [key, frames] of this.#opening) {
      if (!now.has(key)) {
        this.#opening.delete(key);
        continue;
      }
      // a few frames for React to mount it
      const el = [...document.querySelectorAll<HTMLElement>('.wnd')].find(
        (w) => w.dataset['app'] === key.split('/')[0] && w.dataset['visible'] !== 'false',
      );
      if (!el && frames < 5) {
        this.#opening.set(key, frames + 1);
        continue;
      }
      this.#opening.delete(key);
      const title = el?.getAttribute('aria-label') ?? '';
      const named = el?.querySelector('.ctrl[data-name]:not([data-name=""])') != null;
      const text = named
        ? ''
        : (el?.innerText ?? '').replace(title, '').replace(/\s+/g, ' ').trim();
      this.add(
        'window',
        `opened ${now.get(key) ?? key} "${title}"${text === '' ? '' : `: ${text}`}`,
      );
    }
    for (const [key, name] of this.#windows)
      if (!now.has(key)) this.add('window', `closed ${name}`);
    this.#windows = now;
    if (focus !== this.#focusWnd) {
      this.#focusWnd = focus;
      this.add('focus', focus === '' ? 'the world' : (now.get(focus) ?? focus));
    }
  }

  #compareSelf(): void {
    const s = this.#ctx.stores.selfStore.getState();
    const next: Record<string, string | number | boolean> = {
      name: s.name,
      level: s.level,
      job: s.job,
      hp: s.hp,
      mp: s.mp,
      fp: s.fp,
      exp: s.expPercentX100,
      gold: s.gold,
      statPoints: s.statPoints,
      str: s.base.str,
      sta: s.base.sta,
      dex: s.base.dex,
      int: s.base.int,
      mode: s.modeFlags,
      partyId: s.partyId,
      world: s.worldId,
      dead: s.dead,
      pkValue: s.pk.value,
      pkPropensity: s.pk.propensity,
      fame: s.fame,
    };
    for (const [k, v] of Object.entries(next)) {
      const old = this.#self[k];
      if (old !== undefined && old !== v) this.add('self', `${k} ${String(old)} -> ${String(v)}`);
    }
    this.#self = next;
    const pos = this.#ctx.probe.self()?.pos ?? null;
    const was = this.#pos;
    if (pos && was && Math.hypot(pos[0] - was[0], pos[2] - was[2]) > JUMP_M)
      this.add('self', `jumped to ${pos.map((v) => Math.round(v)).join(' ')}`);
    this.#pos = pos;
  }

  #compareItems(): void {
    const store = this.#ctx.stores.registry.get('inventory') as StoreLike | undefined;
    const state = store?.getState() as
      { container?: { items?: readonly ({ itemId: number; num: number } | null)[] } } | undefined;
    if (state === this.#inventory) return;
    this.#inventory = state;
    const now = new Map<string, number>();
    for (const it of state?.container?.items ?? []) {
      if (!it) continue;
      const k = String(it.itemId);
      now.set(k, (now.get(k) ?? 0) + it.num);
    }
    const had = this.#items;
    this.#items = now;
    // the first fill of a login is no news
    if (had.size === 0) return;
    for (const k of new Set([...had.keys(), ...now.keys()])) {
      const d = (now.get(k) ?? 0) - (had.get(k) ?? 0);
      if (d === 0) continue;
      const name = this.#ctx.data?.item(Number(k))?.name ?? '';
      this.add('item', `${d > 0 ? '+' : ''}${String(d)} ${name} (${k})`);
    }
  }

  #compareLines(): void {
    const log = fullUi(this.#ctx)?.chat.router.log.all() ?? [];
    const from = this.#lastChat === null ? -1 : log.lastIndexOf(this.#lastChat as never);
    // the remembered line fell out of the ring: only the newest one is certain to be new
    const start = this.#lastChat !== null && from < 0 ? log.length - 1 : from + 1;
    for (const l of log.slice(Math.max(0, start))) this.add('chat', l.text.replace(/\s+/g, ' '));
    this.#lastChat = log.at(-1) ?? this.#lastChat;
    const features = (this.#ctx.probe as unknown as { features?: Record<string, () => unknown> })
      .features;
    const hud = features?.['hudMessages']?.() as
      { centre: readonly string[]; captions: readonly string[] } | undefined;
    const now = new Set([...(hud?.centre ?? []), ...(hud?.captions ?? [])]);
    for (const text of now) if (!this.#hud.has(text)) this.add('hud', text);
    this.#hud = now;
  }
}
