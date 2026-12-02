// The 2006 guild windows (v6 profile) with two players (VSixTest the master, PkVictim the member): the invitation, the four tabs, name, logo, notice,
// the guild bank and the contribution of the PXP bar. Makes a guild and disbands it at the end (members cannot fight each other in the PK
// scenarios). The rule itself is the bot test `tests/tests/v6_guild_pxp.rs`.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario guild-v6
const FIELD = [6700, 3300];
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const until = async (fn, ms = 8000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(80)) if (await fn()) return true;
    return false;
  };
  const win = (app) =>
    h.page.evaluate((id) => {
      const f = document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`);
      return f ? [f.offsetWidth, f.offsetHeight] : null;
    }, app);
  const size = async (app, name, w, ht) => {
    await until(() => win(app), 3000);
    const s = await win(app);
    check(s?.[0] === w && s[1] === ht, `${name} is ${w} x ${ht} (${JSON.stringify(s)})`);
  };
  const own = () => h.page.evaluate(() => window.__flyffDebug.features.guild().own);

  await h.login();
  const id = await h.page.evaluate(() =>
    Object.fromEntries(Object.entries(window.__flyffDebug.ui.catalog()).map(([k, v]) => [k, v.id])),
  );
  await h.gm({ pos: ['teleport', '1', String(FIELD[0]), String(FIELD[1])] });
  await h.settle();
  if (!(await own())) await h.gm({ pos: ['createguild', 'VSixGuild'] });
  check(await until(own), 'VSixTest has a guild');
  if ((await own()).name !== 'VSixGuild') throw new Error('VSixTest is in a guild this scenario did not make');

  await h.second({ file: 'pk-account.txt', name: 'PkVictim' });
  await h.gm({ pos: ['summon', 'PkVictim'] });
  await until(async () => (await h.near({ pos: ['PkVictim'] })).some((e) => e.screen?.click && e.dist < 15), 5000);
  if ((await own()).members.length < 2) {
    const c = (await h.near({ pos: ['PkVictim'] }))[0].screen.click;
    await h.page.mouse.click(c[0] ?? c.x, c[1] ?? c.y, { button: 'right' });
    await sleep(500);
    const items = await h.page.evaluate(() => window.__flyffDebug.features.partyPoints().menu);
    const item = items.find((i) => /guild/i.test(i.text));
    check(item !== undefined, `the player menu has the guild invitation (${items.map((i) => i.text)})`);
    await h.page.mouse.click(item.x, item.y);
    await h.as2(() => size(id.APP_GUILD_INVATE, 'APP_GUILD_INVATE', 288, 128));
    await h.as2(() => h.shot({ pos: ['2006-guild-invite'] }));
    await h.as2(() => h.click({ pos: ['WIDC_OK'], flags: { wait: 600 } }));
  }
  await h.applet({ pos: ['APP_GUILD'] });
  await size(id.APP_GUILD, 'APP_GUILD', 352, 368);
  await sleep(500);
  const tabs = await h.page.evaluate(
    (a) => [...document.querySelectorAll(`.wnd[data-app="${a}"] [role=tab]`)].map((t) => t.textContent.trim()),
    id.APP_GUILD,
  );
  check(tabs.length === 4, `four tabs, no agit (${tabs})`);
  for (const [i, t] of tabs.entries()) {
    await h.tab({ pos: [t] });
    await sleep(500);
    await h.shot({ pos: [`2006-guild-tab${i}`] });
  }
  check(await until(async () => (await h.page.evaluate(() => document.querySelectorAll('[data-testid="guild-row"]').length)) === 2, 4000), 'two member rows');

  await h.relog();
  await h.gm({ pos: ['addexp', '3000'] }); // the PXP bar is full
  // the bank: Juria, the contribution window with the PXP box
  await h.goto({ pos: ['Juria'], flags: {} });
  await h.settle();
  const npc = (await h.near({ pos: ['Juria'], flags: {} }))[0];
  await h.page.evaluate((n) => window.__flyffDebug.features.npcMenuRun(15, n), npc.id); // MMI_GUILDBANKING
  await size(id.APP_GUILD_BANK, 'APP_GUILD_BANK', 204, 348);
  await sleep(400);
  await h.shot({ pos: ['2006-guild-bank'] });
  await h.click({ pos: ['WIDC_BUTTON1'], flags: { app: String(id.APP_GUILD_BANK), wait: 500 } });
  await size(id.APP_GUILD_MERIT1, 'the contribution window', 272, 256);
  await h.shot({ pos: ['2006-guild-merit'] });
  const before = (await own()).pxp;
  const points = async () => (await own()).pxp;
  await h.click({ pos: ['WIDC_CHECK1'], flags: { app: String(id.APP_GUILD_MERIT1), wait: 200 } });
  await h.click({ pos: ['WIDC_BUTTON1'], flags: { app: String(id.APP_GUILD_MERIT1), wait: 800 } });
  check(await until(async () => (await points()) === before + 1, 4000), `the PXP bar is one point (${before} -> ${await points()})`);
  check((await h.page.evaluate(() => window.__flyffDebug.agent.store('self').pxp)) === 0, 'the bar is empty');

  // away with the guild
  await h.relog();
  await h.applet({ pos: ['APP_GUILD'] });
  await h.tab({ pos: [tabs[0]] });
  await h.click({ pos: ['WIDC_BUTTON3'], flags: { app: String(id.APP_GUILD), wait: 600 } });
  await h.shot({ pos: ['2006-guild-dismiss'] });
  await h.click({ pos: ['WIDC_YES'], flags: { app: String(id.APP_GUILD_DISMISS), wait: 800 } });
  check(await until(async () => !(await own()), 5000), 'the guild is disbanded');
  await h.closeSecond();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
