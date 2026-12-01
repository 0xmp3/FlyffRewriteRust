// Talks to one NPC through the real dialog, step by step, and shows what the dialog and the quests look like after
// each click: a tool for exploring dialog-driven chains (the v6 scripts) before writing a scenario for them.
//
//   node tools/agent/harness.mjs scenario npc-talk <npc key> [action...] [--quests 41,42] [--items 6001,6002]
//
// Actions, in order: `answer:<key or word>` (an answer button), `link:<key>` (a [Word][Key] text link, turning pages
// until it shows), `key:<word>` (a key button), `quest:<id>` (an entry of the New / Current Quest list), `next` (the
// next page), `close` (closes and reopens the dialog).
// Without actions it only opens the dialog. Item ids or defines in --items are counted in the bag after each step.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadGamedata } from '../gamedata.mjs';

export default async function (h, { pos, flags = {} }) {
  const [npcKey, ...actions] = pos;
  if (!npcKey) throw new Error('usage: npc-talk <npc key> [answer:X|link:X|key:X|quest:N|next|close]...');
  const gd = loadGamedata();
  const defines = JSON.parse(readFileSync(join(gd.dir, 'defines.json'), 'utf8'));
  const itemId = (x) => (/^\d+$/.test(x) ? Number(x) : defines[x]);
  const questIds = String(flags.quests ?? '41,42,43,44,45').split(',').filter(Boolean).map(Number);
  const items = String(flags.items ?? '').split(',').filter(Boolean).map((x) => [x, itemId(x)]);
  const unknown = items.filter(([, id]) => id === undefined).map(([x]) => x);
  if (unknown.length) throw new Error(`--items: no such item define ${unknown.join(', ')}`);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const dialog = () => ev(() => window.__flyffDebug.features.dialog());
  const act = async (click) => {
    const ok = await ev((c) => window.__flyffDebug.features.dialogAct(c), click);
    await sleep(1100);
    return ok;
  };
  const snapshot = async () => {
    const d = await dialog();
    const q = await ev(
      (ids) => {
        const s = window.__flyffDebug.agent.store('quest');
        return Object.fromEntries(ids.map((id) => [id, s.active.find((x) => x.id === id)?.state ?? (s.completed.includes(id) ? 'done' : null)]));
      },
      questIds,
    );
    const self = await ev(() => {
      const s = window.__flyffDebug.agent.store('self');
      return { job: s.job, level: s.level, gold: s.gold };
    });
    const bag = await ev(
      (ids) =>
        ids.map(([name, id]) => [
          name,
          window.__flyffDebug.agent
            .store('inventory')
            .container.items.filter((s) => s?.itemId === id)
            .reduce((n, s) => n + s.num, 0),
        ]),
      items,
    );
    return {
      open: d.open,
      text: d.text,
      page: `${d.page + 1}/${d.pages}`,
      links: d.links.map((l) => (Array.isArray(l) ? l.join('=') : JSON.stringify(l))),
      answers: d.answers.map((a) => `${a.word}=${a.key}`),
      keys: d.keys.map((k) => k.word),
      ...(d.newQuestIds.length ? { newQuests: d.newQuestIds.map((id, i) => `${id}=${d.newQuests[i]}`) } : {}),
      ...(d.currentQuestIds.length
        ? { currentQuests: d.currentQuestIds.map((id, i) => `${id}=${d.currentQuests[i]}`) }
        : {}),
      quests: q,
      ...self,
      ...(bag.length ? { bag: Object.fromEntries(bag) } : {}),
    };
  };
  const open = async () => {
    const name = gd.npcs[npcKey.toLowerCase()]?.name;
    if (!name) throw new Error(`NPC ${npcKey} is not in character.inc`);
    const near = await h.goto({ pos: [name], flags: { kind: 'npc' } });
    for (let attempt = 0; attempt < 3; attempt++) {
      if (attempt > 0) {
        await h.page.keyboard.press('Escape');
        await sleep(600);
      }
      await sleep(500);
      await ev((oid) => window.__flyffDebug.features.npcMenuRun(0, oid), near.id);
      for (let i = 0; i < 8; i++) {
        const d = await dialog();
        if (d.open && (d.text || d.keys.length || d.answers.length)) return;
        await sleep(400);
      }
    }
    throw new Error(`the dialog of ${name} stayed empty`);
  };

  await h.login();
  await open();
  const out = [{ step: 'open', ...(await snapshot()) }];
  for (const a of actions) {
    const [kind, ...rest] = a.split(':');
    const arg = rest.join(':');
    const d = await dialog();
    let ok = true;
    if (kind === 'answer') {
      const i = d.answers.findIndex((x) => x.key === arg || x.word.toLowerCase() === arg.toLowerCase());
      if (i < 0) ok = false;
      else await act({ kind: 'answer', index: i });
    } else if (kind === 'key') {
      const i = d.keys.findIndex((x) => x.word.toLowerCase() === arg.toLowerCase());
      if (i < 0) ok = false;
      else await act({ kind: 'key', index: i });
    } else if (kind === 'quest') {
      const id = Number(arg);
      let i = d.newQuestIds.indexOf(id);
      let list = 'new';
      if (i < 0) {
        i = d.currentQuestIds.indexOf(id);
        list = 'current';
      }
      if (i < 0) ok = false;
      else await act({ kind: 'quest', list, index: i });
    } else if (kind === 'link') {
      ok = false;
      for (let i = 0; i < 12; i++) {
        const cur = await dialog();
        if (JSON.stringify(cur.links).includes(`"${arg}"`)) {
          await act({ kind: 'link', key: arg });
          ok = true;
          break;
        }
        if (cur.pages > 1 && cur.page < cur.pages - 1) await act({ kind: 'next' });
        else break;
      }
    } else if (kind === 'next') {
      await act({ kind: 'next' });
    } else if (kind === 'close') {
      await h.page.keyboard.press('Escape');
      await sleep(600);
      await open();
    } else throw new Error(`unknown action ${a}`);
    out.push({ step: a, ...(ok ? {} : { missing: true }), ...(await snapshot()) });
    if (!ok) break;
  }
  await h.page.keyboard.press('Escape');
  return out;
}
