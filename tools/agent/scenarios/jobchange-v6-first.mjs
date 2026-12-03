// The v6 first job changes of Mercenary, Assist and Magician: the old dialog chains (QUEST_CHANGEJOB1/3/4), played
// through the real NPC dialogs (text links, key buttons) with the quest drops farmed like `quest-run` does. GM help is
// the setup only (vagrant 15, no quests, empty bag, undying/onekill, teleports). The Acrobat is a regular quest chain:
// `quest-run 53` .. `quest-run 56 --keep`. Run against the v6 profile (FLYFF_GAMEDATA=<repo>/.dev-v6/agent/gamedata).
//
//   node tools/agent/harness.mjs scenario jobchange-v6-first mercenary|assist|magician [--give]
// --give: the quest items by /createitem instead of the hunt (the dialogs alone)
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadGamedata } from '../gamedata.mjs';

const QS_END = 14;

// each step: talk to `npc` and click `links` (text links, in order) or `key` (a key button), then expect `state`
// (the quest's state; 'set' = started) or `job`; or `hunt` the quest drops `[mover define, item define, count]`
const CHAINS = {
  mercenary: {
    quest: 1,
    job: 1,
    steps: [
      { npc: 'mafl_juria', links: ['Yes_Chaningjobquest', 'Changingjob_Mercenary', 'Yes_Changjobquest_Mercenary'], state: 0 },
      { npc: 'mafl_valin', key: 'Class change', state: 1 },
      { npc: 'mafl_losha', key: 'LunchErrand', state: 2 },
      { npc: 'mafl_valin', key: 'Lunch box', state: 3 },
      { npc: 'mafl_boboko', key: 'BladeBravery', state: 4 },
      { hunt: [[null, 'II_SYS_SYS_QUE_VISIONSTONE', 20]] },
      { npc: 'mafl_boboko', key: 'VisionStone', state: 5 },
      { npc: 'mafl_valin', key: 'blade of bravery', state: QS_END, job: 1 },
    ],
  },
  assist: {
    quest: 3,
    job: 3,
    steps: [
      { npc: 'mafl_juria', links: ['Yes_Chaningjobquest', 'Changingjob_Assist', 'Yes_Changjobquest_Assist'], state: 0 },
      { npc: 'mafl_rooney', key: 'Class Change', state: 1 },
      { npc: 'mafl_lui', key: 'LetterDelivery', state: 2 },
      { npc: 'mafl_rooney', key: 'Mail Man', state: 3 },
      {
        hunt: [
          [null, 'II_SYS_SYS_QUE_LUXOSSTONE', 10],
          [null, 'II_SYS_SYS_QUE_LUMIXSTONE', 5],
          [null, 'II_SYS_SYS_QUE_LUXSTONE', 3],
        ],
      },
      { npc: 'mafl_rooney', key: 'Stone Providing', state: QS_END, job: 3 },
    ],
  },
  magician: {
    quest: 4,
    job: 4,
    steps: [
      { npc: 'mafl_juria', links: ['Yes_Chaningjobquest', 'Changingjob_Magician', 'Yes_Changingjobquest_Magician'], state: 0 },
      { npc: 'mafl_mule', key: 'Class Change', state: 1 },
      { npc: 'mafl_marche', key: 'Book Of Mule', state: 2 },
      { npc: 'mafl_mule', key: 'Magic Book of Mul', state: 3 },
      { npc: 'mafl_marche', key: 'EverythingOfWand', state: 4 },
      { hunt: [[null, 'II_SYS_SYS_QUE_BOOKPIECE', 10]] },
      { npc: 'mafl_marche', key: 'TornPieces', state: 5 },
      { npc: 'mafl_mule', key: 'everything for wand creation', state: QS_END, job: 4 },
    ],
  },
};

export default async function (h, { pos, flags }) {
  const chain = CHAINS[pos[0]];
  if (!chain) throw new Error(`usage: jobchange-v6-first ${Object.keys(CHAINS).join('|')}`);
  const gd = loadGamedata();
  const defines = JSON.parse(readFileSync(join(gd.dir, 'defines.json'), 'utf8'));
  const def = (name) => {
    const v = defines[name] ?? defines.values?.[name] ?? defines.defines?.[name];
    if (v === undefined) throw new Error(`no define ${name}`);
    return Number(v);
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const steps = [];
  const step = (what, data) => {
    steps.push({ what, ...(data === undefined ? {} : { data }) });
    h.log(what, data);
  };
  const gm = async (...words) => {
    const r = await h.gm({ pos: words.map(String) });
    await sleep(350);
    return r.replies;
  };
  const questState = () =>
    ev((qid) => {
      const s = window.__flyffDebug.agent.store('quest');
      const a = s.active.find((x) => x.id === qid);
      return a ? a.state : s.completed.includes(qid) ? 14 : null;
    }, chain.quest);
  const job = () => ev(() => window.__flyffDebug.agent.store('self').job);
  const invCount = (item) =>
    ev(
      (it) =>
        window.__flyffDebug.agent
          .store('inventory')
          .container.items.filter((s) => s?.itemId === it)
          .reduce((n, s) => n + s.num, 0),
      item,
    );
  const dialog = () => ev(() => window.__flyffDebug.features.dialog());
  const act = async (click) => {
    await ev((c) => window.__flyffDebug.features.dialogAct(c), click);
    await sleep(1100);
  };
  const close = async () => {
    await h.page.keyboard.press('Escape');
    await sleep(600);
  };
  const openNpc = async (key) => {
    const name = gd.npcs[key]?.name;
    if (!name) throw new Error(`NPC ${key} is not in character.inc`);
    const near = await h.goto({ pos: [name], flags: { kind: 'npc' } });
    for (let attempt = 0; attempt < 3; attempt++) {
      await sleep(500);
      if (attempt > 0) await close();
      await ev((oid) => window.__flyffDebug.features.npcMenuRun(0, oid), near.id);
      for (let i = 0; i < 8; i++) {
        const d = await dialog();
        if (d.open && (d.text || d.keys.length)) return;
        await sleep(400);
      }
    }
    throw new Error(`the dialog of ${name} stayed empty`);
  };
  const view = (d) => ({ text: d.text?.slice(0, 100), keys: d.keys.map((k) => k.word), links: d.links.map((l) => JSON.stringify(l)).join(' ').slice(0, 200) });
  /** Turns pages until a text link to `key` shows, then clicks it. */
  const clickLink = async (key) => {
    for (let i = 0; i < 12; i++) {
      const d = await dialog();
      if (JSON.stringify(d.links).includes(`"${key}"`)) return act({ kind: 'link', key });
      if (d.pages > 1 && d.page < d.pages - 1) await act({ kind: 'next' });
      else throw new Error(`no link to ${key}: ${JSON.stringify(view(d))}`);
    }
  };
  const clickKey = async (word) => {
    const d = await dialog();
    const index = d.keys.findIndex((k) => k.word === word);
    if (index < 0) throw new Error(`no key "${word}": ${JSON.stringify(view(d))}`);
    await act({ kind: 'key', index });
  };
  const hunt = async (mover, item, num) => {
    if (flags?.give) {
      await gm('createitem', item, num);
      await sleep(800);
      return step(`given ${num} ${gd.items[item]?.name ?? item}`, { have: await invCount(item) });
    }
    const drops = (gd.quests[chain.quest].quest_items ?? []).filter((d) => d.item === item).map((d) => d.mover);
    const movers = mover ? [mover] : drops;
    if (!movers.length) throw new Error(`no quest drop of item ${item}`);
    let rounds = 0;
    for (const m of movers) {
      while ((await invCount(item)) < num && rounds < 40) {
        if (rounds % 5 === 0) await h.goto({ pos: [String(m)], flags: { kind: 'monster', offset: 3 } }).catch(() => {});
        rounds++;
        await gm('aroundkill');
        await sleep(1500);
        await h.loot({ flags: { range: 30 } });
      }
      if ((await invCount(item)) >= num) break;
    }
    const have = await invCount(item);
    step(`collect ${num} ${gd.items[item]?.name ?? item}`, { have, rounds, movers });
    if (have < num) throw new Error(`only ${have}/${num} ${gd.items[item]?.name ?? item} after ${rounds} rounds`);
  };

  // ---- setup: a level 15 vagrant without quests, an empty bag and a Wooden Sword in hand --------------------------
  await h.login();
  await gm('level', 'vagrant', 15);
  await sleep(1500);
  await gm('RemoveAllQuest');
  await gm('InvenClear');
  await sleep(1000);
  const inv = () => ev(() => window.__flyffDebug.features.inventory());
  for (let i = 0; i < 8 && !(await inv()).equip.some((e) => e.itemId === 21); i++) {
    if (!(await inv()).bag.some((b) => b.itemId === 21)) await gm('createitem', 21, 1);
    await sleep(800);
    const sword = (await inv()).bag.find((b) => b.itemId === 21)?.slot;
    if (sword !== undefined) await ev((s) => window.__flyffDebug.features.inventoryUse(s), sword);
    await sleep(1000 + i * 500);
  }
  await gm('undying');
  await gm('onekill');
  step('setup', { job: await job(), quest: await questState() });

  // ---- the chain ---------------------------------------------------------------------------------------------------
  for (const s of chain.steps) {
    if (s.hunt) {
      for (const [mover, item, num] of s.hunt) await hunt(mover && def(mover), def(item), num);
      continue;
    }
    await openNpc(s.npc);
    const before = view(await dialog());
    if (s.links) for (const l of s.links) await clickLink(l);
    else await clickKey(s.key);
    let state = null;
    for (let i = 0; i < 10; i++) {
      state = await questState();
      if (state === s.state && (s.job === undefined || (await job()) === s.job)) break;
      await sleep(400);
    }
    const after = view(await dialog());
    step(`${s.npc}: ${s.links ? s.links.join(' > ') : s.key}`, { state, job: await job(), before, after });
    await close();
    if (state !== s.state) throw new Error(`${s.npc}: quest state ${state}, wanted ${s.state}`);
    if (s.job !== undefined && (await job()) !== s.job) throw new Error(`${s.npc}: job ${await job()}, wanted ${s.job}`);
  }
  await gm('undying');
  await gm('onekill');
  return { chain: pos[0], job: await job(), quest: await questState(), steps: steps.length };
}
