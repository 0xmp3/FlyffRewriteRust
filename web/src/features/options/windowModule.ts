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
import { matchingTier, type RenderOptions, withTier } from '../../render/quality';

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

/** The device pixel ratio the presets use (High renders at it, up to 2). */
function dpr(): number {
  return typeof window === 'object' ? window.devicePixelRatio : 1;
}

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

    const view = (): OptionsWindowView => {
      const o = store.getState();
      const mode = selfStore.getState().modeFlags;
      const server = messenger.getState().settings;
      const privacy = server ? { ...server, friendLogin: server.messengerJoin } : o.game.privacy;
      return {
        early: !hasV7Client(ctx.features.gameplay.game_version),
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
        graphics: {
          tier: matchingTier(o.render, dpr()),
          trilinearFiltering: o.render.trilinearFiltering,
          anisotropy: o.render.anisotropy,
          msaa: o.render.msaa > 0,
          alphaToCoverage: o.render.alphaToCoverage,
          fxaa: o.render.fxaa,
          detailTexture: o.render.detailTexture,
          rimLight: o.render.rimLight,
          rimLevel: o.render.rimLevel,
          softShadows: o.render.softShadows,
          windSway: o.render.windSway,
          outlineMode: o.render.outlineMode,
          skyLighting: o.render.skyLighting,
          softParticles: o.render.softParticles,
          bloom: o.render.bloom,
          skyLevel: o.render.skyLevel,
          outlineWidth: o.render.outlineWidth,
          drawDistance: o.render.drawDistance,
          effectIntensity: o.render.effectIntensity,
          otherEffects: o.render.otherEffects,
          lampGlow: o.render.lampGlow,
          effectGlow: o.render.effectGlow,
          enabled: ctx.features.features.graphics_upgrades,
        },
      };
    };
    /** Writes the render section; its `tier` follows the preset it now matches (or `custom`). */
    const setRender = (render: RenderOptions): void => {
      const s = store.getState();
      store.setState({ ...s, render: { ...render, tier: matchingTier(render, dpr()) } });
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
        const command = PRIVACY_COMMANDS.get(path);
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
      setGraphicsPreset(tier) {
        setRender(withTier(store.getState().render, tier, dpr()));
      },
      setGraphics(name, value) {
        const r = store.getState().render;
        switch (name) {
          case 'anisotropy':
            setRender({ ...r, anisotropy: value === 16 || value === 8 || value === 4 ? value : 1 });
            return;
          case 'msaa':
            setRender({ ...r, msaa: value === true ? 4 : 0 });
            return;
          case 'rimLevel':
          case 'skyLevel':
          case 'outlineWidth':
          case 'drawDistance':
          case 'effectIntensity':
          case 'lampGlow':
          case 'effectGlow':
            setRender({ ...r, [name]: Math.min(10, Math.max(0, Math.round(Number(value)))) });
            return;
          case 'otherEffects':
            setRender({ ...r, otherEffects: value === 2 ? 2 : value === 1 ? 1 : 0 });
            return;
          case 'outlineMode':
            setRender({ ...r, outlineMode: value === 2 ? 2 : value === 1 ? 1 : 0 });
            return;
          // the check boxes (session 53's outline case sat above these and swallowed them: fixed in session 54)
          case 'trilinearFiltering':
          case 'alphaToCoverage':
          case 'fxaa':
          case 'detailTexture':
          case 'rimLight':
          case 'softShadows':
          case 'windSway':
          case 'skyLighting':
          case 'softParticles':
          case 'bloom':
            setRender({ ...r, [name]: value === true });
        }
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
