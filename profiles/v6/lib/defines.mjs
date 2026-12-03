// The define headers. The converted data keeps V15's headers (the values the Rust code was generated with), so a v6
// table that names `DST_HP_MAX_RATE` or `MI_BUKETFOOT1` gets the V15 value. What needs care:
//
// - names v6 defines and V15 does not (745 v6-only items, some movers, ...): appended to the V15 header that holds
//   that prefix, with the v6 value when no V15 name of the same prefix family uses it, else a fresh value (reported);
// - places where v6 data holds a *number* instead of a name (`.rgn` respawn lines): those numbers are v6 values and
//   are translated through `remap(prefix, v6Value)` (v6 name -> V15 value).
import { read, stripBlockComments } from './io.mjs';

/** `#define NAME value` lines of a header, skipping `#if 0` blocks and block comments (review D2); value as written and as a number (or null). */
export function parseHeader(text) {
  const out = new Map();
  let skip = 0; // depth inside `#if 0`
  let depth = 0;
  for (const raw of stripBlockComments(text).split('\n')) {
    const line = raw.replace(/\/\/.*$/, '').trim();
    if (/^#\s*if\s+0\b/.test(line)) {
      depth++;
      if (!skip) skip = depth;
      continue;
    }
    if (/^#\s*if/.test(line)) {
      depth++;
      continue;
    }
    if (/^#\s*endif/.test(line)) {
      if (skip === depth) skip = 0;
      depth--;
      continue;
    }
    if (skip) continue;
    const m = /^#\s*define\s+([A-Za-z_]\w*)\s+(.+?)\s*$/.exec(line);
    if (!m) continue;
    const v = m[2].replace(/^\(|\)$/g, '');
    const num = /^-?(0x[0-9a-fA-F]+|\d+)$/.test(v) ? Number(v) : null;
    if (!out.has(m[1])) out.set(m[1], { raw: m[2], num });
  }
  return out;
}

/** The family of a define name: the part before the first '_' plus one more segment for the big id spaces. */
export function family(name) {
  const p = name.split('_')[0];
  return ['II', 'MI', 'SI', 'CI', 'QUEST', 'WI', 'SND', 'XI', 'TID', 'IK1', 'IK2', 'IK3', 'DST', 'JOB', 'ST', 'MMI'].includes(p) ? p : null;
}

/**
 * Compares the v6 and V15 headers of the same names. Returns { v15, v6, moved, v6only, remap } where `remap` maps
 * (family, v6 value) to the V15 value for names whose value moved.
 */
export function compareHeaders(v6Files, v15Files) {
  const load = (files) => {
    const all = new Map();
    for (const [file, path] of files) {
      if (!path) continue;
      for (const [k, v] of parseHeader(read(path).text)) if (!all.has(k)) all.set(k, { ...v, file });
    }
    return all;
  };
  const v6 = load(v6Files);
  const v15 = load(v15Files);
  const moved = [];
  const v6only = [];
  const remap = new Map(); // `${family}:${v6value}` -> v15 value
  for (const [k, a] of v6) {
    const b = v15.get(k);
    if (!b) {
      v6only.push(k);
      continue;
    }
    if (a.num !== null && b.num !== null && a.num !== b.num) {
      moved.push({ name: k, v6: a.num, v15: b.num });
      const f = family(k);
      if (f) remap.set(`${f}:${a.num}`, b.num);
    }
  }
  return { v6, v15, moved, v6only, remap };
}
