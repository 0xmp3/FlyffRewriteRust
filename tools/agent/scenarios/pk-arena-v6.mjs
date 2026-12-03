// The client's PK gate in the Saint Morning arena, for Vagrants, and the party colour of a name (v6 profile, two players as in pk-karma-v6).
//   1. in the arena (RA_DANGER | RA_FIGHT) an innocent needs Ctrl, as in the fields around it (the server takes 50 karma there);
//   2. a Vagrant of level 15 is no target, not even with Ctrl; a mercenary of level 16 is one;
//   3. a party member's name: a picture before and with the party.
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';

const ARENA = [8490, 3470];

export default async function (h, { flags = {} }) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const partner = flags.partner ?? 'PkVictim';
  const auth = (a) => execFileSync(join(process.cwd(), 'target', 'debug', 'flyff.exe'), ['--home', join(process.cwd(), '.dev-v6'), 'account', 'set-auth', 'pkvictim', a]);
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(600);
  };
  const me = () => h.page.evaluate(() => { const s = window.__flyffDebug.agent.store('self'); return { name: s.name, dead: s.dead }; });
  const gate = () => h.page.evaluate((n) => {
    const id = window.__flyffDebug.entities('player').find((x) => x.name === n)?.objId;
    return id === undefined ? null : window.__flyffDebug.features.attackable(id).code;
  }, partner);
  const gates = async () => {
    const plain = await gate();
    // the key has to reach this page: the partner's page may have had the focus
    await h.page.bringToFront();
    await h.page.evaluate(() => { window.__ctrl = false; window.addEventListener('keydown', (e) => { window.__ctrl = e.ctrlKey; }, { capture: true, once: true }); });
    await h.page.keyboard.down('Control');
    await sleep(300);
    if (!(await h.page.evaluate(() => window.__ctrl))) throw new Error('the Ctrl key did not reach the page');
    const ctrl = await gate();
    await h.page.keyboard.up('Control');
    return `${plain} / ${ctrl}`;
  };
  const setup = async (dx, job, level) => {
    await gm('noundying');
    if ((await me()).dead) {
      await h.click({ pos: ['WIDC_REVIVAL_TO_LODESTAR'], flags: { wait: 2500 } });
      await h.settle(60_000).catch(() => {});
    }
    await gm('level', job, level);
    await gm('PvpParam', 0, 0);
    await gm('teleport', 1, ARENA[0] + dx, ARENA[1]);
    await h.settle();
  };
  await h.login();
  if ((await me()).name !== 'VSixTest') throw new Error('VSixTest only');
  await h.leaveparty();
  await setup(0, 'mercenary', 30);
  auth('admin');
  try {
    await h.closeSecond();
    await h.second({ file: 'pk-account.txt', name: partner });
    await h.as2(() => setup(3, 'mercenary', 16));
    await sleep(1500);
    const merc = await gates();
    check(merc === '0 / 2', `the arena, an innocent mercenary of level 16, without / with Ctrl: ${merc}`);
    await h.as2(() => gm('level', 'vagrant', 15));
    await sleep(1000);
    const vagrant = await gates();
    check(vagrant === '0 / 0', `a Vagrant of level 15, without / with Ctrl: ${vagrant}`);
    await h.as2(() => gm('level', 'mercenary', 30));
    await sleep(1500);
    await h.shot({ pos: ['pk-arena-alone'] });
    // the invitation by the player menu
    let c = null;
    for (let i = 0; i < 25 && !c; i++) {
      c = (await h.near({ flags: { n: 100 } })).find((e) => e.name === partner)?.screen?.click;
      if (c) break;
      await h.page.keyboard.down('ArrowLeft');
      await sleep(200);
      await h.page.keyboard.up('ArrowLeft');
    }
    if (!c) throw new Error('the partner is not on the screen');
    await h.page.mouse.click(c[0], c[1], { button: 'right' });
    await h.pageUntil(() => window.__flyffDebug.features.partyPoints().menu.some((x) => /invite/i.test(x.text)), null, 2000);
    const item = (await h.page.evaluate(() => window.__flyffDebug.features.partyPoints().menu)).find((x) => /invite/i.test(x.text));
    await h.page.mouse.click(item.x, item.y);
    await sleep(1500);
    await h.as2(() => h.click({ pos: ['WIDC_YES'], flags: { wait: 100 } }).catch(() => h.click({ pos: ['WIDC_OK'], flags: { wait: 100 } })));
    await sleep(1500);
    const n = await h.page.evaluate(() => window.__flyffDebug.features.party().members.length);
    check(n === 2, `a party of ${n}`);
    const party = await gates();
    check(party === '0 / 0', `a party member, without / with Ctrl: ${party}`);
    await h.shot({ pos: ['pk-arena-party'] });
    await h.leaveparty();
  } finally {
    auth('player');
  }
  await h.closeSecond();
  await h.relog();
  await gm('teleport', 1, 6968, 3328);
  return { verdict: problems.length === 0 ? 'pass' : 'problems', problems };
}
