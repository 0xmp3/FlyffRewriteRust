// Durability on V15 with the v6 switch (`gameplay.v6_durability`): the attack the character window shows, the tooltip line in
// V15's inventory, the smith's menu (MMI_REPAIR added by `flyff_data::v6_wear`) and the repair window. The rules themselves are
// the bot test `tests/tests/v6_durability.rs` (with FLYFF_BOT_PROFILE=v15 FLYFF_V6_PRESET=1). AgentOne; it gets a Wooden Sword.
//
//   node tools/agent/harness.mjs scenario durability-v15      (a V15 server with gameplay.v6_durability on)
const MMI_REPAIR = 14;
const R_WEAPON = 10;
export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? "ok" : "FAIL"}: ${what}`);
  };
  const inv = () =>
    h.page.evaluate(() => window.__flyffDebug.features.inventory());
  const attack = () =>
    h.page.evaluate(
      () => window.__flyffDebug.agent.store("self").derived?.attackMax ?? null,
    );
  const repair = () =>
    h.page.evaluate(() => window.__flyffDebug.features.repairWindow());

  await h.login();
  await h.arm();
  const weapon = (await inv()).equip.find((x) => x.part === R_WEAPON);
  check(weapon !== undefined, `a weapon is worn (${JSON.stringify(weapon)})`);

  // 1: the stats follow
  await h.gm({ pos: ["durability", "100"] });
  await sleep(600);
  const full = await attack();
  await h.gm({ pos: ["durability", "40"] });
  await sleep(600);
  const at40 = await attack();
  check(
    at40 < full,
    `the shown attack falls with the durability (${full} -> ${at40})`,
  );

  // 2: the tooltip line, on the weapon slot of V15's inventory
  await h.applet({ pos: ["APP_INVENTORY"] });
  await sleep(800);
  // V15's inventory: the hand slots are the top of the left column (measured on a shot: 28 / 42 and 28 / 90 from the corner)
  const at = await h.page.evaluate(() => {
    const w = [...document.querySelectorAll(".wnd")].find((x) =>
      /^Inventory/.test(x.textContent),
    );
    const b = w?.getBoundingClientRect();
    return b ? { x: b.x, y: b.y } : null;
  });
  let tip = "";
  for (const [dx, dy] of [
    [28, 42],
    [28, 90],
  ]) {
    if (!at) break;
    await h.page.mouse.move(at.x + dx, at.y + dy);
    await h.page.mouse.move(at.x + dx + 2, at.y + dy + 2);
    await sleep(600);
    tip = JSON.stringify(
      await h.page.evaluate(() => window.__flyffDebug.features.tooltip().text),
    );
    if (/Durability/.test(tip)) break;
  }
  check(/Durability: 40%/.test(tip), `the tooltip has the durability (${tip})`);
  await h.shot({ pos: ["durability-v15-inventory"] });

  // 3: the smith and his menu
  await h.goto({ pos: ["Boboko"], flags: {} });
  await h.settle();
  const near = await h.near({ pos: ["Boboko"], flags: {} });
  log(`near: ${JSON.stringify(near.map((n) => [n.name, n.dist]))}`);
  const npc = near.find((n) => /Boboko$/.test(n.name ?? "")) ?? near[0];
  // Boboku (weapons) stands in front of Boboko in V15's Flaris: a screen click lands on him, so the click goes by id
  await h.page.evaluate(
    (id) => window.__flyffDebug.features.npcMenuClick(id),
    npc.id,
  );
  await sleep(1200);
  check(
    await h.page.evaluate(
      () => window.__flyffDebug.features.npcMenu().popupOpen,
    ),
    "the smith opens a menu with Repair (shot durability-v15-menu)",
  );
  await h.shot({ pos: ["durability-v15-menu"] });
  await h.page.evaluate(
    ([m, id]) => window.__flyffDebug.features.npcMenuRun(m, id),
    [MMI_REPAIR, npc.id],
  );
  await sleep(700);
  check((await repair()) !== null, "the repair window opens");
  check(
    (await h.page.evaluate(
      (id) => window.__flyffDebug.features.repairPlace(0, id),
      weapon.objId,
    )) === false,
    "a worn item is refused",
  );
  await h.shot({ pos: ["durability-v15-repair"] });

  await h.gm({ pos: ["durability", "100"] });
  await h.relog();
  if (problems.length) throw new Error(problems.join("; "));
  return { verdict: "ok" };
}
