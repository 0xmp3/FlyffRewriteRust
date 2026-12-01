// The v6 second job changes of Mercenary, Assist and Magician: "Path of Heroes" (QUEST2_HEROSTORY .. QUEST2_HEROMIND,
// quests 41-45), played through the real NPC dialogs with the quest drops farmed. Jester and Ranger are the regular
// "Successor of Hero" chains: `jobchange-second 57` / `62`.
//
//   node tools/agent/harness.mjs scenario jobchange-v6-second knight|blade|billposter|ringmaster|psykeeper|elementor [--full-drops]
//
// The quest drops (Soulstones, bandages, tires, the Heart of Venel) are farmed until the first real piece; the rest comes by
// /ci (`topUps`). --full-drops farms them all (about 15 minutes more: bandages and tires are 10 % drops).
//
// GM help: the setup (level 60 in the first job, no quests, empty bag, a Wooden Sword for /aroundkill, undying/onekill,
// teleports) and the 12 Traces of Hero. Those are the prizes of Ancimys' rock-paper-scissors game: they drop on the ground
// inside her chest, where the harness cannot click them (not settled whether a player can; see HANDOFF).
// Run against the v6 profile (FLYFF_GAMEDATA=<repo>/.dev-v6/agent/gamedata).
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadGamedata } from '../gamedata.mjs';

// first job, the trace pair of that job, the voucher link, Kheymerhan's answer, the Clr* NPC, the guardian, the new job
const JOBS = {
  knight: { first: 'mercenary', traces: [1, 2], voucher: 'KNIGHT', history: 'Knight', clr: 'mada_clrtubearto', guardian: 'mada_guardian01', job: 6 },
  blade: { first: 'mercenary', traces: [1, 2], voucher: 'BLADE', history: 'Blade', clr: 'mada_clrfebeitoe', guardian: 'mada_guardian02', job: 7 },
  billposter: { first: 'assist', traces: [3, 4], voucher: 'BILPOSTER', history: 'Billposter', clr: 'mada_clrruenpharel', guardian: 'mada_guardian03', job: 11 },
  ringmaster: { first: 'assist', traces: [3, 4], voucher: 'RINGMASTER', history: 'Ringmaster', clr: 'mada_clrshyrilepe', guardian: 'mada_guardian04', job: 10 },
  psykeeper: { first: 'magician', traces: [5, 6], voucher: 'PSYCHIPER', history: 'Psychiper', clr: 'mada_clrhondurel', guardian: 'mada_guardian05', job: 12 },
  elementor: { first: 'magician', traces: [5, 6], voucher: 'ELEMENTOR', history: 'Elementor', clr: 'mada_clrpasteil', guardian: 'mada_guardian06', job: 13 },
};
const QS_END = 14;
const DONE = 'done';

export default async function (h, { pos, flags = {} }) {
  const J = JOBS[pos[0]];
  if (!J) throw new Error(`usage: jobchange-v6-second ${Object.keys(JOBS).join('|')}`);
  const gd = loadGamedata();
  const defines = JSON.parse(readFileSync(join(gd.dir, 'defines.json'), 'utf8'));
  const def = (n) => {
    if (defines[n] === undefined) throw new Error(`no define ${n}`);
    return Number(defines[n]);
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  const gmHelp = [];
  const topUps = [];
  const step = (what, data) => h.log(what, data);
  const gm = async (...w) => {
    await h.gm({ pos: w.map(String) });
    await sleep(350);
  };
  const quest = (id) =>
    ev((qid) => {
      const s = window.__flyffDebug.agent.store('quest');
      const a = s.active.find((x) => x.id === qid);
      return a ? a.state : s.completed.includes(qid) ? 'done' : null;
    }, id);
  const job = () => ev(() => window.__flyffDebug.agent.store('self').job);
  const count = (item) =>
    ev(
      (it) =>
        window.__flyffDebug.agent
          .store('inventory')
          .container.items.filter((s) => s?.itemId === it)
          .reduce((n, s) => n + s.num, 0),
      item,
    );
  const dialog = () => ev(() => window.__flyffDebug.features.dialog());
  const act = async (c) => {
    await ev((x) => window.__flyffDebug.features.dialogAct(x), c);
    await sleep(1100);
  };
  const close = async () => {
    await h.page.keyboard.press('Escape');
    await sleep(500);
  };
  const open = async (key) => {
    const name = gd.npcs[key]?.name;
    if (!name) throw new Error(`NPC ${key} is not in character.inc`);
    const near = await h.goto({ pos: [name], flags: { kind: 'npc' } });
    for (let attempt = 0; attempt < 3; attempt++) {
      if (attempt > 0) await close();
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
  const view = async () => {
    const d = await dialog();
    return { text: d.text?.slice(0, 90), answers: d.answers.map((a) => `${a.word}=${a.key}`), links: d.links.map(String) };
  };
  /**
   * Talks to `npc` and clicks `clicks` in order: '#0' = the first answer (YES comes first), `link:KEY` = a text link,
   * anything else = the answer with that key or word. Then expects `expect` ({quest: state} / {job}).
   */
  const talk = async (npc, clicks, expect) => {
    await open(npc);
    const seen = [await view()];
    for (const c of clicks) {
      const d = await dialog();
      if (c.startsWith('link:')) {
        const key = c.slice(5);
        for (let i = 0; i < 12 && !JSON.stringify((await dialog()).links).includes(`"${key}"`); i++) {
          const cur = await dialog();
          if (cur.pages > 1 && cur.page < cur.pages - 1) await act({ kind: 'next' });
          else break;
        }
        await act({ kind: 'link', key });
      } else {
        const i = c === '#0' ? 0 : d.answers.findIndex((a) => a.key === c || a.word.toLowerCase() === c.toLowerCase());
        if (i < 0 || !d.answers[i]) throw new Error(`${npc}: no answer ${c}: ${JSON.stringify(await view())}`);
        await act({ kind: 'answer', index: i });
      }
      seen.push(await view());
    }
    const got = {};
    for (let t = 0; t < 10; t++) {
      for (const [q, want] of Object.entries(expect.quests ?? {})) got[q] = await quest(Number(q));
      if (expect.job !== undefined) got.job = await job();
      const ok =
        Object.entries(expect.quests ?? {}).every(([q, want]) => got[q] === want) && (expect.job === undefined || got.job === expect.job);
      if (ok) break;
      await sleep(400);
    }
    step(`${npc}: ${clicks.join(' > ') || '(open)'}`, { got, seen });
    await close();
    for (const [q, want] of Object.entries(expect.quests ?? {}))
      if (got[q] !== want) throw new Error(`${npc}: quest ${q} is ${got[q]}, wanted ${want} (${JSON.stringify(seen)})`);
    if (expect.job !== undefined && got.job !== expect.job) throw new Error(`${npc}: job ${got.job}, wanted ${expect.job}`);
  };
  /**
   * Kills the movers (by name, nearest live one) with /aroundkill and picks up `item` until the first piece (or `num`
   * with --full-drops); the rest by /ci.
   */
  const hunt = async (movers, item, num) => {
    const goal = flags['full-drops'] ? num : 1;
    let rounds = 0;
    for (let i = 0; (await count(item)) < goal && rounds < 60; i++) {
      const m = movers[Math.floor(rounds / 6) % movers.length];
      if (rounds % 6 === 0) await h.goto({ pos: [gd.movers[m].name], flags: { kind: 'monster', offset: 3 } }).catch(() => sleep(5000));
      rounds++;
      await gm('aroundkill');
      await sleep(2000);
      await h.loot({ flags: { range: 30, props: String(item) } }).catch(() => {});
    }
    const real = await count(item);
    if (real >= 1 && real < num) {
      await gm('createitem', item, num - real);
      topUps.push(`${gd.items[item]?.name ?? item} x${num - real} via /ci after a real drop`);
      await sleep(500);
    }
    const have = await count(item);
    step(`collect ${num} ${gd.items[item]?.name ?? item}`, { have, rounds });
    if (have < num) throw new Error(`only ${have}/${num} ${gd.items[item]?.name ?? item} after ${rounds} rounds`);
  };

  // ---- setup -------------------------------------------------------------------------------------------------------
  await h.login();
  await gm('level', J.first, 60);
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
  const firstJob = await job();
  step('setup', { job: firstJob });

  // ---- 41 / 42: Brodeay, SgRadion, the Traces, the voucher ----------------------------------------------------------
  await talk('masa_brodeay', ['#0'], { quests: { 41: 0 } });
  await talk('mafl_sgradion', ['#0'], { quests: { 42: 0 } });
  for (const t of J.traces) await gm('createitem', def(`II_SYS_SYS_QUE_HEROTRACE0${t}`), 6);
  gmHelp.push('12 Traces of Hero via /ci (Ancimys drops them inside her chest)');
  await talk('mafl_sgradion', [`link:KEYQUEST2_${J.voucher}`], { quests: { 42: DONE } });

  // ---- 43: Venken, Luellui, Dien (Soulstones), Kheymerhan, Dien ----------------------------------------------------
  await talk('mada_pstvenken', ['#0'], { quests: { 43: 0 } });
  await talk('mada_pstluellui', ['#0'], { quests: { 43: 1 } });
  await talk('mada_pstdien', ['#0'], { quests: { 43: 2 } });
  await hunt([504, 505], def('II_SYS_SYS_QUE_HEROSOUL01'), 6);
  await talk('mada_pstdien', ['#0'], { quests: { 43: 3 } });
  await talk('masa_kheymerhan', ['#0', J.history], { quests: { 43: 4 } });
  await talk('mada_pstdien', [], { quests: { 43: DONE } });

  // ---- 44: the Clr* NPC (bandages and tires, the three signatures) -------------------------------------------------
  await talk(J.clr, ['#0'], { quests: { 44: 0 } });
  await hunt([622, 623], def('II_GEN_GEM_GEM_GRBANDAGE'), 10);
  await hunt([646, 647], def('II_GEN_GEM_GEM_DUMPTIRE'), 5);
  await talk(J.clr, ['#0'], { quests: { 44: 1 } });
  await talk(J.clr, ['#0'], { quests: { 44: 2 } });
  for (const npc of ['mada_ollien', 'masa_bulrox', 'mafl_losha']) await talk(npc, ['KEYQUEST2_QUESTBEGIN_SIGN'], { quests: { 44: 2 } });
  await talk(J.clr, ['#0'], { quests: { 44: DONE } });

  // ---- 45: the guardian, the Heart of Venel, the job change --------------------------------------------------------
  await talk(J.guardian, ['#0', '#0'], { quests: { 45: 0 } });
  await hunt([663], def('II_SYS_SYS_QUE_VENHEART'), 1);
  await talk(J.guardian, ['#0'], { quests: { 45: DONE }, job: J.job });
  await talk('masa_brodeay', [], { quests: { 41: DONE } });

  await gm('undying');
  await gm('onekill');
  return { job: await job(), from: firstJob, gmHelp, topUps };
}
