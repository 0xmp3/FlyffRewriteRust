// Typo fixes of the v6 text (profiles/v6/text-fixes.tsv): a custom addition, off by default (the user's decision of
// 2026-12-05). Applied to the generated files in the overrides folder after everything else is written, so a fix needs
// no knowledge of how its table was built. Every row must find its `from` text, else the run stops: the data changed.
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { encodeCp1252 } from './dialog.mjs';
import { findCi, read, write } from './io.mjs';
import { converterSetting } from './settings.mjs';

/**
 * On when --text-fixes, or V6_TEXT_FIXES=1 in the environment, or `text_fixes = true` under `[converter]` of the home's
 * settings.toml (the admin console's Play settings), or V6_TEXT_FIXES=1 in the profile's config.env; --no-text-fixes wins.
 */
export function textFixesEnabled(args, configEnv, home) {
  if (args.includes('--no-text-fixes')) return false;
  if (args.includes('--text-fixes')) return true;
  let v = process.env.V6_TEXT_FIXES;
  if (v === undefined && home) v = converterSetting(home, 'text_fixes');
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
export function applyTextFixes(out, rows, npcDir) {
  const remap = new Map(); // WorldDialog line (0-based, the scripts' numbers) -> the line it merged into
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
    // a single-byte file is read byte for byte (latin1): a row's "…" or "’" must become its windows-1252 byte too
    const enc = bom ? (s) => s : (s) => encodeCp1252(s).toString('latin1');
    for (const raw of fixes) {
      const r = { ...raw, from: enc(raw.from), to: enc(raw.to) };
      let hits = 0;
      for (let i = 0; i < lines.length; i++) {
        const tab = lines[i].indexOf('\t');
        // "-": every line holding `from`; "=": the line that is exactly `from` (a whole dialogue line, the grammar pass:
        // a short line inside a longer one is not touched); else the table row with that key
        const isRow = r.key === '-' ? true : r.key === '=' ? lines[i] === r.from : tab > 0 && lines[i].slice(0, tab).trim() === r.key;
        if (!isRow) continue;
        const head = r.key === '-' || r.key === '=' ? '' : lines[i].slice(0, tab + 1);
        const body = lines[i].slice(head.length);
        if (!body.includes(r.from)) continue;
        lines[i] = head + body.split(r.from).join(r.to);
        hits++;
      }
      if (hits) applied++;
      else missing.push(`line ${r.line}: "${r.from}" not found in ${file} ${r.key}`);
    }
    // NPC menu keys are looked up by their text (DialogKeyMap::line_of, first line wins). A fixed line that now has the
    // text of another line ("Intorduction" -> "Introduction") merges with it: the NPC scripts are re-pointed to the
    // first line of that text, as if the 2006 file had spelled it right (the dialog converter shares equal texts too)
    if (/^WorldDialog\.txt$/i.test(file)) {
      const before = text.split('\n');
      const first = new Map();
      lines.forEach((l, i) => first.has(l) || first.set(l, i));
      for (let i = 0; i < lines.length; i++) {
        if (lines[i] === before[i] || !lines[i].trim()) continue;
        const j = first.get(lines[i]);
        if (j !== i) remap.set(i, j);
        // the fixed line came first: a later line with that text now loses its clicks to this one
        for (let k = lines.indexOf(lines[i], i + 1); k >= 0; k = lines.indexOf(lines[i], k + 1)) {
          if (j === i && lines[k] === before[k]) remap.set(k, i);
        }
      }
    }
    const fixed = lines.join('\n');
    if (fixed !== text) writes.push([path, fixed, bom]);
  }
  const scripts = remap.size ? repointScripts(npcDir, remap, missing) : [];
  if (missing.length) throw new Error(`text-fixes.tsv: ${missing.length} problems (the data changed?):\n  ${missing.join('\n  ')}`);
  for (const [path, fixed, bom] of writes) write(path, fixed, bom); // nothing is written when a row failed
  for (const [path, lua] of scripts) writeFileSync(path, lua);
  if (scripts.length) rehashManifest(npcDir);
  return { applied, files: byFile.size, merged: [...remap].map(([a, b]) => `${a}->${b}`), scripts: scripts.length };
}

/**
 * The NPC scripts (format 2) with every reference to a merged line moved to the line it merged into. A reference is
 * a number in a call or a function key on a line whose comment quotes the line's text (`d:AddKey(2325) -- "..."`,
 * `[2325] = function(d) -- "..."`): only those numbers are touched. A script with functions at both lines would
 * get two functions for one key: refused.
 */
function repointScripts(npcDir, remap, problems) {
  const out = [];
  if (!npcDir || !existsSync(npcDir)) return out;
  for (const f of readdirSync(npcDir).filter((n) => n.endsWith('.lua'))) {
    const path = join(npcDir, f);
    const lua = readFileSync(path, 'utf8');
    const keys = new Set([...lua.matchAll(/^\s*\[(\d+)\] = function/gm)].map((m) => Number(m[1])));
    for (const [from, to] of remap) {
      if (keys.has(from) && keys.has(to)) problems.push(`${f} has functions at both line ${from} and line ${to}: merging their texts would give one key two functions`);
    }
    const next = lua
      .split('\n')
      .map((l) => {
        const c = l.indexOf(' -- "');
        if (c < 0) return l;
        const code = l.slice(0, c).replace(/(?<=[(\[,]\s?)(\d+)(?=\s*[)\],])/g, (n) => String(remap.get(Number(n)) ?? n));
        return code + l.slice(c);
      })
      .join('\n');
    if (next !== lua) out.push([path, next]);
  }
  return out;
}

/** MANIFEST.txt: the SHA-256 of every script, as convert.mjs writes it (`flyff check` compares them). */
function rehashManifest(npcDir) {
  const p = join(npcDir, 'MANIFEST.txt');
  if (!existsSync(p)) return;
  const lines = readFileSync(p, 'utf8')
    .split('\n')
    .filter(Boolean)
    .map((l) => {
      const name = l.slice(66);
      return `${createHash('sha256').update(readFileSync(join(npcDir, name))).digest('hex')}  ${name}`;
    });
  writeFileSync(p, `${lines.join('\n')}\n`);
}
