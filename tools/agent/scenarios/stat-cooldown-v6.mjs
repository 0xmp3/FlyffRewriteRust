// v6: (1) each `+` of the character window asks its own question and prints the 2006 line; (2) the cool-down radar of a food on the taskbar moves
// and goes away without any other event. VSixTest needs a free F1 cell (it is filled with a Biscuit).
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export default async function (h) {
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    h.log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const ev = (fn, a) => h.page.evaluate(fn, a);
  await h.login();

  // ---- the stats ----
  await h.gm({ pos: ['level', 'mercenary', '20'] }); // gives points
  await h.applet({ pos: ['APP_CHARACTER3'] });
  await h.tab({ pos: ['Detail'] });
  const stat = () => ev(() => {
    const s = window.__flyffDebug.agent.store('self');
    return { points: s.statPoints, ...s.base };
  });
  const wnd = await ev(() => {
    const r = [...document.querySelectorAll('.wnd')].find((w) => w.getAttribute('aria-label') === 'Character').getBoundingClientRect();
    return [r.x, r.y];
  });
  const rows = [
    ['str', /become stronger/],
    ['sta', /become vitaler/],
    ['dex', /become agiler/],
    ['int', /become smarter/],
  ];
  await h.shot({ pos: ['stat-detail'] });
  for (const [i, [key, line]] of rows.entries()) {
    const before = await stat();
    const seq = await ev(() => window.__flyffDebug.agent.seq());
    await h.page.mouse.click(wnd[0] + 116, wnd[1] + 87 + i * 14);
    // the question is painted on a canvas: look at the pictures (`stat-question-str` ...)
    const asked = await h.pageUntil(() => [...document.querySelectorAll('.wnd')].some((w) => w.getAttribute('aria-label') === 'Change State'), null, 2000);
    check(asked, `${key}: a question`);
    await sleep(150);
    await h.page.screenshot({ path: `.dev/agent/shots/stat-question-${key}.png`, clip: { x: 480, y: 330, width: 320, height: 135 } });
    await h.click({ pos: ['WIDC_YES'] });
    check(await h.pageUntil(([n, src]) => window.__flyffDebug.agent.events(n).some((e) => e.kind === 'chat' && new RegExp(src).test(e.text)), [seq, line.source], 2000), `${key}: the line ${line}`);
    const after = await stat();
    check(after[key] === before[key] + 1 && after.points === before.points - 1, `${key} ${before[key]} -> ${after[key]}, points ${before.points} -> ${after.points}`);
  }
  await h.shot({ pos: ['stat-lines'] });
  await h.applet({ pos: ['APP_INVENTORY'] });

  // ---- the radar ----
  if (!(await ev(() => window.__flyffDebug.features.inventory().bag.some((i) => i.itemId === 2801)))) await h.gm({ pos: ['createitem', '2801', '20'] });
  await sleep(500);
  const bag = await ev(() => window.__flyffDebug.features.inventory().bag.find((i) => i.itemId === 2801));
  const inv = await ev(() => {
    const r = [...document.querySelectorAll('.wnd')].find((w) => w.getAttribute('aria-label') === 'Inventory').getBoundingClientRect();
    return [r.x, r.y];
  });
  const from = [inv[0] + 33 + (bag.slot % 6) * 32, inv[1] + 289 + Math.floor(bag.slot / 6) * 32];
  await h.page.mouse.move(...from);
  await h.page.mouse.down();
  await h.page.mouse.move(800, 600, { steps: 5 });
  await h.page.mouse.move(718, 778, { steps: 5 });
  await h.page.mouse.up();
  await sleep(300);
  const cell = await ev(() => window.__flyffDebug.features.taskbar().items[0][0]);
  check(cell?.id === bag.objId, `the Biscuit is on F1: ${JSON.stringify(cell)}`);
  await h.page.mouse.move(640, 300);
  const clip = { x: 702, y: 762, width: 32, height: 32 };
  const pic = async () => (await h.page.screenshot({ clip })).toString('base64');
  const idle = await pic();
  await h.page.keyboard.press('F1');
  const started = await h.pageUntil(() => window.__flyffDebug.features.inventory().cooldowns.some((c) => c), null, 2000);
  check(started, 'the food starts its cool-down');
  await sleep(800);
  await h.page.screenshot({ path: '.dev/agent/shots/radar-mid.png', clip: { x: 690, y: 750, width: 300, height: 50 } });
  const pics = [];
  for (const t0 = Date.now(); Date.now() - t0 < 1300; await sleep(250)) pics.push(await pic());
  check(new Set(pics).size > 3, `the radar moves: ${new Set(pics).size} different pictures of ${pics.length}`);
  await sleep(1200);
  const end = await pic();
  await sleep(1000);
  check(end === (await pic()), 'after the end the cell stands still');
  check(!pics.includes(end), 'after the end the radar is gone');
  await h.page.screenshot({ path: '.dev/agent/shots/radar-end.png', clip: { x: 690, y: 750, width: 300, height: 50 } });
  h.log(`the cell as before the use: ${idle === end} (the count may differ)`);
  await h.relog();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
