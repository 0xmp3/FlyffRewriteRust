// The `options` feature module (Plan/45 §27, milestone 8; task ui-options, WP-UI-64/65, WP-CFEAT-47): the options registry with the
// shipped groups, the projection to `ui.optionWindows`, the probe, and the effects that no other feature supplies (`showAllDamage`).
//
// Sibling tasks add ONE registration line each below the shipped groups (`extend` of an unknown group throws, so they come AFTER them):
//   audio-options  `registerAudioExtras(registry)`      (groups/audioExtras.ts)
//   ui-help-gm     `registerGmTools(ctx)`                (advanced.tools)
//   render-tiers   `registerRenderExtras(ctx)`           (groups/renderExtras.ts)

import type { ClientContext } from '../../app/context';
import { APP_OPTIONEX } from '../../gen/defs/resdata';
import { TID_GAME_GAME_RESETTING } from '../../gen/defs/text';
import { combatRuntime } from '../../game/combat/runtime';
import { CHATSTY } from '../../ui/chat/styles';
import { type FeatureContext, type FeatureModule, fullUi } from '../common/module';
import { addProbeMember } from '../common/probe';
import { MODE_OPTION_DONT_RENDER_MASK } from '../inventory/view';
import { inventoryOf } from '../inventory/window/inventoryModule';
import { advancedGroups } from './groups/advanced';
import { registerAudioExtras } from './groups/audioExtras';
import { registerRenderExtras } from './groups/renderExtras';
import { registerGmTools } from '../gm/optionsTools';
import { installOursGraphics } from '../../ours/graphics'; // ours: Phase 4b graphics upgrades
import { gameGroups } from './groups/game';
import { secondaryGroups } from './groups/secondary';
import { videoGroups } from './groups/video';
import { projectRows, registryPorts } from './project';
import { type OptionControl, type OptionsRegistry, optionsRegistryOf } from './registry';
import { defineOptionsStore, type OptionsStore } from './store';

/** The public face of the options feature of a context. */
export interface OptionsFeature {
  readonly registry: OptionsRegistry;
  readonly store: OptionsStore;
}

const features = new WeakMap<ClientContext, OptionsFeature>();

/** The options feature of a context; `undefined` before the module registered. */
export function optionsOf(ctx: ClientContext): OptionsFeature | undefined {
  return features.get(ctx);
}

export const optionsModule: FeatureModule = {
  id: 'options',
  milestone: 8,
  register(fc) {
    registerOptions(fc);
  },
};

/** Prints an advisory line to the chat box (`CHATSTY.SYSTEM`, ruling R32); without a chat object it goes to the log. */
export function adviseLine(ctx: ClientContext, text: string): void {
  const chat = (ctx.ui as { chat?: { putString?: (...a: unknown[]) => void } } | null)?.chat;
  if (typeof chat?.putString === 'function') chat.putString(text, null, 0xffffff00, CHATSTY.SYSTEM);
  else ctx.log.info('options', text);
}

export function registerOptions(fc: FeatureContext): OptionsFeature {
  const ctx = fc.app;
  const store = defineOptionsStore(ctx.stores.registry);
  const registry = optionsRegistryOf(ctx);

  // ---- the shipped groups ---------------------------------------------------------------------------------------------------
  for (const g of [...videoGroups(), ...gameGroups(), ...secondaryGroups(), ...advancedGroups()]) {
    registry.register(g);
  }
  // sibling registrations (audio-options, ui-help-gm, render-tiers) go below this line, one each
  // ---- audio-options (task audio-options, WP-AUDIO-14): the status row and the report button of `advanced.audio`
  registerAudioExtras(registry);
  // ---- render-tiers (task render-tiers, WP-REND-35): the recommendation row and the button of `advanced.render`
  registerRenderExtras(ctx);
  // ---- ui-help-gm (task ui-help-gm, WP-UI-67): the font-editor button of `advanced.tools`
  registerGmTools(ctx);
  installOursGraphics(ctx); // ours: the graphics upgrades group of Advanced (web/src/ours/graphics)

  // ---- effects --------------------------------------------------------------------------------------------------------------
  // `game.damageRender` -> the combat display gate (`handlers.ts` reads `hooks.showAllDamage`)
  combatRuntime(ctx).hooks.showAllDamage = () => store.getState().game.damageRender;

  // ---- the windows ----------------------------------------------------------------------------------------------------------
  const text = (tid: number): string => ctx.data?.text(tid) ?? '';
  const after = (c: OptionControl): void => {
    // the V15 "restart" box (`TID_GAME_GAME_RESETTING`) for a setting that needs a restart; no shipped control does
    if (c.apply === 'restart') adviseLine(ctx, text(TID_GAME_GAME_RESETTING));
  };
  const characterName = (): string => ctx.stores.selfStore.getState().name;
  const ports = registryPorts(registry, text, characterName, after);

  const installed = new WeakSet<object>();
  const ensureUi = (): void => {
    const ui = fullUi(ctx);
    if (!ui || installed.has(ui)) return;
    installed.add(ui);
    ui.optionWindows.setPorts(ports);
    // `WndOption.cpp:861-862`: when the window opens, a stored mask preference that differs from the server's flag is sent once
    ui.wm.onEvent((e) => {
      if (e.type !== 'opened' || e.frame.appId !== APP_OPTIONEX) return;
      const wanted = store.getState().game.viewMask;
      const shown =
        (ctx.stores.selfStore.getState().modeFlags & MODE_OPTION_DONT_RENDER_MASK) === 0;
      if (wanted !== shown) inventoryOf(ctx)?.actions.viewMask(wanted);
    });
  };
  ctx.tickSystems.register('options.ui', ensureUi);
  ctx.machine.subscribe(ensureUi);
  ensureUi();

  // ---- the probe --------------------------------------------------------------------------------------------------------------
  addProbeMember(ctx, 'options', () => {
    const values: Record<string, unknown> = {};
    for (const row of projectRows(registry)) values[row.id] = registry.get(row.id);
    const ui = fullUi(ctx);
    return {
      values,
      version: registry.version,
      groups: registry.groups().map((g) => ({
        id: g.id,
        tab: g.tab,
        controls: g.controls.map((c) => c.id),
      })),
      open: ui?.optionWindows.openFlags() ?? {},
    };
  });
  // the CSS pixel centres a Playwright spec clicks (the UI is scaled and may sit in the middle of the page)
  addProbeMember(ctx, 'optionsPoints', () => {
    const ui = fullUi(ctx);
    if (!ui) return null;
    const scale = ui.scaler.get().scale;
    const root = document.querySelector('[data-testid="ui-root"]')?.getBoundingClientRect();
    const css = (p: { x: number; y: number }): { x: number; y: number } => ({
      x: Math.round((root?.left ?? 0) + p.x * scale),
      y: Math.round((root?.top ?? 0) + p.y * scale),
    });
    const map = <T extends { x: number; y: number }>(rec: Record<string, T>): Record<string, T> =>
      Object.fromEntries(Object.entries(rec).map(([k, v]) => [k, { ...v, ...css(v) }]));
    const p = ui.optionWindows.points();
    return {
      tabs: map(p.tabs as Record<string, { x: number; y: number }>),
      controls: map(p.controls),
      knobs: map(p.knobs),
      rows: Object.fromEntries(
        Object.entries(p.rows).map(([k, v]) => [
          k,
          { ...css(v), ...(v.choices ? { choices: v.choices.map(css) } : {}) },
        ]),
      ),
      checked: p.checked,
      scaleCombo: p.scaleCombo ? css(p.scaleCombo) : null,
      scaleItems: p.scaleItems.map(css),
    };
  });
  addProbeMember(
    ctx,
    'openOptionWindow',
    (app: string) => fullUi(ctx)?.optionWindows.openByName(app) ?? false,
  );

  const feature: OptionsFeature = { registry, store };
  features.set(ctx, feature);
  return feature;
}
