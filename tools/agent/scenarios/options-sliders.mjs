// The sliders of the options window with real mouse drags and bar clicks: the five of the Video tab (item effect, BG effect, gamma,
// brightness, shade) write the render options, the two of the Game tab (sound effect, BGM) reach the audio engine; a bar click moves
// one step and stops at the end. Puts the defaults back.
export default async function (h) {
  const options = () => h.store({ pos: ['options'] });
  const expect = (what, actual, want) => {
    h.log(what, actual);
    if (JSON.stringify(actual) !== JSON.stringify(want)) throw new Error(`${what}: ${JSON.stringify(actual)}, expected ${JSON.stringify(want)}`);
  };
  const slide = (i, f) => h.slide({ pos: [String(i), String(f)] });
  const click = (i, f) => h.slide({ pos: [String(i), String(f)], flags: { click: true } });

  await h.login();
  await h.applet({ pos: ['APP_OPTIONEX'] });
  await h.tab({ pos: ['Video'] });
  expect('video sliders visible', (await h.sliders()).length, 5);

  // 0 item effect (0..5), 1 BG effect (0..1), 2 gamma, 3 brightness, 4 shade (0..10)
  await slide(0, 0);
  expect('item effect left -> sfxLevel', (await options()).render.sfxLevel, 0);
  await slide(0, 1);
  expect('item effect right -> sfxLevel', (await options()).render.sfxLevel, 5);
  await slide(1, 0);
  expect('BG effect left -> sfxRenderOff', (await options()).render.sfxRenderOff, true);
  await slide(1, 1);
  expect('BG effect right -> sfxRenderOff', (await options()).render.sfxRenderOff, false);
  await slide(2, 1);
  expect('gamma right', (await options()).render.gamma, 2);
  await slide(2, 0);
  expect('gamma left', (await options()).render.gamma, 0);
  await slide(4, 1);
  expect('shade right', (await options()).render.contrast, 2);
  await slide(3, 0);
  expect('brightness left', (await options()).render.bright, -40);
  for (let i = 0; i < 12; i += 1) await click(3, 1);
  expect('brightness: 12 bar clicks stop at the end', (await options()).render.bright, 60);
  await click(3, 0);
  expect('brightness: one bar click back', (await options()).render.bright, 50);

  // the defaults again (gamma 1.0 = step 5, brightness 10 = step 5, contrast 1.0 = step 5)
  await slide(2, 0.5);
  await slide(3, 0.5);
  await slide(4, 0.5);
  const r = (await options()).render;
  expect('back to the defaults', { gamma: r.gamma, bright: r.bright, contrast: r.contrast }, { gamma: 1, bright: 10, contrast: 1 });

  // ---- Game tab: 0 sound effect, 1 BGM ----
  await h.tab({ pos: ['Game / Audio'] });
  expect('game sliders visible', (await h.sliders()).length, 2);
  const audio = () =>
    h.page.evaluate(() => {
      const o = window.__flyffDebug.audio.options;
      return typeof o === 'function' ? o() : o;
    });
  await slide(0, 0);
  expect('sound effect left -> audio engine sfxStep', (await audio()).sfxStep, 0);
  await slide(1, 1);
  expect('BGM right -> audio engine bgmStep', (await audio()).bgmStep, 10);
  await slide(0, 1);
  await slide(1, 0.5);
  const a = await audio();
  expect('volumes back', { sfx: a.sfxStep, bgm: a.bgmStep }, { sfx: 10, bgm: 5 });
  return 'sliders write their options and the audio engine follows';
}
