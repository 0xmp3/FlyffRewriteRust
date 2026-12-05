// Monster and NPC models in the editor's view (round 3 of the world editor feature plan, `notes/editor-tools.md`).
//
// The game draws movers from its entity table plus the poses the wasm sim writes (`render_view`). The editor page has
// no game sim, so it runs a local one the way the character-select previews do (`SimPreviewHost`): every NPC of the
// `.dyo` and a few monsters per spawn rect are added as local "preview" movers (`ADD_MOVER` kind 4) at their world
// place, playing MTI_STAND. Each frame the page steps that sim, calls `render_view` and hands the reader and an entity
// table of the same ids to the world renderer, whose mover batcher then draws them like the game's.
//
// Fallbacks: a mover whose skeleton or clips are missing is added with skeleton 0 and stands in its default pose (the
// sim's own behaviour). If the local sim cannot start at all, `create` throws and the page keeps its markers.

import type { ClientContext } from '../app/context';
import { createModelProvider } from '../features/charselect/previewHost';
import type { MoverVisualState } from '../game/entities';
import { SimRenderViewReader } from '../game/renderView';
import { npcVisual } from '../game/world/visual';
import { MTI_STAND } from '../gen/defs/neuz';
import { MI_FEMALE, MI_MALE } from '../gen/defs/obj';
import type * as RenderModule from '../render';
import type { WorldRenderer } from '../render';
import { setVisible } from '../render/movers/simCommands';
import type { EntityViewRecord, EntityViewSource } from '../render/types';
import { Prio } from '../workers/priority';

/** One mover to show: a stable id, its prop, its place and look. */
export interface PlacedMover {
  readonly id: number;
  readonly moverIndex: number;
  /** Game world `[x, y, z]`. */
  readonly pos: readonly [number, number, number];
  /** Yaw in degrees (the game's). */
  readonly angle: number;
  readonly scale: number;
  /** An NPC's `character.inc` key (its figure and equipment); empty for a monster. */
  readonly key: string;
}

type Render = typeof RenderModule;

/** The entity table the renderer iterates: one record per shown mover. */
class Entities implements EntityViewSource {
  readonly records = new Map<number, EntityViewRecord>();
  version = 0;

  get(id: number): unknown {
    return this.records.get(id);
  }

  forEach(_kind: 0, fn: (r: EntityViewRecord) => void): void {
    for (const r of this.records.values()) fn(r);
  }
}

export class EditorMovers {
  private readonly entities = new Entities();
  private readonly shown = new Map<number, string>();
  private readonly reader: SimRenderViewReader;
  private acc = 0;
  /** Movers whose skeleton was missing (they stand in the default pose). */
  defaultPose = 0;
  failed = 0;

  private constructor(
    private readonly ctx: ClientContext,
    private readonly render: Render,
    private readonly host: InstanceType<Render['SimPreviewHost']>,
    private readonly registry: InstanceType<Render['VisualRegistry']>,
    memory: () => WebAssembly.Memory,
  ) {
    this.reader = new SimRenderViewReader({
      get buffer() {
        return memory().buffer;
      },
    });
  }

  /** Starts the local sim and attaches the world renderer's movers; throws when that cannot be done. */
  static async create(ctx: ClientContext, renderer: WorldRenderer): Promise<EditorMovers> {
    const [render, motionIndex, skeletonModule, simFactory] = await Promise.all([
      import('../render'),
      import('../render/movers/motionIndex'),
      import('../render/movers/skeleton'),
      import('../wasm/simFactory'),
    ]);
    const [models, items, movers, motions] = await Promise.all([
      ctx.bundles.ensure('models', Prio.Critical),
      ctx.bundles.ensure('items', Prio.Critical),
      ctx.bundles.ensure('movers', Prio.Critical),
      ctx.bundles.ensure('motions', Prio.Critical),
      ctx.bundles.ensure('npcs', Prio.Critical).catch(() => null),
    ]);
    const registry = new render.VisualRegistry(models, items, movers);
    const provider = createModelProvider(ctx, renderer, skeletonModule.buildSkeletonRender);
    const sim = simFactory.createSimWorld();
    const flmt = await ctx.assets.fetchBytes({ ns: 'gen', kind: 'motion-table' }, Prio.Critical);
    sim.load_motion_table(new Uint8Array(flmt));
    const host = new render.SimPreviewHost(
      sim,
      simFactory.simMemory,
      provider,
      motionIndex.buildMotionIndex(motions),
      renderer.device.textureHost,
    );
    renderer.attachMovers({
      registry,
      models: provider,
      sim: {
        setVisible: (id, visible, wantAttach) => {
          sim.apply_commands(setVisible(id, visible, wantAttach));
        },
      },
    });
    return new EditorMovers(ctx, render, host, registry, simFactory.simMemory);
  }

  private visualOf(m: PlacedMover): MoverVisualState {
    const row = m.key === '' ? undefined : this.ctx.data?.npc(m.key);
    const fig = row?.figure ?? null;
    const equip = (row?.equip ?? []).flatMap((itemId) => {
      const part = this.ctx.data?.item(itemId)?.parts;
      return part === undefined ? [] : [{ part, itemId, flag: 0 }];
    });
    const v = npcVisual(
      m.id,
      { index: m.moverIndex } as Parameters<typeof npcVisual>[1],
      undefined,
      m.key === ''
        ? undefined
        : ({
            characterKey: m.key,
            hairMesh: fig?.hair_mesh ?? 0,
            hairColor: fig?.hair_color ?? 0,
            headMesh: fig?.head_mesh ?? 0,
            equip,
            activeAttack: false,
          } as unknown as Parameters<typeof npcVisual>[3]),
      this.ctx.data ?? null,
    );
    v.moverIndex = m.moverIndex;
    v.scale = m.scale;
    return v;
  }

  /** Shows exactly `list` (adds the new ones, removes the ones gone). */
  sync(list: readonly PlacedMover[]): void {
    const want = new Map(list.map((m) => [m.id, m]));
    for (const id of [...this.shown.keys()]) {
      if (!want.has(id)) {
        this.host.removePreview(id);
        this.shown.delete(id);
        this.entities.records.delete(id);
        this.entities.version += 1;
      }
    }
    for (const m of list) {
      const key = `${String(m.moverIndex)}|${m.pos.join(',')}|${String(m.angle)}|${m.key}`;
      const had = this.shown.get(m.id);
      if (had === key) continue;
      if (had !== undefined) this.host.removePreview(m.id);
      this.shown.set(m.id, key);
      const visual = this.visualOf(m);
      const plan = this.render.resolveVisualPlan(visual, this.registry, { activeMover: false });
      const index = plan.ifParts ? (visual.sex === 0 ? MI_MALE : MI_FEMALE) : m.moverIndex;
      this.host
        .addPreview({
          id: m.id,
          moverIndex: index,
          // a missing skeleton: the sim gets skeleton 0 and the mover stands in its default pose
          skeleton: plan.skeleton ?? '',
          pos: m.pos,
          angle: m.angle,
          scale: m.scale,
          motions: [MTI_STAND],
        })
        .then(() => {
          if (this.shown.get(m.id) !== key) return;
          if (plan.skeleton === null) this.defaultPose += 1;
          this.host.setMotion(m.id, MTI_STAND);
          this.entities.records.set(m.id, {
            objId: m.id,
            isSelf: false,
            removed: false,
            hp: 1,
            visual,
          });
          this.entities.version += 1;
        })
        .catch((e: unknown) => {
          this.failed += 1;
          this.ctx.log.debug(
            'editor',
            `mover ${String(m.id)}: ${e instanceof Error ? e.message : String(e)}`,
          );
        });
    }
  }

  /** Steps the sim by `dtMs` and returns what `draw` takes for the movers. */
  frame(dtMs: number): { view: SimRenderViewReader; entities: EntityViewSource } {
    this.acc += Math.max(0, Math.min(dtMs, 250));
    const frames = Math.floor(this.acc / (1000 / 60));
    this.acc -= frames * (1000 / 60);
    if (frames > 0) this.host.step(frames);
    const ptr = this.host.sim.render_view(1);
    this.reader.update(ptr);
    return { view: this.reader, entities: this.entities };
  }

  get count(): number {
    return this.entities.records.size;
  }
}
