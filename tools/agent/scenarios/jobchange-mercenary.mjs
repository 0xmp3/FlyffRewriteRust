// The retail Mercenary job change (features.fast_jobchange = false): the quest chain through the real NPC dialogs.
//   Mustang  QUEST_VOCMER_BFTRN (151)  kill 10 Small Aibatts
//   Mustang  QUEST_VOCMER_TRN1  (152)  bring 5 Twinkle Stones (quest drop of the Aibatts) to Andy
//   Andy     QUEST_VOCMER_TRN2  (153)  talk to Langdrong (reward: the quest item II_SYS_SYS_QUE_NTSKILL)
//   Langdrong QUEST_VOCMER_TRN3 (154)  kill a Babari, bring the item to Hyuit
//   Hyuit    #questEndComplete         ChangeJob(1) at exactly level 15
// The character is reset first (/lv vagrant 15, /RemoveAllQuest), so the scenario can run again.
//   node tools/agent/harness.mjs scenario jobchange-mercenary
const QUESTS = { bftrn: 151, trn1: 152, trn2: 153, trn3: 154 };
const NPC = {
  Mustang: [7153, 3244],
  Andy: [6929, 3328],
  Langdrong: [6998, 3896],
  Hyuit: [7152, 3242],
};

export default async function (h) {
  const ev = (fn, ...args) => h.page.evaluate(fn, ...args);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const self = () => ev(() => window.__flyffDebug.agent.store('self'));
  const quests = () =>
    ev(() => {
      const q = window.__flyffDebug.agent.store('quest');
      return { active: q.active.map((a) => ({ id: a.id, state: a.state, kills: a.kills })), completed: [...q.completed] };
    });
  const dialog = () => ev(() => window.__flyffDebug.features.dialog());
  const act = async (click) => {
    const ok = await ev((c) => window.__flyffDebug.features.dialogAct(c), click);
    await sleep(900);
    return ok;
  };
  const gm = async (...words) => {
    const r = await h.gm({ pos: words });
    await sleep(400);
    return r;
  };
  const go = async ([x, z]) => {
    await gm('teleport', '1', String(x), String(z));
    await sleep(1500);
  };
  const npcId = async (name) => {
    const near = (await h.state({ flags: { near: 30 } })).near;
    const n = near.find((e) => e.kind === 'npc' && e.name.endsWith(name));
    if (!n) throw new Error(`${name} not near: ${near.map((e) => e.name).join(', ')}`);
    return n.id;
  };
  // the inventory store holds item ids: counts the mentions of `"itemId":<id>` (a presence check, not a stack count)
  const inv = (itemId) =>
    ev((id) => {
      const s = window.__flyffDebug.agent.store('inventory');
      const text = JSON.stringify(s, (k, v) => (typeof v === 'bigint' ? String(v) : v));
      return (text.match(new RegExp(`"(itemId|id)":${id}\\b`, 'g')) ?? []).length;
    }, itemId);

  /** Opens the NPC's dialog and clicks through it: answers first (Yes/OK), then quests offered or completable. */
  const talk = async (name, { want }) => {
    await go(NPC[name]);
    const id = await npcId(name);
    await ev((i) => window.__flyffDebug.features.npcMenuRun(0, i), id);
    await sleep(1200);
    const seen = [];
    for (let step = 0; step < 8; step++) {
      const d = await dialog();
      seen.push({ text: d.text?.slice(0, 90), answers: d.answers.map((a) => a.key), new: d.newQuests, cur: d.currentQuests });
      if (await want()) break;
      if (d.answers.length) await act({ kind: 'answer', index: 0 });
      else if (d.newQuests.length) await act({ kind: 'quest', list: 'new', index: 0 });
      else if (d.currentQuests.length && step < 4) await act({ kind: 'quest', list: 'current', index: 0 });
      else break;
    }
    h.log(`talk ${name}`, seen);
    if (!(await want())) throw new Error(`talking to ${name} did not reach the expected state: ${JSON.stringify(seen)}`);
  };
  const has = async (id) => (await quests()).active.some((q) => q.id === id);
  const done = async (id) => (await quests()).completed.includes(id);

  await h.login();
  // reset: a level 15 vagrant without quests
  await gm('level', 'vagrant', '15');
  await gm('RemoveAllQuest');
  await sleep(800);
  let me = await self();
  if (me.level !== 15 || me.job !== 0) throw new Error(`reset failed: level ${me.level} job ${me.job}`);
  const jc = await ev(() => window.__flyffDebug.features.jobChange());
  if (jc.enabled) throw new Error('fast job change is enabled: set features.fast_jobchange = false');

  // 1. Mustang: the pre-quest, kill 10 Small Aibatts
  await talk('Mustang', { want: () => has(QUESTS.bftrn) });
  await go([7128, 3333]);
  for (let i = 0; i < 4 && (await quests()).active.find((q) => q.id === QUESTS.bftrn).kills[0] < 10; i++) {
    await gm('aroundkill');
    await sleep(1500);
  }
  h.log('kills', (await quests()).active);
  await talk('Mustang', { want: () => has(QUESTS.trn1) });
  if (!(await done(QUESTS.bftrn))) throw new Error('151 not completed');

  // 2. TRN1: Twinkle Stones (item 2950), the quest drop of the Aibatts (100 %). The drops land on the ground and the
  // harness cannot pick them up yet, so this falls back to /ci (the pickup is checked by hand).
  await go([7128, 3333]);
  await gm('aroundkill');
  await sleep(2500);
  const stones = await inv(2950);
  h.log('stones after aroundkill (inventory mentions)', stones);
  const viaGm = stones === 0;
  if (viaGm) await gm('createitem', 'II_GEN_GEM_GEM_TWINKLESTONE', '5');
  await talk('Andy', { want: () => has(QUESTS.trn2) });
  if (!(await done(QUESTS.trn1))) throw new Error('152 not completed');

  // 3. TRN2: talk to Langdrong; TRN3 starts there
  await talk('Langdrong', { want: () => has(QUESTS.trn3) });
  if (!(await done(QUESTS.trn2))) throw new Error('153 not completed');

  // 4. TRN3: kill a Babari near (6963, 3143), then Hyuit
  await go([6963, 3143]);
  for (let i = 0; i < 3 && (await quests()).active.find((q) => q.id === QUESTS.trn3)?.kills[0] < 1; i++) {
    await gm('aroundkill');
    await sleep(1500);
  }
  const babari = (await quests()).active.find((q) => q.id === QUESTS.trn3);
  h.log('babari', babari);
  if (!babari || babari.kills[0] < 1) throw new Error(`no Babari killed: ${JSON.stringify(babari)}`);
  await talk('Hyuit', { want: async () => (await self()).job === 1 });

  me = await self();
  h.log('after Hyuit', { level: me.level, job: me.job, statPoints: me.statPoints, skillPoints: me.skillPoints });
  return { job: me.job, completed: (await quests()).completed, twinkleStonesVia: viaGm ? 'createitem' : 'drop' };
}
