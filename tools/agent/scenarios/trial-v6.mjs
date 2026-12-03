// The karma trial of the v6 profile (pre-v8 `RECOVERCHAO_MODE`; server combat/pvp/trial.rs, client features/pvp/trial):
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     FLYFF_GAMEDATA=$PWD/.dev-v6/agent/gamedata node tools/agent/harness.mjs scenario trial-v6
//
// The server needs `FLYFF__GAMEPLAY__KARMA_TRIAL=true` (the profile has the trial off).
// With VSixTest (VSixTest only; it changes karma and stats):
//   1. karma -2050 (ColdHearted: 1 stat, 7 %, 8 h, +2000), killed by a Criminal Luia on Kebaras, revived at the lodestar: the
//      client offers the trial;
//   2. Yes: RECOVERCHAO_MODE on, one SM_x_DOWN timer of 8 h (28 800 s of play), that stat cut by 7 % in the own numbers;
//   3. a relog keeps the mode, the timer and the starting karma;
//   4. a second death and revival during the trial: no new offer;
//   5. the timer ends (GM /RemoveBuff ends every SM timer through its expiry): the mode goes, karma -2050 + 2000 = -50
//      (semi-chaotic, recovering), the stat comes back;
//   6. a semi-chaotic (-50) revival: no offer.
// Result: { verdict, checks, problems }.

const EIGHT_HOURS = 8 * 3600;
const RECOVERCHAO = 0x800;
const DOWN = { 11: 'str', 12: 'sta', 13: 'dex', 14: 'int' };

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const checks = {};
  const check = (ok, what) => {
    checks[what] = !!ok;
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
    return ok;
  };
  const gm = async (...words) => {
    await h.gm({ pos: words.map(String) });
    await sleep(600);
  };
  const me = () =>
    h.page.evaluate(() => {
      const d = window.__flyffDebug;
      const s = d.agent.store('self');
      const der = s.derived ?? {};
      return {
        name: s.name,
        dead: s.dead,
        karma: s.pk.karma,
        mode: s.modeFlags,
        sm: s.smTimers.filter((t) => t.kind >= 11 && t.kind <= 14),
        stats: { str: der.str, sta: der.sta, dex: der.dex, int: der.int },
        base: { ...s.base },
        trial: d.features?.trial?.() ?? null,
      };
    });
  const waitFor = async (pred, ms = 15_000) => {
    const until = Date.now() + ms;
    let v = await me();
    while (Date.now() < until && !pred(v)) {
      await sleep(300);
      v = await me();
    }
    return v;
  };
  // a death by the level 92 Criminal Luia near the Flaris warp on Kebaras (GM `/kill` lands only part of a player's HP)
  const die = async () => {
    let s = await me();
    for (let i = 0; i < 4 && !s.dead; i++) {
      await h.goto({ pos: ['Criminal Luia'], flags: { kind: 'monster', offset: 2 } }).catch((e) => log('goto', String(e.message ?? e)));
      s = await waitFor((x) => x.dead, 20_000);
    }
    return s;
  };
  const revive = async () => {
    await h.click({ pos: ['WIDC_REVIVAL_TO_LODESTAR'], flags: { wait: 1500 } });
    await waitFor((s) => !s.dead, 15_000);
    await sleep(1500);
    await h.settle(60_000).catch(() => {});
    await sleep(1000);
  };
  const confirmOpen = async () => (await h.ui()).some((w) => w.controls?.some((c) => c.name === 'WIDC_BUTTON_OK'));

  // ---- setup -------------------------------------------------------------------------------------------------------
  await h.login();
  const start = await me();
  if (start.name !== 'VSixTest') throw new Error(`refusing to run on ${start.name}: VSixTest only`);
  if (start.dead) await revive();
  await gm('noundying');
  await gm('RemoveBuff');
  await gm('p_Param', 0, -2050);
  await gm('teleport', 1, 6968, 3328);
  await h.settle().catch(() => {});
  await sleep(1500);
  const before = await me();
  check(before.karma === -2050 && (before.mode & RECOVERCHAO) === 0, `ColdHearted, no trial (${before.karma}, mode ${before.mode})`);

  // ---- 1. the offer --------------------------------------------------------------------------------------------------
  check((await die()).dead, 'killed by a Criminal Luia');
  await revive();
  const offered = await me();
  check(offered.trial?.offers === 1 && (await confirmOpen()), `the trial is offered after the revival (${JSON.stringify(offered.trial)})`);

  // ---- 2. accept ------------------------------------------------------------------------------------------------------
  await h.click({ pos: ['WIDC_BUTTON_OK'], flags: { wait: 1500 } });
  const inTrial = await waitFor((s) => (s.mode & RECOVERCHAO) !== 0 && s.sm.length > 0);
  check((inTrial.mode & RECOVERCHAO) !== 0, 'RECOVERCHAO_MODE is on');
  check(inTrial.sm.length === 1 && inTrial.sm[0].endUnix === EIGHT_HOURS, `one stat timer of 8 h (${JSON.stringify(inTrial.sm)})`);
  const stat = DOWN[inTrial.sm[0]?.kind];
  const cut = await waitFor((s) => stat && s.stats[stat] !== before.stats[stat], 5_000);
  const expected = before.stats[stat] - Math.trunc(before.stats[stat] * 0.07);
  check(stat && cut.stats[stat] === expected, `${stat} cut by 7 %: ${before.stats[stat]} -> ${cut.stats[stat]} (expected ${expected})`);
  const others = Object.keys(DOWN).map((k) => DOWN[k]).filter((x) => x !== stat);
  check(others.every((x) => cut.stats[x] === before.stats[x]), 'the other stats are untouched');

  // ---- 3. relog --------------------------------------------------------------------------------------------------------
  await h.relog();
  await sleep(2500);
  const relogged = await waitFor((s) => s.sm.length > 0);
  check((relogged.mode & RECOVERCHAO) !== 0 && relogged.sm.length === 1, `the trial survives a relog (${JSON.stringify(relogged.sm)})`);
  check(relogged.stats[stat] === expected, `the cut survives a relog (${relogged.stats[stat]})`);

  // ---- 4. no second offer --------------------------------------------------------------------------------------------
  await die();
  await revive();
  const again = await me();
  check(again.trial?.offers === 0 && !(await confirmOpen()), `no offer during the trial (${JSON.stringify(again.trial)})`);

  // ---- 5. the end -------------------------------------------------------------------------------------------------------
  await gm('RemoveBuff');
  const ended = await waitFor((s) => (s.mode & RECOVERCHAO) === 0 && s.karma > -2050);
  check((ended.mode & RECOVERCHAO) === 0 && ended.sm.length === 0, 'the trial ends with its last timer');
  check(ended.karma >= -50 && ended.karma <= -40, `karma -2050 + 2000 = -50 (now ${ended.karma})`);
  const back = await waitFor((s) => s.stats[stat] === before.stats[stat], 5_000);
  check(back.stats[stat] === before.stats[stat], `${stat} is back (${back.stats[stat]})`);

  // ---- 6. a semi-chaotic is not offered the trial --------------------------------------------------------------------
  await die();
  await revive();
  const semi = await me();
  check(semi.trial?.offers === 0 && !(await confirmOpen()), `no offer to a semi-chaotic (${semi.karma}, ${JSON.stringify(semi.trial)})`);

  // ---- restore -----------------------------------------------------------------------------------------------------
  await gm('p_Param', 0, 0);
  await gm('teleport', 1, 6968, 3328);
  return { verdict: problems.length ? 'fail' : 'pass', checks, problems };
}
