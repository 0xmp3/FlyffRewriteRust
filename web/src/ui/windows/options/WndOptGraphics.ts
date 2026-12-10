// The "Graphics" tab of the options window: a custom addition of the fork (`Documents/Flyff/notes/graphics.md`), the switches
// of the graphics upgrades. No `resdata.inc` block: the layout is defined here (`GRAPHICS_LAYOUT`, the look of the 2006
// "Video/Sound" tab: `ButtRadio.bmp` radio groups and `ButtCheck.bmp` check boxes) and registered by code, so the tab is the same
// on both profiles. Every click writes its option at once, like the other tabs.
//
//   preset           Low / Original / High; Custom lights up (not clickable) when a switch differs from every preset.
//                    A preset sets the quality fields only (`PRESET_FIELDS`): names, gamma and the like stay the player's.
//   rim strength     a 2006-style slider (`sliders.ts`, 11 steps) under Rim light: the player's own taste, kept by presets.
//   switches         trilinear filtering, anisotropy (off / 4x / 8x / 16x), MSAA, smooth cut-out edges (greyed without MSAA),
//                    FXAA, ground detail (left column, "Sharpness"); rim light, soft shadows, wind sway (right column,
//                    "Characters and life", part 2), outlines; sky lighting, soft particles (right column, "Light", part 3).
//                    Original (Medium) = all off = the 2006 look.

import { WTYPE_BUTTON, WTYPE_CUSTOM, WTYPE_STATIC } from '../../../gen/defs/wndstyle';
import type { Button } from '../../controls/Button';
import { SpriteLayer } from '../../controls/SpriteLayer';
import type { Shortcut } from '../../dnd/shortcut';
import type { Point } from '../../layout/geometry';
import type { AppletLayout, ControlLayout } from '../../layout/registry';
import { Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import { isChecked, setChecked, setRadio } from './buttons';
import type { GraphicsSwitch, OptionsWindowPorts } from './ports';
import { MAX_SLIDER, SliderSet } from './sliders';

/** The page's APP id: none of the data's (they end at 2031; 2100 is the Playerbots window). */
export const APP_OPT_GRAPHICS = 2101;

// control ids of the code layout
const ID_PRESET = [9001, 9002, 9003, 9004] as const;
const ID_ANISO = [9011, 9012, 9013, 9014] as const;
const ID_TRILINEAR = 9021;
const ID_MSAA = 9022;
const ID_A2C = 9023;
const ID_FXAA = 9024;
const ID_DETAIL = 9025;
const ID_RIM = 9031;
const ID_SOFT_SHADOW = 9032;
const ID_WIND = 9033;
/** The rim strength slider: a `WTYPE_CUSTOM` placeholder like the 2006 volume sliders (`sliders.ts`). */
const ID_RIM_LEVEL = 9034;
/** Ink outlines: Off / Objects / All (`RenderOptions.outlineMode`). */
const ID_OUTLINES = [9041, 9042, 9043] as const;
const ID_SKY_LIGHT = 9051;
const ID_SOFT_PARTICLES = 9052;
/** The id of the sprite layer the slider is painted on. */
const ID_SLIDERS = 0x7e93;

/** The two columns of the page (the 2006 tab page is 456 wide). */
const COL_LEFT = [8, 228] as const;
const COL_RIGHT = [240, 452] as const;

const PRESETS = ['low', 'medium', 'high', 'custom'] as const;
const ANISO = [1, 4, 8, 16] as const;

/** `WTYPE_STATIC` / `WTYPE_BUTTON` rows with the styles and textures of the 2006 option tabs. */
type RowKind = 'static' | 'radio' | 'check' | 'slider';
const KINDS: Readonly<Record<RowKind, { type: number; style: number; texture: string }>> = {
  slider: { type: WTYPE_CUSTOM, style: 0x260000, texture: '' },
  static: { type: WTYPE_STATIC, style: 0x2260000, texture: '' },
  radio: { type: WTYPE_BUTTON, style: 0x220014, texture: 'ButtRadio.bmp' },
  check: { type: WTYPE_BUTTON, style: 0x220018, texture: 'ButtCheck.bmp' },
};

function row(
  kind: RowKind,
  id: number,
  name: string,
  caption: string,
  rect: readonly [number, number, number, number],
  tooltip = '',
  group = false,
): ControlLayout {
  const k = KINDS[kind];
  return {
    type: k.type as ControlLayout['type'],
    id,
    name,
    caption,
    rect,
    style: k.style,
    texture: k.texture,
    tile: false,
    tooltip,
    group,
  };
}

function radios(
  ids: readonly number[],
  prefix: string,
  labels: readonly string[],
  y: number,
  x0: number,
  widths: readonly number[],
  tooltips: readonly string[],
): ControlLayout[] {
  let x = x0;
  return ids.map((id, i) => {
    const w = widths[i] ?? 50;
    const r = row(
      'radio',
      id,
      `WIDC_${prefix}_RADIO${String(i)}`,
      labels[i] ?? '',
      [x, y, x + w, y + 16],
      tooltips[i] ?? '',
      i === 0,
    );
    x += w + 4;
    return r;
  });
}

function check(
  id: number,
  name: string,
  caption: string,
  y: number,
  tooltip: string,
  col: readonly [number, number] = COL_LEFT,
): ControlLayout {
  return row('check', id, `WIDC_${name}`, caption, [col[0], y, col[1], y + 16], tooltip);
}

/** The code layout of the page (the size of the 2006 tab page `APP_OPTEX_AV`). */
export const GRAPHICS_LAYOUT: AppletLayout = {
  id: APP_OPT_GRAPHICS,
  name: 'APP_OPT_GRAPHICS',
  title: '',
  texture: '',
  tile: false,
  w: 456,
  h: 246,
  style: 0x410000,
  help: '',
  controls: [
    row('static', 9100, 'WIDC_STATIC1', 'Graphics (custom upgrades)', [2, 4, 300, 22]),
    row('static', 9101, 'WIDC_STATIC2', 'Preset', [8, 28, 96, 46]),
    ...radios(
      ID_PRESET,
      'PRESET',
      ['Low', 'Original', 'High', 'Custom'],
      30,
      100,
      [50, 70, 50, 64],
      [
        'Low: the lighter 2006 settings for slow machines.',
        'Original: the 2006 look, every upgrade off.',
        'High: the 2006 settings at their best, every upgrade on.',
        'Custom: your own mix (pick the switches below).',
      ],
    ),
    row('static', 9102, 'WIDC_STATIC3', 'Sharpness', [2, 56, 228, 74]),
    check(
      ID_TRILINEAR,
      'GFX_TRILINEAR',
      'Trilinear filtering',
      78,
      'Smooth blending between texture detail levels: no visible bands or shimmer on the ground. Pair it with anisotropic for sharpness.',
    ),
    row('static', 9103, 'WIDC_STATIC4', 'Anisotropic filtering', [8, 98, 228, 116]),
    ...radios(
      ID_ANISO,
      'ANISO',
      ['Off', '4x', '8x', '16x'],
      118,
      24,
      [44, 40, 40, 46],
      [
        'No anisotropic filtering (the 2006 look).',
        'Sharper ground at flat angles.',
        'Sharper ground at flat angles.',
        'The sharpest ground at flat angles.',
      ],
    ),
    check(
      ID_MSAA,
      'GFX_MSAA',
      'Anti-aliasing (MSAA 4x)',
      142,
      'Smooth edges of models and terrain (4 samples per pixel).',
    ),
    check(
      ID_A2C,
      'GFX_A2C',
      'Smooth cut-out edges',
      164,
      'Leaves, hair, fences and flags get soft edges instead of jagged ones. Needs anti-aliasing.',
    ),
    check(
      ID_FXAA,
      'GFX_FXAA',
      'FXAA edge smoothing',
      186,
      'Smooths the remaining jagged edges of the finished picture; names and windows stay sharp.',
    ),
    check(
      ID_DETAIL,
      'GFX_DETAIL',
      'Ground detail',
      208,
      'A fine grain on the ground up close; the painted colours stay the same.',
    ),
    row('static', 9104, 'WIDC_STATIC5', 'Characters and life', [234, 56, 452, 74]),
    check(
      ID_RIM,
      'GFX_RIM',
      'Rim light',
      78,
      'A soft edge of light on characters and monsters, in the colour of the hour, so they stand out from the ground.',
      COL_RIGHT,
    ),
    row('static', 9105, 'WIDC_STATIC6', 'Strength', [256, 100, 316, 116]),
    row(
      'slider',
      ID_RIM_LEVEL,
      'WIDC_GFX_RIM_LEVEL',
      '',
      [320, 100, 412, 116],
      'How bright the rim light is.',
    ),
    check(
      ID_SOFT_SHADOW,
      'GFX_SOFT_SHADOW',
      'Soft shadows',
      122,
      'Soft edges and the colour of the hour for the full shadows. Needs Shadow High or Medium (Video tab).',
      COL_RIGHT,
    ),
    check(
      ID_WIND,
      'GFX_WIND',
      'Wind sway',
      144,
      'Trees, bushes, grass and flowers sway gently in the wind.',
      COL_RIGHT,
    ),
    row('static', 9106, 'WIDC_STATIC7', 'Outlines', [240, 166, 298, 182]),
    ...radios(
      ID_OUTLINES,
      'OUTLINE',
      ['Off', 'Objects', 'All'],
      168,
      300,
      [36, 60, 36],
      [
        'No ink outlines (the 2006 look).',
        'Dark outlines around characters, monsters and solid objects: with the rim light, a half cel-shaded look.',
        'Ink lines on everything: also leaves, grass, hills and horizons. The full comic-book look.',
      ],
    ),
    row('static', 9107, 'WIDC_STATIC8', 'Light', [234, 188, 452, 206]),
    check(
      ID_SKY_LIGHT,
      'GFX_SKY_LIGHT',
      'Sky lighting',
      208,
      'The shade takes the colour of the sky of the hour (blue by day, warm at sunset), with a warm glow from the ground.',
      COL_RIGHT,
    ),
    check(
      ID_SOFT_PARTICLES,
      'GFX_SOFT_PARTICLES',
      'Soft particles',
      226,
      'Spells, flames and smoke fade where they meet the ground or a wall instead of cutting a hard line.',
      COL_RIGHT,
    ),
  ],
};

export class WndOptGraphics extends WndNeuz {
  readonly appId = APP_OPT_GRAPHICS;
  readonly #ports: OptionsWindowPorts;
  readonly #sliders: SliderSet;
  #sprites: SpriteLayer | null = null;
  #unsubscribe: (() => void) | null = null;

  constructor(ports: OptionsWindowPorts) {
    super();
    this.#ports = ports;
    this.#sliders = new SliderSet(this, [
      {
        id: ID_RIM_LEVEL,
        division: MAX_SLIDER,
        read: () => ports.view().graphics.rimLevel,
        write: (step: number) => {
          ports.setGraphics('rimLevel', step);
        },
      },
    ]);
  }

  /** The rim strength slider (tests and the probe). */
  get sliders(): SliderSet {
    return this.#sliders;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    // Custom is shown, never picked
    this.getDlgItem(ID_PRESET[3])?.enableWindow(false);
    this.#sprites = this.addControl(new SpriteLayer(), ID_SLIDERS, this.getClientRect(false));
    this.refresh();
    this.#unsubscribe = this.#ports.subscribe(() => {
      this.refresh();
    });
  }

  refresh(): void {
    const view = this.#ports.view();
    const g = view.graphics;
    setRadio(this, ID_PRESET, PRESETS.indexOf(g.tier));
    setRadio(this, ID_ANISO, Math.max(0, ANISO.indexOf(g.anisotropy)));
    setChecked(this, ID_TRILINEAR, g.trilinearFiltering);
    setChecked(this, ID_MSAA, g.msaa);
    setChecked(this, ID_A2C, g.alphaToCoverage && g.msaa);
    setChecked(this, ID_FXAA, g.fxaa);
    setChecked(this, ID_DETAIL, g.detailTexture);
    setChecked(this, ID_RIM, g.rimLight);
    setChecked(this, ID_SOFT_SHADOW, g.softShadows);
    setChecked(this, ID_WIND, g.windSway);
    setRadio(this, ID_OUTLINES, g.outlineMode);
    setChecked(this, ID_SKY_LIGHT, g.skyLighting);
    setChecked(this, ID_SOFT_PARTICLES, g.softParticles);
    this.getDlgItem<Button>(ID_A2C)?.enableWindow(g.msaa);
    // soft shadows act on the projected shadow map only (Shadow High/Medium); the blob shadow stays as it is
    this.getDlgItem<Button>(ID_SOFT_SHADOW)?.enableWindow(view.shadow < 2);
    this.#sprites?.setEntries(this.#sliders.sprites());
  }

  override onLButtonDown(pt: Point): void {
    this.#sliders.press(pt);
  }

  override onLButtonDblClk(pt: Point): void {
    this.#sliders.press(pt);
  }

  override onMouseMove(pt: Point): void {
    this.#sliders.move(pt);
  }

  override onLButtonUp(): void {
    this.#sliders.release();
  }

  override onPointerRelease(): void {
    this.#sliders.release();
  }

  override onChildNotify(msg: number, id: number, src: WndBase | Shortcut | null): boolean {
    if (msg === Wnm.CLICKED) {
      const p = ID_PRESET.indexOf(id as (typeof ID_PRESET)[number]);
      if (p >= 0) {
        const tier = PRESETS[p];
        if (tier === 'low' || tier === 'medium' || tier === 'high')
          this.#ports.setGraphicsPreset(tier);
        else this.refresh();
        return true;
      }
      const om = ID_OUTLINES.indexOf(id as (typeof ID_OUTLINES)[number]);
      if (om >= 0) {
        this.#ports.setGraphics('outlineMode', om);
        return true;
      }
      const a = ID_ANISO.indexOf(id as (typeof ID_ANISO)[number]);
      if (a >= 0) {
        this.#ports.setGraphics('anisotropy', ANISO[a] ?? 1);
        return true;
      }
      const checks: Readonly<Record<number, GraphicsSwitch>> = {
        [ID_TRILINEAR]: 'trilinearFiltering',
        [ID_MSAA]: 'msaa',
        [ID_A2C]: 'alphaToCoverage',
        [ID_FXAA]: 'fxaa',
        [ID_DETAIL]: 'detailTexture',
        [ID_RIM]: 'rimLight',
        [ID_SOFT_SHADOW]: 'softShadows',
        [ID_WIND]: 'windSway',
        [ID_SKY_LIGHT]: 'skyLighting',
        [ID_SOFT_PARTICLES]: 'softParticles',
      };
      const name = checks[id];
      if (name !== undefined) {
        this.#ports.setGraphics(name, isChecked(this, id));
        return true;
      }
    }
    return super.onChildNotify(msg, id, src);
  }

  override onDestroy(): void {
    this.#unsubscribe?.();
    this.#unsubscribe = null;
    super.onDestroy();
  }
}
