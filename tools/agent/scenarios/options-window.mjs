// The options window (APP_OPTIONEX) end to end, with real clicks: each control writes its option (or sends its packet), the game
// reacts, the window shows the new value, and every value is put back at the end.
const PVPCONFIRM_MODE = 0x2000;
const EQUIP_DENIAL_MODE = 0x20000;

export default async function (h) {
  const options = () => h.store({ pos: ['options'] });
  const modeFlags = async () => (await h.store({ pos: ['self'] })).modeFlags;
  const checked = async (name) => {
    for (const w of await h.ui()) {
      const c = w.controls.find((x) => x.name === name);
      if (c) return c.checked === true;
    }
    throw new Error(`${name} is not visible`);
  };
  const expect = (what, actual, want) => {
    h.log(what, actual);
    if (actual !== want) throw new Error(`${what}: ${JSON.stringify(actual)}, expected ${JSON.stringify(want)}`);
  };
  const click = (name) => h.click({ pos: [name], flags: { wait: 500 } });

  await h.login();
  await h.gm({ pos: ['teleport', '1', '6968', '3328'] });
  await h.settle();
  await h.applet({ pos: ['APP_OPTIONEX'] });
  await h.tab({ pos: ['Video'] });

  // ---- Video tab ----
  await click('WIDC_OBJECT_DISTANT_LOW');
  expect('object range Low -> render.objectDistant', (await options()).render.objectDistant, 2);
  expect('Low radio checked', await checked('WIDC_OBJECT_DISTANT_LOW'), true);
  expect('Middle radio unchecked', await checked('WIDC_OBJECT_DISTANT_MID'), false);
  await click('WIDC_OBJECT_DISTANT_MID');
  expect('object range Middle', (await options()).render.objectDistant, 1);

  const npcNames = async () => (await h.labels()).filter((t) => t.text === 'Lui' || t.text === 'Jeff').length;
  const before = await npcNames();
  await click('WIDC_CHECK8'); // Show NPC Name off
  expect('render.nameMonsters', (await options()).render.nameMonsters, false);
  await h.sleep(300);
  expect('NPC names drawn while off', await npcNames(), 0);
  await click('WIDC_CHECK8');
  expect('render.nameMonsters back on', (await options()).render.nameMonsters, true);
  await h.sleep(300);
  expect('NPC names drawn again', (await npcNames()) === before && before > 0, true);

  await click('WIDC_CHECK1'); // Expand Camera Viewpoint = zoomLimit off
  expect('input.zoomLimit', (await options()).input.zoomLimit, false);
  await click('WIDC_CHECK1');
  expect('input.zoomLimit back', (await options()).input.zoomLimit, true);

  // ---- Game tab ----
  await h.tab({ pos: ['Game / Audio'] });
  await click('WIDC_RADIO2'); // trading: refuse
  expect('game.privacy.trade', (await options()).game.privacy.trade, false);
  await click('WIDC_RADIO1');
  expect('game.privacy.trade back', (await options()).game.privacy.trade, true);

  await click('WIDC_CHECK3'); // translucency
  expect('ui.windowAlpha', (await options()).ui.windowAlpha, 128);
  await click('WIDC_CHECK3');
  expect('ui.windowAlpha back', (await options()).ui.windowAlpha, 255);

  // the server-side modes: the radio follows the server's ModifyMode answer
  await click('WIDC_ACCEPTPVP_OFF');
  await h.sleep(800);
  expect('PVPCONFIRM_MODE set by the server', ((await modeFlags()) & PVPCONFIRM_MODE) !== 0, true);
  expect('duel OFF radio checked', await checked('WIDC_ACCEPTPVP_OFF'), true);
  await click('WIDC_ACCEPTPVP_ON');
  await h.sleep(800);
  expect('PVPCONFIRM_MODE cleared', ((await modeFlags()) & PVPCONFIRM_MODE) !== 0, false);

  const denied = ((await modeFlags()) & EQUIP_DENIAL_MODE) !== 0;
  await click(denied ? 'WIDC_RADIO12' : 'WIDC_RADIO13');
  await h.sleep(800);
  expect('EQUIP_DENIAL_MODE flipped', ((await modeFlags()) & EQUIP_DENIAL_MODE) !== 0, !denied);
  await click(denied ? 'WIDC_RADIO13' : 'WIDC_RADIO12');
  await h.sleep(800);
  expect('EQUIP_DENIAL_MODE restored', ((await modeFlags()) & EQUIP_DENIAL_MODE) !== 0, denied);

  // V15 hides the automatic P.K row
  const pk = (await h.ui()).flatMap((w) => w.controls).some((c) => c.name === 'WIDC_AUTOPK_ON');
  expect('automatic P.K row hidden', pk, false);
  return 'options window: video and game tabs write their options and modes';
}
