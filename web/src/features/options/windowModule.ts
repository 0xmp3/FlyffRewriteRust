// The ports of the options window (`ui.optionsWindow`, APP_OPTIONEX): the values of the options store and of the own mover's mode bits,
// the writes of the two tabs and their packets (`SendOptionEnableRenderMask`, `SendChangePKPVPMode`, `SendQueryEquipSetting`). Window
// mode is the browser's Fullscreen API (`m_bStartFullScreen` needed a restart of the original client).

import { create } from '@bufbuild/protobuf';
import { ChatReqSchema } from '../../gen/proto/flyff/v1/chat_pb';
import { OptionEnableRenderMaskSchema } from '../../gen/proto/flyff/v1/character_pb';
import type { OptionsWindowPorts, OptionsWindowView } from '../../ui';
import type { FeatureModule } from '../common/module';
import { hasV7Client } from '../../game/versionFeatures';
import { inspectOf } from '../inspect/module';
import { defineMessengerStore } from '../messenger/store';
import {
  acceptsPvp,
  FREEPK_MODE,
  MODE_FLAG,
  PVPCONFIRM_MODE,
  pvpOptionFlag,
} from '../pvp/option/pvpOption';
import { sendChangeMode } from '../pvp/option/senders';
import { defineOptionsStore, setOptionByPath } from './store';

/** `EQUIP_DENIAL_MODE` (`authorization.h`): others may not view the equipment. */
export const EQUIP_DENIAL_MODE = 0x20000;

/** The server owns the privacy flags (`crates/flyff-game/src/chat/privacy.rs`); its commands change them: path -> `[accept, refuse]`. */
const PRIVACY_COMMANDS: ReadonlyMap<string, readonly [string, string]> = new Map([
  ['game.privacy.trade', ['/tradeagree', '/traderefuse']],
  ['game.privacy.whisper', ['/whisperagree', '/whisperrefuse']],
  ['game.privacy.party', ['/stageagree', '/stagerefuse']],
  ['game.privacy.shout', ['/shoutagree', '/shoutrefuse']],
  ['game.privacy.messenger', ['/messengeragree', '/messengerrefuse']],
  ['game.privacy.friendLogin', ['/connectagree', '/connectrefuse']],
]);

function isFullscreen(): boolean {
  return typeof document === 'object' && document.fullscreenElement !== null;
}

export const optionsWindowModule: FeatureModule = {
  id: 'options',
  milestone: 8,
  register(fc) {
    const ctx = fc.app;
    const store = defineOptionsStore(ctx.stores.registry);
    const { selfStore } = ctx.stores;
    const messenger = defineMessengerStore(ctx.stores.registry);
    // from v7 on the Game tab still writes the privacy rows to the browser only, where nothing reads them (notes/known-issues.md)
    const early = (): boolean => !hasV7Client(ctx.features.gameplay.game_version);

    const view = (): OptionsWindowView => {
      const o = store.getState();
      const mode = selfStore.getState().modeFlags;
      const server = early() ? messenger.getState().settings : null;
      const privacy = server ? { ...server, friendLogin: server.messengerJoin } : o.game.privacy;
      return {
        early: early(),
        voice: o.audio.voice,
        shout: privacy.shout,
        buffTime: o.ui.buffTime,
        rollEffect: o.input.rollEffect,
        mouseSpeed: o.input.mouseSpeed,
        slang: o.ui.slang,
        guideLevel: o.ui.guideLevel,
        oldInterface: o.input.oldInterface,
        objectDetail: o.render.objectDetail,
        objectDistant: o.render.objectDistant,
        terrainView: o.render.terrainView,
        shadow: o.render.shadow,
        damageRender: o.game.damageRender,
        hideNames: hasV7Client(ctx.features.gameplay.game_version),
        weatherOption: hasV7Client(ctx.features.gameplay.game_version),
        petOptions: ctx.features.features.hide_pets,
        npcDialogueOption: ctx.features.features.ignore_npc_dialogue,
        nameSelf: o.render.nameSelf,
        nameOthers: o.render.nameOthers,
        nameMonsters: o.render.nameMonsters,
        zoomLimit: o.input.zoomLimit,
        viewMask: o.game.viewMask,
        cameraLock: o.input.cameraLock,
        weatherEffect: o.render.weatherEffect,
        hidePets: o.render.hidePets,
        offTarget: o.input.offTarget,
        ignoreNpcDialogue: o.game.ignoreNpcDialogue,
        fullscreen: isFullscreen(),
        sfxLevel: o.render.sfxLevel,
        sfxRenderOff: o.render.sfxRenderOff,
        gamma: o.render.gamma,
        bright: o.render.bright,
        contrast: o.render.contrast,
        trade: privacy.trade,
        whisper: privacy.whisper,
        party: privacy.party,
        messenger: privacy.messenger,
        friendLogin: privacy.friendLogin,
        instantHelp: o.ui.instantHelp,
        guide: o.ui.tips,
        translucent: o.ui.windowAlpha !== 255,
        battleBgm: o.audio.battleBgm,
        sfxStep: o.audio.sfxStep,
        bgmStep: o.audio.bgmStep,
        autoAttack: o.input.autoAttack,
        acceptPvp: acceptsPvp(mode),
        autoPk: ctx.features.gameplay.game_version < 8 ? (mode & FREEPK_MODE) !== 0 : null,
        allowInspect: (mode & EQUIP_DENIAL_MODE) === 0,
      };
    };

    const ports: OptionsWindowPorts = {
      view,
      subscribe(fn) {
        const offStore = store.subscribe(fn);
        // the mode bits arrive with the server's `ModifyMode`
        const offSelf = selfStore.subscribe((s, prev) => {
          if (s.modeFlags !== prev.modeFlags) fn();
        });
        const offPrivacy = messenger.subscribe((s, prev) => {
          if (s.settings !== prev.settings) fn();
        });
        const onFullscreen = (): void => {
          fn();
        };
        if (typeof document === 'object')
          document.addEventListener('fullscreenchange', onFullscreen);
        return () => {
          offStore();
          offSelf();
          offPrivacy();
          if (typeof document === 'object')
            document.removeEventListener('fullscreenchange', onFullscreen);
        };
      },
      set(path, value) {
        const command = early() ? PRIVACY_COMMANDS.get(path) : undefined;
        if (command) {
          ctx.net.sender.send({
            case: 'chatReq',
            value: create(ChatReqSchema, {
              text: command[value === true ? 0 : 1],
              shortcut: false,
            }),
          });
          return;
        }
        setOptionByPath(store, path, value);
      },
      setViewMask(on) {
        setOptionByPath(store, 'game.viewMask', on);
        // legacy-send: SendOptionEnableRenderMask
        ctx.net.sender.send({
          case: 'optionEnableRenderMask',
          value: create(OptionEnableRenderMaskSchema, { enable: on }),
        });
      },
      setAcceptPvp(accept) {
        sendChangeMode(ctx, PVPCONFIRM_MODE, pvpOptionFlag(accept));
      },
      setAutoPk(on) {
        sendChangeMode(ctx, FREEPK_MODE, on ? MODE_FLAG.SET_FREEPK : MODE_FLAG.CLEAR_FREEPK);
      },
      setAllowInspect(allow) {
        inspectOf(ctx)?.setAllow(allow);
      },
      setFullscreen(on) {
        if (typeof document !== 'object') return;
        if (on && !isFullscreen()) {
          void document.documentElement.requestFullscreen().catch((e: unknown) => {
            ctx.log.warn('options', `full screen refused: ${String(e)}`);
          });
        } else if (!on && isFullscreen()) {
          void document.exitFullscreen().catch(() => undefined);
        }
      },
    };
    fc.ui?.optionsWindow.setPorts(ports);
  },
};
