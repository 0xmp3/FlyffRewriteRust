// One-off migration of a v6 database to the 2006 bag: 168 -> 42 slots, and stacks cut to the stack sizes of the 2006 data.
// `features.inventory_168` is fixed when a database is created (meta `init.features.inventory_168`), so databases from before
// the switch need this once. The server must be stopped. Run from the repo root:
//
//   node profiles/v6/migrate-bag.mjs <flyff.db> <items.json> [--write]
//
// items.json: `flyff.exe --home .dev-v6 --resource <v6> export gamedata-json` with FLYFF__GAMEPLAY__GAME_VERSION=6. Without
// --write it only reports. Worn items stay worn, bag items keep their slot when it is below 42, the item shortcuts of the
// action bar follow their items. Nothing is written when a bag does not fit or a check fails.
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';

const OLD_BAG = 168;
const BAG = 42;
const EQUIP = 31;
const CAP = BAG + EQUIP;
const SC_ITEM = 5;

const [dbPath, itemsPath] = process.argv.slice(2);
const write = process.argv.includes('--write');
if (!dbPath || !itemsPath) throw new Error('usage: migrate-bag.mjs <flyff.db> <items.json> [--write]');
const raw = JSON.parse(readFileSync(itemsPath, 'utf8'));
const pack = new Map((Array.isArray(raw) ? raw : Object.values(raw)).map((i) => [i.id, Math.max(1, i.pack_max)]));

const db = new DatabaseSync(dbPath);
const meta = (k) => db.prepare('SELECT value FROM meta WHERE key = ?').get(k)?.value;
if (meta('init.features.inventory_168') === 0) {
  console.log('already migrated (42 slots)');
  process.exit(0);
}
let serial = Number(meta('next_item_serial'));
const total = (c) => {
  const t = {};
  for (const i of c.items) t[i.item_id] = (t[i.item_id] ?? 0) + i.count;
  return JSON.stringify(Object.entries(t).sort());
};

/** Splits the stacks above the size of the data; the rest is returned as new items. */
function cut(item) {
  const max = pack.get(item.item_id);
  if (max === undefined) throw new Error(`unknown item ${item.item_id}`);
  const out = [];
  while (item.count > max) {
    out.push({ ...item, count: Math.min(max, item.count - max), serial: serial++ });
    item.count -= out.at(-1).count;
  }
  return out;
}

function inventory(c, who) {
  if (c.capacity !== OLD_BAG + EQUIP || c.index.length !== c.capacity) throw new Error(`${who}: capacity ${c.capacity}`);
  const before = total(c);
  const byId = new Map(c.items.map((i) => [i.obj_id, { ...i }]));
  const slots = new Array(BAG).fill(null);
  const later = [];
  for (let s = 0; s < OLD_BAG; s++) {
    const it = byId.get(c.index[s]);
    if (!it) continue;
    if (s < BAG) slots[s] = it;
    else later.push(it);
    later.push(...cut(it));
  }
  for (const it of later) {
    const free = slots.indexOf(null);
    if (free < 0) throw new Error(`${who}: the bag does not fit into ${BAG} slots`);
    slots[free] = it;
  }
  const worn = Array.from({ length: EQUIP }, (_, p) => byId.get(c.index[OLD_BAG + p]) ?? null);
  // storage ids: an item keeps its own when it is below the new capacity and not taken
  const all = [...slots, ...worn].filter(Boolean);
  const used = new Set();
  const moved = new Map();
  const homeless = [];
  for (const it of all) {
    const orig = byId.get(it.obj_id) === it;
    if (orig && it.obj_id < CAP && !used.has(it.obj_id)) used.add(it.obj_id);
    else homeless.push([it, orig]);
  }
  const freeId = () => {
    for (let i = 0; i < CAP; i++) if (!used.has(i)) return used.add(i), i;
    throw new Error(`${who}: no free storage id`);
  };
  for (const [it, orig] of homeless) {
    const id = freeId();
    if (orig) moved.set(it.obj_id, id);
    it.obj_id = id;
  }
  // every bag slot shows a storage entry, an empty equipment slot none (`Clear()` layout)
  const index = [...slots.map((it) => it?.obj_id ?? null), ...worn.map((it) => it?.obj_id ?? -1)];
  for (let s = 0; s < BAG; s++) if (index[s] === null && !used.has(s)) (used.add(s), (index[s] = s));
  for (let s = 0; s < BAG; s++) if (index[s] === null) index[s] = freeId();
  const next = { capacity: CAP, index, items: all.sort((a, b) => a.obj_id - b.obj_id) };
  // checks: nothing lost, every item in exactly one slot
  if (total(next) !== before) throw new Error(`${who}: the item totals changed`);
  const shown = index.filter((i) => i >= 0);
  if (index.length !== CAP || new Set(shown).size !== shown.length || shown.some((i) => i >= CAP)) throw new Error(`${who}: bad index`);
  if (next.items.some((i) => !shown.includes(i.obj_id))) throw new Error(`${who}: an item without a slot`);
  if (new Set(next.items.map((i) => i.obj_id)).size !== next.items.length) throw new Error(`${who}: double storage id`);
  return { next, moved };
}

db.exec('BEGIN IMMEDIATE');
try {
  for (const r of db.prepare('SELECT d.character_id id, c.name, d.inventory, d.taskbar FROM character_docs d JOIN characters c ON c.id = d.character_id').all()) {
    const inv = JSON.parse(r.inventory);
    const items = inv.container.items.length;
    const { next, moved } = inventory(inv.container, r.name);
    inv.container = next;
    const bar = JSON.parse(r.taskbar);
    const follow = (sc) => {
      if (sc?.kind === SC_ITEM && moved.has(sc.id)) sc.id = moved.get(sc.id);
    };
    for (const e of [...(bar.applets ?? []), ...(bar.items ?? [])]) follow(e.shortcut);
    console.log(`${r.id} ${r.name}: ${items} -> ${next.items.length} items, worn ${next.index.slice(BAG).filter((i) => i >= 0).length}, storage ids moved ${JSON.stringify([...moved])}`);
    db.prepare('UPDATE character_docs SET inventory = ?, taskbar = ? WHERE character_id = ?').run(JSON.stringify(inv), JSON.stringify(bar), r.id);
  }
  for (const r of db.prepare('SELECT character_id id, container FROM banks').all()) {
    for (const i of JSON.parse(r.container).container.items)
      if (i.count > (pack.get(i.item_id) ?? 1)) throw new Error(`bank ${r.id}: a stack above the data's size (not handled: take it out first)`);
  }
  db.prepare("UPDATE meta SET value = 0 WHERE key = 'init.features.inventory_168'").run();
  db.prepare("UPDATE meta SET value = ? WHERE key = 'next_item_serial'").run(serial);
  db.exec(write ? 'COMMIT' : 'ROLLBACK');
  console.log(write ? 'written' : 'dry run: nothing written');
} catch (e) {
  db.exec('ROLLBACK');
  throw e;
}
db.close();
