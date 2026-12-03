// File helpers of the v6 converter: the Flyff text files are UTF-16LE with a BOM (most scripts) or single-byte
// (some tables, the headers); line ends are CRLF. Text is handled as JS strings with '\n' line ends; `write` puts CRLF
// back and keeps the encoding of the source (`bom`).
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';

/** { text, bom }: UTF-16LE when the file starts with FF FE, else latin1 (byte-preserving). */
export function read(path) {
  const buf = readFileSync(path);
  const bom = buf[0] === 0xff && buf[1] === 0xfe;
  const text = (bom ? buf.subarray(2).toString('utf16le') : buf.toString('latin1')).replace(/\r\n/g, '\n');
  return { text, bom };
}

/**
 * `text` with every `/* ... *\/` span blanked as the game's script scanner skips it: outside quotes, and not after a
 * `//` on the same line. Line breaks inside a span are kept, so line numbers stay the same. An unclosed span runs to
 * the end. The v6 propItem.txt keeps an old copy of 28 weapons in such a block, after the live rows (review D1).
 */
export function stripBlockComments(text) {
  let out = '';
  let i = 0;
  let quoted = false;
  while (i < text.length) {
    const ch = text[i];
    if (ch === '\n') quoted = false;
    if (ch === '"') quoted = !quoted;
    if (!quoted && ch === '/' && text[i + 1] === '/') {
      const end = text.indexOf('\n', i);
      const stop = end < 0 ? text.length : end;
      out += text.slice(i, stop);
      i = stop;
      continue;
    }
    if (!quoted && ch === '/' && text[i + 1] === '*') {
      const end = text.indexOf('*/', i + 2);
      const stop = end < 0 ? text.length : end + 2;
      out += text.slice(i, stop).replace(/[^\n]/g, '');
      i = stop;
      continue;
    }
    out += ch;
    i++;
  }
  return out;
}

/** Writes `text` ('\n' line ends) as CRLF, UTF-16LE with a BOM when `bom`, else latin1. */
export function write(path, text, bom) {
  mkdirSync(dirname(path), { recursive: true });
  const crlf = text.replace(/\r?\n/g, '\r\n');
  writeFileSync(path, bom ? Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(crlf, 'utf16le')]) : Buffer.from(crlf, 'latin1'));
}

/** The real name of `rel` under `root`, matched case-insensitively per path segment (the game is case-blind). */
export function findCi(root, rel) {
  let dir = root;
  const parts = rel.split(/[\\/]/);
  for (const p of parts) {
    if (!existsSync(dir) || !statSync(dir).isDirectory()) return null;
    const hit = readdirSync(dir).find((e) => e.toLowerCase() === p.toLowerCase());
    if (!hit) return null;
    dir = join(dir, hit);
  }
  return dir;
}

/** Every file under `root` (relative paths, '/' separated). */
export function walk(root, filter = () => true) {
  const out = [];
  const rec = (dir) => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const p = join(dir, e.name);
      if (e.isDirectory()) rec(p);
      else {
        const rel = relative(root, p).split('\\').join('/');
        if (filter(rel)) out.push(rel);
      }
    }
  };
  rec(root);
  return out;
}
