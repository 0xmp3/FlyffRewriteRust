// Bloom (custom graphics switch `render.bloom`, `Documents/Flyff/notes/graphics.md` part 5): the Flaris plaza at night (the
// lamps' light parts glow) and a buff at the feet (the additive effect glows), each shot with the switch off and on, plus the
// noon plaza (nothing should glow: bloom comes from a mask, not from bright surfaces). Prints the glow's draw count and the
// GPU time. Needs the admin switch `features.graphics_upgrades` on (else the renderer forces every upgrade off).
//
//   node tools/agent/harness.mjs scenario bloom [--lamp 5] [--effect 5]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadGamedata } from '../gamedata.mjs';

const MAY_STICK = 180;
const PLAZA = [6968, 3329];

export default async function (h) {
  const gd = loadGamedata();
  const defines = JSON.parse(readFileSync(join(gd.dir, 'defines.json'), 'utf8'));
  const HEAP_UP = Number(defines.SI_ASS_CHEER_HEAPUP);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = (...w) => h.gm({ pos: w.map(String) });
  const set = (path, v) => ev(([p, x]) => window.__flyffDebug.test.setOption(p, x), [path, v]);
  const probe = () =>
    ev(() => {
      const r = window.__flyffDebug.render;
      return { bloom: r.options().bloom, glow: r.drawCalls.glow ?? 0, gpuMs: r.gpuMs };
    });
  await h.login();
  await gm('teleport', 1, ...PLAZA);
  await sleep(4000);
  await set('render.lampGlow', Number(h.flags?.lamp ?? 5));
  await set('render.effectGlow', Number(h.flags?.effect ?? 5));
  const pair = async (name) => {
    const out = {};
    for (const on of [false, true]) {
      await set('render.bloom', on);
      await sleep(1500);
      out[on ? 'on' : 'off'] = await probe();
      await h.shot({ pos: [`bloom-${name}-${on ? 'on' : 'off'}`] });
    }
    h.log(name, out);
  };
  await ev(() => window.__flyffDebug.test.setGameClock(22, 0));
  await sleep(2000);
  await pair('plaza-22');
  await ev(() => window.__flyffDebug.test.setGameClock(12, 0));
  await sleep(2000);
  await pair('plaza-12');

  // a buff at the feet, at dusk
  await gm('level', 'ringmaster', 60);
  await sleep(2000);
  await gm('createitem', MAY_STICK, 1);
  await sleep(500);
  const stick = (await ev(() => window.__flyffDebug.features.inventory())).bag.find(
    (i) => i.itemId === MAY_STICK,
  );
  if (stick) await ev((slot) => window.__flyffDebug.features.inventoryUse(slot), stick.slot);
  await sleep(1000);
  for (const s of (await ev(() => window.__flyffDebug.features.skillTree())).skills)
    await gm('skilllevel', s.id, 5);
  const table = (await ev(() => window.__flyffDebug.combat.skills())).table;
  const slot = table.findIndex((s) => s.skill === HEAP_UP);
  const self = await ev(() => window.__flyffDebug.agent.store('self').objId);
  await ev(() => window.__flyffDebug.test.setGameClock(19, 0));
  if (slot >= 0) {
    const out = {};
    for (const on of [false, true]) {
      await gm('RemoveBuff');
      await set('render.bloom', on);
      await sleep(1500);
      await ev(({ slot, self }) => window.__flyffDebug.features.skillUse(slot, self), { slot, self });
      await sleep(Number(h.flags?.delay ?? 900));
      out[on ? 'on' : 'off'] = await probe();
      await h.shot({ pos: [`bloom-spell-${on ? 'on' : 'off'}`] });
      await sleep(3000);
    }
    h.log('spell', out);
  } else h.log('spell', 'Heap Up is not in the skill table');
  await ev(() => window.__flyffDebug.test.setGameClock(null));
  h.log('done');
}
