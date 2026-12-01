// The power-dice upgrades of the v6 profile (`gameplay.game_version` < 8; flyff_rules::item::dice), through the real
// client flow: double click the die or card (arms the upgrade cursor), press the target item, wait for the send.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario dice-upgrade [--attempts 40]
//
// Checks: the die rule (Die 6 refused at +0, Die 4 at +5, Die 12 always), every result (a success adds +1, a failure
// below +3 keeps the level, a failure from +3 destroys the item), the element cards (Touch for a new fire element,
// Flame refused below level 5, a water card refused on fire). A refusal leaves the die in the bag.
// Result: { verdict, rule, attempts: [...], tally, element, problems }.
const WOODEN_SWORD = 21;
const DIE4 = 3229;
const DIE6 = 3230;
const DIE12 = 3233;
const TOUCH = 3205; // fire, low card
const FLAME = 3206; // fire, high card
const LAKE = 3210; // water, low card

export default async function (h, { flags = {} }) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...words) => {
    await h.gm({ pos: words.map(String) });
    await sleep(400);
  };
  // the bag slots come from the inventory probe (the store's item array is indexed by object id, not by slot); the
  // upgrade levels from the store's items
  const bag = () =>
    ev(() => {
      const d = window.__flyffDebug;
      const items = d.agent.store('inventory').container.items.filter(Boolean);
      return d.features.inventory().bag.map((b) => {
        const it = items.find((x) => x.objId === b.objId);
        return { slot: b.slot, objId: b.objId, itemId: b.itemId, num: b.num, ao: it?.abilityOption, ir: it?.itemResist, rao: it?.resistAbilityOption };
      });
    });
  const count = async (itemId) => (await bag()).filter((b) => b.itemId === itemId).reduce((n, b) => n + b.num, 0);
  const find = async (objId) => (await bag()).find((b) => b.objId === objId) ?? null;
  const problems = [];

  /** One upgrade through the client: arm `materialId`, press the item `objId`; returns the item before and after. */
  const upgrade = async (materialId, objId) => {
    if ((await count(materialId)) < 1) {
      await gm('createitem', materialId, 10);
      await sleep(600);
    }
    const before = await find(objId);
    const dieBefore = await count(materialId);
    const mat = (await bag()).find((b) => b.itemId === materialId);
    if (!mat || !before) throw new Error(`upgrade: no ${!mat ? `material ${materialId}` : `item ${objId}`}`);
    await ev((s) => window.__flyffDebug.features.inventoryUse(s), mat.slot);
    await sleep(250);
    const pressed = await ev((s) => window.__flyffDebug.features.inventoryPress(s), before.slot);
    // the client waits enchant_time_s (1 s) before it sends; then the server answers
    await sleep(2200);
    const after = await find(objId);
    const used = dieBefore - (await count(materialId));
    return { pressed, before, after, used };
  };
  const freshSword = async () => {
    const had = new Set((await bag()).map((b) => b.objId));
    await gm('createitem', WOODEN_SWORD, 1);
    await sleep(600);
    const it = (await bag()).find((b) => b.itemId === WOODEN_SWORD && !had.has(b.objId));
    if (!it) throw new Error('no fresh Wooden Sword');
    return it.objId;
  };

  // ---- setup ---------------------------------------------------------------------------------------------------------
  await h.login();
  await gm('InvenClear');
  await sleep(800);
  // KNOWN BUG (client, any version): after /InvenClear the first created item gets object id 0, which the client keeps
  // but shows in no bag slot (objIndex[0] = -1), so it cannot be used. A filler takes id 0.
  await gm('createitem', 3207, 1); // Magma Card: never used here (a used item would stack onto the invisible entry)
  await sleep(500);
  for (const [id, n] of [[DIE4, 40], [DIE6, 20], [DIE12, 10], [TOUCH, 10], [FLAME, 3], [LAKE, 3]]) await gm('createitem', id, n);
  await sleep(800);

  // ---- the die rule --------------------------------------------------------------------------------------------------
  const rule = {};
  let sword = await freshSword();
  {
    const r = await upgrade(DIE6, sword);
    rule.die6At0 = { refused: r.used === 0 && r.after?.ao === 0, used: r.used, ao: r.after?.ao };
    if (!rule.die6At0.refused) problems.push('Die 6 was not refused at +0');
  }

  // ---- general refine: attempts with Die 4 (Die 6 from +5, Die 12 now and then) ------------------------------------------
  const attempts = [];
  const tally = { success: 0, keptBelow3: 0, destroyedFrom3: 0, refused: 0 };
  const total = Number(flags.attempts ?? 40);
  for (let i = 0; i < total; i++) {
    const cur = await find(sword);
    if (!cur) sword = await freshSword();
    const ao = (await find(sword)).ao;
    if (ao >= 10) {
      sword = await freshSword();
      continue;
    }
    const die = i % 7 === 6 ? DIE12 : ao <= 4 ? DIE4 : DIE6;
    const r = await upgrade(die, sword);
    const after = r.after?.ao ?? null;
    let what;
    if (r.used === 0) {
      what = 'refused';
      tally.refused++;
      problems.push(`attempt ${i}: die ${die} at +${ao} refused (should fit)`);
    } else if (after === ao + 1) {
      what = 'success';
      tally.success++;
    } else if (after === null) {
      what = 'destroyed';
      if (ao >= 3) tally.destroyedFrom3++;
      else problems.push(`attempt ${i}: destroyed at +${ao} (below +3)`);
    } else if (after === ao) {
      what = 'failed, kept';
      if (ao < 3) tally.keptBelow3++;
      else problems.push(`attempt ${i}: failed at +${ao} and kept without protection`);
    } else {
      what = `unexpected +${after}`;
      problems.push(`attempt ${i}: +${ao} became +${after}`);
    }
    attempts.push({ die, from: ao, result: what });
    h.log(`attempt ${i + 1}`, { die, from: ao, result: what });
  }

  // Die 4 must be refused from +5: build one up with Die 12 where needed, then try Die 4 once
  {
    let s = null;
    for (let tries = 0; tries < 8 && !s; tries++) {
      const id = await freshSword();
      let ok = true;
      for (let lv = 0; lv < 5 && ok; lv++) {
        const r = await upgrade(DIE12, id);
        ok = r.after?.ao === lv + 1;
      }
      if (ok) s = id;
    }
    if (s) {
      const r = await upgrade(DIE4, s);
      rule.die4At5 = { refused: r.used === 0 && r.after?.ao === 5 };
      if (!rule.die4At5.refused) problems.push('Die 4 was not refused at +5');
    } else rule.die4At5 = { skipped: 'no sword reached +5 with Die 12' };
  }

  // ---- element cards -------------------------------------------------------------------------------------------------
  const element = {};
  {
    const id = await freshSword();
    const flame = await upgrade(FLAME, id);
    element.flameAt0 = { refused: flame.used === 0 };
    if (!element.flameAt0.refused) problems.push('Flame card was not refused at element level 0');
    let touch = null;
    for (let t = 0; t < 4 && !(touch && touch.after?.rao === 1); t++) touch = await upgrade(TOUCH, id);
    element.touchAt0 = { ir: touch.after?.ir, rao: touch.after?.rao, ok: touch.after?.ir === 1 && touch.after?.rao === 1 };
    if (!element.touchAt0.ok) problems.push(`Touch card did not give fire 1 (ir ${touch.after?.ir}, rao ${touch.after?.rao})`);
    const lake = await upgrade(LAKE, id);
    element.lakeOnFire = { refused: lake.used === 0 };
    if (!element.lakeOnFire.refused) problems.push('a water card was not refused on a fire weapon');
  }

  const sawAll = tally.success > 0 && tally.keptBelow3 + tally.destroyedFrom3 > 0;
  return {
    verdict: problems.length ? 'fail' : sawAll ? 'pass' : 'pass (not every outcome seen; raise --attempts)',
    rule,
    tally,
    element,
    problems,
    attempts,
  };
}
