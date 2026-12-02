// Durability in the client (v6 profile): the attack the character window shows, the tooltip line, the smith's menu and the repair window. The rules
// themselves are the bot test `tests/tests/v6_durability.rs`. VSixTest; it gets a Wooden Sword.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario durability-v6
const SWORD = 21;
const R_WEAPON = 10;
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const inv = () => h.page.evaluate(() => window.__flyffDebug.features.inventory());
  const item = (objId) =>
    h.page.evaluate((id) => {
      const it = window.__flyffDebug.agent.store('inventory').container.items[id];
      return it ? { hitPoint: it.hitPoint, repairNumber: it.repairNumber, extra: it.extra } : null;
    }, objId);
  const attack = () => h.page.evaluate(() => window.__flyffDebug.agent.store('self').derived?.attackMax ?? null);
  const gold = () => h.page.evaluate(() => Number(window.__flyffDebug.agent.store('self').gold));
  const repair = () => h.page.evaluate(() => window.__flyffDebug.features.repairWindow());

  await h.login();
  if ((await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name)) !== 'VSixTest') throw new Error('VSixTest only');
  await h.arm();
  const weapon = (await inv()).equip.find((x) => x.part === R_WEAPON);
  check(weapon?.itemId === SWORD, `the Wooden Sword is worn (${JSON.stringify(weapon)})`);

  // 1: the stats follow
  await h.gm({ pos: ['durability', '100'] });
  await sleep(600);
  const full = await attack();
  await h.gm({ pos: ['durability', '40'] });
  await sleep(600);
  const at40 = await attack();
  check(at40 < full, `the shown attack falls with the durability (${full} -> ${at40})`);

  // 2: the smith and his menu
  await h.applet({ pos: ['APP_INVENTORY'] });
  await h.goto({ pos: ['Boboko'], flags: {} });
  await h.settle();
  const npc = (await h.near({ pos: ['Boboko'], flags: {} }))[0];
  const p = npc.screen.click;
  await h.page.mouse.click(p[0] ?? p.x, p[1] ?? p.y);
  await sleep(1200);
  check(await h.page.evaluate(() => window.__flyffDebug.features.npcMenu().popupOpen), 'the smith opens a menu (Dialog, Trade, Repair: shot durability-menu)');
  await h.shot({ pos: ['durability-menu'] });
  await h.page.keyboard.press('Escape');
  await h.page.evaluate((id) => window.__flyffDebug.features.npcMenuRun(14, id), npc.id); // MMI_REPAIR
  await sleep(700);
  check((await repair()) !== null, 'the repair window opens');

  // 3: what he refuses
  check((await h.page.evaluate((id) => window.__flyffDebug.features.repairPlace(0, id), weapon.objId)) === false, 'a worn item is refused');
  const spare = (await inv()).bag.find((x) => x.itemId === SWORD);
  if (spare) check((await h.page.evaluate((id) => window.__flyffDebug.features.repairPlace(0, id), spare.objId)) === false, 'an item at 100 % is refused');
  await h.shot({ pos: ['durability-refused'] });

  // 4: by hand: the sword comes off (double click on its slot), its tooltip, the drag into the list, Ok
  const at = await h.page.evaluate(() => {
    const w = [...document.querySelectorAll('.wnd')].find((x) => /^Inventory/.test(x.textContent));
    const b = w.getBoundingClientRect();
    return { x: b.x, y: b.y };
  });
  const list = await h.page.evaluate(() => {
    const w = [...document.querySelectorAll('.wnd')].find((x) => /Repair List/.test(x.textContent));
    const b = w.getBoundingClientRect();
    return { x: b.x, y: b.y };
  });
  await h.page.mouse.dblclick(at.x + 32, at.y + 47);
  await sleep(600);
  const bag = (await inv()).bag.find((x) => x.objId === weapon.objId);
  check(bag !== undefined, 'the sword is in the bag');
  const cell = { x: at.x + 33 + (bag.slot % 6) * 32, y: at.y + 287 + Math.floor(bag.slot / 6) * 32 };
  await h.page.mouse.move(cell.x, cell.y);
  await h.page.mouse.move(cell.x + 2, cell.y + 2);
  await sleep(500);
  const tip = JSON.stringify(await h.page.evaluate(() => window.__flyffDebug.features.tooltip().text));
  check(/Durability: 40%/.test(tip), `the tooltip has the durability (${tip})`);
  await h.shot({ pos: ['durability-tooltip'] });
  const before = await gold();
  await h.page.mouse.down();
  await h.page.mouse.move(cell.x - 40, cell.y - 40, { steps: 4 });
  await h.page.mouse.move(list.x + 45, list.y + 80, { steps: 8 });
  await h.page.mouse.up();
  await sleep(400);
  const w = await repair();
  check(w?.items[0] === weapon.objId && w.cost === '60', `the list has it for 60 penya (${JSON.stringify(w)})`);
  await h.shot({ pos: ['durability-repair'] });
  await h.click({ pos: ['WIDC_OK'], flags: { app: String(276), wait: 600 } });
  const now = await item(weapon.objId);
  check(now.hitPoint === 7_200_000 && now.repairNumber === 60 && now.extra === 0, `repaired and free again (${JSON.stringify(now)})`);
  check(before - (await gold()) === 60, `60 penya paid (${before - (await gold())})`);
  check((await repair()).items.length === 0, 'the list is empty again');
  await h.shot({ pos: ['durability-done'] });
  await h.relog();
  await h.arm();
  if (problems.length) throw new Error(problems.join('; '));
  return { verdict: 'ok' };
}
