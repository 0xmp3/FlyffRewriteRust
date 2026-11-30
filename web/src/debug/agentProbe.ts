// `window.__flyffDebug.agent` (fork-only, tools/agent): read access to every store of the registry, so an agent harness can read game
// state (base stats, gold, inventory, quests, ...) as JSON instead of from pixels. Like the rest of the probe it returns COPIES and
// never mutates client state. Installed only in dev builds or on `?e2e=1` pages.

import type { ClientContext } from '../app/context';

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
  ctx.probe.extend('agent', {
    /** The names of all registered stores. */
    stores: () => [...registry.names()],
    /** A copy of one store's state (`undefined` for an unknown name). */
    store: (name: string) => {
      const s = registry.get(name);
      return s ? copy(s.getState()) : undefined;
    },
  });
}
