// NPC structure lines read their names (`[General]`, not `[8]` or `[]`), after a login and after a page reload (resumed
// session, where the NPCs spawn before the `tables` bundle). Stands next to the Flarine shops.
export default async function (h) {
  const bracketed = async () =>
    (await h.labels({ flags: { grep: '^\\[[^\\]]*\\]$' } })).map((t) => t.text);
  const check = (when, labels) => {
    h.log(when, labels);
    if (labels.length === 0) throw new Error(`${when}: no structure line drawn`);
    const bad = labels.filter((l) => l === '[]' || /^\[\d+\]$/.test(l));
    if (bad.length) throw new Error(`${when}: unresolved structure lines ${bad.join(' ')}`);
  };

  await h.login();
  await h.gm({ pos: ['teleport', '1', '6968', '3328'] }); // Flarine square
  await h.settle();
  await h.sleep(1500);
  check('after login', await bracketed());

  await h.reload();
  await h.sleep(1500);
  check('after reload', await bracketed());
  return 'ok';
}
