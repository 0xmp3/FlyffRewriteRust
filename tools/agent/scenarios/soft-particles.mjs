// Soft particles (custom graphics switch `render.softParticles`, `Documents/Flyff/notes/graphics.md` 3b): a buff effect at
// the feet, shot with the switch off and on at the same moment of the effect. Off: the effect's quads cut hard lines
// where they cross the ground; on: they fade out there. Rebuilds the character as a Ringmaster of level 60 (as cast-times).
//
//   node tools/agent/harness.mjs scenario soft-particles
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadGamedata } from '../gamedata.mjs';

const MAY_STICK = 180;

export default async function (h) {
  const gd = loadGamedata();
  const defines = JSON.parse(readFileSync(join(gd.dir, 'defines.json'), 'utf8'));
  const HEAP_UP = Number(defines.SI_ASS_CHEER_HEAPUP);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = (...w) => h.gm({ pos: w.map(String) });
  const inv = () => ev(() => window.__flyffDebug.features.inventory());
  await h.login();
  await gm('level', 'ringmaster', 60);
  await sleep(2000);
  await gm('createitem', MAY_STICK, 1);
  await sleep(500);
  const stick = (await inv()).bag.find((i) => i.itemId === MAY_STICK);
  if (!stick) throw new Error('no May Stick in the bag');
  await ev((slot) => window.__flyffDebug.features.inventoryUse(slot), stick.slot);
  await sleep(1000);
  for (const s of (await ev(() => window.__flyffDebug.features.skillTree())).skills) await gm('skilllevel', s.id, 5);
  const table = (await ev(() => window.__flyffDebug.combat.skills())).table;
  const slot = table.findIndex((s) => s.skill === HEAP_UP);
  if (slot < 0) throw new Error('Heap Up is not in the skill table');
  const self = await ev(() => window.__flyffDebug.agent.store('self').objId);
  await ev(() => {
    const t = window.__flyffDebug.test;
    t.setOption('render.tier', 'custom');
    t.setGameClock(21, 0);
  });
  const delay = Number(h.flags?.delay ?? 900);
  for (const on of [false, true, false, true]) {
    await gm('RemoveBuff');
    await ev((v) => window.__flyffDebug.test.setOption('render.softParticles', v), on);
    await sleep(1500);
    await ev(({ slot, self }) => window.__flyffDebug.features.skillUse(slot, self), { slot, self });
    await sleep(delay);
    await h.shot({ pos: [`soft-particles-${on ? 'on' : 'off'}`] });
    await sleep(3000);
  }
  await ev(() => window.__flyffDebug.test.setGameClock(null));
  h.log('done', { delay });
}
