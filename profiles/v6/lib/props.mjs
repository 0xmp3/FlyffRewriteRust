// The prop tables: v6 rows reshaped into the V15 column layout (the Rust loaders read V15's), mapped by header name.
// v6 text columns are groups of six (KOR, ENG, JAP, CHI, THA, TWN) where V15 has one column holding an IDS key; the
// English text goes into the string table. V15 columns v6 lacks get `=` (the loaders' "default" token). v6 columns
// V15 lacks are kept in a side file (`v6/<table>.json`, never read by the server) for the v6 rule code to come.
import { read, write, findCi, stripBlockComments } from './io.mjs';
import { StringTable } from './strings.mjs';

const unq = (s) => String(s ?? '').trim().replace(/^"+|"+$/g, '');
// a v6 header may carry a note in brackets: `"dwUseMotion(01,02,03 ...)"` (propItem/propSkill/propTroupeSkill) is dwUseMotion
const norm = (h) =>
  h
    .trim()
    .replace(/^\/\//, '')
    .replace(/^"+|"+$/g, '')
    .replace(/\(.*$/, '')
    .trim()
    .toLowerCase();

/** The header line (`//...dwID...`) split on tabs, normalised. */
function header(text, sep = '\t') {
  const line = text.split('\n').find((l) => /^\/\/.*dwID/i.test(l));
  if (!line) throw new Error('no header line');
  return line.split(sep).map(norm);
}

/**
 * A 173-column table (propItem, propSkill, propTroupeSkill) into the V15 layout.
 * opts: { file, stem, idRe, isDefined(name), textCols: ['szname','szcomment'], aliases: {v15name: v6name},
 *   values: { id: { column: [v6Value, newValue, why] } } }: marked data patches; the v6 value must match (else the
 *   conversion fails), every patch must apply, and the report lists them (`valuePatches`).
 *   costScale: { factor, applies(get) }: `dwCost` times `factor` (rounded, at least 1) for the rows where `applies` (given
 *   `get(v15column)`, the row's v6 value) is true; the report counts them (`costScaled`).
 *   v15Rows: ids of rows the v6 file lacks, taken whole from V15 (their texts from V15's string table); v15Blank: V15 columns
 *   written as `=` in those rows (a later system's link). The report lists them (`v15RowsAdded`).
 */
export function convertWide(v6dir, v15dir, outdir, opts, report) {
  const src = read(findCi(v6dir, opts.file));
  const ref = read(findCi(v15dir, opts.file));
  const h6 = header(src.text);
  const h15 = header(ref.text);
  const table = new StringTable(opts.stem, `${opts.file}.txt`);
  const idx6 = (name) => h6.indexOf(opts.aliases?.[name] ?? name);
  const plan = h15.map((h) => {
    if (h === 'ver' || /^ver\d*$/.test(h)) return { kind: 'ver' };
    // an unnamed V15 column (the trailing one) stays empty, as in V15: never matched to an unnamed v6 column
    if (h === '') return { kind: 'empty' };
    if (opts.textCols.includes(h)) {
      const at = h6.indexOf(h);
      return at < 0 ? { kind: 'missing', h } : { kind: 'text', at: at + 1 }; // +1: the English column of the group
    }
    const at = idx6(h);
    return at < 0 ? { kind: 'missing', h } : { kind: 'copy', at };
  });
  const used = new Set(plan.filter((p) => p.at !== undefined).map((p) => p.at));
  for (const t of opts.textCols) {
    const at = h6.indexOf(t);
    if (at >= 0) for (let k = 0; k < 6; k++) used.add(at + k);
  }
  const extra = h6.map((h, i) => [h, i]).filter(([h, i]) => !used.has(i) && h && !/^sz/.test(h));
  const side = {};
  const out = [];
  let rows = 0;
  let skipped = [];
  const deadValues = []; // values naming a define that exists in neither version (the stat was dead in v6 too)
  const valuePatches = [];
  let costScaled = 0;
  for (const line of stripBlockComments(src.text).split('\n')) {
    const c = line.split('\t');
    if (!opts.idRe.test(c[0]?.trim() ?? '')) continue;
    const id = c[0].trim();
    if (!opts.isDefined(id)) {
      skipped.push(id);
      continue;
    }
    rows++;
    out.push(
      plan
        .map((p) => {
          if (p.kind === 'ver') return '6';
          if (p.kind === 'empty') return '';
          if (p.kind === 'missing') return '=';
          if (p.kind === 'text') return table.add(unq(c[p.at]));
          let v = (c[p.at] ?? '=').trim();
          const col = h15[plan.indexOf(p)];
          const vp = opts.values?.[id]?.[col];
          if (vp) {
            const [from, to, why] = vp;
            if (v !== from) throw new Error(`${opts.file} ${id} ${col}: the value patch expects "${from}", the v6 data has "${v}"`);
            valuePatches.push({ id, column: col, from, to, why });
            v = to;
          }
          if (col === 'dwcost' && opts.costScale && /^\d+$/.test(v) && Number(v) > 0) {
            const get = (name) => (c[plan[h15.indexOf(name)]?.at] ?? '').trim();
            if (opts.costScale.applies(get)) {
              v = String(Math.max(1, Math.round(Number(v) * opts.costScale.factor)));
              costScaled++;
            }
          }
          if (opts.undefinedValue?.(v)) {
            deadValues.push(`${id} ${h15[plan.indexOf(p)]}=${v}`);
            return '=';
          }
          return v === '' ? '=' : v;
        })
        .join('\t'),
    );
    const ex = {};
    for (const [h, i] of extra) {
      const v = (c[i] ?? '').trim();
      if (v && v !== '=' && v !== '0') ex[h] = v;
    }
    if (Object.keys(ex).length) side[id] = ex;
  }
  // rows the v6 file lacks, taken from V15 (the V15 row has the `ver` column first, as the plan writes it)
  const v15RowsAdded = [];
  if (opts.v15Rows?.length) {
    const strings = new Map(read(findCi(v15dir, `${opts.file}.txt`)).text.split('\n').map((l) => l.replace(/\r$/, '').split('\t')));
    const lines = stripBlockComments(ref.text).split('\n');
    for (const id of opts.v15Rows) {
      const line = lines.find((l) => l.split('\t')[1]?.trim() === id);
      if (!line) throw new Error(`${opts.file}: V15 has no row ${id}`);
      out.push(
        line
          .replace(/\r$/, '')
          .split('\t')
          .map((v, i) => {
            const t = v.trim();
            if (opts.v15Blank?.includes(h15[i])) return '=';
            return /^IDS_/.test(t) ? table.add(strings.get(t) ?? '') : t;
          })
          .join('\t'),
      );
      v15RowsAdded.push(id);
      rows++;
    }
  }
  const want = Object.entries(opts.values ?? {}).flatMap(([id, cols]) => Object.keys(cols).map((col) => `${id} ${col}`));
  const unusedValues = want.filter((k) => !valuePatches.some((x) => `${x.id} ${x.column}` === k));
  if (unusedValues.length) throw new Error(`${opts.file}: value patches never applied: ${unusedValues.join(', ')}`);
  const headLine = ref.text.split('\n').find((l) => /^\/\/.*dwID/i.test(l));
  write(`${outdir}/${opts.file}`, `${headLine}\n${out.join('\n')}\n`, ref.bom);
  table.save(outdir);
  write(`${outdir}/v6/${opts.file}.json`, JSON.stringify({ columns: extra.map(([h]) => h), rows: side }, null, 1), false);
  report.push({
    file: opts.file,
    rows,
    skippedUndefinedIds: skipped,
    v15ColumnsWithoutV6Source: plan.filter((p) => p.kind === 'missing').map((p) => p.h),
    v6OnlyColumnsKept: extra.map(([h]) => h),
    undefinedValuesBlanked: deadValues,
    ...(valuePatches.length ? { valuePatches } : {}),
    ...(opts.costScale ? { costScaled, costFactor: opts.costScale.factor } : {}),
    ...(v15RowsAdded.length ? { v15RowsAdded } : {}),
    missingEnglish: table.missingEnglish,
  });
  return table;
}

/**
 * A table whose v6 form is the V15 form plus language columns (propMover, propCtrl, propMotion): every V15 column is
 * found by name in the v6 header; text columns take the English column of their group. `ver`: V15 rows of this
 * table start with a version number its header does not list. `fixed`: `{ v15column: value }` written in every row
 * instead of the v6 column of that name (a column whose meaning changed between the versions). `texts`: marked text
 * patches, `{ id: { textColumn: [v6Text, newText, why] } }`; the v6 text must match (else the conversion fails, so a
 * different data set is never patched blindly), every patch must apply, and the report lists them (`textPatches`).
 */
export function convertNarrow(v6dir, v15dir, outdir, opts, report) {
  const src = read(findCi(v6dir, opts.file));
  const ref = read(findCi(v15dir, opts.file));
  const h6 = header(src.text);
  const h15 = header(ref.text).filter((h) => h !== '');
  const table = new StringTable(opts.stem, `${opts.file}.txt`);
  const plan = h15.map((h) => {
    if (opts.fixed && h in opts.fixed) return { kind: 'fixed', h, v: opts.fixed[h] };
    const at = h6.indexOf(h);
    if (at < 0) return { kind: 'missing', h };
    return opts.textCols.includes(h) ? { kind: 'text', h, at: at + 1 } : { kind: 'copy', at };
  });
  const out = [];
  const skipped = [];
  const patched = [];
  let rows = 0;
  const text = (id, h, v6) => {
    const patch = opts.texts?.[id]?.[h];
    if (!patch) return v6;
    const [from, to, why] = patch;
    if (v6 !== from) throw new Error(`${opts.file} ${id} ${h}: the text patch expects "${from}", the v6 data has "${v6}"`);
    patched.push({ id, column: h, from, to, why });
    return to;
  };
  for (const line of stripBlockComments(src.text).split('\n')) {
    const c = line.split('\t');
    if (!opts.idRe.test(c[0]?.trim() ?? '')) continue;
    const id = c[0].trim();
    if (opts.isDefined && !opts.isDefined(id)) {
      skipped.push(id);
      continue;
    }
    rows++;
    const cols = plan.map((p) => {
      if (p.kind === 'missing') return '=';
      if (p.kind === 'fixed') return p.v;
      if (p.kind === 'text') return table.add(text(id, p.h, unq(c[p.at])));
      const v = (c[p.at] ?? '=').trim();
      return v === '' ? '=' : v;
    });
    out.push((opts.ver ? ['6', ...cols] : cols).join('\t'));
  }
  // rows the v6 file lacks, taken from V15 (`opts.v15Rows`: ids), their texts from V15's string table
  for (const id of opts.v15Rows ?? []) {
    const line = ref.text.split('\n').find((l) => l.split('\t')[0].trim() === id);
    if (!line) throw new Error(`${opts.file}: V15 has no row ${id}`);
    const strings = new Map(read(findCi(v15dir, `${opts.file}.txt`)).text.split('\n').map((l) => l.split('\t')));
    out.push(
      line
        .split('\t')
        .map((v) => (/^IDS_/.test(v.trim()) ? table.add(strings.get(v.trim()) ?? '') : v.trim()))
        .join('\t'),
    );
    rows++;
  }
  const unused = Object.entries(opts.texts ?? {}).flatMap(([id, cols]) =>
    Object.keys(cols)
      .filter((h) => !patched.some((x) => x.id === id && x.column === h))
      .map((h) => `${id} ${h}`),
  );
  if (unused.length) throw new Error(`${opts.file}: text patches never applied: ${unused.join(', ')}`);
  const headLine = ref.text.split('\n').find((l) => /^\/\/.*dwID/i.test(l));
  write(`${outdir}/${opts.file}`, `${headLine}\n${out.join('\n')}\n`, ref.bom);
  table.save(outdir);
  report.push({
    file: opts.file,
    rows,
    skippedUndefinedIds: skipped,
    v15ColumnsWithoutV6Source: plan.filter((p) => p.kind === 'missing').map((p) => p.h),
    missingEnglish: table.missingEnglish,
    ...(patched.length ? { textPatches: patched } : {}),
  });
  return table;
}

/** propSkillAdd.csv (comma separated, no text): mapped by header name with the renames of V15. */
export function convertSkillAdd(v6dir, v15dir, outdir, report) {
  const src = read(findCi(v6dir, 'propSkillAdd.csv'));
  const ref = read(findCi(v15dir, 'propSkillAdd.csv'));
  const hdr = (t) => t.split('\n').find((l) => /dwID/.test(l)).replace(/^\/\//, '').split(',').map((h) => h.trim().toLowerCase());
  const h6 = hdr(src.text);
  const h15 = hdr(ref.text);
  // V15 renamed or split these; the PVP columns and the cooldown stay `=` (= the PvE value / none)
  const alias = {
    nprobability: 'dwprobability',
    dwactiveskillrate: 'dwactiveskillper',
    dwcastingtime: 'dwskillready', // (inference) the v6 cast delay
  };
  const plan = h15.map((h) => h6.indexOf(alias[h] ?? h));
  const out = [];
  let rows = 0;
  for (const line of stripBlockComments(src.text).split('\n')) {
    const c = line.split(',');
    if (!/^SA_/.test(c[0]?.trim() ?? '')) continue;
    rows++;
    out.push(plan.map((at) => (at < 0 ? '=' : (c[at] ?? '=').trim() || '=')).join(','));
  }
  const headLine = ref.text.split('\n').find((l) => /dwID/.test(l));
  write(`${outdir}/propSkillAdd.csv`, `${headLine}\n${out.join('\n')}\n`, ref.bom);
  report.push({ file: 'propSkillAdd.csv', rows, v15ColumnsWithoutV6Source: h15.filter((h, i) => plan[i] < 0) });
}

/** propJob.inc: v6 `... WAND BLOCKING YOYO CRITICAL` (17) into V15 `... WAND YOYO BOW BLOCK CRITICAL` (18). */
export function convertJob(v6dir, v15dir, outdir, report) {
  const src = read(findCi(v6dir, 'propJob.inc'));
  const ref = read(findCi(v15dir, 'propJob.inc'));
  const out = [ref.text.split('\n').find((l) => /^\/\/\s*Jobtype/i.test(l)) ?? '//Jobtype'];
  let rows = 0;
  for (const line of stripBlockComments(src.text).split('\n')) {
    const m = /^\s*(JOB_[A-Z_]+)\s+(.*)$/.exec(line);
    if (!m) continue;
    const f = m[2].trim().split(/\s+/);
    if (f.length !== 17) throw new Error(`propJob: ${m[1]} has ${f.length} factors, expected 17`);
    const [speed, hp, mp, fp, def, hpr, mpr, fpr, swd, axe, staff, stick, knuckle, wand, block, yoyo, crit] = f;
    const bow = yoyo; // (guess) v6 has no BOW factor; the yoyo factor stands in
    out.push([m[1], speed, hp, mp, fp, def, hpr, mpr, fpr, swd, axe, staff, stick, knuckle, wand, yoyo, bow, block, crit].join('\t'));
    rows++;
  }
  write(`${outdir}/propJob.inc`, out.join('\n') + '\n', ref.bom);
  report.push({ file: 'propJob.inc', rows, note: 'BOW factor = YOYO factor (guess: v6 has none)' });
}
