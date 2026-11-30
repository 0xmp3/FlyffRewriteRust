// Reproduces the server/client position desync: start a movement the server drives (walk to an item, chase a
// monster, walk to an NPC, walk to a ground point), teleport away at once, stand still, and measure how far the server's
// position is from the client's (admin API vs probe) 1, 3 and 6 s later. A case "desyncs" when the drift passes 5 m.
//
//   node tools/agent/harness.mjs scenario desync-repro
const SPOT = [7128, 3333]; // Small Aibatts near Flaris
const AWAY = [6968, 3328]; // Flaris centre

export default async function (h) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const gm = (...w) => h.gm({ pos: w.map(String) });
  const tp = async ([x, z]) => {
    await gm('teleport', 1, x, z);
    await sleep(2500);
  };
  const measure = async () => {
    const out = [];
    for (const t of [1000, 2000, 3000]) {
      await sleep(t);
      out.push(Math.round(await h.desync()));
    }
    return out; // drift after 1, 3 and 6 s
  };
  await h.login();
  await gm('undying');
  const cases = {};

  const run = async (name, start) => {
    await tp(SPOT);
    await h.page.keyboard.press('Escape');
    const before = Math.round(await h.desync());
    const what = await start();
    await gm('teleport', 1, AWAY[0], AWAY[1]); // away, mid-movement
    const drift = await measure();
    cases[name] = { before, started: what, drift, desync: Math.max(...drift) > 5 };
    h.log(name, cases[name]);
    // resync for the next case: a step
    await h.page.keyboard.down('KeyW');
    await sleep(300);
    await h.page.keyboard.up('KeyW');
    await sleep(800);
  };

  await run('walk to a ground point', async () => {
    await h.page.mouse.click(640, 160);
    await sleep(300);
    return 'clicked the ground ahead';
  });
  await run('chase a monster (attack)', async () => {
    await gm('noonekill');
    const m = (await h.near({ flags: { kind: 'monster', n: 30 } })).filter((e) => e.screen && e.dist > 8)[0];
    if (!m) return 'no monster on screen';
    await h.pick({ pos: [m.id], flags: { attack: true } }).catch(() => {});
    await sleep(300);
    return `attacking ${m.name} at ${m.dist} m`;
  });
  await run('walk to an NPC (talk)', async () => {
    await tp([AWAY[0] + 25, AWAY[1]]); // an NPC some metres away in Flaris
    const n = (await h.near({ flags: { kind: 'npc', n: 30 } })).filter((e) => e.screen && e.dist > 8)[0];
    if (!n) return 'no NPC on screen';
    await h.pick({ pos: [n.id], flags: { talk: true } }).catch(() => {});
    await sleep(300);
    return `walking to ${n.name} at ${n.dist} m`;
  });
  await run('walk to a ground item', async () => {
    await gm('onekill');
    await gm('aroundkill');
    await sleep(2000);
    const it = (await h.near({ flags: { kind: 'item', n: 30 } })).filter((e) => e.screen && e.dist > 6)[0];
    if (!it) return 'no item on screen';
    const [x, y] = it.screen.click;
    await h.page.mouse.move(x, y);
    await sleep(100);
    await h.page.mouse.down();
    await sleep(150);
    await h.page.mouse.up();
    await sleep(300);
    return `walking to item ${it.prop} at ${it.dist} m`;
  });
  return cases;
}
