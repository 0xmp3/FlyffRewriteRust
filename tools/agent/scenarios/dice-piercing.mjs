// Piercing with Power Dice 8 / 10 on the v6 profile (`gameplay.game_version` < 8; flyff_rules::item::dice), through the real
// piercing window (APP_PIERCING, the NPC menu MMI_PIERCING): the item, the die and the optional Scroll of GProtect go into the
// three slots like drops from the bag, then OK and the confirm box's OK send PiercingSize.
//
//   FLYFF_URL=http://127.0.0.1:5174 FLYFF_AGENT_PORT=5299 FLYFF_AGENT_ACCOUNT_FILE=../.dev-v6/test-account.txt \
//     node tools/agent/harness.mjs scenario dice-piercing [--attempts 40]
//
// Checks: the window takes a suit only (a sword is refused), Die 8 / 10 only (Die 4 is refused), no fifth socket; the price
// shown is dwItemRare x (200 + (size + 1) x 200) and is what the server takes; every result (a success adds a socket, a
// failure destroys the suit unless a scroll was given, the die and the scroll are always used up).
// Result: { verdict, rule, tally, costs, attempts: [...], problems }.
const COTTON_SUIT = 502; // II_ARM_M_VAG_SUIT01
const WOODEN_SWORD = 21;
const DIE4 = 3229;
const DIE8 = 3231;
const DIE10 = 3232;
const PIEPROT = 10465; // Scroll of GProtect
const MMI_PIERCING = 23;

export default async function (h, { flags = {} }) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...words) => {
    await h.gm({ pos: words.map(String) });
    await sleep(400);
  };
  const bag = () =>
    ev(() => {
      const d = window.__flyffDebug;
      const items = d.agent.store('inventory').container.items.filter(Boolean);
      return d.features.inventory().bag.map((b) => {
        const it = items.find((x) => x.objId === b.objId);
        return { slot: b.slot, objId: b.objId, itemId: b.itemId, num: b.num, sockets: it?.cards.length ?? 0 };
      });
    });
  const gold = () => ev(() => window.__flyffDebug.features.inventory().gold);
  const count = async (itemId) => (await bag()).filter((b) => b.itemId === itemId).reduce((n, b) => n + b.num, 0);
  const find = async (objId) => (await bag()).find((b) => b.objId === objId) ?? null;
  const first = async (itemId) => (await bag()).find((b) => b.itemId === itemId) ?? null;
  const win = () => ev(() => window.__flyffDebug.features.piercingWindow());
  // the menu refuses a second window while one is open; an open window is reused (a new item in slot 0 clears the others)
  const open = async () => {
    if ((await win()).open) return true;
    await ev((m) => window.__flyffDebug.features.npcMenuRun(m, 0), MMI_PIERCING);
    await sleep(300);
    return (await win()).open;
  };
  const place = (slot, objId) => ev(([s, o]) => window.__flyffDebug.features.piercingPlace(s, o), [slot, objId]);
  const problems = [];

  const freshSuit = async () => {
    const had = new Set((await bag()).map((b) => b.objId));
    await gm('createitem', COTTON_SUIT, 1);
    await sleep(600);
    const it = (await bag()).find((b) => b.itemId === COTTON_SUIT && !had.has(b.objId));
    if (!it) throw new Error('no fresh Cotton Suit');
    return it.objId;
  };
  const ensure = async (itemId, n) => {
    if ((await count(itemId)) < 1) {
      await gm('createitem', itemId, n);
      await sleep(600);
    }
  };

  /** One attempt through the window: returns the suit before and after, the cost shown, the gold taken and what was used. */
  const pierce = async (suit, die, withScroll) => {
    await ensure(die, 20);
    if (withScroll) await ensure(PIEPROT, 5);
    if (!(await open())) throw new Error('the piercing window did not open');
    const before = await find(suit);
    const dieIt = await first(die);
    const scroll = withScroll ? await first(PIEPROT) : null;
    const placed = [await place(0, suit), await place(1, dieIt.objId), scroll ? await place(2, scroll.objId) : null];
    const shown = (await win()).cost;
    const g0 = await gold();
    const dice0 = await count(die);
    const scroll0 = await count(PIEPROT);
    const ok = await ev(() => window.__flyffDebug.features.piercingOk());
    await sleep(1500);
    const after = await find(suit);
    return {
      placed,
      ok,
      before,
      after,
      shown: Number(shown),
      taken: g0 - (await gold()),
      dieUsed: dice0 - (await count(die)),
      scrollUsed: scroll0 - (await count(PIEPROT)),
      windowOpen: (await win()).open,
    };
  };

  // ---- setup ---------------------------------------------------------------------------------------------------------
  await h.login();
  await gm('InvenClear');
  await sleep(800);
  // KNOWN BUG (client, any version): after /InvenClear the first created item gets object id 0, invisible in the bag. A filler.
  await gm('createitem', 3207, 1);
  await sleep(500);
  await gm('getgold', 50_000_000);
  for (const [id, n] of [[DIE8, 40], [DIE10, 40], [PIEPROT, 10], [DIE4, 2], [WOODEN_SWORD, 1]]) await gm('createitem', id, n);
  await sleep(800);

  // ---- the window's rules --------------------------------------------------------------------------------------------
  const rule = {};
  let suit = await freshSuit();
  {
    if (!(await open())) throw new Error('the piercing window did not open');
    const sword = await first(WOODEN_SWORD);
    rule.swordRefused = !(await place(0, sword.objId));
    rule.suitTaken = await place(0, suit);
    rule.die4Refused = !(await place(1, (await first(DIE4)).objId));
    rule.die8Taken = await place(1, (await first(DIE8)).objId);
    rule.costShown = Number((await win()).cost);
    if (!rule.swordRefused) problems.push('a sword was accepted (a suit only before v9)');
    if (!rule.suitTaken) problems.push('the suit was refused');
    if (!rule.die4Refused) problems.push('Die 4 was accepted as a piercing die');
    if (!rule.die8Taken) problems.push('Die 8 was refused');
    // the window stays open: the first attempt below reuses it
  }

  // ---- attempts ------------------------------------------------------------------------------------------------------
  const attempts = [];
  const costs = {}; // size -> shown cost (one rarity, so the price per size must follow the formula)
  const tally = { success: 0, destroyed: 0, protectedKept: 0, full: 0 };
  const total = Number(flags.attempts ?? 40);
  let first4 = true;
  for (let i = 0; i < total; i++) {
    if (!(await find(suit))) suit = await freshSuit();
    const size = (await find(suit)).sockets;
    if (size >= 4) {
      // no fifth socket: the window refuses the full suit
      if (first4) {
        await open();
        rule.fullRefused = !(await place(0, suit));
        if (!rule.fullRefused) problems.push('a suit with 4 sockets was accepted');
        first4 = false;
      }
      tally.full++;
      suit = await freshSuit();
      continue;
    }
    const die = i % 2 ? DIE10 : DIE8;
    const withScroll = i % 4 === 3;
    const r = await pierce(suit, die, withScroll);
    const sAfter = r.after?.sockets ?? null;
    let what;
    if (sAfter === size + 1) {
      what = 'success';
      tally.success++;
    } else if (sAfter === null) {
      what = 'destroyed';
      tally.destroyed++;
      if (withScroll) problems.push(`attempt ${i}: destroyed although a scroll was given`);
    } else if (sAfter === size) {
      what = 'failed, kept';
      tally.protectedKept++;
      if (!withScroll) problems.push(`attempt ${i}: failed and kept without a scroll`);
    } else {
      what = `unexpected ${size} -> ${sAfter}`;
      problems.push(`attempt ${i}: ${what}`);
    }
    if (!r.placed[0] || !r.placed[1] || (withScroll && !r.placed[2])) problems.push(`attempt ${i}: a slot refused its item ${JSON.stringify(r.placed)}`);
    if (r.taken !== r.shown) problems.push(`attempt ${i}: the window showed ${r.shown} but ${r.taken} was taken`);
    if (r.dieUsed !== 1) problems.push(`attempt ${i}: ${r.dieUsed} dice used`);
    if (withScroll && r.scrollUsed !== 1) problems.push(`attempt ${i}: ${r.scrollUsed} scrolls used`);
    if (r.windowOpen) problems.push(`attempt ${i}: the window stayed open after OK`);
    costs[size] ??= r.shown;
    if (costs[size] !== r.shown) problems.push(`attempt ${i}: cost at size ${size} was ${r.shown}, before ${costs[size]}`);
    attempts.push({ die: die === DIE8 ? 8 : 10, size, scroll: withScroll, result: what, cost: r.shown });
    h.log(`attempt ${i + 1}`, attempts.at(-1));
  }
  // the price is rare x (200 + (size + 1) x 200): cost / (2 + size) must be one value (rare x 200)
  const perUnit = Object.entries(costs).map(([s, c]) => c / (2 + Number(s)));
  if (new Set(perUnit).size > 1) problems.push(`the price does not follow the formula: ${JSON.stringify(costs)}`);

  const sawAll = tally.success > 0 && tally.destroyed > 0 && tally.protectedKept > 0;
  return {
    verdict: problems.length ? 'fail' : sawAll ? 'pass' : 'pass (not every outcome seen; raise --attempts)',
    rule,
    tally,
    costs,
    rarity: perUnit[0] ? perUnit[0] / 200 : null,
    problems,
    attempts,
  };
}
