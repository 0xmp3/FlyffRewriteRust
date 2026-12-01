// The level caps of the v6 profile: a Vagrant stops at 15, a first job at 60, a second job at 120 (the job chart of
// flyff.com, Wayback capture of 2006-05-29: 1 -> 15 -> 60 -> 120). For each, `/level <job> <cap - 1>`, `/addexp` of
// twice the EXP of the cap level, then more at the cap: the level stays, and before v7 the capped character gains no
// EXP and no PXP (v5 `CMover::AddExperience`, src:_Common/MoverParam.cpp:1273-1300). Finally a Knight at 120 kills
// monsters: still nothing.
//
//   node tools/agent/harness.mjs scenario level-cap-v6 [--monster Mushpang] [--char VSixTest]
//
// It rebuilds the character, so it runs only on `--char` (default VSixTest). GM help: the level, `/addexp` (a fork
// command: `AddExperience(n)` without the rate), undying, `/aroundkill`.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadGamedata } from '../gamedata.mjs';

export default async function (h, { flags = {} }) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(400);
  };
  const monster = String(flags.monster ?? 'Mushpang');
  const wanted = String(flags.char ?? 'VSixTest');
  const self = () =>
    ev(() => {
      const s = window.__flyffDebug.agent.store('self');
      return { name: s.name, job: s.job, level: s.level, exp: s.exp, pct: s.expPercentX100, pxp: s.pxp };
    });
  const steps = [];
  const fail = (m) => {
    throw new Error(`${m}\n${JSON.stringify(steps)}`);
  };
  await h.login();
  if ((await self()).name !== wanted) {
    const chars = (await ev(() => window.__flyffDebug.session())).characters ?? [];
    await h.relog({ flags: { slot: String(chars.find((c) => c.name === wanted)?.slot ?? 0) } });
  }
  if ((await self()).name !== wanted) fail(`logged in as ${(await self()).name}, not ${wanted}: refusing to rebuild it`);

  const gd = loadGamedata();
  const rows = JSON.parse(readFileSync(join(gd.dir, 'exp.json'), 'utf8')).character;
  const kill = async (n) => {
    for (let i = 0; i < n; i++) {
      await h.goto({ pos: [monster], flags: { kind: 'monster', offset: 3 } }).catch(() => sleep(3000));
      await gm('aroundkill');
      await sleep(1500);
    }
  };
  const CASES = [
    { job: 'vagrant', cap: 15 },
    { job: 'mercenary', cap: 60 },
    { job: 'knight', cap: 120 },
  ];
  for (const c of CASES) {
    await gm('level', c.job, c.cap - 1);
    await sleep(2000);
    const need = Number(rows[c.cap].exp1);
    await gm('addexp', need * 2);
    await sleep(1500);
    const reached = await self();
    await gm('addexp', need * 2);
    await sleep(1500);
    const after = await self();
    const row = { job: c.job, cap: c.cap, need, reached, after };
    steps.push(row);
    h.log(c.job, row);
    if (reached.level !== c.cap) fail(`${c.job}: level ${reached.level}, the cap is ${c.cap}`);
    if (after.level !== c.cap) fail(`${c.job}: level ${after.level} after more EXP at the cap`);
    if (after.exp !== 0) fail(`${c.job}: EXP ${after.exp} at the cap`);
    if (after.pxp !== reached.pxp) fail(`${c.job}: PXP ${reached.pxp} -> ${after.pxp} at the cap`);
  }
  // the Knight at 120 kills monsters: no EXP, no PXP
  await gm('undying');
  const k0 = await self();
  await kill(3);
  const k1 = await self();
  steps.push({ kills: { before: k0, after: k1 } });
  h.log('kills at 120', { before: k0, after: k1 });
  await gm('undying');
  if (k1.level !== 120 || k1.exp !== 0 || k1.pxp !== k0.pxp) fail('a Knight at 120 gained from kills');
  return { pass: true, steps };
}
