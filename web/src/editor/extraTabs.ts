// The rest of ATools' object properties: the Region tab's other fields (music, sound, script, key and the entry
// conditions of a `region3` record; `region_edit`) and the Control tab of a ctrl placed in the `.dyo` (chests, doors,
// traps, triggers; `ctrl_edit`). Each has its own Check (dry run) and Save; the editor program patches only the
// edited fields and parses the file back.

import type { EditorApi, Region } from './api';
import { el, errText } from './dom';

type Status = (text: string, error?: boolean) => void;

const show = (out: unknown): HTMLElement =>
  el('pre', { class: 'diff' }, JSON.stringify(out, null, 2));

/** Check / Save buttons around `run(save)`, with the answer below. */
function buttons(
  run: (save: boolean) => Promise<unknown>,
  result: HTMLElement,
  saved: () => void,
): HTMLElement {
  const go = (save: boolean): void => {
    void run(save).then(
      (out) => {
        const o = out as { saved?: unknown; refused?: string } | null;
        result.replaceChildren(
          el(
            'p',
            { class: 'help' },
            o?.saved
              ? 'Saved to the editor layer (restart the game server to see it).'
              : 'Dry run: nothing written.',
          ),
          show(out),
        );
        if (o?.saved) saved();
      },
      (e: unknown) => {
        result.replaceChildren(el('pre', { class: 'error' }, errText(e)));
      },
    );
  };
  const check = el('button', {}, 'Check');
  const save = el('button', { class: 'primary' }, 'Save');
  check.addEventListener('click', () => {
    go(false);
  });
  save.addEventListener('click', () => {
    go(true);
  });
  return el('div', { class: 'buttons' }, check, save);
}

const field = (label: string, input: HTMLInputElement): HTMLElement =>
  el('label', {}, el('span', {}, label), input);

const checkbox = (label: string, value: boolean, set: (v: boolean) => void): HTMLElement => {
  const i = el('input', { type: 'checkbox' });
  i.checked = value;
  i.addEventListener('change', () => {
    set(i.checked);
  });
  return el('label', { class: 'check' }, i, ` ${label}`);
};

/** The Region tab's fields beyond position, rect, attribute, teleport and texts. */
export function regionExtras(api: EditorApi, world: number, g: Region, saved: () => void): Node[] {
  const change: Record<string, unknown> = {};
  const req: Record<string, unknown> = {};
  const text = (label: string, key: 'script' | 'sound' | 'key', value: string): HTMLElement => {
    const i = el('input', { type: 'text', value, maxlength: '31' });
    i.addEventListener('change', () => {
      change[key] = i.value;
    });
    return field(label, i);
  };
  const num = (
    label: string,
    value: number | null,
    set: (v: number | null) => void,
  ): HTMLElement => {
    const i = el('input', {
      type: 'number',
      step: '1',
      value: value === null ? '' : String(value),
      placeholder: 'none',
    });
    i.addEventListener('change', () => {
      set(i.value.trim() === '' ? null : Number(i.value));
    });
    return field(label, i);
  };
  const result = el('div');
  const out: Node[] = [
    el('h3', {}, 'Music, sound, script, key'),
    num('music (BGM_* id; 0 none)', g.music ?? 0, (v) => (change['music'] = v ?? 0)),
    checkbox('direct music', g.direct_music ?? false, (v) => (change['direct_music'] = v)),
    text('sound', 'sound', g.sound ?? ''),
    text('script', 'script', g.script ?? ''),
    text('key (revival point / lodestar)', 'key', g.key ?? ''),
    checkbox(
      'the key is a lodestar target',
      g.target_key ?? false,
      (v) => (change['target_key'] = v),
    ),
  ];
  const q = g.req;
  if (q) {
    out.push(
      el('h3', {}, 'Entry conditions'),
      el(
        'p',
        { class: 'help' },
        'Empty = no condition. Our server checks these when a player enters (world/region.rs).',
      ),
      el(
        'div',
        { class: 'grid2' },
        num('min level', q.min_level, (v) => (req['min_level'] = v)),
        num('max level', q.max_level, (v) => (req['max_level'] = v)),
        num('item id', q.item, (v) => (req['item'] = v)),
        num('item count', q.item_count, (v) => (req['item_count'] = v)),
        num('quest', q.quest, (v) => (req['quest'] = v)),
        num('quest state', q.quest_flag, (v) => (req['quest_flag'] = v)),
        num('job', q.job, (v) => (req['job'] = v)),
        num('gender (0 m, 1 f)', q.gender, (v) => (req['gender'] = v)),
      ),
      checkbox('party only', q.check_party, (v) => (req['check_party'] = v)),
      checkbox('guild only', q.check_guild, (v) => (req['check_guild'] = v)),
      checkbox(
        'chao key (a revival point of PK players)',
        q.chao_key,
        (v) => (req['chao_key'] = v),
      ),
    );
  } else {
    out.push(
      el('p', { class: 'help' }, `A region${String(g.version ?? '')} record: no entry conditions.`),
    );
  }
  out.push(
    buttons(
      (save) => {
        const args: Record<string, unknown> = { world, id: g.id, ...change, save };
        if (Object.keys(req).length) args['req'] = req;
        return api.call('region_edit', args);
      },
      result,
      saved,
    ),
    result,
  );
  return out;
}

interface CtrlAnswer {
  what: string;
  variant: string;
  ctrl: Record<string, unknown>;
  names: {
    set_item: string | null;
    inside_item_kind: (string | null)[];
    mon_res_kind: (string | null)[];
  };
  set_bits: { bit: number; means: string }[];
  fields: { field: string; means: string }[];
  /** An `.rgn` respawn's line: the fields it cannot hold (`set_job 16 to 31` for the jobs past 15). */
  not_stored?: string[];
}

/** Which ctrl the Control tab edits: a `.dyo` record or an `.rgn` ctrl respawn. */
export type CtrlTarget = { readonly id: number } | { readonly respawn: number };

/** The Control tab of a ctrl (a `.dyo` record or an `.rgn` ctrl respawn): loads its element and shows every field. */
export function ctrlTab(
  api: EditorApi,
  world: number,
  target: CtrlTarget,
  saved: () => void,
  status: Status,
): HTMLElement {
  const box = el('div', {}, el('h3', {}, 'Control'), el('p', { class: 'meta' }, 'loading...'));
  void (async () => {
    let d: CtrlAnswer;
    try {
      d = (await api.call('ctrl_edit', { world, ...target })) as CtrlAnswer;
    } catch (e) {
      box.replaceChildren(el('h3', {}, 'Control'), el('pre', { class: 'error' }, errText(e)));
      return;
    }
    const set: Record<string, unknown> = {};
    const c = d.ctrl;
    const means = new Map(d.fields.map((f) => [f.field, f.means]));
    // what this record cannot hold: shown, but locked (an .rgn line has no keys, and less under marker 1)
    const locked = new Set(d.not_stored ?? []);
    const lock = (l: HTMLElement, k: string): HTMLElement => {
      if (!locked.has(k)) return l;
      l.querySelector('input')?.setAttribute('disabled', '');
      l.title = `${l.title ? `${l.title}. ` : ''}Not stored in this record's layout.`;
      l.classList.add('locked');
      return l;
    };
    let bits = Number(c['set'] ?? 0);
    const bitBoxes = d.set_bits.map((b) =>
      checkbox(b.means, (bits & b.bit) !== 0, (v) => {
        bits = v ? bits | b.bit : bits & ~b.bit;
        set['set'] = bits;
      }),
    );
    const scalar = (k: string, note?: string | null): HTMLElement => {
      const i = el('input', { type: 'number', step: '1', value: String(Number(c[k] ?? 0)) });
      i.addEventListener('change', () => {
        set[k] = Number(i.value);
      });
      const l = field(`${k}${note ? ` (${note})` : ''}`, i);
      l.title = means.get(k) ?? '';
      return lock(l, k);
    };
    const list = (k: string, names?: (string | null)[]): HTMLElement => {
      const v = (c[k] as number[] | undefined) ?? [];
      const i = el('input', { type: 'text', value: v.join(', ') });
      i.addEventListener('change', () => {
        set[k] = i.value.split(',').map((x) => Number(x.trim()) || 0);
      });
      const n = names?.filter((x) => x).join(', ');
      const l = field(`${k}${n ? ` (${n})` : ''}`, i);
      l.title = means.get(k) ?? '';
      return l;
    };
    const str = (k: string): HTMLElement => {
      const i = el('input', {
        type: 'text',
        value: typeof c[k] === 'string' ? c[k] : '',
        maxlength: '63',
      });
      i.addEventListener('change', () => {
        set[k] = i.value;
      });
      const l = field(k, i);
      l.title = means.get(k) ?? '';
      return lock(l, k);
    };
    const jobs = ((c['set_job'] as number[] | undefined) ?? [])
      .map((v, j) => (v ? String(j) : ''))
      .filter((x) => x)
      .join(', ');
    const jobInput = el('input', {
      type: 'text',
      value: jobs,
      placeholder: locked.has('set_job 16 to 31')
        ? 'job ids 0 to 15, e.g. 1, 4'
        : 'job ids, e.g. 1, 4',
    });
    jobInput.addEventListener('change', () => {
      const on = new Set(
        jobInput.value
          .split(',')
          .map((x) => Number(x.trim()))
          .filter((x) => Number.isInteger(x)),
      );
      set['set_job'] = Array.from({ length: 32 }, (_, j) => (on.has(j) ? 1 : 0));
    });
    const result = el('div');
    box.replaceChildren(
      el('h3', {}, 'Control (chest, door, trap, trigger)'),
      el(
        'p',
        { class: 'meta' },
        'id' in target
          ? `${d.what} · .dyo record ${String(target.id)} · ${d.variant} layout`
          : `${d.what} · .rgn respawn ${String(target.respawn)} · ${d.variant}`,
      ),
      el('h3', {}, 'Opens when (set)'),
      ...bitBoxes,
      scalar('set_item', d.names.set_item),
      scalar('set_item_count'),
      scalar('set_level'),
      scalar('set_quest_num'),
      scalar('set_flag_num'),
      scalar('set_gender'),
      field('set_job (the jobs allowed)', jobInput),
      scalar('set_endu'),
      el('h3', {}, 'Gives'),
      scalar('min_item_num'),
      scalar('max_item_num'),
      list('inside_item_kind', d.names.inside_item_kind),
      list('inside_item_per'),
      list('mon_res_kind', d.names.mon_res_kind),
      list('mon_res_num'),
      list('mon_act_attack'),
      el('h3', {}, 'Trap'),
      scalar('trap_oper_type', '0 random, 1 on no endurance'),
      scalar('trap_random_per'),
      scalar('trap_delay'),
      list('trap_kind'),
      list('trap_level'),
      el('h3', {}, 'Links, quests, teleport'),
      str('ctrl_key'),
      str('link_ctrl_key'),
      scalar('set_quest_num1'),
      scalar('set_flag_num1'),
      scalar('set_quest_num2'),
      scalar('set_flag_num2'),
      scalar('tele_world_id'),
      scalar('tele_x'),
      scalar('tele_y'),
      scalar('tele_z'),
      buttons(
        (save) => {
          if (!Object.keys(set).length) {
            status('Control: nothing changed');
            return Promise.resolve({ note: 'nothing changed' });
          }
          return api.call('ctrl_edit', { world, ...target, set, save });
        },
        result,
        saved,
      ),
      result,
    );
  })();
  return box;
}
