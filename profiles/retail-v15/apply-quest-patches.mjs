// Applies quest-patches.json to the quest files in the dev home's overrides (.dev/overrides/propQuest*.inc, UTF-16LE).
// Idempotent: a patch whose line is already in its quest block is skipped. Run it before the server starts (the server
// reads the overrides at start); start-flyff-rust.ps1 calls it.
//
//   node profiles/retail-v15/apply-quest-patches.mjs [--home .dev] [--check]
//
// `--check` only reports (exit code 1 when a patch is missing or cannot be placed).
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..', '..');
const args = process.argv.slice(2);
const home = args.includes('--home') ? resolve(args[args.indexOf('--home') + 1]) : join(REPO, '.dev');
const check = args.includes('--check');
const { patches } = JSON.parse(readFileSync(join(HERE, 'quest-patches.json'), 'utf8'));

const read = (file) => {
  const buf = readFileSync(file);
  const bom = buf[0] === 0xff && buf[1] === 0xfe;
  return { text: (bom ? buf.subarray(2) : buf).toString(bom ? 'utf16le' : 'utf8'), bom };
};
const write = (file, text, bom) =>
  writeFileSync(file, bom ? Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(text, 'utf16le')]) : Buffer.from(text, 'utf8'));

// whitespace and a trailing // comment do not count (the inserted line carries one)
const norm = (s) => s.replace(/\/\/.*$/, '').replace(/\s+/g, '');
let bad = 0;
const byFile = new Map();
for (const p of patches) {
  const file = join(home, 'overrides', p.file);
  if (!existsSync(file)) {
    console.log(`MISSING FILE ${p.file} (quest ${p.id})`);
    bad++;
    continue;
  }
  if (!byFile.has(file)) byFile.set(file, { ...read(file), dirty: false });
  const f = byFile.get(file);
  const lines = f.text.split('\r\n');
  // the quest block: from the line that is exactly the quest's define name to the next top-level QUEST_ line
  const start = lines.findIndex((l) => l.trim() === p.quest);
  if (start < 0) {
    console.log(`NO QUEST ${p.quest} in ${p.file}`);
    bad++;
    continue;
  }
  let end = lines.findIndex((l, i) => i > start && /^QUEST_[A-Z0-9_]+\s*$/.test(l));
  if (end < 0) end = lines.length;
  const block = lines.slice(start, end);
  if (block.some((l) => norm(l) === norm(p.insert))) {
    console.log(`ok    ${p.id} ${p.quest}: already patched`);
    continue;
  }
  const at = block.findIndex((l) => norm(l) === norm(p.after));
  if (at < 0) {
    console.log(`FAIL  ${p.id} ${p.quest}: the anchor line is not in the block`);
    bad++;
    continue;
  }
  if (check) {
    console.log(`TODO  ${p.id} ${p.quest}: not applied`);
    bad++;
    continue;
  }
  const indent = /^\s*/.exec(block[at])[0];
  lines.splice(start + at + 1, 0, `${indent}${p.insert}\t// retail-v15 data patch (profiles/retail-v15/quest-patches.json)`);
  f.text = lines.join('\r\n');
  f.dirty = true;
  console.log(`patch ${p.id} ${p.quest}`);
}
for (const [file, f] of byFile) if (f.dirty) write(file, f.text, f.bom);
process.exitCode = bad ? 1 : 0;
