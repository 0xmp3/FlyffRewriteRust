// `CWndOptVideo` (`src:_Interface/WndOption.cpp`, V15 `__UPDATE_OPT` + `__SFX_OPT`): the "Video / Audio" tab of the options window,
// layout `APP_OPTEX_AV12`. Every click writes its option at once, like the original (there is no Apply).
//
//   detail / range / terrain / shadow   radio groups, 0 high .. 2 low (`render.objectDetail`, `objectDistant`, `terrainView`, `shadow`)
//   CHECK2 damage, CHECK6-8 names       `game.damageRender`, `render.nameSelf` / `nameOthers` / `nameMonsters`
//   CHECK1 expand camera viewpoint      `input.zoomLimit` = NOT checked
//   VIEWMASK                            `game.viewMask` + `SendOptionEnableRenderMask`
//   CHECK5 camera fix                   `input.cameraLock`
//   CHECK3 weather                      `render.weatherEffect`
//   CHECK24 / CHECK25 (`__HIDE_PETS`)   `render.hidePets` / `input.offTarget`
//   CHECK_IDIALOG                       `game.ignoreNpcDialogue`
//   CHECK4 window mode                  WEB: the browser's full screen (the original stored `m_bStartFullScreen` for the next start and
//                                       showed "the game will restart"; a page can switch at once)
//
// Sliders (`sliders.ts`): CUSTOM2 item effect `render.sfxLevel` 0..5, CUSTOM3 BG effect `render.sfxRenderOff` (step 0 = off), CUSTOM1
// gamma `render.gamma` = step / 5, CUSTOM4 brightness `render.bright` = `m_nBrightTable[step]`, CUSTOM5 shade `render.contrast` =
// step / 5.

import {
  APP_OPTEX_AV12,
  WIDC_CHECK1,
  WIDC_CHECK2,
  WIDC_CHECK24,
  WIDC_CHECK25,
  WIDC_CHECK3,
  WIDC_CHECK4,
  WIDC_CHECK5,
  WIDC_CHECK6,
  WIDC_CHECK7,
  WIDC_CHECK8,
  WIDC_CHECK_IDIALOG,
  WIDC_CUSTOM1,
  WIDC_CUSTOM2,
  WIDC_CUSTOM3,
  WIDC_CUSTOM4,
  WIDC_CUSTOM5,
  WIDC_OBJECT_DISTANT_HIGH,
  WIDC_OBJECT_DISTANT_LOW,
  WIDC_OBJECT_DISTANT_MID,
  WIDC_OBJECT_LOD_HIGH,
  WIDC_OBJECT_LOD_LOW,
  WIDC_OBJECT_LOD_MID,
  WIDC_SHADOW_HIGH,
  WIDC_SHADOW_LOW,
  WIDC_SHADOW_MID,
  WIDC_TERRAIN_LOD_HIGH,
  WIDC_TERRAIN_LOD_LOW,
  WIDC_TERRAIN_LOD_MID,
  WIDC_VIEWMASK,
} from '../../../gen/defs/resdata';
import { SpriteLayer } from '../../controls/SpriteLayer';
import type { Point } from '../../layout/geometry';
import type { Shortcut } from '../../dnd/shortcut';
import { Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import { hide, isChecked, setChecked, setRadio } from './buttons';
import type { OptionsWindowPorts } from './ports';
import { MAX_SLIDER, SliderSet } from './sliders';

/** `m_nBrightTable`: the brightness of each step of the slider. */
export const BRIGHT_TABLE = [-40, -30, -20, -10, 0, 10, 20, 30, 40, 50, 60] as const;
/** The id of the sprite layer the sliders are painted on. */
const ID_SLIDERS = 0x7e90;

/** The step of a brightness value (the nearest table entry; the original left the step unset for a value outside the table). */
export function brightStep(bright: number): number {
  let best = 0;
  BRIGHT_TABLE.forEach((b, i) => {
    if (Math.abs(b - bright) < Math.abs((BRIGHT_TABLE[best] ?? 0) - bright)) best = i;
  });
  return best;
}

const DETAIL = [WIDC_OBJECT_LOD_HIGH, WIDC_OBJECT_LOD_MID, WIDC_OBJECT_LOD_LOW] as const;
const DISTANT = [
  WIDC_OBJECT_DISTANT_HIGH,
  WIDC_OBJECT_DISTANT_MID,
  WIDC_OBJECT_DISTANT_LOW,
] as const;
const TERRAIN = [WIDC_TERRAIN_LOD_HIGH, WIDC_TERRAIN_LOD_MID, WIDC_TERRAIN_LOD_LOW] as const;
const SHADOW = [WIDC_SHADOW_HIGH, WIDC_SHADOW_MID, WIDC_SHADOW_LOW] as const;

/** The check boxes that write one option each: `[control, path, value written for "checked"]`. */
const CHECKS: readonly (readonly [number, string, boolean])[] = [
  [WIDC_CHECK2, 'game.damageRender', true],
  [WIDC_CHECK6, 'render.nameSelf', true],
  [WIDC_CHECK7, 'render.nameOthers', true],
  [WIDC_CHECK8, 'render.nameMonsters', true],
  [WIDC_CHECK1, 'input.zoomLimit', false],
  [WIDC_CHECK5, 'input.cameraLock', true],
  [WIDC_CHECK3, 'render.weatherEffect', true],
  [WIDC_CHECK24, 'render.hidePets', true],
  [WIDC_CHECK25, 'input.offTarget', true],
  [WIDC_CHECK_IDIALOG, 'game.ignoreNpcDialogue', true],
];

export class WndOptVideo extends WndNeuz {
  readonly appId = APP_OPTEX_AV12;
  readonly #ports: OptionsWindowPorts;
  #unsubscribe: (() => void) | null = null;
  #sprites: SpriteLayer | null = null;
  readonly #sliders: SliderSet;

  constructor(ports: OptionsWindowPorts) {
    super();
    this.#ports = ports;
    const v = (): ReturnType<OptionsWindowPorts['view']> => this.#ports.view();
    this.#sliders = new SliderSet(this, [
      {
        id: WIDC_CUSTOM2,
        division: 5,
        read: () => v().sfxLevel,
        write: (s) => {
          this.#ports.set('render.sfxLevel', s);
        },
      },
      {
        id: WIDC_CUSTOM3,
        division: 1,
        read: () => (v().sfxRenderOff ? 0 : 1),
        write: (s) => {
          this.#ports.set('render.sfxRenderOff', s === 0);
        },
      },
      {
        id: WIDC_CUSTOM1,
        division: MAX_SLIDER,
        read: () => Math.round(v().gamma * 5),
        write: (s) => {
          this.#ports.set('render.gamma', s / 5);
        },
      },
      {
        id: WIDC_CUSTOM4,
        division: MAX_SLIDER,
        read: () => brightStep(v().bright),
        write: (s) => {
          this.#ports.set('render.bright', BRIGHT_TABLE[s] ?? 10);
        },
      },
      {
        id: WIDC_CUSTOM5,
        division: MAX_SLIDER,
        read: () => Math.round(v().contrast * 5),
        write: (s) => {
          this.#ports.set('render.contrast', s / 5);
        },
      },
    ]);
  }

  /** The sliders (tests and the probe). */
  get sliders(): SliderSet {
    return this.#sliders;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    // the two switches for the player names came with v7; the monster names could be hidden before
    if (!this.#ports.view().hideNames) {
      hide(this, WIDC_CHECK6);
      hide(this, WIDC_CHECK7);
    }
    // no weather switch before v7: the weather is always shown
    if (!this.#ports.view().weatherOption) hide(this, WIDC_CHECK3);
    // the repack's options (`features.hide_pets`, `features.ignore_npc_dialogue`)
    if (!this.#ports.view().petOptions) {
      hide(this, WIDC_CHECK24);
      hide(this, WIDC_CHECK25);
    }
    if (!this.#ports.view().npcDialogueOption) hide(this, WIDC_CHECK_IDIALOG);
    this.#sprites = this.addControl(new SpriteLayer(), ID_SLIDERS, this.getClientRect(false));
    this.refresh();
    // the original read `g_Option` once; values that change elsewhere (the inventory's view mask, full screen left with Esc) follow here
    this.#unsubscribe = this.#ports.subscribe(() => {
      this.refresh();
    });
  }

  /** Shows the current values (`OnInitialUpdate`). */
  refresh(): void {
    const v = this.#ports.view();
    setRadio(this, DETAIL, v.objectDetail);
    setRadio(this, DISTANT, v.objectDistant);
    setRadio(this, TERRAIN, v.terrainView);
    setRadio(this, SHADOW, v.shadow);
    setChecked(this, WIDC_CHECK2, v.damageRender);
    setChecked(this, WIDC_CHECK6, v.nameSelf);
    setChecked(this, WIDC_CHECK7, v.nameOthers);
    setChecked(this, WIDC_CHECK8, v.nameMonsters);
    setChecked(this, WIDC_CHECK1, !v.zoomLimit);
    setChecked(this, WIDC_VIEWMASK, v.viewMask);
    setChecked(this, WIDC_CHECK5, v.cameraLock);
    setChecked(this, WIDC_CHECK3, v.weatherEffect);
    setChecked(this, WIDC_CHECK24, v.hidePets);
    setChecked(this, WIDC_CHECK25, v.offTarget);
    setChecked(this, WIDC_CHECK_IDIALOG, v.ignoreNpcDialogue);
    // checked = window mode, like `SetCheck(!g_Option.m_bStartFullScreen)`
    setChecked(this, WIDC_CHECK4, !v.fullscreen);
    this.#paintSliders();
  }

  // ---- the sliders (`OnDraw`, `OnLButtonDown`, `OnMouseMove`, `OnLButtonUp`) ----

  #paintSliders(): void {
    this.#sprites?.setEntries(this.#sliders.sprites());
  }

  override onLButtonDown(pt: Point): void {
    this.#sliders.press(pt);
  }

  /** The second press of a quick pair arrives as a double click: on a bar it is one more step (the original dropped it). */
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
    if (msg === Wnm.CLICKED && this.#click(id)) return true;
    return super.onChildNotify(msg, id, src);
  }

  #click(id: number): boolean {
    const p = this.#ports;
    for (const [ids, path] of [
      [DETAIL, 'render.objectDetail'],
      [DISTANT, 'render.objectDistant'],
      [TERRAIN, 'render.terrainView'],
      [SHADOW, 'render.shadow'],
    ] as const) {
      const i = (ids as readonly number[]).indexOf(id);
      if (i >= 0) {
        p.set(path, i);
        return true;
      }
    }
    for (const [ctrl, path, whenChecked] of CHECKS) {
      if (id === ctrl) {
        const on = isChecked(this, ctrl);
        p.set(path, on ? whenChecked : !whenChecked);
        return true;
      }
    }
    if (id === WIDC_VIEWMASK) {
      p.setViewMask(isChecked(this, WIDC_VIEWMASK));
      return true;
    }
    if (id === WIDC_CHECK4) {
      p.setFullscreen(!isChecked(this, WIDC_CHECK4));
      return true;
    }
    return false;
  }

  override onDestroy(): void {
    this.#unsubscribe?.();
    this.#unsubscribe = null;
    super.onDestroy();
  }
}
