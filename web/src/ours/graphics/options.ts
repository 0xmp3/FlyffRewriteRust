// Ours, not upstream's: the "Graphics upgrades" rows of Options -> Advanced (Phase 4b). Upstream's Advanced page flows every group
// registered on it and scrolls, so ours needs no change to the options window: one registration line in `optionsModule.ts`
// (marked `ours:`). The group sits right after upstream's "Graphics" group (order 10) and before audio (20).
//
// The rows read and write OUR store (`store.ts`), never upstream's options store (`persist: 'none'` with our own source).

import type { ClientContext } from '../../app/context';
import type { OptionControl, OptionSource } from '../../features/options/registry';
import { registerOptionGroup } from '../../features/options/registry';
import { T } from '../../features/options/texts';
import { type OursGraphicsKey, type OursGraphicsOptions, oursGraphics } from './store';

export const GROUP_ID = 'ours.graphics';

/** A source over one of our settings. */
export function oursSource<K extends OursGraphicsKey>(
  key: K,
): OptionSource<OursGraphicsOptions[K]> {
  return {
    get: () => oursGraphics().stored()[key],
    set: (_env, v) => {
      oursGraphics().set({ [key]: v });
    },
    subscribe: (_env, fn) => oursGraphics().subscribe(fn),
  };
}

/** The value each setting takes for "All upgrades on" (each feature adds its own; absent = left as it is). */
export const ALL_ON: Partial<OursGraphicsOptions> = {
  anisotropy: 16,
  trilinear: true,
  fxaa: true,
  alphaToCoverage: true,
  groundDetail: true,
  rimLight: true,
  skyLight: true,
  softShadows: true,
  sunShadows: true,
  oneSun: true,
  pixelLight: true,
  pointLights: true,
  ambientOcclusion: true,
  colourGrade: true,
  bloom: true,
  softParticles: true,
  effectLight: true,
  richEffects: true,
  worldEffects: true,
  windSway: true,
  grassTest: true,
  outlineMode: 2,
  betterWater: true,
  waterReflect: 2,
  smoothSun: true,
  modelDetail: 2,
  objectRange: 1,
  rangeFade: true,
  // confirmed 2026-12-14 ("much nicer now... less abrupt")
  moverFade: true,
  // confirmed 2026-12-14 ("excellent, looks really good"; the user plays Max)
  viewDistance: 2,
  viewHeight: true,
  // the sky (confirmed 2026-12-14): Medium clouds (High costs more for little), our night sky, nights at their darkest
  skyClouds: 2,
  nightSky: 1,
  nightDark: 10,
  // confirmed 2026-12-14
  cloudShadows: true,
  cloudSea: 1,
  // confirmed 2026-12-14 ("looks really good and makes a real difference")
  sharpText: true,
  // confirmed 2026-12-15 ("this is better... this fixes it"; night checked by the user)
  charShade: true,
  // confirmed 2026-12-15 ("now we're cooking. looks really good", after the retune)
  metalGlint: true,
};

/** The rows of the features, in order (each feature adds its controls here). */
export function featureControls(): OptionControl[] {
  return [
    // ---- step 1, sharpness (filtering.ts)
    {
      kind: 'check',
      id: 'ours.graphics.trilinear',
      label: T('Smooth texture filtering'),
      tooltip: T(
        'Blends between texture detail levels and loads them all: no hard bands or shimmer on far ground.',
      ),
      source: oursSource('trilinear'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'choice',
      id: 'ours.graphics.anisotropy',
      label: T('Angle sharpness'),
      tooltip: T(
        'Sharper ground and walls seen at a slant: anisotropic filtering above the Texture filtering setting of the Advanced tab (which offers up to 4x).',
      ),
      source: oursSource('anisotropy'),
      choices: [
        { value: 0, label: T('As above') },
        { value: 8, label: T('8x') },
        { value: 16, label: T('16x') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 1b (post.ts)
    {
      kind: 'check',
      id: 'ours.graphics.fxaa',
      label: T('Smooth edges (FXAA)'),
      tooltip: T(
        'Softens jagged edges of the whole picture; flat textures are left as they are. Works with or without anti-aliasing.',
      ),
      source: oursSource('fxaa'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 1c (modelPatch.ts)
    {
      kind: 'check',
      id: 'ours.graphics.alphaToCoverage',
      label: T('Smooth cut-out edges'),
      tooltip: T(
        'Smooth edges on leaves, hair and fences. Needs Anti-aliasing 4x (Advanced tab).',
      ),
      source: oursSource('alphaToCoverage'),
      enabled: (env) => env.store.getState().render.msaa > 0,
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 1d (terrainPatch.ts)
    {
      kind: 'check',
      id: 'ours.graphics.groundDetail',
      label: T('Ground detail'),
      tooltip: T('A fine grain over the ground up close; fades out with distance.'),
      source: oursSource('groundDetail'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 2 (modelPatch.ts)
    {
      kind: 'check',
      id: 'ours.graphics.rimLight',
      label: T('Rim light'),
      tooltip: T(
        'A soft light along the edges of characters and monsters, in the colour of the hour.',
      ),
      source: oursSource('rimLight'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.rimLevel',
      label: T('Rim light strength'),
      tooltip: T('How bright the light along the edges is.'),
      source: oursSource('rimLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().rimLight,
      default: 4,
      persist: 'none',
      apply: 'live',
    },
    // ---- character shading (modelPatch.ts)
    {
      kind: 'check',
      id: 'ours.graphics.charShade',
      label: T('Character shading'),
      tooltip: T(
        'Characters and monsters are shaded softly from the lit side (sun, or moon with One sun) to the far side, so faces, limbs and armour read with volume instead of one flat brightness.',
      ),
      source: oursSource('charShade'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.charShadeLevel',
      label: T('Shading strength'),
      tooltip: T('How deep the shade on the far side of characters goes.'),
      source: oursSource('charShadeLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().charShade,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- metal.ts
    {
      kind: 'check',
      id: 'ours.graphics.metalGlint',
      label: T('Metal glint'),
      tooltip: T(
        "Steel and gold on players' weapons and shields catch the sun or moon, the sky and the lamps as they turn: a highlight and a sheen of the hour.",
      ),
      source: oursSource('metalGlint'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.metalLevel',
      label: T('Metal glint strength'),
      tooltip: T('How bright the highlight and sheen on metal are.'),
      source: oursSource('metalLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().metalGlint,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- weather/ (rainStreaks.ts, rainMood.ts, wetGlsl.ts)
    {
      kind: 'check',
      id: 'ours.graphics.rainLook',
      label: T('Living weather'),
      tooltip: T(
        "Weather that changes the whole world: heavy dark clouds, a dim sun and grey fog in rain, stronger wind, dense rain streaks slanted by the wind and lit by the hour, lightning and thunder in storms. (The Video tab's Weather switch is the game's own rain and snow.)",
      ),
      source: oursSource('rainLook'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.rainLevel',
      label: T('Rain density'),
      tooltip: T('How many rain streaks fall.'),
      source: oursSource('rainLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().rainLook,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'check',
      id: 'ours.graphics.wetGround',
      label: T('Wet ground and puddles'),
      tooltip: T(
        'Rain makes the ground and buildings darker and glossy, puddles gather on flat ground with ripples while it rains, and everything dries slowly after. Needs Living weather.',
      ),
      source: oursSource('wetGround'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 3 (skyLight.ts)
    {
      kind: 'check',
      id: 'ours.graphics.skyLight',
      label: T('Sky lighting'),
      tooltip: T(
        'The shade takes the colour of the sky: blue-white by day, orange at sunset, cool at night.',
      ),
      source: oursSource('skyLight'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.skyLevel',
      label: T('Sky lighting strength'),
      tooltip: T('How strongly the sky colours the shade.'),
      source: oursSource('skyLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().skyLight,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 4 (softShadow.ts)
    {
      kind: 'check',
      id: 'ours.graphics.softShadows',
      label: T('Soft shadows'),
      tooltip: T(
        'Soft shadow edges in the colour of the hour. Needs a shadow-map setting under Video -> Shadow (not the round shadows).',
      ),
      source: oursSource('softShadows'),
      enabled: (env) => env.store.getState().render.shadow !== 2,
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 4b (sunShadow.ts)
    {
      kind: 'check',
      id: 'ours.graphics.sunShadows',
      label: T('Shadows from everything'),
      tooltip: T(
        'Our own shadow map: every object and character casts, every surface receives (bridges, paving), from the sun of the hour. Needs a shadow-map setting under Video -> Shadow.',
      ),
      source: oursSource('sunShadows'),
      enabled: (env) => env.store.getState().render.shadow !== 2,
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.sunLevel',
      label: T('Shadow darkness'),
      tooltip: T('How dark the shadows of Shadows from everything are.'),
      source: oursSource('sunLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().sunShadows,
      default: 7,
      persist: 'none',
      apply: 'live',
    },
    // ---- L3 (smoothSun.ts oursEnvLight, Sky.ts)
    {
      kind: 'check',
      id: 'ours.graphics.oneSun',
      label: T('One sun'),
      tooltip: T(
        'The light on characters and ground, the shadows and the sun in the sky all follow the same sun and moon, which rise and set with the game clock.',
      ),
      source: oursSource('oneSun'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.moonLevel',
      label: T('Moonlight'),
      tooltip: T(
        'With One sun: how strongly the moon lights the night (and how dark the rest stays).',
      ),
      source: oursSource('moonLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().oneSun,
      default: 6,
      persist: 'none',
      apply: 'live',
    },
    // ---- smoothSun.ts oursEnvLight
    {
      kind: 'slider',
      id: 'ours.graphics.nightDark',
      label: T('Night darkness'),
      tooltip: T(
        'How dark nights are: 0 as the game has them. The shade, the fog and the night sky go darker; moonlit faces and lamps keep their light.',
      ),
      source: oursSource('nightDark'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    // ---- L3b (pixelLight.ts)
    {
      kind: 'check',
      id: 'ours.graphics.pixelLight',
      label: T('Per-pixel light'),
      tooltip: T(
        'Sunlight is shaded per pixel from each surface, so it follows slopes and the sun smoothly.',
      ),
      source: oursSource('pixelLight'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.bakedLevel',
      label: T('Baked ground light'),
      tooltip: T(
        "The ground's painted-in light and shade from the original's fixed sun: 10 as it is, lower so the real sun decides.",
      ),
      source: oursSource('bakedLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      default: 10,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 6 (softParticles.ts)
    {
      kind: 'check',
      id: 'ours.graphics.softParticles',
      label: T('Soft effects'),
      tooltip: T(
        'Spells, flames and particles fade softly where they meet the ground or a wall instead of cutting a hard line.',
      ),
      source: oursSource('softParticles'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- modelDetail.ts
    {
      kind: 'choice',
      id: 'ours.graphics.modelDetail',
      label: T('Model detail'),
      tooltip: T(
        'How far trees, houses and characters keep their full detail. Game: they turn simpler a few steps away (Object Detail sets how far). Far: three times further. Full: always full detail, no swap while walking.',
      ),
      source: oursSource('modelDetail'),
      choices: [
        { value: 0, label: T('Game') },
        { value: 1, label: T('Far') },
        { value: 2, label: T('Full') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    // ---- objectRange.ts
    {
      kind: 'choice',
      id: 'ours.graphics.objectRange',
      label: T('Object range'),
      tooltip: T(
        'How far props are drawn. Game: as Object Range sets it (small things like mushrooms and rocks 40-70 m). Far: small things 2.5 times further. Max: 4 times, trees and houses further too.',
      ),
      source: oursSource('objectRange'),
      choices: [
        { value: 0, label: T('Game') },
        { value: 1, label: T('Far') },
        { value: 2, label: T('Max') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'check',
      id: 'ours.graphics.rangeFade',
      label: T('Fade in at the edge'),
      tooltip: T('Props at the edge of the range dissolve in over a few steps instead of appearing at once.'),
      source: oursSource('rangeFade'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- moverFade.ts
    {
      kind: 'check',
      id: 'ours.graphics.moverFade',
      label: T('Fade in monsters'),
      tooltip: T(
        'Monsters and other characters fade in over half a second when the server sends them (about 70-90 m away) instead of appearing at once.',
      ),
      source: oursSource('moverFade'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- sharpText.ts
    {
      kind: 'check',
      id: 'ours.graphics.sharpText',
      label: T('Sharp text'),
      tooltip: T(
        'Outlined text (names over heads, window titles and numbers) gets one smooth outline instead of eight offset copies, which break into ghost edges when the screen or UI is scaled.',
      ),
      source: oursSource('sharpText'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- viewDistance.ts
    {
      kind: 'choice',
      id: 'ours.graphics.viewDistance',
      label: T('View distance'),
      tooltip: T(
        'How far the world is drawn. Game: 512 m, fog from 70 to 400 m. Far: 1 km, the fog lifts to 700 m. Max: 1.5 km, fog to 1.1 km.',
      ),
      source: oursSource('viewDistance'),
      choices: [
        { value: 0, label: T('Game') },
        { value: 1, label: T('Far') },
        { value: 2, label: T('Max') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'check',
      id: 'ours.graphics.viewHeight',
      label: T('See far when high'),
      tooltip: T(
        'On a board or high ground the fog moves back and towns stay drawn below you (up to 250 m above the ground). No change on the ground.',
      ),
      source: oursSource('viewHeight'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- outlines.ts
    {
      kind: 'choice',
      id: 'ours.graphics.outlineMode',
      label: T('Outlines'),
      tooltip: T(
        'Ink lines, the comic-book look. Objects: characters, monsters and solid props. All: also leaves, rocks, ridges and horizons.',
      ),
      source: oursSource('outlineMode'),
      choices: [
        { value: 0, label: T('Off') },
        { value: 1, label: T('Objects') },
        { value: 2, label: T('All') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.outlineWidth',
      label: T('Outline width'),
      tooltip: T('How thick the ink lines are: thin at 0, as built at 5, bold at 10.'),
      source: oursSource('outlineWidth'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().outlineMode > 0,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- wind.ts
    {
      kind: 'check',
      id: 'ours.graphics.windSway',
      label: T('Wind in the trees'),
      tooltip: T('Trees, bushes and flowers sway in the wind; gusts roll across the land.'),
      source: oursSource('windSway'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.windLevel',
      label: T('Wind strength'),
      tooltip: T('How strongly the wind moves the trees and plants.'),
      source: oursSource('windLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().windSway,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- grass.ts (a test: the user looks before any world-wide grass)
    {
      kind: 'check',
      id: 'ours.graphics.grassTest',
      label: T('Grass'),
      tooltip: T(
        'Short grass tufts grow where the ground is grassy, coloured like it, in the shade of trees and houses, moving in the wind.',
      ),
      source: oursSource('grassTest'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.grassHeight',
      label: T('Grass height'),
      tooltip: T('How tall the grass tufts are.'),
      source: oursSource('grassHeight'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().grassTest,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'choice',
      id: 'ours.graphics.grassStyle',
      label: T('Grass style'),
      tooltip: T(
        "Blades: fine grass grown by the game. Clumps: the game's own grass clumps, like the ones around the Flaris trees.",
      ),
      source: oursSource('grassStyle'),
      choices: [
        { value: 0, label: T('Blades') },
        { value: 1, label: T('Clumps') },
      ],
      visible: () => oursGraphics().stored().grassTest,
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    // ---- frameLimit.ts
    {
      kind: 'choice',
      id: 'ours.graphics.frameCap',
      label: T('Frame rate limit'),
      tooltip: T(
        'Caps the frames per second. Display: as many as the screen shows (always in sync with it, no tearing). A cap above the rate of the screen changes nothing.',
      ),
      source: oursSource('frameCap'),
      choices: [
        { value: 0, label: T('Display (vsync)') },
        { value: 30, label: T('30') },
        { value: 60, label: T('60') },
        { value: 90, label: T('90') },
        { value: 120, label: T('120') },
        { value: 144, label: T('144') },
        { value: 165, label: T('165') },
        { value: 240, label: T('240') },
      ],
      style: 'combo',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'check',
      id: 'ours.graphics.evenPacing',
      label: T('Even pacing'),
      tooltip: T(
        'Rounds the limit down to whole screen refreshes so frames come at a steady rhythm (on a 165 Hz screen: 30 runs at 27.5, 60 at 55, 90 to 144 at 82.5). Without it the frames alternate and walking can look jerky.',
      ),
      source: oursSource('evenPacing'),
      default: true,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'check',
      id: 'ours.graphics.cameraSpan',
      label: T('Smooth camera at low fps'),
      tooltip: T(
        'Below 60 frames per second the camera and the characters move in step, so walking does not wobble.',
      ),
      source: oursSource('cameraSpan'),
      default: true,
      persist: 'none',
      apply: 'live',
    },
    // ---- worldSfx.ts
    {
      kind: 'check',
      id: 'ours.graphics.worldEffects',
      label: T('Map effects'),
      tooltip: T(
        'The effects the maps place in the world: the lodestars, waterfall spray, light glows, sparkles and gates.',
      ),
      source: oursSource('worldEffects'),
      default: true,
      persist: 'none',
      apply: 'live',
    },
    // ---- richEffects.ts
    {
      kind: 'check',
      id: 'ours.graphics.richEffects',
      label: T('Rich effect colours'),
      tooltip: T(
        'Spells and auras that overlap keep their colour instead of washing out to white. Uses a little more video memory.',
      ),
      source: oursSource('richEffects'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    // ---- water.ts
    {
      kind: 'check',
      id: 'ours.graphics.betterWater',
      label: T('Better water'),
      tooltip: T(
        'Water reflects the sky, ripples, catches the sun, moon and lamps, and fades softly at the shore.',
      ),
      source: oursSource('betterWater'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'choice',
      id: 'ours.graphics.waterReflect',
      label: T('Water reflections'),
      tooltip: T(
        'Mirror the world in the water, at low or high resolution. Drawn only while water is in view.',
      ),
      source: oursSource('waterReflect'),
      choices: [
        { value: 0, label: T('Off') },
        { value: 1, label: T('Low') },
        { value: 2, label: T('High') },
      ],
      style: 'radios',
      visible: () => oursGraphics().stored().betterWater,
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    // ---- clouds/skyClouds.ts, clouds/backdrop.ts
    {
      kind: 'choice',
      id: 'ours.graphics.skyClouds',
      label: T('Sky clouds'),
      tooltip: T(
        'Real clouds high over the world that drift with the wind and take the light of the sun and moon. Low: a light sheet, cheap. Medium and High: full clouds with depth (High is sharper and costs more).',
      ),
      source: oursSource('skyClouds'),
      choices: [
        { value: 0, label: T('Off') },
        { value: 1, label: T('Low') },
        { value: 2, label: T('Medium') },
        { value: 3, label: T('High') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'choice',
      id: 'ours.graphics.skyBackdrop',
      label: T('Sky backdrop'),
      tooltip: T(
        "Painted: the game's own sky painting, clouds and all. Gradient: the painting's colours without its painted clouds (the night sky keeps its stars).",
      ),
      source: oursSource('skyBackdrop'),
      choices: [
        { value: 0, label: T('Painted') },
        { value: 1, label: T('Gradient') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'check',
      id: 'ours.graphics.cloudShadows',
      label: T('Cloud shadows'),
      tooltip: T('The sky clouds cast soft shadows that drift over the land with them. Needs Sky clouds.'),
      source: oursSource('cloudShadows'),
      enabled: () => (oursGraphics().stored().skyClouds) > 0,
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'choice',
      id: 'ours.graphics.cloudSea',
      label: T('Cloud sea'),
      tooltip: T(
        "Classic: the game's two flat cloud layers around the continents. New: a sea of real clouds filling the void, lapping at the cliffs, lit by the sun and moon.",
      ),
      source: oursSource('cloudSea'),
      choices: [
        { value: 0, label: T('Classic') },
        { value: 1, label: T('New') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'choice',
      id: 'ours.graphics.nightSky',
      label: T('Night sky'),
      tooltip: T(
        "Classic: the game's own night painting. New: a night sky drawn sharp at any resolution, with stars, a galaxy and a shining moon.",
      ),
      source: oursSource('nightSky'),
      choices: [
        { value: 0, label: T('Classic') },
        { value: 1, label: T('New') },
      ],
      style: 'radios',
      default: 0,
      persist: 'none',
      apply: 'live',
    },
    // ---- effectLight.ts
    {
      kind: 'check',
      id: 'ours.graphics.effectLight',
      label: T('Effect light'),
      tooltip: T(
        'Skills, buffs, armour auras and weapon element glows light up what is around them, in their own colour.',
      ),
      source: oursSource('effectLight'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.effectLevel',
      label: T('Effect light strength'),
      tooltip: T('How bright the light of effects is.'),
      source: oursSource('effectLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().effectLight,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 7 (bloom.ts)
    {
      kind: 'check',
      id: 'ours.graphics.bloom',
      label: T('Glow'),
      tooltip: T('Lit windows, lamps and lanterns glow softly at night.'),
      source: oursSource('bloom'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.bloomLevel',
      label: T('Glow strength'),
      tooltip: T('How strong the glow is around lights.'),
      source: oursSource('bloomLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().bloom,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- L4 (colourGrade.ts)
    {
      kind: 'check',
      id: 'ours.graphics.colourGrade',
      label: T('Colour mood'),
      tooltip: T(
        'A gentle colour mood per hour: a golden dawn and evening, a clear day, a cool blue night.',
      ),
      source: oursSource('colourGrade'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.gradeLevel',
      label: T('Colour mood strength'),
      tooltip: T('How strong the colour mood is: 0 the original colours.'),
      source: oursSource('gradeLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().colourGrade,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- L4 (ambientOcclusion.ts)
    {
      kind: 'check',
      id: 'ours.graphics.ambientOcclusion',
      label: T('Ambient occlusion'),
      tooltip: T(
        'Corners, the foot of walls and the ground under things get a little darker, where less sky light reaches.',
      ),
      source: oursSource('ambientOcclusion'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.aoLevel',
      label: T('Occlusion strength'),
      tooltip: T('How dark the occluded places get.'),
      source: oursSource('aoLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().ambientOcclusion,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- L3b' (pointLights.ts)
    {
      kind: 'check',
      id: 'ours.graphics.pointLights',
      label: T('Night lights'),
      tooltip: T(
        'At night, lit windows, lanterns and lamps cast real light on the ground, walls and characters around them.',
      ),
      source: oursSource('pointLights'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'slider',
      id: 'ours.graphics.pointLevel',
      label: T('Night light strength'),
      tooltip: T('How bright the night lights are around them.'),
      source: oursSource('pointLevel'),
      steps: 10,
      toValue: (step) => step,
      toStep: (value) => value,
      visible: () => oursGraphics().stored().pointLights,
      default: 5,
      persist: 'none',
      apply: 'live',
    },
    // ---- step 4d (smoothSun.ts)
    {
      kind: 'check',
      id: 'ours.graphics.smoothSun',
      label: T('Smooth sun movement'),
      tooltip: T(
        'The light turns gradually at 7:00, 18:00 and 20:00 instead of jumping (the original jumps there).',
      ),
      source: oursSource('smoothSun'),
      default: false,
      persist: 'none',
      apply: 'live',
    },
  ];
}

const allowed = (): boolean => oursGraphics().gate() === 'allowed';

function controls(): OptionControl[] {
  const head: OptionControl[] = [
    {
      kind: 'text',
      id: 'ours.graphics.about',
      label: T('About'),
      text: () => 'Turned off on this server (admin: Play settings, graphics.upgrades).',
      // the tab's header says the rest; this line only explains an empty tab
      visible: () => !allowed(),
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'button',
      id: 'ours.graphics.allOn',
      label: T('All upgrades on'),
      run: () => {
        oursGraphics().set(ALL_ON);
      },
      visible: allowed,
      persist: 'none',
      apply: 'live',
    },
    {
      kind: 'button',
      id: 'ours.graphics.allOff',
      label: T('All upgrades off'),
      run: () => {
        oursGraphics().reset();
      },
      visible: allowed,
      persist: 'none',
      apply: 'live',
    },
  ];
  // the gate hides every feature row; a row's own `visible` (a slider under its switch) applies on top
  const rows = featureControls().map(
    (c): OptionControl => ({
      ...c,
      visible: (env) => allowed() && (c.visible ? c.visible(env) : true),
    }),
  );
  return [...head, ...rows];
}

/** A section of a category: a title and its controls (by id after `ours.graphics.`), in display order. */
export interface UpgradeSection {
  readonly id: string;
  readonly title: string;
  readonly ids: readonly string[];
}

/** A category of the Upgrades tab: one radio in the tab's header, the page shows only its sections. */
export interface UpgradeCategory {
  readonly id: string;
  readonly label: string;
  readonly tooltip: string;
  readonly sections: readonly UpgradeSection[];
}

/**
 * The categories of our Upgrades tab (notes/options-reorg.md, 2026-12-15). Inside a section: choices first (a row each), then the
 * switches (two per line, paired by topic), then the sliders of those switches (each shown only while its switch is on).
 */
export const CATEGORIES: readonly UpgradeCategory[] = [
  {
    id: 'detail',
    label: 'Detail',
    tooltip: 'How far the world is drawn, and how sharp.',
    sections: [
      {
        id: 'distance',
        title: 'Distance',
        ids: ['viewDistance', 'objectRange', 'modelDetail', 'viewHeight', 'rangeFade', 'moverFade'],
      },
      {
        id: 'sharpness',
        title: 'Sharpness',
        ids: ['anisotropy', 'trilinear', 'fxaa', 'alphaToCoverage', 'groundDetail', 'sharpText'],
      },
    ],
  },
  {
    id: 'light',
    label: 'Light',
    tooltip: 'The sun, the moon, shadows and lamps.',
    sections: [
      {
        id: 'sun',
        title: 'Sun and moon',
        ids: ['oneSun', 'smoothSun', 'skyLight', 'moonLevel', 'skyLevel', 'nightDark'],
      },
      {
        id: 'shadows',
        title: 'Shadows',
        ids: ['sunShadows', 'softShadows', 'ambientOcclusion', 'sunLevel', 'aoLevel'],
      },
      {
        id: 'ground',
        title: 'Ground and lamps',
        ids: ['pixelLight', 'pointLights', 'bakedLevel', 'pointLevel'],
      },
    ],
  },
  {
    id: 'sky',
    label: 'Sky',
    tooltip: 'Clouds, the night sky and the weather.',
    sections: [
      {
        id: 'sky',
        title: 'Sky',
        ids: ['skyClouds', 'skyBackdrop', 'nightSky', 'cloudSea', 'cloudShadows'],
      },
      { id: 'weather', title: 'Weather', ids: ['rainLook', 'wetGround', 'rainLevel'] },
    ],
  },
  {
    id: 'world',
    label: 'World',
    tooltip: 'Water, plants and the effects in the world.',
    sections: [
      { id: 'water', title: 'Water', ids: ['betterWater', 'waterReflect'] },
      {
        id: 'nature',
        title: 'Nature',
        ids: ['windSway', 'grassTest', 'windLevel', 'grassStyle', 'grassHeight'],
      },
      {
        id: 'effects',
        title: 'Effects',
        ids: ['worldEffects', 'softParticles', 'richEffects', 'effectLight', 'effectLevel'],
      },
    ],
  },
  {
    id: 'look',
    label: 'Look',
    tooltip: 'How characters, colours and edges look.',
    sections: [
      {
        id: 'characters',
        title: 'Characters',
        ids: ['charShade', 'rimLight', 'metalGlint', 'charShadeLevel', 'rimLevel', 'metalLevel'],
      },
      {
        id: 'colour',
        title: 'Colour and outlines',
        ids: ['outlineMode', 'colourGrade', 'bloom', 'gradeLevel', 'bloomLevel', 'outlineWidth'],
      },
    ],
  },
  {
    id: 'frames',
    label: 'Frame rate',
    tooltip: 'Frame rate limit and smooth motion.',
    sections: [
      { id: 'frames', title: 'Frame rate', ids: ['frameCap', 'evenPacing', 'cameraSpan'] },
    ],
  },
];

/** The option group id of a section (`ours.graphics.<category>.<section>`). */
export function sectionGroupId(category: string, section: string): string {
  return `${GROUP_ID}.${category}.${section}`;
}

/** Registers our groups: the head (about, all on / off) and one per section (call after upstream's shipped groups). */
export function registerOursGraphicsOptions(ctx: ClientContext): () => void {
  const all = controls();
  const byId = new Map(all.map((c) => [c.id.replace('ours.graphics.', ''), c]));
  const head = ['about', 'allOn', 'allOff'].flatMap((k) => byId.get(k) ?? []);
  const offs = [
    registerOptionGroup(ctx, {
      id: GROUP_ID,
      tab: 'advanced',
      order: 15,
      title: T('Graphics upgrades'),
      controls: head,
    }),
  ];
  let n = 0;
  for (const cat of CATEGORIES) {
    for (const sec of cat.sections) {
      const controls = sec.ids.flatMap((k) => byId.get(k) ?? []);
      n += 1;
      offs.push(
        registerOptionGroup(ctx, {
          id: sectionGroupId(cat.id, sec.id),
          tab: 'advanced',
          order: 15 + n / 100,
          title: T(sec.title),
          controls,
        }),
      );
    }
  }
  return () => {
    for (const off of offs) off();
  };
}
