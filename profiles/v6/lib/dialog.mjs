// The v6 NPC dialog scripts -> the Lua the server runs (format 2, crates/flyff-lua/src/npc/mod.rs).
//
// v6 (before `__REMOVE_SCIRPT_060712`, v7) ran each NPC's dialog file in the `CScript` interpreter: C-like blocks
// `"key" { statements }` (optionally inside `Script { }`), calls of the ScriptLib functions with the texts inline
// (`Say( "..." )`, `AddKey( "Introduction" )`). The rewrite's runtime calls Lua functions keyed by `WorldDialog.txt`
// line ids and resolves text arguments the same way, so every text becomes a line of a generated `WorldDialog.txt`
// ([`DialogLines`]: V15's file first, so its 46 key lines keep their numbers, then the v6 texts), and each block a
// function at the line of its key text.
//
// The language: `if`/`else`, `switch` (`case n:` / `default:`, `break`, fall-through), `return [expr];`, `{ }`,
// `int x [= e];`, `x = e;`, `x += e;`, `x -= e;`, calls, `== != < <= > >= && || !`, `+ - * / %`, numbers, define
// names. A condition is C truth (`~= 0`); `TRUE`/`FALSE` are 1/0. A call of a function the runtime does not have is
// left out (a comment) and counts as 0 in an expression; the report lists them.

import { readFileSync } from 'node:fs';

// ---- the helper table of the runtime ---------------------------------------------------------------------------------

/** `name -> { params: ['Int'|'Float'|'TextId'], arities: [n], variadic, value }` from crates/flyff-lua/src/npc/helper.rs. */
export function loadHelpers(helperRs) {
  const out = new Map();
  const re = /^\s*([A-Za-z_]+)\s+\[([^\]]*)\]\s+&\[([^\]]*)\],\s*(true|false),\s*(true|false),/gm;
  for (const m of readFileSync(helperRs, 'utf8').matchAll(re)) {
    out.set(m[1], {
      params: m[2].split(',').map((s) => s.trim()).filter(Boolean),
      arities: m[3].split(',').map((s) => Number(s.trim())),
      variadic: m[4] === 'true',
      value: m[5] === 'true',
    });
  }
  return out;
}

// ---- WorldDialog.txt -------------------------------------------------------------------------------------------------

/** The generated line table: the base lines (V15's file), then each new text once. `id(text)` is the first line with it. */
export class DialogLines {
  constructor(baseLines) {
    this.lines = [...baseLines];
    this.first = new Map();
    this.lines.forEach((t, i) => {
      if (!this.first.has(t)) this.first.set(t, i);
    });
    this.added = 0;
    this.unencodable = 0;
  }

  id(text) {
    const t = toCp1252(text, this);
    const have = this.first.get(t);
    if (have !== undefined) return have;
    this.lines.push(t);
    this.first.set(t, this.lines.length - 1);
    this.added++;
    return this.lines.length - 1;
  }
}

// WorldDialog.txt is read as windows-1252 (flyff-vfs): characters outside it become '?'
const CP1252_EXTRA = new Set('€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ');
function toCp1252(text, counter) {
  let bad = false;
  const s = [...text]
    .map((c) => {
      const n = c.codePointAt(0);
      if (n < 0x80 || (n >= 0xa0 && n <= 0xff) || CP1252_EXTRA.has(c)) return c;
      bad = true;
      return '?';
    })
    .join('');
  if (bad) counter.unencodable++;
  return s;
}

// ---- lexer -----------------------------------------------------------------------------------------------------------

const PUNCT = ['+=', '-=', '==', '!=', '<=', '>=', '&&', '||', '{', '}', '(', ')', ';', ',', ':', '=', '<', '>', '!', '+', '-', '*', '/', '%'];

function lex(src, file) {
  const toks = [];
  let i = 0;
  let line = 1;
  const n = src.length;
  while (i < n) {
    const c = src[i];
    if (c === '\n') {
      line++;
      i++;
      continue;
    }
    if (/\s/.test(c)) {
      i++;
      continue;
    }
    if (c === '/' && src[i + 1] === '/') {
      while (i < n && src[i] !== '\n') i++;
      continue;
    }
    if (c === '/' && src[i + 1] === '*') {
      const end = src.indexOf('*/', i + 2);
      const stop = end < 0 ? n : end + 2;
      for (let k = i; k < stop; k++) if (src[k] === '\n') line++;
      i = stop;
      continue;
    }
    if (c === '"') {
      // no escapes: the string ends at the next quote (the CScript scanner)
      const end = src.indexOf('"', i + 1);
      if (end < 0) throw new Error(`${file}:${line}: unterminated string`);
      const text = src.slice(i + 1, end);
      toks.push({ t: 'str', v: text.replace(/\r?\n/g, ' '), line });
      for (const ch of text) if (ch === '\n') line++;
      i = end + 1;
      continue;
    }
    const num = /^(0[xX][0-9a-fA-F]+|\d+\.\d*f?|\d+)/.exec(src.slice(i, i + 24));
    if (num) {
      const raw = num[1];
      toks.push({ t: 'num', v: raw.includes('.') ? Number(raw.replace(/f$/, '')) : Number(raw), line });
      i += raw.length;
      continue;
    }
    const id = /^[A-Za-z_][A-Za-z0-9_]*/.exec(src.slice(i, i + 80));
    if (id) {
      toks.push({ t: 'id', v: id[0], line });
      i += id[0].length;
      continue;
    }
    const p = PUNCT.find((q) => src.startsWith(q, i));
    if (!p) throw new Error(`${file}:${line}: unexpected character '${c}'`);
    toks.push({ t: 'p', v: p, line });
    i += p.length;
  }
  toks.push({ t: 'eof', v: '', line });
  return toks;
}

// ---- parser ----------------------------------------------------------------------------------------------------------

class Parser {
  constructor(toks, file) {
    this.toks = toks;
    this.i = 0;
    this.file = file;
    this.dropped = [];
  }
  peek(k = 0) {
    return this.toks[this.i + k];
  }
  next() {
    return this.toks[this.i++];
  }
  is(t, v) {
    const x = this.peek();
    return x.t === t && (v === undefined || x.v === v);
  }
  eat(t, v) {
    if (this.is(t, v)) return this.next();
    return null;
  }
  want(t, v) {
    const x = this.next();
    if (x.t !== t || (v !== undefined && x.v !== v)) {
      throw new Error(`${this.file}:${x.line}: expected ${v ?? t}, found '${x.v || x.t}'`);
    }
    return x;
  }

  /**
   * `CScriptDialog::LoadScript`: everything before the first string is skipped (a `Script {` wrapper, comments), then
   * `"key" { ... }` blocks as long as they follow one another. Returns `[{ key, body, line }]`.
   */
  file_() {
    const blocks = [];
    while (!this.is('eof') && !this.is('str')) this.next();
    while (this.is('str')) {
      const k = this.next();
      this.want('p', '{');
      blocks.push({ key: k.v, body: this.stmts(), line: k.line });
      this.want('p', '}');
    }
    // what may follow: the wrapper's closing brace
    while (this.eat('p', '}'));
    if (!this.is('eof')) this.dropped.push(`${this.file}:${this.peek().line}: text after the last block ignored`);
    return blocks;
  }

  /** Statements up to a closing brace (or a `case`/`default` inside a switch). */
  stmts(inSwitch = false) {
    const out = [];
    while (!this.is('p', '}') && !this.is('eof')) {
      if (inSwitch && (this.is('id', 'case') || this.is('id', 'default'))) break;
      const s = this.stmt();
      if (s) out.push(s);
    }
    return out;
  }

  stmt() {
    const x = this.peek();
    if (this.eat('p', ';')) return null;
    if (this.eat('p', '{')) {
      const body = this.stmts();
      this.want('p', '}');
      return { k: 'block', body };
    }
    if (x.t === 'id') {
      switch (x.v) {
        case 'if': {
          this.next();
          this.want('p', '(');
          const cond = this.expr();
          this.want('p', ')');
          const then = this.stmt();
          const els = this.eat('id', 'else') ? this.stmt() : null;
          // a second `else` (MaSa_Tina.txt): the interpreter skipped the block of an `else` it reached after a branch
          // had run, so it is dead code; parsed and dropped
          while (els && this.is('id', 'else')) {
            const at = this.next().line;
            this.stmt();
            this.dropped.push(`${this.file}:${at}: a second else (dead code) dropped`);
          }
          return { k: 'if', cond, then, els, line: x.line };
        }
        case 'switch': {
          this.next();
          this.want('p', '(');
          const subject = this.expr();
          this.want('p', ')');
          this.want('p', '{');
          const cases = [];
          while (!this.is('p', '}')) {
            if (this.eat('id', 'default')) {
              this.want('p', ':');
              cases.push({ value: null, body: this.stmts(true) });
            } else {
              this.want('id', 'case');
              const v = this.expr();
              this.want('p', ':');
              cases.push({ value: v, body: this.stmts(true) });
            }
          }
          this.want('p', '}');
          return { k: 'switch', subject, cases, line: x.line };
        }
        case 'break':
          this.next();
          this.want('p', ';');
          return { k: 'break' };
        case 'return': {
          this.next();
          if (!this.is('p', ';')) this.expr();
          this.want('p', ';');
          return { k: 'return' };
        }
        case 'int':
        case 'BOOL':
        case 'DWORD':
        case 'long': {
          this.next();
          const name = this.want('id').v;
          const init = this.eat('p', '=') ? this.expr() : { k: 'num', v: 0 };
          this.want('p', ';');
          return { k: 'local', name, init };
        }
        default:
          if (this.peek(1).t === 'p' && ['=', '+=', '-='].includes(this.peek(1).v)) {
            const name = this.next().v;
            const op = this.next().v;
            const value = this.expr();
            this.want('p', ';');
            return { k: 'assign', name, op, value };
          }
      }
    }
    const e = this.expr();
    this.want('p', ';');
    return { k: 'expr', e, line: x.line };
  }

  // precedence climbing: || && (== !=) (< <= > >=) (+ -) (* / %) unary primary
  expr() {
    return this.binary(0);
  }
  binary(level) {
    const LEVELS = [['||'], ['&&'], ['==', '!='], ['<', '<=', '>', '>='], ['+', '-'], ['*', '/', '%']];
    if (level === LEVELS.length) return this.unary();
    let left = this.binary(level + 1);
    while (this.peek().t === 'p' && LEVELS[level].includes(this.peek().v)) {
      const op = this.next().v;
      left = { k: 'bin', op, a: left, b: this.binary(level + 1) };
    }
    return left;
  }
  unary() {
    if (this.eat('p', '!')) return { k: 'not', a: this.unary() };
    if (this.eat('p', '-')) return { k: 'neg', a: this.unary() };
    return this.primary();
  }
  primary() {
    const x = this.next();
    if (x.t === 'num') return { k: 'num', v: x.v };
    if (x.t === 'str') return { k: 'str', v: x.v };
    if (x.t === 'p' && x.v === '(') {
      const e = this.expr();
      this.want('p', ')');
      return e;
    }
    if (x.t === 'id') {
      if (this.eat('p', '(')) {
        const args = [];
        if (!this.is('p', ')')) {
          do args.push(this.expr());
          while (this.eat('p', ','));
        }
        this.want('p', ')');
        return { k: 'call', name: x.v, args, line: x.line };
      }
      return { k: 'name', v: x.v };
    }
    throw new Error(`${this.file}:${x.line}: unexpected '${x.v || x.t}'`);
  }
}

// ---- emitter ---------------------------------------------------------------------------------------------------------

const RELATIONAL = new Set(['==', '!=', '<', '<=', '>', '>=']);

class Emitter {
  constructor(helpers, lines, file, report) {
    this.helpers = helpers;
    this.lines = lines;
    this.file = file;
    this.report = report;
    this.defines = new Set();
    this.locals = new Set();
    this.tmp = 0;
  }

  textId(e) {
    if (e.k === 'str') {
      const id = this.lines.id(e.v);
      const shown = e.v.length > 60 ? `${e.v.slice(0, 60)}...` : e.v;
      return { code: String(id), note: JSON.stringify(shown).replace(/\]\]/g, '] ]') };
    }
    return { code: this.num(e), note: null };
  }

  /** `e` as a Lua number expression. */
  num(e) {
    switch (e.k) {
      case 'num':
        return String(e.v);
      case 'str':
        // a text where a number is expected (a key string compared to a value): its line id
        return String(this.lines.id(e.v));
      case 'name':
        if (e.v === 'TRUE') return '1';
        if (e.v === 'FALSE' || e.v === 'NULL') return '0';
        if (this.locals.has(e.v)) return `l_${e.v}`;
        this.defines.add(e.v);
        return `C.${e.v}`;
      case 'call':
        return this.call(e, true) ?? '0';
      case 'neg':
        return `(-${this.num(e.a)})`;
      case 'not':
      case 'bin':
        if (e.k === 'bin' && !RELATIONAL.has(e.op) && e.op !== '&&' && e.op !== '||') {
          const op = e.op === '/' ? '//' : e.op;
          return `(${this.num(e.a)} ${op} ${this.num(e.b)})`;
        }
        return `(${this.cond(e)} and 1 or 0)`;
      default:
        throw new Error(`${this.file}: cannot emit ${e.k}`);
    }
  }

  /** `e` as a Lua boolean (C truth). */
  cond(e) {
    if (e.k === 'not') return `not (${this.cond(e.a)})`;
    if (e.k === 'bin' && (e.op === '&&' || e.op === '||')) {
      return `(${this.cond(e.a)} ${e.op === '&&' ? 'and' : 'or'} ${this.cond(e.b)})`;
    }
    if (e.k === 'bin' && RELATIONAL.has(e.op)) {
      const op = e.op === '!=' ? '~=' : e.op;
      return `${this.num(e.a)} ${op} ${this.num(e.b)}`;
    }
    return `${this.num(e)} ~= 0`;
  }

  /** A helper call; `null` (and a report entry) for a function the runtime lacks or a wrong argument count. */
  call(e, asValue) {
    const h = this.helpers.get(e.name);
    const n = e.args.length;
    if (!h) {
      this.report.unknown.set(e.name, (this.report.unknown.get(e.name) ?? 0) + 1);
      return null;
    }
    if (!(h.variadic ? n >= h.arities[0] : h.arities.includes(n))) {
      this.report.arity.push(`${this.file}:${e.line}: ${e.name} with ${n} arguments`);
      return null;
    }
    if (asValue && !h.value) this.report.arity.push(`${this.file}:${e.line}: ${e.name} used as a value`);
    const notes = [];
    const args = e.args.map((a, i) => {
      const kind = h.params[Math.min(i, h.params.length - 1)];
      if (kind === 'TextId' || (a.k === 'str' && kind !== 'Float')) {
        const t = this.textId(a);
        if (t.note) notes.push(t.note);
        return t.code;
      }
      return this.num(a);
    });
    this.notes = notes;
    return `d:${e.name}(${args.join(', ')})`;
  }

  block(stmts, ind) {
    return stmts.map((s) => this.stmt(s, ind)).filter((x) => x !== '').join('\n');
  }

  stmt(s, ind) {
    const pad = '  '.repeat(ind);
    switch (s.k) {
      case 'block':
        return this.block(s.body, ind);
      case 'expr': {
        if (s.e.k !== 'call') return `${pad}local _ = ${this.num(s.e)}`;
        this.notes = [];
        const c = this.call(s.e, false);
        if (c === null) return `${pad}-- left out: ${s.e.name}(...) (line ${s.line})`;
        return `${pad}${c}${this.notes.length ? ` -- ${this.notes.join(', ')}` : ''}`;
      }
      case 'local':
        this.locals.add(s.name);
        return `${pad}local l_${s.name} = ${this.num(s.init)}`;
      case 'assign': {
        const v = `l_${s.name}`;
        if (!this.locals.has(s.name)) this.locals.add(s.name);
        const rhs = this.num(s.value);
        if (s.op === '=') return `${pad}${v} = ${rhs}`;
        return `${pad}${v} = ${v} ${s.op[0]} ${rhs}`;
      }
      case 'return':
        return `${pad}do return end`;
      case 'break':
        // a break outside a switch has nothing to leave (the original's interpreter ignored it)
        return '';
      case 'if': {
        let out = `${pad}if ${this.cond(s.cond)} then\n${this.block(s.then ? [s.then] : [], ind + 1)}`;
        let els = s.els;
        while (els && els.k === 'if') {
          out += `\n${pad}elseif ${this.cond(els.cond)} then\n${this.block(els.then ? [els.then] : [], ind + 1)}`;
          els = els.els;
        }
        if (els) out += `\n${pad}else\n${this.block([els], ind + 1)}`;
        return `${out}\n${pad}end`;
      }
      case 'switch':
        return this.switch_(s, ind);
      default:
        throw new Error(`${this.file}: cannot emit statement ${s.k}`);
    }
  }

  /** `switch`: each case runs its body and falls through to the next one until a `break` (or `return`). */
  switch_(s, ind) {
    const pad = '  '.repeat(ind);
    const v = `s${++this.tmp}`;
    // the statements a case runs: its own and the following cases' up to the first break
    const run = (i) => {
      const out = [];
      for (let k = i; k < s.cases.length; k++) {
        for (const st of s.cases[k].body) {
          if (st.k === 'break') return out;
          out.push(st);
          if (st.k === 'return') return out;
        }
      }
      return out;
    };
    const parts = [];
    let deflt = null;
    s.cases.forEach((c, i) => {
      if (c.value === null) deflt = i;
      else parts.push({ test: `${v} == ${this.num(c.value)}`, i });
    });
    let out = `${pad}local ${v} = ${this.num(s.subject)}`;
    parts.forEach((p, n) => {
      out += `\n${pad}${n === 0 ? 'if' : 'elseif'} ${p.test} then\n${this.block(run(p.i), ind + 1)}`;
    });
    if (deflt !== null) {
      out += parts.length ? `\n${pad}else\n` : `\n${pad}do\n`;
      out += this.block(run(deflt), ind + 1);
    }
    if (parts.length || deflt !== null) out += `\n${pad}end`;
    return out;
  }
}

/**
 * One v6 dialog file -> `{ lua, keys, defines }`. `stem`: the lower-case script name (`mafl_pupang`); `lines`: the
 * shared [`DialogLines`]; `report`: `{ unknown: Map, arity: [] }` collects what was left out.
 */
// Source errors the original interpreter got past and the parser does not: `[file, from, to, why]` (exact text).
const PATCHES = [
  [
    'MaFl_Juria.txt',
    'IsSetQuest( QUEST_CHANGEJOB3 ) == TRUE ) || IsSetQuest( QUEST_CHANGEJOB4 ) == TRUE)',
    'IsSetQuest( QUEST_CHANGEJOB3 ) == TRUE || IsSetQuest( QUEST_CHANGEJOB4 ) == TRUE )',
    'an extra ")" in the job-change cancel condition',
  ],
  [
    'MaDa_Guardian06-SQ1.txt',
    'GetItemNum( II_SYS_SYS_QUE_HEROAUTH ) >= 1 &&  && GetItemNum',
    'GetItemNum( II_SYS_SYS_QUE_HEROAUTH ) >= 1 && GetItemNum',
    'a doubled "&&" in the quest end condition',
  ],
  // The old first job changes (QUEST_CHANGEJOB1/3/4: Juria -> Valin / Rooney / Mule). The English files are a 2009
  // revision that switched them off in late 2005 for the Job Transfer Training Centers (Mustang, Ellic, Wingyei, with
  // the QUEST_VOCMER/VOCASS/VOCMAG quests), none of which the January 2006 data has, so without these patches only the
  // Acrobat could change jobs. RECONSTRUCTION: each patch undoes one switch-off, guided by the code left commented out
  // in the files; the wording of Juria's offer is ours (translated from her commented-out Korean line).
  [
    'MaFl_Juria.txt',
    'Say( "Do you want to transfer your job? Unfortunately, I am not in charge of Job Transfer anymore. You have to go to Job Training Center in Ease Flarine and ask Leily for the details.");',
    'Say( "You have reached the point where you can take the job change quest. Would you like to try it? \\n [Yes][Yes_Chaningjobquest] / [No][No_Chaningjobquest]");',
    'job change: Juria offers the job change quest again (replaced on 2005-10-18 by "ask Leily"; reconstructed)',
  ],
  [
    'MaFl_Juria.txt',
    '[Assist][__KEY");',
    '[Assist][Changingjob_Assist] [Magician][Changingjob_Magician]");',
    'job change: the job choice text, cut off after "Assist" (reconstructed from the three Changingjob_ keys)',
  ],
  [
    'MaFl_Valin.txt',
    // the same AddKey is in Key_ClearCondition too: the comment line after it marks the one in Key_Original (the
    // file's lines end in CR CR LF, so one CR is left before the LF)
    'AddKey("Job","Introduction", 1);\r\n\t//',
    'AddKey("Job","Introduction", 1);\n\tAddKey("Class change");\r\n\t//',
    'job change: the "Class change" key (commented out on 2005-11-01; reconstructed)',
  ],
  [
    'MaFl_Rooney.txt',
    'AddKey("Class","Introduction", 1);',
    'AddKey("Class","Introduction", 1);\n\tAddKey("Class Change");',
    'job change: the "Class Change" key (commented out; reconstructed)',
  ],
  [
    'MaFl_Mule.txt',
    'AddKey("Class","Introduction", 1);',
    'AddKey("Class","Introduction", 1);\n\tAddKey("Class Change");',
    'job change: the "Class Change" key (commented out; reconstructed)',
  ],
  [
    'MaFl_Losha.txt',
    'GetQuestState( QUEST_CHANGEJOB1 ) == 1 && GetQuestState( QUEST_CHANGEJOB1 ) > 2',
    'GetQuestState( QUEST_CHANGEJOB1 ) == 1',
    'job change: the lunch box guard could never pass (state 1 and above 2; reconstructed as state 1)',
  ],
  [
    'MaFl_Lui.txt',
    'IsSetQuest( QUEST_CHANGEJOB3 ) == TRUE && GetQuestState(QUEST_CHANGEJOB3) > 2',
    'IsSetQuest( QUEST_CHANGEJOB3 ) == TRUE && GetQuestState(QUEST_CHANGEJOB3) == 1',
    "job change: Rooney's letter guard could never pass (above 2, the quest is at 1; reconstructed as state 1)",
  ],
  [
    'MaFl_Marche.txt',
    'GetItemNum( II_SYS_SYS_QUE_BOOKPIECE ) >= 10 && GetQuestState(QUEST_CHANGEJOB4) > 5',
    'GetItemNum( II_SYS_SYS_QUE_BOOKPIECE ) >= 10 && GetQuestState(QUEST_CHANGEJOB4) == 4',
    'job change: the torn pieces guard could never pass (above 5, the quest is at 4; reconstructed as state 4)',
  ],
];

export function transpile(sources, stem, helpers, lines, report) {
  const sourceName = sources.map((x) => x.name).join(' + ');
  const em = new Emitter(helpers, lines, sourceName, report);
  const funcs = new Map();
  for (const { name, text } of sources) {
    let src = text;
    for (const [file, from, to, why] of PATCHES) {
      if (file.toLowerCase() !== name.toLowerCase()) continue;
      // exactly once: a patch that matches nothing or twice would change the wrong place unnoticed (review T2)
      const n = src.split(from).length - 1;
      if (n !== 1) throw new Error(`${name}: the patch for ${why} matches ${n} times, not once`);
      src = src.replace(from, to);
      report.arity.push(`${name}: patched (${why})`);
    }
    const parser = new Parser(lex(src, name), name);
    const blocks = parser.file_();
    report.arity.push(...parser.dropped);
    em.file = name;
    for (const b of blocks) {
      const line = lines.id(b.key);
      // `CScriptDialog::Lookup` scans in load order: the first block of a key wins (main file, then the companions)
      if (funcs.has(line)) {
        report.arity.push(`${name}:${b.line}: key "${b.key}" defined again (the first one is kept)`);
        continue;
      }
      em.locals = new Set();
      funcs.set(line, { key: b.key, body: em.block(b.body, 2) });
    }
  }
  const defines = [...em.defines].sort();
  let lua = `-- ${stem}.lua\n-- Generated by profiles/v6/convert.mjs from the v6 dialog file ${sourceName}. Do not edit.\n`;
  lua += '-- Format 2: function keys are WorldDialog.txt lines (any line with a text); numeric arguments of Say/AddKey/... are\n';
  lua += '-- line ids of the generated WorldDialog.txt (V15 lines first, then the v6 texts).\n';
  lua += `return {\n  format = 2,\n  script = "${stem}",\n  defines = {${defines.map((d) => `"${d}"`).join(', ')}},\n`;
  for (const [line, f] of [...funcs.entries()].sort((a, b) => a[0] - b[0])) {
    const note = JSON.stringify(f.key);
    lua += f.body.trim() === '' ? `  [${line}] = function(d) end, -- ${note}\n` : `  [${line}] = function(d) -- ${note}\n${f.body}\n  end,\n`;
  }
  lua += '}\n';
  return { lua, keys: funcs.size, defines };
}

// windows-1252 bytes of the 27 characters above 0x7F that differ from Latin-1
const CP1252_BYTES = new Map(
  [...'€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ'].map((c, i) => [c, [0x80, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b, 0x8c, 0x8e, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0x9b, 0x9c, 0x9e, 0x9f][i]]),
);

/** `text` as windows-1252 bytes (Latin-1 code points pass through: V15's lines were read as Latin-1). */
export function encodeCp1252(text) {
  const out = [];
  for (const c of text) {
    const n = c.codePointAt(0);
    out.push(n < 0x100 ? n : (CP1252_BYTES.get(c) ?? 0x3f));
  }
  return Buffer.from(out);
}
