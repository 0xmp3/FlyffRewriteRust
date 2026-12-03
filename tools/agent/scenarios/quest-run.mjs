// Plays one quest like a player, driven by its propQuest definition: start it at its giver through the real dialog,
// do its goals (kill the targets, collect the quest drops and pick them up, walk the patrol zone), hand it in at the end
// NPC and check the rewards. GM help is limited to the setup (job, level, the previous quests, undying/onekill, teleports)
// and is reported whenever it had to stand in for the game (an item no monster dropped, a quest started with /bq).
//
//   node tools/agent/harness.mjs scenario quest-run <questId> [--job NAME] [--level N] [--keep] [--real] [--full-drops]
//
//   --job / --level  the character the quest is played with (default: the first job and the lowest level it allows)
//   --keep           no reset (play on from the current character and quest state, e.g. the next quest of a chain)
//   --real           kill with real double-click attacks instead of /aroundkill (slower)
//   --full-drops     farm every piece of a quest drop. By default the farming stops at the first real drop (the drop
//                    path is proven: the monster, the quest state, the pickup) and the rest comes by /ci, listed in
//                    `topUps` (not GM help: the verdict stays `pass`). Quest drops are 1-10 % and ignore /rates.
//
// Result: { quest, verdict: 'pass' | 'pass-with-gm' | 'fail', steps, gmHelp, topUps, rewards }.
import { loadGamedata } from '../gamedata.mjs';

const QS_END = 14;

export default async function (h, { pos, flags = {} }) {
  const id = Number(pos[0]);
  const gd = loadGamedata();
  const q = gd.quests[id];
  if (!q) throw new Error(`quest ${pos[0]} does not exist`);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const npcDef = (key) => gd.npcs[String(key).toLowerCase()];
  const itemName = (i) => gd.items[i]?.name ?? `item ${i}`;
  const moverName = (m) => gd.movers[m]?.name ?? `mover ${m}`;
  const gmHelp = [];
  const topUps = [];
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
      return { active: a ? { state: a.state, kills: a.kills } : null, done: s.completed.includes(qid) };
    }, id);
  const self = () =>
    ev(() => {
      const s = window.__flyffDebug.agent.store('self');
      return { level: s.level, job: s.job, gold: s.gold, exp: s.exp ?? s.expPercent ?? null, worldId: s.worldId };
    });
  const invCount = (item) =>
    ev(
      (it) =>
        window.__flyffDebug.agent
          .store('inventory')
          .container.items.filter((s) => s?.itemId === it)
          .reduce((n, s) => n + s.num, 0),
      item,
    );

  // ---- dialog ------------------------------------------------------------------------------------------------------
  const dialog = () => ev(() => window.__flyffDebug.features.dialog());
  const act = async (click) => {
    await ev((c) => window.__flyffDebug.features.dialogAct(c), click);
    await sleep(900);
  };
  /** Goes to the NPC (by its key: the find matches the name players see) and opens its dialog. */
  const openNpc = async (key) => {
    const def = npcDef(key);
    if (!def) throw new Error(`NPC ${key} is not in character.inc`);
    const near = await h.goto({ pos: [def.name], flags: { kind: 'npc' } });
    // the dialog has content once the server answered (text, keys or answers); an empty window (a request dropped by
    // the server's 400 ms throttle right after the teleport) is closed and the NPC is double-clicked like a player
    const filled = async () => {
      const d = await dialog();
      return d.open && (d.text || d.keys.length || d.answers.length);
    };
    for (let attempt = 0; attempt < 3; attempt++) {
      await sleep(500);
      if (attempt === 0) await ev((oid) => window.__flyffDebug.features.npcMenuRun(0, oid), near.id);
      else {
        await h.page.keyboard.press('Escape');
        await sleep(600);
        await h.pick({ pos: [near.id], flags: { talk: true } }).catch(() => ev((oid) => window.__flyffDebug.features.npcMenuRun(0, oid), near.id));
      }
      for (let i = 0; i < 8 && !(await filled()); i++) await sleep(400);
      if (await filled()) return near;
    }
    throw new Error(`the dialog of ${def.name} stayed empty`);
  };
  /** Clicks through the open dialog until `want()`; quests are chosen by id, answers take the first (Yes / OK). */
  const drive = async (list, want, label) => {
    const seen = [];
    for (let i = 0; i < 10 && !(await want()); i++) {
      const d = await dialog();
      const ids = list === 'new' ? d.newQuestIds : d.currentQuestIds;
      seen.push({ text: d.text?.slice(0, 80), answers: d.answers.map((a) => a.key), new: d.newQuestIds, cur: d.currentQuestIds });
      if (d.answers.length) await act({ kind: 'answer', index: 0 });
      else if (ids?.includes(id)) await act({ kind: 'quest', list, index: ids.indexOf(id) });
      // before v15 an offer is a plain key
      else if (list === 'new' && d.keys.some((k) => k.questId === id)) await act({ kind: 'key', index: d.keys.findIndex((k) => k.questId === id) });
      else if (d.pages > 1 && d.page < d.pages - 1) await act({ kind: 'next' });
      else break;
    }
    step(label, seen);
    return want();
  };

  // ---- setup -------------------------------------------------------------------------------------------------------
  await h.login();
  if (!flags.keep) {
    const level = Number(flags.level ?? Math.max(1, q.begin_cond_level_min || 1));
    // the first job the quest allows that `/level` accepts at that level: vagrant up to 15, an expert (1-4) up to 60, a
    // professional (6-13) above; masters (16-23) and heroes (24-31) are named like the pro job plus a legend argument
    const fits = (j) => (level <= 15 ? j === 0 : level <= 60 ? (j >= 1 && j <= 4) || j >= 16 : j >= 6);
    const jobs = (q.begin_cond_job ?? []).filter((j) => j >= 0);
    const byLevel = level <= 15 ? 0 : level <= 60 ? 1 : 6; // no job condition: Vagrant, Mercenary or Knight
    const jobId = flags.job ?? (jobs.length ? (jobs.find(fits) ?? jobs[0]) : byLevel);
    const jobName = typeof jobId === 'number' ? gd.jobs.info[jobId]?.name : jobId;
    const legend = typeof jobId === 'number' && jobId >= 24 ? ['2'] : typeof jobId === 'number' && jobId >= 16 ? ['1'] : [];
    await gm('level', jobName, level, ...legend);
    await sleep(1500); // the rebuild re-sends the inventory; let it land before clearing it
    await gm('RemoveAllQuest');
    // an empty inventory (no quest items left from an earlier run) and a Wooden Sword in hand (/aroundkill needs one)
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
    if (!(await inv()).equip.some((e) => e.itemId === 21)) throw new Error('setup: could not equip the Wooden Sword');
    for (const p of (q.begin_cond_previous_quest ?? []).filter(Boolean)) {
      await gm('BeginQuest', p);
      // previous-quest type 2: the previous quest must still be running (type 0 or 1: completed)
      if (q.begin_cond_previous_quest_type !== 2) await gm('EndQuest', p);
    }
    const me = await self();
    step('setup', { job: me.job, level: me.level, previous: (q.begin_cond_previous_quest ?? []).filter(Boolean) });
    if (me.level !== level) throw new Error(`setup: level ${me.level}, wanted ${level} (job ${jobName})`);
  }
  await gm('undying');
  await gm('onekill');
  for (const it of q.begin_cond_item ?? []) {
    if (it.item && (await invCount(it.item)) < it.num) {
      await gm('createitem', it.item, it.num);
      // setup, not a stand-in: when a quest runs on its own, its start item (the previous quest's reward) is missing
      step('setup: begin item via /ci', `${itemName(it.item)} x${it.num}`);
    }
  }
  const before = await self();

  // ---- begin -------------------------------------------------------------------------------------------------------
  const givers = (q.givers ?? []).map(([k]) => k).filter((k) => k.trim());
  const started = async () => (await questState()).active !== null || (await questState()).done;
  if (givers.length) {
    await openNpc(givers[0]);
    if (!(await drive('new', started, `begin at ${givers[0]}`))) {
      const d = await dialog();
      throw new Error(`${npcDef(givers[0]).name} did not offer quest ${id} (offered: ${JSON.stringify(d.newQuestIds)}, current: ${JSON.stringify(d.currentQuestIds)})`);
    }
  } else {
    await gm('BeginQuest', id);
    gmHelp.push('no giver NPC: started with /bq');
  }
  if (!(await started())) throw new Error('the quest did not start');
  const gear = () => ev(() => window.__flyffDebug.features.inventory().equip.map((e) => e.itemId));
  step('started', { ...(await questState()), equip: await gear() });

  // ---- goals -------------------------------------------------------------------------------------------------------
  /** Kills `mover` near its spawn until `done()` (or the rounds run out), picking up the drops in between. */
  const hunt = async (mover, done, label, props = null) => {
    let rounds = 0;
    let loot = null;
    while (!(await done()) && rounds < 25) {
      rounds++;
      if (rounds === 1 || rounds % 5 === 0)
        await h.goto({ pos: [String(mover)], flags: { kind: 'monster', offset: 3 } }).catch((e) => step('goto failed (retrying)', String(e.message ?? e)));
      if (flags.real) {
        const m = (await h.near({ flags: { kind: 'monster', n: 30 } })).find((e) => e.prop === mover && e.screen);
        if (m) await h.pick({ pos: [m.id], flags: { attack: true } }).catch(() => {});
        await sleep(2500);
      } else {
        await gm('aroundkill');
        await sleep(1500);
      }
      loot = await h.loot({ flags: { range: 30, ...(props ? { props } : {}) } });
    }
    step(label, { rounds, equip: await gear(), done: await done(), lastLoot: loot && { taken: loot.taken.length, left: loot.left.length } });
    return done();
  };
  const kills = (q.end_cond_kill_npc ?? []).map((k, slot) => ({ ...k, slot })).filter((k) => k.num > 0 && k.mover);
  for (const k of kills) {
    const ok = await hunt(k.mover, async () => ((await questState()).active?.kills?.[k.slot] ?? 0) >= k.num, `kill ${k.num} ${moverName(k.mover)}`);
    if (!ok) throw new Error(`kill goal not reached: ${moverName(k.mover)} ${JSON.stringify((await questState()).active)}`);
  }
  for (const it of [...(q.end_cond_item ?? [])]) {
    const item = it.item || it.job_or_item;
    if (!item || it.num <= 0) continue;
    const have = () => invCount(item).then((n) => n >= it.num);
    if (await have()) continue;
    const drops = (q.quest_items ?? []).filter((d) => d.item === item);
    // fast: one real piece proves the drop; --full-drops farms them all
    const goal = flags['full-drops'] ? it.num : 1;
    const enough = () => invCount(item).then((n) => n >= goal);
    let ok = false;
    for (const d of drops) {
      ok = await hunt(d.mover, enough, `collect ${goal === it.num ? it.num : `1 of ${it.num}`} ${itemName(item)} from ${moverName(d.mover)}`, String(item));
      if (ok) break;
    }
    if (ok && !(await have())) {
      const n = it.num - (await invCount(item));
      await gm('createitem', item, n);
      topUps.push(`${itemName(item)} x${n} via /ci after a real drop`);
      ok = await have();
    }
    // an item lying on the ground (a respawn line of type item, e.g. the 2nd job relics): go to the item's goal position
    // and pick it up like a player
    if (!ok && it.goal && it.goal.x > 0 && it.goal.z > 0) {
      for (let tries = 0; tries < 3 && !ok; tries++) {
        await gm('teleport', (await self()).worldId || 1, it.goal.x, it.goal.z - 3);
        await sleep(2500);
        const loot = await h.loot({ flags: { range: 20 } });
        ok = await have();
        step(`pick up ${itemName(item)} at its goal (${it.goal.x}, ${it.goal.z})`, { taken: loot.taken.map((t) => t.prop), ok });
        if (!ok) await sleep(5000); // someone took it: it respawns
      }
    }
    if (!ok) {
      const n = it.num - (await invCount(item));
      await gm('createitem', item, n);
      gmHelp.push(`${itemName(item)} x${n} via /ci (${drops.length ? 'the quest drops did not come' : 'not a quest drop: a regular monster drop, a shop or no source; not farmed'})`);
    }
  }
  if (q.end_cond_patrol?.world) {
    const [l, t, r, b] = q.end_cond_patrol.rect;
    await gm('teleport', q.end_cond_patrol.world, Math.round((l + r) / 2), Math.round((t + b) / 2));
    await sleep(2500);
    step('patrol zone', await questState());
  }
  if (q.end_cond_gold > 0 && (await self()).gold < q.end_cond_gold) {
    await gm('createitem', 'penya', q.end_cond_gold);
    gmHelp.push(`${q.end_cond_gold} penya via GM`);
  }
  if (q.end_cond_dialog?.npc) {
    await openNpc(q.end_cond_dialog.npc);
    gmHelp.push(`dialog condition ${q.end_cond_dialog.npc}/${q.end_cond_dialog.key}: opened only, the key is not clicked yet`);
  }

  // ---- hand in -----------------------------------------------------------------------------------------------------
  const ender = q.end_character || givers[0];
  // a repeatable quest is never in the completed list: it is done when it is no longer active after the hand-in
  const finished = async () => {
    const st = await questState();
    return st.done || st.active?.state === QS_END || (q.repeat && st.active === null);
  };
  if (ender) {
    await openNpc(ender);
    await drive('current', finished, `hand in at ${ender}`);
    // the completion (rewards, removals, state 14) can arrive a moment after the click
    for (let i = 0; i < 10 && !(await finished()); i++) await sleep(500);
    if (!(await finished())) {
      // once more from a fresh dialog (a click the server dropped)
      await openNpc(ender);
      await drive('current', finished, `hand in at ${ender} (again)`);
      for (let i = 0; i < 10 && !(await finished()); i++) await sleep(500);
    }
  }
  if (!(await finished())) {
    const d = await dialog();
    throw new Error(`not completed at ${ender}: ${JSON.stringify({ state: await questState(), offered: d.currentQuestIds, text: d.text?.slice(0, 120) })}`);
  }
  const after = await self();
  const rewards = {
    gold: after.gold - before.gold,
    level: [before.level, after.level],
    job: [before.job, after.job],
    items: Object.fromEntries(
      await Promise.all((q.end_reward_items ?? []).map(async (r) => [itemName(r.item || r.job_or_item), await invCount(r.item || r.job_or_item)])),
    ),
    expected: {
      gold: [q.end_reward_gold_min, q.end_reward_gold_max],
      exp: [q.end_reward_exp_min, q.end_reward_exp_max],
      items: (q.end_reward_items ?? []).map((r) => `${itemName(r.item || r.job_or_item)} x${r.num}`),
    },
  };
  await gm('noonekill');
  return { quest: id, title: q.title, verdict: gmHelp.length ? 'pass-with-gm' : 'pass', gmHelp, topUps, rewards, steps: steps.length };
}
