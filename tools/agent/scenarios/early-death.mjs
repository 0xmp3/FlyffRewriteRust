// The death rules of the v6 profile (`gameplay.game_version` < 8/9; flyff_rules::early), through the real client: die
// (GM /kill on self), revive at the lodestar or with a Resurrection scroll from the revival window.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario early-death [--job Mercenary]
//
// Checks per level (the EXP loss only with --exp, which farms EXP from spawned monsters; unreliable so far): the lodestar revival takes the hard-coded share of the next level's EXP (0 up to 10, 2 % for
// 11-15, 3 % above: about 200 / 300 of expPercentX100) and restores HP to 80/60/50/40/30 %; the scroll costs no
// EXP and restores 80..30 % up to level 15, 10 % above; the penalty records the after-death state (deathExp).
// Result: { verdict, rows: [...], problems }.
const RESURRECTION = 10431; // II_SYS_SYS_SCR_RESURRECTION
const WOODEN_SWORD = 21;

export default async function (h, { flags = {} }) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...words) => {
    await h.gm({ pos: words.map(String) });
    await sleep(500);
  };
  const me = () =>
    ev(() => {
      const s = window.__flyffDebug.agent.store('self');
      return { level: s.level, exp: Number(s.exp), pct: s.expPercentX100, deathExp: Number(s.deathExp), deathLevel: s.deathLevel, hp: s.hp, maxHp: s.maxHp, dead: s.dead, name: s.name };
    });
  const bag = () => ev(() => window.__flyffDebug.features.inventory().bag);
  const problems = [];
  const job = flags.job ?? 'Mercenary';

  await h.login();
  const name = (await me()).name;

  /** Some EXP at the current level: EXP rate x1000, STR raised so a blow or two kills, then passive monsters of the
   * level spawned next to the character (`/cn`) and fought through the client (`pick --attack`) until at least `pct` x100. */
  const gainExp = async (pct, monster) => {
    await gm('rates', 'exp', 1000);
    await gm('stat', 'str', 400);
    for (let i = 0; i < 12 && (await me()).pct < pct; i++) {
      await gm('cn', monster, 1, 0);
      await sleep(800);
      const mon = (await h.near({ flags: { kind: 'monster', n: 10 } })).find((e) => e.hp?.[0] > 0 && e.dist < 6);
      if (!mon) continue;
      try {
        await h.pick({ pos: [mon.id], flags: { attack: true } });
      } catch {}
      for (let t = 0; t < 40; t++) {
        const still = (await h.near({ flags: { n: 50 } })).find((e) => e.id === mon.id && e.hp?.[0] > 0);
        if (!still) break;
        await sleep(250);
      }
      await gm('heal');
    }
  };
  const die = async () => {
    await gm('kill', name);
    for (let i = 0; i < 20 && !(await me()).dead; i++) await sleep(250);
    await sleep(800);
  };
  /** Revives and returns the first state with `dead == false` (before a regeneration tick adds HP). */
  const revive = async (how) => {
    await h.click({ pos: [how === 'scroll' ? 'WIDC_REVIVAL_STAND' : 'WIDC_REVIVAL_TO_LODESTAR'], flags: { wait: 0 } });
    let first = null;
    for (let i = 0; i < 200 && !first; i++) {
      const s = await me();
      if (!s.dead && s.hp > 0) first = s;
      else await sleep(20);
    }
    first ??= await me();
    // the first standing regeneration can land in the same tick as the revival (its timer ran out while dead): the
    // next HP step tells its size, so the revival HP is `hp` or `hp - step`
    let step = 0;
    for (let i = 0; i < 80 && !step; i++) {
      await sleep(50);
      const s = await me();
      if (s.hp > first.hp) step = s.hp - first.hp;
    }
    first.hpPcts = [first.hp, first.hp - step].map((v) => Math.round((v * 100) / first.maxHp));
    return first;
  };

  // a weapon for /aroundkill, near monsters
  await gm('InvenClear');
  await gm('createitem', 3207, 1); // filler for object id 0 (known client bug)
  await gm('createitem', WOODEN_SWORD, 1);
  await sleep(600);
  const sword = (await bag()).find((b) => b.itemId === WOODEN_SWORD);
  if (sword) await ev((s) => window.__flyffDebug.features.inventoryUse(s), sword.slot);
  await sleep(600);

  const rows = [];
  const expect = (level) => {
    const rate = level <= 1 ? 80 : level === 2 ? 60 : level <= 5 ? 50 : level <= 10 ? 40 : 30;
    const dec = level <= 10 ? 0 : level <= 15 ? 200 : 300;
    const scroll = level > 15 ? 10 : rate;
    return { rate, dec, scroll };
  };
  // monsters near each level (the level gap of 5+ turns a weak monster's EXP into 0 before the rate applies)
  const monsterAt = { 13: 'MI_LAWOLF1', 20: 'MI_BANG3' };
  for (const level of (flags.levels ?? '1,8,13,20').split(',').map(Number)) {
    await gm('lv', level < 15 ? 'Vagrant' : job, level);
    await sleep(1500);
    const want = expect(level);
    const monster = flags.monster ?? monsterAt[level] ?? 'MI_AIBATT1';
    await gm('heal');
    if (want.dec > 0 && flags.exp) await gainExp(800, monster);
    // the lodestar
    const b0 = await me();
    await die();
    const b1 = await revive('lodestar');
    const lostPct = b0.pct - b1.pct;
    const hpPct = b1.hpPcts.reduce((a, v) => (Math.abs(v - want.rate) < Math.abs(a - want.rate) ? v : a));
    const row = { level, before: b0.pct, after: b1.pct, lostPctX100: lostPct, hpPct, deathExp: b1.deathExp, want };
    // expPercentX100 is rounded: allow 2 points
    if (want.dec > 0 && b0.pct < want.dec) row.note = 'EXP loss not measured (no EXP to lose; --exp farms some)';
    else if (Math.abs(lostPct - want.dec) > 2) problems.push(`level ${level}: lodestar lost ${lostPct}/10000, want ${want.dec}`);
    if (Math.abs(hpPct - want.rate) > 1) problems.push(`level ${level}: lodestar HP ${hpPct} %, want ${want.rate}`);
    if (want.dec > 0 && b0.pct >= want.dec && b1.deathExp !== b0.exp) problems.push(`level ${level}: deathExp ${b1.deathExp}, want the EXP before (${b0.exp})`);
    // the scroll (after the 5 s invulnerability of the revival)
    await sleep(5500);
    await gm('createitem', RESURRECTION, 1);
    await gm('heal');
    const s0 = await me();
    await die();
    const s1 = await revive('scroll');
    row.scroll = { lost: s0.exp - s1.exp, hpPct: s1.hpPcts.reduce((a, v) => (Math.abs(v - want.scroll) < Math.abs(a - want.scroll) ? v : a)), dead: s1.dead };
    if (s1.dead) problems.push(`level ${level}: the scroll did not revive`);
    else {
      if (s0.exp !== s1.exp) problems.push(`level ${level}: the scroll cost ${s0.exp - s1.exp} EXP`);
      if (Math.abs(row.scroll.hpPct - want.scroll) > 1) problems.push(`level ${level}: scroll HP ${row.scroll.hpPct} %, want ${want.scroll}`);
    }
    rows.push(row);
    h.log(`level ${level}`, row);
  }
  await gm('rates', 'exp', 1);
  return { verdict: problems.length ? 'fail' : 'pass', rows, problems };
}
