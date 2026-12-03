// A chaotic may hit a good guard (`MI_GUARDIAN`, `nChaotic` > 0), a normal may not; a karma below 0 is chaotic before v8
// (`IsAttackAbleNPC`; the client's half is `input/attackable.ts`, the server's `combat/hit_type.rs`). It runs only on VSixTest.
const MI_GUARDIAN = 667;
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
  const guards = async () => (await h.near({ flags: { n: 200 } })).filter((e) => e.kind !== 'ctrl' && e.prop === MI_GUARDIAN);
  const removeGuards = async () => {
    for (const g of await guards()) await gm('rmvnpc', g.id);
  };

  await h.login();
  if ((await h.page.evaluate(() => window.__flyffDebug.agent.store('self').name)) !== 'VSixTest') throw new Error('VSixTest only');
  await gm('undying');
  await gm('level', 'mercenary', 60);
  await gm('teleport', 1, ...PLACE);
  await h.settle();
  await removeGuards(); // left by a broken run
  const old = new Set((await guards()).map((e) => e.id));
  await gm('createnpc', MI_GUARDIAN, 1);
  // it stands where the character stands: step aside to see and click it
  await gm('teleport', 1, PLACE[0] + 4, PLACE[1] + 4);
  await h.settle();
  await sleep(1500);
  const id = (await guards()).find((e) => !old.has(e.id))?.id;
  const guard = async () => (await guards()).find((e) => e.id === id);
  // a refused attack throws or not (the auto-attack flag may be up for a moment): the guard's HP decide
  const attack = async () => {
    for (let i = 0; i < 8; i++) {
      try {
        await h.pick({ pos: [id], flags: { attack: true } });
        return;
      } catch (e) {
        const m = String(e.message ?? e);
        if (m.includes('no attack started')) return;
        await h.page.keyboard.down('ArrowLeft');
        await sleep(300);
        await h.page.keyboard.up('ArrowLeft');
      }
    }
    throw new Error('the guard could not be clicked');
  };
  for (const [karma, hits] of [[0, false], [-2050, true]]) {
    await gm('p_Param', 0, karma);
    const g = await guard();
    if (!g) {
      log('near', await h.near({ flags: { n: 20 } }));
      throw new Error('no guard in view');
    }
    await attack();
    await sleep(5000);
    const after = await guard();
    check((after?.hp?.[0] ?? 0) < g.hp[0] === hits, `karma ${karma}: the guard ${hits ? 'loses HP' : 'is spared'} (${g.hp[0]} -> ${after?.hp?.[0]})`);
  }
  await h.shot({ pos: ['guard-chaotic'] });
  await removeGuards();
  check((await guards()).length === 0, 'the guards are gone');
  await gm('p_Param', 0, 0);
  await h.relog();
  return { verdict: problems.length ? 'problems' : 'pass', problems };
}
