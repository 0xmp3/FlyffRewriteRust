// The editor page (`editor.html`, step 4 of `Documents/Flyff/notes/editor-tools.md`): the game's 3D world with the
// respawns drawn on the ground, click to select one, a properties panel, and the spawn edit with the mouse (drag a
// corner handle to resize, drag inside the rect to move it, Shift + click to put the spawn position). Step 5 adds the NPCs
// and ctrls of the `.dyo` (pink and cyan posts): click one, drag it, Shift + click to put it, its yaw in the panel. Every
// edit is a dry run first (the program answers the before and after); Save writes it into the profile's editor layer.
//
// Two servers: the profile's game server (the data and the renderer's files, as for the game) and the editor program
// (`flyff-editor --http 5390`: the queries and the edits). The page decides nothing itself: the program validates.
//
// Mouse: left click selects, left drag on a handle or inside the selected rect edits, left drag elsewhere pans, right
// drag turns, the wheel zooms. Keys: WASD / arrows pan, Q / E turn, Escape drops the draft.

import './editor.css';
import {
  EditorApi,
  EditorApiError,
  type Npc,
  type NpcChange,
  type ObjectChange,
  type StaticObject,
  type Profile,
  type RegionChange,
  type Region,
  type Respawn,
  type RespawnChange,
  type WorldInfo,
} from './api';
import { Vector3, type Object3D } from 'three';
import { el, errText } from './dom';
import { OrbitCamera } from './orbitCamera';
import { ObjectGizmo, objPlacement, type GizmoMode, type GizmoPlacement } from './gizmo';
import { EditorMovers, type PlacedMover } from './movers';
import { ObjectPlacer } from './placer';
import { moverTab, NameLists, spawnTab, type MoverDraft, type SpawnDraft } from './propsTabs';
import { SurfaceTools } from './surfaceTools';
import { TexturePicker } from './texturePicker';
import { WorldSettingsPanel } from './worldSettings';
import { ObjectGroup } from './multiSelect';
import { ObjectHiding } from './hiding';
import { ctrlTab, regionExtras } from './extraTabs';
import { EditorOverlay, type GridSpec } from './overlay';
import type { EnvLight } from '../render/gl/materials/env';
import {
  moveCorner,
  moveRect,
  normRect,
  pickCorner,
  pickRect,
  rayTerrain,
  type Rect,
} from './pick';
import { startWorld, type EditorWorld } from './world';
import { EditorNavigator } from './navigator';
import type { LandData } from '../render/terrain/landData';

interface RegionDraft {
  rect: [number, number, number, number];
  pos: [number, number, number];
  attribute: string;
  teleWorld: number;
  telePos: [number, number, number];
}

interface Draft {
  rect: [number, number, number, number];
  pos: [number, number, number];
  count: number;
  time: number;
  aggressive: number;
}

type Drag =
  | { kind: 'corner'; corner: number }
  | {
      kind: 'move';
      startX: number;
      startZ: number;
      rect: Rect;
      pos: readonly [number, number, number];
    }
  | { kind: 'npc'; dx: number; dz: number }
  | { kind: 'obj'; dx: number; dz: number; above: number }
  | { kind: 'vertex'; index: number }
  | { kind: 'box'; x0: number; z0: number; x1: number; z1: number }
  | { kind: 'group'; startX: number; startZ: number; base: [number, number, number] }
  | { kind: 'pan'; lastX: number; lastY: number; moved: boolean }
  | { kind: 'turn'; lastX: number; lastY: number };

/** Radius of the area around the camera target whose respawns are listed and drawn (metres). */
const AREA_HALF = 450;

class EditorPage {
  private readonly cam: OrbitCamera;
  private readonly overlay: EditorOverlay;
  private worldId = 1;
  private worldSize: [number, number] = [0, 0];
  private respawns: Respawn[] = [];
  private regions: Region[] = [];
  private selected: Respawn | null = null;
  private draft: Draft | null = null;
  private npcs: Npc[] = [];
  private selectedNpc: Npc | null = null;
  private npcDraft: { pos: [number, number, number]; angle: number } | null = null;
  private selectedRegion: Region | null = null;
  private brushOn = false;
  private readonly brush = { mode: 'raise', radius: 12, amount: 2, hardness: 0.5 };
  /** The height brush's shape and, in mode `attribute`, the attribute it paints (`terrain_edit`). */
  private readonly brushExtra = { shape: 'round', attribute: 'nowalk' };
  /** The colour and water modes' values and the land layers panel (round 4). */
  private readonly surface = new SurfaceTools();
  /** Each brush click saves at once (else a dry run first). */
  private brushLive = true;
  /** The texture the paint mode paints (a `Terrain.inc` id). */
  private paintTexture = 0;
  /** The texture tree of the paint brush (built with the brush panel). */
  private texPicker: TexturePicker | null = null;
  private brushAt: [number, number] | null = null;
  private brushPending: [number, number] | null = null;
  private showObjects = false;
  private objects: StaticObject[] = [];
  private objCentre: [number, number] | null = null;
  private objBusy = false;
  private selectedObj: StaticObject | null = null;
  private objDraft: GizmoPlacement | null = null;
  private regionDraft: RegionDraft | null = null;
  /** The object browser and its place mode. */
  private readonly placer: ObjectPlacer;
  /** The define lists of the Mover and Spawn tabs. */
  private readonly names = new NameLists();
  /** The Mover tab's draft (the selected NPC) and the Spawn tab's (the selected respawn). */
  private moverDraft: MoverDraft = {};
  private spawnDraft: SpawnDraft = {};
  /** Move / turn / scale handles on the selected object. */
  private readonly gizmo: ObjectGizmo;
  /** The ground point under the mouse while placing (snapped), null off the ground. */
  private placeAt: [number, number, number] | null = null;
  /** What the ghost shows now (a key of model, place and roll), and on which statics object. */
  private ghostKey = '';
  private ghostOn: unknown = null;
  private ghostT = 0;
  /** The second click of Delete (the pane allows no confirm()). */
  private deleteArmed = false;
  /**
   * ATools' "lock the selection" (`IsSelectionLocked`, `WorldEditor.cpp`): while on, clicks and boxes leave the
   * selection as it is and a left drag anywhere moves it (no need to grab its mark). L or the switch; it goes off by
   * itself when nothing is selected.
   */
  private selectionLocked = false;
  private drag: Drag | null = null;
  private dirtyOverlay = true;
  private lastDrape = 0;
  private areaCentre: [number, number] | null = null;
  private areaBusy = false;
  private readonly keys = new Set<string>();
  private showRegions = false;

  // the panels
  private readonly status = el('div', { class: 'status' });
  /** What is under the mouse: position, land, walk / fly flag, the texture on top, the thing there. */
  private readonly hover = el('div', { class: 'hover' });
  /** Names over the spawns and NPCs (DOM labels placed by the projection of the 3D camera). */
  private readonly labels = el('div', { class: 'labels' });
  private labelsT = 0;
  /** The View switches. */
  private readonly view = {
    objects3d: true,
    spawns: true,
    npcs: true,
    names: true,
    models: true,
    attributes: false,
    // ATools' View menu (2026-12-06): grids, collision, fog, sky, an editing light, wireframe
    gridLand: false,
    gridPatch: false,
    gridUnit: false,
    collision: false,
    fog: true,
    sky: true,
    editLight: false,
    wireframe: false,
  };
  /** The game hour the world is lit with (the day cycle's light, fog colour and sky; 12 = noon). */
  private hour = 12;
  /** The wireframe state last applied to the scene's materials, and when (lands stream in: applied again now and then). */
  private wireApplied = { on: false, t: 0 };
  /** Each material's own wireframe setting, kept while the switch is on. */
  private wireOwn = new WeakMap<object, boolean>();
  /** The flagged ground vertices around the view (`attributes` tool): `[x, z, HATTR]`. */
  private attrs: [number, number, number][] = [];
  private attrCentre: [number, number] | null = null;
  private attrBusy = false;
  /** The open World settings panel (the right panel shows it while nothing is selected). */
  private worldPanel: WorldSettingsPanel | null = null;
  /** The multi-selection of static objects (Ctrl + click, Shift + drag a box). */
  private readonly group: ObjectGroup;
  /** Hidden static objects (height cut, hidden by hand, the objects above): seeing into interiors from above. */
  private readonly hiding: ObjectHiding;
  /** The map of the whole world in the top corner (ATools' navigator). */
  private readonly navigator: EditorNavigator;
  /** Bumped by every change of `hiding`; the frame hands the filter to the renderer when it or the statics changed. */
  private hidingVersion = 0;
  private hidingApplied: { statics: unknown; version: number } = { statics: null, version: -1 };
  /** The Region tab's extra form or a ctrl's Control tab, kept across redraws (`world:kind:id`) so typing survives. */
  private extraTab: { key: string; el: HTMLElement } | null = null;
  /** The ground under the mouse (`[x, z]`): where Ctrl + V pastes. */
  private mouseGround: [number, number] | null = null;
  /** The folder of the shown world (`WdMadrigal`): its string table holds the region titles. */
  private worldFolder = '';
  /** Monster and NPC models through a local sim (`movers.ts`); null until started, or when it could not start. */
  private movers: EditorMovers | null = null;
  private moversT = 0;
  private mpu = 4;
  private undoLabel: string | null = null;
  private redoLabel: string | null = null;
  private readonly list = el('div', { class: 'list' });
  private readonly npcList = el('div', { class: 'list' });
  private readonly regionList = el('div', { class: 'list' });
  private readonly props = el('div', { class: 'props' });
  private readonly layerBox = el('div', { class: 'layer' });
  private readonly worldSelect = el('select');
  private readonly findInput = el('input', {
    type: 'search',
    placeholder: 'find: monster, NPC, town...',
  });
  private readonly findOut = el('div', { class: 'found' });

  constructor(
    private readonly api: EditorApi,
    private readonly world: EditorWorld,
    private readonly canvas: HTMLCanvasElement,
    root: HTMLElement,
    worlds: WorldInfo[],
    start: { world: number; x: number; z: number },
  ) {
    this.cam = new OrbitCamera(start.x, 0, start.z);
    this.overlay = new EditorOverlay(world.renderer.scene);
    this.gizmo = new ObjectGizmo(
      world.renderer.scene,
      world.renderer.cameraRig.camera,
      canvas,
      (p) => {
        const o = this.selectedObj;
        if (!o) return;
        this.objDraft = p;
        this.dirtyOverlay = true;
      },
      () => {
        this.renderProps();
      },
    );
    EditorMovers.create(world.ctx, world.renderer).then(
      (m) => {
        this.movers = m;
      },
      (e: unknown) => {
        // the fallback: no models, the marks stay
        this.setStatus(`monster / NPC models are off: ${errText(e)}`, true);
      },
    );
    void this.names.load(api).then(() => {
      this.renderProps();
    });
    this.placer = new ObjectPlacer(api, () => {
      this.dirtyOverlay = true;
    });
    this.hiding = new ObjectHiding(
      () => {
        this.hidingVersion++;
        this.dirtyOverlay = true;
        // a hidden object leaves the selection (as in ATools)
        let dropped = false;
        if (this.selectedObj && this.hiding.hidesObject(this.selectedObj)) {
          this.clearObject();
          dropped = true;
        }
        for (const o of [...this.group.items.values()]) {
          if (this.hiding.hidesObject(o)) {
            this.group.toggle(o);
            dropped = true;
          }
        }
        if (dropped) this.renderProps();
      },
      () =>
        this.group.size > 0
          ? [...this.group.items.values()]
          : this.selectedObj
            ? [this.selectedObj]
            : [],
      () => this.cam.target[1],
    );
    this.group = new ObjectGroup(
      api,
      () => this.worldId,
      (summary) => {
        this.setStatus(`${summary} (one undo step; the game shows it after a server restart)`);
        this.objCentre = null;
        void this.refreshLayer();
        this.world.reload();
      },
      () => {
        this.dirtyOverlay = true;
        this.renderProps();
      },
    );
    this.navigator = new EditorNavigator(
      world.ctx.workers,
      api.profile,
      (x, z) => {
        this.cam.moveTo(x, z);
      },
      async (worldId) => {
        const out = (await api.call('world_settings', { world: worldId })) as {
          continents?: { name: string; vertices: [number, number, number][] }[];
        };
        return out.continents ?? [];
      },
    );
    this.buildPanels(root, worlds);
    this.bindInput();
    this.setWorld(start.world, worlds, false);
    requestAnimationFrame(this.frame);
  }

  // ---- panels --------------------------------------------------------------------------------------------------

  private buildPanels(root: HTMLElement, worlds: WorldInfo[]): void {
    for (const w of worlds) {
      for (const id of w.ids) {
        const label = `${String(id.id)} ${w.folder}${id.title ? ` (${id.title})` : ''}`;
        this.worldSelect.append(el('option', { value: String(id.id) }, label));
      }
    }
    this.worldSelect.addEventListener('change', () => {
      this.setWorld(Number(this.worldSelect.value), worlds, true);
    });
    this.findInput.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') void this.find(this.findInput.value);
    });
    const objectsBox = el('input', { type: 'checkbox' });
    objectsBox.addEventListener('change', () => {
      this.showObjects = objectsBox.checked;
      this.objCentre = null;
      if (!this.showObjects) {
        this.objects = [];
        this.clearObject();
      }
      this.dirtyOverlay = true;
    });
    const regions = el('input', { type: 'checkbox' });
    regions.addEventListener('change', () => {
      this.showRegions = regions.checked;
      this.dirtyOverlay = true;
    });
    const left = el(
      'aside',
      { class: 'panel left' },
      el('h1', {}, `Flyff Editor · ${this.api.profile}`),
      el('label', {}, 'World ', this.worldSelect),
      this.worldSettingsButton(),
      this.findInput,
      this.findOut,
      el('label', { class: 'check' }, regions, ' show regions'),
      el('label', { class: 'check' }, objectsBox, ' show static objects (edit them)'),
      this.placer.panel(),
      this.brushPanel(),
      el('h2', {}, 'Respawns around the view'),
      this.list,
      el('h2', {}, 'NPCs and ctrls around the view'),
      this.npcList,
      el('h2', {}, 'Regions around the view'),
      this.regionList,
      el('h2', {}, 'View'),
      this.viewSwitches(),
      this.hiding.panel(),
      this.deleteAllPanel(),
      el('h2', {}, 'Editor layer'),
      this.layerBox,
      el(
        'p',
        { class: 'help' },
        'Click a rect or an NPC post to select. Drag a corner to resize, drag inside a rect or an NPC to move, ' +
          'Shift + click to set the position. ' +
          'Left drag pans, right drag turns, wheel zooms, WASD / arrows pan, Q / E turn, Esc drops the draft.',
      ),
    );
    const right = el('aside', { class: 'panel right' }, this.props);
    root.replaceChildren(this.labels, left, right, this.navigator.root, this.hover, this.status);
    this.renderProps();
    void this.refreshLayer();
  }

  private setStatus(text: string, error = false): void {
    this.status.textContent = text;
    this.status.classList.toggle('error', error);
  }

  private renderList(): void {
    const items = [...this.respawns].sort((a, b) => a.what.localeCompare(b.what) || a.id - b.id);
    this.list.replaceChildren(
      ...items.map((r) => {
        const row = el(
          'button',
          { class: `row ${r.type}${r.id === this.selected?.id ? ' sel' : ''}` },
          `${r.what}${r.level !== undefined ? ` (lv ${String(r.level)})` : ''} ×${String(r.max_count)}`,
          el('span', { class: 'id' }, `#${String(r.id)}`),
        );
        row.addEventListener('click', () => {
          this.select(r);
          const n = normRect(r.rect);
          this.cam.moveTo((n[0] + n[2]) / 2, (n[1] + n[3]) / 2);
        });
        return row;
      }),
    );
    if (items.length === 0) this.list.append(el('p', { class: 'help' }, 'none here'));
    const npcs = [...this.npcs].sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id);
    this.npcList.replaceChildren(
      ...npcs.map((n) => {
        const row = el(
          'button',
          { class: `row ${n.type}${n.id === this.selectedNpc?.id ? ' sel' : ''}` },
          n.name,
          el('span', { class: 'id' }, `#${String(n.id)}`),
        );
        row.addEventListener('click', () => {
          this.selectNpc(n);
          this.cam.moveTo(n.pos[0], n.pos[2]);
        });
        return row;
      }),
    );
    if (npcs.length === 0) this.npcList.append(el('p', { class: 'help' }, 'none here'));
    this.regionList.replaceChildren(
      ...this.regions.map((g) => {
        const row = el(
          'button',
          { class: `row region${g.id === this.selectedRegion?.id ? ' sel' : ''}` },
          `${g.kind}${g.title ? ` ${g.title}` : g.key ? ` ${g.key}` : ''}`,
          el('span', { class: 'id' }, `#${String(g.id)}`),
        );
        row.addEventListener('click', () => {
          this.selectRegion(g);
          const n = normRect(g.rect);
          this.cam.moveTo((n[0] + n[2]) / 2, (n[1] + n[3]) / 2);
        });
        return row;
      }),
    );
    if (this.regions.length === 0) this.regionList.append(el('p', { class: 'help' }, 'none here'));
  }

  /** The edit buttons of the right panel: `changed` enables them. */
  private editButtons(
    changed: boolean,
    submit: (save: boolean) => Promise<void>,
    discard: () => void,
  ): HTMLElement {
    const check = el('button', {}, 'Check (dry run)');
    const save = el('button', { class: 'primary' }, 'Save to layer');
    const drop = el('button', {}, 'Discard');
    check.addEventListener('click', () => void submit(false));
    save.addEventListener('click', () => void submit(true));
    drop.addEventListener('click', () => {
      discard();
      this.dirtyOverlay = true;
      this.renderProps();
    });
    for (const b of [check, save, drop]) b.toggleAttribute('disabled', !changed);
    return el('div', { class: 'buttons' }, check, save, drop);
  }

  private renderNpcProps(n: Npc, diff?: unknown, error?: string): void {
    const d = this.npcDraft ?? { pos: [...n.pos], angle: n.angle };
    const num = (
      label: string,
      value: number,
      set: (v: number) => void,
      step = '0.01',
    ): HTMLElement => {
      const input = el('input', { type: 'number', step, value: String(value) });
      input.addEventListener('change', () => {
        const v = Number(input.value);
        if (!Number.isFinite(v)) return;
        this.npcDraft ??= { pos: [n.pos[0], n.pos[1], n.pos[2]], angle: n.angle };
        set(v);
        this.dirtyOverlay = true;
        this.renderProps();
      });
      return el('label', {}, el('span', {}, label), input);
    };
    const changes = this.npcChanges();
    const changed = Object.keys(changes).length > 0;
    const out: Node[] = [
      el('h2', {}, n.name),
      el('p', { class: 'meta' }, `${n.type} #${String(n.id)} of the world's .dyo`),
      el('h3', {}, 'Position'),
      el(
        'div',
        { class: 'grid3' },
        ...(['x', 'y', 'z'] as const).map((label, i) =>
          num(label, Math.round((d.pos[i] ?? 0) * 100) / 100, (v) => {
            if (this.npcDraft) this.npcDraft.pos[i] = v;
          }),
        ),
      ),
      num(
        'yaw (degrees)',
        Math.round(d.angle * 100) / 100,
        (v) => {
          if (this.npcDraft) this.npcDraft.angle = v;
        },
        '1',
      ),
      ...(n.mover
        ? [
            moverTab(n.mover, this.moverDraft, this.names, () => {
              this.renderProps();
            }),
          ]
        : []),
      this.editButtons(
        changed,
        (save) => this.submitNpc(save),
        () => {
          this.npcDraft = null;
          this.moverDraft = {};
        },
      ),
      this.deleteButton(n.type === 'ctrl' ? 'Delete ctrl' : 'Delete NPC'),
      el(
        'p',
        { class: 'help' },
        changed ? `Changed: ${Object.keys(changes).join(', ')}` : 'No changes.',
      ),
    ];
    if (n.type === 'ctrl')
      out.push(
        this.cachedTab(`ctrl:${String(n.id)}`, () =>
          ctrlTab(
            this.api,
            this.worldId,
            { id: n.id },
            () => {
              this.extraTab = null;
              void this.refreshLayer();
            },
            (t, e) => {
              this.setStatus(t, e);
            },
          ),
        ),
      );
    if (error) out.push(el('pre', { class: 'error' }, error));
    if (diff !== undefined) out.push(el('pre', { class: 'diff' }, JSON.stringify(diff, null, 2)));
    this.props.replaceChildren(...out);
  }

  private brushPanel(): HTMLElement {
    const on = el('input', { type: 'checkbox' });
    on.addEventListener('change', () => {
      this.brushOn = on.checked;
      this.brushAt = null;
      this.brushPending = null;
      this.dirtyOverlay = true;
      this.renderProps();
    });
    const live = el('input', { type: 'checkbox' });
    live.checked = this.brushLive;
    live.addEventListener('change', () => {
      this.brushLive = live.checked;
    });
    const mode = el('select');
    const modeLabel: Record<string, string> = {
      paint: 'paint texture',
      erase: 'erase texture',
      colour: 'land colour',
      water: 'water / cloud sea',
      layers: 'land layers (click a land)',
      noise: 'noise (random up / down)',
      attribute: 'ground attribute (no walk / fly, die)',
    };
    for (const m of [
      'raise',
      'lower',
      'flatten',
      'smooth',
      'noise',
      'attribute',
      'paint',
      'erase',
      'colour',
      'water',
      'layers',
    ])
      mode.append(el('option', { value: m }, modeLabel[m] ?? m));
    this.texPicker = new TexturePicker(this.world.textures, this.api.profile, (id) => {
      this.paintTexture = id;
    });
    this.paintTexture = this.texPicker.current;
    const texRow = this.texPicker.panel();
    const colourRow = this.surface.colourRow();
    const waterRow = this.surface.waterRow();
    const shape = el('select');
    for (const s of ['round', 'square']) shape.append(el('option', { value: s }, s));
    shape.addEventListener('change', () => {
      this.brushExtra.shape = shape.value;
    });
    const shapeRow = el('label', {}, el('span', {}, 'shape'), shape);
    const attr = el('select');
    const attrLabel: Record<string, string> = {
      none: 'none (clear)',
      nowalk: 'no walk (flying allowed; no monster spawns)',
      nofly: 'no fly',
      nomove: 'no walk, no fly',
      die: 'die (entering kills)',
    };
    for (const a of ['nowalk', 'nofly', 'nomove', 'die', 'none'])
      attr.append(el('option', { value: a }, attrLabel[a] ?? a));
    attr.addEventListener('change', () => {
      this.brushExtra.attribute = attr.value;
    });
    const attrRow = el('label', {}, el('span', {}, 'attribute'), attr);
    const showRows = (): void => {
      const m = this.brush.mode;
      shapeRow.style.display = [
        'raise',
        'lower',
        'flatten',
        'smooth',
        'noise',
        'attribute',
      ].includes(m)
        ? ''
        : 'none';
      attrRow.style.display = m === 'attribute' ? '' : 'none';
      texRow.style.display = m === 'paint' || m === 'erase' ? '' : 'none';
      colourRow.style.display = m === 'colour' ? '' : 'none';
      waterRow.style.display = m === 'water' ? '' : 'none';
    };
    showRows();
    mode.addEventListener('change', () => {
      this.brush.mode = mode.value;
      showRows();
      this.dirtyOverlay = true;
      this.renderProps();
    });
    const num = (
      label: string,
      key: 'radius' | 'amount' | 'hardness',
      step: string,
    ): HTMLElement => {
      const i = el('input', { type: 'number', step, value: String(this.brush[key]) });
      i.addEventListener('change', () => {
        const v = Number(i.value);
        if (Number.isFinite(v)) this.brush[key] = v;
        this.dirtyOverlay = true;
      });
      return el('label', {}, el('span', {}, label), i);
    };
    return el(
      'div',
      { class: 'brush' },
      el('label', { class: 'check' }, on, ' terrain brush'),
      el('label', { class: 'check' }, live, ' save each click at once'),
      el('label', {}, el('span', {}, 'mode'), mode),
      shapeRow,
      attrRow,
      texRow,
      colourRow,
      waterRow,
      num('radius (m)', 'radius', '1'),
      num('amount (m; flatten: height; paint / colour: strength 0..1)', 'amount', '0.5'),
      num('hardness (0..1)', 'hardness', '0.1'),
    );
  }

  /** 1 when the brush draws as a square (the height modes with shape square). */
  private brushSquare(): number {
    const heightModes = ['raise', 'lower', 'flatten', 'smooth', 'noise', 'attribute'];
    return this.brushExtra.shape === 'square' && heightModes.includes(this.brush.mode) ? 1 : 0;
  }

  private brushArgs(at: [number, number]): {
    x: number;
    z: number;
    radius: number;
    mode: string;
    amount: number;
    hardness: number;
  } {
    return { x: Math.round(at[0] * 10) / 10, z: Math.round(at[1] * 10) / 10, ...this.brush };
  }

  private async brushStroke(at: [number, number], save: boolean): Promise<void> {
    this.brushPending = at;
    this.dirtyOverlay = true;
    let out: unknown;
    let error: string | undefined;
    try {
      const b = this.brushArgs(at);
      const strength = Math.min(1, Math.max(0.01, b.amount));
      out =
        b.mode === 'colour'
          ? await this.api.terrainColour(
              this.worldId,
              {
                x: b.x,
                z: b.z,
                radius: b.radius,
                hardness: b.hardness,
                strength,
                rgb: this.surface.colour,
              },
              save,
            )
          : b.mode === 'water'
            ? await this.api.waterEdit(
                this.worldId,
                { x: b.x, z: b.z, radius: b.radius, ...this.surface.water },
                save,
              )
            : b.mode === 'paint' || b.mode === 'erase'
              ? await this.api.terrainPaint(
                  this.worldId,
                  {
                    x: b.x,
                    z: b.z,
                    radius: b.radius,
                    hardness: b.hardness,
                    strength,
                    texture: this.paintTexture,
                    erase: b.mode === 'erase',
                  },
                  save,
                )
              : await this.api.terrainEdit(this.worldId, { ...b, ...this.brushExtra }, save);
      if (save) {
        this.brushPending = null;
        this.setStatus(
          'saved the stroke to the editor layer (the game shows it after a server restart)',
        );
        void this.refreshLayer();
        this.world.reload();
      }
    } catch (e) {
      error = e instanceof EditorApiError ? e.message : errText(e);
    }
    const save2 = el('button', { class: 'primary' }, 'Save this stroke');
    save2.addEventListener('click', () => void this.brushStroke(at, true));
    const drop = el('button', {}, 'Discard');
    drop.addEventListener('click', () => {
      this.brushPending = null;
      this.dirtyOverlay = true;
      this.renderProps();
    });
    save2.toggleAttribute('disabled', save || error !== undefined);
    const nodes: Node[] = [
      el('h2', {}, `Terrain ${this.brush.mode}`),
      el(
        'p',
        { class: 'meta' },
        `at ${String(this.brushArgs(at).x)}, ${String(this.brushArgs(at).z)} · radius ${String(this.brush.radius)} m`,
      ),
      el('div', { class: 'buttons' }, save2, drop),
    ];
    if (error) nodes.push(el('pre', { class: 'error' }, error));
    if (out !== undefined) nodes.push(el('pre', { class: 'diff' }, JSON.stringify(out, null, 2)));
    this.props.replaceChildren(...nodes);
  }

  private renderProps(diff?: unknown, error?: string): void {
    // a selection or the brush closes the World settings panel
    if (
      this.worldPanel &&
      (this.selectedObj ||
        this.selectedRegion ||
        this.selectedNpc ||
        this.selected ||
        (this.brushOn && !this.brushPending))
    ) {
      this.worldPanel = null;
      this.dirtyOverlay = true;
    }
    if (this.worldPanel) {
      if (this.props.firstChild !== this.worldPanel.root)
        this.props.replaceChildren(this.worldPanel.root);
      return;
    }
    if (this.group.size > 0) {
      if (this.selectedObj || this.selectedNpc || this.selectedRegion || this.selected)
        this.group.clear();
      else if (!(this.brushOn && !this.brushPending)) {
        this.props.replaceChildren(this.group.panel(), this.lockSwitch());
        return;
      }
    }
    if (this.brushOn && !this.brushPending) {
      this.props.replaceChildren(
        el('h2', {}, 'Terrain brush'),
        el(
          'p',
          { class: 'help' },
          'Click the ground. With "save each click at once" every click is saved and the view reloads ' +
            '(the layer list reverts); without it a dry run shows first. Edge vertices of neighbouring lands ' +
            'change together; walk / fly flags stay. The game itself shows it after a server restart.',
        ),
      );
      return;
    }
    if (this.selectedObj) {
      this.renderObjectProps(this.selectedObj, diff, error);
      return;
    }
    if (this.selectedRegion) {
      this.renderRegionProps(this.selectedRegion, diff, error);
      return;
    }
    if (this.selectedNpc) {
      this.renderNpcProps(this.selectedNpc, diff, error);
      return;
    }
    const r = this.selected;
    if (!r) {
      this.props.replaceChildren(
        el('h2', {}, 'Nothing selected'),
        el(
          'p',
          { class: 'help' },
          'Click a spawn rect or an NPC on the ground, or a row of a list.',
        ),
      );
      return;
    }
    const d = this.draft ?? this.draftOf(r);
    const num = (
      label: string,
      value: number,
      set: (v: number) => void,
      step = '1',
    ): HTMLElement => {
      const input = el('input', { type: 'number', step, value: String(value) });
      input.addEventListener('change', () => {
        const v = Number(input.value);
        if (!Number.isFinite(v)) return;
        this.ensureDraft();
        if (this.draft) set(v);
        this.dirtyOverlay = true;
        this.renderProps();
      });
      return el('label', {}, el('span', {}, label), input);
    };
    const changes = this.changes();
    const none = Object.keys(changes).length === 0;
    const out: Node[] = [
      el('h2', {}, r.what),
      el(
        'p',
        { class: 'meta' },
        `respawn #${String(r.id)} · ${r.type} ${String(r.index)}${r.level !== undefined ? ` · level ${String(r.level)}` : ''}`,
      ),
      num('count', d.count, (v) => {
        if (this.draft) this.draft.count = Math.round(v);
      }),
      num('respawn time (s)', d.time, (v) => {
        if (this.draft) this.draft.time = Math.round(v);
      }),
      num('aggressive', d.aggressive, (v) => {
        if (this.draft) this.draft.aggressive = Math.round(v);
      }),
      el('h3', {}, 'Spawn rect'),
      el(
        'div',
        { class: 'grid4' },
        ...(['x1', 'z1', 'x2', 'z2'] as const).map((label, i) =>
          num(label, d.rect[i] ?? 0, (v) => {
            if (this.draft) this.draft.rect[i] = Math.round(v);
          }),
        ),
      ),
      el('h3', {}, 'Position'),
      el(
        'div',
        { class: 'grid3' },
        ...(['x', 'y', 'z'] as const).map((label, i) =>
          num(
            label,
            Math.round((d.pos[i] ?? 0) * 100) / 100,
            (v) => {
              if (this.draft) this.draft.pos[i] = v;
            },
            '0.01',
          ),
        ),
      ),
      spawnTab(r, this.spawnDraft, this.names, () => {
        this.renderProps();
      }),
      this.editButtons(
        !none,
        (save) => this.submit(save),
        () => {
          this.draft = null;
          this.spawnDraft = {};
        },
      ),
      this.deleteButton('Delete spawn'),
      el(
        'p',
        { class: 'help' },
        none ? 'No changes.' : `Changed: ${Object.keys(changes).join(', ')}`,
      ),
    ];
    // a ctrl spawned by this line: its element is on the line (ATools' Control tab for a respawn)
    if (r.type === 'ctrl')
      out.push(
        this.cachedTab(`ctrl-respawn:${String(r.id)}`, () =>
          ctrlTab(
            this.api,
            this.worldId,
            { respawn: r.id },
            () => {
              this.extraTab = null;
              void this.refreshLayer();
            },
            (t, e) => {
              this.setStatus(t, e);
            },
          ),
        ),
      );
    if (error) out.push(el('pre', { class: 'error' }, error));
    if (diff !== undefined) out.push(el('pre', { class: 'diff' }, JSON.stringify(diff, null, 2)));
    this.props.replaceChildren(...out);
  }

  /** The cached extra form for `key` in this world, built by `make` the first time. */
  private cachedTab(key: string, make: () => HTMLElement): HTMLElement {
    const k = `${String(this.worldId)}:${key}`;
    if (this.extraTab?.key !== k) this.extraTab = { key: k, el: make() };
    return this.extraTab.el;
  }

  /** Opens the World settings panel (the `.wld` and the continents) on the right. */
  private worldSettingsButton(): HTMLElement {
    const b = el('button', {}, 'World settings and continents');
    b.addEventListener('click', () => {
      this.select(null);
      this.clearObject();
      this.selectedRegion = null;
      this.selectedNpc = null;
      this.worldPanel = new WorldSettingsPanel(this.api, this.worldId, (saved) => {
        this.dirtyOverlay = true;
        if (saved) void this.refreshLayer();
      });
      this.renderProps();
    });
    return b;
  }

  private viewSwitches(): HTMLElement {
    const sw = (label: string, key: keyof typeof this.view, title?: string): HTMLElement => {
      const box = el('input', { type: 'checkbox' });
      box.checked = this.view[key];
      box.addEventListener('change', () => {
        this.view[key] = box.checked;
        this.dirtyOverlay = true;
        this.labelsT = 0;
        if (key === 'collision') this.objCentre = null;
      });
      return el('label', { class: 'check', ...(title ? { title } : {}) }, box, ` ${label}`);
    };
    const hourOut = el('span', {}, `${String(this.hour)}:00`);
    const hour = el('input', {
      type: 'range',
      min: '1',
      max: '24',
      step: '1',
      value: String(this.hour),
    });
    hour.addEventListener('input', () => {
      this.hour = Number(hour.value);
      hourOut.textContent = `${String(this.hour)}:00`;
    });
    const camBtn = (label: string, title: string, pitch: number, yaw?: number): HTMLElement => {
      const b = el('button', { type: 'button', title }, label);
      b.addEventListener('click', () => {
        this.cam.pitch = pitch;
        if (yaw !== undefined) this.cam.yaw = yaw;
        this.dirtyOverlay = true;
      });
      return b;
    };
    return el(
      'div',
      { class: 'view' },
      sw('3D objects', 'objects3d'),
      sw('spawn rects', 'spawns'),
      sw('NPC marks', 'npcs'),
      sw('names', 'names'),
      sw('monster / NPC models', 'models'),
      sw('ground attributes (no walk / fly, die)', 'attributes'),
      sw('collision boxes', 'collision', "The box around each static object's collision (red)"),
      el(
        'div',
        { class: 'grids' },
        el('span', {}, 'grid: '),
        sw('land', 'gridLand', 'Land borders: one .lnd file each (128 cells)'),
        sw('patch', 'gridPatch', 'Patches: 16 cells (texture layers and water are per patch)'),
        sw('cell', 'gridUnit', 'Heightmap cells (MPU metres; drawn near the view only)'),
      ),
      sw('fog', 'fog'),
      sw('sky', 'sky'),
      sw('editing light (bright, no shading by the hour)', 'editLight'),
      sw('wireframe', 'wireframe'),
      el('label', { class: 'hour' }, el('span', {}, 'game hour '), hour, hourOut),
      el(
        'div',
        { class: 'buttons' },
        camBtn('top view', 'Look straight down, north up', 89, 0),
        camBtn('front view', 'Look along the ground', 8),
        camBtn('45°', 'The default angle', 45),
      ),
    );
  }

  /** The grids the view switches ask for (sizes from the world's MPU; the denser ones only near the view). */
  private grids(): GridSpec[] {
    const m = this.mpu;
    const out: GridSpec[] = [];
    if (this.view.gridLand) out.push({ kind: 'gridLand', step: 128 * m, half: 1200, sample: 8 });
    if (this.view.gridPatch) out.push({ kind: 'gridPatch', step: 16 * m, half: 320, sample: 4 });
    if (this.view.gridUnit) out.push({ kind: 'gridUnit', step: m, half: 60, sample: m });
    return out;
  }

  /** The light filter of the view switches (fog, editing light), or null when the game's light is drawn as is. */
  private envFilter(): ((e: EnvLight) => EnvLight) | null {
    const { fog, editLight } = this.view;
    if (fog && !editLight) return null;
    return (e) => ({
      ...e,
      ...(fog ? {} : { fogStart: 100000, fogEnd: 200000 }),
      ...(editLight
        ? {
            dif: [0.75, 0.75, 0.75] as const,
            amb: [0.7, 0.7, 0.7] as const,
            dirThree: [-0.3, -0.9, 0.3] as const,
            night: false,
          }
        : {}),
    });
  }

  /**
   * Wireframe on every material of the world (lands and models stream in: called again now and then). The handles of
   * `gizmo.ts` (three.js TransformControls) share the scene and keep their own look; each material gets its own
   * setting back when wireframe goes off.
   */
  private applyWireframe(t: number): void {
    const on = this.view.wireframe;
    if (on === this.wireApplied.on && (!on || t - this.wireApplied.t < 1000)) return;
    this.wireApplied = { on, t };
    const walk = (o: Object3D): void => {
      if (
        o.type.startsWith('TransformControls') ||
        (o as { isLineSegments?: boolean }).isLineSegments
      )
        return;
      const m = (o as { material?: unknown }).material;
      for (const mat of Array.isArray(m) ? m : m ? [m] : []) {
        const w = mat as { wireframe?: boolean };
        if (typeof w.wireframe !== 'boolean') continue;
        if (on) {
          if (!this.wireOwn.has(w)) this.wireOwn.set(w, w.wireframe);
          w.wireframe = true;
        } else {
          w.wireframe = this.wireOwn.get(w) ?? false;
        }
      }
      for (const c of o.children) walk(c);
    };
    walk(this.world.renderer.scene);
    if (!on) this.wireOwn = new WeakMap();
  }

  /** Undo or redo the last edit (Ctrl+Z, Ctrl+Y); the view reloads. */
  private async stepEdit(action: 'undo' | 'redo'): Promise<void> {
    try {
      const out = (await this.api.step(action)) as Record<string, unknown> | null;
      const label = out?.[action];
      this.setStatus(typeof label === 'string' ? `${action}: ${label}` : `nothing to ${action}`);
      this.draft = null;
      this.npcDraft = null;
      this.regionDraft = null;
      this.objDraft = null;
      this.areaCentre = null;
      this.objCentre = null;
      this.world.reload();
      await this.refreshLayer();
      this.renderProps();
    } catch (e) {
      this.setStatus(errText(e), true);
    }
  }

  /** The texture on top at `(x, z)` (the last enabled layer with alpha there) as `id file`, or ''. */
  private textureAt(x: number, z: number): string {
    const id = this.textureIdAt(x, z);
    if (id === null) return '';
    const t = this.world.textures.find((r) => r.id === id);
    return `${String(id)} ${t?.file ?? '?'}`;
  }

  /** The id of the texture on top at (x, z) (the eyedropper), null where no land is loaded. */
  private textureIdAt(x: number, z: number): number | null {
    const span = 128 * this.mpu;
    const lx = Math.floor(x / span);
    const lz = Math.floor(z / span);
    const ld = this.world.renderer.worldScene?.terrain.landData(lx, lz);
    if (!ld) return null;
    const tx = Math.min(112, Math.max(0, Math.round(((x - lx * span) / span) * 112)));
    const tz = Math.min(112, Math.max(0, Math.round(((z - lz * span) / span) * 112)));
    const patch = Math.min(15, Math.floor(tz / 7)) * 16 + Math.min(15, Math.floor(tx / 7));
    for (let k = ld.layers.length - 1; k >= 0; k -= 1) {
      const l = ld.layers[k];
      if (!l) continue;
      const enabled = (((l.patchMask[patch >> 5] ?? 0) >>> (patch & 31)) & 1) === 1;
      const a = k === 0 ? 255 : (ld.alpha[k * 16384 + tz * 128 + tx] ?? 0);
      if (enabled && a > 0) return l.textureId;
    }
    return null;
  }

  /** The land under world (x, z) and the fractions 0..1 of the point in it. */
  private landAt(
    x: number,
    z: number,
  ): { ld: LandData; fx: number; fz: number; land: [number, number] } | null {
    const span = 128 * this.mpu;
    const lx = Math.floor(x / span);
    const lz = Math.floor(z / span);
    const ld = this.world.renderer.worldScene?.terrain.landData(lx, lz);
    if (!ld) return null;
    return { ld, fx: (x - lx * span) / span, fz: (z - lz * span) / span, land: [lx, lz] };
  }

  /** Alt + click in the colour or water mode: takes the value under the mouse. */
  private pickSurface(g: readonly [number, number, number]): void {
    const at = this.landAt(g[0], g[2]);
    if (!at) return;
    if (this.brush.mode === 'colour') {
      const c = this.surface.pickColour(at.ld, at.fx, at.fz);
      if (c) this.setStatus(`picked colour ${c}`);
    } else {
      this.setStatus(`picked ${this.surface.pickWater(at.ld, at.fx, at.fz, g[1])}`);
    }
  }

  /** The layers mode: the Layers panel of the land under (x, z). */
  private async showLayers(x: number, z: number): Promise<void> {
    const at = this.landAt(x, z);
    if (!at) return;
    const name = (id: number): string => {
      const t = this.world.textures.find((r) => r.id === id);
      return t ? `${t.file} (${String(id)})` : String(id);
    };
    this.props.replaceChildren(
      el('h2', {}, `Layers of land ${String(at.land[0])}, ${String(at.land[1])}`),
      el('p', { class: 'meta' }, 'loading…'),
    );
    const panel = await this.surface.layersPanel(
      this.api,
      this.worldId,
      at.land,
      name,
      (id) => {
        this.texPicker?.pick(id);
        this.setStatus(`the paint brush now paints ${name(id)}`);
      },
      () => {
        void this.refreshLayer();
        this.world.reload();
      },
    );
    this.props.replaceChildren(panel);
  }

  private hoverAt(e: MouseEvent): void {
    const g = this.groundAt(e);
    if (!g) {
      this.hover.textContent = '';
      return;
    }
    const span = 128 * this.mpu;
    const [x, y, z] = g;
    const lx = Math.floor(x / span);
    const lz = Math.floor(z / span);
    const ld = this.world.renderer.worldScene?.terrain.landData(lx, lz);
    const vx = Math.round((x - lx * span) / this.mpu);
    const vz = Math.round((z - lz * span) / this.mpu);
    const attr = ld?.attrs[vz * 129 + vx] ?? 0;
    const flags = ['', 'no walk', 'no fly', 'no move', 'die'][attr] ?? `attr ${String(attr)}`;
    const npc = this.npcs.find(
      (n) => Math.hypot(n.pos[0] - x, n.pos[2] - z) < this.handleSize() * 1.2,
    );
    const sp = pickRect(this.respawns, x, z);
    const over = npc ? npc.name : sp ? `${sp.what} #${String(sp.id)}` : '';
    const tex = this.textureAt(x, z);
    this.hover.textContent = [
      `x ${x.toFixed(1)}  y ${y.toFixed(2)}  z ${z.toFixed(1)}`,
      `land ${String(lx)}-${String(lz)}`,
      flags,
      tex ? `texture ${tex}` : '',
      over,
    ]
      .filter((t) => t !== '')
      .join('  ·  ');
  }

  /** Places the name labels of the spawns and NPCs near the view (every 150 ms). */
  private placeLabels(t: number): void {
    if (t - this.labelsT < 150) return;
    this.labelsT = t;
    if (!this.view.names) {
      this.labels.replaceChildren();
      return;
    }
    const cam = this.world.renderer.cameraRig.camera;
    const w = this.canvas.clientWidth;
    const h = this.canvas.clientHeight;
    const [cx, , cz] = this.cam.target;
    const reach = this.cam.dist * 2.5;
    const items: { text: string; x: number; z: number; cls: string }[] = [];
    if (this.view.spawns)
      for (const r of this.respawns) {
        const n = normRect(r.rect);
        items.push({ text: r.what, x: (n[0] + n[2]) / 2, z: (n[1] + n[3]) / 2, cls: r.type });
      }
    if (this.view.npcs)
      for (const n of this.npcs)
        items.push({ text: n.name, x: n.pos[0], z: n.pos[2], cls: n.type });
    const v = new Vector3();
    const out: HTMLElement[] = [];
    for (const it of items) {
      if (Math.hypot(it.x - cx, it.z - cz) > reach) continue;
      v.set(it.x, this.world.height(it.x, it.z) + 2, -it.z).project(cam);
      if (v.z > 1 || v.x < -1 || v.x > 1 || v.y < -1 || v.y > 1) continue;
      const label = el('span', { class: `label ${it.cls}` }, it.text);
      label.style.left = `${String(((v.x + 1) / 2) * w)}px`;
      label.style.top = `${String(((1 - v.y) / 2) * h)}px`;
      out.push(label);
      if (out.length >= 80) break;
    }
    this.labels.replaceChildren(...out);
  }

  /**
   * A button that asks on the page itself (no browser dialog: the Claude app's browser pane answers `confirm()` with
   * "no"): the first click turns it into `ask` for 4 s, a second click runs `act`, then the view reloads.
   */
  private confirmButton(label: string, ask: string, act: () => Promise<void>): HTMLButtonElement {
    const b = el('button', {}, label);
    let armed: number | null = null;
    b.addEventListener('click', () => {
      if (armed === null) {
        b.textContent = ask;
        b.classList.add('danger');
        armed = window.setTimeout(() => {
          armed = null;
          b.textContent = label;
          b.classList.remove('danger');
        }, 4000);
        return;
      }
      window.clearTimeout(armed);
      armed = null;
      b.disabled = true;
      void act()
        .then(() => {
          this.areaCentre = null;
          this.objCentre = null;
          this.world.reload();
          this.setStatus(
            `${label}: done; the game reads the originals again after a server restart`,
          );
          return this.refreshLayer();
        })
        .catch((e: unknown) => {
          this.setStatus(errText(e), true);
          b.disabled = false;
        });
    });
    return b;
  }

  private async refreshLayer(): Promise<void> {
    // an edit may have changed the ground attributes: load them again
    this.attrCentre = null;
    // and the continents (the navigator draws them)
    this.navigator.refreshContinents(this.worldId);
    try {
      const out = (await this.api.layerList()) as {
        files?: { path: string; base_warning?: string | null }[];
        undo?: string[];
        redo?: string[];
      } | null;
      const files = out?.files ?? [];
      this.undoLabel = out?.undo?.[0] ?? null;
      this.redoLabel = out?.redo?.[0] ?? null;
      const undo = el('button', {}, this.undoLabel ? `Undo: ${this.undoLabel}` : 'Undo');
      const redo = el('button', {}, this.redoLabel ? `Redo: ${this.redoLabel}` : 'Redo');
      undo.toggleAttribute('disabled', !this.undoLabel);
      redo.toggleAttribute('disabled', !this.redoLabel);
      undo.addEventListener('click', () => void this.stepEdit('undo'));
      redo.addEventListener('click', () => void this.stepEdit('redo'));
      this.layerBox.replaceChildren(
        ...files.map((f) => {
          const revert = this.confirmButton('revert', 'confirm revert?', async () => {
            await this.api.layerRevert(f.path);
          });
          return el(
            'div',
            { class: 'file' },
            el('span', {}, f.path),
            revert,
            f.base_warning ? el('em', {}, f.base_warning) : '',
          );
        }),
      );
      if (files.length === 0) this.layerBox.append(el('p', { class: 'help' }, 'no edited files'));
      const all = this.confirmButton(
        'Revert all',
        `confirm: revert all ${String(files.length)}?`,
        async () => {
          for (const f of files) await this.api.layerRevert(f.path);
        },
      );
      all.toggleAttribute('disabled', files.length === 0);
      this.layerBox.prepend(el('div', { class: 'buttons undo' }, undo, redo, all));
    } catch (e) {
      this.layerBox.replaceChildren(el('p', { class: 'error' }, errText(e)));
    }
  }

  private async find(q: string): Promise<void> {
    if (q.trim() === '') return;
    try {
      const out = (await this.api.find(this.worldId, q.trim(), [
        this.cam.target[0],
        this.cam.target[2],
      ])) as Record<string, unknown> | null;
      const hits: { label: string; x: number; z: number; respawn?: Respawn; npc?: Npc }[] = [];
      const take = (list: unknown, label: (o: Record<string, unknown>) => string): void => {
        if (!Array.isArray(list)) return;
        for (const o of list as Record<string, unknown>[]) {
          const p = (o['pos'] ?? o['lodestar'] ?? o['centre']) as number[] | undefined;
          const rect = o['rect'] as number[] | undefined;
          let x: number | undefined;
          let z: number | undefined;
          if (Array.isArray(p) && p.length >= 3) [x, , z] = p;
          else if (Array.isArray(p) && p.length === 2) [x, z] = p;
          else if (Array.isArray(rect) && rect.length === 4) {
            x = ((rect[0] ?? 0) + (rect[2] ?? 0)) / 2;
            z = ((rect[1] ?? 0) + (rect[3] ?? 0)) / 2;
          }
          if (x === undefined || z === undefined) continue;
          // a respawn hit carries the whole record (`respawn_json`): a click selects it
          const respawn =
            typeof o['id'] === 'number' && Array.isArray(rect)
              ? (o as unknown as Respawn)
              : undefined;
          // an NPC or ctrl hit (`dyo_json`: type "mover" for an NPC): a click selects it
          const npc =
            !respawn && typeof o['id'] === 'number' && Array.isArray(p) && p.length >= 3
              ? ({
                  id: o['id'],
                  name: typeof o['name'] === 'string' ? o['name'] : '?',
                  type: o['type'] === 'mover' ? 'npc' : String(o['type']),
                  pos: [p[0] ?? 0, p[1] ?? 0, p[2] ?? 0],
                  angle: typeof o['angle'] === 'number' ? o['angle'] : 0,
                } satisfies Npc)
              : undefined;
          hits.push({
            label: label(o),
            x,
            z,
            ...(respawn ? { respawn } : {}),
            ...(npc ? { npc } : {}),
          });
        }
      };
      const name = (o: Record<string, unknown>): string => {
        for (const k of ['what', 'name', 'key', 'model']) {
          const v = o[k];
          if (typeof v === 'string' && v !== '') return v;
        }
        return '?';
      };
      take(out?.['towns'], (o) => `town ${name(o)}`);
      take(out?.['respawns'], (o) => `${name(o)} #${String(o['id'])}`);
      take(out?.['npcs_and_ctrls'], (o) => `NPC ${name(o)}`);
      take(out?.['places'], (o) => `place ${name(o)}`);
      this.findOut.replaceChildren(
        ...hits.slice(0, 12).map((h) => {
          const b = el('button', { class: 'row' }, h.label);
          b.addEventListener('click', () => {
            this.cam.moveTo(h.x, h.z);
            if (h.respawn) this.select(h.respawn);
            if (h.npc) this.selectNpc(h.npc);
          });
          return b;
        }),
      );
      if (hits.length === 0) this.findOut.textContent = 'nothing found';
    } catch (e) {
      this.findOut.textContent = errText(e);
    }
  }

  // ---- state ---------------------------------------------------------------------------------------------------

  private setWorld(id: number, worlds: WorldInfo[], jump: boolean): void {
    const info = worlds.find((w) => w.ids.some((i) => i.id === id));
    const desc = this.world.show(id);
    if (!desc) {
      this.setStatus(`world ${String(id)} is not in the client data`, true);
      return;
    }
    this.worldId = id;
    this.worldFolder = info?.folder ?? '';
    this.worldSelect.value = String(id);
    this.worldSize = [desc.landsW * 128 * desc.mpu, desc.landsH * 128 * desc.mpu];
    this.mpu = desc.mpu;
    if (jump || this.cam.target[0] <= 0 || this.cam.target[0] >= this.worldSize[0]) {
      this.cam.moveTo(this.worldSize[0] / 2, this.worldSize[1] / 2);
    }
    this.navigator.setWorld(id, desc, [this.cam.target[0], this.cam.target[2]]);
    this.selected = null;
    this.draft = null;
    this.selectedNpc = null;
    this.npcDraft = null;
    this.selectedRegion = null;
    this.regionDraft = null;
    this.clearObject();
    this.objects = [];
    this.objCentre = null;
    this.npcs = [];
    this.findOut.replaceChildren();
    this.respawns = [];
    this.regions = [];
    this.areaCentre = null;
    this.renderProps();
    this.setStatus(`${info?.folder ?? desc.folder}: ${String(info?.respawns ?? '?')} respawns`);
  }

  private draftOf(r: Respawn): Draft {
    return {
      rect: [...normRect(r.rect)],
      pos: [r.pos[0], r.pos[1], r.pos[2]],
      count: r.max_count,
      time: r.respawn_s,
      aggressive: r.aggressive ?? 0,
    };
  }

  private ensureDraft(): void {
    if (this.selected && !this.draft) this.draft = this.draftOf(this.selected);
  }

  /** The fields of the draft that differ from the selected respawn (the arguments of `respawn_edit`). */
  private changes(): RespawnChange {
    const r = this.selected;
    if (!r) return {};
    // the Spawn tab's draft, without the fields set back to their stored value (undefined)
    const c = Object.fromEntries(
      Object.entries(this.spawnDraft).filter(([, v]) => v !== undefined),
    ) as RespawnChange;
    const d = this.draft;
    if (!d) return c;
    const n = normRect(r.rect);
    if (d.rect.some((v, i) => v !== n[i])) c.rect = [...d.rect];
    if (d.pos.some((v, i) => Math.abs(v - (r.pos[i] ?? 0)) > 0.005)) c.pos = [...d.pos];
    if (d.count !== r.max_count) c.count = d.count;
    if (d.time !== r.respawn_s) c.time = d.time;
    if (d.aggressive !== (r.aggressive ?? 0)) c.aggressive = d.aggressive;
    return c;
  }

  /** The placement fields of the NPC draft that differ from the selected NPC (the arguments of `npc_edit`). */
  private npcChanges(): NpcChange {
    const n = this.selectedNpc;
    if (!n) return {};
    const m = this.moverDraft;
    const c: NpcChange = {
      ...(m.key !== undefined ? { key: m.key } : {}),
      ...(m.index !== undefined ? { mover: m.index } : {}),
      ...(m.motion !== undefined ? { motion: m.motion } : {}),
      ...(m.ai !== undefined ? { ai: m.ai } : {}),
      ...(m.ai_state !== undefined ? { ai_state: m.ai_state } : {}),
      ...(m.belligerence !== undefined ? { belligerence: m.belligerence } : {}),
    };
    const d = this.npcDraft;
    if (!d) return c;
    if (d.pos.some((v, i) => Math.abs(v - (n.pos[i] ?? 0)) > 0.005)) c.pos = [...d.pos];
    if (Math.abs(d.angle - n.angle) > 0.005) c.angle = d.angle;
    return c;
  }

  private selectNpc(n: Npc): void {
    this.deleteArmed = false;
    if (n.id !== this.selectedNpc?.id) {
      this.npcDraft = null;
      this.moverDraft = {};
    }
    this.selectedNpc = n;
    this.clearObject();
    this.selectedRegion = null;
    this.regionDraft = null;
    this.selected = null;
    this.draft = null;
    this.dirtyOverlay = true;
    this.renderList();
    this.renderProps();
  }

  private async submitNpc(save: boolean): Promise<void> {
    const n = this.selectedNpc;
    if (!n) return;
    const c = this.npcChanges();
    if (Object.keys(c).length === 0) return;
    try {
      const out = await this.api.npcEdit(this.worldId, n.id, c, save);
      if (save) {
        this.npcDraft = null;
        this.moverDraft = {};
        this.areaCentre = null;
        this.setStatus(
          `saved ${n.name} (#${String(n.id)}) to the editor layer; restart the game server to see it in game`,
        );
        void this.refreshLayer();
      }
      this.renderProps(out);
    } catch (e) {
      this.renderProps(undefined, e instanceof EditorApiError ? e.message : errText(e));
    }
  }

  private objKey(o: StaticObject): string {
    return `${String(o.land[0])}-${String(o.land[1])}:${String(o.ordinal)}`;
  }

  /** The handles follow the selected object's draft (or its stored placement). */
  private syncGizmo(): void {
    const o = this.selectedObj;
    this.gizmo.attach(o ? (this.objDraft ?? objPlacement(o)) : null);
  }

  private gizmoBar(): HTMLElement {
    const g = this.gizmo;
    const modes: [GizmoMode, string][] = [
      ['off', 'off'],
      ['move', 'move (G)'],
      ['turn', 'turn (R)'],
      ['scale', 'scale (T)'],
    ];
    const buttons = modes.map(([m, label]) => {
      const b = el('button', { class: g.mode === m ? 'primary' : '' }, label);
      b.addEventListener('click', () => {
        this.setGizmo(m);
      });
      return b;
    });
    const check = (label: string, value: boolean, set: (v: boolean) => void): HTMLElement => {
      const i = el('input', { type: 'checkbox' });
      i.checked = value;
      i.addEventListener('change', () => {
        set(i.checked);
        g.apply();
      });
      return el('label', { class: 'check' }, i, ` ${label}`);
    };
    return el(
      'div',
      {},
      el('h3', {}, 'Handles'),
      el('div', { class: 'buttons undo' }, ...buttons),
      this.lockSwitch(),
      el(
        'div',
        { class: 'buttons undo' },
        check('lock x', g.locks.x, (v) => (g.locks.x = v)),
        check('lock y', g.locks.y, (v) => (g.locks.y = v)),
        check('lock z', g.locks.z, (v) => (g.locks.z = v)),
      ),
      el(
        'div',
        { class: 'buttons undo' },
        check('uniform scale', g.uniform, (v) => (g.uniform = v)),
        check('snap (1 m, 15°, 0.1)', g.snap, (v) => (g.snap = v)),
      ),
    );
  }

  /**
   * ATools' "delete all objects" (`CObjectDeleteCommand::DeleteAll`): every static object and / or effect of the world,
   * or of a square around the view's centre, as one undo step (`objects_delete_all`). Check first (the counts), then
   * the red button saves. NPCs, ctrls, spawns and regions stay.
   */
  private deleteAllPanel(): HTMLElement {
    const box = el('div', { class: 'delete-all' });
    const st = {
      scope: 'view',
      size: 100,
      kind: 'all',
      ready: null as null | { args: Record<string, unknown>; text: string },
    };
    const args = (): Record<string, unknown> => {
      const a: Record<string, unknown> = { world: this.worldId, kind: st.kind };
      if (st.scope === 'view') {
        const [x, , z] = this.cam.target;
        const h = st.size / 2;
        a['area'] = [x - h, z - h, x + h, z + h].map((v) => Math.round(v * 100) / 100);
      }
      return a;
    };
    const draw = (msg?: Node): void => {
      const scope = el('select', {});
      for (const [v, t] of [
        ['view', 'a square around the view'],
        ['world', 'the whole world'],
      ] as const) {
        const o = el('option', { value: v }, t);
        o.selected = st.scope === v;
        scope.append(o);
      }
      scope.addEventListener('change', () => {
        st.scope = scope.value;
        st.ready = null;
        draw();
      });
      const kind = el('select', {});
      for (const [v, t] of [
        ['all', 'objects and effects'],
        ['object', 'objects'],
        ['sfx', 'effects'],
      ] as const) {
        const o = el('option', { value: v }, t);
        o.selected = st.kind === v;
        kind.append(o);
      }
      kind.addEventListener('change', () => {
        st.kind = kind.value;
        st.ready = null;
        draw();
      });
      const size = el('input', { type: 'number', step: '10', min: '1', value: String(st.size) });
      size.addEventListener('change', () => {
        const v = Number(size.value);
        if (Number.isFinite(v) && v > 0) st.size = v;
        st.ready = null;
        draw();
      });
      const check = el('button', { type: 'button' }, 'Check');
      check.addEventListener('click', () => {
        const a = args();
        void this.api
          .call('objects_delete_all', a)
          .then((out) => {
            const o = out as { deleted_objects?: number; deleted_sfx?: number; files?: unknown[] };
            const n = (o.deleted_objects ?? 0) + (o.deleted_sfx ?? 0);
            if (n === 0) {
              st.ready = null;
              draw(el('p', { class: 'help' }, 'Nothing to delete there.'));
              return;
            }
            st.ready = {
              args: a,
              text: `${String(o.deleted_objects ?? 0)} objects, ${String(o.deleted_sfx ?? 0)} effects in ${String(o.files?.length ?? 0)} land file(s)`,
            };
            draw();
          })
          .catch((e: unknown) => {
            draw(el('pre', { class: 'error' }, errText(e)));
          });
      });
      const parts: Node[] = [
        el('h3', {}, 'Delete all objects'),
        el('label', {}, el('span', {}, 'where'), scope),
        ...(st.scope === 'view' ? [el('label', {}, el('span', {}, 'side (m)'), size)] : []),
        el('label', {}, el('span', {}, 'what'), kind),
        el('div', { class: 'buttons' }, check),
      ];
      const ready = st.ready;
      if (ready) {
        const go = el('button', { type: 'button', class: 'danger armed' }, `Delete ${ready.text}`);
        go.addEventListener('click', () => {
          st.ready = null;
          if (ready.args['world'] !== this.worldId) {
            draw(el('p', { class: 'help' }, 'The world changed since the check: check again.'));
            return;
          }
          void this.api
            .call('objects_delete_all', { ...ready.args, save: true })
            .then(() => {
              this.setStatus(`deleted ${ready.text} (one undo step: Ctrl + Z brings them back)`);
              this.group.clear();
              this.clearObject();
              this.objCentre = null;
              this.world.reload();
              void this.refreshLayer();
              draw(el('p', { class: 'help' }, `Deleted ${ready.text}.`));
            })
            .catch((e: unknown) => {
              draw(el('pre', { class: 'error' }, errText(e)));
            });
        });
        parts.push(el('p', { class: 'help' }, `Will delete ${ready.text}:`), go);
      }
      parts.push(
        el(
          'p',
          { class: 'help' },
          'NPCs, ctrls, spawns and regions stay. One undo step. The square is centred on the view; Check counts first.',
        ),
      );
      if (msg) parts.push(msg);
      box.replaceChildren(...parts);
    };
    draw();
    return box;
  }

  /** Something is selected that the lock can hold: a static object, the group or an NPC / ctrl. */
  private hasSelection(): boolean {
    return this.group.size > 0 || this.selectedObj !== null || this.selectedNpc !== null;
  }

  /** The lock is on and holds something. */
  private locked(): boolean {
    if (this.selectionLocked && !this.hasSelection()) this.selectionLocked = false;
    return this.selectionLocked;
  }

  private setLock(on: boolean): void {
    if (on && !this.hasSelection()) {
      this.setStatus('select an object (or a group, an NPC) first; L locks it');
      return;
    }
    this.selectionLocked = on;
    this.setStatus(
      on
        ? 'selection locked: clicks keep it, a left drag anywhere moves it (L unlocks)'
        : 'selection unlocked',
    );
    this.renderProps();
  }

  /** The lock switch of the object, group and NPC panels. */
  private lockSwitch(): HTMLElement {
    const i = el('input', { type: 'checkbox' });
    i.checked = this.locked();
    i.addEventListener('change', () => {
      this.setLock(i.checked);
    });
    return el(
      'label',
      { class: 'check', title: 'Clicks keep the selection; a left drag anywhere moves it (L)' },
      i,
      ' lock the selection (L)',
    );
  }

  /** Ctrl + X: copy the object or the group, then delete it (one undo step), as ATools' cut. */
  private async cutSelection(): Promise<void> {
    const list = this.group.size
      ? [...this.group.items.values()]
      : this.selectedObj
        ? [this.selectedObj]
        : [];
    if (list.length === 0) return;
    this.selectionLocked = false;
    if (!this.group.size) {
      this.group.set(list);
      this.clearObject();
    }
    const n = await this.group.cut();
    if (n > 0) this.setStatus(`cut ${String(n)} object(s): Ctrl + V pastes at the mouse`);
    this.dirtyOverlay = true;
    this.renderProps();
  }

  private setGizmo(m: GizmoMode): void {
    this.gizmo.setMode(m);
    this.syncGizmo();
    this.renderProps();
  }

  private clearObject(): void {
    this.selectedObj = null;
    this.objDraft = null;
  }

  private objChanges(): ObjectChange {
    const o = this.selectedObj;
    const d = this.objDraft;
    if (!o || !d) return {};
    const c: ObjectChange = {};
    if (d.pos.some((v, i) => Math.abs(v - (o.pos[i] ?? 0)) > 0.005)) c.pos = [...d.pos];
    if (Math.abs(d.angle - o.angle) > 0.005) c.angle = d.angle;
    if (Math.abs(d.pitch - (o.pitch ?? 0)) > 0.005) c.pitch = d.pitch;
    if (Math.abs(d.roll - (o.roll ?? 0)) > 0.005) c.roll = d.roll;
    if (d.scale.some((v, i) => Math.abs(v - (o.scale[i] ?? 0)) > 0.0005)) c.scale = [...d.scale];
    return c;
  }

  private selectObject(o: StaticObject): void {
    this.deleteArmed = false;
    if (this.selectedObj && this.objKey(o) !== this.objKey(this.selectedObj)) this.objDraft = null;
    this.selectedObj = o;
    this.selected = null;
    this.draft = null;
    this.selectedNpc = null;
    this.npcDraft = null;
    this.selectedRegion = null;
    this.regionDraft = null;
    this.dirtyOverlay = true;
    this.renderList();
    this.renderProps();
  }

  private async submitObject(save: boolean): Promise<void> {
    const o = this.selectedObj;
    if (!o) return;
    const c = this.objChanges();
    if (Object.keys(c).length === 0) return;
    try {
      const out = await this.api.objectEdit(this.worldId, o, c, save);
      const moved = out as { moved_land?: unknown; land?: [number, number]; ordinal?: number };
      if (save && moved.moved_land && moved.land && moved.ordinal !== undefined) {
        // it now lives on another land: follow it there (the list reload finds it by land and ordinal)
        this.selectedObj = { ...o, land: moved.land, ordinal: moved.ordinal };
      }
      if (save) {
        this.objDraft = null;
        this.objCentre = null;
        this.setStatus(
          `saved ${o.model} (land ${o.land.join('-')}, #${String(o.ordinal)}) to the editor layer; ` +
            'the game shows it after a server restart',
        );
        void this.refreshLayer();
        this.world.reload();
      }
      this.renderProps(out);
    } catch (e) {
      this.renderProps(undefined, e instanceof EditorApiError ? e.message : errText(e));
    }
  }

  private renderObjectProps(o: StaticObject, diff?: unknown, error?: string): void {
    const d = this.objDraft ?? objPlacement(o);
    const num = (
      label: string,
      value: number,
      set: (v: number) => void,
      step = '0.01',
    ): HTMLElement => {
      const input = el('input', {
        type: 'number',
        step,
        value: String(Math.round(value * 1000) / 1000),
      });
      input.addEventListener('change', () => {
        const v = Number(input.value);
        if (!Number.isFinite(v)) return;
        this.objDraft ??= objPlacement(o);
        set(v);
        this.dirtyOverlay = true;
        this.renderProps();
      });
      return el('label', {}, el('span', {}, label), input);
    };
    const changes = this.objChanges();
    const changed = Object.keys(changes).length > 0;
    const out: Node[] = [
      el('h2', {}, o.model),
      el(
        'p',
        { class: 'meta' },
        `${o.table === 'sfx' ? 'static effect' : 'static object'} · land ${o.land.join('-')} · #${String(o.ordinal)}`,
      ),
      this.gizmoBar(),
      el('h3', {}, 'Position'),
      el(
        'div',
        { class: 'grid3' },
        ...(['x', 'y', 'z'] as const).map((label, i) =>
          num(label, d.pos[i] ?? 0, (v) => {
            if (this.objDraft) this.objDraft.pos[i] = v;
          }),
        ),
      ),
      el('h3', {}, 'Rotation (degrees)'),
      el(
        'div',
        { class: 'grid3' },
        num(
          'yaw',
          d.angle,
          (v) => {
            if (this.objDraft) this.objDraft.angle = v;
          },
          '1',
        ),
        num(
          'pitch',
          d.pitch,
          (v) => {
            if (this.objDraft) this.objDraft.pitch = v;
          },
          '1',
        ),
        num(
          'roll',
          d.roll,
          (v) => {
            if (this.objDraft) this.objDraft.roll = v;
          },
          '1',
        ),
      ),
      el('h3', {}, 'Scale'),
      el(
        'div',
        { class: 'grid3' },
        ...(['x', 'y', 'z'] as const).map((label, i) =>
          num(
            label,
            d.scale[i] ?? 1,
            (v) => {
              if (this.objDraft) this.objDraft.scale[i] = v;
            },
            '0.05',
          ),
        ),
      ),
      this.editButtons(
        changed,
        (save) => this.submitObject(save),
        () => {
          this.objDraft = null;
        },
      ),
      el(
        'p',
        { class: 'help' },
        changed ? `Changed: ${Object.keys(changes).join(', ')}` : 'No changes.',
      ),
      this.deleteButton('Delete object'),
      el(
        'p',
        { class: 'help' },
        'Moved onto another land, it moves to that land file (a land is 512 m on Madrigal). After Save the view reloads with it in its new place; the game shows it after a server restart. Delete key: delete (click twice).',
      ),
    ];
    if (error) out.push(el('pre', { class: 'error' }, error));
    if (diff !== undefined) out.push(el('pre', { class: 'diff' }, JSON.stringify(diff, null, 2)));
    this.props.replaceChildren(...out);
  }

  private deleteButton(label: string): HTMLElement {
    const b = el(
      'button',
      { class: `danger${this.deleteArmed ? ' armed' : ''}` },
      this.deleteArmed ? 'Click again to delete' : label,
    );
    b.addEventListener('click', () => {
      void this.deleteSelected();
    });
    return b;
  }

  /**
   * Deletes the selected object, NPC / ctrl or spawn: the first call arms, the second deletes (saved at once;
   * Ctrl+Z brings it back). The app's browser pane allows no confirm().
   */
  private async deleteSelected(): Promise<void> {
    const o = this.selectedObj;
    const n = this.selectedNpc;
    const r = this.selected;
    const what = o
      ? o.model
      : n
        ? `${n.name} (#${String(n.id)})`
        : r
          ? `the ${r.what} spawn (#${String(r.id)})`
          : null;
    if (!what) return;
    if (!this.deleteArmed) {
      this.deleteArmed = true;
      this.setStatus(`delete ${what}? Press Delete or click the button again`);
      this.renderProps();
      return;
    }
    this.deleteArmed = false;
    try {
      if (o) {
        await this.api.objectDelete(this.worldId, o);
        this.clearObject();
        this.objCentre = null;
        this.world.reload();
      } else if (n) {
        await this.api.npcDelete(this.worldId, n.id);
        this.selectedNpc = null;
        this.npcDraft = null;
      } else if (r) {
        await this.api.respawnDelete(this.worldId, r.id);
        this.selected = null;
        this.draft = null;
      }
      this.areaCentre = null;
      this.dirtyOverlay = true;
      this.setStatus(`deleted ${what}; Ctrl+Z brings it back`);
      void this.refreshLayer();
      this.renderProps();
    } catch (e) {
      this.setStatus(e instanceof EditorApiError ? e.message : errText(e), true);
      this.renderProps();
    }
  }

  /** Places the placer's next model, NPC or spawn at (x, z), saved at once. */
  private async placeObject(x: number, z: number): Promise<void> {
    const n = this.placer.next();
    if (!n) return;
    if (n.kind === 'npc' || n.kind === 'monster' || n.kind === 'ctrl' || n.kind === 'item') {
      try {
        const o = this.placer.opts;
        const out = (
          n.kind === 'npc'
            ? await this.api.npcAdd(this.worldId, n.model.key ?? '', x, z, n.angle)
            : n.kind === 'ctrl'
              ? await this.api.ctrlAdd(this.worldId, n.model.index, x, z, n.angle)
              : await this.api.respawnAdd(this.worldId, {
                  ...(n.kind === 'item' ? { kind: 'item' as const } : {}),
                  what: n.model.index,
                  x,
                  z,
                  count: o.count,
                  time: o.time,
                  aggressive: n.kind === 'item' ? 0 : o.aggressive,
                  half: o.half,
                })
        ) as { id: number; warnings?: string[] };
        this.placer.reroll();
        this.areaCentre = null;
        const warn = out.warnings?.length ? ` (${out.warnings.join('; ')})` : '';
        const what = { npc: 'NPC', ctrl: 'ctrl', monster: 'spawn', item: 'item spawn' }[n.kind];
        const fill = n.kind === 'ctrl' ? ' (empty: click it and fill its Control tab)' : '';
        this.setStatus(
          `added ${what} ${n.model.name} #${String(out.id)} at ${String(x)}, ${String(z)}${fill}${warn}; Ctrl+Z undoes`,
        );
        void this.refreshLayer();
      } catch (e) {
        this.setStatus(e instanceof EditorApiError ? e.message : errText(e), true);
      }
      return;
    }
    try {
      const out = (await this.api.objectAdd(this.worldId, {
        kind: n.kind === 'sfx' ? 'sfx' : 'object',
        model: n.model.index,
        x,
        z,
        ...(n.onTop ? { on_top: true } : {}),
        angle: n.angle,
        scale: n.scale,
      })) as { land: [number, number]; ordinal: number; warnings?: string[] };
      this.placer.reroll();
      this.objCentre = null;
      const warn = out.warnings?.length ? ` (${out.warnings.join('; ')})` : '';
      this.setStatus(
        `placed ${n.model.name} at ${String(x)}, ${String(z)} (land ${out.land.join('-')}, #${String(out.ordinal)})${warn}; Ctrl+Z undoes`,
      );
      void this.refreshLayer();
      this.world.reload();
    } catch (e) {
      this.setStatus(e instanceof EditorApiError ? e.message : errText(e), true);
    }
  }

  /**
   * The ghost: the placer's next model under the mouse, or else the selected object's draft (handles or fields) where
   * it will go. Objects only: the renderer draws no land sfx.
   */
  private updateGhost(t: number): void {
    const statics = this.world.renderer.worldScene?.statics ?? null;
    const n = this.placer.next();
    const at = this.placeAt;
    const o = this.selectedObj;
    const d = this.objDraft;
    interface Ghost {
      index: number;
      pos: [number, number, number];
      angle: number;
      pitch: number;
      roll: number;
      scale: [number, number, number];
    }
    let g: Ghost | null = null;
    if (n?.kind === 'object' && at) {
      g = { index: n.model.index, pos: at, angle: n.angle, pitch: 0, roll: 0, scale: n.scale };
    } else if (o && d && o.index !== undefined && o.table !== 'sfx') {
      g = { index: o.index, ...d };
    }
    const key = g
      ? `${String(g.index)}|${g.pos.join(',')}|${[g.angle, g.pitch, g.roll].join(',')}|${g.scale.join(',')}`
      : '';
    if (statics !== this.ghostOn) {
      this.ghostOn = statics;
      this.ghostKey = '';
    }
    if (!statics || key === this.ghostKey || (key !== '' && t - this.ghostT < 40)) return;
    this.ghostKey = key;
    this.ghostT = t;
    statics.setGhost(g);
  }

  private async loadObjects(): Promise<void> {
    if ((!this.showObjects && !this.view.collision) || this.objBusy) return;
    const [x, , z] = this.cam.target;
    if (this.objCentre && Math.hypot(this.objCentre[0] - x, this.objCentre[1] - z) < 40) return;
    this.objBusy = true;
    const centre: [number, number] = [x, z];
    try {
      this.objects = await this.api.objects(
        this.worldId,
        [x - 120, z - 120, x + 120, z + 120],
        600,
      );
      this.objCentre = centre;
      this.group.refresh(this.objects);
      if (this.selectedObj) {
        const k = this.objKey(this.selectedObj);
        this.selectedObj = this.objects.find((o) => this.objKey(o) === k) ?? this.selectedObj;
      }
      this.dirtyOverlay = true;
      if (!this.objDraft && this.selectedObj) this.renderProps();
    } catch (e) {
      this.setStatus(errText(e), true);
      this.objCentre = centre;
    } finally {
      this.objBusy = false;
    }
  }

  private regionDraftOf(g: Region): RegionDraft {
    return {
      rect: [...normRect(g.rect)],
      pos: [g.pos[0], g.pos[1], g.pos[2]],
      attribute: g.attribute ?? '0x0',
      teleWorld: g.teleport?.world ?? 0,
      telePos: g.teleport ? [g.teleport.pos[0], g.teleport.pos[1], g.teleport.pos[2]] : [0, 0, 0],
    };
  }

  /** The rect of the selected respawn or region (its draft's when edited), or `null`. */
  private selectedRect(): Rect | null {
    if (this.selectedRegion) return this.regionDraft?.rect ?? this.selectedRegion.rect;
    if (this.selected) return this.draft?.rect ?? this.selected.rect;
    return null;
  }

  /** The draft of the selected respawn or region (with `create`, made on first use). */
  private rectDraft(
    create: boolean,
  ): { rect: [number, number, number, number]; pos: [number, number, number] } | null {
    if (this.selectedRegion) {
      if (create) this.regionDraft ??= this.regionDraftOf(this.selectedRegion);
      return this.regionDraft;
    }
    if (create) this.ensureDraft();
    return this.draft;
  }

  private regionChanges(): RegionChange {
    const g = this.selectedRegion;
    const d = this.regionDraft;
    if (!g || !d) return {};
    const o = this.regionDraftOf(g);
    const c: RegionChange = {};
    if (d.rect.some((v, i) => v !== o.rect[i])) c.rect = [...d.rect];
    if (d.pos.some((v, i) => Math.abs(v - (o.pos[i] ?? 0)) > 0.005)) c.pos = [...d.pos];
    if (parseInt(d.attribute, 16) !== parseInt(o.attribute, 16)) c.attribute = d.attribute;
    if (d.teleWorld !== o.teleWorld) c.tele_world = d.teleWorld;
    if (d.telePos.some((v, i) => Math.abs(v - (o.telePos[i] ?? 0)) > 0.005))
      c.tele_pos = [...d.telePos];
    return c;
  }

  private selectRegion(g: Region): void {
    if (g.id !== this.selectedRegion?.id) this.regionDraft = null;
    this.selectedRegion = g;
    this.clearObject();
    this.selected = null;
    this.draft = null;
    this.selectedNpc = null;
    this.npcDraft = null;
    this.dirtyOverlay = true;
    this.renderList();
    this.renderProps();
  }

  private async submitRegion(save: boolean): Promise<void> {
    const g = this.selectedRegion;
    if (!g) return;
    const c = this.regionChanges();
    if (Object.keys(c).length === 0) return;
    try {
      const out = await this.api.regionEdit(this.worldId, g.id, c, save);
      if (save) {
        this.regionDraft = null;
        this.areaCentre = null;
        this.setStatus(
          `saved region #${String(g.id)} to the editor layer; restart the game server to see it in game`,
        );
        void this.refreshLayer();
      }
      this.renderProps(out);
    } catch (e) {
      this.renderProps(undefined, e instanceof EditorApiError ? e.message : errText(e));
    }
  }

  /**
   * The region's title and description: their texts in the world's string table (`World/<folder>/<folder>.txt.txt`),
   * saved through `data_edit` (line patched, checked by the game's loader). A region without a key has no text line.
   */
  private regionTexts(g: Region): Node[] {
    const file = `World/${this.worldFolder}/${this.worldFolder}.txt.txt`;
    const rows: Node[] = [el('h3', {}, 'Title and description')];
    for (const [label, key, value] of [
      ['title', g.title_key, g.title],
      ['description', g.desc_key, g.desc],
    ] as const) {
      if (!key) continue;
      const input = el('input', { type: 'text', value: value ?? '' });
      const save = el('button', {}, 'Save text');
      save.addEventListener('click', () => {
        void (async () => {
          try {
            const out = (await this.api.call('data_edit', {
              file,
              row: key,
              text: input.value.trim(),
              save: true,
            })) as { saved?: unknown; unchanged?: boolean; refused?: string } | null;
            this.setStatus(
              out?.refused
                ? `${label}: refused (${out.refused})`
                : out?.unchanged
                  ? `${label}: no change`
                  : `${label} saved to the editor layer (${key}); the game shows it after a server restart`,
            );
            this.areaCentre = null;
            void this.refreshLayer();
          } catch (e) {
            this.setStatus(`${label}: ${errText(e)}`, true);
          }
        })();
      });
      rows.push(el('label', {}, el('span', {}, `${label} (${key})`), input), save);
    }
    if (rows.length === 1)
      rows.push(el('p', { class: 'help' }, 'This region has no title or description lines.'));
    return rows;
  }

  private renderRegionProps(g: Region, diff?: unknown, error?: string): void {
    const d = this.regionDraft ?? this.regionDraftOf(g);
    const field = (
      label: string,
      value: string,
      set: (v: string) => void,
      type = 'number',
      step = '1',
    ): HTMLElement => {
      const input = el('input', { type, step, value });
      input.addEventListener('change', () => {
        this.regionDraft ??= this.regionDraftOf(g);
        set(input.value);
        this.dirtyOverlay = true;
        this.renderProps();
      });
      return el('label', {}, el('span', {}, label), input);
    };
    const num = (v: string): number | null =>
      Number.isFinite(Number(v)) && v.trim() !== '' ? Number(v) : null;
    const changes = this.regionChanges();
    const changed = Object.keys(changes).length > 0;
    const out: Node[] = [
      el('h2', {}, g.title ?? g.key ?? g.kind),
      el(
        'p',
        { class: 'meta' },
        `region #${String(g.id)} · ${g.kind}${g.key ? ` · key ${g.key}` : ''}`,
      ),
      el('h3', {}, 'Rect'),
      el(
        'div',
        { class: 'grid4' },
        ...(['x1', 'z1', 'x2', 'z2'] as const).map((label, i) =>
          field(label, String(d.rect[i] ?? 0), (v) => {
            const n = num(v);
            if (this.regionDraft && n !== null) this.regionDraft.rect[i] = Math.round(n);
          }),
        ),
      ),
      el('h3', {}, 'Position (revival point)'),
      el(
        'div',
        { class: 'grid3' },
        ...(['x', 'y', 'z'] as const).map((label, i) =>
          field(
            label,
            String(Math.round((d.pos[i] ?? 0) * 100) / 100),
            (v) => {
              const n = num(v);
              if (this.regionDraft && n !== null) this.regionDraft.pos[i] = n;
            },
            'number',
            '0.01',
          ),
        ),
      ),
      field(
        'attribute (RA_*, hex)',
        d.attribute,
        (v) => {
          if (this.regionDraft && /^0x[0-9a-f]+$/i.test(v.trim()))
            this.regionDraft.attribute = v.trim();
        },
        'text',
      ),
      ...this.regionTexts(g),
      this.cachedTab(`region:${String(g.id)}`, () =>
        el(
          'div',
          {},
          ...regionExtras(this.api, this.worldId, g, () => {
            this.extraTab = null;
            this.areaCentre = null;
            void this.refreshLayer();
          }),
        ),
      ),
      el('h3', {}, 'Teleport (portal)'),
      field('world (0 = none)', String(d.teleWorld), (v) => {
        const n = num(v);
        if (this.regionDraft && n !== null) this.regionDraft.teleWorld = Math.round(n);
      }),
      el(
        'div',
        { class: 'grid3' },
        ...(['x', 'y', 'z'] as const).map((label, i) =>
          field(
            label,
            String(Math.round((d.telePos[i] ?? 0) * 100) / 100),
            (v) => {
              const n = num(v);
              if (this.regionDraft && n !== null) this.regionDraft.telePos[i] = n;
            },
            'number',
            '0.01',
          ),
        ),
      ),
      this.editButtons(
        changed,
        (save) => this.submitRegion(save),
        () => {
          this.regionDraft = null;
        },
      ),
      el(
        'p',
        { class: 'help' },
        changed ? `Changed: ${Object.keys(changes).join(', ')}` : 'No changes.',
      ),
    ];
    if (error) out.push(el('pre', { class: 'error' }, error));
    if (diff !== undefined) out.push(el('pre', { class: 'diff' }, JSON.stringify(diff, null, 2)));
    this.props.replaceChildren(...out);
  }

  private select(r: Respawn | null): void {
    this.deleteArmed = false;
    if (r?.id !== this.selected?.id) {
      this.draft = null;
      this.spawnDraft = {};
    }
    this.clearObject();
    this.selectedRegion = null;
    this.regionDraft = null;
    this.selectedNpc = null;
    this.npcDraft = null;
    this.selected = r;
    this.dirtyOverlay = true;
    this.renderList();
    this.renderProps();
  }

  private async submit(save: boolean): Promise<void> {
    const r = this.selected;
    if (!r) return;
    const c = this.changes();
    if (Object.keys(c).length === 0) return;
    try {
      const out = await this.api.respawnEdit(this.worldId, r.id, c, save);
      if (save) {
        this.draft = null;
        this.spawnDraft = {};
        this.areaCentre = null; // reload the list: the program dropped its profile and reads the layer now
        this.setStatus(
          `saved respawn #${String(r.id)} to the editor layer; restart the game server to see it in game`,
        );
        void this.refreshLayer();
      }
      this.renderProps(out);
    } catch (e) {
      this.renderProps(undefined, e instanceof EditorApiError ? e.message : errText(e));
    }
  }

  /** The ground attributes around the view, while the View switch is on (1 km box, again after 150 m). */
  private async loadAttributes(): Promise<void> {
    if (!this.view.attributes) {
      if (this.attrs.length) {
        this.attrs = [];
        this.attrCentre = null;
        this.dirtyOverlay = true;
      }
      return;
    }
    const [x, , z] = this.cam.target;
    if (this.attrBusy) return;
    if (this.attrCentre && Math.hypot(this.attrCentre[0] - x, this.attrCentre[1] - z) < 150) return;
    this.attrBusy = true;
    try {
      const out = (await this.api.call('attributes', {
        world: this.worldId,
        box: [x - 500, z - 500, x + 500, z + 500],
      })) as { vertices?: [number, number, number][] } | null;
      this.attrs = out?.vertices ?? [];
      this.attrCentre = [x, z];
      this.dirtyOverlay = true;
    } catch (e) {
      this.setStatus(`ground attributes: ${errText(e)}`);
      this.attrCentre = [x, z];
    } finally {
      this.attrBusy = false;
    }
  }

  private async loadArea(): Promise<void> {
    const [x, , z] = this.cam.target;
    if (this.areaBusy) return;
    if (
      this.areaCentre &&
      Math.hypot(this.areaCentre[0] - x, this.areaCentre[1] - z) < AREA_HALF / 3
    )
      return;
    this.areaBusy = true;
    const centre: [number, number] = [x, z];
    try {
      const out = await this.api.area(this.worldId, [
        x - AREA_HALF,
        z - AREA_HALF,
        x + AREA_HALF,
        z + AREA_HALF,
      ]);
      this.areaCentre = centre;
      this.respawns = out.respawns;
      this.regions = out.regions;
      this.npcs = out.npcs;
      if (this.selectedRegion) {
        const id = this.selectedRegion.id;
        this.selectedRegion = this.regions.find((g) => g.id === id) ?? this.selectedRegion;
      }
      if (this.selectedNpc) {
        const id = this.selectedNpc.id;
        this.selectedNpc = this.npcs.find((n) => n.id === id) ?? this.selectedNpc;
      }
      if (this.selected) {
        const id = this.selected.id;
        this.selected = this.respawns.find((r) => r.id === id) ?? this.selected;
      }
      this.dirtyOverlay = true;
      this.renderList();
      if (!this.draft && !this.npcDraft && !this.regionDraft) this.renderProps();
    } catch (e) {
      this.setStatus(errText(e), true);
      this.areaCentre = centre; // do not hammer a program that is down
    } finally {
      this.areaBusy = false;
    }
  }

  // ---- input ---------------------------------------------------------------------------------------------------

  /** The ground point under the mouse (game coordinates) or `null`. */
  private groundAt(e: MouseEvent): [number, number, number] | null {
    const rect = this.canvas.getBoundingClientRect();
    const ndcX = ((e.clientX - rect.left) / rect.width) * 2 - 1;
    const ndcY = 1 - ((e.clientY - rect.top) / rect.height) * 2;
    const ray = this.world.renderer.cameraRig.pickRay(ndcX, ndcY);
    // three.js space -> game space: z mirrored
    return rayTerrain(
      [ray.origin[0], ray.origin[1], -ray.origin[2]],
      [ray.dir[0], ray.dir[1], -ray.dir[2]],
      (x, z) => this.world.height(x, z),
      1500,
      Math.max(0.5, this.cam.dist / 150),
    );
  }

  private handleSize(): number {
    return Math.max(1, this.cam.dist / 50);
  }

  private bindInput(): void {
    const c = this.canvas;
    c.addEventListener('contextmenu', (e) => {
      e.preventDefault();
    });
    c.addEventListener('mousedown', (e) => {
      if (e.button === 0 && this.gizmo.busy) return;
      if (e.button === 2) {
        this.drag = { kind: 'turn', lastX: e.clientX, lastY: e.clientY };
        return;
      }
      if (e.button === 1) {
        this.drag = { kind: 'pan', lastX: e.clientX, lastY: e.clientY, moved: true };
        return;
      }
      if (e.button !== 0) return;
      const g = this.groundAt(e);
      if (this.brushOn) {
        if (g && e.altKey && (this.brush.mode === 'paint' || this.brush.mode === 'erase')) {
          const id = this.textureIdAt(g[0], g[2]);
          if (id !== null) {
            this.texPicker?.pick(id);
            this.setStatus(`picked texture ${String(id)}`);
          }
          return;
        }
        if (g && e.altKey && (this.brush.mode === 'colour' || this.brush.mode === 'water')) {
          this.pickSurface(g);
          return;
        }
        if (g && this.brush.mode === 'layers') {
          void this.showLayers(g[0], g[2]);
          return;
        }
        if (g) void this.brushStroke([g[0], g[2]], this.brushLive);
        return;
      }
      // the continent outline being edited (World settings): grab a point, Alt + click removes it; a click on the
      // ground adds one (on mouse up, when the press did not pan)
      const wp = this.worldPanel;
      if (g && wp?.editing()) {
        const i = wp.vertexNear(g[0], g[2], this.handleSize() * 1.6);
        if (i >= 0) {
          if (e.altKey) {
            wp.removeVertex(i);
            this.dirtyOverlay = true;
            return;
          }
          this.drag = { kind: 'vertex', index: i };
          return;
        }
        this.drag = { kind: 'pan', lastX: e.clientX, lastY: e.clientY, moved: false };
        return;
      }
      // a locked selection: a drag anywhere moves it (Shift + click still puts a single object or NPC)
      if (g && this.locked() && !(e.shiftKey && (this.selectedObj || this.selectedNpc))) {
        if (this.group.size > 0) {
          this.drag = { kind: 'group', startX: g[0], startZ: g[2], base: [...this.group.offset] };
          return;
        }
        const lo = this.selectedObj;
        if (lo) {
          const at = this.objDraft?.pos ?? lo.pos;
          this.objDraft ??= objPlacement(lo);
          const above = at[1] - this.world.height(at[0], at[2]);
          this.drag = { kind: 'obj', dx: at[0] - g[0], dz: at[2] - g[2], above };
          return;
        }
        const ln = this.selectedNpc;
        if (ln) {
          const at = this.npcDraft?.pos ?? ln.pos;
          this.npcDraft ??= { pos: [ln.pos[0], ln.pos[1], ln.pos[2]], angle: ln.angle };
          this.drag = { kind: 'npc', dx: at[0] - g[0], dz: at[2] - g[2] };
          return;
        }
      }
      // the group: a drag on one of its marks moves it; Shift + drag on empty ground selects a box
      if (
        g &&
        this.group.size > 0 &&
        !e.ctrlKey &&
        !e.shiftKey &&
        this.group.near(g[0], g[2], this.handleSize() * 1.6)
      ) {
        this.drag = { kind: 'group', startX: g[0], startZ: g[2], base: [...this.group.offset] };
        return;
      }
      if (
        g &&
        this.showObjects &&
        e.shiftKey &&
        !this.selectedObj &&
        !this.selectedNpc &&
        !this.selectedRect()
      ) {
        this.drag = { kind: 'box', x0: g[0], z0: g[2], x1: g[0], z1: g[2] };
        return;
      }
      const so = this.selectedObj;
      if (g && so) {
        const at = this.objDraft?.pos ?? so.pos;
        this.objDraft ??= objPlacement(so);
        const above = at[1] - this.world.height(at[0], at[2]);
        if (e.shiftKey) {
          this.objDraft.pos = [g[0], g[1] + above, g[2]].map((v) => Math.round(v * 100) / 100) as [
            number,
            number,
            number,
          ];
          this.dirtyOverlay = true;
          this.renderProps();
          return;
        }
        if (Math.hypot(g[0] - at[0], g[2] - at[2]) <= this.handleSize() * 1.6) {
          this.drag = { kind: 'obj', dx: at[0] - g[0], dz: at[2] - g[2], above };
          return;
        }
        if (Object.keys(this.objChanges()).length === 0) this.objDraft = null;
      }
      const n = this.selectedNpc;
      if (g && n) {
        const at = this.npcDraft?.pos ?? n.pos;
        if (e.shiftKey) {
          this.npcDraft ??= { pos: [n.pos[0], n.pos[1], n.pos[2]], angle: n.angle };
          this.npcDraft.pos = [g[0], g[1], g[2]].map((v) => Math.round(v * 100) / 100) as [
            number,
            number,
            number,
          ];
          this.dirtyOverlay = true;
          this.renderProps();
          return;
        }
        if (Math.hypot(g[0] - at[0], g[2] - at[2]) <= this.handleSize() * 1.6) {
          this.npcDraft ??= { pos: [n.pos[0], n.pos[1], n.pos[2]], angle: n.angle };
          this.drag = { kind: 'npc', dx: at[0] - g[0], dz: at[2] - g[2] };
          return;
        }
      }
      const rect = this.selectedRect();
      if (g && rect) {
        if (e.shiftKey) {
          const d = this.rectDraft(true);
          if (d)
            d.pos = [g[0], g[1], g[2]].map((v) => Math.round(v * 100) / 100) as [
              number,
              number,
              number,
            ];
          this.dirtyOverlay = true;
          this.renderProps();
          return;
        }
        const corner = pickCorner(rect, g[0], g[2], this.handleSize() * 1.6);
        if (corner >= 0) {
          this.rectDraft(true);
          this.drag = { kind: 'corner', corner };
          return;
        }
        const inside = normRect(rect);
        if (g[0] >= inside[0] && g[0] <= inside[2] && g[2] >= inside[1] && g[2] <= inside[3]) {
          const d = this.rectDraft(true);
          if (d)
            this.drag = {
              kind: 'move',
              startX: g[0],
              startZ: g[2],
              rect: [...d.rect],
              pos: [...d.pos],
            };
          return;
        }
      }
      this.drag = { kind: 'pan', lastX: e.clientX, lastY: e.clientY, moved: false };
    });
    window.addEventListener('mousemove', (e) => {
      const d = this.drag;
      if (!d) {
        if (e.target === this.canvas) {
          this.hoverAt(e);
          const mg = this.groundAt(e);
          this.mouseGround = mg ? [mg[0], mg[2]] : null;
        }
        if (this.placer.next() && e.target === this.canvas) {
          const g = this.groundAt(e);
          if (g) {
            const [x, z] = this.placer.snap(g[0], g[2]);
            this.placeAt = [x, this.world.height(x, z), z];
          } else this.placeAt = null;
          this.dirtyOverlay = true;
        }
        if (this.brushOn && e.target === this.canvas) {
          const g = this.groundAt(e);
          this.brushAt = g ? [g[0], g[2]] : null;
          this.dirtyOverlay = true;
        }
        return;
      }
      if (d.kind === 'turn') {
        this.cam.rotate((e.clientX - d.lastX) * 0.3, (e.clientY - d.lastY) * 0.3);
        d.lastX = e.clientX;
        d.lastY = e.clientY;
      } else if (d.kind === 'pan') {
        const dx = e.clientX - d.lastX;
        const dy = e.clientY - d.lastY;
        if (Math.abs(dx) + Math.abs(dy) > 0) d.moved = true;
        const k = this.cam.dist / 600;
        this.cam.pan(-dx * k, dy * k);
        d.lastX = e.clientX;
        d.lastY = e.clientY;
      } else if (d.kind === 'vertex') {
        const g = this.groundAt(e);
        if (g) {
          this.worldPanel?.moveVertex(d.index, g[0], g[2]);
          this.dirtyOverlay = true;
        }
      } else if (d.kind === 'obj') {
        const g = this.groundAt(e);
        if (g && this.objDraft) {
          const x = Math.round((g[0] + d.dx) * 100) / 100;
          const z = Math.round((g[2] + d.dz) * 100) / 100;
          this.objDraft.pos = [x, Math.round((this.world.height(x, z) + d.above) * 100) / 100, z];
          this.dirtyOverlay = true;
        }
      } else if (d.kind === 'npc') {
        const g = this.groundAt(e);
        if (g && this.npcDraft) {
          const x = Math.round((g[0] + d.dx) * 100) / 100;
          const z = Math.round((g[2] + d.dz) * 100) / 100;
          this.npcDraft.pos = [x, Math.round(this.world.height(x, z) * 100) / 100, z];
          this.dirtyOverlay = true;
        }
      } else if (d.kind === 'box') {
        const g = this.groundAt(e);
        if (g) {
          d.x1 = g[0];
          d.z1 = g[2];
          this.dirtyOverlay = true;
        }
      } else if (d.kind === 'group') {
        const g = this.groundAt(e);
        if (g) {
          this.group.offset = [
            Math.round((d.base[0] + g[0] - d.startX) * 100) / 100,
            d.base[1],
            Math.round((d.base[2] + g[2] - d.startZ) * 100) / 100,
          ];
          this.dirtyOverlay = true;
        }
      } else if (d.kind === 'corner') {
        const g = this.groundAt(e);
        const rd = this.rectDraft(false);
        if (g && rd) {
          rd.rect = moveCorner(rd.rect, d.corner, g[0], g[2]);
          this.dirtyOverlay = true;
        }
      } else {
        const g = this.groundAt(e);
        const rd = this.rectDraft(false);
        if (g && rd) {
          const dx = Math.round(g[0] - d.startX);
          const dz = Math.round(g[2] - d.startZ);
          rd.rect = moveRect(d.rect, dx, dz);
          rd.pos = [d.pos[0] + dx, d.pos[1], d.pos[2] + dz];
          this.dirtyOverlay = true;
        }
      }
    });
    window.addEventListener('mouseup', (e) => {
      const d = this.drag;
      this.drag = null;
      if (!d) return;
      if (d.kind === 'npc' || d.kind === 'obj' || d.kind === 'group') {
        this.renderProps();
        return;
      }
      if (d.kind === 'box') {
        const [x0, x1] = [Math.min(d.x0, d.x1), Math.max(d.x0, d.x1)];
        const [z0, z1] = [Math.min(d.z0, d.z1), Math.max(d.z0, d.z1)];
        this.group.set(
          this.objects.filter(
            (o) =>
              o.pos[0] >= x0 &&
              o.pos[0] <= x1 &&
              o.pos[2] >= z0 &&
              o.pos[2] <= z1 &&
              !this.hiding.hidesObject(o),
          ),
        );
        this.setStatus(`${String(this.group.size)} objects in the box`);
        this.dirtyOverlay = true;
        this.renderProps();
        return;
      }
      if (d.kind === 'corner' || d.kind === 'move') {
        // the corner drag keeps the handle's height: put the position's y on the ground when it moved with the rect
        const rd = this.rectDraft(false);
        if (rd && d.kind === 'move')
          rd.pos[1] = Math.round(this.world.height(rd.pos[0], rd.pos[2]) * 100) / 100;
        this.renderProps();
        return;
      }
      if (d.kind === 'pan' && !d.moved && e.button === 0) {
        const g = this.groundAt(e);
        if (!g) return;
        if (this.placer.next()) {
          const [x, z] = this.placer.snap(g[0], g[2]);
          void this.placeObject(x, z);
          return;
        }
        if (this.worldPanel?.editing()) {
          this.worldPanel.addPoint(g[0], g[2]);
          this.dirtyOverlay = true;
          return;
        }
        if (this.locked()) {
          this.setStatus('the selection is locked (L unlocks it)');
          return;
        }
        // an NPC post near the click wins over the rect around it
        const r = this.handleSize() * 1.2;
        let best: Npc | null = null;
        let bestD = r;
        for (const n of this.npcs) {
          const dd = Math.hypot(n.pos[0] - g[0], n.pos[2] - g[2]);
          if (dd <= bestD) {
            best = n;
            bestD = dd;
          }
        }
        let obj: StaticObject | null = null;
        if (!best && this.showObjects) {
          let od = this.handleSize() * 1.2;
          for (const o of this.objects) {
            if (this.hiding.hidesObject(o)) continue;
            const dd = Math.hypot(o.pos[0] - g[0], o.pos[2] - g[2]);
            if (dd <= od) {
              obj = o;
              od = dd;
            }
          }
        }
        if (obj && (e.ctrlKey || e.metaKey)) {
          // Ctrl + click: into or out of the group (the single selection joins it first)
          if (this.selectedObj) {
            const first = this.selectedObj;
            this.clearObject();
            if (this.group.size === 0) this.group.toggle(first);
          }
          this.group.toggle(obj);
          this.dirtyOverlay = true;
          this.renderProps();
          return;
        }
        if (obj) {
          this.group.clear();
          this.selectObject(obj);
          return;
        }
        const sp = best ? null : pickRect(this.respawns, g[0], g[2]);
        const rg = best || sp || !this.showRegions ? null : pickRect(this.regions, g[0], g[2]);
        if (best) this.selectNpc(best);
        else if (rg) this.selectRegion(rg);
        else this.select(sp);
      }
    });
    c.addEventListener(
      'wheel',
      (e) => {
        e.preventDefault();
        this.cam.zoom(e.deltaY > 0 ? 1.15 : 1 / 1.15);
        this.dirtyOverlay = true;
      },
      { passive: false },
    );
    window.addEventListener('keydown', (e) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
      if ((e.ctrlKey || e.metaKey) && (e.key === 'z' || e.key === 'Z' || e.key === 'y')) {
        e.preventDefault();
        void this.stepEdit(e.key === 'y' || e.shiftKey ? 'redo' : 'undo');
        return;
      }
      if (e.ctrlKey || e.metaKey) {
        const k = e.key.toLowerCase();
        const list = this.group.size ? null : this.selectedObj ? [this.selectedObj] : null;
        if (k === 'c' && (this.group.size || list)) {
          e.preventDefault();
          const n = list ? this.group.copy(list) : this.group.copy();
          this.setStatus(`copied ${String(n)} object(s): Ctrl + V pastes at the mouse`);
          return;
        }
        if (k === 'x' && (this.group.size || list)) {
          e.preventDefault();
          void this.cutSelection();
          return;
        }
        if (k === 'v' && this.group.clipboard && this.mouseGround) {
          e.preventDefault();
          void this.group.paste(this.mouseGround[0], this.mouseGround[1]);
          return;
        }
        if (k === 'd' && (this.group.size || list)) {
          e.preventDefault();
          if (list) this.group.set(list);
          this.clearObject();
          void this.group.duplicate(5, 5);
          return;
        }
      }
      if (e.key === 'Delete' && this.group.size > 0) {
        void this.group.remove().then(() => {
          this.dirtyOverlay = true;
          this.renderProps();
        });
        return;
      }
      if (e.key.toLowerCase() === 'n' && !e.ctrlKey && !e.metaKey && !e.altKey) {
        this.navigator.setCollapsed(!this.navigator.isCollapsed);
        return;
      }
      if (e.key.toLowerCase() === 'l' && !e.ctrlKey && !e.metaKey && !e.altKey) {
        this.setLock(!this.selectionLocked);
        return;
      }
      if (e.key.toLowerCase() === 'h' && !e.ctrlKey && !e.metaKey) {
        // H hides the selection, Shift + H what stands above it, Alt + H shows all (ATools' hide commands)
        e.preventDefault();
        if (e.altKey) {
          this.hiding.showAll();
          this.setStatus('every object shown again');
          return;
        }
        const sel =
          this.group.size > 0
            ? [...this.group.items.values()]
            : this.selectedObj
              ? [this.selectedObj]
              : [];
        if (sel.length === 0) {
          this.setStatus('select an object first (H hides it, Shift + H hides what is above it)');
          return;
        }
        if (e.shiftKey) {
          this.hiding.hideAbove(sel);
          this.setStatus('objects above the selection hidden (within 100 m); Alt + H shows all');
        } else {
          this.hiding.hideObjects(sel);
          this.setStatus(`${String(sel.length)} object(s) hidden; Alt + H shows all`);
        }
        return;
      }
      if (this.selectedObj && !e.ctrlKey && !e.metaKey) {
        const m = ({ g: 'move', r: 'turn', t: 'scale' } as const)[e.key.toLowerCase()] as
          GizmoMode | undefined;
        if (m) {
          this.setGizmo(this.gizmo.mode === m ? 'off' : m);
          return;
        }
      }
      if (e.key === 'Delete' && (this.selectedObj ?? this.selectedNpc ?? this.selected)) {
        void this.deleteSelected();
        return;
      }
      if (e.key === 'Escape') {
        if (!this.locked()) this.group.clear();
        this.placer.stop();
        this.placeAt = null;
        this.draft = null;
        this.npcDraft = null;
        this.regionDraft = null;
        this.objDraft = null;
        this.dirtyOverlay = true;
        this.renderProps();
        return;
      }
      this.keys.add(e.key.toLowerCase());
    });
    window.addEventListener('keyup', (e) => {
      this.keys.delete(e.key.toLowerCase());
    });
    window.addEventListener('blur', () => {
      this.keys.clear();
    });
    window.addEventListener('resize', () => {
      this.world.renderer.resize(this.canvas.clientWidth, this.canvas.clientHeight);
    });
  }

  private keyMove(dt: number): void {
    const k = this.keys;
    const speed = this.cam.dist * 1.2 * dt;
    let f = 0;
    let r = 0;
    if (k.has('w') || k.has('arrowup')) f += 1;
    if (k.has('s') || k.has('arrowdown')) f -= 1;
    if (k.has('d') || k.has('arrowright')) r += 1;
    if (k.has('a') || k.has('arrowleft')) r -= 1;
    if (f !== 0 || r !== 0) this.cam.pan(r * speed, f * speed);
    if (k.has('q')) this.cam.rotate(-90 * dt, 0);
    if (k.has('e')) this.cam.rotate(90 * dt, 0);
  }

  /**
   * The movers the view shows: every NPC of the loaded area (its own mover and key), and for each monster spawn a few
   * monsters at fixed spots inside its rect (up to 4 per spawn, like ATools' spawn preview), nearest the camera first,
   * at most 200. Stable ids, so a re-sync keeps what did not change.
   */
  private placedMovers(): PlacedMover[] {
    const [cx, , cz] = this.cam.target;
    const out: (PlacedMover & { d: number })[] = [];
    const ground = (x: number, z: number): number => this.world.height(x, z);
    for (const n of this.npcs) {
      if (!n.mover) continue;
      const [x, , z] = n.pos;
      out.push({
        id: 1_000_000 + n.id,
        moverIndex: n.mover.index,
        pos: [x, n.pos[1], z],
        angle: n.angle,
        scale: 1,
        key: n.mover.key,
        d: Math.hypot(x - cx, z - cz),
      });
    }
    for (const r of this.respawns) {
      if (r.type !== 'mover') continue;
      const [x1, z1, x2, z2] = normRect(r.rect);
      const n = Math.min(4, Math.max(1, r.max_count));
      for (let k = 0; k < n; k++) {
        // fixed spots (a small hash of the id), so the models do not jump on each sync
        const hx = Math.abs(Math.sin((r.id + 1) * 12.9898 + k * 78.233)) % 1;
        const hz = Math.abs(Math.sin((r.id + 1) * 39.3468 + k * 11.135)) % 1;
        const x = x1 + (x2 - x1) * hx;
        const z = z1 + (z2 - z1) * hz;
        out.push({
          id: 2_000_000 + r.id * 8 + k,
          moverIndex: r.index,
          pos: [x, ground(x, z), z],
          angle: (r.id * 47 + k * 91) % 360,
          scale: 1,
          key: '',
          d: Math.hypot(x - cx, z - cz),
        });
      }
    }
    out.sort((a, b) => a.d - b.d);
    return out.slice(0, 200);
  }

  // ---- the frame -----------------------------------------------------------------------------------------------

  private lastT = performance.now();
  private hashT = 0;

  private readonly frame = (t: number): void => {
    const dt = Math.min(0.1, (t - this.lastT) / 1000);
    this.lastT = t;
    this.keyMove(dt);
    const [w, h] = this.worldSize;
    if (w > 0) {
      this.cam.target[0] = Math.min(w, Math.max(0, this.cam.target[0]));
      this.cam.target[2] = Math.min(h, Math.max(0, this.cam.target[2]));
    }
    const ground = this.world.height(this.cam.target[0], this.cam.target[2]);
    // follow the ground smoothly; a jump (search, list, world switch) snaps
    const dy = ground - this.cam.target[1];
    this.cam.target[1] = Math.abs(dy) > 20 ? ground : this.cam.target[1] + dy * Math.min(1, dt * 8);
    const r = this.world.renderer;
    r.envFilter = this.envFilter();
    const sky = r.worldScene?.sky;
    if (sky && !r.currentWorld?.indoor) sky.enabled = this.view.sky;
    this.applyWireframe(t);
    this.navigator.draw({
      x: this.cam.target[0],
      z: this.cam.target[2],
      yaw: this.cam.yaw,
      dist: this.cam.dist,
    });
    r.tick(1);
    if (this.movers && t - this.moversT > 500) {
      this.moversT = t;
      this.movers.sync(this.view.models ? this.placedMovers() : []);
    }
    const mv = this.movers?.frame(dt * 1000) ?? null;
    r.draw({
      view: mv?.view ?? null,
      camera: this.cam.state(),
      gameClock: { hour: this.hour, min: 0, sec: 0 },
      nowMs: t,
      entities: mv?.entities ?? null,
      activePos: [this.cam.target[0], this.cam.target[1], this.cam.target[2]],
    });
    void this.loadArea();
    void this.loadObjects();
    void this.loadAttributes();
    const statics = this.world.renderer.worldScene?.statics ?? null;
    statics?.setHidden(!this.view.objects3d);
    if (
      statics &&
      (statics !== this.hidingApplied.statics || this.hidingVersion !== this.hidingApplied.version)
    ) {
      statics.setEditorFilter(this.hiding.filter());
      this.hidingApplied = { statics, version: this.hidingVersion };
    }
    this.updateGhost(t);
    this.syncGizmo();
    this.gizmo.update();
    this.placeLabels(t);
    // drape again when something changed, and every second while lands stream in
    if (this.dirtyOverlay || t - this.lastDrape > 1000) {
      this.overlay.drape(
        {
          respawns: this.view.spawns ? this.respawns : [],
          regions: this.regions,
          selected: this.selected?.id ?? null,
          draft: this.regionDraft ?? this.draft,
          selectedRegion: this.selectedRegion?.id ?? null,
          showRegions: this.showRegions,
          handle: this.handleSize(),
          npcs: this.view.npcs ? this.npcs : [],
          selectedNpc: this.selectedNpc?.id ?? null,
          npcDraft: this.objDraft ?? this.npcDraft,
          objects: this.showObjects ? this.objects.filter((o) => !this.hiding.hidesObject(o)) : [],
          selectedObject: this.selectedObj ? this.objKey(this.selectedObj) : null,
          attributes: this.attrs,
          polygon: this.worldPanel?.outline() ?? [],
          polygonHandles: this.worldPanel?.editing() ?? false,
          grids: this.grids(),
          gridCentre: [this.cam.target[0], this.cam.target[2]],
          boxes: this.view.collision
            ? this.objects
                .filter((o) => o.collision_box && !this.hiding.hidesObject(o))
                .map((o) => [o.collision_box?.min ?? [], o.collision_box?.max ?? []] as const)
            : [],
          group: this.group.marks(),
          box:
            this.drag?.kind === 'box'
              ? [this.drag.x0, this.drag.z0, this.drag.x1, this.drag.z1]
              : null,
          rings: [
            ...(this.brushOn && this.brushAt && this.brush.mode !== 'layers'
              ? [[...this.brushAt, this.brush.radius, this.brushSquare()] as const]
              : []),
            ...(this.brushPending
              ? [[...this.brushPending, this.brush.radius, this.brushSquare()] as const]
              : []),
            ...(this.placer.next() && this.placeAt
              ? [
                  [
                    this.placeAt[0],
                    this.placeAt[2],
                    this.placer.next()?.kind === 'monster' || this.placer.next()?.kind === 'item'
                      ? this.placer.opts.half
                      : 1,
                  ] as const,
                ]
              : []),
          ],
        },
        (x, z) => this.world.height(x, z),
      );
      this.dirtyOverlay = false;
      this.lastDrape = t;
    }
    if (t - this.hashT > 500) {
      this.hashT = t;
      const hash = `#${this.api.profile}/${String(this.worldId)}/${String(Math.round(this.cam.target[0]))}/${String(Math.round(this.cam.target[2]))}`;
      if (location.hash !== hash) history.replaceState(null, '', hash);
    }
    requestAnimationFrame(this.frame);
  };
}

/** `#<profile>/<world>/<x>/<z>`. */
function readHash(): { profile?: Profile; world?: number; x?: number; z?: number } {
  const parts = location.hash.replace(/^#/, '').split('/');
  const out: { profile?: Profile; world?: number; x?: number; z?: number } = {};
  if (parts[0] === 'v6' || parts[0] === 'v15') out.profile = parts[0];
  const [world, x, z] = parts.slice(1).map((s) => (s === '' ? NaN : Number(s)));
  if (world !== undefined && Number.isFinite(world)) out.world = world;
  if (x !== undefined && z !== undefined && Number.isFinite(x) && Number.isFinite(z)) {
    out.x = x;
    out.z = z;
  }
  return out;
}

async function main(): Promise<void> {
  const root = document.getElementById('editor-root');
  if (!root) return;
  const canvas = el('canvas', { id: 'world' });
  document.body.prepend(canvas);
  const boot = el('p', { class: 'boot' }, 'starting...');
  root.replaceChildren(boot);
  try {
    const world = await startWorld(canvas, (text) => {
      boot.textContent = text;
    });
    world.renderer.resize(canvas.clientWidth, canvas.clientHeight);
    // the profile follows the game server the page runs against (v6 sets game_version 6)
    const profile: Profile = world.ctx.features.gameplay.game_version === 6 ? 'v6' : 'v15';
    const api = new EditorApi(profile);
    const hash = readHash();
    if (hash.profile && hash.profile !== profile) {
      boot.textContent = `the address names ${hash.profile}, the game server runs ${profile}: showing ${profile}`;
    }
    boot.textContent = 'asking the editor program for the worlds...';
    const worlds = await api.worlds();
    // Flaris town centre by default
    const page = new EditorPage(api, world, canvas, root, worlds, {
      world: hash.world ?? 1,
      x: hash.x ?? 6840,
      z: hash.z ?? 3320,
    });
    // the console handle for debugging and the browser checks (`__flyffEditor.page`, `.world.renderer.stats()`)
    Object.assign(window, { __flyffEditor: { page, world, api } });
  } catch (e) {
    boot.textContent = `The editor could not start: ${errText(e)}`;
    boot.classList.add('error');
  }
}

void main();
