// `window.__flyffDebug.agent` (fork-only, tools/agent): read access to every store of the registry, so an agent harness can read game
// state (base stats, gold, inventory, quests, ...) as JSON instead of from pixels. Like the rest of the probe it returns COPIES and
// never mutates client state. Installed only in dev builds or on `?e2e=1` pages.

import { create } from '@bufbuild/protobuf';
import { createInventorySenders } from '../../features/inventory/senders';
import { playSfx } from './sfx';
import { UseSkillReqSchema } from '../../gen/proto/flyff/v1/skill_pb';
import type { ClientContext } from '../../app/context';
import type { UiApi } from '../../ui';
import { WINDOW_CATALOG } from '../../ui/catalog';
import { openApplet } from '../../ui/wm/applets';
import { aimControl, aimEntity, hitAt } from './hit';
import { AgentRecorder } from './recorder';
import { staticsNear } from './statics';
import type { InputInstance } from '../../input/input';
import { e2eEnabled } from '../../debug/probe';

function copy(v: unknown): unknown {
  try {
    return structuredClone(v);
  } catch {
    // a store holding functions or class instances: a JSON round trip keeps the plain data
    return JSON.parse(
      JSON.stringify(v, (_k, x: unknown): unknown =>
        x instanceof Map
          ? Object.fromEntries(x as Map<string, unknown>)
          : x instanceof Set
            ? ([...(x as Set<unknown>)] as unknown)
            : x,
      ),
    ) as unknown;
  }
}

export function installAgentProbe(ctx: ClientContext, enabled: boolean): void {
  if (!enabled) return;
  const registry = ctx.stores.registry;
  // only on the pages of the harness: a page somebody plays on records nothing
  const recorder = e2eEnabled(location.search) ? new AgentRecorder(ctx) : null;
  recorder?.start();
  ctx.probe.extend('agent', {
    /** The names of all registered stores. */
    stores: () => [...registry.names()],
    /** A copy of one store's state (`undefined` for an unknown name). */
    store: (name: string) => {
      const s = registry.get(name);
      return s ? copy(s.getState()) : undefined;
    },
    /** The recorded events after `since` (`agentRecorder.ts`), and the number of the last one. */
    events: (since?: number) => recorder?.list(since) ?? [],
    seq: () => recorder?.seq ?? 0,
    /** What a press at this point of the page would hit. */
    hit: (x: number, y: number) => hitAt(ctx, x, y),
    /** A point that really hits the entity or the control, or what is in the way. */
    aimEntity: (id: number) => aimEntity(ctx, id),
    aimControl: (name: string, app?: number) => aimControl(ctx, name, app),
    /**
     * Opens a window the way the start menu and the hotkeys do (`openApplet`: the applet registry, so the window's controller runs),
     * by APP name (`APP_OPTIONEX`) or id. `false` when the UI is not up or the name is unknown.
     */
    /**
     * Walks like a ground click does: the input layer's own destination command (`commands.setDestPos`, LH metres). `false` while the
     * input layer is not up. The harness's `walkto` drives it in legs.
     */
    /** Static objects (bridge, lamp, sign... by model file) within `r` m of (x, z), LH; `grep` filters the model name. */
    statics: (x: number, z: number, r = 30, grep?: string) => staticsNear(x, z, r, grep),
    /** Uses (equips, drinks...) the bag item with object id `objId`, as a double click sends it (`SendDoUseItem`, no target). */
    useItem: (objId: number) => {
      createInventorySenders(ctx).doUseItem(objId, -1, -1);
    },
    /**
     * Wears the bag item `objId` (`SendDoEquip(item, -1)`), or takes a worn one off: then `part` must be its own part (its object id
     * minus the bag size, e.g. 172 - 168 = 4); the server ignores -1 for a worn item.
     */
    equip: (objId: number, part = -1) => {
      createInventorySenders(ctx).doEquip(objId, part);
    },
    /** Casts the skill in `slot` (`features.skillTree().skills[].index`) on `target`, as a skill key sends it (`SendUseSkill`). */
    useSkill: (slot: number, target: number) => {
      ctx.net.sender.send({
        case: 'useSkillReq',
        value: create(UseSkillReqSchema, { slot, target }),
      });
    },
    /** Plays effect `xi` (an `XI_*` id) on the own character, as a buff would; the handle or null. */
    sfx: (xi: number) => {
      const id = ctx.stores.selfStore.getState().objId;
      return id === 0 ? null : playSfx(xi, id);
    },
    walkTo: (x: number, y: number, z: number): boolean => {
      const input = ctx.input as Partial<InputInstance>;
      if (!input.core) return false;
      input.core.commands.setDestPos([x, y, z], true);
      return true;
    },
    openApplet: (app: string | number): boolean => {
      const ui = ctx.ui as Partial<UiApi> | null;
      const id = typeof app === 'number' ? app : WINDOW_CATALOG[app]?.id;
      if (!ui?.wm || id === undefined) return false;
      openApplet(ui.wm, ui.wm.applets, id);
      return true;
    },
  });
}
