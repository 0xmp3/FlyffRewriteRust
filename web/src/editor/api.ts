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
}

export interface Region {
  readonly kind: string;
  readonly rect: readonly [number, number, number, number];
  readonly pos: readonly [number, number, number];
  readonly key?: string;
  readonly title?: string;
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
}

/** The changed placement of an NPC or ctrl (absent = unchanged). */
export interface NpcChange {
  pos?: [number, number, number];
  angle?: number;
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

  /** A dry run (`save` false) or the save of an NPC's / ctrl's new placement. */
  npcEdit(world: number, id: number, change: NpcChange, save: boolean): Promise<unknown> {
    return this.call('npc_edit', { world, id, ...change, save });
  }

  layerList(): Promise<unknown> {
    return this.call('layer', { action: 'list' });
  }

  layerRevert(path: string): Promise<unknown> {
    return this.call('layer', { action: 'revert', path });
  }
}
