// The 2006 piercing window (v6 profile): size, captions, place beside the inventory, real drags of a suit, a die and the scroll, the price in plain
// digits, the question, the line of a success. The rules and odds: scenario `dice-piercing`. Empties the bag of VSixTest.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario piercing-v6
const [COTTON_SUIT, DIE10, PIEPROT, MMI_PIERCING] = [502, 3232, 10465, 23];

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
  const win = () => h.page.evaluate(() => window.__flyffDebug.features.piercingWindow());
  const bag = () => h.page.evaluate(() => window.__flyffDebug.features.inventory().bag.map((b) => ({ slot: b.slot, objId: b.objId, itemId: b.itemId })));

  await h.login();
  if ((await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name)) !== 'VSixTest') throw new Error('VSixTest only');
  const id = await h.page.evaluate(() => Object.fromEntries(Object.entries(window.__flyffDebug.ui.catalog()).map(([k, v]) => [k, v.id])));
  await h.gm({ pos: ['InvenClear'] });
  await sleep(800);
  for (const [item, n] of [[COTTON_SUIT, 1], [DIE10, 40], [PIEPROT, 5]]) {
    await h.gm({ pos: ['createitem', String(item), String(n)] });
    await sleep(400);
  }
  await h.gm({ pos: ['getgold', '1000000'] });
  await h.page.evaluate((m) => window.__flyffDebug.features.npcMenuRun(m, 0), MMI_PIERCING);
  await sleep(1200);
  const f = await frame(id.APP_PIERCING);
  const inv = await frame(id.APP_INVENTORY);
  check(f?.size.join() === '208,336', `208 x 336 (${f?.size})`);
  check(!!inv && [f.at[0] + f.size[0] - inv.at[0], inv.at[0] + inv.size[0] - f.at[0]].some((d) => Math.abs(d) < 2) && Math.abs(f.at[1] - inv.at[1]) < 2, `beside the inventory (${f?.at} / ${inv?.at})`);
  check(/Piercing/.test(f.text) && /Item Piercing/.test(f.text) && /Material/.test(f.text) && /Gprotect/.test(f.text) && /Price :/.test(f.text), f.text);
  await h.shot({ pos: ['piercing-empty'] });

  // the bag grid of the 2006 inventory starts 14, 273 inside the window, 32 px a slot, six to a row
  const drag = async (item, to) => {
    const slot = (await bag()).find((b) => b.itemId === item).slot;
    const from = [inv.at[0] + 14 + (slot % 6) * 32 + 16, inv.at[1] + 273 + Math.floor(slot / 6) * 32 + 12];
    await h.page.mouse.move(...from);
    await h.page.mouse.down();
    await h.page.mouse.move(from[0] - 30, from[1] - 30, { steps: 4 });
    await h.page.mouse.move(f.at[0] + to[0], f.at[1] + to[1], { steps: 6 });
    await h.page.mouse.up();
    await sleep(500);
  };
  await drag(COTTON_SUIT, [142, 96]);
  await drag(DIE10, [142, 140]);
  await drag(PIEPROT, [142, 184]);
  const w = await win();
  check(w.items.every((x) => x !== null), `three items in the slots (${JSON.stringify(w.items)})`);
  const price = (await frame(id.APP_PIERCING)).text;
  check(/Price : \d+( |$)/.test(price) && !/\d,\d/.test(price), `the price in plain digits: ${price}`);
  await h.shot({ pos: ['piercing-full'] });

  // the first socket: 85 of 100, the scroll keeps the suit
  const suit = w.items[0];
  const sockets = () => h.page.evaluate((o) => window.__flyffDebug.agent.store('inventory').container.items.find((x) => x?.objId === o)?.cards.length, suit);
  await h.click({ pos: ['WIDC_OK'], flags: { app: String(id.APP_PIERCING), wait: 600 } });
  const box = await frame(id.APP_MESSAGEBOX);
  check(/Do you pierce this item\?/.test(box?.text), `the question: ${box?.text}`);
  await h.shot({ pos: ['piercing-question'] });
  await h.page.evaluate(() => window.__flyffDebug.features.piercingOk()); // replaces the box and presses its OK
  await sleep(1200);
  check(!(await win()).open, 'OK closes the window');
  for (let i = 0; i < 12 && (await sockets()) === 0; i += 1) {
    await h.page.evaluate((m) => window.__flyffDebug.features.npcMenuRun(m, 0), MMI_PIERCING);
    await sleep(500);
    for (const [s, item] of [[0, COTTON_SUIT], [1, DIE10], [2, PIEPROT]]) {
      const o = (await bag()).find((b) => b.itemId === item)?.objId;
      await h.page.evaluate(([a, b]) => window.__flyffDebug.features.piercingPlace(a, b), [s, o]);
    }
    await h.page.evaluate(() => window.__flyffDebug.features.piercingOk());
    await sleep(1200);
  }
  check((await sockets()) === 1, 'one socket');
  const chat = await h.page.evaluate(() => document.body.innerText);
  check(/Piercing Succeeded\./.test(chat), 'the line "Piercing Succeeded."');
  await h.shot({ pos: ['piercing-done'] });
  await h.relog();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
