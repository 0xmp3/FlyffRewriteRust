// The rares of v6 the January 2006 data lacks (session 44, the user's decisions of 2026-12-08: "they were 100% in the game";
// "they're just missing green equipment"): taken from V15 and dropped where the 2006 game had its rare drops.
// Research and sources: Documents/Flyff/notes/high-level-gear.md, "Boss drops and rare sets".
//
// - Items: the rare weapons (Guardian 60, Historic 75, Angel 90, Legendary Golden 105, every weapon kind) and the rare armour
//   sets (`dwItemRare` 200: green names before v9): first jobs at 60 (V15 `_SET_04` .. `_07`), second jobs at 75, 90, 105
//   (`_SET_08` .. `_31`) and the second 105 line (`_SET_32`: Knighert, Blain, Jesis, Ranerz, Rimyth, Billst, Psykon, Ellist and
//   their female sets; Flyff Universe, a v7 base, has them too: the user's check of madrigalinside's set list, 2026-12-08). The
//   60 / 75 / 90 sets wear 2006 art (the client already has their parts); the 105 sets bring theirs. Left out: the 120 and hero
//   sets (later versions).
// - Set bonuses: V15's `SetItem` blocks of those sets, renumbered after v6's own.
// - Drops (`propMoverEx.inc`): V15's `DropItem` lines of these items on the monsters v6 has (the weapons on 17 giants; the
//   armour on Meteonyker); the 110 / 116 sets, which no 2006 range reached (they end at 104), in the ranges of Giant Kern and
//   Giant Glaphan.
// - Spawns: Clockworks and Meteonyker, whose rares no 2006 spawn line made reachable (Claude's call: places and timers below).
import { cpSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { findCi, read, stripBlockComments, write } from './io.mjs';

const WEAPON_KINDS = ['SWO', 'SWT', 'AXE', 'AXT', 'KNU', 'CHE', 'WAN', 'STA', 'BOW', 'YOY'];
/** The rare weapons: Guardian, Historic, Angel, Legendary Golden for every kind. */
export const RARE_WEAPONS = ['SUHO', 'USU', 'ANGEL', 'LEAGENDG'].flatMap((line) => WEAPON_KINDS.map((k) => `II_WEA_${k}_${line}`));
/** The rare armour ids: V15 rows with rarity 200 of the sets `_SET_04` .. `_SET_31`. */
const RARE_ARMOR_RE = /^II_ARM_[MF]_[A-Z]{3}_(HELMET|SUIT|GAUNTLET|BOOTS)_SET_(0[4-9]|[12]\d|3[0-2])$/;

/** The V15 propItem rows (id column 1) as `id -> cells`. */
function v15ItemRows(v15) {
  const rows = new Map();
  for (const line of stripBlockComments(read(findCi(v15, 'propItem.txt')).text).split('\n')) {
    const c = line.split('\t').map((x) => x.trim());
    if (c[1]?.startsWith('II_')) rows.set(c[1], c);
  }
  return rows;
}

/** Every rare id to import: the weapons, then the armour (V15 rows with rarity 200 matching the set pattern). */
export function rareItems(v15) {
  const rows = v15ItemRows(v15);
  const armor = [...rows.keys()].filter((id) => RARE_ARMOR_RE.test(id)).sort();
  if (armor.length !== 288) throw new Error(`rare armour: ${armor.length} V15 rows, expected 288 (36 sets x 2 sexes x 4 parts)`);
  return [...RARE_WEAPONS, ...armor];
}

/** The `.dds` names inside an `.o3d` (its textures). */
function textures(path) {
  const s = readFileSync(path).toString('latin1');
  return [...new Set([...s.matchAll(/[A-Za-z0-9_\-]+\.dds/gi)].map((m) => m[0]))];
}

/**
 * The model rows of `ids` (V15 `mdlDyna.inc`) inserted after `anchor` in `body`, and the files they need copied to `out`:
 * a weapon's `Item_<model>.o3d`, an armour piece's `Part_<part>.o3d` (only those v6 lacks), the textures inside them, the
 * icon of the propItem row. Returns the new body and the count of files.
 */
export function rareModels(v6, v15, out, body, anchorId, ids) {
  const v15Dyna = read(findCi(v15, 'mdlDyna.inc')).text.split('\n').map((l) => l.replace(/\r$/, ''));
  const items = v15ItemRows(v15);
  const anchor = body.match(new RegExp(`^.*\\b${anchorId}\\b.*$`, 'm'))?.[0];
  if (!anchor) throw new Error(`mdlDyna.inc: no ${anchorId} row to put the rares after`);
  const rows = [];
  const files = new Set();
  const want = (rel) => {
    const src = findCi(v15, rel);
    if (!src) return false;
    if (!findCi(v6, rel)) files.add(rel.split('/').slice(0, -1).concat(src.split(/[\\/]/).pop()).join('/'));
    return true;
  };
  for (const id of ids) {
    const r = v15Dyna.find((l) => new RegExp(`\\b${id}\\b`).test(l));
    const m = r && /^\s*"([^"]+)"\s+\S+\s+\S+\s+"([^"]*)"/.exec(r);
    if (!m) throw new Error(`mdlDyna.inc: V15 has no model row for ${id}`);
    if (new RegExp(`\\b${id}\\b`).test(body)) throw new Error(`mdlDyna.inc: v6 already has ${id}`);
    rows.push(r);
    const [, model, part] = m;
    const o3d = part ? `Model/Part_${part}.o3d` : `Model/Item_${model}.o3d`;
    const o3dSrc = findCi(v15, o3d) ?? findCi(v6, o3d);
    if (!o3dSrc) throw new Error(`neither version has ${o3d} (${id})`);
    want(o3d);
    for (const tex of textures(o3dSrc)) {
      let found = false;
      for (const dir of ['Texture', 'TextureMid', 'TextureLow']) found = want(`Model/${dir}/${tex}`) || found;
      if (!found && !findCi(v6, `Model/Texture/${tex}`)) throw new Error(`no texture ${tex} for ${id}`);
    }
    const icon = items.get(id)?.find((c) => /\.dds"*$/i.test(c))?.replace(/"/g, '');
    if (!icon || !want(`Item/${icon}`)) throw new Error(`V15 has no icon for ${id} (${icon})`);
  }
  for (const f of files) cpSync(join(v15, f), join(out, f), { recursive: true });
  return { body: body.replace(anchor, () => `${anchor}\n${rows.join('\n')}`), files: files.size, rows: rows.length };
}

/**
 * V15's `SetItem` blocks of the imported armour appended to the converted `propItemEtc.inc` (renumbered after v6's last set),
 * their names added to `propItemEtc.txt.txt`. Returns the number of sets.
 */
export function rareSets(v15, out, ids) {
  const want = new Set(ids);
  const src = read(findCi(v15, 'propItemEtc.inc')).text;
  const names = new Map(read(findCi(v15, 'propItemEtc.txt.txt')).text.split('\n').map((l) => l.replace(/\r$/, '').split('\t')));
  const etcPath = findCi(out, 'propItemEtc.inc');
  const strPath = findCi(out, 'propItemEtc.txt.txt');
  const etc = read(etcPath);
  const str = read(strPath);
  let nextId = Math.max(...[...etc.text.matchAll(/^SetItem\s+(\d+)/gm)].map((m) => Number(m[1]))) + 1;
  let nextKey = str.text.split('\n').filter((l) => l.startsWith('IDS_')).length;
  const blocks = [];
  const strings = [];
  for (const chunk of src.split(/^(?=SetItem\b)/m).slice(1)) {
    const end = chunk.search(/^\}/m);
    const block = end < 0 ? chunk : chunk.slice(0, end + 1);
    const elems = [...block.matchAll(/\b(II_ARM_\w+)/g)].map((m) => m[1]);
    if (!elems.length || !elems.every((e) => want.has(e))) continue;
    const head = /^SetItem\s+\d+\s+(IDS_\S+)/.exec(block);
    if (!head) throw new Error(`propItemEtc.inc: a V15 SetItem without a name key: ${block.slice(0, 60)}`);
    const key = `IDS_PROPITEMETC_INC_${String(nextKey++).padStart(6, '0')}`;
    strings.push(`${key}\t${names.get(head[1]) ?? ''}`);
    blocks.push(block.replace(/^SetItem\s+\d+\s+IDS_\S+/, `SetItem\t\t${nextId++}\t${key}`));
  }
  write(etcPath, `${etc.text.replace(/\n*$/, '\n')}\n// the rare sets (V15, profiles/v6/lib/rares.mjs)\n${blocks.join('\n\n')}\n`, etc.bom);
  write(strPath, `${str.text.replace(/\n*$/, '\n')}${strings.join('\n')}\n`, str.bom);
  return blocks.length;
}

/** The monster blocks of a `propMoverEx.inc` (line-based: a line belongs to the last `MI_` header above it). */
function moverBlocks(text) {
  const out = new Map();
  let cur = null;
  text.split('\n').forEach((line, i) => {
    const m = /^\s*(MI_[A-Z0-9_]+)\s*(\{)?\s*$/.exec(line.replace(/\/\/.*$/, ''));
    if (m) {
      cur = m[1];
      if (!out.has(cur)) out.set(cur, { head: i, drops: [] });
    } else if (cur && /^\s*(DropItem|DropKind|DropGold|Maxitem)/i.test(line)) out.get(cur).drops.push(i);
  });
  return out;
}

/**
 * The drop lines: V15's `DropItem` lines of `ids` on the monsters v6 has (written after each one's last drop line; only on
 * monsters that already drop something in v6; `alias` maps a V15 monster to the v6 one that takes its lines), and `ranges`
 * (`{ MI_X: [lo, hi, newHi] }`) widening every `DropKind(kind, lo, hi)` of that monster to `newHi`.
 * Writes `propMoverEx.inc` to `out`. Returns `{ lines, monsters, widened }`.
 */
export function rareDrops(v6, v15, out, ids, ranges, alias = {}, bands = []) {
  const want = new Set(ids);
  const src = read(findCi(v6, 'propMoverEx.inc'));
  const lines = src.text.split('\n');
  const v15Text = stripBlockComments(read(findCi(v15, 'propMoverEx.inc')).text);
  const v15Lines = v15Text.split('\n');
  const add = new Map(); // v6 monster -> lines
  for (const [mon, b] of moverBlocks(v15Text)) {
    for (const i of b.drops) {
      const m = /DropItem\s*\(\s*(II_\w+)/.exec(v15Lines[i]);
      // only the monsters of `alias` (V15's Meteonyker): the giants' rare weapons follow Universe's bands (`bands`)
      const to = alias[mon];
      if (to && m && want.has(m[1])) (add.get(to) ?? add.set(to, []).get(to)).push(`\t${v15Lines[i].trim()}\t// V15 ${mon} (rares.mjs)`);
    }
  }
  // Flyff Universe's drops by level range (the user's decision of 2026-12-08: "we will just use universes guide"): each band's
  // items on every monster of the band's ranks whose level is in it
  const movers = v6Movers(v6);
  for (const band of bands) {
    for (const [mon, m] of movers) {
      if (m.level < band.lo || m.level > band.hi || !band.ranks.includes(m.rank)) continue;
      const ls = band.items.map((id) => `\tDropItem(${id}, ${band.prob}, 0, 1);\t// ${band.why} (rares.mjs)`);
      (add.get(mon) ?? add.set(mon, []).get(mon)).push(...ls);
    }
  }
  const blocks = moverBlocks(lines.join('\n'));
  const inserts = [];
  let total = 0;
  let monsters = 0;
  for (const [mon, ls] of add) {
    const b = blocks.get(mon);
    if (!b || !b.drops.length) continue; // a later monster, or one without drops in v6
    // before the monster's first DropItem: a pass stops at `Maxitem` drops and v6 walks the table in file order
    // (`shuffle_drop` off), so the file's own rule holds: "the rarer the item, the higher it goes"
    const first = b.drops.find((j) => /^\s*DropItem\b/.test(lines[j])) ?? b.drops[0];
    inserts.push([first - 1, ls]);
    total += ls.length;
    monsters++;
  }
  let widened = 0;
  for (const [mon, [lo, hi, newHi]] of Object.entries(ranges)) {
    const re = new RegExp(`(DropKind\\s*\\(\\s*IK3_\\w+\\s*,\\s*${lo}\\s*,\\s*)${hi}(\\s*\\))`);
    const hits = (blocks.get(mon)?.drops ?? []).filter((j) => re.test(lines[j]));
    if (!hits.length) throw new Error(`propMoverEx.inc: ${mon} has no DropKind(_, ${lo}, ${hi})`);
    for (const j of hits) lines[j] = lines[j].replace(re, `$1${newHi}$2`) + `\t// was ${hi} (rares.mjs)`;
    widened += hits.length;
  }
  for (const [at, ls] of inserts.sort((a, b) => b[0] - a[0])) lines.splice(at + 1, 0, ...ls);
  write(join(out, 'propMoverEx.inc'), lines.join('\n'), src.bom);
  return { lines: total, monsters, widened };
}

/** v6's monsters: `MI_X -> { level, rank }` from `propMover.txt` (its `dwLevel`, `dwClass` columns). */
export function v6Movers(v6) {
  const lines = read(findCi(v6, 'propMover.txt')).text.split('\n');
  const head = lines.find((l) => /^\/\/.*\bdwID\b/.test(l));
  if (!head) throw new Error('propMover.txt: no header');
  const cols = head.replace(/^\/\//, '').split('\t').map((c) => c.trim().toLowerCase());
  const [li, ci] = [cols.indexOf('dwlevel'), cols.indexOf('dwclass')];
  if (li < 0 || ci < 0) throw new Error('propMover.txt: no dwLevel / dwClass column');
  const out = new Map();
  for (const l of lines) {
    const c = l.split('\t').map((x) => x.trim());
    if (!c[0]?.startsWith('MI_')) continue;
    const level = Number(c[li]);
    if (Number.isFinite(level)) out.set(c[0], { level, rank: c[ci] });
  }
  return out;
}

/**
 * The drop bands (the user's decision of 2026-12-08: "we will just use universes guide", madrigalinside "Monster drops by level
 * range"), where the January data has none. The 5-45 green sets and rare weapons it does drop itself: `propDropEvent.inc`, by the
 * monster's level (sets 2-14 / 15-29 / 30-44 / 45-59, weapons 1-15 / 15-30 / 30-45 / 45-60; found in session 44 after the user had
 * chosen Universe's bands for them), so those stay as 2006 had them. Added the same way, as `propDropEvent.inc` lines
 * (`DropItem(item, prob, 0, -1, lo, hi)`: every monster of that level, giants included; outside the `Maxitem` count):
 * - the green sets of 60 / 75 / 90 / 105 by Universe's bands (65-79, 80-94, 95-109, 100-125), at 2006's chances per part
 *   (helmet and boots 300,000, gauntlets 200,000, suit 100,000 of 3e9);
 * - the shields by Universe's bands (Light 5-10, Battle 11-22, Fury 23-32, Heavy 33-44, Avalon 45-79, Ancient 65-116; 2006 has
 *   no shield lines), 300,000 each (Claude's figure).
 * And `giants`: the four rare weapon lines on the giants (`RANK_BOSS`) of Universe's bands (Guardian 59-65, Historic 67-76, Angel
 * 77-98, Legendary Golden 105-120), 3,600,000 a line (V15's giants: 0.09-0.15 %), written into their `propMoverEx.inc` blocks.
 * `rates.piece_drop` scales them all. `armor` is every rare armour id.
 */
export function universeBands(armor) {
  const setLevel = (id) => {
    const m = /_SET_(\d\d)$/.exec(id);
    if (!m) return null;
    const n = Number(m[1]);
    if (n <= 3) return null; // the January data's own (propDropEvent.inc)
    if (n <= 7) return 60;
    if (n === 32) return 105;
    return [75, 90, 105][(n - 8) % 3];
  };
  const partProb = (id) => (/_SUIT_/.test(id) ? 100000 : /_GAUNTLET_/.test(id) ? 200000 : 300000);
  const events = [];
  for (const [lo, hi, lv] of [[65, 79, 60], [80, 94, 75], [95, 109, 90], [100, 125, 105]]) {
    const ids = armor.filter((id) => setLevel(id) === lv);
    if (!ids.length) throw new Error(`no set pieces of level ${lv}`);
    events.push(`// Universe: the level ${lv} green sets at monster levels ${lo}-${hi} (rares.mjs)`);
    for (const id of ids) events.push(`DropItem(${id}, ${partProb(id)}, 0, -1, ${lo}, ${hi});`);
  }
  events.push('// Universe: the shields by level (rares.mjs)');
  for (const [lo, hi, id] of [[5, 10, 'II_ARM_ARM_SHI_LIGHT'], [11, 22, 'II_ARM_ARM_SHI_BATTLE'], [23, 32, 'II_ARM_ARM_SHI_FURY'], [33, 44, 'II_ARM_ARM_SHI_HEAVY'], [45, 79, 'II_ARM_ARM_SHI_AVALON'], [65, 116, 'II_ARM_ARM_SHI_ANCIENT']])
    events.push(`DropItem(${id}, 300000, 0, -1, ${lo}, ${hi});`);
  const line = (l) => RARE_WEAPONS.filter((id) => id.endsWith(`_${l}`));
  const giants = [[59, 65, 'SUHO', 'Guardian'], [67, 76, 'USU', 'Historic'], [77, 98, 'ANGEL', 'Angel'], [105, 120, 'LEAGENDG', 'Legendary Golden']].map(
    ([lo, hi, l, name]) => ({ lo, hi, ranks: ['RANK_BOSS'], items: line(l), prob: 3600000, why: `Universe: ${name} weapons from giants ${lo}-${hi}` }),
  );
  return { events, giants };
}

/** `propDropEvent.inc` of the January data with `lines` appended, written to `out`. Returns the number of `DropItem` lines added. */
export function rareEvents(v6, out, lines) {
  const src = read(findCi(v6, 'propDropEvent.inc'));
  write(join(out, 'propDropEvent.inc'), `${src.text.replace(/\n*$/, '\n')}\n${lines.join('\n')}\n`, src.bom);
  return lines.filter((l) => l.startsWith('DropItem')).length;
}

/** Spawn lines appended to a converted `.rgn` (`respawn3` as v6 writes them). */
export function rareSpawns(out, rgnRel, spawns) {
  const p = findCi(out, rgnRel);
  if (!p) throw new Error(`no converted ${rgnRel}`);
  const { text, bom } = read(p);
  const add = spawns.map(
    ({ id, x, y, z, secs, r }) =>
      `respawn3 5 ${id} ${x.toFixed(6)} ${y.toFixed(6)} ${z.toFixed(6)} 1 ${secs} 1 ${Math.round(x - r)} ${Math.round(z - r)} ${Math.round(x + r)} ${Math.round(z + r)} 1 30 1 24 1 1 0 `,
  );
  write(p, `${text.replace(/\n*$/, '\n')}${add.join('\n')}\n`, bom);
  return add.length;
}

