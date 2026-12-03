// A selected monster, then a double click on it, with a wand in hand: before v11 the auto-attack starts and goes on until it dies
// (V15 WndWorld.cpp:7249-7262 `#else`; the user's report of 2026-12-04 after review part 6: one hit, then it stopped). The marker:
// white while only selected, red while attacking (`RenderSelectObj`, V15 :3108-3112, v5 :1408). v6 profile, VSixTest only.
const MI_AIBATT1 = 20; // Small Aibatt
const II_WEA_WAN_GLASS = 230;
const R_WEAPON = 10; // PARTS_RWEAPON
const PLACE = [6835, 3305];

export default async function (h) {
  const { sleep, log } = h;
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(600);
  };
  const inv = () => h.page.evaluate(() => window.__flyffDebug.features.inventory());
  const mine = async () => (await h.near({ flags: { n: 200 } })).filter((e) => e.kind !== 'ctrl' && e.prop === MI_AIBATT1);
  const clean = async () => {
    for (const m of await mine()) await gm('rmvnpc', m.id);
  };
  const sample = () =>
    h.page.evaluate(() => {
      const t = window.__flyffDebug.input.targeting();
      return { aa: t.autoAttack, focus: t.focus, attacking: t.attacking ?? null };
    });

  await h.login();
  const name = await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name);
  if (name !== 'VSixTest') throw new Error('VSixTest only');
  await gm('level', 'magician', 20);
  // equips a bag item with a double click in the inventory (the item in the hand goes to the bag)
  const wear = async (itemId) => {
    await h.applet({ pos: ['APP_INVENTORY'] });
    await sleep(500);
    const it = (await inv()).bag.find((x) => x.itemId === itemId);
    if (!it) throw new Error(`item ${itemId} is not in the bag`);
    const at = await h.page.evaluate(() => {
      const b = [...document.querySelectorAll('.wnd')].find((x) => /^Inventory/.test(x.textContent)).getBoundingClientRect();
      return { x: b.x, y: b.y };
    });
    await h.page.mouse.dblclick(at.x + 33 + (it.slot % 6) * 32, at.y + 287 + Math.floor(it.slot / 6) * 32);
    await sleep(800);
    await h.page.keyboard.press('KeyI');
  };
  // the weapon of other scenarios goes back into the hand at the end (a wand is slow: pk-ctrl-hidden counts hits)
  const before = (await inv()).equip.find((x) => x.part === R_WEAPON)?.itemId ?? null;
  if (before !== II_WEA_WAN_GLASS) {
    if (!(await inv()).bag.some((x) => x.itemId === II_WEA_WAN_GLASS)) await gm('createitem', II_WEA_WAN_GLASS, 1);
    await wear(II_WEA_WAN_GLASS);
  }
  check((await inv()).equip.some((x) => x.part === R_WEAPON && x.itemId === II_WEA_WAN_GLASS), 'the Glass Wand is in the hand');

  await gm('teleport', 1, ...PLACE);
  await h.settle();
  await clean();
  await gm('teleport', 1, PLACE[0] + 3, PLACE[1] + 3);
  await gm('createnpc', MI_AIBATT1, 1, 0);
  await gm('teleport', 1, ...PLACE);
  await h.settle();
  await sleep(1200);
  const [a] = await mine();
  if (!a) throw new Error('no monster');

  // the user's way (2026-12-04): select the monster, look, then double-click it (where it is now: an Aibatt drifts)
  await h.pick({ pos: [a.id], flags: { turn: true } });
  await sleep(700);
  const sel = await sample();
  log('selected', sel);
  await h.shot({ pos: ['marker-selected'] });
  check(sel.focus === a.id && !sel.aa && sel.attacking === false, 'selected only: no attack, the marker is white');
  try {
    await h.pick({ pos: [a.id], flags: { attack: true } }); // its select press is a second click, then the double click
  } catch (e) {
    check(false, `the double click on the selected monster starts the auto-attack (${e.message})`);
  }
  const seen = [];
  let stopped = null;
  let white = 0;
  for (let i = 0; i < 100; i++) {
    await sleep(100);
    const s = await sample();
    const m = (await mine()).find((e) => e.id === a.id);
    const alive = m !== undefined && m.hp?.[0] !== 0;
    seen.push(`${s.aa ? 'A' : '-'}${s.attacking ? 'r' : 'w'}:${m?.hp?.[0] ?? 'x'}`);
    if (!alive) break;
    if (!s.aa && stopped === null) stopped = i;
    if (!s.attacking) white += 1;
    if (i === 5) await h.shot({ pos: ['marker-attacking'] });
  }
  log('samples (A = auto-attack, r/w = red/white marker : monster HP)', seen.join(' '));
  check(stopped === null, `the wand's double click attacks until the monster dies (stopped at sample ${stopped})`);
  check(white === 0, `the marker is red while attacking (${white} white samples)`);
  await clean();
  if (before !== null && before !== II_WEA_WAN_GLASS) await wear(before);
  log('the weapon before', before);
  await h.relog();
  return { verdict: problems.length ? 'problems' : 'pass', problems };
}
