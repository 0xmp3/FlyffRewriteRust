// Static audit of every quest against the loaded game data and the live server: can a player actually start it,
// finish its goals and hand it in? Fork-only tooling, like the harness.
//
//   node tools/agent/quest-audit.mjs [--data <gamedata-json dir>] [--out <report.json>] [--quest <id>]
//
// Inputs:
//   * `flyff export gamedata-json` (quests, NPC definitions, movers, items, shops) through `gamedata.mjs`: exported
//     once into `.dev/agent/gamedata` with the dev home's overrides, or `--data <dir>`.
//   * The running dev server's admin API (signed in as the harness account): where NPCs stand (`/world/find` by
//     `character.inc` key) and which monsters spawn where (`/spawns?world=`), for every loadable world.
//
// Per quest it reports `error`s (the quest cannot work: a missing giver, a kill target that never spawns, ...) and
// `warn`ings (probably fine but unproven: an item with no source this audit knows, a giver without a dialog script).
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadGamedata } from './gamedata.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..', '..');
const DEV = join(REPO, process.env.FLYFF_DEV_HOME ?? '.dev');
const BASE = (process.env.FLYFF_URL ?? 'http://127.0.0.1:5173').replace(/\/$/, '');

const args = process.argv.slice(2);
const flag = (name) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : undefined;
};

// ---- inputs --------------------------------------------------------------------------------------------------------

function gamedata() {
  const gd = loadGamedata(flag('data'));
  return { quests: gd.questTables, npcs: gd.npcs, movers: gd.movers, items: gd.items };
}

let cookie = null;
async function admin(path) {
  if (!cookie) {
    const txt = readFileSync(process.env.FLYFF_AGENT_ACCOUNT_FILE ?? join(DEV, 'agent-account.txt'), 'utf8');
    const account = /user:\s*(\S+)/.exec(txt)?.[1];
    const password = /password:\s*(\S+)/.exec(txt)?.[1];
    const boot = await fetch(`${BASE}/api/bootstrap`).then((r) => r.json());
    const pwhash = createHash('md5').update((boot?.auth?.md5_salt || 'kikugalanet') + password).digest('hex');
    const r = await fetch(`${BASE}/admin/api/session`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ kind: 'staff', account, pwhash }),
    });
    if (!r.ok) throw new Error(`admin sign-in: HTTP ${r.status} (is the dev server running?)`);
    cookie = r.headers.getSetCookie().map((c) => c.split(';')[0]).join('; ');
  }
  const r = await fetch(`${BASE}${path}`, { headers: { cookie } });
  if (!r.ok) throw new Error(`GET ${path}: HTTP ${r.status}`);
  return r.json();
}

// ---- audit ---------------------------------------------------------------------------------------------------------

const { quests: qt, npcs, movers, items } = gamedata();
const quests = qt.quests;
const lower = (s) => String(s ?? '').toLowerCase();
const npc = (key) => npcs[lower(key)];
const moverName = (id) => movers[id]?.name ?? `mover ${id}`;
const itemName = (id) => items[id]?.name ?? `item ${id}`;
const questName = (id) => quests[id]?.title || `quest ${id}`;
const nz = (a) => (a ?? []).filter((x) => x);

// where every NPC used by a quest stands (live), and which monsters spawn (live, every loadable world)
const npcKeys = new Set();
for (const q of Object.values(quests)) {
  for (const [k] of q.givers ?? []) if (k.trim()) npcKeys.add(lower(k));
  if (q.end_character) npcKeys.add(lower(q.end_character));
  for (const [k] of q.end_multi_characters ?? []) npcKeys.add(lower(k));
  if (q.end_cond_dialog?.npc) npcKeys.add(lower(q.end_cond_dialog.npc));
}
const placed = new Map(); // key -> [{world, x, z}]
for (const key of npcKeys) {
  if (!npc(key) || key.length < 2) continue;
  const res = await admin(`/admin/api/world/find?q=${encodeURIComponent(npc(key).key)}`);
  const hits = (res.hits ?? []).filter((h) => h.kind === 'npc');
  // the find matches the key exactly or the name; keep the hits whose name is this NPC's
  const mine = hits.filter((h) => lower(h.name) === lower(npc(key).name));
  placed.set(key, (mine.length ? mine : hits).map((h) => ({ world: h.world, x: Math.round(h.x), z: Math.round(h.z) })));
}
const worlds = (await admin('/admin/api/worlds')).worlds;
const spawns = new Map(); // mover id -> [{world, rect}]
for (const w of worlds) {
  let doc;
  try {
    doc = await admin(`/admin/api/spawns?world=${w.id}`);
  } catch {
    continue; // not loaded
  }
  for (const l of doc.lines ?? []) {
    if (!spawns.has(l.prop)) spawns.set(l.prop, []);
    spawns.get(l.prop).push({ world: w.id, rect: l.rect });
  }
}

// where items come from: quest drops (of spawning monsters), quest rewards and start items, shops
const itemSources = new Map();
const addSource = (item, what) => {
  if (!item) return;
  if (!itemSources.has(item)) itemSources.set(item, []);
  itemSources.get(item).push(what);
};
for (const q of Object.values(quests)) {
  for (const d of q.quest_items ?? []) if (spawns.has(d.mover)) addSource(d.item, `quest ${q.id} drop of ${moverName(d.mover)}`);
  for (const r of q.end_reward_items ?? []) addSource(r.item ?? r.job_or_item, `reward of quest ${q.id}`);
  for (const a of q.begin_set_add_items ?? []) addSource(a.item, `start item of quest ${q.id}`);
}
for (const n of Object.values(npcs)) for (const t of n.vendor?.tabs ?? []) for (const s of t.shop_items ?? []) addSource(s.item, `shop ${n.key}`);
// regular monster drops (`DropItem` in propMoverEx.inc; not part of the export): the dev overrides win over the Resource
{
  const defines = JSON.parse(readFileSync(join(loadGamedata(flag('data')).dir, 'defines.json'), 'utf8'));
  const resource = process.env.FLYFF_RESOURCE ?? 'E:/Flyff/_extracted/VS22-Stable-Base/V15 - Stable Base/Resource';
  const file = [join(DEV, 'overrides', 'propMoverEx.inc'), join(resource, 'propMoverEx.inc')].find(existsSync);
  if (file) {
    let mover = null;
    let depth = 0;
    for (const raw of readFileSync(file, 'latin1').split(/\r?\n/)) {
      const line = raw.replace(/\/\/.*$/, '').trim();
      if (!line) continue;
      if (depth === 0 && /^MI_[A-Z0-9_]+$/.test(line)) mover = defines[line] ?? null;
      depth += (line.match(/\{/g) ?? []).length - (line.match(/\}/g) ?? []).length;
      const m = /DropItem\s*\(\s*(II_[A-Z0-9_]+)/.exec(line);
      if (m && mover !== null && defines[m[1]] !== undefined && spawns.has(mover))
        addSource(defines[m[1]], `drop of ${moverName(mover)}`);
    }
  }
}
const scriptExists = (key) => existsSync(join(REPO, 'content', 'npc', `${lower(key)}.lua`));

const only = flag('quest');
const report = [];
for (const q of Object.values(quests)) {
  if (only && String(q.id) !== only) continue;
  const errors = [];
  const warns = [];
  const info = { id: q.id, title: q.title, level: [q.begin_cond_level_min, q.begin_cond_level_max] };

  // a quest with no giver can still start from an item (a book) or from another quest's script: only a warning
  const givers = (q.givers ?? []).map(([k]) => k).filter((k) => k.trim());
  info.givers = givers;
  if (!givers.length) warns.push('no giver NPC (SetCharacter): starts only from an item or a script');
  for (const k of givers) {
    if (!npc(k)) errors.push(`giver ${k} is not in character.inc`);
    else {
      if (!placed.get(lower(k))?.length) errors.push(`giver ${k} (${npc(k).name}) stands nowhere in a loaded world`);
      if (!npc(k).dialog_key || !scriptExists(npc(k).dialog_key)) warns.push(`giver ${k} has no dialog script`);
    }
  }
  const ends = [q.end_character, ...(q.end_multi_characters ?? []).map(([k]) => k)].filter(Boolean);
  info.end = ends;
  if (!ends.length && !q.repeat) warns.push('no end NPC (SetEndCharacter)');
  for (const k of ends) {
    if (!npc(k)) errors.push(`end NPC ${k} is not in character.inc`);
    else if (!placed.get(lower(k))?.length) errors.push(`end NPC ${k} (${npc(k).name}) stands nowhere in a loaded world`);
  }
  if (q.end_cond_dialog?.npc) {
    const k = q.end_cond_dialog.npc;
    if (!npc(k)) errors.push(`dialog condition NPC ${k} is not in character.inc`);
    else if (!placed.get(lower(k))?.length) errors.push(`dialog condition NPC ${k} stands nowhere`);
  }
  for (const pq of nz(q.begin_cond_previous_quest)) if (!quests[pq]) errors.push(`previous quest ${pq} does not exist`);
  for (const k of nz((q.end_cond_kill_npc ?? []).map((x) => (x.num > 0 ? x.mover : 0)))) {
    if (!movers[k]) errors.push(`kill target ${k} does not exist`);
    else if (!spawns.has(k)) errors.push(`kill target ${moverName(k)} (${k}) does not spawn in any loaded world`);
  }
  for (const it of [...(q.end_cond_item ?? []), ...(q.end_cond_one_item ?? [])]) {
    const id = it.item || it.job_or_item;
    if (!id) continue;
    if (!items[id]) errors.push(`needed item ${id} does not exist`);
    else if (!itemSources.has(id)) {
      // a quest drop whose monster never spawns is the common real failure: name it
      const dead = (q.quest_items ?? []).filter((d) => d.item === id && !spawns.has(d.mover));
      if (dead.length) errors.push(`needed ${itemName(id)} drops only from ${dead.map((d) => moverName(d.mover)).join(', ')}, which never spawn`);
      else warns.push(`needed ${itemName(id)} (${id}) has no source this audit knows (monster drop table, crafting, event?)`);
    }
  }
  if (q.end_cond_patrol?.world && !worlds.some((w) => w.id === q.end_cond_patrol.world))
    errors.push(`patrol world ${q.end_cond_patrol.world} is not loaded`);
  if (q.end_reward_teleport && !worlds.some((w) => w.id === q.end_reward_teleport)) warns.push(`reward teleport to world ${q.end_reward_teleport} (not loaded)`);
  if (!q.title) warns.push('no title text');
  report.push({ ...info, errors, warns });
}

// ---- output --------------------------------------------------------------------------------------------------------

const bad = report.filter((r) => r.errors.length);
const shaky = report.filter((r) => !r.errors.length && r.warns.length);
const out = flag('out') ?? join(DEV, 'agent', 'quest-audit.json');
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, JSON.stringify({ at: new Date().toISOString(), quests: report.length, errors: bad.length, warns: shaky.length, report }, null, 1));
// the error kinds, most common first
const kinds = new Map();
for (const r of report) for (const e of r.errors) {
  const k = e.replace(/[A-Z][A-Za-z]+_[A-Za-z0-9_]+/g, 'X').replace(/\d+/g, 'N').replace(/\(.*?\)/g, '').replace(/needed .* drops only/, 'needed item drops only').replace(/kill target .* does not/, 'kill target does not');
  kinds.set(k, (kinds.get(k) ?? 0) + 1);
}
console.log(JSON.stringify({
  quests: report.length,
  ok: report.length - bad.length - shaky.length,
  withErrors: bad.length,
  warnOnly: shaky.length,
  errorKinds: Object.fromEntries([...kinds].sort((a, b) => b[1] - a[1])),
  report: out,
}, null, 2));
