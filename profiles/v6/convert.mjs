// Converts the v6 client data (Flyff USA, January 2006) into the V15 file formats the Rust server reads, as an
// overrides folder layered over the raw v6 Resource:
//
//   flyff --home .dev-v6 --resource <v6 Resource> serve        (the overrides are <home>/overrides)
//
//   node profiles/v6/convert.mjs [--v6 <dir>] [--v15 <dir>] [--home <dir>]
//
// What it writes (everything else is read from the v6 Resource as it is: models, worlds, textures, sounds, ...):
// - the V15 define headers, plus the names only v6 defines (values moved where they collide; see lib/defines.mjs);
// - the prop tables in the V15 column layout (lib/props.mjs), with the English text in `*.txt.txt` string tables and
//   the v6-only columns in `v6/*.json`;
// - the scripts and text files whose inline six-language text becomes IDS keys (lib/strings.mjs);
// - `.rgn` files with their text keyed and the numeric ids of moved defines translated;
// - Masquerade.prj with a `string` line per table;
// - convert-report.json: what was skipped, guessed or missing.
//
// The data stays out of the repo (it is the user's game data); only this converter is versioned.
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { compareHeaders, family, parseHeader } from './lib/defines.mjs';
import { DialogLines, encodeCp1252, loadHelpers, transpile } from './lib/dialog.mjs';
import { findCi, read, stripBlockComments, walk, write } from './lib/io.mjs';
import { converterSetting } from './lib/settings.mjs';
import { convertJob, convertNarrow, convertSkillAdd, convertWide } from './lib/props.mjs';
import { V6_ART, mergeWindows } from './lib/windows.mjs';
import { rareDrops, rareItems, rareModels, rareSets, rareEvents, rareSpawns, universeBands } from './lib/rares.mjs';
import { StringTable, rewriteBlocks, rewriteQuoted, rewriteSix } from './lib/strings.mjs';
import { applyTextFixes, loadTextFixes, textFixesEnabled } from './lib/textfixes.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..', '..');
const args = process.argv.slice(2);
const arg = (k, d) => (args.includes(k) ? args[args.indexOf(k) + 1] : d);
const V6 = arg('--v6', process.env.FLYFF_V6_RESOURCE ?? 'E:/Flyff/_extracted/v6-client-060119/Resource');
const V15 = arg('--v15', process.env.FLYFF_RESOURCE ?? 'E:/Flyff/_extracted/VS22-Stable-Base/V15 - Stable Base/Resource');
const HOME = resolve(arg('--home', join(REPO, '.dev-v6')));
const OUT = join(HOME, 'overrides');

if (!existsSync(V6)) throw new Error(`no v6 Resource at ${V6}`);
if (!existsSync(V15)) throw new Error(`no V15 Resource at ${V15}`);
// the bot tests set FLYFF_RESOURCE to the v6 data: stop before the old overrides are deleted
if (resolve(V15) === resolve(V6)) throw new Error(`the V15 Resource is the v6 one (${V15}): unset FLYFF_RESOURCE or pass --v15`);
// the overrides folder is generated: rebuilt from scratch on every run
if (existsSync(OUT)) rmSync(OUT, { recursive: true, force: true });

const report = { v6: V6, v15: V15, tables: [], scripts: [], defines: {}, rgn: [], notes: [] };
const tables = []; // every StringTable written, for Masquerade.prj

// ---- 1. defines: V15's headers plus the v6-only names ----------------------------------------------------------
const HEADERS = [
  'define.h', 'defineNeuz.h', 'defineQuest.h', 'defineJob.h', 'defineItem.h', 'defineWorld.h', 'defineItemkind.h',
  'lang.h', 'defineObj.h', 'defineAttribute.h', 'defineSkill.h', 'defineText.h', 'defineSound.h',
];
const cmp = compareHeaders(
  HEADERS.map((h) => [h, findCi(V6, h)]),
  HEADERS.map((h) => [h, findCi(V15, h)]),
);
const famValues = new Map(); // family -> Set of V15 values
for (const [k, v] of cmp.v15) {
  const f = family(k);
  if (f && v.num !== null) (famValues.get(f) ?? famValues.set(f, new Set()).get(f)).add(v.num);
}
const appended = new Map(); // header -> lines
const defined = new Set(cmp.v15.keys());
const renumbered = [];
const skippedDefines = [];
for (const name of cmp.v6only) {
  const d = cmp.v6.get(name);
  const f = family(name);
  if (f === 'JOB') {
    skippedDefines.push(name); // the disabled old job list of defineJob.h
    continue;
  }
  let value = d.raw;
  if (f && d.num !== null) {
    const used = famValues.get(f) ?? new Set();
    let v = d.num;
    if (used.has(v)) {
      v = Math.max(...used) + 1;
      while (used.has(v)) v++;
      renumbered.push({ name, v6: d.num, now: v });
      cmp.remap.set(`${f}:${d.num}`, v); // numbers in v6 data that meant this name
    }
    used.add(v);
    famValues.set(f, used);
    value = String(v);
  }
  const target = HEADERS.find((h) => h.toLowerCase() === d.file.toLowerCase()) ?? d.file;
  (appended.get(target) ?? appended.set(target, []).get(target)).push(`#define ${name.padEnd(40)} ${value}`);
  defined.add(name);
}
for (const h of HEADERS) {
  const p = findCi(V15, h);
  if (!p) continue;
  const { text, bom } = read(p);
  const extra = appended.get(h);
  write(join(OUT, h), extra ? `${text.replace(/\n*$/, '\n')}\n// v6-only names (profiles/v6/convert.mjs)\n${extra.join('\n')}\n` : text, bom);
}
report.defines = {
  movedValues: cmp.moved.length,
  appended: [...appended.values()].reduce((n, l) => n + l.length, 0),
  renumbered,
  skipped: skippedDefines,
};
const isDefined = (name) => defined.has(name);

// ---- 2. prop tables -----------------------------------------------------------------------------------------------
// PATCHES "shop boots" (the user, 2026-12-07): in the January 2006 data these 38 boots are the only piece of their set that no
// shop sells (`dwShopAble` empty; helmet, suit and gauntlets are 1): Daisy, Beast, Saturn, Props and the 0101-0401 sets of
// every job. V15 sells all of them. Shops stock by rule (`AddVendorItem`: kind, job, level range, shop flag), so the boots
// were missing from every vendor and those sets could only be completed by drops. A FIX, the user's decision.
const SHOP_BOOTS = [
  'II_ARM_F_ACR_BOOTS0101', 'II_ARM_F_ACR_BOOTS0201', 'II_ARM_F_ACR_BOOTS0301',
  'II_ARM_F_ACR_BOOTS0401', 'II_ARM_F_ASS_BOOTS0101', 'II_ARM_F_ASS_BOOTS0201',
  'II_ARM_F_ASS_BOOTS0301', 'II_ARM_F_ASS_BOOTS0401', 'II_ARM_F_ASS_BOOTS06',
  'II_ARM_F_MAG_BOOTS0101', 'II_ARM_F_MAG_BOOTS0201', 'II_ARM_F_MAG_BOOTS0301',
  'II_ARM_F_MAG_BOOTS0401', 'II_ARM_F_MAG_BOOTS06', 'II_ARM_F_MER_BOOTS0101',
  'II_ARM_F_MER_BOOTS0201', 'II_ARM_F_MER_BOOTS0301', 'II_ARM_F_MER_BOOTS0401',
  'II_ARM_F_MER_BOOTS06', 'II_ARM_M_ACR_BOOTS0101', 'II_ARM_M_ACR_BOOTS0201',
  'II_ARM_M_ACR_BOOTS0301', 'II_ARM_M_ACR_BOOTS0401', 'II_ARM_M_ASS_BOOTS0101',
  'II_ARM_M_ASS_BOOTS0201', 'II_ARM_M_ASS_BOOTS0301', 'II_ARM_M_ASS_BOOTS0401',
  'II_ARM_M_ASS_BOOTS06', 'II_ARM_M_MAG_BOOTS0101', 'II_ARM_M_MAG_BOOTS0201',
  'II_ARM_M_MAG_BOOTS0301', 'II_ARM_M_MAG_BOOTS0401', 'II_ARM_M_MAG_BOOTS06',
  'II_ARM_M_MER_BOOTS0101', 'II_ARM_M_MER_BOOTS0201', 'II_ARM_M_MER_BOOTS0301',
  'II_ARM_M_MER_BOOTS0401', 'II_ARM_M_MER_BOOTS06',
];
// Custom: the price of equipment (the user, 2026-12-07: "we are going to lower prices", a single-player world; "they need
// toggles"). V6_EQUIP_PRICE=<factor> (environment; else `equip_price` under `[converter]` of the home's settings.toml, the admin
// console's Play settings; else config.env; unset or 1 = the 2006 prices) scales `dwCost` of weapons,
// shields and armour (`IK1_WEAPON` / `IK1_ARMOR` with `IK2_WEAPON_DIRECT`, `_MAGIC`, `IK2_ARMOR`, `IK2_ARMORETC`); not
// costumes, jewellery, arrows, posters, boards or consumables. In the data, so the server, the shop window, the sell price
// and the bots all see the same price.
const EQUIP_PRICE = (() => {
  let v = process.env.V6_EQUIP_PRICE;
  if (v === undefined) v = converterSetting(HOME, 'equip_price');
  const env = join(HERE, 'config.env');
  if (v === undefined && existsSync(env)) v = /^\s*V6_EQUIP_PRICE\s*=\s*(\S*)/m.exec(readFileSync(env, 'utf8'))?.[1];
  const f = v === undefined || v === '' ? 1 : Number(v);
  if (!(f > 0 && f <= 10)) throw new Error(`V6_EQUIP_PRICE=${v}: a factor above 0 and at most 10`);
  return f;
})();
const isEquipment = (get) =>
  ['IK1_WEAPON', 'IK1_ARMOR'].includes(get('dwitemkind1')) &&
  ['IK2_WEAPON_DIRECT', 'IK2_WEAPON_MAGIC', 'IK2_ARMOR', 'IK2_ARMORETC'].includes(get('dwitemkind2'));
// The rares the January 2006 data lacks (the user's decisions of 2026-12-08): the rare weapons and the green armour sets,
// their models, set bonuses, drops and the two bosses' spawns, from V15 (lib/rares.mjs).
const V15_RARES = rareItems(V15);
const ITEM_PATCHES = Object.fromEntries(
  SHOP_BOOTS.map((id) => [id, { dwshopable: ['=', '1', "shop boots: the set's other three pieces are sold (V15 sells all four)"] }]),
);
for (const [file, stem, idRe] of [
  ['propItem.txt', 'PROPITEM_TXT', /^II_/],
  ['propSkill.txt', 'PROPSKILL_TXT', /^SI_/],
  ['propTroupeSkill.txt', 'PROPTROUPESKILL_TXT', /^ST_/],
]) {
  // a value naming a stat define that exists nowhere (DST_BLOCK: the Rapi earrings; v6's own headers lack it too, so
  // the stat was dead in v6) is written as `=` instead of failing the load
  const undefinedValue = (v) => /^DST_[A-Z0-9_]+$/.test(v) && !isDefined(v);
  // V15 put the repair limit (`nMaxRepair`) where the hardness was; the durability rules before v7 read the hardness there
  const aliases = file === 'propItem.txt' ? { nmaxrepair: 'nhardness' } : undefined;
  const values = file === 'propItem.txt' ? ITEM_PATCHES : undefined;
  const costScale = file === 'propItem.txt' && EQUIP_PRICE !== 1 ? { factor: EQUIP_PRICE, applies: isEquipment } : undefined;
  const v15Rows = file === 'propItem.txt' ? V15_RARES : undefined;
  const v15Blank = ['dwrefertarget1'];
  tables.push(
    convertWide(
      V6,
      V15,
      OUT,
      { file, stem, idRe, isDefined, undefinedValue, aliases, values, costScale, v15Rows, v15Blank, textCols: ['szname', 'szcomment'] },
      report.tables,
    ),
  );
}
// propMover: V15 reads its `dwVerticalRate` column as `fFrame` (`ProjectCmn.cpp:195`, `__AI_0509`), the factor of the
// v9 walk animation that follows the move speed (`Mover.cpp:3827`); v6 had no such factor (the walk plays at the
// animation speed alone) and its column is the old, unused vertical rate. `0` is the v9 code's "no factor" value.
const MOVER_FIXED = { dwverticalrate: '0' };
// Marked text patches (the user's decision of 2026-12-02): the guards' names as the later official English data has
// them (V15 propMover.txt.txt IDS_PROPMOVER_TXT_000734 / 000736, about 2009; the 2010 gpotato wiki also says
// "Guardian NPC"). The 2006 client's own English text is "Guardian Npc" / "ChaoGuardian Npc".
const MOVER_TEXTS = {
  MI_GUARDIAN: { szname: ['Guardian Npc', 'Guardian NPC', 'the later official English name (V15)'] },
  MI_CHAOGUARDIAN: { szname: ['ChaoGuardian Npc', 'Chaos Guardian NPC', 'the later official English name (V15)'] },
};
for (const [file, stem, idRe, textCols, ver, fixed, texts, v15Rows] of [
  ['propMover.txt', 'PROPMOVER_TXT', /^MI_/, ['szname', 'szcomment'], false, MOVER_FIXED, MOVER_TEXTS],
  // the EXP box came during 2006 (after the January data): its row, model and texts are V15's
  ['propCtrl.txt', 'PROPCTRL_TXT', /^CI_/, ['szname', 'szcomment'], false, undefined, undefined, ['CI_EXPBOX']],
  ['propMotion.txt', 'PROPMOTION_TXT', /^MOT_/, ['szname', 'szdesc'], true],
]) {
  tables.push(convertNarrow(V6, V15, OUT, { file, stem, idRe, isDefined, textCols, ver, fixed, texts, v15Rows }, report.tables));
}
convertSkillAdd(V6, V15, OUT, report.tables);
convertJob(V6, V15, OUT, report.tables);

// propKarma.txt (the karma grades of the pre-v8 PK system): v6 writes six quoted names and six quoted comments per row
// (`"""Glorious"""`), V15 one IDS key each. The numbers are the same in both (V15 kept the table for its `__VER < 8`
// code); the English name becomes the key's text.
{
  const { text, bom } = read(findCi(V6, 'propKarma.txt'));
  const t = new StringTable('PROPKARMA_TXT', 'propKarma.txt.txt');
  const out = [];
  let rows = 0;
  for (const line of text.split('\n')) {
    const cells = line.replace(/\r$/, '').split('\t').map((c) => c.trim());
    if (line.startsWith('//') || !/^-?\d+$/.test(cells[0] ?? '')) {
      out.push(line.replace(/\r$/, ''));
      continue;
    }
    const unq = (c) => c.replace(/^"+|"+$/g, '');
    // nGrade, 6 names, 15 numbers, 6 comments
    const [grade, , eng, , , , , ...rest] = cells;
    const nums = rest.slice(0, 15);
    const comment = unq(rest[16] ?? '');
    out.push([grade, t.add(unq(eng)), ...nums, t.add(comment)].join('\t'));
    rows++;
  }
  if (rows !== 13) throw new Error(`propKarma.txt: ${rows} rows, expected 13`);
  write(join(OUT, 'propKarma.txt'), out.join('\n'), bom);
  t.save(OUT);
  tables.push(t);
  report.notes.push(`propKarma.txt: ${rows} grades in the V15 layout`);
}

// expTable.inc: v6's expCharacter has rows for levels 0-200 (201), the loader holds 200; the level-200 row goes (the
// cap is 120 anyway). Everything else in the file is as v6 has it.
{
  const { text, bom } = read(findCi(V6, 'expTable.inc'));
  const lines = text.split('\n');
  const start = lines.findIndex((l) => /^expCharacter\b/.test(l));
  let rows = 0;
  let dropped = null;
  for (let i = start + 1; i < lines.length && lines[i].trim() !== '}'; i++) {
    if (!/^\s*\d/.test(lines[i])) continue;
    if (++rows > 200) {
      dropped = lines[i].trim();
      lines.splice(i, 1);
      i--;
    }
  }
  write(join(OUT, 'expTable.inc'), lines.join('\n'), bom);
  report.notes.push(`expTable.inc: expCharacter cut to 200 rows (dropped: ${dropped})`);
}

// ---- 3. scripts with inline language lists -------------------------------------------------------------------------
const stemOf = (rel) => rel.split('/').pop().replace(/\.[^.]+$/, '').replace(/[^A-Za-z0-9]+/g, '_').toUpperCase();
const tableFile = (rel) => rel.replace(/\.[^./]+$/, '') + '.txt.txt';
const rootFiles = walk(V6, (r) => !r.includes('/')).map((r) => r);
const pick = (re) => rootFiles.filter((r) => re.test(r));
const quoted = [
  ...pick(/^character(-etc|-school)?\.inc$/i),
  ...pick(/^propQuest.*\.inc$/i),
  ...pick(/^propGuildQuest\.inc$/i),
  ...pick(/^World\.inc$/i),
  ...pick(/^etc\.inc$/i),
  ...pick(/^Constant\.inc$/i),
  ...pick(/^propItemEtc\.inc$/i),
];
// resdata.inc (window layouts) is V15's with the 2006 blocks of the windows the client knows in both forms (lib/windows.mjs).
// ResData.h is V15's: v6's gives 9 control ids other values than the code was generated with, so v6's controls go by name.
const fromV15 = ['ResData.h', 'resdata.inc', 'resData.txt.txt'];
const blocks = [...pick(/^textClient\.inc$/i), ...walk(V6, (r) => /^Client\/[^/]+\.inc$/i.test(r))];
for (const rel of quoted) {
  const { text, bom } = read(join(V6, rel));
  const t = new StringTable(`${stemOf(rel)}_INC`, tableFile(rel));
  write(join(OUT, rel), rewriteSix(rewriteQuoted(text, t), t), bom);
  t.save(OUT);
  tables.push(t);
  report.scripts.push({ file: rel, form: 'quoted', keys: t.rows.length, missingEnglish: t.missingEnglish });
}
// textClient.inc: the client texts V15 has and v6 lacks (1726: the labels of the V15 windows the web client shows, the character
// window's stat names among them) are appended with V15's English text and colour, so those windows have their labels
const v15Texts = () => {
  const strings = new Map();
  for (const line of read(findCi(V15, 'textClient.txt.txt')).text.split('\n')) {
    const tab = line.indexOf('\t');
    if (tab > 0) strings.set(line.slice(0, tab).trim(), line.slice(tab + 1));
  }
  const out = [];
  const re = /^(TID_\w+)[ \t]+(\S+)[ \t]*\n\{\s*\n\s*(IDS_\w+)\s*\n\}/gm;
  for (const m of read(findCi(V15, 'textClient.inc')).text.matchAll(re)) {
    out.push({ tid: m[1], color: m[2], text: strings.get(m[3]) ?? '' });
  }
  return out;
};
// help.inc finds its topic by the name in treeHelp.inc, and the English names of January 2006 differ in 44 places (17 are missing in the tree): the pairs
// are told by their Korean names, the tree's English wins, the topic's stands in where the tree has none
const runsOf = (text) => {
  const out = [];
  let depth = 0;
  text.split('\n').forEach((line, i) => {
    const l = line.trim();
    const m = /^LANG_(KOR|ENG)\b[ \t]*(.*)$/.exec(l);
    if (m?.[1] === 'KOR') out.push({ kor: m[2], eng: '', at: -1, depth });
    else if (m && out.length) Object.assign(out[out.length - 1], { eng: m[2], at: i });
    else if (l === '{') depth += 1;
    else if (l === '}') depth -= 1;
  });
  return out;
};
const helpText = (name) => read(findCi(V6, `Client/${name}`)).text;
const helpKeys = runsOf(helpText('help.inc')).filter((r) => r.depth === 0);
const treeKeys = runsOf(helpText('treeHelp.inc'));
const alignHelp = (rel, text) => {
  const isTree = /treeHelp\.inc$/i.test(rel);
  if (!isTree && !/\/help\.inc$/i.test(rel)) return text;
  const [mine, other] = isTree ? [treeKeys, helpKeys] : [helpKeys, treeKeys];
  const byKorean = new Map(other.filter((r) => r.eng).map((r) => [r.kor, r.eng]));
  const lines = text.split('\n');
  for (const r of mine) {
    const eng = byKorean.get(r.kor);
    if (r.at >= 0 && eng && (!isTree || !r.eng)) lines[r.at] = lines[r.at].replace(/LANG_ENG.*/, () => `LANG_ENG ${eng}`);
  }
  return lines.join('\n');
};
// Marked text patches (the user's decision of 2026-12-03): the stats in the tooltip of the character selection as the other windows of the
// January 2006 client name them (TID_TOOLTIP_STR ...). Its own English there is an odd translation ("Strength" is the stamina); V15
// has Strength / Stamina / Dexterity / Intelligence
const CLIENT_TEXTS = {
  TID_GAME_TOOL_EX_STR: ['Power : %d', 'STR : %d'],
  TID_GAME_TOOL_EX_STA: ['Strength : %d', 'STA : %d'],
  TID_GAME_TOOL_EX_DEX: ['Alacrity : %d', 'DEX : %d'],
  TID_GAME_TOOL_EX_INT: ['Intelligence : %d', 'INT : %d'],
};
const patchClientTexts = (text) => {
  const textPatches = [];
  for (const [id, [from, to]] of Object.entries(CLIENT_TEXTS)) {
    const re = new RegExp(String.raw`^(${id}[ \t][^{]*\{[^}]*?LANG_ENG[ \t]+)([^\r\n]*)`, 'm');
    const v6 = re.exec(text)?.[2].trim();
    if (v6 !== from) throw new Error(`textClient.inc ${id}: the text patch expects "${from}", the v6 data has "${v6}"`);
    text = text.replace(re, (_, head) => head + to);
    textPatches.push({ id, from, to, why: 'the names the other windows use' });
  }
  return { text, textPatches };
};
for (const rel of blocks) {
  const { text: raw, bom } = read(join(V6, rel));
  // `/* 20040506 */LANG_KOR ...`: a comment in front of a language line hid it (faq.inc, instantHelp.inc)
  const aligned = alignHelp(rel, raw).replace(/^([ \t]*)\/\*[^\n]*?\*\/(?=LANG_)/gm, '$1');
  const { text, textPatches } = /^textClient\.inc$/i.test(rel) ? patchClientTexts(aligned) : { text: aligned };
  const t = new StringTable(`${stemOf(rel)}_INC`, tableFile(rel));
  let converted = rewriteQuoted(rewriteBlocks(text, t), t);
  if (/^textClient\.inc$/i.test(rel)) {
    // ids V15 reused for something else: v6's text does not fit V15's window (TID_TOOLTIP_DEFENCE was the tooltip "Defensive Rate",
    // V15's character window prints it as the label "DEF")
    const REUSED = new Set(['TID_TOOLTIP_DEFENCE']);
    for (const tid of REUSED) {
      converted = converted.replace(new RegExp(String.raw`^${tid}[ \t]+\S+[ \t]*\n\{\s*\n\s*IDS_\w+\s*\n\}\n?`, 'm'), '');
    }
    const have = new Set([...converted.matchAll(/^(TID_\w+)/gm)].map((m) => m[1]));
    const later = v15Texts();
    const added = later.filter((b) => !have.has(b.tid));
    // texts v6 has in Korean only (five in January 2006, "piercing succeeded" among them): V15's English
    const korean = new Set([...text.replace(/\r/g, '').matchAll(/^(TID_\w+)[^\n]*\n\{\s*LANG_KOR[ \t]+\S/gm)].map((m) => m[1]));
    const rows = new Map(t.rows.map((r) => [r[0], r]));
    const filled = [];
    for (const m of converted.matchAll(/^(TID_\w+)[ \t]+\S+[ \t]*\n\{\s*\n\s*(IDS_\w+)\s*\n\}/gm)) {
      const row = rows.get(m[2]);
      const en = later.find((b) => b.tid === m[1])?.text.trim();
      if (!row || row[1].trim() || !en || !korean.has(m[1])) continue;
      row[1] = en;
      filled.push(m[1]);
    }
    report.notes.push(`textClient.inc: English of V15 for ${filled.join(', ')}`);
    converted += '\n// ---- from V15 (convert.mjs): texts v6 does not have ----\n';
    for (const b of added) converted += `${b.tid} ${b.color}\n{\n\t${t.add(b.text)}\n}\n\n`;
    report.notes.push(`textClient.inc: ${added.length} texts v6 lacks taken from V15 (English)`);
  }
  write(join(OUT, rel), converted, bom);
  t.save(OUT);
  tables.push(t);
  report.scripts.push({ file: rel, form: 'block', keys: t.rows.length, missingEnglish: t.missingEnglish, ...(textPatches ? { textPatches } : {}) });
}
const v15Strings = [];
// the texts of the 2006 windows go to the end of V15's resData.txt.txt: the server reads a fixed list of tables (flyff-script strings.rs)
const windowTexts = new StringTable('RESDATA_V6_INC', 'resData.txt.txt');
for (const rel of fromV15) {
  const p = findCi(V15, rel);
  if (!p) throw new Error(`V15 has no ${rel}`);
  const { text, bom } = read(p);
  let body = text;
  if (/^resdata\.inc$/i.test(rel)) {
    const ids = new Set([...read(findCi(V15, 'ResData.h')).text.matchAll(/^#define\s+(\w+)/gm)].map((m) => m[1]));
    body = mergeWindows(text, read(findCi(V6, 'resdata.inc')).text, (n) => ids.has(n), (b) => rewriteBlocks(b, windowTexts));
  }
  if (/^resData\.txt\.txt$/i.test(rel)) {
    body = `${text.trimEnd()}\n${windowTexts.rows.map(([k, v]) => `${k}\t${v}`).join('\n')}\n`;
  }
  write(join(OUT, rel), body, bom);
  if (/\.txt\.txt$/i.test(rel)) v15Strings.push(rel);
}
report.notes.push(`taken from V15: ${fromV15.join(', ')} (resdata.inc with the 2006 windows of lib/windows.mjs)`);
// the UI images: V15's flat Theme/ (the web client asks for theme/buttlogin.bmp), with the 2006 files of V6_ART over it
cpSync(findCi(V15, 'Theme'), join(OUT, 'Theme'), { recursive: true });
for (const [dir, file] of V6_ART) {
  const from = findCi(V6, `Theme/${dir}/${file}`);
  if (!from) throw new Error(`v6 has no Theme/${dir}/${file}`);
  cpSync(from, findCi(OUT, `Theme/${file}`) ?? join(OUT, 'Theme', file));
}
report.notes.push(`Theme/ taken from V15, with ${V6_ART.length} files of the 2006 client over it`);

// the EXP box (`CI_EXPBOX`, crates/flyff-game/src/world/ctrl/exp_box.rs): the model row after v6's last ctrl, the model and its texture
{
  const { text, bom } = read(findCi(V6, 'mdlDyna.inc'));
  const row = read(findCi(V15, 'mdlDyna.inc')).text.split('\n').find((l) => /\bCI_EXPBOX\b/.test(l));
  const last = text.match(/^.*\bCI_DUDKWARP4\b.*$/m)?.[0];
  if (!row || !last || /\bCI_EXPBOX\b/.test(text)) throw new Error('mdlDyna.inc: the EXP box row does not fit');
  let body = text.replace(last, () => `${last}\n${row}`);
  for (const f of ['Model/Ctrl_GenGhost.o3d', 'Model/Texture/Ctrl_GenGhost.dds'])
    cpSync(findCi(V15, f), join(OUT, f), { recursive: true });
  report.notes.push('the EXP box (CI_EXPBOX) taken from V15: propCtrl.txt and mdlDyna.inc rows, Ctrl_GenGhost.o3d, .dds');

  // the rares (lib/rares.mjs): their model rows after the last v6 weapon set row; the models, parts, textures and icons v6 lacks
  const rare = rareModels(V6, V15, OUT, body, 'II_WEA_SWO_SET01', V15_RARES);
  body = rare.body;
  write(join(OUT, 'mdlDyna.inc'), body, bom);
  report.notes.push(`the rares taken from V15: ${rare.rows} propItem and mdlDyna rows (weapons and the green sets), ${rare.files} model, texture and icon files`);
}

// the element glows of water, wind and earth weapons (the client's `CPartsFire`, `web/src/render/sfx/weaponGlow.ts`; electricity's
// beam textures `etc_elec01..18.tga` are in the January data): the January data
// names `sfx_ItemWater01` / `sfx_ItemWind01` / `sfx_ItemEarth01` in mdlDyna.inc but ships only the fire one (before the
// `__XEFFECT1006` switch every element glowed with fire; the per-element glows came with a later 2006 patch, the user's memory:
// "element glow for weapons (varied by element)"): the three files and their textures from V15
{
  let n = 0;
  for (const el of ['Water', 'Wind', 'Earth']) {
    const sfx = findCi(V15, `SFX/sfx_Item${el}01.sfx`);
    if (!sfx) throw new Error(`V15 has no sfx_Item${el}01.sfx`);
    const tex = [...readFileSync(sfx).toString('latin1').matchAll(/[A-Za-z0-9_-]+\.dds/gi)].map((m) => m[0]);
    for (const rel of [`SFX/${sfx.split(/[\\/]/).pop()}`, ...tex.map((t) => `SFX/Texture/${t}`)]) {
      if (findCi(V6, rel)) continue;
      const src = findCi(V15, rel);
      if (!src) throw new Error(`V15 has no ${rel}`);
      cpSync(src, join(OUT, rel.split('/').slice(0, -1).concat(src.split(/[\\/]/).pop()).join('/')), { recursive: true });
      n++;
    }
  }
  report.notes.push(`the water, wind and earth weapon glows taken from V15: ${n} SFX and texture files`);
}

// the rare sets' bonuses and the rares' drops (lib/rares.mjs)
{
  const sets = rareSets(V15, OUT, V15_RARES);
  // the 110 / 116 sets and the 107-120 weapons: no 2006 range reached past 104 (Giant Kern and Giant Glaphan take them)
  const ranges = { MI_KERN4: [90, 104, 110], MI_GLAPHAN4: [95, 104, 120] };
  // V15's dungeon Meteonyker (Volkane, a later world) drops the green sets: v6's Meteonyker takes its lines
  const alias = { MI_DU_METEONYKER2: 'MI_DU_METEONYKER' };
  // Flyff Universe's bands (the user, 2026-12-08: "we will just use universes guide") where the January data has none: the green
  // sets 60-105, the shields, the giants' rare weapon lines (the 5-45 sets and weapons: its own propDropEvent.inc)
  const v6Armor = [
    ...stripBlockComments(read(findCi(V6, 'propItem.txt')).text).matchAll(
      /^\s*(II_ARM_[MF]_(?:VAG_(?:HELMET|SUIT|GAUNTLET|BOOTS)04|[A-Z]{3}_(?:HELMET|SUIT|GAUNTLET|BOOTS)_SET_0[1-3]))\s/gm,
    ),
  ].map((m) => m[1]);
  const armor = [...v6Armor, ...V15_RARES.filter((id) => id.startsWith('II_ARM_'))];
  const bands = universeBands(armor);
  const drops = rareDrops(V6, V15, OUT, V15_RARES, ranges, alias, bands.giants);
  const events = rareEvents(V6, OUT, bands.events);
  report.notes.push(
    `rares: ${sets} set bonuses; ${drops.lines} drop lines on ${drops.monsters} monsters (Meteonyker, the giants); ${events} propDropEvent lines (Universe's bands: green sets 60-105, shields); ${drops.widened} DropKind ranges widened`,
  );
}

// ---- 4. worlds: .rgn text and numeric ids ---------------------------------------------------------------------------
// respawn lines: `respawnN <object type> <id> ...`; OT_ITEM 4 and OT_MOVER 5 hold item and mover ids
const OT_FAMILY = { 4: 'II', 5: 'MI', 2: 'CI' };
for (const rel of walk(join(V6, 'World'), (r) => /\.rgn$/i.test(r))) {
  const path = join(V6, 'World', rel);
  const { text, bom } = read(path);
  const world = rel.split('/')[0];
  const t = new StringTable(`${world.toUpperCase()}_RGN`, `World/${world}/${world}.txt.txt`);
  let moved = 0;
  const body = rewriteBlocks(text, t)
    .split('\n')
    .map((line) => {
      const m = /^(\s*respawn\d*\s+)(\d+)(\s+)(\d+)(.*)$/.exec(line);
      if (!m) return line;
      const f = OT_FAMILY[m[2]];
      const to = f ? cmp.remap.get(`${f}:${m[4]}`) : undefined;
      if (to === undefined) return line;
      moved++;
      return `${m[1]}${m[2]}${m[3]}${to}${m[5]}`;
    })
    .join('\n');
  write(join(OUT, 'World', rel), body, bom);
  t.save(OUT);
  tables.push(t);
  report.rgn.push({ file: `World/${rel}`, keys: t.rows.length, missingEnglish: t.missingEnglish, idsTranslated: moved });
}

// the world map (key M): v6 has no continent outlines (`.wld.cnt`), and without them the client knows no map anywhere. A convenience
// (the user's developer decision, 2026-12-02): the M-key map came with v7. The outlines are V15's (the same 30 x 30 land with the
// same coordinates), without the blocks that bring their own sky and fog (`C_useEnvir 1`: Estia, which v6 does not have)
{
  const { text, bom } = read(findCi(V15, 'World/WdMadrigal/WdMadrigal.wld.cnt'));
  const kept = text.replace(/Continent BEGIN[\s\S]*?Continent END\s*/g, (b) => (/^C_useEnvir\s+1$/m.test(b) ? '' : b));
  const names = [...kept.matchAll(/^C_name\s+(\S+)/gm)].map((m) => m[1]);
  if (!names.includes('Flaris') || !names.includes('Saint')) throw new Error(`the V15 continents changed: ${names}`);
  write(join(OUT, 'World', 'WdMadrigal', 'WdMadrigal.wld.cnt'), kept, bom);
  report.notes.push(`WdMadrigal.wld.cnt taken from V15 for the world map: ${names.join(', ')}`);
}

// ---- 4b. NPC dialogs: the v6 dialog files -> Lua (format 2) and a WorldDialog.txt ----------------------------------
// v6 ran each NPC's `m_szDialog` file in the pre-v7 script interpreter; the files are not in the client. 0xCifra's v5
// server package has the English ones for every file v6's character.inc names (lib/dialog.mjs). The Lua goes to
// <home>/npc (the profile points `paths.npc_scripts_dir` there), the line table to the overrides.
{
  const DIALOGS = arg(
    '--dialogs',
    process.env.FLYFF_V6_DIALOGS ?? 'E:/Flyff/_extracted/FV5_VS2022_0xCifra/Run/Server/Resource/Dialog/English',
  );
  const NPC_OUT = join(HOME, 'npc');
  if (existsSync(NPC_OUT)) rmSync(NPC_OUT, { recursive: true, force: true });
  const dialog = { source: DIALOGS, scripts: 0, companions: 0, missing: [], failed: [], unknownFunctions: {}, problems: [], texts: 0 };
  if (!existsSync(DIALOGS)) {
    dialog.failed.push(`no dialog folder at ${DIALOGS}: the NPCs have no dialogs`);
  } else {
    const helpers = loadHelpers(join(REPO, 'crates', 'flyff-lua', 'src', 'npc', 'helper.rs'));
    const base = read(findCi(V15, 'WorldDialog.txt')).text.replace(/\n$/, '').split('\n');
    const lines = new DialogLines(base);
    const chr = read(findCi(V6, 'character.inc')).text;
    const files = [...new Set([...chr.matchAll(/m_szDialog\s*=\s*"([^"]+)"/g)].map((m) => m[1]))].sort();
    const out = { unknown: new Map(), arity: [] };
    const manifest = [];
    for (const name of files) {
      const p = findCi(DIALOGS, name);
      if (!p) {
        dialog.missing.push(name);
        continue;
      }
      const stem = name.replace(/\.txt$/i, '').toLowerCase();
      // `LoadScript` also loads `<name>-*.txt` from the same folder, after the file itself
      const companions = readdirSync(DIALOGS)
        .filter((f) => f.toLowerCase().startsWith(`${stem}-`) && f.toLowerCase().endsWith('.txt'))
        .sort();
      const sources = [name, ...companions].map((f) => ({ name: f, text: read(join(DIALOGS, f)).text }));
      sources[0].text = read(p).text;
      dialog.companions += companions.length;
      try {
        const r = transpile(sources, stem, helpers, lines, out);
        mkdirSync(NPC_OUT, { recursive: true });
        writeFileSync(join(NPC_OUT, `${stem}.lua`), r.lua);
        manifest.push(`${createHash('sha256').update(r.lua).digest('hex')}  ${stem}.lua`);
        dialog.scripts++;
      } catch (e) {
        dialog.failed.push(`${name}: ${e.message}`);
      }
    }
    if (manifest.length) writeFileSync(join(NPC_OUT, 'MANIFEST.txt'), `${manifest.sort((a, b) => a.slice(66).localeCompare(b.slice(66))).join('\n')}\n`);
    dialog.unknownFunctions = Object.fromEntries([...out.unknown.entries()].sort((a, b) => b[1] - a[1]));
    dialog.problems = out.arity;
    dialog.texts = lines.added;
    dialog.unencodable = lines.unencodable;
    // windows-1252, CRLF (as V15's file)
    writeFileSync(join(OUT, 'WorldDialog.txt'), encodeCp1252(`${lines.lines.join('\r\n')}\r\n`));
  }
  report.dialogs = dialog;
}

// the two bosses with the 2006 rares (Clockworks: SET01 weapons and suits, unique jewels; Meteonyker: the same and the green
// sets): no v6 world spawns them (event bosses in 2006; Meteonyker's Volkane came later). Claude's call (2026-12-08, the user
// left place and timer open): on the grounds of Giant Hoppre (80) and Giant Luia (95) in Darkon, one each, every 4 hours.
{
  const n = rareSpawns(OUT, 'World/WdMadrigal/WdMadrigal.rgn', [
    { id: 164, x: 2576.656738, y: 44.977325, z: 4571.216797, secs: 14400, r: 20 }, // MI_CLOCKWORK1
    { id: 715, x: 3018.160889, y: 90.806107, z: 3074.677246, secs: 14400, r: 20 }, // MI_DU_METEONYKER
  ]);
  report.notes.push(`rares: ${n} boss spawns (Clockworks, Meteonyker) in WdMadrigal`);
}

// ---- 5. Masquerade.prj: v6's, with a string line per table ----------------------------------------------------------
{
  const { text, bom } = read(findCi(V6, 'Masquerade.prj'));
  const lines = text.split('\n');
  const lastDefine = lines.reduce((at, l, i) => (/^\s*define\b/.test(l) ? i : at), 0);
  const strings = [...tables.filter((t) => t.rows.length).map((t) => t.file), ...v15Strings].map(
    (f) => `string\t"${f.split('/').join('\\')}"`,
  );
  lines.splice(lastDefine + 1, 0, '', ...strings);
  write(join(OUT, 'Masquerade.prj'), lines.join('\n'), bom);
  report.notes.push(`Masquerade.prj: ${strings.length} string tables`);
}

// ---- 5b. typo fixes (text-fixes.tsv): a custom addition, off unless V6_TEXT_FIXES=1 (the user's decision of 2026-12-05) ----
if (textFixesEnabled(args, join(HERE, 'config.env'), HOME)) {
  const rows = loadTextFixes(join(HERE, 'text-fixes.tsv'));
  report.textFixes = applyTextFixes(OUT, rows, join(HOME, 'npc'));
} else {
  report.textFixes = 'off';
}

// ---- 6. self-checks: known English texts landed in their tables (a wrong language column fails here) -------------
{
  const expect = [
    ['etc.txt.txt', 'Vagrant'],
    ['etc.txt.txt', 'General'],
    ['character.txt.txt', 'Lui'],
    ['propItem.txt.txt', 'Wooden Sword'],
    ['propMover.txt.txt', 'Aibatt'],
    ['propMover.txt.txt', 'Chaos Guardian NPC'],
    ['propSkill.txt.txt', 'Clean Hit'],
    ['textClient.txt.txt', 'Navigator'],
    ['propKarma.txt.txt', 'ColdHearted'],
  ];
  const bad = [];
  for (const [file, text] of expect) {
    const t = tables.find((x) => x.file.toLowerCase() === file.toLowerCase());
    if (!t || !t.rows.some(([, v]) => v.includes(text))) bad.push(`${file}: no "${text}"`);
  }
  if (bad.length) throw new Error(`self-check failed: ${bad.join('; ')}`);
}

write(join(HOME, 'convert-report.json'), JSON.stringify(report, null, 2), false);
console.log(`v6 converted into ${OUT}`);
for (const t of report.tables)
  console.log(
    `  ${t.file.padEnd(22)} rows ${String(t.rows).padStart(5)}` +
      (t.skippedUndefinedIds?.length ? `, ${t.skippedUndefinedIds.length} undefined ids skipped` : '') +
      (t.v15ColumnsWithoutV6Source?.length ? `, ${t.v15ColumnsWithoutV6Source.length} V15 columns defaulted` : '') +
      (t.missingEnglish ? `, ${t.missingEnglish} without English text` : ''),
  );
const miss = report.scripts.reduce((n, s) => n + s.missingEnglish, 0);
console.log(`  scripts: ${report.scripts.length} files, ${report.scripts.reduce((n, s) => n + s.keys, 0)} texts (${miss} without English)`);
console.log(`  worlds: ${report.rgn.length} .rgn, ${report.rgn.reduce((n, r) => n + r.idsTranslated, 0)} respawn ids translated`);
console.log(`  defines: ${report.defines.appended} v6-only names appended, ${renumbered.length} renumbered, ${skippedDefines.length} skipped`);
if (report.dialogs) {
  const d = report.dialogs;
  console.log(
    `  dialogs: ${d.scripts} NPC scripts (+${d.companions} companion files), ${d.texts} texts added to WorldDialog.txt` +
      `, ${Object.keys(d.unknownFunctions).length} unsupported functions, ${d.problems.length} problems` +
      (d.missing.length ? `, ${d.missing.length} files missing` : '') +
      (d.failed.length ? `, ${d.failed.length} FAILED` : ''),
  );
}
console.log(
  report.textFixes === 'off'
    ? '  text fixes: off (the Play settings page of the admin console, or V6_TEXT_FIXES=1, turn them on)'
    : `  text fixes: ${report.textFixes.applied} applied in ${report.textFixes.files} files (profiles/v6/text-fixes.tsv)` +
        (report.textFixes.scripts ? `, ${report.textFixes.merged.length} dialogue lines merged, ${report.textFixes.scripts} NPC scripts re-pointed` : ''),
);
console.log(`  report: ${join(HOME, 'convert-report.json')}`);
// an NPC whose dialog failed has none at all: fail the run, not only the summary line (review T2)
if (report.dialogs.failed.length) {
  for (const f of report.dialogs.failed) console.error(`  FAILED: ${f}`);
  process.exitCode = 1;
}
