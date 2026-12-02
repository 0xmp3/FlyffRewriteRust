// The options window of 2006 (v6 profile, `EarlyOptionPages.ts`): its size and three tabs, every switch by a real click on it, the sliders, and
// what the old interface does with the mouse. VSixTest; the options are put back at the end.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario options-v6
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const options = () => h.store({ pos: ['options'] });
  const get = async (path) => path.split('.').reduce((o, k) => o[k], await options());
  /** Clicks the control and compares the option. */
  const sets = async (widc, path, want) => {
    await h.click({ pos: [widc], flags: { wait: 150 } });
    const v = await get(path);
    check(v === want, `${widc} -> ${path} = ${JSON.stringify(v)}`);
  };
  const camera = () => h.page.evaluate(() => window.__flyffDebug.input.camera());

  await h.login();
  if ((await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name)) !== 'VSixTest') throw new Error('VSixTest only');
  await h.applet({ pos: ['APP_OPTIONEX'] });
  await sleep(600);
  const size = await h.page.evaluate(() => {
    const f = [...document.querySelectorAll('.wnd')].find((w) => /^Option/.test(w.textContent.trim()));
    return f ? [f.offsetWidth, f.offsetHeight] : null;
  });
  check(size?.[0] === 480 && size[1] === 320, `APP_OPTIONEX is 480 x 320 (${JSON.stringify(size)})`);
  await h.shot({ pos: ['options-video'] });

  for (const [row, path] of [
    ['TERRAIN_LOD', 'render.terrainView'],
    ['OBJECT_DISTANT', 'render.objectDistant'],
    ['OBJECT_LOD', 'render.objectDetail'],
    ['SHADOW', 'render.shadow'],
  ]) {
    await sets(`WIDC_${row}_LOW`, path, 2);
    await sets(`WIDC_${row}_HIGH`, path, 0);
    await sets(`WIDC_${row}_MID`, path, 1);
  }
  await sets('WIDC_SHADOW_LOW', 'render.shadow', 2);
  await sets('WIDC_MSLOW', 'input.mouseSpeed', 2);
  await sets('WIDC_MSHIGH', 'input.mouseSpeed', 0);
  await sets('WIDC_MSMID', 'input.mouseSpeed', 1);
  await sets('WIDC_VOICEOFF', 'audio.voice', false);
  await sets('WIDC_VOICEON', 'audio.voice', true);
  for (const [w, path] of [
    ['WIDC_VISIBLEKEEPTIME', 'ui.buffTime'],
    ['WIDC_CHECK2', 'game.damageRender'],
    ['WIDC_CHECK5', 'render.sfxRenderOff'],
  ]) {
    const was = await get(path);
    await sets(w, path, !was);
    await sets(w, path, was);
  }
  const sliders = await h.sliders();
  check(sliders.length === 2, `two volume sliders (${sliders.length})`);
  await h.slide({ pos: ['0', '0'] });
  check((await get('audio.sfxStep')) === 0, 'the upper one is the sound effect');
  await h.slide({ pos: ['0', '1'] });
  await h.slide({ pos: ['1', '1'] });
  check((await get('audio.bgmStep')) === 10, 'the lower one is the music');
  await h.slide({ pos: ['1', '0.5'] });

  await h.tab({ pos: ['Etc.'] });
  await h.shot({ pos: ['options-etc'] });
  await sets('WIDC_RADIO2', 'ui.slang', 1);
  await sets('WIDC_RADIO1', 'ui.slang', 0);
  await sets('WIDC_RADIO11', 'ui.guideLevel', 2);
  await sets('WIDC_RADIO10', 'ui.guideLevel', 1);
  await sets('WIDC_RADIO9', 'ui.guideLevel', 0);
  await sets('WIDC_CHECK1', 'ui.windowAlpha', 128);
  await sets('WIDC_CHECK1', 'ui.windowAlpha', 255);
  const help = await get('ui.instantHelp');
  await sets('WIDC_CHECK2', 'ui.instantHelp', !help);
  await sets('WIDC_CHECK2', 'ui.instantHelp', help);
  await sets('WIDC_CHECK3', 'input.rollEffect', true);
  await sets('WIDC_CHECK3', 'input.rollEffect', false);

  await h.tab({ pos: ['Game'] });
  await h.shot({ pos: ['options-game'] });
  for (const [on, off, path] of [
    ['WIDC_RADIO1', 'WIDC_RADIO2', 'trade'],
    ['WIDC_RADIO3', 'WIDC_RADIO4', 'whisper'],
    ['WIDC_RADIO5', 'WIDC_RADIO6', 'party'],
    ['WIDC_SHOUT_ON', 'WIDC_SHOUT_OFF', 'shout'],
    ['WIDC_MESSENGER_ON', 'WIDC_MESSENGER_OFF', 'messenger'],
    ['WIDC_MESSENGERJOIN_ON', 'WIDC_MESSENGERJOIN_OFF', 'messengerJoin'],
  ]) {
    // the server owns these flags: the row sends its command and shows the answer
    for (const [widc, want] of [[off, false], [on, true]]) {
      await h.click({ pos: [widc], flags: { wait: 500 } });
      const s = await h.page.evaluate(() => window.__flyffDebug.agent.store('messenger').settings);
      check(s[path] === want, `${widc} -> the server's ${path} = ${s[path]}`);
    }
  }
  const flags = () => h.page.evaluate(() => window.__flyffDebug.agent.store('self').modeFlags);
  for (const [first, second, what] of [
    ['WIDC_AUTOPK_ON', 'WIDC_AUTOPK_OFF', 'automatic P.K'],
    ['WIDC_ACCEPTPVP_OFF', 'WIDC_ACCEPTPVP_ON', 'PvP requests'],
    ['WIDC_RADIO12', 'WIDC_RADIO13', 'exploring'], // a new character refuses,
  ]) {
    await h.click({ pos: [first], flags: { wait: 700 } });
    const a = await flags();
    await h.click({ pos: [second], flags: { wait: 700 } });
    const b = await flags();
    check(a !== b, `${what}: the server changes the mode (${a} -> ${b})`);
  }

  // the old interface: the middle button turns the camera, the right one does not
  const turn = async (button) => {
    const a = (await camera()).rotx;
    await h.page.mouse.move(250, 250);
    await h.page.mouse.down({ button });
    await h.page.mouse.move(400, 250, { steps: 6 });
    await h.page.mouse.up({ button });
    await sleep(300);
    return Math.abs((await camera()).rotx - a) > 1;
  };
  const close = async () => {
    await h.page.keyboard.press('Escape');
    await sleep(400);
  };
  const setInterface = async (widc, old) => {
    await h.applet({ pos: ['APP_OPTIONEX'] });
    await h.tab({ pos: ['Etc.'] });
    await sets(widc, 'input.oldInterface', old);
    await close();
  };
  await close();
  check((await turn('right')) && !(await turn('middle')), 'new interface: the right button turns the camera');
  await setInterface('WIDC_RADIO7', true);
  check((await turn('middle')) && !(await turn('right')), 'old interface: the middle button turns the camera');
  await setInterface('WIDC_RADIO8', false);

  const names = await get('render.nameMonsters');
  await h.page.keyboard.press('Backquote');
  await sleep(200);
  check((await get('render.nameMonsters')) === !names, 'the key left of "1" switches the monster names');
  await h.page.keyboard.press('Backquote');
  await h.relog();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
