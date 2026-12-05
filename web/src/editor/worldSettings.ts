// The world's own settings (the `.wld`: light, fog, music, PK mode, flying, revival, sky) and its continents (the
// `.wld.cnt`: name, town flag and, with "own environment", light, fog, weather and sky), ATools' World menu. The
// panel edits through the editor program's `world_settings` and `continent_edit` (line patching, checked by the
// game's own loader); it shows what the game reads differently before anything is saved. A continent's outline
// is drawn on the ground while it is picked (`outline()`); the outline's points are edited by tool only for now.

import type { EditorApi } from './api';
import { el, errText } from './dom';

interface Settings {
  indoor: boolean;
  ambient: number;
  fly: boolean;
  bgm: number;
  pk_mode: number;
  diffuse: number;
  light_dir: [number, number, number];
  fog: [number, number, number];
  revival_world: number;
  revival_key: string;
  sky: (string | null)[];
  cloud: (string | null)[];
  sun: string | null;
  moon: string | null;
}

interface Continent {
  id: number;
  name: string;
  town: boolean;
  use_envir: boolean;
  use_real_data: boolean;
  weather: number | null;
  ambient: [number, number, number] | null;
  diffuse: [number, number, number] | null;
  fog: [number, number] | null;
  sky: [boolean, string] | null;
  cloud: [boolean, string] | null;
  vertices: [number, number, number][];
}

interface Answer {
  world: string;
  file: string;
  settings: Settings;
  continents: Continent[];
}

interface EditAnswer {
  refused?: string;
  unchanged?: boolean;
  saved?: { file: string; note: string };
  diff?: unknown;
  game?: { changes?: { path: string; before: unknown; after: unknown }[]; new_issues?: string[] };
}

/** `0xAARRGGBB` as `#rrggbb` (the alpha is kept on save: the form writes `#rrggbb`, the tool adds 0xff). */
const hex = (argb: number): string => `#${(argb & 0xffffff).toString(16).padStart(6, '0')}`;
/** A 0..1 RGB triple as `#rrggbb` and back. */
const rgbHex = (c: [number, number, number] | null): string =>
  `#${(c ?? [0.5, 0.5, 0.5])
    .map((v) =>
      Math.round(Math.max(0, Math.min(1, v)) * 255)
        .toString(16)
        .padStart(2, '0'),
    )
    .join('')}`;
const hexRgb = (h: string): [number, number, number] => [
  parseInt(h.slice(1, 3), 16) / 255,
  parseInt(h.slice(3, 5), 16) / 255,
  parseInt(h.slice(5, 7), 16) / 255,
];

export class WorldSettingsPanel {
  readonly root = el('div', { class: 'world-settings' });
  private data: Answer | null = null;
  /** Changed `.wld` keys (the `world_settings` set). */
  private readonly wld: Record<string, unknown> = {};
  /** The picked continent and its changed keys (`continent_edit` set). */
  private cont: Continent | null = null;
  private readonly cnt: Record<string, unknown> = {};
  private readonly result = el('div');

  constructor(
    private readonly api: EditorApi,
    private readonly worldId: number,
    /** Called after a save (the page reloads its layer list) and when the picked continent changes. */
    private readonly onChange: (saved: boolean) => void,
  ) {
    void this.load();
  }

  /** The picked continent's outline (game x, z), or none. */
  outline(): [number, number][] {
    return this.cont?.vertices.map((v) => [v[0], v[2]]) ?? [];
  }

  private async load(): Promise<void> {
    this.root.replaceChildren(
      el('h2', {}, 'World settings'),
      el('p', { class: 'meta' }, 'loading...'),
    );
    try {
      this.data = (await this.api.call('world_settings', { world: this.worldId })) as Answer;
      const id = this.cont?.id;
      this.cont = this.data.continents.find((c) => c.id === id) ?? null;
      for (const k of Object.keys(this.wld)) Reflect.deleteProperty(this.wld, k);
      for (const k of Object.keys(this.cnt)) Reflect.deleteProperty(this.cnt, k);
      this.render();
    } catch (e) {
      this.root.replaceChildren(
        el('h2', {}, 'World settings'),
        el('pre', { class: 'error' }, errText(e)),
      );
    }
  }

  private render(): void {
    const d = this.data;
    if (!d) return;
    const s = d.settings;
    const set = (key: string, v: unknown): void => {
      this.wld[key] = v;
      this.result.replaceChildren(
        el('p', { class: 'help' }, `Changed: ${Object.keys(this.wld).join(', ')}`),
      );
    };
    const check = (label: string, key: string, value: boolean): HTMLElement => {
      const i = el('input', { type: 'checkbox' });
      i.checked = value;
      i.addEventListener('change', () => {
        set(key, i.checked);
      });
      return el('label', { class: 'check' }, i, ` ${label}`);
    };
    const colour = (label: string, key: string, argb: number): HTMLElement => {
      const i = el('input', { type: 'color', value: hex(argb) });
      i.addEventListener('change', () => {
        set(key, i.value);
      });
      return el('label', {}, el('span', {}, label), i);
    };
    const nums = (
      label: string,
      key: string,
      vals: readonly number[],
      step: string,
    ): HTMLElement => {
      const inputs = vals.map((v) => el('input', { type: 'number', step, value: String(v) }));
      for (const i of inputs)
        i.addEventListener('change', () => {
          set(
            key,
            inputs.map((x) => Number(x.value)),
          );
        });
      return el(
        'label',
        {},
        el('span', {}, label),
        el('div', { class: `grid${String(vals.length)}` }, ...inputs),
      );
    };
    const one = (label: string, key: string, v: number): HTMLElement => {
      const i = el('input', { type: 'number', step: '1', value: String(v) });
      i.addEventListener('change', () => {
        set(key, Number(i.value));
      });
      return el('label', {}, el('span', {}, label), i);
    };
    const names = (label: string, key: string, vals: (string | null)[]): HTMLElement => {
      const inputs = vals.map((v) => el('input', { type: 'text', value: v ?? 'default' }));
      for (const i of inputs)
        i.addEventListener('change', () => {
          set(
            key,
            inputs.map((x) => x.value.trim() || 'default'),
          );
        });
      return el('label', {}, el('span', {}, label), el('div', { class: 'grid3' }, ...inputs));
    };
    const name = (label: string, key: string, v: string | null): HTMLElement => {
      const i = el('input', { type: 'text', value: v ?? 'default' });
      i.addEventListener('change', () => {
        set(key, i.value.trim() || 'default');
      });
      return el('label', {}, el('span', {}, label), i);
    };
    const revWorld = el('input', { type: 'number', step: '1', value: String(s.revival_world) });
    const revKey = el('input', { type: 'text', value: s.revival_key });
    for (const i of [revWorld, revKey])
      i.addEventListener('change', () => {
        set('revival', [Number(revWorld.value), revKey.value.trim()]);
      });

    const wldButtons = this.buttons(
      () => Object.keys(this.wld).length > 0,
      (save) => this.submitWld(save),
    );

    const contSelect = el('select');
    contSelect.append(
      el(
        'option',
        { value: '' },
        d.continents.length ? 'pick a continent...' : 'none in this world',
      ),
    );
    for (const c of d.continents)
      contSelect.append(
        el(
          'option',
          { value: String(c.id) },
          `${String(c.id)} ${c.name}${c.town ? ' (town)' : ''}`,
        ),
      );
    contSelect.value = this.cont ? String(this.cont.id) : '';
    contSelect.addEventListener('change', () => {
      this.cont = d.continents.find((c) => String(c.id) === contSelect.value) ?? null;
      for (const k of Object.keys(this.cnt)) Reflect.deleteProperty(this.cnt, k);
      this.render();
      this.onChange(false);
    });

    this.root.replaceChildren(
      el('h2', {}, `World settings · ${d.world}`),
      el('p', { class: 'meta' }, `${d.file} (size and MPU are not edited)`),
      check('flying allowed', 'fly', s.fly),
      check('indoor (no sky, no weather)', 'indoor', s.indoor),
      colour('ambient light', 'ambient', s.ambient),
      colour('sun light (diffuse)', 'diffuse', s.diffuse),
      nums('sun direction x y z', 'lightDir', s.light_dir, '0.1'),
      nums('fog start end density', 'fogSetting', s.fog, '1'),
      one('music (bgm id)', 'bgm', s.bgm),
      one('PK mode flags', 'pkmode', s.pk_mode),
      el(
        'label',
        {},
        el('span', {}, 'revival world, key'),
        el('div', { class: 'grid2' }, revWorld, revKey),
      ),
      names('sky day evening night', 'sky', s.sky),
      names('cloud day evening night', 'cloud', s.cloud),
      name('sun texture', 'sun', s.sun),
      name('moon texture', 'moon', s.moon),
      wldButtons,
      el('h2', {}, 'Continents'),
      el('label', {}, el('span', {}, 'continent'), contSelect),
      ...(this.cont ? this.continentFields(this.cont) : []),
      this.result,
    );
  }

  private continentFields(c: Continent): Node[] {
    const set = (key: string, v: unknown): void => {
      this.cnt[key] = v;
      this.result.replaceChildren(
        el('p', { class: 'help' }, `Changed: ${Object.keys(this.cnt).join(', ')}`),
      );
    };
    const box = (label: string, key: string, v: boolean): HTMLElement => {
      const i = el('input', { type: 'checkbox' });
      i.checked = v;
      i.addEventListener('change', () => {
        set(key, i.checked);
      });
      return el('label', { class: 'check' }, i, ` ${label}`);
    };
    const nameI = el('input', { type: 'text', value: c.name });
    nameI.addEventListener('change', () => {
      set('name', nameI.value.trim());
    });
    const weather = el('input', { type: 'number', step: '1', value: String(c.weather ?? 0) });
    weather.addEventListener('change', () => {
      set('weather', Number(weather.value));
    });
    const rgb = (label: string, key: string, v: [number, number, number] | null): HTMLElement => {
      const i = el('input', { type: 'color', value: rgbHex(v) });
      i.addEventListener('change', () => {
        set(key, hexRgb(i.value));
      });
      return el('label', {}, el('span', {}, label), i);
    };
    const fogS = el('input', { type: 'number', step: '1', value: String(c.fog?.[0] ?? 70) });
    const fogE = el('input', { type: 'number', step: '1', value: String(c.fog?.[1] ?? 400) });
    for (const i of [fogS, fogE])
      i.addEventListener('change', () => {
        set('fog', [Number(fogS.value), Number(fogE.value)]);
      });
    const tex = (label: string, key: string, v: [boolean, string] | null): HTMLElement => {
      const on = el('input', { type: 'checkbox' });
      on.checked = v?.[0] ?? false;
      const t = el('input', { type: 'text', value: v?.[1] ?? '' });
      const fire = (): void => {
        if (t.value.trim()) set(key, [on.checked, t.value.trim()]);
      };
      on.addEventListener('change', fire);
      t.addEventListener('change', fire);
      return el('label', {}, el('span', {}, label), el('div', { class: 'grid2' }, on, t));
    };
    return [
      el(
        'p',
        { class: 'meta' },
        `outline: ${String(c.vertices.length)} points (drawn on the ground; edit them with the continent_edit tool)`,
      ),
      el('label', {}, el('span', {}, 'name (one word)'), nameI),
      box('town', 'town', c.town),
      box('own environment (the fields below)', 'use_envir', c.use_envir),
      box('use real data', 'use_real_data', c.use_real_data),
      el('label', {}, el('span', {}, 'weather'), weather),
      rgb('ambient', 'ambient', c.ambient),
      rgb('diffuse', 'diffuse', c.diffuse),
      el('label', {}, el('span', {}, 'fog start, end'), el('div', { class: 'grid2' }, fogS, fogE)),
      tex('sky (on, texture)', 'sky', c.sky),
      tex('cloud (on, texture)', 'cloud', c.cloud),
      this.buttons(
        () => Object.keys(this.cnt).length > 0,
        (save) => this.submitContinent(save),
      ),
    ];
  }

  private buttons(changed: () => boolean, run: (save: boolean) => Promise<void>): HTMLElement {
    const checkB = el('button', {}, 'Check');
    const saveB = el('button', { class: 'primary' }, 'Save');
    checkB.addEventListener('click', () => {
      if (changed()) void run(false);
    });
    saveB.addEventListener('click', () => {
      if (changed()) void run(true);
    });
    return el('div', { class: 'buttons' }, checkB, saveB);
  }

  private show(out: EditAnswer): void {
    const g = out.game ?? {};
    const lines = (g.changes ?? []).map(
      (c) =>
        `${c.path.replace(/^worlds\.folders\.[^.]+ \([^)]*\)\./, '')}: ${JSON.stringify(c.before)} -> ${JSON.stringify(c.after)}`,
    );
    const head = out.refused
      ? `Refused: ${out.refused}`
      : out.saved
        ? `Saved: ${out.saved.file}. ${out.saved.note}.`
        : out.unchanged
          ? 'No change.'
          : 'Check passed (dry run, nothing written).';
    this.result.replaceChildren(
      el('p', { class: out.refused ? 'error' : 'help' }, head),
      el(
        'pre',
        { class: 'diff' },
        ['What the game reads differently:', ...lines, ...(g.new_issues ?? [])].join('\n'),
      ),
    );
  }

  private async submitWld(save: boolean): Promise<void> {
    try {
      const out = (await this.api.call('world_settings', {
        world: this.worldId,
        set: this.wld,
        save,
      })) as EditAnswer;
      this.show(out);
      if (out.saved) {
        await this.load();
        this.show(out);
        this.onChange(true);
      }
    } catch (e) {
      this.result.replaceChildren(el('pre', { class: 'error' }, errText(e)));
    }
  }

  private async submitContinent(save: boolean): Promise<void> {
    const c = this.cont;
    if (!c) return;
    try {
      const out = (await this.api.call('continent_edit', {
        world: this.worldId,
        id: c.id,
        set: this.cnt,
        save,
      })) as EditAnswer;
      this.show(out);
      if (out.saved) {
        await this.load();
        this.show(out);
        this.onChange(true);
      }
    } catch (e) {
      this.result.replaceChildren(el('pre', { class: 'error' }, errText(e)));
    }
  }
}
