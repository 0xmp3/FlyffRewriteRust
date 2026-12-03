// The karma trial's offer follows `gameplay.karma_trial` (off in the v6 profile): a chaotic dies and revives at the lodestar.
//   node tools/agent/harness.mjs scenario trial-offer-v6          no offer
//   node tools/agent/harness.mjs scenario trial-offer-v6 --on     a server with FLYFF__GAMEPLAY__KARMA_TRIAL=true: one offer, answered with No
// The rules are the bot tests `tests/tests/v6_trial.rs`; the whole trial in the browser is `trial-v6` (switch on). VSixTest only.
export default async function (h, { flags = {} }) {
  const { sleep, log } = h;
  const want = flags.on ? 1 : 0;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(600);
  };
  const me = () =>
    h.page.evaluate(() => {
      const s = window.__flyffDebug.agent.store('self');
      return { name: s.name, dead: s.dead, karma: s.pk.karma, trial: window.__flyffDebug.features?.trial?.() ?? null };
    });
  const revive = async () => {
    await h.click({ pos: ['WIDC_REVIVAL_TO_LODESTAR'], flags: { wait: 2500 } });
    await h.settle(60_000).catch(() => {});
    await sleep(1500);
  };

  await h.login();
  const name = (await me()).name;
  if (name !== 'VSixTest') throw new Error('VSixTest only');
  if ((await me()).dead) await revive();
  await gm('RemoveBuff');
  await gm('level', 'mercenary', 30);
  await gm('p_Param', 0, -2050);
  await gm('noundying');
  const before = (await me()).trial?.offers ?? 0;
  for (let i = 0; i < 12 && !(await me()).dead; i++) await gm('kill', name);
  check((await me()).dead, 'the chaotic is dead');
  await revive();
  const s = await me();
  const shown = (await h.ui()).some((w) => w.controls?.some((c) => c.name === 'WIDC_BUTTON_OK'));
  check(!s.dead && s.karma === -2050, `revived with karma ${s.karma}`);
  check(s.trial.offers - before === want && shown === !!want, `offers ${s.trial.offers - before}, box ${shown}, expected ${want}`);
  await h.shot({ pos: ['trial-offer'] });
  await gm('p_Param', 0, 0);
  await h.relog();
  return { verdict: problems.length ? 'problems' : 'pass', problems };
}
