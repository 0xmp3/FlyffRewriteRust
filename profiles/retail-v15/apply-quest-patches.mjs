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
//
// Layers (`layers` in the JSON, applied first): { file, from, why } copies a whole file of another source base (`from`:
// "vs19" = FLYFF_VS19_RESOURCE, default E:/Flyff/FlyFF-VS19/Resource) into overrides/, e.g. VS19's character.inc where
// the VS22 repack changed the stores. The files copied are recorded in overrides-pristine/.layers.json, so a layer
// removed from the JSON is removed from overrides/ too. A layered file must not also be patched.
// `--check` only reports whether the overrides match "pristine + patches" (exit code 1 when not).
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..', '..');
const RESOURCE = process.env.FLYFF_RESOURCE ?? 'E:/Flyff/_extracted/VS22-Stable-Base/V15 - Stable Base/Resource';
const MARK = '// retail-v15 data patch (profiles/retail-v15/quest-patches.json)';
const args = process.argv.slice(2);
const home = args.includes('--home') ? resolve(args[args.indexOf('--home') + 1]) : join(REPO, '.dev');
const check = args.includes('--check');
const { patches, layers = [] } = JSON.parse(readFileSync(join(HERE, 'quest-patches.json'), 'utf8'));
const SOURCES = { vs19: process.env.FLYFF_VS19_RESOURCE ?? 'E:/Flyff/FlyFF-VS19/Resource' };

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

// ---- layers: whole files of another source base -------------------------------------------------------------------
let bad = 0;
{
  const record = join(home, 'overrides-pristine', '.layers.json');
  const before = existsSync(record) ? JSON.parse(readFileSync(record, 'utf8')) : [];
  const now = [];
  for (const l of layers) {
    const src = join(SOURCES[l.from] ?? l.from, l.file);
    const target = join(home, 'overrides', l.file);
    if (patches.some((p) => p.file === l.file)) {
      console.log(`FAIL  layer ${l.file}: also patched (a layered file cannot be patched)`);
      bad++;
      continue;
    }
    if (!existsSync(src)) {
      console.log(`FAIL  layer ${l.file}: no ${src}`);
      bad++;
      continue;
    }
    now.push(l.file);
    const want = readFileSync(src);
    const have = existsSync(target) ? readFileSync(target) : null;
    if (have && have.equals(want)) continue;
    if (check) {
      console.log(`DIFF  layer ${l.file}: overrides/ is not ${src}`);
      bad++;
    } else {
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(target, want);
      console.log(`layer ${l.file} <- ${src}`);
    }
  }
  // a layer taken out of the JSON: its copy leaves overrides/ (the server falls back to Resource/)
  for (const file of before.filter((f) => !now.includes(f))) {
    const target = join(home, 'overrides', file);
    if (!existsSync(target)) continue;
    if (check) {
      console.log(`DIFF  layer ${file}: removed from the JSON but still in overrides/`);
      bad++;
    } else {
      rmSync(target);
      console.log(`unlayer ${file}`);
    }
  }
  if (!check) {
    mkdirSync(dirname(record), { recursive: true });
    writeFileSync(record, JSON.stringify(now, null, 2));
  }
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
files.delete('.layers.json');
for (const p of patches) if (!files.has(p.file)) files.set(p.file, []);
for (const p of patches) files.get(p.file).push(p);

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
