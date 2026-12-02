// Skill EXP on the v6 profile (gameplay.game_version < 7, flyff_rules::skill_exp): skills that level up with use, paid
// with PXP, the pool that kill EXP fills first.
//
//   node tools/agent/harness.mjs scenario skill-exp-v6 [--monster Mushpang] [--char VSixTest]
//
// 1. `/level mercenary 20`: the job's skills are level 1, there are no skill points.
// 2. Kills fill PXP (up to the level's cap) before EXP.
// 3. Clean Hit (slot 0, level 1: +4 skill EXP, free) cast on a monster until it reaches level 2 (40 skill EXP: 10 uses);
//    the casts must land (the client's skill-hit counter).
// 4. Clean Hit at level 6 (`/skilllevel`): each use costs 1 PXP and gives 2 skill EXP.
// 5. A relog keeps the skill EXP and PXP.
// It runs only on the character `--char` (default VSixTest) and rebuilds it. GM help: the level, undying, the kills (`/aroundkill`), the level-6 skill. Run against the v6 profile.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadGamedata } from '../gamedata.mjs';

export default async function (h, { flags = {} }) {
  const gd = loadGamedata();
  const defines = JSON.parse(readFileSync(join(gd.dir, 'defines.json'), 'utf8'));
  const CLEANHIT = Number(defines.SI_VAG_ONE_CLEANHIT);
  const monster = String(flags.monster ?? 'Mushpang');
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(400);
  };
  const tree = () => ev(() => window.__flyffDebug.features.skillTree());
  const self = () =>
    ev(() => {
      const s = window.__flyffDebug.agent.store('self');
      return { level: s.level, job: s.job, pxp: s.pxp, exp: s.exp, sp: s.skillPoints };
    });
  const cleanHit = async () => (await tree()).skills.find((s) => s.id === CLEANHIT);
  const steps = [];
  const step = (what, data) => {
    steps.push({ what, ...data });
    h.log(what, data);
  };
  const fail = (msg) => {
    throw new Error(`${msg}\n${JSON.stringify(steps, null, 1)}`);
  };
  /** The nearest live monster of the kind drawn on screen, selected with the mouse (the next one when a click misses). */
  const target = async (tries = 0) => {
    const list = (await h.near({ flags: { kind: 'monster', n: 40, range: 20 } })).filter(
      (e) => e.name === monster && (!e.hp || e.hp[0] > 0) && e.screen && e.screen.click[1] < 680,
    );
    for (const e of list.slice(0, 4)) {
      try {
        await h.pick({ pos: [String(e.id)] });
        return e.id;
      } catch {
        // covered by another object or the UI: the next one
      }
    }
    if (tries > 3) fail(`no ${monster} could be selected`);
    await h.goto({ pos: [monster], flags: { kind: 'monster', offset: 3 } });
    await sleep(1500);
    return target(tries + 1);
  };
  /** Casts slot 0 on a monster until `done(ch)` or `max` casts; returns the Clean Hit slot after each cast. */
  const cast = async (max, done) => {
    const seen = [];
    for (let i = 0; i < max; i++) {
      const focus = await ev(() => window.__flyffDebug.input?.targeting?.()?.focus ?? null).catch(() => null);
      const alive = focus !== null && (await h.near({ flags: { kind: 'monster', n: 60 } })).some((e) => e.id === focus && (!e.hp || e.hp[0] > 0));
      if (!alive) await target();
      await ev(() => window.__flyffDebug.features.skillUse(0));
      await sleep(1800);
      const ch = await cleanHit();
      const s = await self();
      seen.push(`${ch.level}/${ch.exp}/pxp${s.pxp}`);
      if (done(ch, s)) break;
    }
    return seen;
  };

  // ---- 1: the job change ----------------------------------------------------------------------------------------------------
  // the scenario rebuilds the character: only ever the test character (`--char`, default VSixTest), never one a player uses
  const wanted = String(flags.char ?? 'VSixTest');
  const name = () => ev(() => window.__flyffDebug.agent.store('self').name).catch(() => null);
  await h.login();
  if ((await name()) !== wanted) {
    const chars = (await ev(() => window.__flyffDebug.session())).characters ?? [];
    await h.relog({ flags: { slot: String(chars.find((c) => c.name === wanted)?.slot ?? 0) } });
  }
  if ((await name()) !== wanted) fail(`logged in as ${await name()}, not ${wanted}: refusing to rebuild it`);
  await gm('level', 'mercenary', 20);
  await sleep(2000);
  await gm('undying');
  // `/aroundkill` and Clean Hit need a weapon (another scenario may have emptied the bag)
  const inv = () => ev(() => window.__flyffDebug.features.inventory());
  const armed = async () => (await inv()).equip.some((e) => e.part === 10);
  if (!(await armed())) {
    await gm('createitem', 3207, 1); // after /InvenClear the first item is invisible (known client bug)
    await gm('createitem', 21, 1); // Wooden Sword
    await sleep(1500);
    const sword = (await inv()).bag.find((i) => i.itemId === 21);
    if (!sword) fail('no Wooden Sword in the bag');
    await ev((slot) => window.__flyffDebug.features.inventoryUse(slot), sword.slot);
    await sleep(1500);
    if (!(await armed())) fail('could not equip the Wooden Sword');
  }
  const t1 = await tree();
  const s1 = await self();
  const learned = t1.skills.filter((s) => s.serverLevel > 0 || s.level > 0);
  const atZero = t1.skills.filter((s) => s.serverLevel === 0);
  step('job change', { job: s1.job, sp: s1.sp, skills: t1.skills.length, atZero: atZero.map((s) => s.name), levels: learned.map((s) => `${s.name} ${s.serverLevel}`) });
  if (atZero.length) fail('a skill of the job is at level 0');
  if (t1.skills.some((s) => s.serverLevel > 1)) fail('a skill is above level 1 after the job change');
  if (s1.sp !== 0) fail(`skill points ${s1.sp} after the job change`);

  // ---- 2: kills fill PXP -----------------------------------------------------------------------------------------------------
  await gm('skilllevel', CLEANHIT, 1);
  await h.goto({ pos: [monster], flags: { kind: 'monster', offset: 3 } });
  await sleep(1500);
  const p0 = (await self()).pxp;
  await gm('onekill'); // `/aroundkill` is one hit: without `/ok` a weak character leaves the monsters alive
  await gm('aroundkill');
  await gm('noonekill');
  await sleep(2500);
  const s2 = await self();
  // the level's cap (`expCharacter[level].nExp2`): a pool already full from an earlier run stays at it
  const cap = Number(JSON.parse(readFileSync(join(gd.dir, 'exp.json'), 'utf8')).character[s2.level]?.exp2 ?? 0);
  step('kills', { pxpBefore: p0, pxpAfter: s2.pxp, cap, exp: s2.exp });
  if (s2.pxp > cap) fail(`PXP ${s2.pxp} above the cap ${cap}`);
  if (!(s2.pxp > p0) && !(p0 >= cap && s2.pxp === cap)) fail('the kills did not fill PXP');

  // ---- 3: Clean Hit level 1 -> 2 ---------------------------------------------------------------------------------------------
  const lv1 = await cast(25, (ch) => ch.level >= 2);
  const ch3 = await cleanHit();
  step('Clean Hit 1 -> 2', { casts: lv1.length, seen: lv1, now: ch3 });
  if (ch3.level !== 2) fail('Clean Hit did not reach level 2');
  if (lv1.length < 10) fail(`Clean Hit levelled after ${lv1.length} casts (10 expected)`);
  // the casts must land, not only pay and gain (a skill without its motion never reaches its hit frame)
  const hits = await ev(() => window.__flyffDebug.combat.skills().stats.hits);
  step('skill hits', { hits });
  if (hits < 8) fail(`only ${hits} skill hits for ${lv1.length} casts`);

  // ---- 4: the PXP cost of level 6 --------------------------------------------------------------------------------------------
  await gm('skilllevel', CLEANHIT, 6);
  await gm('onekill'); // `/aroundkill` is one hit: without `/ok` a weak character leaves the monsters alive
  await gm('aroundkill');
  await gm('noonekill');
  await sleep(2500);
  const before = await self();
  const ch4a = await cleanHit();
  const lv6 = await cast(3, () => true);
  const after = await self();
  const ch4b = await cleanHit();
  step('Clean Hit 6', { pxp: [before.pxp, after.pxp], exp: [ch4a.exp, ch4b.exp], seen: lv6 });
  if (ch4b.exp !== ch4a.exp + 2) fail('level 6 did not gain 2 skill EXP');
  if (after.pxp !== before.pxp - 1) fail('level 6 did not cost 1 PXP');

  // ---- 5: relog --------------------------------------------------------------------------------------------------------------
  await sleep(3000);
  await h.relog();
  await sleep(2000);
  const ch5 = await cleanHit();
  const s5 = await self();
  step('relog', { cleanHit: ch5, pxp: s5.pxp });
  if (ch5.level !== 6 || ch5.exp !== ch4b.exp) fail('the skill EXP did not survive the relog');
  if (s5.pxp !== after.pxp) fail('PXP did not survive the relog');

  await gm('undying');
  return { pass: true, steps };
}
