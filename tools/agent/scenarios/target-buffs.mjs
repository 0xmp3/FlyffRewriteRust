// The buffs and debuffs of the target under its bar (`RenderMoverBuff`): Holy Cross on a Giant Aibatt, 5 seconds. Only the vanilla frame has them:
// v6 shows the icon, V15 (`features.additional_target_info`) none (`--none`).
// Rebuilds the character as a Ringmaster of level 60.
//
//   node tools/agent/harness.mjs scenario target-buffs
// the Plim Stick: in the data of both versions
const STICK = 181;
const HOLY_CROSS = 145;

export default async function (h, { flags = {} }) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(250);
  };
  const inv = () => ev(() => window.__flyffDebug.features.inventory());
  const icons = () => ev(() => window.__flyffDebug.targetFrame?.()?.buffs ?? window.__flyffDebug.features.targetFrame?.()?.buffs ?? []);
  await h.login();
  await gm('level', 'ringmaster', 60);
  await sleep(1500);
  await gm('undying');
  const stick = (await inv()).bag.find((i) => i.itemId === STICK);
  if (!(await inv()).equip.some((e) => e.itemId === STICK)) {
    if (!stick) await gm('createitem', STICK, 1);
    await h.pageUntil((id) => window.__flyffDebug.features.inventory().bag.some((i) => i.itemId === id), STICK, 4000);
    await ev((s) => window.__flyffDebug.features.inventoryUse(s), (await inv()).bag.find((i) => i.itemId === STICK).slot);
    await sleep(1000);
  }
  for (const s of (await ev(() => window.__flyffDebug.features.skillTree())).skills) await h.gm({ pos: ['skilllevel', String(s.id), '1'] });
  await gm('teleport', 1, 6835, 3305);
  await sleep(4000);
  const before = new Set((await h.near({ flags: { kind: 'monster', n: 200 } })).map((e) => e.id));
  await gm('cn', 'MI_AIBATT4', 1, 0);
  await sleep(1500);
  const mon = (await h.near({ flags: { kind: 'monster', n: 200 } })).find((e) => !before.has(e.id));
  await h.pick({ pos: [String(mon.id)], flags: { turn: true } });
  if ((await icons()).length) throw new Error('icons before the skill');
  const slot = (await ev(() => window.__flyffDebug.combat.skills())).table.findIndex((s) => s.skill === HOLY_CROSS);
  await ev(({ slot, id }) => window.__flyffDebug.features.skillUse(slot, id), { slot, id: mon.id });
  await sleep(2600);
  const during = await icons();
  await h.shot({ pos: ['target-buffs'] });
  await sleep(5500);
  const after = await icons();
  h.log('icons', { during, after });
  if (flags.none) {
    if (during.length) throw new Error('an icon in the V15 frame');
    await gm('rmvnpc', mon.id);
    return;
  }
  if (during.length !== 1 || !during[0].icon.toLowerCase().includes('cross')) throw new Error('no Holy Cross under the target bar');
  if (after.length) throw new Error('the icon stayed');
  await gm('rmvnpc', mon.id);
}
