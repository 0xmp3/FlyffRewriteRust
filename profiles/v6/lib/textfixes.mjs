// Typo fixes of the v6 text (profiles/v6/text-fixes.tsv): a custom addition, off by default (the user's decision of
// 2026-12-05). Applied to the generated files in the overrides folder after everything else is written, so a fix needs
// no knowledge of how its table was built. Every row must find its `from` text, else the run stops: the data changed.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { findCi, read, write } from './io.mjs';

/** On when --text-fixes, or V6_TEXT_FIXES=1 in the environment or in the profile's config.env; --no-text-fixes wins. */
export function textFixesEnabled(args, configEnv) {
  if (args.includes('--no-text-fixes')) return false;
  if (args.includes('--text-fixes')) return true;
  let v = process.env.V6_TEXT_FIXES;
  if (v === undefined && existsSync(configEnv)) {
    const m = /^\s*V6_TEXT_FIXES\s*=\s*(\S*)/m.exec(readFileSync(configEnv, 'utf8'));
    v = m?.[1];
  }
  return v === '1' || v === 'true';
}

/** The markup of a text, sorted: what a fix must keep. Hidden link keys count by their text ("][Key_X]"). */
function markup(text) {
  const tokens = text.match(/\]\[[^\]]*\]|\\n|#n?[bcus](?:[0-9a-fA-F]{8})?|[[\]<>]|%[-+0# ]*\d*(?:\.\d*)?[hlI64]*[sdiufxXc]/g) ?? [];
  return tokens.sort().join(' ');
}

/** The rows of text-fixes.tsv: { line, file, key, from, to, why }. */
export function loadTextFixes(path) {
  const rows = [];
  readFileSync(path, 'utf8')
    .split(/\r?\n/)
    .forEach((raw, i) => {
      if (!raw.trim() || raw.startsWith('#')) return;
      const [file, key, from, to, why = ''] = raw.split('\t');
      if (!file || !key || !from || to === undefined) throw new Error(`text-fixes.tsv line ${i + 1}: needs file, key, from, to (tab-separated)`);
      // a fix changes words, never the game's markup: links [label][Key], \n breaks, #b/#nb/#cAARRGGBB/#nc codes,
      // <names>, %s/%d (a rewritten dialogue line that loses a link would lose a menu choice)
      if (markup(from) !== markup(to) && !why.startsWith('format')) {
        // a row whose reason starts with "format" repairs the markup itself (the bare "% guild")
        throw new Error(`text-fixes.tsv line ${i + 1}: the markup changes (${markup(from) || 'none'} -> ${markup(to) || 'none'})`);
      }
      rows.push({ line: i + 1, file, key, from, to, why });
    });
  return rows;
}

/** Applies `rows` to the files under `out`. Returns { applied, files } and throws on a row that found nothing. */
export function applyTextFixes(out, rows) {
  const byFile = new Map();
  for (const r of rows) (byFile.get(r.file) ?? byFile.set(r.file, []).get(r.file)).push(r);
  const missing = [];
  const writes = [];
  let applied = 0;
  for (const [file, fixes] of byFile) {
    const path = findCi(out, file) ?? join(out, file);
    if (!existsSync(path)) {
      missing.push(...fixes.map((r) => `line ${r.line}: no file ${file}`));
      continue;
    }
    // string tables are UTF-16 with a BOM; WorldDialog.txt is single-byte (read and written as latin1: byte for byte)
    const { text, bom } = read(path);
    const lines = text.split('\n');
    for (const r of fixes) {
      let hits = 0;
      for (let i = 0; i < lines.length; i++) {
        const tab = lines[i].indexOf('\t');
        const isRow = r.key === '-' ? true : tab > 0 && lines[i].slice(0, tab).trim() === r.key;
        if (!isRow) continue;
        const head = r.key === '-' ? '' : lines[i].slice(0, tab + 1);
        const body = lines[i].slice(head.length);
        if (!body.includes(r.from)) continue;
        lines[i] = head + body.split(r.from).join(r.to);
        hits++;
      }
      if (hits) applied++;
      else missing.push(`line ${r.line}: "${r.from}" not found in ${file} ${r.key}`);
    }
    // NPC menu keys are looked up by their text (DialogKeyMap::line_of, first line wins): a fixed line that now equals
    // another line would send its clicks to that other line's function
    if (/^WorldDialog\.txt$/i.test(file)) {
      const before = text.split('\n');
      const first = new Map();
      lines.forEach((l, i) => first.has(l) || first.set(l, i));
      for (let i = 0; i < lines.length; i++) {
        if (lines[i] === before[i] || !lines[i].trim()) continue;
        const j = first.get(lines[i]);
        if (j !== i) missing.push(`WorldDialog.txt line ${i + 1} becomes "${lines[i]}", the text of line ${j + 1}`);
        else if (lines.indexOf(lines[i], i + 1) >= 0) missing.push(`WorldDialog.txt line ${i + 1} becomes "${lines[i]}", the text of line ${lines.indexOf(lines[i], i + 1) + 1}`);
      }
    }
    const fixed = lines.join('\n');
    if (fixed !== text) writes.push([path, fixed, bom]);
  }
  if (missing.length) throw new Error(`text-fixes.tsv: ${missing.length} problems (the data changed?):\n  ${missing.join('\n  ')}`);
  for (const [path, fixed, bom] of writes) write(path, fixed, bom); // nothing is written when a row failed
  return { applied, files: byFile.size };
}
