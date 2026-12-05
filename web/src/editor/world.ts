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
import { landDecodeOptions } from '../render/assetTypes';
import { editorCut } from '../render/gl/materials/modelShader';
import type { LandSource } from '../render/world/ports';
import { Prio } from '../workers/priority';
import { WorkerPool } from '../workers/pool';

export interface EditorWorld {
  readonly ctx: ClientContext;
  readonly renderer: WorldRenderer;
  /** The terrain textures of `Terrain.inc` (the client's `terrain` bundle): what the paint brush can use. */
  readonly textures: readonly {
    readonly id: number;
    readonly file: string;
    readonly folder: string;
  }[];
  /** Shows world `worldId` (an id of the `worlds` bundle); `null` when the client data does not know it. */
  show(worldId: number): WorldRenderDesc | null;
  /**
   * Loads the world again from the editor program's files (the lands: terrain, layers and static objects), so a
   * saved edit shows without a game server restart.
   */
  reload(): void;
  /** The bilinear terrain height of the resident lands (0 where no land is loaded yet). */
  height(x: number, z: number): number;
}

/** `v6` or `v15`: the profile of the game server the page runs against (v6 sets game_version 6). */
function profileOf(ctx: ClientContext): string {
  return ctx.features.gameplay.game_version === 6 ? 'v6' : 'v15';
}

async function json(url: string): Promise<unknown> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`GET ${url}: HTTP ${String(res.status)}`);
  return res.json();
}

/**
 * The client without a session: bootstrap, manifests, wasm, the decode workers and the bundles (`app/boot.ts` B1-B5),
 * from the running game server of the profile. The 3D editor and the data page start from it.
 */
export async function bootClient(
  status: (text: string) => void,
): Promise<{ ctx: ClientContext; pool: WorkerPool; caps: ReturnType<typeof probeCapabilities> }> {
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
  ctx.assets.startSweeper();
  return { ctx, pool, caps };
}

/** Boots the client data and the renderer on `canvas`; `status` reports the steps. */
export async function startWorld(
  canvas: HTMLCanvasElement,
  status: (text: string) => void,
): Promise<EditorWorld> {
  const { ctx, pool } = await bootClient(status);
  const [terrain, models] = await Promise.all([
    ctx.bundles.ensure('terrain', Prio.Critical),
    ctx.bundles.ensure('models', Prio.Critical),
    ctx.bundles.ensure('worlds', Prio.Critical),
  ]);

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
  // the page's height cut (`hiding.ts`): every model material made from here on carries it
  editorCut.on = true;
  // high: the editor wants to see far; blob shadows only (no projected map) and no weather
  await renderer.init(
    canvas,
    { ...quality.tierPreset('high', dpr), shadow: 2, weatherEffect: false },
    ctx.features,
  );
  const mp = managerPorts.createManagerPorts(ctx.assets);
  // The lands come from the editor program (`/editor-file/<path>`: the editor layer over the data), never from a
  // cache, so a saved edit is what the next load reads; decoded on the same worker pool as the game's.
  const lands: LandSource = {
    async load(req) {
      const path = ports.landPath(req.folder, req.x, req.z);
      const res = await fetch(`/editor-file/${path}?profile=${profileOf(ctx)}`, {
        cache: 'no-store',
        ...(req.signal ? { signal: req.signal } : {}),
      });
      if (res.status === 404) throw new ports.AssetNotFoundError(path);
      if (!res.ok) throw new Error(`${path}: HTTP ${String(res.status)}`);
      const opts = landDecodeOptions(path, req.mpu);
      if (!opts) throw new Error(`${path}: not a land file name`);
      const out = await pool.run({
        kind: 'lnd',
        bytes: await res.arrayBuffer(),
        opts,
        prio: req.prio,
        distance: req.distance,
      });
      if (!out.blob) throw new Error(`${path}: the lnd decoder returned no data`);
      return { meta: out.meta, blob: new Uint8Array(out.blob) };
    },
  };
  renderer.setWorldAssets({
    lands,
    models: mp.models,
    registry: ports.createWorldRegistry(terrain, models),
  });
  let shown: WorldRenderDesc | null = null;
  return {
    ctx,
    renderer,
    textures: terrain.textures
      .filter((t) => t.file !== '')
      .map((t) => ({ id: t.id, file: t.file, folder: t.folder }))
      .sort((a, b) => a.id - b.id),
    show(worldId) {
      const d = describeWorld(ctx, worldId);
      if (!d) return null;
      shown = d.render;
      renderer.setWorld(d.render);
      return d.render;
    },
    reload() {
      if (!shown) return;
      renderer.setWorld(null);
      renderer.setWorld(shown);
    },
    height(x, z) {
      return renderer.worldScene?.terrain.field.heightAt(x, z) ?? 0;
    },
  };
}
