// Teleport while the character is walking (W held) and see whether the server ends up elsewhere. Repeats N times.
export default async function (h, { pos }) {
  const n = Number(pos[0] ?? 10);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  await h.login();
  const res = [];
  for (let i = 0; i < n; i++) {
    const [ax, az] = i % 2 ? [7128, 3333] : [6968, 3328];
    await h.page.keyboard.down('KeyW');
    await sleep(400 + (i % 5) * 120);
    await h.gm({ pos: ['teleport', '1', String(ax), String(az)] });
    await sleep(150 + (i % 3) * 100);
    await h.page.keyboard.up('KeyW');
    await sleep(2500);
    const d = Math.round(await h.desync());
    const sent = await h.page.evaluate(() => window.__flyffDebug.test.sentLog(12).map((s) => s.case));
    res.push({ i, drift: d });
    if (d > 5) h.log(`desync ${d} m`, sent);
    // resync
    await h.page.keyboard.down('KeyS');
    await sleep(200);
    await h.page.keyboard.up('KeyS');
    await sleep(600);
  }
  return { desyncs: res.filter((r) => r.drift > 5).length, of: n, res };
}
