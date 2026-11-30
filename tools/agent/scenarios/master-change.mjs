// The master job change (quest 5022 "Journey to becoming a Master", MaDa_RedRobeGirl): a pro job at level 120 hands in
// 10 Rincruets (Muffrins) and 5 Popshifts (Popcranks) at 99.99% EXP; the NPC script (mada_redrobegirl #questEndComplete)
// then makes the character the master of its job at level 60, resets its stats and takes 120 GP.
//
//   node tools/agent/harness.mjs scenario master-change [--job Knight] [--drop 10] [--gm-items]
//
// The gems are regular monster drops (not quest drops), so they are farmed here before quest-run hands them in.
// --gm-items skips the farming (/ci). The 99.99% EXP is reached by kills with a raised EXP rate (reported as GM help).
// Result: { verdict, before, after, checks, gmHelp, quest }.
import { loadGamedata } from '../gamedata.mjs';

const RINCRUET = 20502;
const POPSHIFT = 20503;
const MUFFRINS = [634, 635, 636, 637, 838];
const POPCRANKS = [520, 521, 522, 523, 839];

export default async function (h, { flags = {} }) {
  const { default: questRun } = await import(`./quest-run.mjs?t=${Date.now()}`);
  const gd = loadGamedata();
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...words) => {
    const r = await h.gm({ pos: words.map(String) });
    await sleep(350);
    return r.replies;
  };
  const self = () =>
    ev(() => {
      const s = window.__flyffDebug.agent.store('self');
      return {
        job: s.job,
        level: s.level,
        expPercentX100: s.expPercentX100,
        base: s.base,
        statPoints: s.statPoints,
        skillPoints: s.skillPoints,
      };
    });
  const invCount = (item) =>
    ev(
      (it) =>
        window.__flyffDebug.agent
          .store('inventory')
          .container.items.filter((s) => s?.itemId === it)
          .reduce((n, s) => n + s.num, 0),
      item,
    );
  const gmHelp = [];
  const jobName = flags.job ?? 'Knight';

  // ---- setup: a pro job at 120, nothing else --------------------------------------------------------------------
  await h.login();
  await gm('level', jobName, 120);
  await sleep(1500);
  await gm('RemoveAllQuest');
  await gm('InvenClear');
  await sleep(1000);
  const inv = () => ev(() => window.__flyffDebug.features.inventory());
  for (let i = 0; i < 8 && !(await inv()).equip.some((e) => e.itemId === 21); i++) {
    if (!(await inv()).bag.some((b) => b.itemId === 21)) await gm('createitem', 21, 1);
    await sleep(800);
    const sword = (await inv()).bag.find((b) => b.itemId === 21)?.slot;
    if (sword !== undefined) await ev((s) => window.__flyffDebug.features.inventoryUse(s), sword);
    await sleep(1000 + i * 500);
  }
  await gm('undying');
  await gm('onekill');
  const worldId = await ev(() => window.__flyffDebug.agent.store('self').worldId || 1);
  const setup = await self();
  h.log('setup', setup);
  if (setup.level !== 120) throw new Error(`setup: level ${setup.level}`);

  // ---- the gems: kill the real monsters and pick the drops up -------------------------------------------------------
  const farm = async (item, need, movers) => {
    const log = [];
    for (const mover of movers) {
      if ((await invCount(item)) >= need) break;
      let rounds = 0;
      try {
        await h.goto({ pos: [String(mover)], flags: { kind: 'monster', offset: 3 } });
      } catch (e) {
        log.push({ mover: gd.movers[mover]?.name, error: String(e.message ?? e).slice(0, 100) });
        continue;
      }
      while ((await invCount(item)) < need && rounds < 15) {
        rounds++;
        if (rounds % 5 === 0) await h.goto({ pos: [String(mover)], flags: { kind: 'monster', offset: 3 } }).catch(() => {});
        await gm('aroundkill');
        await sleep(1500);
        // only the gem is picked up (the penya and other drops stay): walk-free, teleport next to each gem on the
        // ground (most land off screen) and click it like a player
        const gems = (await h.near({ flags: { kind: 'item', range: 40, n: 80 } })).filter((e) => e.prop === item);
        let picked = 0;
        const misses = [];
        for (const g of gems) {
          if ((await invCount(item)) >= need) break;
          const [x, y, z] = g.pos;
          await gm('teleport', worldId, Math.round(x), Math.round(y), Math.round(z) - 2);
          await sleep(1200);
          const r = await h.loot({ flags: { range: 6, max: 4 } });
          const got = r.taken.filter((t) => t.prop === item).length;
          picked += got;
          if (!got) {
            const at = await ev(() => window.__flyffDebug.agent.store('self').pos.map(Math.round));
            misses.push({ gem: g.pos.map(Math.round), at, left: r.left.map((l) => l.why), taken: r.taken.map((t) => t.prop) });
          }
        }
        if (misses.length) h.log('missed gems', misses.slice(0, 3));
        h.log(`farm ${gd.items[item]?.name} at ${gd.movers[mover]?.name} round ${rounds}`, {
          have: await invCount(item),
          need,
          onGround: gems.length,
          picked,
        });
      }
      log.push({ mover: gd.movers[mover]?.name, rounds, have: await invCount(item) });
    }
    return { have: await invCount(item), log };
  };
  let farmed = null;
  if (flags['gm-items']) {
    await gm('createitem', RINCRUET, 10);
    await gm('createitem', POPSHIFT, 5);
    gmHelp.push('gems via /ci (--gm-items)');
  } else {
    // real kills and real drops, at a raised drop rate (x10 unless --drop N; --drop 1 farms at the normal rate)
    const drop = Number(flags.drop ?? 10);
    if (drop !== 1) {
      await gm('rates', 'drop', drop);
      gmHelp.push(`drop rate x${drop} while farming the gems`);
    }
    try {
      farmed = { rincruet: await farm(RINCRUET, 10, MUFFRINS), popshift: await farm(POPSHIFT, 5, POPCRANKS) };
    } finally {
      if (drop !== 1) await gm('rates', 'drop', 'default');
    }
    h.log('farmed', farmed);
    for (const [item, need] of [[RINCRUET, 10], [POPSHIFT, 5]]) {
      const n = need - (await invCount(item));
      if (n > 0) {
        await gm('createitem', item, n);
        gmHelp.push(`${gd.items[item]?.name} x${n} via /ci (did not drop in time)`);
      }
    }
  }

  // ---- 99.99% EXP: kills at a raised EXP rate (at 120 the overflow is clamped to one point below 121) -------------
  if ((await self()).expPercentX100 < 9999) {
    // 1000 is the highest EXP rate /rates accepts (overrides.rs); a refused value changes nothing
    await gm('rates', 'exp', 1000);
    gmHelp.push('EXP rate x1000 to reach 99.99% at 120 (no set-EXP command)');
    for (let i = 0; i < 20 && (await self()).expPercentX100 < 9999; i++) {
      await h.goto({ pos: [String(MUFFRINS[0])], flags: { kind: 'monster', offset: 3 } }).catch(() => {});
      await gm('aroundkill');
      await sleep(1500);
      h.log(`exp round ${i + 1}`, { expPercentX100: (await self()).expPercentX100 });
    }
    await gm('rates', 'exp', 'default');
  }
  // the kills above may have dropped more gems: keep exactly what the quest takes, to see the removal
  const before = { ...(await self()), rincruet: await invCount(RINCRUET), popshift: await invCount(POPSHIFT) };
  h.log('before hand-in', before);
  if (before.expPercentX100 !== 9999) throw new Error(`EXP is ${before.expPercentX100 / 100}%, not 99.99%`);

  // ---- the quest through the real dialogs ----------------------------------------------------------------------------
  const quest = await questRun(h, { pos: ['5022'], flags: { keep: true } });
  gmHelp.push(...quest.gmHelp.map((g) => `5022: ${g}`));
  await sleep(2000);
  const after = { ...(await self()), rincruet: await invCount(RINCRUET), popshift: await invCount(POPSHIFT) };

  const masterOf = { 6: 16, 7: 17, 8: 18, 9: 19, 10: 20, 11: 21, 12: 22, 13: 23 };
  const checks = {
    job: { want: masterOf[before.job], got: after.job, ok: after.job === masterOf[before.job] },
    level: { want: 60, got: after.level, ok: after.level === 60 },
    statsReset: { got: after.base, ok: ['str', 'sta', 'dex', 'int'].every((k) => after.base?.[k] === 15) },
    gems: { got: [after.rincruet, after.popshift], want: [before.rincruet - 10, before.popshift - 5], ok: after.rincruet === before.rincruet - 10 && after.popshift === before.popshift - 5 },
    // InitStat at 120 gives (120 - 1) * 2 = 238, SetLevel(60) keeps it, AddGPPoint(-120) leaves 118 (what the client
    // shows without a relog: the AddGPPoint packet must arrive after the queued InitStat op)
    statPoints: { want: 118, got: after.statPoints, ok: after.statPoints === 118 },
    skillPoints: {
      before: before.skillPoints,
      after: after.skillPoints,
      note: 'quest gives 400, capped at the job cap (Knight/Blade 870, CMover::AddSkillPoint)',
    },
  };
  await gm('noonekill');
  const ok = Object.values(checks).every((c) => c.ok !== false);
  return {
    verdict: ok ? (gmHelp.length ? 'pass-with-gm' : 'pass') : 'fail',
    jobNow: gd.jobs.info[after.job]?.name,
    before,
    after,
    checks,
    farmed,
    gmHelp,
    quest: { verdict: quest.verdict, rewards: quest.rewards },
  };
}
