// The Mover and Spawn tabs of the editor page (round 3 of the world editor feature plan, `notes/editor-tools.md`,
// after ATools' "Object properties" window): the words a `.dyo` mover carries and the respawn line's fields that
// the position / count panels do not show, as dropdowns of the real define names (`names`), with a note on each
// field our game server does not use. The tabs only fill a draft; the panels send it with their own Save.

import type { DefineName, EditorApi, ModelEntry, MoverWords, Respawn } from './api';
import { el } from './dom';

/** The define lists the tabs use, loaded once per page. */
export class NameLists {
  ai: DefineName[] = [];
  belli: DefineName[] = [];
  states: DefineName[] = [];
  motions: DefineName[] = [];
  npcs: ModelEntry[] = [];
  monsters: ModelEntry[] = [];
  loaded = false;

  async load(api: EditorApi): Promise<void> {
    if (this.loaded) return;
    [this.ai, this.belli, this.states, this.motions, this.npcs, this.monsters] = await Promise.all([
      api.names('AII_'),
      api.names('BELLI_'),
      api.names('STATE_'),
      api.names('MTI_'),
      api.models('npc'),
      api.models('monster'),
    ]);
    this.loaded = true;
  }
}

/** The draft of the Mover tab: the words that differ from the record. */
export type MoverDraft = { -readonly [K in keyof MoverWords]?: MoverWords[K] | undefined };

/** The draft of the Spawn tab. */
export interface SpawnDraft {
  index?: number | undefined;
  day?: [number, number] | undefined;
  hour?: [number, number] | undefined;
  item?: [number, number] | undefined;
  ai_state?: number | undefined;
  angle?: number | undefined;
}

const NOT_USED = 'our server ignores it';

function note(text: string): HTMLElement {
  return el('span', { class: 'note' }, text);
}

/** A dropdown of define names; a value the list does not know shows as its number. */
function defineSelect(
  list: readonly DefineName[],
  value: number,
  set: (v: number) => void,
  extra: readonly DefineName[] = [],
): HTMLSelectElement {
  const s = el('select');
  const all = [...extra, ...list];
  if (!all.some((d) => d.value === value)) all.unshift({ name: String(value), value });
  for (const d of all) {
    const o = el('option', { value: String(d.value) }, `${d.name} (${String(d.value)})`);
    if (d.value === value) o.selected = true;
    s.append(o);
  }
  s.addEventListener('change', () => {
    set(Number(s.value));
  });
  return s;
}

/** A text field with suggestions (a datalist), for keys and monster names. */
function suggest(
  id: string,
  options: readonly { value: string; label: string }[],
  value: string,
  set: (v: string) => void,
): HTMLElement {
  const input = el('input', { type: 'text', list: id, value });
  const dl = el(
    'datalist',
    { id },
    ...options.map((o) => el('option', { value: o.value }, o.label)),
  );
  input.addEventListener('change', () => {
    set(input.value.trim());
  });
  return el('span', {}, input, dl);
}

function row(label: string, field: HTMLElement, hint?: string): HTMLElement {
  return el(
    'label',
    { class: 'tabrow' },
    el('span', {}, label),
    field,
    ...(hint ? [note(hint)] : []),
  );
}

/** The Mover tab of a `.dyo` mover. `changed` redraws the panel. */
export function moverTab(
  cur: MoverWords,
  draft: MoverDraft,
  names: NameLists,
  changed: () => void,
): HTMLElement {
  // the draft over the record (a field set back to its stored value is undefined in the draft)
  const v: MoverWords = {
    key: draft.key ?? cur.key,
    index: draft.index ?? cur.index,
    motion: draft.motion ?? cur.motion,
    ai: draft.ai ?? cur.ai,
    ai_state: draft.ai_state ?? cur.ai_state,
    belligerence: draft.belligerence ?? cur.belligerence,
  };
  const set = <K extends keyof MoverWords>(k: K, x: MoverWords[K]): void => {
    if (x === cur[k]) draft[k] = undefined;
    else draft[k] = x;
    changed();
  };
  const monsterName = (i: number) => names.monsters.find((m) => m.index === i)?.name ?? '?';
  const moverIdx = suggest(
    'mover-list',
    names.monsters.map((m) => ({ value: String(m.index), label: m.name })),
    String(v.index),
    (s) => {
      const n = Number(s);
      if (Number.isInteger(n) && n >= 0) set('index', n);
    },
  );
  return el(
    'div',
    { class: 'tab' },
    el('h3', {}, 'Mover'),
    row(
      'character',
      suggest(
        'npc-keys',
        names.npcs.map((n) => ({ value: n.key ?? '', label: n.name })),
        v.key,
        (s) => {
          set('key', s);
        },
      ),
      'who it is: name, dialog, shop (character.inc)',
    ),
    row('mover (body)', moverIdx, monsterName(v.index)),
    row(
      'belligerence',
      defineSelect(names.belli, v.belligerence, (x) => {
        set('belligerence', x);
      }),
      'used: BELLI_PEACEFUL cannot be attacked',
    ),
    row(
      'start motion',
      defineSelect(
        names.motions,
        v.motion,
        (x) => {
          set('motion', x);
        },
        [{ name: 'none', value: 0xffffffff }],
      ),
      NOT_USED,
    ),
    row(
      'AI',
      defineSelect(names.ai, v.ai, (x) => {
        set('ai', x);
      }),
      `${NOT_USED}: a .dyo mover is always an NPC here`,
    ),
    row(
      'AI state',
      defineSelect(names.states, v.ai_state, (x) => {
        set('ai_state', x);
      }),
      NOT_USED,
    ),
  );
}

/** The Spawn tab of a respawn line. Version 4+ fields are disabled on older lines (every v6 line is respawn3). */
export function spawnTab(
  r: Respawn,
  draft: SpawnDraft,
  names: NameLists,
  changed: () => void,
): HTMLElement {
  const version = r.version ?? 1;
  const range = (
    label: string,
    key: 'day' | 'hour' | 'item',
    cur: readonly [number, number] | undefined,
    hint: string,
  ): HTMLElement => {
    const v = draft[key] ?? cur ?? [1, 1];
    const num = (i: 0 | 1): HTMLInputElement => {
      const input = el('input', { type: 'number', step: '1', value: String(v[i]) });
      input.disabled = version < 2;
      input.addEventListener('change', () => {
        const n = Number(input.value);
        if (!Number.isInteger(n) || n < 0) return;
        const next: [number, number] = [...v];
        next[i] = n;
        if (cur?.[0] === next[0] && cur[1] === next[1]) draft[key] = undefined;
        else draft[key] = next;
        changed();
      });
      return input;
    };
    return row(label, el('span', { class: 'pair' }, num(0), ' to ', num(1)), hint);
  };
  const what = suggest(
    'spawn-monsters',
    names.monsters.map((m) => ({
      value: String(m.index),
      label: `${m.name}${m.level !== undefined ? ` lv ${String(m.level)}` : ''}`,
    })),
    String(draft.index ?? r.index),
    (s) => {
      const n = Number(s);
      if (!Number.isInteger(n) || n < 0) return;
      if (n === r.index) delete draft.index;
      else draft.index = n;
      changed();
    },
  );
  const v4 = version >= 4;
  const state = defineSelect(names.states, draft.ai_state ?? r.ai_state ?? 2, (x) => {
    if (x === r.ai_state) delete draft.ai_state;
    else draft.ai_state = x;
    changed();
  });
  state.disabled = !v4;
  const angle = el('input', {
    type: 'number',
    step: '1',
    value: String(draft.angle ?? r.angle ?? 0),
  });
  angle.disabled = !v4;
  angle.addEventListener('change', () => {
    const n = Number(angle.value);
    if (!Number.isFinite(n)) return;
    if (n === r.angle) delete draft.angle;
    else draft.angle = n;
    changed();
  });
  const name = names.monsters.find((m) => m.index === (draft.index ?? r.index))?.name ?? '?';
  return el(
    'div',
    { class: 'tab' },
    el('h3', {}, `Spawn (respawn${String(version)})`),
    row('monster', what, name),
    range('game days', 'day', r.day, 'of the month, 1 to 30'),
    range('game hours', 'hour', r.hour, '1 to 24'),
    range('items', 'item', r.item, 'per spawn (item lines)'),
    row(
      'AI state',
      state,
      v4
        ? 'STAND / PATROL pin a one-monster line to its place'
        : 'respawn4+ only (not in v6 lines)',
    ),
    row('yaw', angle, v4 ? 'of a pinned one-monster line' : 'respawn4+ only'),
  );
}
