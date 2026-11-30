// The job-change runner's pattern: hunt (aroundkill + loot) at a monster spawn, then teleport to an NPC; reports the
// drift and the server's object state (admin API) whenever server and client disagree by more than 5 m.
export default async function (h, { pos }) {
  const n = Number(pos[0] ?? 6);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const gm = (...w) => h.gm({ pos: w.map(String) });
  await h.login();
  await gm('undying');
  await gm('onekill');
  const out = [];
  for (let i = 0; i < n; i++) {
    await h.goto({ pos: ['505'], flags: { kind: 'monster', offset: 3 } }).catch(() => {});
    await gm('aroundkill');
    await sleep(1500);
    const loot = await h.loot({ flags: { range: 30 } });
    const me = await h.page.evaluate(() => window.__flyffDebug.self());
    const before = await h.adminObject(me.objId);
    await gm('teleport', 1, 3781, 4481);
    const drifts = [];
    for (let t = 0; t < 4; t++) {
      await sleep(1000);
      drifts.push(Math.round(await h.desync()));
    }
    const after = await h.adminObject(me.objId);
    const row = { i, loot: { taken: loot.taken.length, left: loot.left.length }, drifts };
    if (Math.max(...drifts) > 5) Object.assign(row, { before, after, sent: await h.page.evaluate(() => window.__flyffDebug.test.sentLog(8).map((m) => m.case)) });
    out.push(row);
    h.log(`round ${i}`, row);
  }
  return out;
}
