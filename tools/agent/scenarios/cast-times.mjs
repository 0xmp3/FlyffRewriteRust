// The cast time of a buff in the real client (gameplay.v5_cast_times: on in the v6 profile): how long the client plays the cast, when the effect
// comes, and whether a casting bar is there. Rebuilds the character as a Ringmaster of level 60.
//
//   node tools/agent/harness.mjs scenario cast-times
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
  await gm('RemoveBuff');
  await sleep(1000);
  const table = (await ev(() => window.__flyffDebug.combat.skills())).table;
  const slot = table.findIndex((s) => s.skill === HEAP_UP);
  if (slot < 0) throw new Error('Heap Up is not in the skill table');
  const self = await ev(() => window.__flyffDebug.agent.store('self').objId);
  const cast = ev(
    async ({ slot, self }) => {
      const d = window.__flyffDebug;
      const hits = d.combat.skills().stats.hits;
      const seq = d.agent.seq();
      const t0 = performance.now();
      const at = {};
      d.features.skillUse(slot, self);
      while (performance.now() - t0 < 4000) {
        await new Promise((r) => requestAnimationFrame(r));
        const ms = Math.round(performance.now() - t0);
        const got = d.agent.events(seq).filter((e) => e.kind === 'recv').map((e) => e.text);
        if (at.start === undefined && got.some((t) => t.startsWith('useSkillNtf'))) at.start = ms;
        if (at.clientHit === undefined && d.combat.skills().stats.hits > hits) at.clientHit = ms;
        if (at.serverEffect === undefined && got.some((t) => t.startsWith('setSkillState'))) at.serverEffect = ms;
      }
      return at;
    },
    { slot, self },
  );
  await sleep(600);
  await h.shot({ pos: ['cast-times'] });
  const out = await cast;
  const apart = Math.abs(out.clientHit - out.serverEffect);
  if (!(out.clientHit > out.start) || apart > 250) throw new Error(`client and server disagree: ${JSON.stringify(out)}`);
  h.log('cast', out);
  return out;
}
