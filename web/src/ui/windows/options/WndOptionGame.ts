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
// V15 hides the automatic P.K row (`__CSC_VER9_REMOVE_PKSETTING`) and moves the duel row into its place. KEEP-QUIRK: RADIO8 (message
// alarm OFF) has no `break` and falls into MESSENGER_ON, so it also allows friend invites.
//
// Not here yet: the BGM and sound effect sliders the original draws in `OnDraw`.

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
import type { Shortcut } from '../../dnd/shortcut';
import { Wnm } from '../../layout/styles';
import type { WndBase } from '../../wnd/WndBase';
import { WndNeuz } from '../../wnd/WndNeuz';
import { hide, isChecked, moveTo, setChecked, setRadio } from './buttons';
import type { OptionsWindowPorts } from './ports';

/** The window alpha of "translucency" (`m_nWindowAlpha = 128`). */
export const TRANSLUCENT_ALPHA = 128;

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

  constructor(ports: OptionsWindowPorts) {
    super();
    this.#ports = ports;
  }

  override onInitialUpdate(): void {
    super.onInitialUpdate();
    // `__CSC_VER9_REMOVE_PKSETTING`: no automatic P.K row; the duel row takes its place
    hide(this, WIDC_AUTOPK_ON);
    hide(this, WIDC_AUTOPK_OFF);
    hide(this, WIDC_STATIC8);
    moveTo(this, WIDC_STATIC9, WIDC_STATIC8);
    moveTo(this, WIDC_ACCEPTPVP_ON, WIDC_AUTOPK_ON);
    moveTo(this, WIDC_ACCEPTPVP_OFF, WIDC_AUTOPK_OFF);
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
    setRadio(this, [WIDC_RADIO12, WIDC_RADIO13], v.allowInspect ? 0 : 1);
    setChecked(this, WIDC_CHECK1, v.instantHelp);
    setChecked(this, WIDC_CHECK2, v.guide);
    setChecked(this, WIDC_CHECK3, v.translucent);
    setChecked(this, WIDC_CHECK_BATTLE_BGM, v.battleBgm);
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
