// The EXP box of a death before v9 (`world/ctrl/exp_box.rs`), through the real client, on the v6 profile:
//   1. a death without EXP leaves no box; a death with EXP leaves one where the character died, after the lodestar revival;
//   2. the box shows its owner and the time left; a click walks there and opens it, moving gives the opening up;
//   3. 10 s of standing pay 30 % of the loss, the box goes;
//   4. a second player (`pk-account.txt`) sees the owner's name and cannot open it;
//   5. logging out dead leaves a box as well.
// It runs only on VSixTest (it rebuilds its level).
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';

// flat ground west of Flaris, another place per run: the boxes of earlier runs stay 30 minutes and block the way
const T = Math.trunc(Date.now() / 60_000) % 35;
const PLACE = [6835 + (T % 7) * 8, 3305 + Math.trunc(T / 7) * 8];

export default async function (h, { flags = {} }) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(600);
  };
  const me = () => ev(() => { const s = window.__flyffDebug.agent.store('self'); return { name: s.name, level: s.level, exp: Number(s.exp), pxp: s.pxp, dead: s.dead }; });
  const boxes = async () => (await h.near({ flags: { n: 200 } })).filter((e) => e.kind === 'ctrl' && e.prop === 46);
  const frame = () => ev(() => document.querySelector('[data-testid="target-frame"]')?.textContent ?? '');
  const die = async (name) => {
    await gm('noundying');
    for (let i = 0; i < 12 && !(await me()).dead; i++) await gm('kill', name);
    await sleep(800);
    if (!(await me()).dead) throw new Error('the character did not die');
  };
  const revive = async () => {
    await h.click({ pos: ['WIDC_REVIVAL_TO_LODESTAR'], flags: { wait: 2500 } });
    await h.settle(60_000).catch(() => {});
  };
  const back = async () => {
    await gm('teleport', 1, PLACE[0] + 4, PLACE[1] + 4);
    await h.settle();
    await sleep(1000);
  };
  const gauge = () => ev(() => window.__flyffDebug.features.expBox?.() ?? null);
  // one click walks to the box and opens it (a second one would move the character and give the opening up)
  let seenFrame = '';
  const open = async (id) => {
    let clicks = 0;
    for (let i = 0; i < 60; i++) {
      const b = (await boxes()).find((e) => e.id === id);
      const [x, y] = b?.screen?.click ?? [0, 0];
      if (b?.screen && x > 220 && x < 1030 && y > 160 && y < 620) {
        await h.page.mouse.move(x, y);
        await sleep(200);
        await h.page.mouse.down();
        await sleep(60);
        await h.page.mouse.up();
        for (let k = 0; k < 30; k++) {
          await sleep(120);
          seenFrame = (await frame()) || seenFrame;
          if ((await gauge()) !== null) return true;
        }
        if (++clicks >= 4) return false;
      } else {
        await h.page.keyboard.down('ArrowLeft');
        await sleep(200);
        await h.page.keyboard.up('ArrowLeft');
      }
    }
    return false;
  };

  const auth = (a) =>
    execFileSync(join(process.cwd(), 'target', 'debug', 'flyff.exe'), ['--home', join(process.cwd(), '.dev-v6'), 'account', 'set-auth', 'pkvictim', a]);

  await h.login();
  const name = (await me()).name;
  if (name !== 'VSixTest') throw new Error('VSixTest only');
  if ((await me()).dead) await revive();
  await gm('level', 'mercenary', 30);
  await gm('p_Param', 0, 0);
  log('place', PLACE);
  await gm('teleport', 1, ...PLACE);
  await h.settle();
  const first = new Set((await boxes()).map((b) => b.id));

  // ---- 1
  await die(name);
  await revive();
  await back();
  check((await boxes()).every((b) => first.has(b.id)), 'no EXP, no box');
  await gm('teleport', 1, ...PLACE);
  await gm('addexp', 200000);
  const before = await me();
  await die(name);
  check((await me()).exp === before.exp, 'the death itself costs nothing');
  await revive();
  const after = await me();
  const lost = before.exp - after.exp;
  check(lost > 0, `the revival cost ${lost} EXP`);
  await back();
  const mine = (await boxes()).filter((b) => !first.has(b.id));
  check(mine.length === 1, `one box (${mine.length})`);
  const box = mine[0];
  if (!box) return { verdict: 'problems', problems };
  check(box.dist < 12, `it lies where the character died (${box.dist} m from the place)`);
  await h.shot({ pos: ['exp-box'] });

  // ---- 4 (while the box is closed)
  if (!flags.alone) {
    auth('admin');
    await h.closeSecond();
    await h.second({ file: 'pk-account.txt', name: flags.partner ?? 'PkVictim' });
    await h.as2(async () => {
      await gm('teleport', 1, PLACE[0] + 3, PLACE[1] + 3);
      await h.settle();
      await sleep(1500);
      seenFrame = '';
      check(!(await open(box.id)), 'another player cannot open it');
      check(seenFrame.includes(`${name} exp box`), `another player reads the owner ("${seenFrame}")`);
      await gm('teleport', 1, PLACE[0] + 60, PLACE[1]);
    });
    auth('player');
  }

  // ---- 2
  seenFrame = '';
  const opening = await open(box.id);
  check(seenFrame.includes(`${name} exp box`), `the frame names the owner ("${seenFrame}")`);
  check(opening, 'the opening runs');
  await h.shot({ pos: ['exp-box-opening'] });
  await h.page.keyboard.down('KeyW');
  await sleep(400);
  await h.page.keyboard.up('KeyW');
  await sleep(600);
  check((await gauge()) === null, 'moving gives it up');
  await sleep(10_500);
  check((await me()).exp === after.exp, 'nothing paid after giving up');

  // ---- 3
  await back();
  check(await open(box.id), 'it opens again');
  await sleep(11_500);
  const paid = await me();
  // before v7 the PXP pool takes its share first (a death above level 10 empties it)
  const got = paid.exp - after.exp + (paid.pxp - after.pxp);
  const want = Math.trunc(lost * 0.3);
  check(Math.abs(got - want) <= 1, `30 % came back (${got} of ${lost}, expected ${want})`);
  await sleep(2500);
  check(!(await boxes()).some((b) => b.id === box.id), 'the box is gone');

  // ---- 5
  await gm('teleport', 1, ...PLACE);
  const known = new Set((await boxes()).map((b) => b.id));
  await die(name);
  await h.relog();
  await back();
  check((await boxes()).some((b) => !known.has(b.id)), 'a dead logout leaves a box');
  await h.closeSecond?.();
  return { verdict: problems.length ? 'problems' : 'pass', problems };
}
