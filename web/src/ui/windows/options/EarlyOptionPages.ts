// The three tabs of the options window before v7, in the 2006 layouts: "Video/Sound" (`APP_OPTEX_AV`, `CWndOptVideo`), "Etc."
// (`APP_OPTEX_ETC`, `CWndOption`) and "Game" (`APP_OPTEX_GAME`, `CWndOptionGame`); v5 `_Interface/WndOption.cpp`, `WndOptionGame.cpp`. Every
// click writes its option at once. One class: a tab is a list of radio groups, check boxes, sliders and greyed controls.
//
//   * Greyed: Glow and Env. Mapping, as v5 does for a graphics card that cannot show them (the web client has neither effect).
//   * Saved, but without an effect here: the slang option (the English word list replaces everything with "*****" anyway) and the guide
//     option (there is no guide window).
//   * The four command styles: v5 goes back to "English Command" whenever the language is not Korean, so the other three do not stay.
//   * Window Mode is the browser's full screen, at once (the original asked for a restart).
//   * Sliders: ten steps, as in V15's code for this layout (v5 followed the pointer freely).

import {
  APP_OPTEX_AV,
  APP_OPTEX_ETC,
  APP_OPTEX_GAME,
  WIDC_ACCEPTPVP_OFF,
  WIDC_ACCEPTPVP_ON,
  WIDC_AUTOPK_OFF,
  WIDC_AUTOPK_ON,
  WIDC_CHECK1,
  WIDC_CHECK2,
  WIDC_CHECK3,
  WIDC_CHECK4,
  WIDC_CHECK5,
  WIDC_CUSTOM2,
  WIDC_CUSTOM3,
  WIDC_GLOWOFF,
  WIDC_GLOWON,
  WIDC_MESSENGERJOIN_OFF,
  WIDC_MESSENGERJOIN_ON,
  WIDC_MESSENGER_OFF,
  WIDC_MESSENGER_ON,
  WIDC_MSHIGH,
  WIDC_MSLOW,
  WIDC_MSMID,
  WIDC_OBJECT_DISTANT_HIGH,
  WIDC_OBJECT_DISTANT_LOW,
  WIDC_OBJECT_DISTANT_MID,
  WIDC_OBJECT_LOD_HIGH,
  WIDC_OBJECT_LOD_LOW,
  WIDC_OBJECT_LOD_MID,
  WIDC_RADIO1,
  WIDC_RADIO10,
  WIDC_RADIO11,
  WIDC_RADIO12,
  WIDC_RADIO13,
  WIDC_RADIO2,
  WIDC_RADIO3,
  WIDC_RADIO4,
  WIDC_RADIO5,
  WIDC_RADIO6,
  WIDC_RADIO7,
  WIDC_RADIO8,
  WIDC_RADIO9,
  WIDC_SEPCBUMPCHECK,
  WIDC_SHADOW_HIGH,
  WIDC_SHADOW_LOW,
  WIDC_SHADOW_MID,
  WIDC_SHOUT_OFF,
  WIDC_SHOUT_ON,
  WIDC_TERRAIN_LOD_HIGH,
  WIDC_TERRAIN_LOD_LOW,
  WIDC_TERRAIN_LOD_MID,
  WIDC_VISIBLEKEEPTIME,
  WIDC_VOICEOFF,
  WIDC_VOICEON,
} from '../../../gen/defs/resdata';
import { SpriteLayer } from '../../controls/SpriteLayer';
import type { Shortcut } from '../../dnd/shortcut';
import type { Point } from '../../layout/geometry';
import { Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import { isChecked, setChecked, setRadio } from './buttons';
import type { OptionsWindowPorts, OptionsWindowView } from './ports';
import { MAX_SLIDER, SliderSet } from './sliders';
import { TRANSLUCENT_ALPHA } from './WndOptionGame';

/** The id of the sprite layer the sliders are painted on. */
const ID_SLIDERS = 0x7e92;
/** "English Command" among the four command styles. */
const ENGLISH_COMMAND = 2;

interface RadioRow {
  readonly ids: readonly number[];
  readonly read: (v: OptionsWindowView) => number;
  readonly write: (p: OptionsWindowPorts, index: number) => void;
}

interface CheckRow {
  readonly id: number;
  readonly read: (v: OptionsWindowView) => boolean;
  readonly write: (p: OptionsWindowPorts, on: boolean) => void;
}

interface SliderRow {
  readonly id: number;
  readonly read: (v: OptionsWindowView) => number;
  readonly path: string;
}

interface PageSpec {
  readonly app: number;
  readonly radios: readonly RadioRow[];
  readonly checks: readonly CheckRow[];
  readonly sliders: readonly SliderRow[];
  readonly greyed: readonly number[];
}

/** A radio group that writes its index. */
const steps = (
  ids: readonly number[],
  path: string,
  read: (v: OptionsWindowView) => number,
): RadioRow => ({
  ids,
  read,
  write: (p, i) => {
    p.set(path, i);
  },
});

/** Two radios, the first one writes `true`. */
const onOff = (
  on: number,
  off: number,
  read: (v: OptionsWindowView) => boolean,
  write: string | ((p: OptionsWindowPorts, on: boolean) => void),
): RadioRow => ({
  ids: [on, off],
  read: (v) => (read(v) ? 0 : 1),
  write: (p, i) => {
    if (typeof write === 'string') p.set(write, i === 0);
    else write(p, i === 0);
  },
});

const check = (id: number, path: string, read: (v: OptionsWindowView) => boolean): CheckRow => ({
  id,
  read,
  write: (p, on) => {
    p.set(path, on);
  },
});

const VIDEO: PageSpec = {
  app: APP_OPTEX_AV,
  radios: [
    steps(
      [WIDC_TERRAIN_LOD_HIGH, WIDC_TERRAIN_LOD_MID, WIDC_TERRAIN_LOD_LOW],
      'render.terrainView',
      (v) => v.terrainView,
    ),
    steps(
      [WIDC_OBJECT_DISTANT_HIGH, WIDC_OBJECT_DISTANT_MID, WIDC_OBJECT_DISTANT_LOW],
      'render.objectDistant',
      (v) => v.objectDistant,
    ),
    steps(
      [WIDC_OBJECT_LOD_HIGH, WIDC_OBJECT_LOD_MID, WIDC_OBJECT_LOD_LOW],
      'render.objectDetail',
      (v) => v.objectDetail,
    ),
    steps([WIDC_SHADOW_HIGH, WIDC_SHADOW_MID, WIDC_SHADOW_LOW], 'render.shadow', (v) => v.shadow),
    steps([WIDC_MSHIGH, WIDC_MSMID, WIDC_MSLOW], 'input.mouseSpeed', (v) => v.mouseSpeed),
    onOff(WIDC_VOICEON, WIDC_VOICEOFF, (v) => v.voice, 'audio.voice'),
  ],
  checks: [
    check(WIDC_VISIBLEKEEPTIME, 'ui.buffTime', (v) => v.buffTime),
    check(WIDC_CHECK2, 'game.damageRender', (v) => v.damageRender),
    // "Off SFX": the skill effects of other players
    check(WIDC_CHECK5, 'render.sfxRenderOff', (v) => v.sfxRenderOff),
    {
      id: WIDC_CHECK4,
      read: (v) => !v.fullscreen,
      write: (p, on) => {
        p.setFullscreen(!on);
      },
    },
  ],
  sliders: [
    { id: WIDC_CUSTOM2, read: (v) => v.sfxStep, path: 'audio.sfxStep' },
    { id: WIDC_CUSTOM3, read: (v) => v.bgmStep, path: 'audio.bgmStep' },
  ],
  greyed: [WIDC_GLOWON, WIDC_GLOWOFF, WIDC_SEPCBUMPCHECK],
};

const ETC: PageSpec = {
  app: APP_OPTEX_ETC,
  radios: [
    steps([WIDC_RADIO1, WIDC_RADIO2], 'ui.slang', (v) => v.slang),
    {
      ids: [WIDC_RADIO3, WIDC_RADIO4, WIDC_RADIO5, WIDC_RADIO6],
      read: () => ENGLISH_COMMAND,
      write: () => undefined,
    },
    {
      ids: [WIDC_RADIO7, WIDC_RADIO8],
      read: (v) => (v.oldInterface ? 0 : 1),
      write: (p, i) => {
        p.set('input.oldInterface', i === 0);
      },
    },
    steps([WIDC_RADIO9, WIDC_RADIO10, WIDC_RADIO11], 'ui.guideLevel', (v) => v.guideLevel),
  ],
  checks: [
    {
      id: WIDC_CHECK1,
      read: (v) => v.translucent,
      write: (p, on) => {
        p.set('ui.windowAlpha', on ? TRANSLUCENT_ALPHA : 255);
      },
    },
    check(WIDC_CHECK2, 'ui.instantHelp', (v) => v.instantHelp),
    check(WIDC_CHECK3, 'input.rollEffect', (v) => v.rollEffect),
  ],
  sliders: [],
  greyed: [],
};

const GAME: PageSpec = {
  app: APP_OPTEX_GAME,
  radios: [
    onOff(WIDC_RADIO1, WIDC_RADIO2, (v) => v.trade, 'game.privacy.trade'),
    onOff(WIDC_RADIO3, WIDC_RADIO4, (v) => v.whisper, 'game.privacy.whisper'),
    onOff(WIDC_RADIO5, WIDC_RADIO6, (v) => v.party, 'game.privacy.party'),
    onOff(WIDC_SHOUT_ON, WIDC_SHOUT_OFF, (v) => v.shout, 'game.privacy.shout'),
    onOff(WIDC_MESSENGER_ON, WIDC_MESSENGER_OFF, (v) => v.messenger, 'game.privacy.messenger'),
    onOff(
      WIDC_MESSENGERJOIN_ON,
      WIDC_MESSENGERJOIN_OFF,
      (v) => v.friendLogin,
      'game.privacy.friendLogin',
    ),
    onOff(
      WIDC_AUTOPK_ON,
      WIDC_AUTOPK_OFF,
      (v) => v.autoPk === true,
      (p, on) => {
        p.setAutoPk(on);
      },
    ),
    onOff(
      WIDC_ACCEPTPVP_ON,
      WIDC_ACCEPTPVP_OFF,
      (v) => v.acceptPvp,
      (p, on) => {
        p.setAcceptPvp(on);
      },
    ),
    onOff(
      WIDC_RADIO12,
      WIDC_RADIO13,
      (v) => v.allowInspect,
      (p, on) => {
        p.setAllowInspect(on);
      },
    ),
  ],
  checks: [],
  sliders: [],
  greyed: [],
};

/** The specs of the tabs, in the order of v5's `CWndTotalOption`. */
export const EARLY_OPTION_PAGES = { video: VIDEO, etc: ETC, game: GAME } as const;

export class EarlyOptionPage extends WndNeuz {
  readonly appId: number;
  readonly #ports: OptionsWindowPorts;
  readonly #spec: PageSpec;
  readonly #sliders: SliderSet;
  #sprites: SpriteLayer | null = null;
  #unsubscribe: (() => void) | null = null;

  constructor(ports: OptionsWindowPorts, spec: PageSpec) {
    super();
    this.appId = spec.app;
    this.#ports = ports;
    this.#spec = spec;
    this.#sliders = new SliderSet(
      this,
      spec.sliders.map((s) => ({
        id: s.id,
        division: MAX_SLIDER,
        read: () => s.read(ports.view()),
        write: (step: number) => {
          ports.set(s.path, step);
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
    for (const id of this.#spec.greyed) this.getDlgItem(id)?.enableWindow(false);
    if (this.#spec.sliders.length > 0)
      this.#sprites = this.addControl(new SpriteLayer(), ID_SLIDERS, this.getClientRect(false));
    this.refresh();
    this.#unsubscribe = this.#ports.subscribe(() => {
      this.refresh();
    });
  }

  refresh(): void {
    const v = this.#ports.view();
    for (const r of this.#spec.radios) setRadio(this, r.ids, r.read(v));
    for (const c of this.#spec.checks) setChecked(this, c.id, c.read(v));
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
      for (const r of this.#spec.radios) {
        const i = r.ids.indexOf(id);
        if (i < 0) continue;
        r.write(this.#ports, i);
        return true;
      }
      const c = this.#spec.checks.find((x) => x.id === id);
      if (c) {
        c.write(this.#ports, isChecked(this, id));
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
