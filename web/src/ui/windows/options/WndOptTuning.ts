// The "Tuning" tab of the options window: a custom addition of the fork (`Documents/Flyff/notes/graphics.md`, part 4), the
// sliders of the graphics upgrades. Built like the "Graphics" tab (`WndOptGraphics.ts`): a code layout in the look of the 2006
// option tabs, registered by code, the same on both profiles; every change writes its option at once.
//
//   sky lighting strength   0..10, 5 = as built (`skyStrength`); acts while Sky lighting is on (Graphics tab)
//   outline width           0..10, 5 = as built (`outlineScale`); acts while Outlines is not Off
//   draw distance           0..10, 0 = the world's own fog (2006), 10 = twice as far (`drawDistanceScale`); High sets 5
//   effect brightness       0..10, 10 = full (2006) (`effectAlpha`)
//   other players' effects  Full (2006) / Reduced / Off; your own always full
//   glow                    a check box (bloom, part 5) and two strengths 0..10 (0 none, 5 = as built): lamp glow (light
//                           parts, the sun) and effect glow (spells, buffs, weapon glows)
// Only the draw distance and the glow switch are preset fields: the rest is the player's taste and survives a preset.

import { WTYPE_BUTTON, WTYPE_CUSTOM, WTYPE_STATIC } from '../../../gen/defs/wndstyle';
import { SpriteLayer } from '../../controls/SpriteLayer';
import type { Shortcut } from '../../dnd/shortcut';
import type { Point } from '../../layout/geometry';
import type { AppletLayout, ControlLayout } from '../../layout/registry';
import { Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import { isChecked, setChecked, setRadio } from './buttons';
import type { GraphicsSwitch, OptionsWindowPorts, OptionsWindowView } from './ports';
import { MAX_SLIDER, SliderSet } from './sliders';

/** The page's APP id (2101 is the Graphics tab). */
export const APP_OPT_TUNING = 2102;

const ID_SKY = 9201;
const ID_OUTLINE = 9202;
const ID_DRAW = 9203;
const ID_EFFECTS = 9204;
const ID_OTHERS = [9211, 9212, 9213] as const;
const ID_GLOW = 9221;
const ID_LAMP_GLOW = 9222;
const ID_EFFECT_GLOW = 9223;
/** The id of the sprite layer the sliders are painted on. */
const ID_SLIDERS = 0x7e94;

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

/** A label on the left and its slider on the right. */
function sliderRow(
  labelId: number,
  id: number,
  name: string,
  caption: string,
  y: number,
  tooltip: string,
): ControlLayout[] {
  return [
    row('static', labelId, `WIDC_STATIC_${name}`, caption, [16, y, 196, y + 16], tooltip),
    row('slider', id, `WIDC_${name}`, '', [200, y, 330, y + 16], tooltip),
  ];
}

const SLIDERS: readonly {
  id: number;
  field: GraphicsSwitch;
  read: (v: OptionsWindowView) => number;
}[] = [
  { id: ID_SKY, field: 'skyLevel', read: (v) => v.graphics.skyLevel },
  { id: ID_OUTLINE, field: 'outlineWidth', read: (v) => v.graphics.outlineWidth },
  { id: ID_DRAW, field: 'drawDistance', read: (v) => v.graphics.drawDistance },
  { id: ID_EFFECTS, field: 'effectIntensity', read: (v) => v.graphics.effectIntensity },
  { id: ID_LAMP_GLOW, field: 'lampGlow', read: (v) => v.graphics.lampGlow },
  { id: ID_EFFECT_GLOW, field: 'effectGlow', read: (v) => v.graphics.effectGlow },
];

/** The code layout of the page (the size of the 2006 tab page `APP_OPTEX_AV`). */
export const TUNING_LAYOUT: AppletLayout = {
  id: APP_OPT_TUNING,
  name: 'APP_OPT_TUNING',
  title: '',
  texture: '',
  tile: false,
  w: 456,
  h: 246,
  style: 0x410000,
  help: '',
  controls: [
    row('static', 9300, 'WIDC_STATIC1', 'Tuning (custom upgrades)', [2, 2, 300, 20]),
    row('static', 9301, 'WIDC_STATIC2', 'Light and lines', [2, 22, 228, 40]),
    ...sliderRow(
      9302,
      ID_SKY,
      'TUNE_SKY',
      'Sky lighting strength',
      40,
      'How much the shade takes the colour of the sky (the middle is as built). Needs Sky lighting on the Graphics tab.',
    ),
    ...sliderRow(
      9303,
      ID_OUTLINE,
      'TUNE_OUTLINE',
      'Outline width',
      58,
      'How thick the outlines around characters and objects are (the middle is as built). Needs Outlines on the Graphics tab.',
    ),
    row('static', 9304, 'WIDC_STATIC3', 'View', [2, 78, 228, 96]),
    ...sliderRow(
      9305,
      ID_DRAW,
      'TUNE_DRAW',
      'Draw distance',
      96,
      'How far you can see: left is the 2006 fog, right twice as far. Further costs memory and frame time.',
    ),
    row('static', 9306, 'WIDC_STATIC4', 'Effects', [2, 116, 228, 134]),
    ...sliderRow(
      9307,
      ID_EFFECTS,
      'TUNE_EFFECTS',
      'Effect brightness',
      134,
      'Dims skill and item effects (right is full, as in 2006). Helps against flashing in busy fights.',
    ),
    row('static', 9308, 'WIDC_STATIC5', "Other players' effects", [16, 152, 196, 168]),
    row(
      'radio',
      ID_OTHERS[0],
      'WIDC_OTHERS_RADIO0',
      'Full',
      [200, 152, 244, 168],
      'Every effect of other players at full strength (as in 2006).',
      true,
    ),
    row(
      'radio',
      ID_OTHERS[1],
      'WIDC_OTHERS_RADIO1',
      'Reduced',
      [248, 152, 326, 168],
      "Other players' effects dimmed: less clutter with many players and bots. Yours stay full.",
    ),
    row(
      'radio',
      ID_OTHERS[2],
      'WIDC_OTHERS_RADIO2',
      'Off',
      [330, 152, 374, 168],
      'No effects of other players at all. Yours stay full.',
    ),
    row(
      'check',
      ID_GLOW,
      'WIDC_GLOW',
      'Glow',
      [2, 172, 228, 188],
      'Bloom: lamps at night, the sun and spells get a soft halo. Only light glows, not bright ground. Two sliders below.',
    ),
    ...sliderRow(
      9309,
      ID_LAMP_GLOW,
      'TUNE_LAMP_GLOW',
      'Lamp glow',
      190,
      'How strongly lamps, lit windows and the sun glow (left is none, the middle is as built). Needs Glow on.',
    ),
    ...sliderRow(
      9310,
      ID_EFFECT_GLOW,
      'TUNE_EFFECT_GLOW',
      'Effect glow',
      208,
      'How strongly spells, buffs and weapon glows glow (left is none, the middle is as built). Needs Glow on.',
    ),
  ],
};

export class WndOptTuning extends WndNeuz {
  readonly appId = APP_OPT_TUNING;
  readonly #ports: OptionsWindowPorts;
  readonly #sliders: SliderSet;
  #sprites: SpriteLayer | null = null;
  #unsubscribe: (() => void) | null = null;

  constructor(ports: OptionsWindowPorts) {
    super();
    this.#ports = ports;
    this.#sliders = new SliderSet(
      this,
      SLIDERS.map((s) => ({
        id: s.id,
        division: MAX_SLIDER,
        read: () => s.read(ports.view()),
        write: (step: number) => {
          ports.setGraphics(s.field, step);
        },
      })),
    );
  }

  /** The sliders (tests and the probe). */
  get sliders(): SliderSet {
    return this.#sliders;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    this.#sprites = this.addControl(new SpriteLayer(), ID_SLIDERS, this.getClientRect(false));
    this.refresh();
    this.#unsubscribe = this.#ports.subscribe(() => {
      this.refresh();
    });
  }

  refresh(): void {
    const g = this.#ports.view().graphics;
    setRadio(this, ID_OTHERS, g.otherEffects);
    setChecked(this, ID_GLOW, g.bloom);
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
      const o = ID_OTHERS.indexOf(id as (typeof ID_OTHERS)[number]);
      if (o >= 0) {
        this.#ports.setGraphics('otherEffects', o);
        return true;
      }
      if (id === ID_GLOW) {
        this.#ports.setGraphics('bloom', isChecked(this, ID_GLOW));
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
