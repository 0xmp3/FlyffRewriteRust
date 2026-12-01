// The level caps of the v6 profile: a Vagrant stops at 15, a first job at 60, a second job at 120 (the job chart of
// flyff.com, Wayback capture of 2006-05-29: 1 -> 15 -> 60 -> 120). For each, `/level <job> <cap - 1>`, `/addexp` of
// twice the EXP of the cap level, then more at the cap: the level stays, and before v7 the capped character gains no
// EXP and no PXP (v5 `CMover::AddExperience`, src:_Common/MoverParam.cpp:1273-1300). At 120 the PXP still fills
// (a developer decision; v5 stopped it too): Clean Hit 6 spends one PXP, `/addexp` refills it, EXP stays 0. Finally
// the Knight at 120 kills monsters: no EXP.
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
  // developer decision: at 120 the PXP still fills (skills keep levelling). Clean Hit at level 6 (1 PXP a hit) spends
  // one on a monster, then `/addexp` refills it while EXP stays 0
  const defines = JSON.parse(readFileSync(join(gd.dir, 'defines.json'), 'utf8'));
  const CLEANHIT = Number(defines.SI_VAG_ONE_CLEANHIT);
  const tree = () => ev(() => window.__flyffDebug.features.skillTree().skills);
  await gm('skilllevel', CLEANHIT, 6);
  await gm('undying');
  await h.goto({ pos: [monster], flags: { kind: 'monster', offset: 3 } });
  await sleep(1500);
  const p0 = await self();
  const e0 = (await tree()).find((x) => x.id === CLEANHIT);
  let p1 = p0;
  let e1 = e0;
  for (let i = 0; i < 6 && p1.pxp === p0.pxp; i++) {
    const list = (await h.near({ flags: { kind: 'monster', n: 40, range: 20 } })).filter(
      (e) => e.name === monster && (!e.hp || e.hp[0] > 0) && e.screen && e.screen.click[1] < 680,
    );
    for (const e of list.slice(0, 3)) {
      try {
        await h.pick({ pos: [String(e.id)] });
        break;
      } catch {
        // the next one
      }
    }
    await ev(() => window.__flyffDebug.features.skillUse(0));
    await sleep(2000);
    p1 = await self();
    e1 = (await tree()).find((x) => x.id === CLEANHIT);
  }
  await gm('undying');
  await gm('addexp', 1000);
  await sleep(1500);
  const p2 = await self();
  const pxpRow = { pxp: [p0.pxp, p1.pxp, p2.pxp], skillExp: [e0.exp, e1.exp], exp: p2.exp, level: p2.level };
  steps.push({ pxpAt120: pxpRow });
  h.log('PXP at 120', pxpRow);
  if (p1.pxp !== p0.pxp - 1 || e1.exp !== e0.exp + 2) fail('Clean Hit 6 did not spend 1 PXP for 2 skill EXP');
  if (p2.pxp !== p0.pxp) fail('the PXP did not refill at 120');
  if (p2.exp !== 0 || p2.level !== 120) fail('EXP or level moved at 120');
  // the Knight at 120 kills monsters: no EXP (its PXP is full again)
  await gm('undying');
  const k0 = await self();
  await kill(3);
  const k1 = await self();
  steps.push({ kills: { before: k0, after: k1 } });
  h.log('kills at 120', { before: k0, after: k1 });
  await gm('undying');
  if (k1.level !== 120 || k1.exp !== 0) fail('a Knight at 120 gained EXP from kills');
  return { pass: true, steps };
}
