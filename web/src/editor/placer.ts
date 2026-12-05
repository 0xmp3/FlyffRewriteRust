// The object browser of the editor page (round 2 of the world editor feature plan, `notes/editor-tools.md`): the model
// catalog of `mdlObj.inc` (objects and static effects) as a tree by its folders (English glosses beside the Korean
// names), a search, and the placement options: the yaw (fixed or random), a random scale range, a grid snap and
// "on top" (stand on objects, else on the terrain). The page draws the chosen model as a ghost under the mouse with the
// exact yaw and scale the next click places; after each placement the random values roll again.

import type { EditorApi, ModelEntry, ObjectKind } from './api';
import { el, errText } from './dom';

/** English for the folder names of `mdlObj.inc` (Korean in the data). Unknown names show as they are. */
const GLOSS: Readonly<Record<string, string>> = {
  '2층': 'upper floor',
  Pvp이펙트: 'PvP effects',
  가로등: 'street lamps',
  '가로등 조명': 'street lamp lights',
  건물: 'buildings',
  건물들: 'buildings',
  격투장: 'arena',
  공중섬: 'sky islands',
  공중프랍: 'sky props',
  공용프랍: 'common props',
  공항: 'airport',
  계곡: 'valley',
  꽃: 'flowers',
  로치존: 'roach zone',
  말뚝: 'stakes',
  '몬스터 이펙트': 'monster effects',
  문: 'doors',
  배경이펙트: 'background effects',
  바위: 'rocks',
  박스: 'boxes',
  박스들: 'boxes',
  버섯: 'mushrooms',
  보도블록: 'paving',
  보라방돌: 'purple room stones',
  블록: 'blocks',
  '블링크윙 시전 준비': 'blinkwing cast',
  비공정: 'airship',
  비탈길: 'slopes',
  '비행 시전 준비': 'flight cast',
  대각선: 'diagonal',
  대장간프랍: 'smithy props',
  나무: 'trees',
  나무받침대: 'wooden stands',
  나무벽: 'wooden walls',
  나무종류: 'trees',
  나무지지대: 'wooden supports',
  드럼통: 'barrels',
  다리: 'bridges',
  '다콘 동굴지역': 'Darkon caves',
  다콘던전: 'Darkon dungeon',
  다콘폐광: 'Darkon old mine',
  던젼: 'dungeon',
  '던전지붕.기둥.덩굴': 'dungeon roofs, pillars, vines',
  돌: 'stones',
  돌다리: 'stone bridges',
  돌담: 'stone walls',
  제1방: 'room 1',
  저장탱크: 'storage tanks',
  집: 'houses',
  철길: 'railway',
  철로: 'rails',
  천막: 'tents',
  코너: 'corners',
  유적지: 'ruins',
  유적지풀: 'ruin grass',
  운송수레: 'mine carts',
  입구: 'entrances',
  '자연 이펙트': 'nature effects',
  상자박스: 'crates',
  수풀류: 'bushes',
  세인트모닝: 'Saint Morning',
  쇠옹벽: 'iron walls',
  야광버섯: 'glowing mushrooms',
  알: 'eggs',
  시계태엽: 'clockwork',
  '시스템 이펙트': 'system effects',
  식물: 'plants',
  워프: 'warps',
  이벤트: 'event',
  이벤트이펙트: 'event effects',
  이정표: 'signposts',
  일자: 'straight',
  '응원 관련 이펙트': 'cheer effects',
  파이프: 'pipes',
  특수집: 'special houses',
  호박마을: 'pumpkin village',
  키쿤존: 'Kikun zone',
  플라리스: 'Flaris',
  '플라리스 던전': 'Flaris dungeon',
  프랍: 'props',
  터널: 'tunnels',
  토템세트: 'totems',
  톱니: 'cogs',
  항구: 'harbour',
  환풍기: 'vents',
  화단: 'flower beds',
  폐광: 'old mine',
};

/** A folder name with its gloss: `trees (나무)`. */
export function folderLabel(name: string): string {
  const g = GLOSS[name];
  return g ? `${g} (${name})` : name || '(no folder)';
}

/** What the next click places, apart from the position. */
export interface NextPlacement {
  readonly model: ModelEntry;
  readonly kind: ObjectKind;
  readonly angle: number;
  readonly scale: [number, number, number];
  readonly onTop: boolean;
}

interface TreeNode {
  readonly name: string;
  readonly children: Map<string, TreeNode>;
  readonly models: ModelEntry[];
}

const round2 = (v: number): number => Math.round(v * 100) / 100;

export class ObjectPlacer {
  /** Place mode: a click on the ground places the chosen model. */
  active = false;
  kind: ObjectKind = 'object';
  chosen: ModelEntry | null = null;
  readonly opts = {
    randomYaw: true,
    angle: 0,
    scaleMin: 1,
    scaleMax: 1,
    /** Metres; 0 = off. */
    grid: 0,
    onTop: false,
  };
  /** The rolled random yaw and scale factor of the next placement. */
  private roll = { angle: 0, scale: 1 };
  private readonly catalog = new Map<ObjectKind, ModelEntry[]>();
  private query = '';
  private readonly open = new Set<string>();
  private readonly box = el('div', { class: 'placer' });
  private readonly tree = el('div', { class: 'tree' });
  private readonly info = el('div', { class: 'placer-info' });

  constructor(
    private readonly api: EditorApi,
    /** Called when the mode, the model or an option changed (the page redraws the ghost). */
    private readonly changed: () => void,
  ) {
    this.reroll();
  }

  /** The panel (built once; the tree fills when the catalog arrives). */
  panel(): HTMLElement {
    const toggle = el('input', { type: 'checkbox' });
    toggle.addEventListener('change', () => {
      this.active = toggle.checked;
      body.hidden = !this.active;
      if (this.active) void this.load();
      this.changed();
    });
    const kind = el(
      'select',
      {},
      el('option', { value: 'object' }, 'objects'),
      el('option', { value: 'sfx' }, 'effects (sfx)'),
    );
    kind.addEventListener('change', () => {
      this.kind = kind.value === 'sfx' ? 'sfx' : 'object';
      this.chosen = null;
      void this.load();
      this.changed();
    });
    const search = el('input', { type: 'search', placeholder: 'search models...' });
    search.addEventListener('input', () => {
      this.query = search.value.trim().toLowerCase();
      this.renderTree();
    });
    const num = (label: string, value: number, step: string, set: (v: number) => void) => {
      const input = el('input', { type: 'number', step, value: String(value) });
      input.addEventListener('change', () => {
        const v = Number(input.value);
        if (!Number.isFinite(v)) return;
        set(v);
        this.reroll();
        this.changed();
      });
      return el('label', { class: 'field' }, label, input);
    };
    const check = (label: string, value: boolean, set: (v: boolean) => void) => {
      const input = el('input', { type: 'checkbox' });
      input.checked = value;
      input.addEventListener('change', () => {
        set(input.checked);
        this.reroll();
        this.changed();
      });
      return el('label', { class: 'check' }, input, ` ${label}`);
    };
    const body = el(
      'div',
      { class: 'placer-body' },
      el('div', { class: 'row2' }, kind, search),
      this.tree,
      this.info,
      check('random yaw', this.opts.randomYaw, (v) => (this.opts.randomYaw = v)),
      num('yaw °', this.opts.angle, '15', (v) => (this.opts.angle = v)),
      el(
        'div',
        { class: 'row2' },
        num(
          'scale from',
          this.opts.scaleMin,
          '0.05',
          (v) => (this.opts.scaleMin = Math.max(0.01, v)),
        ),
        num('to', this.opts.scaleMax, '0.05', (v) => (this.opts.scaleMax = Math.max(0.01, v))),
      ),
      num('grid m (0 off)', this.opts.grid, '1', (v) => (this.opts.grid = Math.max(0, v))),
      check('stand on objects', this.opts.onTop, (v) => (this.opts.onTop = v)),
      el(
        'p',
        { class: 'help' },
        'Pick a model, then click the ground to place it (saved at once; Ctrl+Z undoes). ' +
          'The ghost shows the yaw and scale of the next one. Esc leaves place mode.',
      ),
    );
    body.hidden = true;
    this.box.replaceChildren(el('label', { class: 'check' }, toggle, ' place objects'), body);
    this.toggleBox = toggle;
    this.renderInfo();
    return this.box;
  }

  private toggleBox: HTMLInputElement | null = null;

  /** Leaves place mode (Esc). */
  stop(): void {
    if (!this.active) return;
    this.active = false;
    if (this.toggleBox) this.toggleBox.checked = false;
    const body = this.box.querySelector('.placer-body');
    if (body instanceof HTMLElement) body.hidden = true;
    this.changed();
  }

  private async load(): Promise<void> {
    const kind = this.kind;
    if (this.catalog.has(kind)) {
      this.renderTree();
      return;
    }
    this.tree.replaceChildren(el('p', { class: 'help' }, 'loading the catalog...'));
    try {
      const list = await this.api.models(kind);
      list.sort((a, b) => a.name.localeCompare(b.name));
      this.catalog.set(kind, list);
    } catch (e) {
      this.tree.replaceChildren(el('p', { class: 'help error' }, errText(e)));
      return;
    }
    if (kind === this.kind) this.renderTree();
  }

  private choose(m: ModelEntry): void {
    this.chosen = m;
    this.reroll();
    this.renderTree();
    this.changed();
  }

  private row(m: ModelEntry): HTMLElement {
    const b = el(
      'button',
      { class: `row model${m.index === this.chosen?.index ? ' sel' : ''}`, title: m.file ?? '' },
      m.name,
      el('span', { class: 'id' }, `#${String(m.index)}`),
    );
    b.addEventListener('click', () => {
      this.choose(m);
    });
    return b;
  }

  private renderTree(): void {
    const list = this.catalog.get(this.kind) ?? [];
    if (this.query) {
      const q = this.query;
      const hits = list.filter(
        (m) =>
          m.name.toLowerCase().includes(q) ||
          m.folder.some((f) => folderLabel(f).toLowerCase().includes(q)),
      );
      this.tree.replaceChildren(
        el('p', { class: 'help' }, `${String(hits.length)} of ${String(list.length)}`),
        ...hits.slice(0, 300).map((m) => this.row(m)),
      );
      this.renderInfo();
      return;
    }
    const root: TreeNode = { name: '', children: new Map(), models: [] };
    for (const m of list) {
      let n = root;
      for (const f of m.folder) {
        let c = n.children.get(f);
        if (!c) {
          c = { name: f, children: new Map(), models: [] };
          n.children.set(f, c);
        }
        n = c;
      }
      n.models.push(m);
    }
    const count = (n: TreeNode): number =>
      n.models.length + [...n.children.values()].reduce((s, c) => s + count(c), 0);
    const draw = (n: TreeNode, path: string): HTMLElement[] => {
      const folders = [...n.children.values()]
        .sort((a, b) => folderLabel(a.name).localeCompare(folderLabel(b.name)))
        .map((c) => {
          const p = `${path}/${c.name}`;
          const d = el(
            'details',
            {},
            el('summary', {}, `${folderLabel(c.name)} · ${String(count(c))}`),
          );
          d.open = this.open.has(p);
          let filled = false;
          const fill = () => {
            if (filled) return;
            filled = true;
            d.append(...draw(c, p));
          };
          if (d.open) fill();
          d.addEventListener('toggle', () => {
            if (d.open) {
              this.open.add(p);
              fill();
            } else this.open.delete(p);
          });
          return d;
        });
      return [...folders, ...n.models.map((m) => this.row(m))];
    };
    this.tree.replaceChildren(...draw(root, ''));
    this.renderInfo();
  }

  private renderInfo(): void {
    const m = this.chosen;
    this.info.textContent = m
      ? `${m.name} (#${String(m.index)}, scale ${String(m.scale)}${m.folder.length ? `, ${m.folder.map(folderLabel).join(' / ')}` : ''})`
      : 'No model chosen.';
  }

  /** Rolls the random yaw and scale of the next placement. */
  reroll(): void {
    const o = this.opts;
    this.roll = {
      angle: o.randomYaw ? Math.round(Math.random() * 360) % 360 : ((o.angle % 360) + 360) % 360,
      scale: round2(o.scaleMin + Math.random() * Math.max(0, o.scaleMax - o.scaleMin)),
    };
  }

  /** The grid snap of a ground point (x, z). */
  snap(x: number, z: number): [number, number] {
    const g = this.opts.grid;
    if (g <= 0) return [round2(x), round2(z)];
    return [Math.round(x / g) * g, Math.round(z / g) * g];
  }

  /** What the next click places, or null when place mode is off or no model is chosen. */
  next(): NextPlacement | null {
    const m = this.chosen;
    if (!this.active || !m) return null;
    const s = round2(m.scale * this.roll.scale);
    return {
      model: m,
      kind: this.kind,
      angle: this.roll.angle,
      scale: [s, s, s],
      onTop: this.opts.onTop,
    };
  }
}
