// Applies quest-patches.json to the dev home's overrides (.dev/overrides). Every patched file is rebuilt from its
// pristine copy on every run, so the result is always "pristine + the patches listed now": a patch removed from the
// JSON disappears from the game too. Run it before the server starts (the server reads the overrides at start);
// start-flyff-rust.ps1 calls it.
//
//   node profiles/retail-v15/apply-quest-patches.mjs [--home .dev] [--check]
//
// Pristine copies live in <home>/overrides-pristine/<path> (outside overrides/, so the server never reads them). The
// first time a file is patched its pristine copy is taken from overrides/ (with any marked patch lines stripped) or,
// when overrides/ has no such file, from the Resource folder (FLYFF_RESOURCE).
//
// Patch kinds:
//   quest-insert  { quest, after, insert }: a line inserted after `after` inside the quest block `quest`
//   rgn-respawn   { line }: a respawn line appended to a world's .rgn (e.g. an item lying on the ground)
// Every inserted line ends with MARK, so a stray patched file can always be recognised.
// `--check` only reports whether the overrides match "pristine + patches" (exit code 1 when not).
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..', '..');
const RESOURCE = process.env.FLYFF_RESOURCE ?? 'E:/Flyff/_extracted/VS22-Stable-Base/V15 - Stable Base/Resource';
const MARK = '// retail-v15 data patch (profiles/retail-v15/quest-patches.json)';
const args = process.argv.slice(2);
const home = args.includes('--home') ? resolve(args[args.indexOf('--home') + 1]) : join(REPO, '.dev');
const check = args.includes('--check');
const { patches } = JSON.parse(readFileSync(join(HERE, 'quest-patches.json'), 'utf8'));

const decode = (buf) => {
  const bom = buf[0] === 0xff && buf[1] === 0xfe;
  return { text: (bom ? buf.subarray(2) : buf).toString(bom ? 'utf16le' : 'utf8'), bom };
};
const encode = (text, bom) =>
  bom ? Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(text, 'utf16le')]) : Buffer.from(text, 'utf8');
// whitespace and a trailing // comment do not count
const norm = (s) => s.replace(/\/\/.*$/, '').replace(/\s+/g, '');

/** The pristine text of `rel` (created on first use). */
function pristine(rel) {
  const p = join(home, 'overrides-pristine', rel);
  if (!existsSync(p)) {
    const inOverrides = join(home, 'overrides', rel);
    let buf;
    if (existsSync(inOverrides)) {
      const { text, bom } = decode(readFileSync(inOverrides));
      buf = encode(
        text
          .split('\r\n')
          .filter((l) => !l.includes(MARK))
          .join('\r\n'),
        bom,
      );
    } else if (existsSync(join(RESOURCE, rel))) buf = readFileSync(join(RESOURCE, rel));
    else throw new Error(`no source for ${rel} (neither overrides/ nor ${RESOURCE})`);
    mkdirSync(dirname(p), { recursive: true });
    writeFileSync(p, buf);
  }
  return decode(readFileSync(p));
}

// the files to rebuild: every file a patch names, plus every pristine copy whose patches were all removed
const files = new Map();
const walk = (dir, rel = '') => {
  if (!existsSync(dir)) return;
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const r = rel ? `${rel}/${e.name}` : e.name;
    if (e.isDirectory()) walk(join(dir, e.name), r);
    else files.set(r, []);
  }
};
walk(join(home, 'overrides-pristine'));
for (const p of patches) if (!files.has(p.file)) files.set(p.file, []);
for (const p of patches) files.get(p.file).push(p);

let bad = 0;
for (const [rel, list] of files) {
  const { text, bom } = pristine(rel);
  const lines = text.split('\r\n');
  for (const p of list) {
    if (p.kind === 'quest-insert') {
      const start = lines.findIndex((l) => l.trim() === p.quest);
      let end = lines.findIndex((l, i) => i > start && /^QUEST_[A-Z0-9_]+\s*$/.test(l));
      if (end < 0) end = lines.length;
      const at = start < 0 ? -1 : lines.slice(start, end).findIndex((l) => norm(l) === norm(p.after));
      if (at < 0) {
        console.log(`FAIL  ${p.id} ${rel}: ${start < 0 ? `no quest ${p.quest}` : 'the anchor line is not in the block'}`);
        bad++;
        continue;
      }
      const indent = /^\s*/.exec(lines[start + at])[0];
      lines.splice(start + at + 1, 0, `${indent}${p.insert}\t${MARK}`);
    } else if (p.kind === 'rgn-respawn') {
      // before the trailing empty line of the file, if any
      const tail = lines.length && lines[lines.length - 1] === '' ? lines.length - 1 : lines.length;
      lines.splice(tail, 0, `${p.line}\t${MARK}`);
    } else {
      console.log(`FAIL  ${p.id}: unknown kind ${p.kind}`);
      bad++;
      continue;
    }
    console.log(`${check ? 'want ' : 'patch'} ${p.id} ${rel} (${p.kind})`);
  }
  const target = join(home, 'overrides', rel);
  const want = encode(lines.join('\r\n'), bom);
  const have = existsSync(target) ? readFileSync(target) : null;
  if (have && have.equals(want)) continue;
  if (check) {
    console.log(`DIFF  ${rel}: the overrides do not match pristine + patches`);
    bad++;
  } else {
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, want);
  }
}
process.exitCode = bad ? 1 : 0;
