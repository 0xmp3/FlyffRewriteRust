// The texture picker of the paint brush (round 2 of the world editor feature plan, `notes/editor-tools.md`): the
// `Terrain.inc` textures as a tree by folder with a search, favourites (a star per row) and the recently used ones on
// top. Favourites and recent ones are a per-browser convenience (localStorage, per profile); the page works without.
// The page's eyedropper (Alt + click in paint mode) calls `pick` with the texture on top under the mouse.

import { safeStorage } from '../platform/storage';
import { el } from './dom';
import { folderLabel } from './placer';

export interface TerrainTexture {
  readonly id: number;
  readonly file: string;
  readonly folder: string;
}

const RECENT_MAX = 8;

function load(key: string): number[] {
  try {
    const v: unknown = JSON.parse(safeStorage.local.get(key) ?? '[]');
    return Array.isArray(v) ? v.filter((x): x is number => typeof x === 'number') : [];
  } catch {
    return [];
  }
}

function store(key: string, ids: readonly number[]): void {
  // kept in memory when storage is blocked: favourites then last for this page only
  safeStorage.local.set(key, JSON.stringify(ids));
}

const shortName = (t: TerrainTexture): string => t.file.replace(/\.(dds|tga|bmp|png)$/i, '');

export class TexturePicker {
  /** The chosen texture id. */
  current: number;
  private favs: number[];
  private recent: number[];
  private query = '';
  private readonly open = new Set<string>();
  private readonly box = el('div', { class: 'texpick' });
  private readonly list = el('div', { class: 'tree' });
  private readonly head = el('div', { class: 'placer-info' });

  constructor(
    private readonly textures: readonly TerrainTexture[],
    profile: string,
    private readonly changed: (id: number) => void,
  ) {
    this.favKey = `flyffEditor.texFav.${profile}`;
    this.recentKey = `flyffEditor.texRecent.${profile}`;
    this.favs = load(this.favKey);
    this.recent = load(this.recentKey);
    this.current = this.recent[0] ?? textures[0]?.id ?? 0;
  }

  private readonly favKey: string;
  private readonly recentKey: string;

  panel(): HTMLElement {
    const search = el('input', { type: 'search', placeholder: 'search textures...' });
    search.addEventListener('input', () => {
      this.query = search.value.trim().toLowerCase();
      this.render();
    });
    this.box.replaceChildren(
      this.head,
      search,
      this.list,
      el('p', { class: 'help' }, 'Alt + click on the ground picks the texture on top there.'),
    );
    this.render();
    return this.box;
  }

  /** Chooses texture `id` (a row click or the eyedropper) and puts it first among the recent ones. */
  pick(id: number): void {
    if (!this.textures.some((t) => t.id === id)) return;
    this.current = id;
    this.recent = [id, ...this.recent.filter((r) => r !== id)].slice(0, RECENT_MAX);
    store(this.recentKey, this.recent);
    this.changed(id);
    this.render();
  }

  private toggleFav(id: number): void {
    this.favs = this.favs.includes(id) ? this.favs.filter((f) => f !== id) : [...this.favs, id];
    store(this.favKey, this.favs);
    this.render();
  }

  private row(t: TerrainTexture): HTMLElement {
    const fav = this.favs.includes(t.id);
    const star = el(
      'span',
      { class: `star${fav ? ' on' : ''}`, title: fav ? 'unfavourite' : 'favourite' },
      fav ? '★' : '☆',
    );
    star.addEventListener('click', (e) => {
      e.stopPropagation();
      this.toggleFav(t.id);
    });
    const b = el(
      'button',
      { class: `row tex${t.id === this.current ? ' sel' : ''}`, title: t.file },
      el('span', {}, star, ` ${shortName(t)}`),
      el('span', { class: 'id' }, `#${String(t.id)}`),
    );
    b.addEventListener('click', () => {
      this.pick(t.id);
    });
    return b;
  }

  private group(title: string, ids: readonly number[]): HTMLElement[] {
    const rows = ids
      .map((id) => this.textures.find((t) => t.id === id))
      .filter((t): t is TerrainTexture => t !== undefined);
    return rows.length ? [el('p', { class: 'help' }, title), ...rows.map((t) => this.row(t))] : [];
  }

  private render(): void {
    const cur = this.textures.find((t) => t.id === this.current);
    this.head.textContent = cur
      ? `painting: ${shortName(cur)} (#${String(cur.id)})`
      : 'no texture chosen';
    if (this.query) {
      const q = this.query;
      const hits = this.textures.filter(
        (t) =>
          t.file.toLowerCase().includes(q) ||
          t.folder.toLowerCase().includes(q) ||
          String(t.id) === q,
      );
      this.list.replaceChildren(
        el('p', { class: 'help' }, `${String(hits.length)} of ${String(this.textures.length)}`),
        ...hits.slice(0, 300).map((t) => this.row(t)),
      );
      return;
    }
    const folders = new Map<string, TerrainTexture[]>();
    for (const t of this.textures) {
      const f = t.folder || '(no folder)';
      const arr = folders.get(f) ?? [];
      arr.push(t);
      folders.set(f, arr);
    }
    const tree = [...folders.entries()]
      .sort((a, b) =>
        folderLabel(a[0]).localeCompare(folderLabel(b[0]), undefined, { numeric: true }),
      )
      .map(([name, items]) => {
        const d = el(
          'details',
          {},
          el('summary', {}, `${folderLabel(name)} · ${String(items.length)}`),
        );
        d.open = this.open.has(name);
        let filled = false;
        const fill = () => {
          if (filled) return;
          filled = true;
          d.append(...items.map((t) => this.row(t)));
        };
        if (d.open) fill();
        d.addEventListener('toggle', () => {
          if (d.open) {
            this.open.add(name);
            fill();
          } else this.open.delete(name);
        });
        return d;
      });
    this.list.replaceChildren(
      ...this.group('favourites', this.favs),
      ...this.group('recent', this.recent),
      ...(this.favs.length || this.recent.length ? [el('p', { class: 'help' }, 'all')] : []),
      ...tree,
    );
  }
}
