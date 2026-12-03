// v6 writes display text inline in six languages; V15 writes an `IDS_*` key and keeps the text in a `*.txt.txt`
// string table listed in Masquerade.prj (`string "propItem.txt.txt"`). The converter keeps the English text (LANG_ENG)
// and gives each piece a key. When the English text is empty it falls back to `fallback` (default: empty), and the
// miss is counted.
//
// Two inline forms:
//   quoted:   LANG_KOR, "a", LANG_ENG, "b", ..., LANG_TWN, "f"      (character.inc, propQuest*.inc, World.inc, ...)
//   block:    { \n LANG_KOR a \n LANG_ENG b \n ... \n }               (textClient.inc, resdata.inc, .rgn title/desc)
import { write } from './io.mjs';

export class StringTable {
  /** `stem`: the key stem (`PROPITEM_TXT` -> `IDS_PROPITEM_TXT_000123`); `file`: the `.txt.txt` path (relative). */
  constructor(stem, file) {
    this.stem = stem;
    this.file = file;
    this.rows = [];
    this.missingEnglish = 0;
  }

  /** A new key for `text` (tabs and line breaks would break the table: they become spaces / the `\n` escape). */
  add(text) {
    const key = `IDS_${this.stem}_${String(this.rows.length).padStart(6, '0')}`;
    this.rows.push([key, String(text ?? '').replace(/\t/g, ' ').replace(/\r?\n/g, '\\n')]);
    return key;
  }

  /** Writes the table as V15 does: `KEY<TAB>text` lines, UTF-16LE with a BOM. */
  save(root) {
    write(`${root}/${this.file}`, this.rows.map(([k, t]) => `${k}\t${t}`).join('\n') + '\n', true);
  }
}

// a quoted string as the game's scanner reads it: no escapes, it ends at the first `"` (crates/flyff-script
// scanner.rs string_token); `"...Stima\",` in propQuest-Scenario.inc is the text `...Stima\`
const QSTR = '"([^"\\n]*)"';
// a whole quoted language list: LANG_X, "..." pairs separated by commas (any whitespace, newlines included)
const QUOTED = new RegExp(`LANG_[A-Z]+\\s*,\\s*${QSTR}(?:\\s*,\\s*LANG_[A-Z]+\\s*,\\s*${QSTR})*`, 'g');
const PAIR = new RegExp(`(LANG_[A-Z]+)\\s*,\\s*${QSTR}`, 'g');

/** Picks the English text of a language map, with the fallback order ENG, then `fallback`. */
function pick(langs, table) {
  const eng = langs.LANG_ENG ?? '';
  if (eng.trim()) return eng;
  table.missingEnglish++;
  return '';
}

/** Replaces every quoted language list in `text` by a key of `table`. Returns the new text. */
export function rewriteQuoted(text, table) {
  return text.replace(QUOTED, (all) => {
    const langs = {};
    for (const m of all.matchAll(PAIR)) langs[m[1]] = m[2];
    return table.add(pick(langs, table));
  });
}

// six quoted strings in a row, one per language in the order KOR ENG JAP CHI THA TWN (propItemEtc.inc RandomOptItem,
// etc.inc): replaced by one key of the English (second) one
const SIX = new RegExp(`${QSTR}(?:[ \\t]+${QSTR}){5}`, 'g');

/** Replaces every run of six quoted strings on a line by a key of `table`. */
export function rewriteSix(text, table) {
  // a repeated capture group keeps only its last match: the six strings are read again one by one
  return text.replace(SIX, (all) => {
    const six = [...all.matchAll(/"([^"\n]*)"/g)].map((m) => m[1]);
    return table.add(pick({ LANG_ENG: six[1] }, table));
  });
}

const LAST_LANG = 'LANG_TWN';

/**
 * Replaces every unquoted language run by one key of `table` on its own line (same indent). A run starts at a line
 * `LANG_KOR text` and ends after the `LANG_TWN` line (or before a `}`); a line in between that starts with no
 * `LANG_` continues the text of the language before it. This covers the `{ LANG_KOR ... }` blocks of textClient.inc
 * and the .rgn titles, the blocks of resdata.inc that start with a `// Title String` comment, and the runs inside the
 * entries of Client/guide.inc.
 */
export function rewriteBlocks(text, table) {
  const lines = text.split('\n');
  const out = [];
  for (let i = 0; i < lines.length; i++) {
    if (!/^\s*LANG_KOR\b/.test(lines[i])) {
      out.push(lines[i]);
      continue;
    }
    const langs = {};
    let last = null;
    let k = i;
    for (; k < lines.length; k++) {
      if (lines[k].trim() === '}') break;
      const m = /^\s*(LANG_[A-Z]+)\b[ \t]?(.*)$/.exec(lines[k]);
      if (m) {
        if (last === LAST_LANG) break; // a new run right after the last language
        last = m[1];
        langs[last] = m[2].replace(/\s+$/, '');
      } else if (last === LAST_LANG) break;
      else if (last) langs[last] += `\n${lines[k]}`; // a continuation line
    }
    // a language that starts inside another one's text (`LANG_ENG ... ?<TAB>LANG_JAP ...` in textClient.inc, one in
    // Client/guide.inc) ends that text there (review D3)
    for (const lang of Object.keys(langs)) {
      let m;
      while ((m = /[ \t\n](LANG_[A-Z]+)\b[ \t]?/.exec(langs[lang]))) {
        const rest = langs[lang].slice(m.index + m[0].length);
        langs[lang] = langs[lang].slice(0, m.index).replace(/\s+$/, '');
        if (!(m[1] in langs)) langs[m[1]] = rest.replace(/\s+$/, '');
      }
    }
    out.push(`${/^\s*/.exec(lines[i])[0]}${table.add(pick(langs, table))}`);
    i = k - 1;
  }
  return out.join('\n');
}
