// Runs `quest-run` over many quests, one after another, each from a fresh setup, and keeps the verdicts in
// `.dev/agent/quest-batch.json` (written after every quest, so a long run can be read while it goes and resumed).
//
//   node tools/agent/harness.mjs scenario quest-batch 151 152 163        # these quests
//   node tools/agent/harness.mjs scenario quest-batch --audit [--limit N] [--levels 1-60] [--resume]
//
// `--audit` takes the quests `tools/agent/quest-audit.mjs` found no error in (run it first) that have a giver NPC, in
// level order. `--resume` skips the quests that already have a verdict in the batch file.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadGamedata } from '../gamedata.mjs';

const DEV = join(resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', '..'), '.dev');
const OUT = join(DEV, 'agent', 'quest-batch.json');

export default async function (h, { pos, flags = {} }) {
  const { default: questRun } = await import(`./quest-run.mjs?t=${Date.now()}`);
  const gd = loadGamedata();
  let ids = pos.map(Number).filter(Number.isFinite);
  if (flags.audit) {
    const audit = JSON.parse(readFileSync(join(DEV, 'agent', 'quest-audit.json'), 'utf8')).report;
    const [lo, hi] = String(flags.levels ?? '0-200').split('-').map(Number);
    ids = audit
      .filter((r) => !r.errors.length && r.givers.length)
      .filter((r) => (r.level[0] || 1) >= lo && (r.level[0] || 1) <= hi)
      .sort((a, b) => (a.level[0] || 1) - (b.level[0] || 1) || a.id - b.id)
      .map((r) => r.id);
  }
  const prev = flags.resume && existsSync(OUT) ? JSON.parse(readFileSync(OUT, 'utf8')).results : {};
  if (flags.resume) ids = ids.filter((id) => !prev[id]);
  if (flags.limit) ids = ids.slice(0, Number(flags.limit));
  const results = { ...prev };
  const save = () => {
    mkdirSync(dirname(OUT), { recursive: true });
    const all = Object.values(results);
    const count = (v) => all.filter((r) => r.verdict === v).length;
    writeFileSync(OUT, JSON.stringify({ at: new Date().toISOString(), pass: count('pass'), passWithGm: count('pass-with-gm'), fail: count('fail'), results }, null, 1));
  };
  for (const id of ids) {
    const t0 = Date.now();
    try {
      const r = await questRun(h, { pos: [id], flags: {} });
      results[id] = { title: r.title, verdict: r.verdict, gmHelp: r.gmHelp, s: Math.round((Date.now() - t0) / 1000) };
    } catch (e) {
      results[id] = { title: gd.quests[id]?.title, verdict: 'fail', error: String(e?.message ?? e).slice(0, 400), s: Math.round((Date.now() - t0) / 1000) };
      // a failed quest can leave a dialog open or the character somewhere odd: close it before the next one
      await h.page.keyboard.press('Escape').catch(() => {});
    }
    h.log(`${id} ${results[id].verdict}`, results[id].error ?? results[id].gmHelp);
    save();
  }
  save();
  const all = ids.map((id) => results[id]);
  return { ran: ids.length, pass: all.filter((r) => r.verdict === 'pass').length, passWithGm: all.filter((r) => r.verdict === 'pass-with-gm').length, fail: all.filter((r) => r.verdict === 'fail').length, file: OUT };
}
