// The editor page's 3D world: the game client's own data and renderer, without a session. The same boot steps as the
// game (`app/boot.ts` B1-B5: bootstrap, the two manifests, the wasm module, the decode workers, the bundles) and the same
// renderer wiring as `app/renderHost.ts` (texture loader over the pool, lands and models through the asset manager, the
// world registry of the `terrain` and `models` bundles); no socket, no sim, no movers, no effects, no overlay.
//
// The game data comes from the running game server of the profile (Vite proxies `/res`, `/data`, `/api/bootstrap` to it,
// as for the game). Edits never go there: they go to the editor program (`api.ts`).

import { fetchBootstrap } from '../auth/api';
import { normalizeResourcePath } from '../assets/paths';
import { AssetError } from '../assets/errors';
import { parseFeatures, readBootstrap } from '../app/bootstrap';
import { probeCapabilities, workerCount } from '../app/capabilities';
import { createContext, type ClientContext } from '../app/context';
import { ClientDataIndex } from '../data';
import { describeWorld } from '../game/world/describe';
import { PROTO_HASH } from '../gen/proto/proto_hash';
import { log } from '../platform/log';
import type { WorldRenderer } from '../render';
import type { WorldRenderDesc } from '../render/types';
import { ensureWasm } from '../wasm/loader';
import { Prio } from '../workers/priority';
import { WorkerPool } from '../workers/pool';

export interface EditorWorld {
  readonly ctx: ClientContext;
  readonly renderer: WorldRenderer;
  /** Shows world `worldId` (an id of the `worlds` bundle); `null` when the client data does not know it. */
  show(worldId: number): WorldRenderDesc | null;
  /** The bilinear terrain height of the resident lands (0 where no land is loaded yet). */
  height(x: number, z: number): number;
}

async function json(url: string): Promise<unknown> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`GET ${url}: HTTP ${String(res.status)}`);
  return res.json();
}

/** Boots the client data and the renderer on `canvas`; `status` reports the steps. */
export async function startWorld(
  canvas: HTMLCanvasElement,
  status: (text: string) => void,
): Promise<EditorWorld> {
  const caps = probeCapabilities();
  const ctx = createContext({
    build: { id: __FLYFF_BUILD_ID__, protoHash: PROTO_HASH, dev: import.meta.env.DEV },
    log,
    caps,
  });
  const wasmP = ensureWasm();
  status('asking the game server (/api/bootstrap)...');
  let bootstrap;
  try {
    bootstrap = readBootstrap(await fetchBootstrap());
  } catch (e) {
    throw new Error(
      `the game server does not answer (${e instanceof Error ? e.message : String(e)}): start the profile's server first`,
      { cause: e },
    );
  }
  ctx.bootstrap = bootstrap;
  ctx.features = parseFeatures(bootstrap.features).config;
  status('loading the manifests...');
  const [, assetManifest] = await Promise.all([
    ctx.bundles.loadManifest(bootstrap.bundleManifestUrl),
    json(bootstrap.assetManifestUrl),
  ]);
  ctx.assetLayer.source.setAssetManifest(
    assetManifest as Parameters<typeof ctx.assetLayer.source.setAssetManifest>[0],
  );
  status('starting the decoders...');
  const wasm = await wasmP;
  ctx.wasm = wasm.api;
  const { pool } = await WorkerPool.create(workerCount(caps), wasm.module, undefined, {
    s3tc: caps.s3tc !== false,
  });
  ctx.workers = pool;
  status('loading the client data...');
  await ctx.bundles.loadPreLogin();
  await ctx.bundles.onLoggedIn();
  ctx.data = new ClientDataIndex(ctx.bundles);
  const [terrain, models] = await Promise.all([
    ctx.bundles.ensure('terrain', Prio.Critical),
    ctx.bundles.ensure('models', Prio.Critical),
    ctx.bundles.ensure('worlds', Prio.Critical),
  ]);
  ctx.assets.startSweeper();

  status('starting the renderer...');
  const [render, quality, managerPorts, ports, textures] = await Promise.all([
    import('../render'),
    import('../render/quality'),
    import('../render/world/managerPorts'),
    import('../render/world/ports'),
    import('../render/gl/textures'),
  ]);
  const fetchTexture = async (
    path: string,
    prio: Prio,
    signal: AbortSignal | undefined,
  ): Promise<ArrayBuffer> => {
    const normal = normalizeResourcePath(path) ?? path;
    try {
      return await ctx.assets.fetchBytes(
        { ns: 'res', path: normal },
        prio,
        signal ? { signal } : {},
      );
    } catch (e) {
      if (e instanceof AssetError && e.missing) throw new textures.TextureNotFoundError(path);
      throw e;
    }
  };
  const renderer = new render.WorldRenderer({
    textureLoader: render.createPoolTextureLoader(pool, {
      fetch: (path, _form, prio, signal) => fetchTexture(path, prio, signal),
    }),
    autoUploads: true,
    onWorldLog: (message) => {
      ctx.log.debug('editor', message);
    },
  });
  const dpr = window.devicePixelRatio;
  // high: the editor wants to see far; blob shadows only (no projected map) and no weather
  await renderer.init(
    canvas,
    { ...quality.tierPreset('high', dpr), shadow: 2, weatherEffect: false },
    ctx.features,
  );
  const mp = managerPorts.createManagerPorts(ctx.assets);
  renderer.setWorldAssets({
    lands: mp.lands,
    models: mp.models,
    registry: ports.createWorldRegistry(terrain, models),
  });
  return {
    ctx,
    renderer,
    show(worldId) {
      const d = describeWorld(ctx, worldId);
      if (!d) return null;
      renderer.setWorld(d.render);
      return d.render;
    },
    height(x, z) {
      return renderer.worldScene?.terrain.field.heightAt(x, z) ?? 0;
    },
  };
}
