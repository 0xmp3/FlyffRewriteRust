// The 2006 player shop with two players (v6 profile): VSixTest sells arrows, PkVictim visits, talks and buys. The price, purchase and chat windows of
// January 2006, the joins in the chat for both. The owner's side in detail: scenario `vendor-early`. Empties the bag of VSixTest.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario vendor-v6
const BISCUIT = 2801; // a stackable item with an NPC price
const FIELD = [6800, 3400];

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
  const frame = (app) =>
    h.page.evaluate((id) => {
      const f = document.querySelector(`.wnd[data-app="${id}"]:not([data-visible="false"])`);
      return f ? { size: [f.offsetWidth, f.offsetHeight], text: f.innerText.replace(/\s+/g, ' ') } : null;
    }, app);
  const window = async (app, name, w, ht) => {
    await until(() => frame(app), 4000);
    const f = await frame(app);
    check(f?.size.join() === `${w},${ht}`, `${name} is ${w} x ${ht} (${f?.size})`);
    return f;
  };
  const shop = () => h.page.evaluate(() => globalThis.__flyffDebug.features.vendor());
  const inv = () => h.page.evaluate(() => globalThis.__flyffDebug.features.inventory());
  const count = async () => (await inv()).bag.filter((b) => b.itemId === BISCUIT).reduce((n, b) => n + b.num, 0);

  await h.login();
  if ((await h.page.evaluate(() => globalThis.__flyffDebug.agent.store('self').name)) !== 'VSixTest') throw new Error('VSixTest only');
  const id = await h.page.evaluate(() => Object.fromEntries(Object.entries(globalThis.__flyffDebug.ui.catalog()).map(([k, v]) => [k, v.id])));
  await h.gm({ pos: ['InvenClear'] });
  await sleep(600);
  await h.gm({ pos: ['createitem', String(BISCUIT), '9'] });
  await h.gm({ pos: ['teleport', '1', String(FIELD[0]), String(FIELD[1])] });
  await h.settle();
  await h.second({ file: 'pk-account.txt', name: 'PkVictim' });
  await h.gm({ pos: ['summon', 'PkVictim'] });
  await h.as2(() => h.settle());

  // 1. the owner: the price window
  await h.applet({ pos: ['APP_VENDOR_REVISION'] });
  check(await until(() => frame(id.APP_INVENTORY)), 'the inventory opens with the shop');
  const biscuit = (await inv()).bag.find((b) => b.itemId === BISCUIT);
  check(await h.page.evaluate(([s, o]) => globalThis.__flyffDebug.features.vendorPlace(s, o), [0, biscuit.objId]), 'the biscuits are taken');
  await window(id.APP_VENDOREX_SELL, 'the price window', 256, 160);
  await sleep(500);
  await h.shot({ pos: ['vendor-sell'] });
  const pad = (n) => h.click({ pos: [n], flags: { app: String(id.APP_VENDOREX_SELL), wait: 120 } });
  // a click on the price, then Min and 5: 15 penya
  const at = await h.page.evaluate((a) => {
    const r = document.querySelector(`.wnd[data-app="${a}"] .ctrl[data-name="WIDC_SELLPRI"]`).getBoundingClientRect();
    return [r.x + 20, r.y + 8];
  }, id.APP_VENDOREX_SELL);
  await h.page.mouse.click(...at);
  await pad('WIDC_VENMIN');
  await pad('WIDC_NUM5');
  await h.shot({ pos: ['vendor-sell-price'] });
  await pad('WIDC_OK');
  check(await until(async () => (await shop()).own.length === 1), 'registered');
  log('own', (await shop()).own);
  await h.type({ pos: ['WIDC_EDIT1', 'Biscuits here'], flags: { app: id.APP_VENDOREX } });
  await h.click({ pos: ['WIDC_OK'], flags: { app: String(id.APP_VENDOREX), wait: 1500 } });
  check((await shop()).open, 'the shop is open');
  const chat = await window(id.APP_VENDOREX_CHAT, 'the chat', 448, 320);
  check(/Chating/.test(chat?.text ?? '') && !/Info/.test(chat?.text ?? ''), `one text, no tabs: ${chat?.text}`);

  // 2. the visitor: a right click on the owner, the menu's shop entry, or a double click
  const gold0 = (await inv()).gold;
  await h.as2(async (page) => {
    let p = null; // the owner stands there once its model is loaded
    await until(async () => (p = (await h.near({ pos: ['VSixTest'] }))[0]?.screen?.click ?? null) !== null, 15_000);
    await page.mouse.dblclick(p[0] ?? p.x, p[1] ?? p.y);
    if (!(await until(() => frame(id.APP_VENDOREX), 5000))) {
      await h.shot({ pos: ['vendor-no-visit'] });
      throw new Error('the visitor does not see the shop');
    }
    await window(id.APP_VENDOREX, 'the visited shop', 256, 320);
    await window(id.APP_VENDOREX_CHAT, "the visitor's chat", 448, 320);
    await h.type({ pos: ['WIDC_EDIT1', 'how fresh?'], flags: { app: id.APP_VENDOREX_CHAT } });
    await h.click({ pos: ['WIDC_BUTTON1'], flags: { app: String(id.APP_VENDOREX_CHAT), wait: 800 } });
    await h.shot({ pos: ['vendor-visitor'] });
  });
  const talk = (await shop()).chat.talkLines.join('');
  check(/PkVictim has just joined/.test(talk) && /how fresh\?/.test(talk), `the owner reads the join and the line: ${talk}`);
  await h.shot({ pos: ['vendor-owner-chat'] });

  // 3. the purchase
  await h.as2(async (page) => {
    const had = await count();
    if (!(await until(() => frame(id.APP_VENDOREX_BUY), 1500))) {
      // a double click on the first slot: (18, 80) of the window's client, below the title bar
      const r = await page.evaluate((a) => {
        const b = document.querySelector(`.wnd[data-app="${a}"]`).getBoundingClientRect();
        return [b.x, b.y];
      }, id.APP_VENDOREX);
      await page.mouse.click(r[0] + 100, r[1] + 8); // in front of the chat
      await page.mouse.dblclick(r[0] + 46, r[1] + 128);
    }
    const b = await window(id.APP_VENDOREX_BUY, 'the purchase window', 256, 160);
    log('buy', b?.text);
    await sleep(500);
    await h.shot({ pos: ['vendor-buy'] });
    await h.click({ pos: ['WIDC_VENMIN'], flags: { app: String(id.APP_VENDOREX_BUY), wait: 150 } });
    await h.click({ pos: ['WIDC_OK'], flags: { app: String(id.APP_VENDOREX_BUY), wait: 1000 } });
    check((await count()) === had + 1, 'the visitor has one biscuit more');
  });
  check((await inv()).gold - gold0 === 15, `the owner got 15 penya (${(await inv()).gold - gold0})`);

  // 4. the visitor leaves
  await h.closeSecond();
  check(await until(async () => /PkVictim has been disconnected/.test((await shop()).chat.talkLines.join('')), 20_000), 'the owner reads that the visitor left');
  await h.click({ pos: ['WIDC_CANCEL'], flags: { app: String(id.APP_VENDOREX), wait: 800 } });
  check(!(await shop()).open, 'the shop is closed');
  await h.relog();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
