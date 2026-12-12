// The old collecting in the client (v6 profile, or V15 with `gameplay.v6_collecting`): the tool in the hand, the corpse as a
// target, "Collect Supplement", the motion, the shrinking corpse, walking ends it. The rules are the bot test
// `tests/tests/v6_collector.rs`. VSixTest (v6) or AgentOne (V15); it gets an Ultra Collecter.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt //     node tools/agent/harness.mjs scenario collector-v6
//   node tools/agent/harness.mjs scenario collector-v6      (V15)
const ULTRA = 4003;
const MINERAL = 3200;
const R_WEAPON = 10;
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const inv = () => h.page.evaluate(() => window.__flyffDebug.features.inventory());
  const minerals = async () => (await inv()).bag.filter((x) => x.itemId === MINERAL).reduce((n, x) => n + x.num, 0);
  const self = () => h.page.evaluate(() => window.__flyffDebug.features.oldCollecting());

  await h.login();
  const me = await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name);
  if (me !== 'VSixTest' && me !== 'AgentOne') throw new Error('VSixTest or AgentOne only');
  // V15 (and the v6 text fixes) spell it "Mine Catcher", the 2006 data "MineCatcher"
  const CATCHER = me === 'AgentOne' ? 'Mine Catcher' : 'MineCatcher';
  // the tool: from the bag (or made), onto the hand with a double click (the probe: no window layout to hunt)
  if (!(await inv()).equip.some((x) => x.itemId === ULTRA)) {
    if (!(await inv()).bag.some((x) => x.itemId === ULTRA)) await h.gm({ pos: ['createitem', String(ULTRA), '1'] });
    await sleep(400);
    const it = (await inv()).bag.find((x) => x.itemId === ULTRA);
    await h.page.evaluate((slot) => window.__flyffDebug.features.inventoryUse(slot), it.slot);
    await sleep(800);
  }
  check((await inv()).equip.some((x) => x.part === R_WEAPON && x.itemId === ULTRA), 'the Ultra Collecter is in the hand');

  // "Collect Supplement" in the motion window (V15's data gets it back from `flyff_data::v6_collect`): look at the shot
  await h.applet({ pos: ['APP_MOTION'] });
  await sleep(800);
  await h.shot({ pos: ['collector-motions'] });
  await h.applet({ pos: ['APP_MOTION'] });

  // its own catcher, in open country; a full corpse stays for three minutes
  await h.gm({ pos: ['teleport', '1', '6700', '3300'] });
  await h.settle();
  const old = (await h.near({ pos: [CATCHER], flags: {} })).map((e) => e.id);
  await h.gm({ pos: ['createnpc', 'MI_MINECATCHER', '1', '0'] });
  let before;
  for (let i = 0; i < 20 && !before; i++) {
    await sleep(200);
    before = (await h.near({ pos: [CATCHER], flags: {} })).find((e) => !old.includes(e.id));
  }
  if (!before) throw new Error('no catcher was created');
  log(`catcher: ${JSON.stringify(before).slice(0, 400)}`);
  await h.shot({ pos: ['collector-alive'] });
  await h.gm({ pos: ['onekill'] });
  await h.gm({ pos: ['aroundkill'] });
  await h.gm({ pos: ['noonekill'] });
  await sleep(2500);
  const corpse = (await h.near({ pos: [CATCHER], flags: {} })).find((e) => e.id === before.id);
  check(corpse !== undefined, 'the corpse stays');
  await h.shot({ pos: ['collector-corpse'] });
  // the corpse is large and lies partly off the screen: points until it is the target
  let hit = false;
  for (const [x, y] of [[640, 300], [560, 240], [720, 240], [640, 180], [480, 300], [800, 300], [640, 420], [400, 200], [880, 200]]) {
    await h.page.mouse.click(x, y);
    await sleep(250);
    hit = await h.page.evaluate(() => /Mine ?Catcher/.test(JSON.stringify(window.__flyffDebug.features.targetFrame())));
    if (hit) break;
  }
  check(hit, 'the corpse can be targeted');
  const n0 = await minerals();
  // "Collect Supplement" (MOT_BASE_COLLECT) like a click in the motion window
  await h.page.evaluate(() => window.__flyffDebug.features.motionRun(24));
  await sleep(6500);
  log(`stats ${JSON.stringify(await self())}`);
  const n1 = await minerals();
  check(n1 - n0 >= 3, `supplements come in (${n0} -> ${n1})`);
  await h.shot({ pos: ['collector-collecting'] });
  await sleep(15000);
  await h.shot({ pos: ['collector-smaller'] });
  const n2 = await minerals();
  check(n2 - n1 >= 12, `one a second (${n1} -> ${n2})`);
  await h.page.keyboard.down('KeyW');
  await sleep(600);
  await h.page.keyboard.up('KeyW');
  await sleep(1500);
  const n3 = await minerals();
  await sleep(3000);
  check((await minerals()) === n3, 'walking forward ends it (backwards is refused while collecting, as in v5)');
  await h.shot({ pos: ['collector-walked'] });
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
