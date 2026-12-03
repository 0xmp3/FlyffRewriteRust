// The 2006 hair shop (v6 profile) at Iske: `APP_BEAUTY_SHOP`, 416 x 368, the arrows change the style, the colour bars are dragged, prices in plain
// digits, OK buys at once. Runs on V15 too: there it only checks that the window and the price are still V15's. The rules: bot test `v6_hair_shop`.
// Ends with a new look of the test character; buys twice, so the first style comes back.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario beauty-v6
const MMI_BEAUTYSHOP = 13;

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const frame = (app) =>
    h.page.evaluate((id) => {
      const f = document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`);
      if (!f) return null;
      const r = f.getBoundingClientRect();
      return { size: [f.offsetWidth, f.offsetHeight], at: [r.x, r.y], text: f.innerText.replace(/\s+/g, ' ') };
    }, app);
  const beauty = () => h.page.evaluate(() => window.__flyffDebug.features.beauty());
  const gold = () => h.page.evaluate(() => window.__flyffDebug.features.bank().gold);

  await h.login();
  if (!['VSixTest', 'AgentOne'].includes(await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name))) throw new Error('a test character only');
  const id = await h.page.evaluate(() => Object.fromEntries(Object.entries(window.__flyffDebug.ui.catalog()).map(([k, v]) => [k, v.id])));
  const early = (await h.page.evaluate(() => location.port)) === '5174';
  const APP = id.APP_BEAUTY_SHOP_EX;
  const NPC = early ? 'Iske' : 'Hair Designer';
  const open = async () => {
    const npc = (await h.near({ pos: [NPC], flags: {} }))[0];
    await h.page.evaluate(([m, t]) => window.__flyffDebug.features.npcMenuRun(m, t), [MMI_BEAUTYSHOP, npc.id]);
    await sleep(1500);
    return frame(APP);
  };
  const click = (w) => h.click({ pos: [w], flags: { app: String(APP), wait: 400 } });
  /** The total, the price of the style, that of the colour (the order in the page). */
  const numbers = async () => (await frame(APP)).text.match(/\d[\d,]*/g) ?? [];

  await h.goto({ pos: [NPC], flags: {} });
  if (!early) {
    const f = await open();
    log('V15', f);
    check(/Hair Shop/.test(f?.text), `V15's window: ${f?.text}`);
    await h.shot({ pos: ['beauty-v15'] });
    await click('WIDC_HAIRSTYLE_RIGHT');
    check((await beauty()).hair.mesh === (await beauty()).current.mesh, 'the arrow only pages');
    await h.page.mouse.click(f.at[0] + 275, f.at[1] + 261); // the third card
    await sleep(800);
    check((await numbers()).includes('2,000,000'), `a style costs 2,000,000 (${await numbers()})`);
    await h.shot({ pos: ['beauty-v15-style'] });
    await click('WIDC_CANCEL');
    if (problems.length) throw new Error(problems.join('; '));
    return { verdict: 'ok' };
  }

  await h.gm({ pos: ['getgold', '100000'] });
  await sleep(800);
  const start = (await beauty()).current;
  const f = await open();
  check(f?.size.join() === '416,368', `416 x 368 (${f?.size})`);
  check(/Beauty Shop/.test(f?.text) && /Total Price :/.test(f?.text), `the captions: ${f?.text}`);
  check((await numbers()).join() === '0,0,0', `nothing chosen costs nothing (${await numbers()})`);
  await h.shot({ pos: ['beauty-open'] });

  // the arrows: ten styles around, the price of each
  for (let i = 0; i < 10; i++) {
    await click('WIDC_HAIRSTYLE_RIGHT');
    const { mesh } = (await beauty()).hair;
    const want = mesh === start.mesh ? 0 : mesh < 5 ? 2500 : 4000;
    check(mesh === (start.mesh + i + 1) % 10 && (await numbers()).join() === `${want},${want},0`, `style ${mesh}: ${await numbers()}`);
  }
  await click('WIDC_HAIRSTYLE_LEFT');
  check((await beauty()).hair.mesh === (start.mesh + 9) % 10, 'the left arrow goes back, around the end');
  await click('WIDC_BUTTON1');
  check((await beauty()).hair.mesh === start.mesh, 'reset');

  // the bars: x 44 .. 162 in the client
  const bars = await h.page.evaluate((a) => [...document.querySelectorAll(`.wnd[data-app="${a}"] [data-testid="color-bar"]`)].map((e) => {
    const r = e.getBoundingClientRect();
    return { x: r.x, y: r.y + r.height / 2, w: r.width };
  }), APP);
  check(bars.length === 3 && bars.every((b) => b.w === 118), `three bars of 118 (${JSON.stringify(bars)})`);
  const at = f.at;
  // another colour than the one of the last run
  const places = Math.abs(((start.color >>> 16) & 255) - 121) < 8 ? [0.8, 0.3, 0.4] : [0.25, 0.5, 0.9];
  for (const [i, t] of places.entries()) {
    const b = bars[i];
    await h.page.mouse.move(b.x + 10, b.y);
    await h.page.mouse.down();
    await h.page.mouse.move(b.x + b.w * t, b.y, { steps: 6 });
    await h.page.mouse.up();
    await sleep(200);
  }
  check((await frame(APP)).at.join() === at.join(), 'the drag does not move the window');
  const draft = (await beauty()).hair;
  check(draft.rgb.every((v, i) => Math.abs(v - 255 * (0.3 + 0.7 * places[i])) < 4), `the channels: ${draft.rgb}`);
  const was = start.color >>> 0;
  const now = [(was >> 16) & 255, (was >> 8) & 255, was & 255];
  const cost = draft.rgb.reduce((s, v, i) => s + (v > now[i] ? (v - now[i]) * 13 : (now[i] - v) * 7), 0);
  check((await numbers()).join() === `${cost},0,${cost}`, `13 up, 7 down from ${now}: ${cost} (${await numbers()})`);
  await click('WIDC_HAIRSTYLE_RIGHT');
  const total = Number((await numbers())[0]);
  await h.shot({ pos: ['beauty-chosen'] });
  const before = await gold();
  await click('WIDC_OK');
  await sleep(1000);
  check((await frame(APP)) === null && (await frame(id.APP_MESSAGEBOX)) === null, 'the window is closed, no question');
  check(before - (await gold()) === total, `${total} penya taken (${before - (await gold())})`);
  const after = (await beauty()).current;
  check(after.mesh === (start.mesh + 1) % 10 && after.color !== start.color, `the new look (${JSON.stringify(after)})`);

  // the second visit: the knobs stand at the bought colour; the old style again
  await open();
  check((await beauty()).hair.rgb.join() === draft.rgb.join(), 'the knobs at the bought colour');
  await h.shot({ pos: ['beauty-again'] });
  await click('WIDC_HAIRSTYLE_LEFT');
  await click('WIDC_OK');
  await sleep(800);
  check((await beauty()).current.mesh === start.mesh, 'the old style is back');
  const bought = (await beauty()).current;
  await h.relog();
  const saved = (await beauty()).current;
  check(saved.mesh === bought.mesh && saved.color === bought.color, `saved (${JSON.stringify(saved)})`);
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
