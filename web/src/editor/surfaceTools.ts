// Round 4 of the world editor feature plan (`notes/editor-tools.md`): the brush panel's colour and water modes and
// the Layers panel of a land, after ATools' colour, water and layer tools.
//
// - Colour: the land colour is the RGB of the land's light maps; the shader multiplies the textures by it x2, so
//   #7f7f7f is neutral, darker shades, lighter brightens or tints. Alt + click picks the colour under the mouse.
// - Water: per 8 x 8-cell patch (32 m on a 4 m world): water at a height with an animation set, the cloud sea, or
//   none. Alt + click picks the patch under the mouse (its kind, height and set; on dry land the ground height).
// - Layers: a land's texture layers in file order (later ones draw over earlier ones), how much of the land each
//   shows, "paint with" to take its texture for the paint brush, and delete (two presses; the program refuses a
//   delete that would leave a hole in the ground).

import type { EditorApi, LandLayerInfo, WaterKind } from './api';
import { EditorApiError } from './api';
import { el, errText } from './dom';
import type { LandData } from '../render/terrain/landData';

/** The two water animation sets of the data (`Terrain.inc`'s water sub-groups in file order). */
const WATER_SETS = [
  { value: 0, label: 'river (0)' },
  { value: 1, label: 'Harmonin (1)' },
] as const;

/** Texels per land side the brushes use (0..112, as the renderer maps them). */
const TEXELS = 112;

function hex(r: number, g: number, b: number): string {
  return `#${[r, g, b].map((v) => v.toString(16).padStart(2, '0')).join('')}`;
}

export class SurfaceTools {
  colour = '#7f7f7f';
  readonly water: { kind: WaterKind; height: number; set: number } = {
    kind: 'water',
    height: 100,
    set: 0,
  };
  private colourInput: HTMLInputElement | null = null;
  private waterInputs: {
    kind: HTMLSelectElement;
    height: HTMLInputElement;
    set: HTMLSelectElement;
  } | null = null;

  /** The colour mode's row: a colour input and a "neutral" button. */
  colourRow(): HTMLElement {
    const input = el('input', { type: 'color', value: this.colour });
    input.addEventListener('input', () => {
      this.colour = input.value;
    });
    const neutral = el('button', { type: 'button' }, 'neutral');
    neutral.title = '#7f7f7f: the textures as they are';
    neutral.addEventListener('click', () => {
      this.setColour('#7f7f7f');
    });
    this.colourInput = input;
    return el(
      'div',
      { class: 'surface-row' },
      el('label', {}, el('span', {}, 'colour (Alt + click picks)'), input, neutral),
      el(
        'p',
        { class: 'help' },
        'Multiplies the textures x2: #7f7f7f leaves them as they are, darker shades, lighter brightens or tints.',
      ),
    );
  }

  /** The water mode's row: kind, surface height, animation set. */
  waterRow(): HTMLElement {
    const kind = el('select');
    for (const k of ['water', 'cloud', 'none'] as const)
      kind.append(el('option', { value: k }, k === 'cloud' ? 'cloud sea' : k));
    kind.value = this.water.kind;
    const height = el('input', {
      type: 'number',
      step: '1',
      min: '0',
      max: '255',
      value: String(this.water.height),
    });
    const set = el('select');
    for (const s of WATER_SETS) set.append(el('option', { value: String(s.value) }, s.label));
    set.value = String(this.water.set);
    const sync = (): void => {
      const w = kind.value === 'water';
      height.disabled = !w;
      set.disabled = !w;
    };
    kind.addEventListener('change', () => {
      this.water.kind = kind.value as WaterKind;
      sync();
    });
    height.addEventListener('change', () => {
      const n = Math.round(Number(height.value));
      if (Number.isFinite(n)) this.water.height = Math.min(255, Math.max(0, n));
      height.value = String(this.water.height);
    });
    set.addEventListener('change', () => {
      this.water.set = Number(set.value);
    });
    sync();
    this.waterInputs = { kind, height, set };
    return el(
      'div',
      { class: 'surface-row' },
      el('label', {}, el('span', {}, 'water'), kind),
      el('label', {}, el('span', {}, 'surface height (world y, 0..255)'), height),
      el('label', {}, el('span', {}, 'animation'), set),
      el(
        'p',
        { class: 'help' },
        'Sets every 32 m patch whose centre is in the circle, and the one under the mouse. ' +
          'Alt + click picks a patch (on dry land: the ground height). The cloud sea draws at y 40 and 80.',
      ),
    );
  }

  setColour(c: string): void {
    this.colour = c;
    if (this.colourInput) this.colourInput.value = c;
  }

  /** The eyedropper of the colour mode: the land colour at `(lx, lz)` (land-local fractions 0..1). */
  pickColour(ld: LandData, fx: number, fz: number): string | null {
    if (ld.lightRgb.length < 128 * 128 * 3) return null;
    const tx = Math.min(TEXELS, Math.max(0, Math.round(fx * TEXELS)));
    const tz = Math.min(TEXELS, Math.max(0, Math.round(fz * TEXELS)));
    const i = (tz * 128 + tx) * 3;
    const c = hex(ld.lightRgb[i] ?? 127, ld.lightRgb[i + 1] ?? 127, ld.lightRgb[i + 2] ?? 127);
    this.setColour(c);
    return c;
  }

  /** The eyedropper of the water mode: the patch at land-local fractions; `ground` is the height there. */
  pickWater(ld: LandData, fx: number, fz: number, ground: number): string {
    const px = Math.min(15, Math.max(0, Math.floor(fx * 16)));
    const pz = Math.min(15, Math.max(0, Math.floor(fz * 16)));
    const p = pz * 16 + px;
    const height = ld.water[p * 2] ?? 0;
    const tex = ld.water[p * 2 + 1] ?? 0;
    if ((tex & 3) === 2) {
      this.water.kind = 'water';
      this.water.height = height;
      this.water.set = tex >> 2;
    } else if (tex === 1) {
      this.water.kind = 'cloud';
    } else {
      this.water.height = Math.min(255, Math.max(0, Math.ceil(ground)));
    }
    const w = this.waterInputs;
    if (w) {
      w.kind.value = this.water.kind;
      w.height.value = String(this.water.height);
      w.set.value = String(this.water.set);
      w.kind.dispatchEvent(new Event('change'));
    }
    const what =
      (tex & 3) === 2
        ? `water at y ${String(height)}, set ${String(tex >> 2)}`
        : tex === 1
          ? 'cloud sea'
          : `no water (ground ${String(this.water.height)})`;
    return `patch ${String(px)}, ${String(pz)}: ${what}`;
  }

  /**
   * The Layers panel of land `land`. `textureName` names a texture id; `paintWith` hands one to the paint brush;
   * `saved` runs after a delete was saved (the page reloads the lands).
   */
  async layersPanel(
    api: EditorApi,
    world: number,
    land: readonly [number, number],
    textureName: (id: number) => string,
    paintWith: (id: number) => void,
    saved: () => void,
  ): Promise<HTMLElement> {
    const root = el('div', { class: 'layers-panel' });
    const draw = async (note?: Node): Promise<void> => {
      let rows: readonly LandLayerInfo[];
      try {
        rows = (await api.landLayers(world, land)).layers;
      } catch (e) {
        root.replaceChildren(
          el('pre', { class: 'error' }, e instanceof EditorApiError ? e.message : errText(e)),
        );
        return;
      }
      const armed = new Set<number>();
      const table = el(
        'table',
        { class: 'layers' },
        el('tr', {}, el('th', {}, '#'), el('th', {}, 'texture'), el('th', {}, 'on top')),
      );
      // top of the draw order first, as ATools lists them
      for (const r of [...rows].reverse()) {
        const paint = el('button', { type: 'button' }, 'paint with');
        paint.addEventListener('click', () => {
          paintWith(r.texture);
        });
        const del = el('button', { type: 'button', class: 'danger' }, 'delete');
        del.disabled = rows.length < 2;
        del.addEventListener('click', () => {
          if (!armed.has(r.index)) {
            armed.add(r.index);
            del.textContent = 'delete: sure?';
            return;
          }
          del.disabled = true;
          void api
            .landLayerDelete(world, land, r.index, true)
            .then(() => {
              saved();
              return draw(
                el(
                  'p',
                  { class: 'meta' },
                  `deleted layer ${String(r.index)} (${textureName(r.texture)}); undo brings it back`,
                ),
              );
            })
            .catch((e: unknown) =>
              draw(
                el('pre', { class: 'error' }, e instanceof EditorApiError ? e.message : errText(e)),
              ),
            );
        });
        table.append(
          el(
            'tr',
            {},
            el('td', {}, String(r.index)),
            el(
              'td',
              {
                title: `texture id ${String(r.texture)}, enabled in ${String(r.patches)} of 256 patches`,
              },
              el('div', { class: 'name' }, textureName(r.texture)),
              el('div', { class: 'actions' }, paint, del),
            ),
            el('td', {}, `${String(r.on_top_pct)} %`),
          ),
        );
      }
      root.replaceChildren(
        el('h2', {}, `Layers of land ${String(land[0])}, ${String(land[1])}`),
        el(
          'p',
          { class: 'help' },
          'Top of the draw order first. "on top": the share of the land where the layer is the one you see. ' +
            'Delete shows the layers under it there; a delete that would leave a hole is refused.',
        ),
        table,
        ...(note ? [note] : []),
      );
    };
    await draw();
    return root;
  }
}
