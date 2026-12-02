// `CWndOptionGame` (`src:_Interface/WndOptionGame.cpp`, V15 `__UPDATE_OPT`): the "Game" tab of the options window, layout
// `APP_OPTEX_GAME12`. Every click writes its option (or sends its packet) at once, like the original.
//
//   RADIO1/2 trading, RADIO3/4 whispers, RADIO5/6 party       `game.privacy.trade` / `whisper` / `party` (Allow = first radio)
//   MESSENGER_ON/OFF friend invites                           `game.privacy.messenger`
//   RADIO7/8 message alarm                                    `game.privacy.friendLogin`
//   ACCEPTPVP_ON/OFF duel requests                            `SendChangePKPVPMode(PVPCONFIRM_MODE, 3 / 2)` (the own mover's mode)
//   RADIO12/13 allow inventory view                           `SendQueryEquipSetting(TRUE / FALSE)` (`EQUIP_DENIAL_MODE`)
//   RADIO14/15 automatic attack                               `input.autoAttack`
//   CHECK1 beginner guide, CHECK2 Info Pang                   `ui.instantHelp`, `ui.tips` (`*m_pGuide`: 0 shown, 2 hidden)
//   CHECK3 translucency                                       `ui.windowAlpha` 128 / 255
//   CHECK_BATTLE_BGM                                          `audio.battleBgm`
//
// V15 hides the automatic P.K row (`__CSC_VER9_REMOVE_PKSETTING`) and moves the duel row into its place; before v8 the row stays
// (AUTOPK_ON/OFF: `SendChangePKPVPMode(FREEPK_MODE, 0 / 1)`, attack players without Ctrl). KEEP-QUIRK: RADIO8 (message
// alarm OFF) has no `break` and falls into MESSENGER_ON, so it also allows friend invites.
//
// Sliders (`sliders.ts`): CUSTOM2 sound effect volume `audio.sfxStep`, CUSTOM1 BGM volume `audio.bgmStep`, 0..10.

import {
  APP_OPTEX_GAME12,
  WIDC_ACCEPTPVP_OFF,
  WIDC_ACCEPTPVP_ON,
  WIDC_AUTOPK_OFF,
  WIDC_AUTOPK_ON,
  WIDC_CHECK1,
  WIDC_CHECK2,
  WIDC_CHECK3,
  WIDC_CHECK_BATTLE_BGM,
  WIDC_CUSTOM1,
  WIDC_CUSTOM2,
  WIDC_MESSENGER_OFF,
  WIDC_MESSENGER_ON,
  WIDC_RADIO1,
  WIDC_RADIO12,
  WIDC_RADIO13,
  WIDC_RADIO14,
  WIDC_RADIO15,
  WIDC_RADIO2,
  WIDC_RADIO3,
  WIDC_RADIO4,
  WIDC_RADIO5,
  WIDC_RADIO6,
  WIDC_RADIO7,
  WIDC_RADIO8,
  WIDC_STATIC8,
  WIDC_STATIC9,
} from '../../../gen/defs/resdata';
import { SpriteLayer } from '../../controls/SpriteLayer';
import type { Point } from '../../layout/geometry';
import type { Shortcut } from '../../dnd/shortcut';
import { Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import { hide, isChecked, moveTo, setChecked, setRadio } from './buttons';
import type { OptionsWindowPorts } from './ports';
import { MAX_SLIDER, SliderSet } from './sliders';

/** The window alpha of "translucency" (`m_nWindowAlpha = 128`). */
export const TRANSLUCENT_ALPHA = 128;
/** The id of the sprite layer the volume sliders are painted on. */
const ID_SLIDERS = 0x7e91;

/** `[allow radio, refuse radio, option path]`: the first radio writes `true`. */
const PRIVACY: readonly (readonly [number, number, string])[] = [
  [WIDC_RADIO1, WIDC_RADIO2, 'game.privacy.trade'],
  [WIDC_RADIO3, WIDC_RADIO4, 'game.privacy.whisper'],
  [WIDC_RADIO5, WIDC_RADIO6, 'game.privacy.party'],
  [WIDC_MESSENGER_ON, WIDC_MESSENGER_OFF, 'game.privacy.messenger'],
  [WIDC_RADIO7, WIDC_RADIO8, 'game.privacy.friendLogin'],
  [WIDC_RADIO14, WIDC_RADIO15, 'input.autoAttack'],
];

export class WndOptionGame extends WndNeuz {
  readonly appId = APP_OPTEX_GAME12;
  readonly #ports: OptionsWindowPorts;
  #unsubscribe: (() => void) | null = null;
  #sprites: SpriteLayer | null = null;
  readonly #sliders: SliderSet;

  constructor(ports: OptionsWindowPorts) {
    super();
    this.#ports = ports;
    this.#sliders = new SliderSet(this, [
      {
        id: WIDC_CUSTOM2,
        division: MAX_SLIDER,
        read: () => this.#ports.view().sfxStep,
        write: (s) => {
          this.#ports.set('audio.sfxStep', s);
        },
      },
      {
        id: WIDC_CUSTOM1,
        division: MAX_SLIDER,
        read: () => this.#ports.view().bgmStep,
        write: (s) => {
          this.#ports.set('audio.bgmStep', s);
        },
      },
    ]);
  }

  /** The volume sliders (tests and the probe). */
  get sliders(): SliderSet {
    return this.#sliders;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    // `__CSC_VER9_REMOVE_PKSETTING`: no automatic P.K row; the duel row takes its place
    // (before v8 the row stays: `FREEPK_MODE`)
    if (this.#ports.view().autoPk === null) {
      hide(this, WIDC_AUTOPK_ON);
      hide(this, WIDC_AUTOPK_OFF);
      hide(this, WIDC_STATIC8);
      moveTo(this, WIDC_STATIC9, WIDC_STATIC8);
      moveTo(this, WIDC_ACCEPTPVP_ON, WIDC_AUTOPK_ON);
      moveTo(this, WIDC_ACCEPTPVP_OFF, WIDC_AUTOPK_OFF);
    }
    this.#sprites = this.addControl(new SpriteLayer(), ID_SLIDERS, this.getClientRect(false));
    this.refresh();
    // the mode bits change with the server's answer (`ModifyMode`), and the options from elsewhere (the chat filter, ...)
    this.#unsubscribe = this.#ports.subscribe(() => {
      this.refresh();
    });
  }

  /** Shows the current values (`OnInitialUpdate`). */
  refresh(): void {
    const v = this.#ports.view();
    const allow: Readonly<Record<string, boolean>> = {
      'game.privacy.trade': v.trade,
      'game.privacy.whisper': v.whisper,
      'game.privacy.party': v.party,
      'game.privacy.messenger': v.messenger,
      'game.privacy.friendLogin': v.friendLogin,
      'input.autoAttack': v.autoAttack,
    };
    for (const [on, off, path] of PRIVACY) setRadio(this, [on, off], allow[path] === true ? 0 : 1);
    setRadio(this, [WIDC_ACCEPTPVP_ON, WIDC_ACCEPTPVP_OFF], v.acceptPvp ? 0 : 1);
    if (v.autoPk !== null) setRadio(this, [WIDC_AUTOPK_ON, WIDC_AUTOPK_OFF], v.autoPk ? 0 : 1);
    setRadio(this, [WIDC_RADIO12, WIDC_RADIO13], v.allowInspect ? 0 : 1);
    setChecked(this, WIDC_CHECK1, v.instantHelp);
    setChecked(this, WIDC_CHECK2, v.guide);
    setChecked(this, WIDC_CHECK3, v.translucent);
    setChecked(this, WIDC_CHECK_BATTLE_BGM, v.battleBgm);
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
    for (const [on, off, path] of PRIVACY) {
      if (id === on) {
        p.set(path, true);
        return true;
      }
      if (id === off) {
        p.set(path, false);
        // KEEP-QUIRK: the missing `break` after RADIO8 runs MESSENGER_ON too
        if (id === WIDC_RADIO8) p.set('game.privacy.messenger', true);
        return true;
      }
    }
    switch (id) {
      case WIDC_ACCEPTPVP_ON:
        p.setAcceptPvp(true);
        return true;
      case WIDC_ACCEPTPVP_OFF:
        p.setAcceptPvp(false);
        return true;
      case WIDC_AUTOPK_ON:
        p.setAutoPk(true);
        return true;
      case WIDC_AUTOPK_OFF:
        p.setAutoPk(false);
        return true;
      case WIDC_RADIO12:
        p.setAllowInspect(true);
        return true;
      case WIDC_RADIO13:
        p.setAllowInspect(false);
        return true;
      case WIDC_CHECK1:
        p.set('ui.instantHelp', isChecked(this, WIDC_CHECK1));
        return true;
      case WIDC_CHECK2:
        p.set('ui.tips', isChecked(this, WIDC_CHECK2));
        return true;
      case WIDC_CHECK3:
        p.set('ui.windowAlpha', isChecked(this, WIDC_CHECK3) ? TRANSLUCENT_ALPHA : 255);
        return true;
      case WIDC_CHECK_BATTLE_BGM:
        p.set('audio.battleBgm', isChecked(this, WIDC_CHECK_BATTLE_BGM));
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
