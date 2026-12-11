// The ports of the options window (`CWndTotalOption`, APP_OPTIONEX): what the window reads and writes. The UI never imports the options
// store of 45; `features/options` installs these ports with `ui.options.setPorts(...)`.

/** The values the two tabs show (`g_Option` and the mode bits of the own mover). */
export interface OptionsWindowView {
  /** Before v7: the three tabs of 2006 (`EarlyOptionPages.ts`). */
  readonly early: boolean;
  // ---- only in the tabs of 2006 ----
  /** `m_bVoice`, `m_bShout`, `m_bVisibleBuffTimeRender`, `m_bRollEffect`. */
  readonly voice: boolean;
  readonly shout: boolean;
  readonly buffTime: boolean;
  readonly rollEffect: boolean;
  /** `m_MouseSpeed`: 0 high, 1 middle, 2 low. */
  readonly mouseSpeed: number;
  /** `m_nSlangWord`: 0 change, 1 hide. */
  readonly slang: number;
  /** `*m_pGuide`: 0 full, 1 a part, 2 off. */
  readonly guideLevel: number;
  /** `m_nInterface == 0`: the middle button turns the camera, the right button uses the action slot. */
  readonly oldInterface: boolean;
  // ---- Video / Audio (APP_OPTEX_AV12) ----
  /** `m_nObjectDetail`, `m_nObjectDistant`, `m_nViewArea`, `m_nShadow`: 0 high, 1 middle, 2 low. */
  readonly objectDetail: number;
  readonly objectDistant: number;
  readonly terrainView: number;
  readonly shadow: number;
  readonly damageRender: boolean;
  /** The rows "Show My / Other Character Name" exist (from v7). */
  readonly hideNames: boolean;
  /** The row of the weather effect exists (from v7). */
  readonly weatherOption: boolean;
  /** `features.hide_pets`: the rows "Hide Pets" and "Disable Pets Target" exist. */
  readonly petOptions: boolean;
  /** `features.ignore_npc_dialogue`: the row "Disable NPC Dialog" exists. */
  readonly npcDialogueOption: boolean;
  readonly nameSelf: boolean;
  readonly nameOthers: boolean;
  readonly nameMonsters: boolean;
  readonly zoomLimit: boolean;
  readonly viewMask: boolean;
  readonly cameraLock: boolean;
  readonly weatherEffect: boolean;
  /** `m_OffPets` / `m_OffTarget` (`__HIDE_PETS`). */
  readonly hidePets: boolean;
  readonly offTarget: boolean;
  /** `ignoreNpcDialogue` (`__IGNORE_NPC_DIALOGUE`). */
  readonly ignoreNpcDialogue: boolean;
  /** The page shows the whole screen (the browser's Fullscreen API stands in for `m_bStartFullScreen`). */
  readonly fullscreen: boolean;
  /** The sliders: `m_nSfxLevel` 0..5 ("item effect"), `m_bSFXRenderOff` ("BG effect", off = the other players' skill effects). */
  readonly sfxLevel: number;
  readonly sfxRenderOff: boolean;
  /** `m_fGamma`, `m_nOverBright`, `m_fContrast` (the colour ramp). */
  readonly gamma: number;
  readonly bright: number;
  readonly contrast: number;
  // ---- Game (APP_OPTEX_GAME12) ----
  readonly trade: boolean;
  readonly whisper: boolean;
  readonly party: boolean;
  /** `m_bMessenger` (friend invites) and `m_bMessengerJoin` (the friend-login message). */
  readonly messenger: boolean;
  readonly friendLogin: boolean;
  readonly instantHelp: boolean;
  /** `*m_pGuide == 0` (the guide is shown). */
  readonly guide: boolean;
  /** `m_nWindowAlpha != 255`. */
  readonly translucent: boolean;
  readonly battleBgm: boolean;
  /** The volume sliders, 0..10 (`m_fEffectVolume * 10`, `m_fBGMVolume * 10`). */
  readonly sfxStep: number;
  readonly bgmStep: number;
  readonly autoAttack: boolean;
  /** `PVPCONFIRM_MODE` is NOT set on the own mover (duel requests are accepted). */
  readonly acceptPvp: boolean;
  /** `FREEPK_MODE` of the own mover ("automatic P.K": no Ctrl), before v8; `null` later: the row is hidden. */
  readonly autoPk: boolean | null;
  /** `EQUIP_DENIAL_MODE` is NOT set (others may view the equipment). */
  readonly allowInspect: boolean;
  // ---- Graphics (custom tab, `WndOptGraphics`) ----
  readonly graphics: GraphicsView;
}

/** The custom graphics upgrades (`notes/graphics.md`) and the preset they match. */
export interface GraphicsView {
  /** The preset the quality fields match (`matchingTier`), `custom` when none. */
  readonly tier: 'low' | 'medium' | 'high' | 'custom';
  readonly trilinearFiltering: boolean;
  readonly anisotropy: 1 | 4 | 8 | 16;
  /** MSAA 4x on. */
  readonly msaa: boolean;
  readonly alphaToCoverage: boolean;
  readonly fxaa: boolean;
  readonly detailTexture: boolean;
  readonly rimLight: boolean;
  /** The rim strength slider's step, 0..10. */
  readonly rimLevel: number;
  readonly softShadows: boolean;
  readonly windSway: boolean;
  /** 0 off, 1 objects, 2 all. */
  readonly outlineMode: 0 | 1 | 2;
  readonly skyLighting: boolean;
  readonly softParticles: boolean;
  /** Bloom: lamps at night and spells glow. */
  readonly bloom: boolean;
  // ---- the Tuning tab: slider steps 0..10, other players' effects 0 full / 1 reduced / 2 off
  readonly skyLevel: number;
  readonly outlineWidth: number;
  readonly drawDistance: number;
  readonly effectIntensity: number;
  readonly otherEffects: 0 | 1 | 2;
  readonly lampGlow: number;
  readonly effectGlow: number;
  /** The server's `features.graphics_upgrades`: false hides the custom tabs (exact 2006 parity). */
  readonly enabled: boolean;
}

/** A switch of the Graphics tab. */
export type GraphicsSwitch =
  | 'trilinearFiltering'
  | 'anisotropy'
  | 'msaa'
  | 'alphaToCoverage'
  | 'fxaa'
  | 'detailTexture'
  | 'rimLight'
  | 'rimLevel'
  | 'softShadows'
  | 'windSway'
  | 'outlineMode'
  | 'skyLighting'
  | 'softParticles'
  | 'bloom'
  | 'lampGlow'
  | 'effectGlow'
  | 'skyLevel'
  | 'outlineWidth'
  | 'drawDistance'
  | 'effectIntensity'
  | 'otherEffects';

/** A writable option of the store; the path of `setOptionByPath` (`render.nameSelf`, `game.privacy.trade`, ...). */
export type OptionPath = string;

export interface OptionsWindowPorts {
  view(): OptionsWindowView;
  /** Called after every change of a value the view reads. */
  subscribe(fn: () => void): () => void;
  set(path: OptionPath, value: unknown): void;
  /** `SendOptionEnableRenderMask` with the option. */
  setViewMask(on: boolean): void;
  /** `SendChangePKPVPMode(PVPCONFIRM_MODE, accept ? 3 : 2)`. */
  setAcceptPvp(accept: boolean): void;
  /** `SendChangePKPVPMode(FREEPK_MODE, on ? 0 : 1)`. */
  setAutoPk(on: boolean): void;
  /** `SendQueryEquipSetting(allow)`. */
  setAllowInspect(allow: boolean): void;
  /** Enters or leaves the browser's full screen (must run inside the click). */
  setFullscreen(on: boolean): void;
  /** Graphics tab: the quality fields of a preset (the player's other options kept). */
  setGraphicsPreset(tier: 'low' | 'medium' | 'high'): void;
  /** Graphics tab: one switch (`anisotropy` takes 1/4/8/16, `rimLevel` a step 0..10, `msaa` a boolean). */
  setGraphics(name: GraphicsSwitch, value: boolean | number): void;
}

const NULL_VIEW: OptionsWindowView = {
  early: false,
  voice: true,
  shout: true,
  buffTime: true,
  rollEffect: false,
  mouseSpeed: 1,
  slang: 0,
  guideLevel: 0,
  oldInterface: false,
  objectDetail: 1,
  objectDistant: 1,
  terrainView: 1,
  shadow: 2,
  damageRender: false,
  hideNames: true,
  weatherOption: true,
  petOptions: true,
  npcDialogueOption: true,
  nameSelf: true,
  nameOthers: true,
  nameMonsters: true,
  zoomLimit: true,
  viewMask: true,
  cameraLock: true,
  weatherEffect: false,
  hidePets: false,
  offTarget: false,
  ignoreNpcDialogue: false,
  fullscreen: false,
  sfxLevel: 5,
  sfxRenderOff: false,
  gamma: 1,
  bright: 10,
  contrast: 1,
  trade: true,
  whisper: true,
  party: true,
  messenger: true,
  friendLogin: true,
  instantHelp: true,
  guide: true,
  translucent: false,
  battleBgm: false,
  sfxStep: 10,
  bgmStep: 5,
  autoAttack: true,
  acceptPvp: true,
  autoPk: null,
  allowInspect: true,
  graphics: {
    tier: 'medium',
    trilinearFiltering: false,
    anisotropy: 1,
    msaa: false,
    alphaToCoverage: false,
    fxaa: false,
    detailTexture: false,
    rimLight: false,
    rimLevel: 4,
    softShadows: false,
    windSway: false,
    outlineMode: 0,
    skyLighting: false,
    softParticles: false,
    bloom: false,
    skyLevel: 5,
    outlineWidth: 5,
    drawDistance: 0,
    effectIntensity: 10,
    otherEffects: 0,
    lampGlow: 5,
    effectGlow: 5,
    enabled: true,
  },
};

export const NULL_OPTIONS_PORTS: OptionsWindowPorts = {
  view: () => NULL_VIEW,
  subscribe: () => () => undefined,
  set: () => undefined,
  setViewMask: () => undefined,
  setAcceptPvp: () => undefined,
  setAutoPk: () => undefined,
  setAllowInspect: () => undefined,
  setFullscreen: () => undefined,
  setGraphicsPreset: () => undefined,
  setGraphics: () => undefined,
};
