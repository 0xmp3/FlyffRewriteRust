// What a press at a point of the page would hit (fork-only, the agent harness): the window manager's own hit test first, then the world picker,
// as the client does for a real press. `aimEntity` and `aimControl` find a point that really hits the wanted thing, or say what is in the way.

import type { ClientContext } from '../../app/context';
import { fullUi } from '../../features/common/module';
import type { InputInstance } from '../../input/input';
import { appName } from './recorder';

export interface AgentHit {
  readonly at: readonly [number, number];
  /** `ui`: a window takes the press; `entity`: the world picks an object; `ground`: neither; `off`: outside the page. */
  readonly on: 'ui' | 'entity' | 'ground' | 'off';
  /** The window: `APP_*`, its title, the control (`WIDC_*`) and whether a modal window claims everything. */
  readonly app?: string;
  readonly title?: string;
  readonly control?: string;
  readonly modal?: boolean;
  /** The picked object. */
  readonly id?: number;
  readonly name?: string;
  readonly kind?: string;
  /** One line for a person or an error message. */
  readonly what: string;
}

/** A point that hits the wanted thing, or why there is none. */
export type AgentAim =
  | { readonly ok: true; readonly at: readonly [number, number] }
  | { readonly ok: false; readonly why: string; readonly blocker?: AgentHit };

/** The text of a window without named controls (a message box), shortened. */
function textOf(app: number, title: string): string {
  const el = [...document.querySelectorAll<HTMLElement>('.wnd')].find(
    (w) => w.dataset['app'] === String(app) && w.dataset['visible'] !== 'false',
  );
  return (el?.innerText ?? '').replace(title, '').replace(/\s+/g, ' ').trim().slice(0, 100);
}

export function hitAt(ctx: ClientContext, x: number, y: number): AgentHit {
  const at = [Math.round(x), Math.round(y)] as const;
  if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight)
    return { at, on: 'off', what: `${at.join(',')} is outside the page` };
  const ui = fullUi(ctx);
  const root = document.querySelector<HTMLElement>('[data-testid="ui-root"]');
  if (ui && root) {
    const box = root.getBoundingClientRect();
    const scale = ui.scaler.get().scale;
    const pt = { x: Math.round((x - box.left) / scale), y: Math.round((y - box.top) / scale) };
    const hit = ui.wm.hitTest(pt);
    const focused = ui.wm.rects().find((r) => r.focused);
    if (ui.wm.modalOpen() && hit.frame?.appId !== focused?.app) {
      const app = focused?.app ?? 0;
      const title = ui.wm.get(app, focused?.key)?.getTitle() ?? '';
      return {
        at,
        on: 'ui',
        app: appName(app),
        title,
        modal: true,
        what: `the modal window ${appName(app)} "${title}" (${textOf(app, title)}) takes every press`,
      };
    }
    if (hit.frame) {
      const f = hit.frame;
      const name = (hit.target as { name?: unknown }).name;
      const control = typeof name === 'string' && name !== '' ? name : undefined;
      const title = f.getTitle();
      return {
        at,
        on: 'ui',
        app: appName(f.appId),
        title,
        ...(control === undefined ? {} : { control }),
        what: `${appName(f.appId)} "${title}"${control === undefined ? '' : ` ${control}`}`,
      };
    }
  }
  const pick = (ctx.input as Partial<InputInstance>).picker?.pickAt(x, y) ?? null;
  if (pick) {
    const name = ctx.probe.entities().find((e) => e.objId === pick.id)?.name ?? '';
    return {
      at,
      on: 'entity',
      id: pick.id,
      name,
      kind: pick.kind,
      what: `${pick.kind} ${String(pick.id)} ${name}`,
    };
  }
  return { at, on: 'ground', what: 'the ground' };
}

/** The steps of the grid over the drawn rect of an entity, from the middle outwards. */
const GRID = [0.5, 0.35, 0.65, 0.2, 0.8, 0.08, 0.92] as const;

export function aimEntity(ctx: ClientContext, id: number): AgentAim {
  const b = ctx.render?.projectBounds?.(id) ?? null;
  if (!b || b.w <= 0 || b.h <= 0) return { ok: false, why: 'it is not drawn on the screen' };
  let blocker: AgentHit | undefined;
  const order = GRID.flatMap((fy, i) => GRID.map((fx, j) => ({ fx, fy, d: i + j }))).sort(
    (p, q) => p.d - q.d,
  );
  for (const { fx, fy } of order) {
    const x = Math.round(b.x + b.w * fx);
    const y = Math.round(b.y + b.h * fy);
    if (x < 2 || y < 2 || x >= innerWidth - 2 || y >= innerHeight - 2) continue;
    const hit = hitAt(ctx, x, y);
    if (hit.on === 'entity' && hit.id === id) return { ok: true, at: [x, y] };
    if (hit.on === 'ui' || (blocker === undefined && hit.on === 'entity')) blocker ??= hit;
  }
  return blocker
    ? { ok: false, why: `every point of it is covered, first by ${blocker.what}`, blocker }
    : { ok: false, why: 'it is drawn, but the world picker finds it at none of its points' };
}

/**
 * The middle of a control (`WIDC_*`) of a visible window (the topmost one that has it, or the one of `app`). `ok` only when the window manager gives
 * the press to that window; a missing, hidden or disabled control says so and lists what there is.
 */
export function aimControl(ctx: ClientContext, name: string, app?: number): AgentAim {
  const shown = (e: HTMLElement): boolean =>
    e.closest('[data-visible="false"]') === null && e.getBoundingClientRect().width > 0;
  const all = [...document.querySelectorAll<HTMLElement>('.wnd .ctrl[data-name]')].filter(
    (e) => e.dataset['name'] !== '',
  );
  const wndOf = (e: HTMLElement): HTMLElement | null => e.closest<HTMLElement>('.wnd');
  const z = (e: HTMLElement): number => Number(wndOf(e)?.style.zIndex ?? 0);
  const mine = all
    .filter((e) => e.dataset['name'] === name)
    .filter((e) => app === undefined || wndOf(e)?.dataset['app'] === String(app));
  const el = mine
    .filter(shown)
    .sort((a, b) => z(a) - z(b))
    .at(-1);
  if (!el) {
    const windows = [...new Set(all.filter(shown).map(wndOf))].map((w) => {
      const names = all.filter((e) => shown(e) && wndOf(e) === w).map((e) => e.dataset['name']);
      return `${appName(Number(w?.dataset['app']))}: ${[...new Set(names)].slice(0, 30).join(' ')}`;
    });
    const why = mine.length > 0 ? 'exists but is hidden' : 'is in no open window';
    return { ok: false, why: `${name} ${why}; visible controls: ${windows.join(' | ') || 'none'}` };
  }
  const inner = el.querySelector<HTMLElement>(
    '[role=button],[role=checkbox],[role=radio],input,textarea',
  );
  if (
    inner?.getAttribute('aria-disabled') === 'true' ||
    (inner as HTMLInputElement | null)?.disabled
  )
    return { ok: false, why: `${name} is disabled` };
  const r = (inner ?? el).getBoundingClientRect();
  const at = [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2)] as const;
  const hit = hitAt(ctx, at[0], at[1]);
  const want = appName(Number(wndOf(el)?.dataset['app']));
  if (hit.on !== 'ui' || hit.app !== want || hit.modal === true)
    return { ok: false, why: `${name} of ${want} is covered by ${hit.what}`, blocker: hit };
  return { ok: true, at };
}
