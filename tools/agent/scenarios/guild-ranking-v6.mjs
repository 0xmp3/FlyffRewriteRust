// The guild ranking boards of 2006 (v6 profile): the three menu entries of the banker Juria, the three windows with their tabs, the own guild on them.
// Makes a guild for VSixTest and disbands it. The rules: `crates/flyff-game/src/social/guild/ranking.rs`, bot test `v6_guild_ranking`.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario guild-ranking-v6
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const until = async (fn, ms = 6000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(80)) if (await fn()) return true;
    return false;
  };
  const own = () => h.page.evaluate(() => window.__flyffDebug.features.guild().own);
  const frame = (app) =>
    h.page.evaluate((id) => {
      const f = document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`);
      return f
        ? {
            size: [f.offsetWidth, f.offsetHeight],
            text: f.innerText.replace(/\s+/g, ' '),
            tabs: [...f.querySelectorAll('[role=tab]')].map((t) => t.textContent.trim()),
          }
        : null;
    }, app);

  await h.login();
  if ((await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name)) !== 'VSixTest') throw new Error('VSixTest only');
  const id = await h.page.evaluate(() =>
    Object.fromEntries(Object.entries(window.__flyffDebug.ui.catalog()).map(([k, v]) => [k, v.id])),
  );
  if (!(await own())) await h.gm({ pos: ['createguild', 'VSixGuild'] });
  check(await until(own), 'VSixTest has a guild');
  if ((await own()).name !== 'VSixGuild') throw new Error('VSixTest is in a guild this scenario did not make');

  await h.goto({ pos: ['Juria'], flags: {} });
  await h.settle();
  const npc = (await h.near({ pos: ['Juria'], flags: {} }))[0];
  const p = npc.screen.click;
  await h.page.mouse.click(p[0] ?? p.x, p[1] ?? p.y);
  await sleep(1200);
  await h.shot({ pos: ['ranking-menu'] });
  check(await h.page.evaluate(() => window.__flyffDebug.features.npcMenu().popupOpen), 'the banker opens a menu (shot ranking-menu: three rankings)');
  await h.relog();
  await h.goto({ pos: ['Juria'], flags: {} });
  await h.settle();
  const npc2 = (await h.near({ pos: ['Juria'], flags: {} }))[0];
  for (const [mmi, app, n] of [
    [16, 'APP_RANK_GUILD', 3],
    [17, 'APP_RANK_WAR', 3],
    [18, 'APP_RANK_INFO', 2],
  ]) {
    await h.page.evaluate(([m, t]) => window.__flyffDebug.features.npcMenuRun(m, t), [mmi, npc2.id]);
    check(await until(async () => /VSixGuild/.test((await frame(id[app]))?.text ?? '')), `${app}: the own guild is listed`);
    const f = await frame(id[app]);
    check(f?.size[0] === 384 && f.size[1] === 368 && f.tabs.length === n, `${app} is 384 x 368 with ${n} tabs (${JSON.stringify([f?.size, f?.tabs])})`);
    for (const [i, t] of (f?.tabs ?? []).entries()) {
      await h.tab({ pos: [t] });
      await sleep(400);
      await h.shot({ pos: [`ranking-${app.slice(9).toLowerCase()}${i}`] });
    }
    await h.page.keyboard.press('Escape');
    await sleep(300);
  }

  await h.relog();
  await h.applet({ pos: ['APP_GUILD'] });
  const tabs = (await frame(id.APP_GUILD)).tabs;
  await h.tab({ pos: [tabs[3]] });
  await sleep(300);
  check(/0 Win.*0 Lose.*0 Surrender/.test((await frame(id.APP_GUILD)).text), 'the war tab: 0 Win, 0 Lose, 0 Surrender');
  await h.tab({ pos: [tabs[0]] });
  await h.click({ pos: ['WIDC_BUTTON3'], flags: { app: String(id.APP_GUILD), wait: 600 } });
  await h.click({ pos: ['WIDC_YES'], flags: { app: String(id.APP_GUILD_DISMISS), wait: 800 } });
  check(await until(async () => !(await own()), 5000), 'the guild is disbanded');
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
