// The Playerbots window (a custom addition, session 49; `web/src/features/playerbots`, server `flyff-bot` `playerbots/desk.rs`), v6 with
// the user's bots running: the client learns which players are bots, a bot summoned next to VSixTest, the player menu's "Playerbot"
// entry opens the window on it, the four lists, the Follow button reaches the bot, the window from the applet registry.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario playerbots-window-v6
const APP_PLAYERBOTS = 2100;
const MMI_PLAYERBOT = 0x7e01;

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const until = async (fn, ms = 6000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(150)) if (await fn()) return true;
    return false;
  };
  const pb = () => h.page.evaluate(() => window.__flyffDebug.features.playerbots());
  const frame = () =>
    h.page.evaluate((id) => {
      const f = document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`);
      return f ? { size: [f.offsetWidth, f.offsetHeight], text: f.innerText.replace(/\s+/g, ' ') } : null;
    }, APP_PLAYERBOTS);
  const button = (label) =>
    h.page.locator(`.wnd[data-app="${APP_PLAYERBOTS}"]`).getByText(label, { exact: true }).first().click({ force: true });

  await h.login();
  check(await until(async () => (await pb()).enabled, 5000), 'features.bot_window is on');
  check(await until(async () => (await pb()).known.length > 0, 20000), 'the client learned the online bots');
  const name = (await pb()).known[0];
  log(`bot: ${name}`);
  await h.gm({ pos: ['bot', 'summon', name] });
  check(await until(async () => (await h.near({ pos: [name], flags: {} })).length > 0, 30000), `${name} summoned next to VSixTest`);
  const bot = (await h.near({ pos: [name], flags: {} }))[0];

  // the player menu's "Playerbot" entry opens the window with the bot selected
  await h.page.evaluate(([m, t]) => window.__flyffDebug.features.npcMenuRun(m, t), [MMI_PLAYERBOT, bot.id]);
  check(await until(async () => (await pb()).open && (await pb()).selected === name), 'Playerbot (player menu) opens the window on the bot');
  check(await until(async () => (await pb()).rows.some((r) => r.startsWith(name)), 8000), `${name} is in the list`);
  const f = await frame();
  check(f?.size[0] === 432 && f.size[1] === 416, `the window is 420 x 404 plus its frame (${JSON.stringify(f?.size)})`);
  log(`window: ${f?.text}`);
  await h.shot({ pos: ['playerbots-window'] });

  // the order buttons: Follow reaches the bot
  await button('Follow');
  check(await until(async () => /told/.test((await pb()).note), 8000), `Follow: ${(await pb()).note}`);
  await sleep(800);
  await h.shot({ pos: ['playerbots-follow'] });

  // the lists
  for (const [label, scope] of [
    ['Near', 0],
    ['Online', 1],
    ['Friends', 2],
    ['Party', 3],
  ]) {
    await button(label);
    check(await until(async () => (await pb()).scope === scope, 4000), `the ${label} list`);
    await sleep(700);
    log(`${label}: ${JSON.stringify((await pb()).rows.slice(0, 4))}`);
  }
  await button('Near');
  await sleep(700);

  // closed and opened again through the applet registry (the start menu's way)
  await h.page.keyboard.press('Escape');
  await sleep(400);
  await h.applet({ pos: [String(APP_PLAYERBOTS)] });
  check(await until(async () => (await pb()).open), 'the applet registry opens the window (start menu)');
  await h.page.keyboard.press('Escape');
  await sleep(400);

  // the player menu of the bot has the "Playerbot" entry (a click menu stays open: the scenario ends with a relog)
  await h.page.evaluate((t) => window.__flyffDebug.features.npcMenuClick(t), bot.id);
  await sleep(600);
  check(await h.page.evaluate(() => /Playerbot/.test(document.body.innerText)), 'the player menu of a bot shows "Playerbot"');
  await h.shot({ pos: ['playerbots-menu'] });
  await h.relog();

  // the start menu lists "Playerbots" (the Start button: painted art at the left end of the taskbar, 1280 x 800)
  await h.page.mouse.click(58, 776);
  await sleep(600);
  check(await h.page.evaluate(() => /Playerbots/.test(document.body.innerText)), 'the start menu lists Playerbots');
  await h.shot({ pos: ['playerbots-startmenu'] });
  await h.relog();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
