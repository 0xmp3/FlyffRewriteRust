// The render options of the options store reach the running renderer (no reload): object range, object detail, terrain
// view each change what is drawn in Flarine. (Shadow: the web renderer has only the blob shadows of Low; High/Middle shadow
// maps are not implemented, so that switch is not measured here.) Prints the draw counters of every setting; fails when one of
// them changes nothing. Restores the Medium values at the end.
export default async function (h) {
  await h.login();
  await h.gm({ pos: ['teleport', '1', '6968', '3328'] });
  await h.settle();
  await h.sleep(2000);

  const measure = async (path, value) => {
    if (path) await h.page.evaluate(([p, v]) => window.__flyffDebug.test.setOption(p, v), [path, value]);
    await h.sleep(2500);
    const r = await h.page.evaluate(() => window.__flyffDebug.render());
    return { draw: r.drawCalls, tris: r.triangles };
  };

  const base = await measure();
  h.log('medium', base);
  const changed = [];
  for (const [path, values] of [
    ['render.objectDistant', [2, 0]],
    ['render.objectDetail', [2, 0]],
    ['render.terrainView', [2, 0]],
  ]) {
    const rows = {};
    for (const v of values) rows[v] = await measure(path, v);
    const medium = 1;
    rows[medium] = await measure(path, medium);
    h.log(path, rows);
    const differs = values.some((v) => rows[v].tris !== rows[medium].tris || rows[v].draw !== rows[medium].draw);
    if (!differs) changed.push(path);
  }
  if (changed.length) throw new Error(`no visible effect from: ${changed.join(', ')}`);

  // the saved value is used when the page starts (no `?tier=` override)
  await h.page.evaluate(() => window.__flyffDebug.test.setOption('render.objectDistant', 2));
  await h.reload();
  await h.sleep(2500);
  const restarted = await h.page.evaluate(() => window.__flyffDebug.render());
  await h.page.evaluate(() => window.__flyffDebug.test.setOption('render.objectDistant', 1));
  const lowRow = (await measure('render.objectDistant', 2)).draw;
  await measure('render.objectDistant', 1);
  h.log('after reload with Low saved', { draw: restarted.drawCalls, liveLow: lowRow });
  if (Math.abs(restarted.drawCalls - lowRow) > 15) throw new Error(`start ignored the saved Low object range (${restarted.drawCalls} draws, Low gives ${lowRow})`);
  return 'every render option changed the frame live, and the saved value is used at start';
}
