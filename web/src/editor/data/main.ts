// The data editor's page (`editor-data.html`): the prop tables, string tables and define headers of the editor program's
// data tools (`data_files`, `data_rows`, `data_edit`; `tools/editor/README.md`), with the selected row's model in 3D.
//
// The table side is the same as the program's own `/data` page. The 3D side boots the client like the world editor
// (`bootClient`: data and files from the running game server of the profile) and opens the game's own preview runtime
// (`createRuntime` of the character select) with the `modelView` preset: an item row shows its item model, a mover row
// its monster (or NPC) playing MTI_STAND, orbited around its bounds. Drag turns it, the wheel zooms, a double click
// resets the view.
//
// Three processes, as for `editor.html`: the profile's game server, `flyff-editor --http 5390` and Vite with
// `FLYFF_EDITOR_PORT` (commands in `tools/editor/README.md`).

import './data.css';
import { createRuntime, type PreviewRuntime } from '../../features/charselect/previewHost';
import type { MoverVisualState } from '../../game/entities';
import { npcVisual } from '../../game/world/visual';
import { EditorApi, type Profile } from '../api';
import { errText } from '../dom';
import { bootClient } from '../world';

interface FileRow {
  readonly file: string;
  readonly kind: 'table' | 'strings' | 'defines';
  readonly from: string;
}

interface DataRow {
  readonly line: number;
  readonly key?: string;
  readonly id?: number;
  readonly name?: string;
  readonly text?: string;
  readonly value?: string;
  readonly read_as?: number;
  readonly cells?: Record<string, string>;
  readonly texts?: Record<string, string>;
}

interface RowsAnswer {
  readonly kind: FileRow['kind'];
  readonly encoding: string;
  readonly matches: number;
  readonly more?: string;
  readonly columns?: string[];
  readonly header_note?: string;
  readonly rows: DataRow[];
}

interface Change {
  readonly path: string;
  readonly before: unknown;
  readonly after: unknown;
}

interface EditAnswer {
  readonly refused?: string;
  readonly unchanged?: boolean;
  readonly dry_run?: boolean;
  readonly line?: number;
  readonly warnings?: string[];
  readonly diff?: { '-': string; '+': string };
  readonly saved?: { file: string; note: string; base_warning?: string | null };
  readonly game?: {
    changes?: Change[];
    more_changes?: number;
    note?: string;
    new_issues?: string[];
    fixed_issues?: string[];
  };
}

const esc = (s: string | number | null | undefined): string =>
  String(s ?? '').replace(
    /[&<>"]/g,
    (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c] ?? c,
  );

const $ = (id: string): HTMLElement => {
  const e = document.getElementById(id);
  if (!e) throw new Error(`#${id} is missing`);
  return e;
};
const input = (id: string): HTMLInputElement => $(id) as HTMLInputElement;
const button = (id: string): HTMLButtonElement => $(id) as HTMLButtonElement;

const LAYOUT = `
<header>
  <h1>Flyff data editor</h1>
  <span id="profile" class="dim"></span>
  <button id="undo">Undo</button>
  <button id="redo">Redo</button>
  <span id="status"></span>
</header>
<main>
  <section id="files" class="col"><div class="bar"><input id="fileFilter" placeholder="filter files"></div><div id="fileList" class="list"></div></section>
  <section id="rows" class="col">
    <div class="bar"><input id="find" placeholder="find: key or name (e.g. aibatt)"><button id="go">Find</button></div>
    <div id="rowInfo" class="info"></div>
    <div id="rowList" class="list"></div>
  </section>
  <section id="detail"><p class="dim">Pick a file, then a row.</p></section>
  <section id="view" class="col">
    <canvas id="preview" width="380" height="380"></canvas>
    <div id="viewInfo">The model of the selected item or monster shows here. Drag to turn, wheel to zoom, double click to reset.</div>
    <label class="check"><input type="checkbox" id="spin" checked> turn by itself</label>
  </section>
</main>`;

/** The 3D view: one preview of the game's runtime on `#preview`. */
class ModelView {
  private runtime: PreviewRuntime | null = null;
  private handle: ReturnType<PreviewRuntime['open']> = null;
  private yaw = 30;
  private pitch = 15;
  private zoom = 1;
  private last = 0;
  private dragging: { x: number; y: number } | null = null;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly spin: HTMLInputElement,
  ) {
    canvas.addEventListener('pointerdown', (e) => {
      this.dragging = { x: e.clientX, y: e.clientY };
      canvas.setPointerCapture(e.pointerId);
      this.spin.checked = false;
    });
    canvas.addEventListener('pointermove', (e) => {
      if (!this.dragging) return;
      this.yaw -= (e.clientX - this.dragging.x) * 0.5;
      this.pitch = Math.max(-80, Math.min(80, this.pitch + (e.clientY - this.dragging.y) * 0.4));
      this.dragging = { x: e.clientX, y: e.clientY };
      this.apply();
    });
    canvas.addEventListener('pointerup', () => {
      this.dragging = null;
    });
    canvas.addEventListener(
      'wheel',
      (e) => {
        e.preventDefault();
        this.zoom = Math.max(0.2, Math.min(5, this.zoom * Math.exp(e.deltaY * 0.001)));
        this.apply();
      },
      { passive: false },
    );
    canvas.addEventListener('dblclick', () => {
      this.yaw = 30;
      this.pitch = 15;
      this.zoom = 1;
      this.apply();
    });
  }

  async start(runtime: Promise<PreviewRuntime>): Promise<void> {
    this.runtime = await runtime;
    const loop = (now: number): void => {
      const dt = this.last === 0 ? 0 : now - this.last;
      this.last = now;
      if (this.spin.checked && this.handle) {
        this.yaw += dt * 0.02;
        this.apply();
      }
      try {
        this.runtime?.frame(now, dt);
      } catch {
        // a frame that fails (a model still loading) is drawn again next frame
      }
      requestAnimationFrame(loop);
    };
    requestAnimationFrame(loop);
  }

  private apply(): void {
    this.handle?.setOrbit?.(this.yaw, this.pitch, this.zoom);
  }

  /** Shows `subject` (`null`: nothing). */
  show(subject: MoverVisualState | { itemModel: number } | null): void {
    if (!this.runtime) return;
    if (this.handle) this.runtime.close(this.handle);
    this.handle = null;
    this.canvas.getContext('2d')?.clearRect(0, 0, this.canvas.width, this.canvas.height);
    if (!subject) return;
    this.handle = this.runtime.open({
      canvas: this.canvas,
      preset: 'modelView',
      subject,
      animate: true,
    });
    this.apply();
  }
}

async function main(): Promise<void> {
  const root = $('data-root');
  const bootLine = root.querySelector('.boot');
  const say = (s: string): void => {
    if (bootLine) bootLine.textContent = s;
  };
  let client;
  try {
    client = await bootClient(say);
  } catch (e) {
    say(`The data editor could not start: ${errText(e)}`);
    return;
  }
  const { ctx } = client;
  const profile: Profile = ctx.features.gameplay.game_version === 6 ? 'v6' : 'v15';
  const api = new EditorApi(profile);
  root.innerHTML = LAYOUT;
  $('profile').textContent = `profile ${profile} (from the game server)`;
  const view = new ModelView($('preview') as HTMLCanvasElement, input('spin'));
  const viewInfo = $('viewInfo');
  void view.start(createRuntime(ctx)).catch((e: unknown) => {
    viewInfo.textContent = `No 3D view: ${errText(e)}`;
  });

  let files: FileRow[] = [];
  let file: string | null = null;
  let kind: FileRow['kind'] | null = null;
  let columns: string[] = [];
  let rows: DataRow[] = [];
  let current: DataRow | null = null;
  let hideEq = false;
  const status = (s: string): void => {
    $('status').textContent = s;
  };

  /** What the 3D view shows for a row of `file`. */
  const subjectOf = (r: DataRow): MoverVisualState | { itemModel: number } | null => {
    if (r.id === undefined || file === null) return null;
    const f = file.toLowerCase();
    if (f === 'propitem.txt') return { itemModel: r.id };
    if (f === 'propmover.txt') {
      const v = npcVisual(
        1,
        { index: r.id } as Parameters<typeof npcVisual>[1],
        undefined,
        undefined,
        ctx.data ?? null,
      );
      v.moverIndex = r.id;
      v.scale = 1;
      return v;
    }
    return null;
  };

  const drawFiles = (): void => {
    const q = input('fileFilter').value.toLowerCase();
    $('fileList').innerHTML = files
      .filter((x) => x.file.toLowerCase().includes(q))
      .map(
        (x) =>
          `<div class="item${x.file === file ? ' sel' : ''}" data-f="${esc(x.file)}">${esc(x.file)}<span class="tag">${x.kind}</span>${x.from === 'editor' ? '<span class="tag edited">edited</span>' : ''}</div>`,
      )
      .join('');
  };

  const refreshLayer = async (): Promise<void> => {
    const d = (await api.call('layer', { action: 'list' })) as { undo: string[]; redo: string[] };
    const [u, r] = [button('undo'), button('redo')];
    u.disabled = d.undo.length === 0;
    r.disabled = d.redo.length === 0;
    u.title = d.undo.length ? `Undo: ${d.undo[d.undo.length - 1] ?? ''}` : 'nothing to undo';
    r.title = d.redo.length ? `Redo: ${d.redo[d.redo.length - 1] ?? ''}` : 'nothing to redo';
  };

  const loadFiles = async (): Promise<void> => {
    const d = (await api.call('data_files')) as { files: FileRow[] };
    files = d.files;
    drawFiles();
    await refreshLayer();
  };

  const findRows = async (): Promise<void> => {
    if (!file) return;
    status('reading...');
    try {
      const q = input('find').value.trim();
      const d = (await api.call('data_rows', {
        file,
        limit: 300,
        ...(q ? { find: q } : {}),
      })) as RowsAnswer;
      kind = d.kind;
      columns = d.columns ?? [];
      rows = d.rows;
      $('rowInfo').textContent =
        `${d.kind}, ${d.encoding}: ${String(d.matches)} rows` +
        (d.more ? ` (first ${String(d.rows.length)})` : '') +
        (d.header_note ? ' - no column names' : '');
      $('rowList').innerHTML = d.rows
        .map((r, i) => {
          const key = r.key ?? r.name ?? '';
          const text = r.text ?? r.value ?? Object.values(r.texts ?? {})[0] ?? '';
          return `<div class="item" data-i="${String(i)}"><span class="k">${esc(key)}</span><span class="t">${esc(text)}</span></div>`;
        })
        .join('');
      status('');
    } catch (e) {
      status(errText(e));
    }
  };

  const drawDetail = (): void => {
    const r = current;
    if (!r) return;
    const actions = `<div class="actions"><button id="check">Check</button><button id="save" class="primary" disabled>Save</button>${kind === 'table' ? `<label class="check"><input type="checkbox" id="hideEq" ${hideEq ? 'checked' : ''}> hide = cells</label>` : ''}</div><div id="result"></div>`;
    let html = '';
    if (kind === 'table' && r.cells) {
      const texts = r.texts ?? {};
      const name = Object.values(texts)[0] ?? '';
      html += `<h2>${esc(r.key)} <span class="dim">${esc(name)}</span></h2><div class="sub">${esc(file)} line ${String(r.line)}${r.id === undefined ? '' : `, id ${String(r.id)}`}</div>${actions}`;
      const cells = r.cells;
      html +=
        '<table class="cells">' +
        columns
          .filter((c) => c in cells)
          .map((k) => {
            const v = cells[k] ?? '';
            return `<tr${hideEq && v === '=' ? ' hidden' : ''}><td class="n">${esc(k)}</td><td><input data-col="${esc(k)}" data-old="${esc(v)}" value="${esc(v)}"></td><td class="x">${esc(texts[v] ?? '')}</td></tr>`;
          })
          .join('') +
        '</table>';
    } else if (kind === 'strings') {
      html += `<h2>${esc(r.key)}</h2><div class="sub">${esc(file)} line ${String(r.line)}</div><table class="cells"><tr><td class="n">text</td><td><input data-col="text" data-old="${esc(r.text)}" value="${esc(r.text)}"></td></tr></table>${actions}`;
    } else {
      html += `<h2>${esc(r.name)}</h2><div class="sub">${esc(file)} line ${String(r.line)}, read by the game as ${esc(r.read_as)}</div><table class="cells"><tr><td class="n">value</td><td><input data-col="value" data-old="${esc(r.value)}" value="${esc(r.value)}"></td></tr></table>${actions}`;
    }
    const detail = $('detail');
    detail.innerHTML = html;
    detail.oninput = (e) => {
      const t = e.target as HTMLInputElement;
      if (t.dataset['col'] !== undefined) {
        t.classList.toggle('changed', t.value !== t.dataset['old']);
        button('save').disabled = true;
      }
    };
    const he = document.getElementById('hideEq') as HTMLInputElement | null;
    if (he)
      he.onchange = () => {
        hideEq = he.checked;
        drawDetail();
      };
    $('check').onclick = () => void edit(false);
    $('save').onclick = () => void edit(true);
  };

  const openRow = async (r: DataRow): Promise<void> => {
    if (kind === 'table' && file) {
      // every cell of the row, the `=` ones too
      const d = (await api.call('data_rows', { file, row: r.line, columns })) as RowsAnswer;
      current = d.rows[0] ?? r;
    } else current = r;
    drawDetail();
    const subject = subjectOf(current);
    view.show(subject);
    const name = Object.values(current.texts ?? {})[0] ?? current.key ?? '';
    viewInfo.innerHTML = subject
      ? `<b>${esc(name)}</b> (${esc(current.key)}, id ${String(current.id)}). Drag to turn, wheel to zoom, double click to reset.`
      : 'No model for this row (items of propItem.txt and movers of propMover.txt have one).';
  };

  const editArgs = (): Record<string, unknown> | null => {
    const changed = [...$('detail').querySelectorAll<HTMLInputElement>('input[data-col]')].filter(
      (i) => i.value !== i.dataset['old'],
    );
    const first = changed[0];
    if (!first || !current || !file) return null;
    if (kind === 'table')
      return {
        file,
        row: current.line,
        set: Object.fromEntries(changed.map((i) => [i.dataset['col'] ?? '', i.value])),
      };
    if (kind === 'strings') return { file, row: current.key, text: first.value };
    return { file, row: current.name, value: first.value };
  };

  const edit = async (save: boolean): Promise<void> => {
    const result = $('result');
    const args = editArgs();
    if (!args) {
      result.innerHTML = '<div class="box">Nothing changed.</div>';
      return;
    }
    status(save ? 'saving...' : 'checking with the game loader...');
    try {
      const d = (await api.call('data_edit', { ...args, save })) as EditAnswer;
      const g = d.game ?? {};
      let h = '';
      if (d.refused) h += `<div class="box bad"><b>Refused:</b> ${esc(d.refused)}</div>`;
      else if (d.saved)
        h += `<div class="box ok"><b>Saved</b> into the editor layer: ${esc(d.saved.file)}. ${esc(d.saved.note)}.${d.saved.base_warning ? `<br>${esc(d.saved.base_warning)}` : ''}</div>`;
      else if (d.unchanged) h += '<div class="box">No change.</div>';
      else
        h +=
          '<div class="box ok"><b>Check passed</b> (dry run, nothing written). Save writes it.</div>';
      if (d.warnings?.length) h += `<div class="box">${d.warnings.map(esc).join('<br>')}</div>`;
      const ch = g.changes ?? [];
      h +=
        `<div class="box"><b>What the game reads differently</b> ${ch.length ? '' : `<span class="dim">${esc(g.note ?? 'nothing')}</span>`}<div class="mono">` +
        ch
          .map(
            (c) =>
              `${esc(c.path)}: <span class="b">${esc(JSON.stringify(c.before))}</span> &rarr; <span class="a">${esc(JSON.stringify(c.after))}</span>`,
          )
          .join('<br>') +
        (g.more_changes ? `<br><span class="dim">... ${String(g.more_changes)} more</span>` : '') +
        '</div></div>';
      if (g.new_issues?.length)
        h += `<div class="box bad"><b>New loader issues</b><div class="mono">${g.new_issues.map(esc).join('\n')}</div></div>`;
      if (g.fixed_issues?.length)
        h += `<div class="box ok"><b>Loader issues gone</b><div class="mono">${g.fixed_issues.map(esc).join('\n')}</div></div>`;
      if (d.diff)
        h += `<div class="box"><b>Line ${String(d.line)}</b><div class="mono"><span class="b">- ${esc(d.diff['-'])}</span><br><span class="a">+ ${esc(d.diff['+'])}</span></div></div>`;
      result.innerHTML = h;
      button('save').disabled = !!(d.refused ?? d.unchanged ?? d.saved);
      status('');
      if (d.saved) {
        $('detail')
          .querySelectorAll<HTMLInputElement>('input[data-col]')
          .forEach((i) => {
            i.dataset['old'] = i.value;
            i.classList.remove('changed');
          });
        await loadFiles();
      }
    } catch (e) {
      result.innerHTML = `<div class="box bad">${esc(errText(e))}</div>`;
      status('');
    }
  };

  const step = async (action: 'undo' | 'redo'): Promise<void> => {
    const d = (await api.call('layer', { action })) as Record<string, string | null>;
    status(d[action] ? `${action}: ${d[action] ?? ''}` : (d['note'] ?? ''));
    await loadFiles();
    if (current) await findRows();
  };

  $('fileList').onclick = (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-f]');
    if (!el) return;
    file = el.dataset['f'] ?? null;
    drawFiles();
    input('find').value = '';
    void findRows();
  };
  $('fileFilter').oninput = drawFiles;
  $('go').onclick = () => void findRows();
  $('find').onkeydown = (e) => {
    if (e.key === 'Enter') void findRows();
  };
  $('rowList').onclick = (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-i]');
    if (!el) return;
    for (const c of $('rowList').children) c.classList.toggle('sel', c === el);
    const r = rows[Number(el.dataset['i'])];
    if (r) void openRow(r);
  };
  $('undo').onclick = () => void step('undo');
  $('redo').onclick = () => void step('redo');
  try {
    await loadFiles();
  } catch (e) {
    status(errText(e));
  }
}

void main();
