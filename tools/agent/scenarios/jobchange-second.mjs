// A second job change (level 60, "Successor of Hero"): the five quests of one chain played with `quest-run`, then the
// job change at the chain's last NPC (its script calls ChangeJob when the last quest is done at level 60).
//
//   node tools/agent/harness.mjs scenario jobchange-second <first quest of the chain>
//
// The chains (first quest -> pro job): Mercenary 163 -> Knight, 168 -> Blade; Acrobat 57 -> Jester, 62 -> Ranger;
// Assist 173 -> Ringmaster, 178 -> Billposter; Magician 183 -> Psykeeper, 188 -> Elementor (the job comes from the script).
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadGamedata } from '../gamedata.mjs';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');

export default async function (h, { pos, flags = {} }) {
  // imported fresh on every run: the daemon caches imports, and an edited quest-run must take effect
  const { default: questRun } = await import(`./quest-run.mjs?t=${Date.now()}`);
  const first = Number(pos[0]);
  const gd = loadGamedata();
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const ev = (fn, ...a) => h.page.evaluate(fn, ...a);
  // the chain: each next quest names the previous one as its begin condition
  const chain = [first];
  for (;;) {
    const last = chain[chain.length - 1];
    const next = Object.values(gd.quests).find((q) => q.begin_cond_previous_quest?.[0] === last && q.title.startsWith('Successor'));
    if (!next || chain.length >= 8) break;
    chain.push(next.id);
  }
  const lastQuest = gd.quests[chain[chain.length - 1]];
  const finalNpc = lastQuest.end_character;
  const dk = gd.npcs[finalNpc.toLowerCase()]?.dialog_key;
  const script = dk && existsSync(join(REPO, 'content', 'npc', `${dk}.lua`)) ? readFileSync(join(REPO, 'content', 'npc', `${dk}.lua`), 'utf8') : '';
  const target = Number(/ChangeJob\((\d+)\)/.exec(script)?.[1] ?? NaN);
  const firstJob = gd.quests[first].begin_cond_job[0];
  h.log('chain', { chain, finalNpc, firstJob: gd.jobs.info[firstJob]?.name, target: gd.jobs.info[target]?.name });
  if (!Number.isFinite(target)) throw new Error(`no ChangeJob in the script of ${finalNpc}`);

  const results = [];
  for (const [i, qid] of chain.entries()) {
    const r = await questRun(h, { pos: [qid], flags: i === 0 ? { job: firstJob, level: 60 } : { keep: true } });
    results.push({ quest: qid, title: r.title, verdict: r.verdict, gmHelp: r.gmHelp, rewards: r.rewards.expected.items });
  }

  // the job change: talk to the last NPC again; its #init / a key runs ChangeJob
  const job = () => ev(() => window.__flyffDebug.agent.store('self').job);
  const near = await h.goto({ pos: [gd.npcs[finalNpc.toLowerCase()].name], flags: { kind: 'npc' } });
  // a real double-click (a probe request right after the teleport can be dropped by the server's throttle)
  await sleep(800);
  await h.pick({ pos: [near.id], flags: { talk: true } }).catch(() => ev((oid) => window.__flyffDebug.features.npcMenuRun(0, oid), near.id));
  await sleep(1500);
  const seen = [];
  for (let i = 0; i < 8 && (await job()) !== target; i++) {
    const d = await ev(() => window.__flyffDebug.features.dialog());
    seen.push({ text: d.text?.slice(0, 80), answers: d.answers.map((a) => a.key), keys: d.keys.map((k) => k.key) });
    if (d.answers.length) await ev(() => window.__flyffDebug.features.dialogAct({ kind: 'answer', index: 0 }));
    else if (d.pages > 1 && d.page < d.pages - 1) await ev(() => window.__flyffDebug.features.dialogAct({ kind: 'next' }));
    else break;
    await sleep(1000);
  }
  h.log('job change dialog', seen);
  const now = await job();
  if (now !== target) throw new Error(`job is ${gd.jobs.info[now]?.name} after talking to ${finalNpc}, wanted ${gd.jobs.info[target]?.name}`);
  // the quest items each step takes back (SetEndRemoveItem) must be gone; whatever is left in the bag is listed
  const leftover = await ev(() => window.__flyffDebug.features.inventory().bag.map((b) => `${b.name} x${b.num}`));
  return { chain: results, job: gd.jobs.info[now]?.name, leftover, desyncs: await h.desyncs(), gmHelp: results.flatMap((r) => r.gmHelp.map((g) => `${r.quest}: ${g}`)) };
}
