// The personal shop before v8 (the v6 profile: `APP_VENDOREX`, the `#else` branches of `__S8_VENDOR_REVISION`), as the owner:
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario vendor-early [--cost 60]
//
// The start menu's shop entry opens `APP_VENDOREX` (402, "Player Shop"); 30 Wooden Swords go into the 30 slots (each a bag item dropped on a
// free slot through the probe `vendorPlace`, then the price window: its price must start at the NPC price, `--cost`, and OK is a real click);
// a 31st slot does not exist; OK with a title opens the shop at once (no confirmation box) and Cancel closes it at once (no "stop selling?").
// The visitor side needs a second player and is not covered.
export default async function (h, { flags = {} }) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...words) => {
    await h.gm({ pos: words.map(String) });
    await sleep(300);
  };
  const WOODEN_SWORD = 21;
  const cost = Number(flags.cost ?? 60);
  const problems = [];
  const shop = () => ev(() => window.__flyffDebug.features.vendor());
  const wnd = async (app) => (await h.ui()).find((w) => w.app === app) ?? null;
  const ctrl = (w, name) => w?.controls.find((c) => c.name === name) ?? null;

  await h.login();
  await gm('InvenClear');
  await sleep(800);
  // KNOWN BUG (client, any version): after /InvenClear the first created item gets object id 0. A filler.
  await gm('createitem', 3207, 1);
  // a non-stackable item comes one per command
  for (let i = 0; i < 31; i += 1) await gm('createitem', WOODEN_SWORD, 1);
  await sleep(1000);
  const swords = await ev(
    (id) => window.__flyffDebug.features.inventory().bag.filter((b) => b.itemId === id).map((b) => b.objId),
    WOODEN_SWORD,
  );
  if (swords.length < 31) return { verdict: 'FAIL', problems: [`only ${swords.length} Wooden Swords in the bag`] };

  // 1. the start menu entry: the old window
  await h.applet({ pos: ['APP_VENDOR_REVISION'] });
  const main = await wnd(402);
  if (!main) return { verdict: 'FAIL', problems: ['APP_VENDOREX (402) did not open'], ui: (await h.ui()).map((w) => w.app) };
  if ((await wnd(591)) !== null) problems.push('APP_VENDOR_REVISION opened as well');

  // 2. thirty registrations
  const prices = [];
  for (let slot = 0; slot < 30; slot += 1) {
    const ok = await ev(([s, id]) => window.__flyffDebug.features.vendorPlace(s, id), [slot, swords[slot]]);
    if (!ok) {
      problems.push(`slot ${slot}: the drop was refused`);
      break;
    }
    await sleep(250);
    const sell = await wnd(408);
    if (!sell) {
      problems.push(`slot ${slot}: no price window`);
      break;
    }
    prices.push(ctrl(sell, 'WIDC_SELLPRI')?.text ?? null);
    await h.click({ pos: ['WIDC_OK'], flags: { app: 408, wait: 250 } });
  }
  await sleep(800);
  const filled = (await shop()).own.length;
  if (filled !== 30) problems.push(`${filled} slots registered, expected 30`);
  const wrongPrice = prices.filter((p) => p !== String(cost));
  if (wrongPrice.length) problems.push(`the price window started at ${[...new Set(wrongPrice)].join(', ')}, expected ${cost}`);
  const slot31 = await ev((id) => window.__flyffDebug.features.vendorPlace(30, id), swords[30]);
  if (slot31) problems.push('a 31st slot took a drop');
  await h.shot({ pos: ['vendor-early-filled'] });

  // 3. OK opens the shop at once
  await h.type({ pos: ['WIDC_EDIT1', 'Old shop test'], flags: { app: 402 } });
  await h.click({ pos: ['WIDC_OK'], flags: { app: 402, wait: 1500 } });
  const box = await wnd(500);
  if (box) problems.push(`a box opened on OK: ${box.text ?? ''}`);
  const opened = (await shop()).open;
  if (!opened) problems.push('the shop did not open');
  await h.shot({ pos: ['vendor-early-open'] });

  // 4. Cancel closes it at once
  await h.click({ pos: ['WIDC_CANCEL'], flags: { app: 402, wait: 1500 } });
  const box2 = await wnd(500);
  if (box2) problems.push(`a box opened on Cancel: ${box2.text ?? ''}`);
  const after = await shop();
  if (after.open) problems.push('the shop is still open after Cancel');
  if (await wnd(402)) problems.push('the window is still open after Cancel');

  return {
    verdict: problems.length ? 'FAIL' : 'PASS',
    registered: filled,
    priceShown: [...new Set(prices)],
    opened,
    closedAfterCancel: !after.open,
    problems,
  };
}
