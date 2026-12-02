// The Ctrl auto-attack before v8 and the fight of a hidden tab, with two players (the setup of pk-karma-v6; v6 profile).
//   1. ONE click with Ctrl held, Ctrl released after the first hit: VSixTest keeps attacking the partner (several hits);
//   2. VSixTest's tab goes hidden (`test.simulateHidden`) and its page draws no more frames (requestAnimationFrame is cut, as the browser
//      does): the fight goes on (the worker timer of the background pump).
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';

const FIELD = [6700, 3300]; // west of Flaris: penalty PK

export default async function (h, { flags = {} }) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const home = join(process.cwd(), '.dev-v6');
  const auth = (a) => execFileSync(join(process.cwd(), 'target', 'debug', 'flyff.exe'), ['--home', home, 'account', 'set-auth', 'pkvictim', a]);
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(600);
  };
  const me = () => h.page.evaluate(() => { const s = window.__flyffDebug.agent.store('self'); return { name: s.name, hp: s.hp, dead: s.dead }; });
  // the hits among HP samples (regeneration raises the HP in between)
  const drops = (s) => s.slice(1).filter((v, i) => v < s[i]).length;
  const hp2 = () => h.as2(async () => (await me()).hp);
  const revive = async () => {
    if (!(await me()).dead) return;
    await h.click({ pos: ['WIDC_REVIVAL_TO_LODESTAR'], flags: { wait: 2500 } });
    await h.settle(60_000).catch(() => {});
  };
  const setup = async (dx, str, sta) => {
    await gm('noundying');
    await revive();
    await gm('level', 'mercenary', 30);
    await gm('stat', 'str', str);
    await gm('stat', 'sta', sta);
    await gm('PvpParam', 0, 0);
    await gm('teleport', 1, FIELD[0] + dx, FIELD[1] + dx);
    await h.settle();
    await gm('heal');
  };
  await h.login();
  if ((await me()).name !== 'VSixTest') throw new Error('VSixTest only');
  await setup(0, 30, 100);
  auth('admin');
  await h.closeSecond();
  await h.second({ file: 'pk-account.txt', name: flags.partner ?? 'PkVictim' });
  await h.as2(() => setup(2, 15, 300));
  auth('player');
  await sleep(1500);

  // ---- 1. one Ctrl click
  const partner = async () => (await h.near({ flags: { n: 100 } })).find((e) => e.name === (flags.partner ?? 'PkVictim'));
  let t = await partner();
  for (let i = 0; i < 25 && !t?.screen; i++) {
    await h.page.keyboard.down('ArrowLeft');
    await sleep(200);
    await h.page.keyboard.up('ArrowLeft');
    await sleep(150);
    t = await partner();
  }
  if (!t?.screen) throw new Error('the partner is not on the screen');
  const before = await hp2();
  await h.page.mouse.move(...t.screen.click);
  await sleep(200);
  await h.page.keyboard.down('Control');
  await h.page.mouse.click(...t.screen.click);
  for (let i = 0; i < 40 && (await hp2()) === before; i++) await sleep(100);
  await h.page.keyboard.up('Control');
  const first = await hp2();
  check(first < before, `one Ctrl click hits (${before} -> ${first})`);
  const samples = [];
  for (let i = 0; i < 12; i++) {
    await sleep(500);
    samples.push(await hp2());
  }
  check(drops([first, ...samples]) >= 4, `the attack goes on with Ctrl released (${samples})`);

  // ---- 2. hidden
  const pumps0 = await h.page.evaluate(() => {
    window.__raf = window.requestAnimationFrame;
    window.__flyffDebug.test.simulateHidden(true);
    window.requestAnimationFrame = () => 0;
    return window.__flyffDebug.loop().renderedFrames ?? null;
  });
  await sleep(1000);
  const h0 = await hp2();
  const hidden = [];
  for (let i = 0; i < 16; i++) {
    await sleep(500);
    hidden.push(await hp2());
  }
  check(drops([h0, ...hidden]) >= 5, `the fight goes on in a hidden tab (frames ${pumps0}; ${h0} -> ${hidden})`);
  await h.closeSecond();
  await h.relog();
  await gm('PvpParam', 0, 0);
  await gm('teleport', 1, 6968, 3328);
  return { verdict: problems.length === 0 ? 'pass' : 'problems', problems };
}
