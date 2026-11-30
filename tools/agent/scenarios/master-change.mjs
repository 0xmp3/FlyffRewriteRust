// The legend job changes at MaDa_RedRobeGirl, both at level 120 and 99.99% EXP, with gems that are regular monster drops:
//
// - master (quest 5022 "Journey to becoming a Master"): a pro job hands in 10 Rincruets (Muffrins) and 5 Popshifts
//   (Popcranks); the NPC script (mada_redrobegirl #questEndComplete) makes it the master of its job at level 60,
//   resets its stats (InitStat) and takes 120 GP.
// - hero (--hero, quest 5023 "New Hero"): a master hands in 5 Dragon Hearts and 10 Dragon Teeth (Meteonyker) and 10
//   Mysterious Eyeballs (Cyclops X, both in world 203); the script makes it the hero of its job at level 121 and adds
//   15 GP (no stat reset). The quest dialogue asks for 10 Dragon Hearts, the quest data for 5: the data counts.
//
//   node tools/agent/harness.mjs scenario master-change [--hero] [--job Knight] [--drop 10] [--rounds N] [--gm-items]
//
// The gems are farmed here before quest-run hands them in. --gm-items skips the farming (/ci). The 99.99% EXP is
// reached by kills with a raised EXP rate (reported as GM help).
// Result: { verdict, before, after, checks, gmHelp, quest }.
import { loadGamedata } from '../gamedata.mjs';

const MODES = {
  master: {
    quest: 5022,
    legend: [], // /level <job> 120: a pro job
    gems: [
      { item: 20502, num: 10, movers: [634, 635, 636, 637, 838] }, // Rincruet: Muffrins
      { item: 20503, num: 5, movers: [520, 521, 522, 523, 839] }, // Popshift: Popcranks
    ],
    // pro 6-13 -> master 16-23
    job: (j) => j + 10,
  },
  hero: {
    quest: 5023,
    legend: ['1'], // /level <job> 120 1: the master of the job
    gems: [
      { item: 3011, num: 5, movers: [715, 753] }, // Dragon Heart: Meteonyker, Red Meteonyker
      { item: 3012, num: 10, movers: [715, 753] }, // Dragon Tooth
      { item: 3013, num: 10, movers: [874] }, // Mysterious eyeball: Cyclops X
    ],
    // master 16-23 -> hero 24-31
    job: (j) => j + 8,
  },
};

export default async function (h, { flags = {} }) {
  const { default: questRun } = await import(`./quest-run.mjs?t=${Date.now()}`);
  const gd = loadGamedata();
  const mode = flags.hero ? 'hero' : 'master';
  const M = MODES[mode];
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
  const worldNow = () => ev(() => window.__flyffDebug.agent.store('self').worldId || 1);
  const invCount = (item) =>
    ev(
      (it) =>
        window.__flyffDebug.agent
          .store('inventory')
          .container.items.filter((s) => s?.itemId === it)
          .reduce((n, s) => n + s.num, 0),
      item,
    );
  const gemCounts = async () => Object.fromEntries(await Promise.all(M.gems.map(async (g) => [g.item, await invCount(g.item)])));
  const gmHelp = [];
  const jobName = flags.job ?? 'Knight';

  // ---- setup: the job at 120, nothing else --------------------------------------------------------------------------
  await h.login();
  await gm('level', jobName, 120, ...M.legend);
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
  const setup = await self();
  h.log('setup', { mode, ...setup });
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
      while ((await invCount(item)) < need && rounds < maxRounds) {
        rounds++;
        if (rounds % 5 === 0) await h.goto({ pos: [String(mover)], flags: { kind: 'monster', offset: 3 } }).catch(() => {});
        await gm('aroundkill');
        await sleep(1500);
        // only the quest's gems are picked up, every one still short (a Meteonyker drops two of them), the penya and
        // other drops stay: teleport next to each gem on the ground (most land off screen) and click it like a player
        const short = new Set();
        for (const q of M.gems) if ((await invCount(q.item)) < q.num) short.add(q.item);
        const gems = (await h.near({ flags: { kind: 'item', range: 40, n: 80 } })).filter((e) => short.has(e.prop));
        let picked = 0;
        const misses = [];
        const world = await worldNow();
        for (const g of gems) {
          const want = M.gems.find((q) => q.item === g.prop);
          if ((await invCount(g.prop)) >= want.num) continue;
          const [x, y, z] = g.pos;
          await gm('teleport', world, Math.round(x), Math.round(y), Math.round(z) - 2);
          await sleep(1200);
          const r = await h.loot({ flags: { range: 6, max: 4 } });
          const got = r.taken.filter((t) => t.prop === g.prop).length;
          picked += got;
          if (!got) {
            const at = await ev(() => window.__flyffDebug.agent.store('self').pos.map(Math.round));
            misses.push({ gem: g.pos.map(Math.round), at, left: r.left.map((l) => l.why), taken: r.taken.map((t) => t.prop) });
          }
        }
        if (misses.length) h.log('missed gems', misses.slice(0, 3));
        h.log(`farm ${gd.items[item]?.name} at ${gd.movers[mover]?.name} round ${rounds}`, {
          have: await gemCounts(),
          onGround: gems.length,
          picked,
        });
      }
      log.push({ mover: gd.movers[mover]?.name, rounds, have: await invCount(item) });
    }
    return { have: await invCount(item), log };
  };
  let farmed = null;
  let maxRounds = 15;
  if (flags['gm-items']) {
    for (const g of M.gems) await gm('createitem', g.item, g.num);
    gmHelp.push('gems via /ci (--gm-items)');
  } else {
    // real kills and real drops, at a raised drop rate (x10 unless --drop N; --drop 1 farms at the normal rate)
    const drop = Number(flags.drop ?? 10);
    // rounds per monster: the hero's monsters are few and respawn slowly
    maxRounds = Number(flags.rounds ?? (mode === 'hero' ? 60 : 15));
    if (drop !== 1) {
      await gm('rates', 'drop', drop);
      gmHelp.push(`drop rate x${drop} while farming the gems`);
    }
    farmed = {};
    try {
      for (const g of M.gems) farmed[gd.items[g.item]?.name ?? g.item] = await farm(g.item, g.num, g.movers);
    } finally {
      if (drop !== 1) await gm('rates', 'drop', 'default');
    }
    h.log('farmed', farmed);
    for (const g of M.gems) {
      const n = g.num - (await invCount(g.item));
      if (n > 0) {
        await gm('createitem', g.item, n);
        gmHelp.push(`${gd.items[g.item]?.name} x${n} via /ci (did not drop in time)`);
      }
    }
  }

  // ---- 99.99% EXP: kills at a raised EXP rate (at 120 the overflow is clamped to one point below 121) -------------
  if ((await self()).expPercentX100 < 9999) {
    // 1000 is the highest EXP rate /rates accepts (overrides.rs); a refused value changes nothing
    await gm('rates', 'exp', 1000);
    gmHelp.push('EXP rate x1000 to reach 99.99% at 120 (no set-EXP command)');
    for (let i = 0; i < 20 && (await self()).expPercentX100 < 9999; i++) {
      await h.goto({ pos: [String(M.gems[0].movers[0])], flags: { kind: 'monster', offset: 3 } }).catch(() => {});
      await gm('aroundkill');
      await sleep(1500);
      h.log(`exp round ${i + 1}`, { expPercentX100: (await self()).expPercentX100 });
    }
    await gm('rates', 'exp', 'default');
  }
  const before = { ...(await self()), gems: await gemCounts() };
  h.log('before hand-in', before);
  if (before.expPercentX100 !== 9999) throw new Error(`EXP is ${before.expPercentX100 / 100}%, not 99.99%`);

  // ---- the quest through the real dialogs ----------------------------------------------------------------------------
  const quest = await questRun(h, { pos: [String(M.quest)], flags: { keep: true } });
  gmHelp.push(...quest.gmHelp.map((g) => `${M.quest}: ${g}`));
  await sleep(2000);
  const after = { ...(await self()), gems: await gemCounts() };

  const gemsTaken = M.gems.every((g) => after.gems[g.item] === before.gems[g.item] - g.num);
  const checks = {
    job: { want: M.job(before.job), got: after.job, ok: after.job === M.job(before.job) },
    gems: { before: before.gems, after: after.gems, ok: gemsTaken },
    ...(mode === 'master'
      ? {
          level: { want: 60, got: after.level, ok: after.level === 60 },
          statsReset: { got: after.base, ok: ['str', 'sta', 'dex', 'int'].every((k) => after.base?.[k] === 15) },
          // InitStat at 120 gives (120 - 1) * 2 = 238, SetLevel(60) keeps it, AddGPPoint(-120) leaves 118 (what the
          // client shows without a relog: the AddGPPoint packet must arrive after the queued InitStat op)
          statPoints: { want: 118, got: after.statPoints, ok: after.statPoints === 118 },
          skillPoints: {
            before: before.skillPoints,
            after: after.skillPoints,
            note: 'quest gives 400, capped at the job cap (Knight/Blade 870, CMover::AddSkillPoint)',
          },
        }
      : {
          level: { want: 121, got: after.level, ok: after.level === 121 },
          // no InitStat for the hero: the stats stay, AddGPPoint(15) adds to what was there
          statsKept: { before: before.base, after: after.base, ok: JSON.stringify(before.base) === JSON.stringify(after.base) },
          statPoints: { want: before.statPoints + 15, got: after.statPoints, ok: after.statPoints === before.statPoints + 15 },
          skillPoints: { before: before.skillPoints, after: after.skillPoints, note: 'the hero quest gives none' },
          expPercentX100: { want: 0, got: after.expPercentX100, ok: after.expPercentX100 === 0 },
        }),
  };
  await gm('noonekill');
  const ok = Object.values(checks).every((c) => c.ok !== false);
  return {
    verdict: ok ? (gmHelp.length ? 'pass-with-gm' : 'pass') : 'fail',
    mode,
    jobNow: gd.jobs.info[after.job]?.name,
    before,
    after,
    checks,
    farmed,
    gmHelp,
    quest: { verdict: quest.verdict, rewards: quest.rewards },
  };
}
