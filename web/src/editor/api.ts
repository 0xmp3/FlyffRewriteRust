// The editor page's calls to the editor program (`tools/editor`, `flyff-editor --http`): `POST /editor-api/<tool>` with the
// tool's JSON arguments (Vite proxies it to the program's `/api/<tool>`). The program answers `{ text: [...] }` (each text
// block of the MCP answer, parsed as JSON) or `{ error }`. The same tools Claude calls over MCP: the page holds no rules of
// its own, the program validates every edit.

export type Profile = 'v6' | 'v15';

/** A respawn as `area` / `point` / `find` list it (`respawn_json` in `tools/editor/src/world/query.rs`). */
export interface Respawn {
  /** Its place in the world's `.rgn`: the handle of `respawn_edit`. */
  readonly id: number;
  readonly what: string;
  readonly type: string;
  readonly index: number;
  /** `[x1, z1, x2, z2]` world metres. */
  readonly rect: readonly [number, number, number, number];
  readonly pos: readonly [number, number, number];
  readonly max_count: number;
  readonly respawn_s: number;
  readonly level?: number;
  readonly aggressive?: number;
  /** The line's format version (`respawn3` = 3): the fields below depend on it. */
  readonly version?: number;
  /** `[min, max]` game day, hour and items per spawn (version 2+). */
  readonly day?: readonly [number, number];
  readonly hour?: readonly [number, number];
  readonly item?: readonly [number, number];
  /** The starting AI state and the pinned yaw (version 4+). */
  readonly ai_state?: number;
  readonly angle?: number;
}

/** A region as the read tools list it (`region_json`); `id` is its place among the `.rgn`'s regions. */
export interface Region {
  readonly id: number;
  readonly kind: string;
  readonly rect: readonly [number, number, number, number];
  readonly pos: readonly [number, number, number];
  readonly key?: string;
  readonly title?: string;
  readonly desc?: string;
  /** The Region tab's other fields (`region_edit`); `req` only on `region3` records (null = no condition). */
  readonly music?: number;
  readonly direct_music?: boolean;
  readonly script?: string;
  readonly sound?: string;
  readonly target_key?: boolean;
  readonly version?: number;
  readonly req?: {
    readonly item: number | null;
    readonly item_count: number | null;
    readonly min_level: number | null;
    readonly max_level: number | null;
    readonly quest: number | null;
    readonly quest_flag: number | null;
    readonly job: number | null;
    readonly gender: number | null;
    readonly check_party: boolean;
    readonly check_guild: boolean;
    readonly chao_key: boolean;
  };
  /** The string-table keys of the title and description (texts in `World/<folder>/<folder>.txt.txt`). */
  readonly title_key?: string;
  readonly desc_key?: string;
  /** `RA_*` flags as `0x..` (absent when 0). */
  readonly attribute?: string;
  readonly teleport?: { readonly world: number; readonly pos: readonly [number, number, number] };
}

/** The changed fields of a region edit (absent = unchanged). */
export interface RegionChange {
  pos?: [number, number, number];
  rect?: [number, number, number, number];
  attribute?: string;
  tele_world?: number;
  tele_pos?: [number, number, number];
}

/** An NPC or ctrl of the world's `.dyo` as `area` lists it (`dyo_short`); `id` is its place in the `.dyo`, the handle of `npc_edit`. */
export interface Npc {
  readonly id: number;
  readonly name: string;
  /** `npc` (a mover with a character key), `ctrl`, ... */
  readonly type: string;
  readonly pos: readonly [number, number, number];
  /** Yaw in degrees. */
  readonly angle: number;
  /** The mover words of the record (absent for ctrls): the Mover tab. */
  readonly mover?: MoverWords;
}

/** The words a `.dyo` mover carries (`CObj::Read` / `CMover::Read`). */
export interface MoverWords {
  readonly key: string;
  readonly index: number;
  readonly motion: number;
  readonly ai: number;
  readonly ai_state: number;
  readonly belligerence: number;
}

/** A define name and its value (`names`). */
export interface DefineName {
  readonly name: string;
  readonly value: number;
}

/** A static object of a `.lnd` as `area` (detail full) lists it; `land` + `ordinal` name it for `object_edit`. */
export interface StaticObject {
  readonly model: string;
  readonly pos: readonly [number, number, number];
  readonly angle: number;
  /** Pitch and roll in degrees (the record's `vAxis.x` / `.z`); absent when 0 (most objects stand upright). */
  readonly pitch?: number;
  readonly roll?: number;
  readonly scale: readonly [number, number, number];
  readonly land: readonly [number, number];
  readonly ordinal: number;
  /** The model index (`mdlObj`): the draft ghost draws it. */
  readonly index?: number;
  /** `sfx` for a record of the land's sfx table (an effect, `ordinal` counts there); absent for objects. */
  readonly table?: 'sfx';
  /** The axis-aligned box around its collision box (game coordinates), or null when it has none. */
  readonly collision_box?: { readonly min: number[]; readonly max: number[] } | null;
}

/** What a land holds: static objects (`nObj`) or static effects (`nSfx`). */
export type ObjectKind = 'object' | 'sfx';

/** What a water stroke makes of its patches. */
export type WaterKind = 'water' | 'cloud' | 'none';

/** One texture layer of a land (`land_layers`). */
export interface LandLayerInfo {
  readonly index: number;
  readonly texture: number;
  readonly patches: number;
  readonly covers: number;
  readonly on_top: number;
  readonly on_top_pct: number;
  readonly mean_alpha: number;
}

export interface LandLayers {
  readonly land: [number, number];
  readonly layers: readonly LandLayerInfo[];
}

/** What the browser places: land objects, NPCs (`.dyo`) or monster spawns (`.rgn`). */
export type CatalogKind = ObjectKind | 'npc' | 'monster' | 'ctrl' | 'item';

/** A model of the catalog (`models`, `mdlObj.inc`). */
export interface ModelEntry {
  readonly index: number;
  readonly name: string;
  /** The folders it is filed under in `mdlObj.inc` (Korean in the data). */
  readonly folder: readonly string[];
  /** Its default scale (`ModelProp.scale`). */
  readonly scale: number;
  readonly file: string | null;
  /** NPCs: the `character.inc` key. */
  readonly key?: string;
  /** Monsters: the level. */
  readonly level?: number;
}

/** A new monster spawn (or, with kind item, an item lying on the ground) for `respawn_add`. */
export interface SpawnPlacement {
  kind?: 'mover' | 'item';
  what: number;
  x: number;
  z: number;
  count: number;
  time: number;
  aggressive: number;
  /** Half the side of the square spawn rect (m). */
  half: number;
}

/** A new object for `object_add`: `y` on the ground unless given. */
export interface ObjectPlacement {
  kind: ObjectKind;
  model: number;
  x: number;
  z: number;
  y?: number;
  on_top?: boolean;
  angle: number;
  scale: [number, number, number];
}

/** The changed placement of a static object (absent = unchanged). */
export interface ObjectChange {
  pos?: [number, number, number];
  angle?: number;
  pitch?: number;
  roll?: number;
  scale?: [number, number, number];
}

/** The changed placement of an NPC or ctrl (absent = unchanged). */
export interface NpcChange {
  pos?: [number, number, number];
  angle?: number;
  key?: string;
  mover?: number;
  motion?: number;
  ai?: number;
  ai_state?: number;
  belligerence?: number;
}

/** A world folder as `worlds` lists it; `ids` are the world ids that use the folder. */
export interface WorldInfo {
  readonly folder: string;
  readonly ids: readonly {
    readonly id: number;
    readonly define: string | null;
    readonly title: string | null;
  }[];
  readonly size_m: readonly [number, number];
  readonly mpu: number;
  readonly indoor: boolean;
  readonly respawns: number;
}

/** The changed fields of a respawn edit (absent = unchanged). */
export interface RespawnChange {
  pos?: [number, number, number];
  count?: number;
  time?: number;
  aggressive?: number;
  rect?: [number, number, number, number];
  index?: number;
  day?: [number, number];
  hour?: [number, number];
  item?: [number, number];
  ai_state?: number;
  angle?: number;
}

export class EditorApiError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'EditorApiError';
  }
}

type FetchLike = (url: string, init: RequestInit) => Promise<Response>;

export class EditorApi {
  constructor(
    readonly profile: Profile,
    private readonly f: FetchLike = (u, i) => fetch(u, i),
  ) {}

  /** Calls `tool`; answers the first text block (most tools answer one). */
  async call(tool: string, args: Record<string, unknown> = {}): Promise<unknown> {
    const all = await this.callAll(tool, args);
    return all[0];
  }

  async callAll(tool: string, args: Record<string, unknown> = {}): Promise<unknown[]> {
    let res: Response;
    try {
      res = await this.f(`/editor-api/${tool}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ profile: this.profile, ...args }),
      });
    } catch (e) {
      throw new EditorApiError(
        `the editor program is not reachable (${e instanceof Error ? e.message : String(e)}): start flyff-editor --http 5390`,
      );
    }
    if (!res.ok) {
      throw new EditorApiError(
        `${tool}: HTTP ${String(res.status)} (is flyff-editor --http running on the port Vite proxies to?)`,
      );
    }
    const body = (await res.json()) as { text?: unknown[]; error?: string };
    if (typeof body.error === 'string') throw new EditorApiError(body.error);
    return body.text ?? [];
  }

  async worlds(): Promise<WorldInfo[]> {
    const out = (await this.call('worlds')) as { worlds?: WorldInfo[] } | null;
    return out?.worlds ?? [];
  }

  /** Respawns, regions and NPCs inside a box (at most 2 x 2 km). */
  async area(
    world: number,
    box: readonly [number, number, number, number],
  ): Promise<{ respawns: Respawn[]; regions: Region[]; npcs: Npc[] }> {
    const out = (await this.call('area', {
      world,
      x0: box[0],
      z0: box[1],
      x1: box[2],
      z1: box[3],
      types: ['respawns', 'regions', 'npcs'],
      limit: 500,
    })) as { respawns?: Respawn[]; regions?: Region[]; npcs_and_ctrls?: Npc[] } | null;
    return {
      respawns: out?.respawns ?? [],
      regions: out?.regions ?? [],
      npcs: out?.npcs_and_ctrls ?? [],
    };
  }

  find(world: number, query: string, near?: readonly [number, number]): Promise<unknown> {
    return this.call('find', { world, text: query, ...(near ? { near } : {}) });
  }

  /** A dry run (`save` false) or the save of a respawn edit; answers the program's diff. */
  respawnEdit(world: number, id: number, change: RespawnChange, save: boolean): Promise<unknown> {
    return this.call('respawn_edit', { world, id, ...change, save });
  }

  /** The static objects inside a box (each, nearest the centre first, at most `limit`). */
  async objects(
    world: number,
    box: readonly [number, number, number, number],
    limit: number,
  ): Promise<StaticObject[]> {
    const out = (await this.call('area', {
      world,
      x0: box[0],
      z0: box[1],
      x1: box[2],
      z1: box[3],
      types: ['objects'],
      detail: 'full',
      limit,
    })) as { objects?: { nearest_centre_first?: StaticObject[] } } | null;
    return out?.objects?.nearest_centre_first ?? [];
  }

  /** A dry run (`save` false) or the save of a static object's new placement. */
  objectEdit(
    world: number,
    o: StaticObject,
    change: ObjectChange,
    save: boolean,
  ): Promise<unknown> {
    return this.call('object_edit', {
      world,
      land: o.land,
      ordinal: o.ordinal,
      kind: o.table ?? 'object',
      ...change,
      save,
    });
  }

  /** The define names that start with `prefix` (`AII_`, `BELLI_`, `MTI_`; `STATE_`: the AI states). */
  async names(prefix: string): Promise<DefineName[]> {
    const out = (await this.call('names', { prefix })) as { names: DefineName[] };
    return out.names;
  }

  /** The whole catalog of one kind. */
  async models(kind: CatalogKind): Promise<ModelEntry[]> {
    const out = (await this.call('models', { kind, limit: 100000 })) as { models: ModelEntry[] };
    return out.models;
  }

  /** Places a new static object or effect (saved at once unless `save` is false). */
  objectAdd(world: number, p: ObjectPlacement, save = true): Promise<unknown> {
    return this.call('object_add', { world, ...p, save });
  }

  /** Adds an NPC by its `character.inc` key (saved at once). */
  npcAdd(world: number, key: string, x: number, z: number, angle: number): Promise<unknown> {
    return this.call('npc_add', { world, key, x, z, angle, save: true });
  }

  /** Places a new ctrl of `propCtrl` (chest, door, trigger) with an empty element (saved at once). */
  ctrlAdd(world: number, ctrl: number, x: number, z: number, angle: number): Promise<unknown> {
    return this.call('npc_add', { world, ctrl, x, z, angle, save: true });
  }

  /** Deletes an NPC or ctrl (saved at once). */
  npcDelete(world: number, id: number): Promise<unknown> {
    return this.call('npc_delete', { world, id, save: true });
  }

  /** Adds a monster spawn (saved at once). */
  respawnAdd(world: number, p: SpawnPlacement): Promise<unknown> {
    return this.call('respawn_add', { world, ...p, save: true });
  }

  /** Deletes a respawn (saved at once). */
  respawnDelete(world: number, id: number): Promise<unknown> {
    return this.call('respawn_delete', { world, id, save: true });
  }

  /** Deletes a static object or effect. */
  objectDelete(world: number, o: StaticObject, save = true): Promise<unknown> {
    return this.call('object_delete', {
      world,
      land: o.land,
      ordinal: o.ordinal,
      kind: o.table ?? 'object',
      save,
    });
  }

  /** One texture paint stroke: a dry run (`save` false) or the save. */
  terrainPaint(
    world: number,
    p: {
      x: number;
      z: number;
      radius: number;
      hardness: number;
      strength: number;
      texture: number;
      erase?: boolean;
    },
    save: boolean,
  ): Promise<unknown> {
    return this.call('terrain_paint', { world, ...p, save });
  }

  /** One land colour stroke (`rgb` as `#rrggbb`): a dry run (`save` false) or the save. */
  terrainColour(
    world: number,
    c: { x: number; z: number; radius: number; hardness: number; strength: number; rgb: string },
    save: boolean,
  ): Promise<unknown> {
    return this.call('terrain_colour', { world, ...c, save });
  }

  /** One water stroke over the patches near (x, z): a dry run (`save` false) or the save. */
  waterEdit(
    world: number,
    w: { x: number; z: number; radius: number; kind: WaterKind; height: number; set: number },
    save: boolean,
  ): Promise<unknown> {
    return this.call('water_edit', { world, ...w, save });
  }

  /** The texture layers of one land. */
  async landLayers(world: number, land: readonly [number, number]): Promise<LandLayers> {
    return (await this.call('land_layers', { world, land })) as LandLayers;
  }

  /** Deletes layer `index` of a land: a dry run (`save` false) or the save. */
  landLayerDelete(
    world: number,
    land: readonly [number, number],
    index: number,
    save: boolean,
  ): Promise<unknown> {
    return this.call('land_layer_delete', { world, land, index, save });
  }

  /** One terrain brush stroke: a dry run (`save` false) or the save. */
  terrainEdit(
    world: number,
    b: {
      x: number;
      z: number;
      radius: number;
      mode: string;
      amount: number;
      hardness: number;
      /** `round` (default) or `square`. */
      shape?: string;
      /** Mode `attribute`: none, nowalk, nofly, nomove or die. */
      attribute?: string;
    },
    save: boolean,
  ): Promise<unknown> {
    return this.call('terrain_edit', { world, ...b, save });
  }

  /** A dry run (`save` false) or the save of a region edit. */
  regionEdit(world: number, id: number, change: RegionChange, save: boolean): Promise<unknown> {
    return this.call('region_edit', { world, id, ...change, save });
  }

  /** A dry run (`save` false) or the save of an NPC's / ctrl's new placement. */
  npcEdit(world: number, id: number, change: NpcChange, save: boolean): Promise<unknown> {
    return this.call('npc_edit', { world, id, ...change, save });
  }

  /** Undoes (`undo`) or redoes (`redo`) the last edit of the layer. */
  step(action: 'undo' | 'redo'): Promise<unknown> {
    return this.call('layer', { action });
  }

  layerList(): Promise<unknown> {
    return this.call('layer', { action: 'list' });
  }

  layerRevert(path: string): Promise<unknown> {
    return this.call('layer', { action: 'revert', path });
  }
}
