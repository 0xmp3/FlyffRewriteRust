// The play settings of the home (`<home>/settings.toml`, written by the admin console's "Play settings" page; a fork addition,
// session 40): the converter reads its own table, `[converter]`, from there. The server reads the rest of the file.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

/**
 * The raw value of `key` in the `[converter]` table of `<home>/settings.toml` (quotes stripped), or undefined. A minimal reader:
 * the page writes plain `key = value` lines under table headers.
 */
export function converterSetting(home, key) {
  const path = join(home, 'settings.toml');
  if (!existsSync(path)) return undefined;
  let table = '';
  for (const raw of readFileSync(path, 'utf8').split(/\r?\n/)) {
    const line = raw.replace(/#.*$/, '').trim();
    const head = /^\[\s*([^\]]+?)\s*\]$/.exec(line);
    if (head) {
      table = head[1];
      continue;
    }
    const kv = /^([A-Za-z0-9_]+)\s*=\s*(.+)$/.exec(line);
    if (table === 'converter' && kv && kv[1] === key) return kv[2].replace(/^"(.*)"$/, '$1');
  }
  return undefined;
}
