// The swing streak (`CSwordForce`, `web/src/render/sfx/swordTrail.ts`) and the electricity beams (`CPartsBeam`, `sfx/elecBeam.ts`)
// on one sword: both must draw in the same frames. Until 2026-12-12 both passes were named `partsFx` and the beams replaced the
// streak in the pass list (seen in the browser 2026-12-08 before the beams came, never after). VSixTest swings a +N sword with
// electricity at a Lawolf; the scenario samples the streak's vertices and the draw calls of both passes during the fight
// and takes a shot mid-swing. v6 profile.
//
//   node tools/agent/harness.mjs scenario sword-trail [--upgrade 10] [--elem 3] [--elemlv 8] [--item 21]
const MI_LAWOLF1 = 36; // Lawolf: lives long enough for several swings
const WOODEN_SWORD = 21;
const R_WEAPON = 10; // PARTS_RWEAPON
const PLACE = [6835, 3305];

export default async function (h) {
  const { sleep, log } = h;
  const flags = h.flags ?? {};
  const item = Number(flags.item ?? WOODEN_SWORD);
  const monster = Number(flags.monster ?? MI_LAWOLF1);
  const problems = [];
  const check = (ok, what) => {
    if (!ok) problems.push(what);
    log(`${ok ? 'ok' : 'FAIL'}: ${what}`);
  };
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(600);
  };
  const inv = () => ev(() => window.__flyffDebug.features.inventory());
  const mine = async () => (await h.near({ flags: { n: 200 } })).filter((e) => e.kind !== 'ctrl' && e.prop === monster);
  const probe = () =>
    ev(() => {
      const r = window.__flyffDebug.render;
      const fx = r.sfx?.effects;
      return {
        trailLive: fx?.trails?.live ?? 0,
        trailVerts: fx?.trails?.vertices ?? 0,
        trailStats: fx?.trails
          ? {
              started: fx.trails.started,
              noPath: fx.trails.noPath,
              deferred: fx.trails.deferred,
              lateTicks: fx.trails.lateTicks,
              gaveUp: fx.trails.gaveUp,
            }
          : null,
        beamDraws: fx?.beams?.draws ?? 0,
        swordTrailDraws: r.drawCalls.swordTrail ?? 0,
        partsFxDraws: r.drawCalls.partsFx ?? 0,
        passes: r.passes?.() ?? null,
      };
    });

  await h.login();
  if ((await ev(() => window.__flyffDebug.agent.store('self').name)) !== 'VSixTest') throw new Error('VSixTest only');
  await gm('level', 'mercenary', Number(flags.level ?? 15));

  // a fresh sword with the asked +N and element, into the hand
  await gm('createitem', item, 1);
  const fresh = (await inv()).bag.filter((x) => x.itemId === item).at(-1);
  if (!fresh) throw new Error(`item ${item} is not in the bag`);
  await gm('ritem', fresh.objId, Number(flags.elem ?? 3), Number(flags.elemlv ?? 8), Number(flags.upgrade ?? 10));
  await ev((slot) => window.__flyffDebug.features.inventoryUse(slot), fresh.slot);
  await sleep(1200);
  check(
    (await inv()).equip.some((x) => x.part === R_WEAPON && x.itemId === item),
    `item ${item} is in the hand`,
  );

  await gm('teleport', 1, ...PLACE);
  await h.settle();
  for (const m of await mine()) await gm('rmvnpc', m.id);
  await gm('teleport', 1, PLACE[0] + 3, PLACE[1] + 3);
  await gm('createnpc', monster, 1, 0);
  await gm('teleport', 1, ...PLACE);
  await h.settle();
  await sleep(1200);
  const [a] = await mine();
  if (!a) throw new Error('no monster');
  await h.pick({ pos: [a.id], flags: { turn: true } });
  await sleep(500);
  await h.pick({ pos: [a.id], flags: { attack: true } });

  // sample every 50 ms through the fight; one shot while the streak is live
  let best = null;
  let shot = false;
  let maxTrail = 0;
  let maxBeam = 0;
  let maxVerts = 0;
  for (let i = 0; i < 300; i++) {
    await sleep(50);
    const p = await probe();
    maxTrail = Math.max(maxTrail, p.swordTrailDraws);
    maxBeam = Math.max(maxBeam, p.partsFxDraws);
    maxVerts = Math.max(maxVerts, p.trailVerts);
    if (p.trailVerts >= 120 && !shot) {
      await h.shot({ pos: ['sword-trail-swing'] });
      shot = true;
      best = p;
    }
    const m = (await mine()).find((e) => e.id === a.id);
    if (!m || m.hp?.[0] === 0) break;
  }
  const last = await probe();
  log('passes', last.passes);
  log('at the shot', best);
  log('max', {
    swordTrailDraws: maxTrail,
    partsFxDraws: maxBeam,
    trailVerts: maxVerts,
    trailStats: last.trailStats,
  });
  check(maxVerts > 0, 'the swings built streak vertices');
  check(
    last.trailStats?.noPath === 0 && last.trailStats?.gaveUp === 0,
    'every swing got its streak (a swing waits for its clip)',
  );
  check(maxTrail > 0, 'the swordTrail pass drew');
  check(maxBeam > 0, 'the partsFx pass drew the electricity beams');
  check(
    Array.isArray(last.passes) ? last.passes.includes('swordTrail') && last.passes.includes('partsFx') : true,
    'both passes are registered',
  );
  if (!shot) await h.shot({ pos: ['sword-trail-noswing'] });
  for (const m of await mine()) await gm('rmvnpc', m.id);
  log(problems.length ? `PROBLEMS: ${problems.length}` : 'all ok');
}
